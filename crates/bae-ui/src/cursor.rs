//! Pointer shapes of BAE's own, shown by the system.
//!
//! What a program draws at the pointer comes after the hand: the window has to
//! be drawn again and shown first, and while a picture is computed that takes a
//! while. The system moves its own pointer apart from every program. So a tool's
//! pointer is a picture given to the system once ([`set`]); only what is larger
//! than a pointer may be is drawn in the window ([`fits`]).
//!
//! As with [`egui::Context::set_cursor_icon`], the last shape set in a pass is
//! the one shown; the shell calls [`settle`] after it.
//!
//! Shapes are white in a black outline, so they are seen on light and dark
//! pictures. They have the size of the display's scale and of the pointer size
//! set in the system ([`set_system_size`]), as the system's own have, whatever
//! size the window's text is ([`egui::Context::zoom_factor`]). A brush is as large
//! as what it paints.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use egui::{Color32, Context, CursorIcon, CustomCursorImage, PlatformOutput, Pos2, Vec2, vec2};

use crate::icons::{self, Icon};

/// A pointer shape. Lengths are in points, places from the point that clicks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// An icon in its box of 16 points; `hot` is the point in it that clicks.
    Icon {
        icon: Icon,
        hot: Vec2,
        mark: Option<Mark>,
    },
    Cross {
        mark: Option<Mark>,
    },
    /// The I-beam of vertical text.
    VerticalText,
    /// A brush; of no size, its sign alone.
    Ring {
        diameter: f32,
        color: Color32,
        sign: Option<Sign>,
    },
}

/// Something small beside the shape, at `at` from the point that clicks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Star(Vec2),
    Circle(Vec2),
    Sign(Sign, Vec2),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Plus,
    Minus,
}

/// Side of an icon's box.
const BOX: f32 = 16.0;
/// How far the outline goes beyond the shape.
const OUTLINE: f32 = 1.0;
/// Graphics cards show a pointer of up to this many pixels by themselves; a
/// larger one is drawn with the rest of the screen, or not at all.
const LARGEST: f32 = 256.0;
/// Pictures kept. A brush that is made larger has a new one at each step.
const KEPT: usize = 48;

type Kept = (Shape, u32, CustomCursorImage);
static PICTURES: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
/// [`set_system_size`], as bits; 0: the usual.
static SYSTEM_SIZE: AtomicU32 = AtomicU32::new(0);

/// The pointer size set in the system, 1 for the usual one. (Not where the
/// system enlarges a program's pointers itself: macOS.)
pub fn set_system_size(factor: f32) {
    SYSTEM_SIZE.store(factor.clamp(1.0, 8.0).to_bits(), Relaxed);
}

fn system_size() -> f32 {
    match SYSTEM_SIZE.load(Relaxed) {
        0 => 1.0,
        bits => f32::from_bits(bits),
    }
}

/// `shape` in points of the display, not of the window's zoom, and the pixels to one
/// of them.
fn on_display(ctx: &Context, shape: Shape) -> (Shape, f32) {
    let zoom = ctx.zoom_factor();
    let scale = ctx.pixels_per_point() / zoom;
    match shape {
        Shape::Ring {
            diameter,
            color,
            sign,
        } => {
            let diameter = diameter * zoom;
            let ring = Shape::Ring {
                diameter,
                color,
                sign,
            };
            (ring, scale)
        }
        _ => (shape, scale * system_size()),
    }
}

/// Whether the system can show `shape`: if not, it is for the window to draw.
pub fn fits(ctx: &Context, shape: Shape) -> bool {
    let (shape, scale) = on_display(ctx, shape);
    extent(shape).size().max_elem() * scale + 2.0 <= LARGEST
}

/// The pointer has this shape from now on, until the next that is set. `false`:
/// it is too large ([`fits`]), and the pointer is as it was.
pub fn set(ctx: &Context, shape: Shape) -> bool {
    if !fits(ctx, shape) {
        return false;
    }
    let (shape, scale) = on_display(ctx, shape);
    let picture = picture(shape, scale);
    ctx.output_mut(|o| {
        // For a program that shows none.
        o.cursor_icon = CursorIcon::None;
        o.cursor_image = Some(picture);
    });
    true
}

/// After a pass: a shape is shown only if none of the system's was set after it.
pub fn settle(output: &mut PlatformOutput) {
    if output.cursor_icon != CursorIcon::None {
        output.cursor_image = None;
    }
}

/// `picture` for a display of `scale` pixels to its point, where the system
/// takes one picture for several (macOS). `None`: it is not one of [`set`]'s.
pub fn at_scale(picture: &CustomCursorImage, scale: f32) -> Option<CustomCursorImage> {
    let shape = {
        let kept = PICTURES.lock().unwrap();
        let same = |p: &&Kept| std::sync::Arc::ptr_eq(&p.2.rgba, &picture.rgba);
        kept.iter().find(same)?.0
    };
    Some(self::picture(shape, scale))
}

/// The picture of `shape`, made the first time it is asked for.
fn picture(shape: Shape, scale: f32) -> CustomCursorImage {
    let mut kept = PICTURES.lock().unwrap();
    let key = scale.to_bits();
    if let Some(at) = kept.iter().position(|(s, k, _)| (*s, *k) == (shape, key)) {
        let found = kept.remove(at);
        let picture = found.2.clone();
        kept.push(found);
        return picture;
    }
    let picture = draw(shape, scale);
    if kept.len() >= KEPT {
        kept.remove(0);
    }
    kept.push((shape, key, picture.clone()));
    picture
}

/// What a shape is made of.
enum Part {
    /// An icon, its box's corner at the place.
    Icon(Icon, Pos2),
    Line(Pos2, Pos2),
    Ring(Pos2, f32),
}

/// Half as wide as the lines and rings are.
const HALF: f32 = 0.5;

fn parts(shape: Shape) -> Vec<Part> {
    let line = |a: Vec2, b: Vec2| Part::Line(a.to_pos2(), b.to_pos2());
    let sign = |s: Sign, at: Vec2, out: &mut Vec<Part>| {
        out.push(line(at - vec2(2.5, 0.0), at + vec2(2.5, 0.0)));
        if s == Sign::Plus {
            out.push(line(at - vec2(0.0, 2.5), at + vec2(0.0, 2.5)));
        }
    };
    let add = |mark: Option<Mark>, out: &mut Vec<Part>| match mark {
        None => {}
        Some(Mark::Star(at)) => out.extend((0..3).map(|i| {
            let spoke = 3.5 * Vec2::angled(std::f32::consts::PI * (i as f32 / 3.0 + 0.5));
            line(at - spoke, at + spoke)
        })),
        Some(Mark::Circle(at)) => out.push(Part::Ring(at.to_pos2(), 3.0)),
        Some(Mark::Sign(s, at)) => sign(s, at, out),
    };
    let mut out = Vec::new();
    match shape {
        Shape::Icon { icon, hot, mark } => {
            out.push(Part::Icon(icon, (-hot).to_pos2()));
            add(mark, &mut out);
        }
        Shape::Cross { mark } => {
            for d in [vec2(1.0, 0.0), vec2(0.0, 1.0)] {
                out.push(line(-9.0 * d, -2.5 * d));
                out.push(line(2.5 * d, 9.0 * d));
            }
            add(mark, &mut out);
        }
        Shape::VerticalText => {
            out.push(line(vec2(-7.0, 0.0), vec2(7.0, 0.0)));
            for x in [-8.0, 8.0] {
                out.push(line(vec2(x, -3.0), vec2(x, 3.0)));
            }
        }
        Shape::Ring {
            diameter, sign: s, ..
        } => {
            if diameter > 0.0 {
                out.push(Part::Ring(Pos2::ZERO, (diameter / 2.0).max(1.0)));
            }
            if let Some(s) = s {
                sign(s, Vec2::ZERO, &mut out);
            }
        }
    }
    out
}

/// The area of `shape` with its outline.
fn extent(shape: Shape) -> egui::Rect {
    // (The point that clicks is in it.)
    let mut all = egui::Rect::from_min_max(Pos2::ZERO, Pos2::ZERO);
    for part in parts(shape) {
        let area = match part {
            Part::Icon(_, at) => egui::Rect::from_min_size(at, Vec2::splat(BOX)),
            Part::Line(a, b) => egui::Rect::from_two_pos(a, b).expand(HALF),
            Part::Ring(c, r) => egui::Rect::from_center_size(c, Vec2::splat(2.0 * r)).expand(HALF),
        };
        all = all.union(area);
    }
    all.expand(OUTLINE)
}

/// How much of a pixel at `distance` from the middle of a stroke is in it.
fn covered(distance: f32, half: f32) -> f32 {
    (half + 0.5 - distance).clamp(0.0, 1.0)
}

fn draw(shape: Shape, scale: f32) -> CustomCursorImage {
    let area = extent(shape);
    // The pixel that clicks, its middle the place all others are from.
    let hot = [
        (-area.min.x * scale).ceil() as usize,
        (-area.min.y * scale).ceil() as usize,
    ];
    let w = hot[0] + (area.max.x * scale).ceil() as usize + 1;
    let h = hot[1] + (area.max.y * scale).ceil() as usize + 1;
    let mut inside = vec![0.0f32; w * h];
    let mut outline = vec![0.0f32; w * h];
    let (half, wide) = ((HALF * scale).max(0.5), (OUTLINE * scale).max(1.0));
    // A brush of many strokes' width would hide what is under its edge.
    let wide = match shape {
        Shape::Ring { .. } => wide * 0.6,
        _ => wide,
    };
    for part in parts(shape) {
        let mut stroke = |distance: &dyn Fn(Pos2) -> f32| {
            for (i, (a, b)) in inside.iter_mut().zip(&mut outline).enumerate() {
                let x = (i % w) as f32 - hot[0] as f32;
                let y = (i / w) as f32 - hot[1] as f32;
                let d = distance(Pos2::new(x, y));
                *a = a.max(covered(d, half));
                *b = b.max(covered(d, half + wide));
            }
        };
        match part {
            Part::Line(a, b) => {
                let (a, b) = (
                    (a.to_vec2() * scale).to_pos2(),
                    (b.to_vec2() * scale).to_pos2(),
                );
                let along = b - a;
                stroke(&|p| {
                    let t = ((p - a).dot(along) / along.length_sq()).clamp(0.0, 1.0);
                    p.distance(a + t * along)
                });
            }
            Part::Ring(c, r) => {
                let (c, r) = ((c.to_vec2() * scale).to_pos2(), r * scale);
                stroke(&|p| (p.distance(c) - r).abs());
            }
            Part::Icon(icon, at) => {
                let px = (BOX * scale).round() as usize;
                let mask = icons::coverage(icon, px);
                let left = (hot[0] as f32 + at.x * scale).round() as isize;
                let top = (hot[1] as f32 + at.y * scale).round() as isize;
                let reach = wide.ceil() as isize;
                for (i, m) in mask.iter().enumerate().filter(|(_, m)| **m > 0) {
                    let m = f32::from(*m) / 255.0;
                    let x = left + (i % px) as isize;
                    let y = top + (i / px) as isize;
                    for dy in -reach..=reach {
                        for dx in -reach..=reach {
                            let (x, y) = (x + dx, y + dy);
                            if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
                                continue;
                            }
                            let at = y as usize * w + x as usize;
                            let away = ((dx * dx + dy * dy) as f32).sqrt();
                            outline[at] = outline[at].max(m * covered(away, wide));
                            if (dx, dy) == (0, 0) {
                                inside[at] = inside[at].max(m);
                            }
                        }
                    }
                }
            }
        }
    }
    let color = match shape {
        Shape::Ring { color, .. } => color,
        _ => Color32::WHITE,
    };
    let mut rgba = Vec::with_capacity(4 * w * h);
    for (a, b) in inside.iter().zip(&outline) {
        // The shape over its black outline, not premultiplied.
        let alpha = a + b * (1.0 - a);
        let part = if alpha > 0.0 { a / alpha } else { 0.0 };
        let of = |c: u8| (f32::from(c) * part + 0.5) as u8;
        let alpha = (alpha * 255.0 + 0.5) as u8;
        rgba.extend([of(color.r()), of(color.g()), of(color.b()), alpha]);
    }
    CustomCursorImage {
        rgba: rgba.into(),
        size: [w as u16, h as u16],
        hotspot: [hot[0] as u16, hot[1] as u16],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEN: Shape = Shape::Icon {
        icon: Icon::Pen,
        hot: vec2(2.0, 14.8),
        mark: None,
    };

    fn alpha(p: &CustomCursorImage, x: usize, y: usize) -> u8 {
        p.rgba[4 * (y * usize::from(p.size[0]) + x) + 3]
    }

    /// The nib's tip is where a click lands, at every scale and pointer size.
    #[test]
    fn the_pixel_that_clicks_is_the_tip_of_the_pen() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.75] {
            let p = draw(PEN, scale);
            assert_eq!(
                p.rgba.len(),
                4 * p.size.map(usize::from).iter().product::<usize>()
            );
            let [x, y] = p.hotspot.map(usize::from);
            assert!(alpha(&p, x, y) > 0, "nothing at the tip at {scale}");
            // Below and to the left of it is only the outline.
            let far = (2.0 * scale).ceil() as usize + 1;
            for row in (y + far).min(usize::from(p.size[1]))..usize::from(p.size[1]) {
                assert_eq!(alpha(&p, x, row), 0, "under the tip at {scale}");
            }
        }
    }

    /// On white and on black there is something to see: both colours are in it.
    #[test]
    fn every_shape_is_white_in_black() {
        let marks = [
            Some(Mark::Star(vec2(10.0, 10.0))),
            Some(Mark::Circle(vec2(9.0, 12.0))),
            None,
        ];
        let crosses = marks.map(|mark| Shape::Cross { mark });
        let ring = |sign| Shape::Ring {
            diameter: 40.0,
            color: Color32::WHITE,
            sign,
        };
        let others = [PEN, Shape::VerticalText, ring(None), ring(Some(Sign::Plus))];
        for shape in crosses.into_iter().chain(others) {
            let p = draw(shape, 1.5);
            let solid = |light: bool| {
                let is = |c: &&[u8; 4]| c[3] > 200 && (c[0] > 200) == light && (light || c[0] < 60);
                p.rgba.as_chunks::<4>().0.iter().filter(is).count()
            };
            assert!(solid(true) > 10 && solid(false) > 10, "{shape:?}");
        }
    }

    #[test]
    fn the_last_pointer_of_a_pass_is_shown_and_a_picture_is_made_once() {
        let ctx = Context::default();
        let run = |then: Option<CursorIcon>| {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                assert!(set(ui.ctx(), PEN));
                if let Some(icon) = then {
                    ui.ctx().set_cursor_icon(icon);
                }
            });
            settle(&mut out.platform_output);
            out.textures_delta.clear();
            out.platform_output
        };
        let (first, second) = (run(None), run(None));
        let (first, second) = (first.cursor_image.unwrap(), second.cursor_image.unwrap());
        assert!(std::sync::Arc::ptr_eq(&first.rgba, &second.rgba));
        let other = run(Some(CursorIcon::ResizeHorizontal));
        assert!(other.cursor_image.is_none());
        assert_eq!(other.cursor_icon, CursorIcon::ResizeHorizontal);
        let double = at_scale(&first, 2.0).unwrap();
        assert_eq!(double, draw(PEN, 2.0));
    }

    /// Larger text in the window makes a brush larger, with what it paints, and leaves
    /// the tools' pointers as the system's own are.
    #[test]
    fn the_windows_zoom_is_the_brushs_alone() {
        let size = |zoom: f32, shape: Shape| {
            let ctx = Context::default();
            ctx.set_zoom_factor(zoom);
            let mut found = [0; 2];
            for _ in 0..2 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    assert!(set(ui.ctx(), shape));
                });
                out.textures_delta.clear();
                found = out.platform_output.cursor_image.unwrap().size;
            }
            found
        };
        let ring = Shape::Ring {
            diameter: 40.0,
            color: Color32::WHITE,
            sign: None,
        };
        assert_eq!(size(1.0, PEN), size(1.5, PEN));
        let (usual, larger) = (size(1.0, ring)[0], size(1.5, ring)[0]);
        assert!((19..=21).contains(&(larger - usual)), "{usual} {larger}");
    }

    /// A brush larger than a pointer may be is drawn by the window.
    #[test]
    fn a_large_brush_is_not_the_systems() {
        let ctx = Context::default();
        let ring = |diameter| Shape::Ring {
            diameter,
            color: Color32::WHITE,
            sign: None,
        };
        assert!(fits(&ctx, ring(200.0)) && !fits(&ctx, ring(260.0)));
        let p = draw(ring(200.0), 1.0);
        assert!(
            p.size.iter().all(|s| f32::from(*s) <= LARGEST),
            "{:?}",
            p.size
        );
        // It is as large as what it paints: 100 points to each side.
        let [x, y] = p.hotspot.map(usize::from);
        assert!(alpha(&p, x + 100, y) > 200 && alpha(&p, x - 100, y) > 200);
        assert!(alpha(&p, x, y) == 0 && alpha(&p, x + 95, y) == 0);
    }
}

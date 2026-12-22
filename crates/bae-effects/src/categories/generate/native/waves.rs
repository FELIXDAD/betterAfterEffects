//! Radio Waves as AE 26.2.1 draws it, measured from its frames (straight
//! shapes and stars within a 64th of a pixel):
//!
//! - A wave's radius grows by 30 pixels a second for each unit of Expansion;
//!   Velocity and Spin are pixels and degrees a second. Without a Frequency
//!   there is one wave.
//! - The stroke lies inside the outline, its corners sharp.
//! - A star's inner corners are the middles of the polygon's edges, moved out
//!   by Star Depth. Curve Size cuts the corners, up to the middles of their
//!   edges; Curvyness shortens the handles that lead to the corner.
//! - A mask's points are measured from the middle of the layer; the furthest
//!   is at the radius.
//! - The fade-out takes no longer than the wave lives.
//! - Reflected waves turn round at the layer's edges, and what reaches past an
//!   edge comes back in.
use super::*;
use bae_model::Time;
use bae_render::effect::{LayerDependency, MaskSelect};
use glam::DVec2;
use std::f64::consts::TAU;

pub(super) struct RadioWaves {
    pub(super) def: EffectDef,
}
const MAX_WAVES: usize = 512;
/// Points of outlines, two to a uniform vector.
const MAX_POINTS: usize = 256;
const POINTS_AT: usize = 176;
const WAVES_AT: usize = POINTS_AT + MAX_POINTS * 8;
pub(super) const PASS: Pass = Pass {
    label: "bae.effects.radio-waves",
    shader: bae_gpu::wgsl!("waves.wgsl"),
    bytes: (WAVES_AT + 48 * MAX_WAVES) as u32,
};
/// Pixels a second for each unit of Expansion.
const EXPANSION: f64 = 30.;

/// The outline of every wave, one unit in radius.
struct Outline {
    /// For a polygon the edges from the middle of a tip to the middle of the
    /// next corner, and for a star from there to the next tip: with straight
    /// corners first, then with each of `SEGMENTS`.
    points: Vec<DVec2>,
    /// The tips stick out, and the corners between them.
    convex: [bool; 2],
    /// How far a curved corner's handles stand off its chord, at most.
    corner: f64,
    /// How far from its middle it reaches, and how near it comes.
    reach: f64,
    near: f64,
}

/// How near the lines between `points` come to the middle.
fn nearest(points: impl Iterator<Item = (DVec2, DVec2)>) -> f64 {
    points
        .map(|(a, b)| {
            let edge = b - a;
            let t = -a.dot(edge) / edge.length_squared().max(1e-24);
            (a + edge * t.clamp(0., 1.)).length()
        })
        .fold(1., f64::min)
}

/// Segments AE draws a curved corner with: twice as many once its handles
/// stand off by more than `OFF` × their square pixels.
const SEGMENTS: [usize; 3] = [8, 16, 32];
const OFF: f64 = 0.29;

impl Outline {
    fn polygon(v: Params<'_>) -> Self {
        let sides = v.f(8).round().max(3.);
        let star = v.b(14);
        let (size, handle) = (v.f(10).clamp(0., 1.), 1. - 0.9 * v.f(12).clamp(0., 1.));
        let step = TAU / sides;
        // The corners from the one before the first tip on.
        let tip = |i: f64| DVec2::from_angle(step * i);
        let corners: Vec<DVec2> = if star {
            let between = |i: f64| (tip(i) + tip(i + 1.)) * 0.5 * (1. + v.f(16));
            vec![between(-1.), tip(0.), between(0.), tip(1.), between(1.)]
        } else {
            (-1..=2).map(|i| tip(f64::from(i))).collect()
        };
        let curve = |c: &[DVec2]| {
            let start = c[1].lerp(c[0], size / 2.);
            let end = c[1].lerp(c[2], size / 2.);
            [start, start.lerp(c[1], handle), end.lerp(c[1], handle), end]
        };
        let off = |[a, b, _, d]: [DVec2; 4]| (d - a).normalize_or_zero().perp_dot(b - a).abs();
        let convex = |c: &[DVec2]| (c[1] - c[0]).perp_dot(c[2] - c[1]) > 0.;
        let mut points = Vec::new();
        let counts = if size > 0. { &SEGMENTS[..] } else { &[] };
        for segments in std::iter::once(0).chain(counts.iter().copied()) {
            for c in corners.windows(4) {
                if segments == 0 {
                    points.extend([c[1], c[2]]);
                    continue;
                }
                let at = |[a, b, c, d]: [DVec2; 4], i: usize| {
                    let t = i as f64 / segments as f64;
                    let s = 1. - t;
                    a * s * s * s + b * 3. * s * s * t + c * 3. * s * t * t + d * t * t * t
                };
                // AE leaves out a corner's last point.
                let (from, to) = (curve(&c[..3]), curve(&c[1..]));
                points.extend((segments / 2..segments).map(|i| at(from, i)));
                points.extend((0..=segments / 2).map(|i| at(to, i)));
            }
        }
        Self {
            near: nearest(points.windows(2).map(|w| (w[0], w[1]))),
            points,
            convex: [convex(&corners[..3]), convex(&corners[1..4])],
            corner: if size > 0. {
                off(curve(&corners[..3])).max(off(curve(&corners[1..4])))
            } else {
                0.
            },
            reach: corners.iter().map(|c| c.length()).fold(1., f64::max),
        }
    }

    /// Of the mask; `None` without one.
    fn mask(p: &EffectParams<'_>, middle: DVec2) -> Option<Self> {
        let path = bae_render::mask::to_bez_path(&p.mask_paths.first()?.shape);
        let mut points = Vec::new();
        let mut tolerance = 0.05;
        loop {
            points.clear();
            kurbo::flatten(path.elements().iter().copied(), tolerance, |el| {
                if let kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) = el {
                    points.push(DVec2::new(p.x, p.y) - middle);
                }
            });
            if points.len() <= MAX_POINTS {
                break;
            }
            // Of more corners than fit, some.
            if tolerance > 1e3 {
                points.truncate(MAX_POINTS);
                break;
            }
            tolerance *= 2.;
        }
        let far = points.iter().map(|p| p.length()).fold(0., f64::max);
        if !far.is_finite() || far <= 0. {
            return None;
        }
        points.iter_mut().for_each(|p| *p /= far);
        points.dedup_by(|a, b| a.distance(*b) < 1e-6);
        if points.len() > 1 && points[0].distance(points[points.len() - 1]) < 1e-6 {
            points.pop();
        }
        if points.len() < 3 {
            return None;
        }
        // The way round a polygon goes: the inner side is on the same hand.
        let edges = || points.iter().zip(points.iter().cycle().skip(1));
        let near = nearest(edges().map(|(a, b)| (*a, *b)));
        if edges().map(|(a, b)| a.perp_dot(*b)).sum::<f64>() < 0. {
            points.reverse();
        }
        Some(Self {
            points,
            convex: [true; 2],
            corner: 0.,
            reach: 1.,
            near,
        })
    }

    /// Segments of a curved corner at `radius` pixels, and its first point.
    fn curve(&self, radius: f64) -> [f32; 2] {
        if self.corner <= 0. {
            return [0.; 2];
        }
        let off = self.corner * radius;
        let level = SEGMENTS
            .iter()
            .position(|&n| off <= OFF * (n * n) as f64)
            .unwrap_or(SEGMENTS.len() - 1);
        // One part a tip, two for a star.
        let all: usize = 2 + SEGMENTS.iter().map(|n| n + 1).sum::<usize>();
        let parts = self.points.len() / all;
        let before = 2 + SEGMENTS[..level].iter().map(|n| n + 1).sum::<usize>();
        [SEGMENTS[level] as f32, (before * parts) as f32]
    }
}

impl RadioWaves {
    fn births(&self, p: &EffectParams<'_>) -> Vec<Time> {
        let v = Params::new(&self.def, p);
        let time = p.time.as_seconds();
        let (rate, life) = (v.f(34), v.f(56));
        if time < 0. || life <= 0. {
            return Vec::new();
        }
        if rate <= 0. {
            return if time < life {
                vec![Time::ZERO]
            } else {
                Vec::new()
            };
        }
        let last = (time * rate).floor() as i64;
        let first = ((time - life) * rate).ceil().max(0.) as i64;
        (first.max(last - MAX_WAVES as i64 + 1)..=last)
            .map(|i| Time::from_seconds(i as f64 / rate))
            .collect()
    }
}
impl Effect for RadioWaves {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.def
    }
    /// The whole layer, not only what its masks leave of it.
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        input.union(&image_grid::layer_rect(p))
    }
    fn parameter_ids(&self) -> &'static [u32] {
        &[4, 36, 38, 40, 42, 44, 46, 50, 52, 54, 56, 58, 60, 62]
    }
    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        if Params::new(&self.def, p).popup(6) == 1 {
            self.births(p)
                .into_iter()
                .filter(|&t| t != p.time)
                .collect()
        } else {
            Vec::new()
        }
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        if Params::new(&self.def, p).popup(2) == 2 {
            layer_input::dependency(p, 18, true).into_iter().collect()
        } else {
            Vec::new()
        }
    }
    fn path_dependencies(&self, p: &EffectParams<'_>) -> Option<MaskSelect> {
        match (Params::new(&self.def, p).popup(2), p.value(66)) {
            (3, Some(Value::PrimRef(path))) => Some(MaskSelect::One(path.clone())),
            _ => None,
        }
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}
impl TargetEffect for RadioWaves {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.def, p);
        let source = self
            .layer_dependencies(p)
            .first()
            .and_then(|d| target.effect_layer(d))
            .cloned();
        let rect = if p.layer_bounds.is_empty() {
            input.rect
        } else {
            image_grid::layer_rect(p)
        };
        let size = DVec2::new(f64::from(rect.width()), f64::from(rect.height()));
        let kind = v.popup(2);
        let outline = match kind {
            1 => Some(Outline::polygon(v)),
            2 => Some(Outline {
                points: Vec::new(),
                convex: [true; 2],
                corner: 0.,
                reach: 1.,
                near: 0.,
            }),
            _ => Outline::mask(p, size / p.scale / 2.),
        };
        let mut u = UniformWriter::with_size(PASS.bytes as usize);
        let mut count = 0;
        // Waves at one place, each smaller than the one before (`order`).
        let mut last: Option<([f32; 2], f64)> = None;
        let mut ordered = true;
        let mut widest = 0f64;
        let births = if outline.is_some() {
            self.births(p)
        } else {
            Vec::new()
        };
        let outline = outline.unwrap_or_else(|| Outline::polygon(v));
        for birth in births {
            let at = v.at_time(birth);
            let age = (p.time - birth).as_seconds().max(0.);
            let radius = at.f(36) * EXPANSION * age * p.scale;
            let life = at.f(56);
            let fade_in = at.f(58);
            let fade = if fade_in > 0. { age / fade_in } else { 1. }.min(1.)
                * match at.f(60).min(life) {
                    out if out > 0. => ((life - age) / out).clamp(0., 1.),
                    _ => 1.,
                };
            if radius <= 0. || age >= life || fade <= 0. {
                continue;
            }
            let index = WAVES_AT + count * 48;
            count += 1;
            let mut origin = point(at, 4);
            let direction = at.f(42).to_radians();
            for (i, delta) in [direction.sin(), -direction.cos()].into_iter().enumerate() {
                origin[i] += (delta * at.f(40) * age * p.scale) as f32;
                if at.b(62) {
                    let limit = size[i].max(1.) as f32;
                    origin[i] = limit - (origin[i].rem_euclid(2. * limit) - limit).abs();
                }
            }
            let width = at.f(50) + (at.f(52) - at.f(50)) * (age / life).min(1.);
            let [segments, first] = outline.curve(radius);
            ordered &= last.is_none_or(|(place, larger)| place == origin && radius <= larger);
            last = Some((origin, radius));
            widest = widest.max(width * p.scale);
            u.f32s(index, &origin)
                .f32(index + 8, radius as f32)
                .f32(
                    index + 12,
                    ((at.f(38) + at.f(44) * age).to_radians()) as f32,
                )
                .f32s(index + 16, &color(at, 46))
                .f32s(
                    index + 32,
                    &[
                        (at.f(54) * fade) as f32,
                        (width * p.scale) as f32,
                        segments,
                        first,
                    ],
                );
        }
        u.f32s(
            80,
            &[
                count as f32,
                kind as f32,
                v.f(8).round().max(3.) as f32,
                v.popup(48) as f32,
            ],
        );
        let star = kind == 1 && v.b(14);
        // Hundreds of waves of a mask of many points go in bands: one pass
        // must not hold up the GPU for long (Windows resets it after two
        // seconds).
        let heavy = kind == 3 && count * outline.points.len() > 10_000;
        u.f32s(
            96,
            &[
                f32::from(u8::from(star) + 2 * u8::from(v.b(62))),
                f32::from(outline.convex[0]),
                f32::from(outline.convex[1]),
                v.f(64).round().clamp(1., 16.) as f32,
            ],
        );
        u.f32s(112, &point(v, 20))
            .f32(120, v.popup(22) as f32)
            .f32(124, v.f(26) as f32 / 255.);
        u.f32s(
            128,
            &[
                v.f(28) as f32 * p.scale as f32,
                outline.reach as f32,
                v.f(32) as f32,
                f32::from(v.b(24)),
            ],
        );
        u.f32s(
            144,
            &[
                size.x as f32,
                size.y as f32,
                outline.points.len() as f32,
                outline.near as f32,
            ],
        );
        let ordered = ordered && kind != 2 && count > 0 && !v.b(62);
        u.f32s(160, &[f32::from(ordered), widest as f32]);
        let points = |u: &mut UniformWriter| {
            for (i, point) in outline.points.iter().enumerate() {
                u.f32s(POINTS_AT + i * 8, &[point.x as f32, point.y as f32]);
            }
        };
        points(&mut u);
        // A mask of many points: first roughly how deep everything is in it.
        let map = if kind == 3 && count > 0 {
            let mut grid = UniformWriter::with_size(PASS.bytes as usize);
            grid.f32(84, 4.).f32(152, outline.points.len() as f32);
            points(&mut grid);
            let square = IRect::from_size(512, 512);
            Some(PASS.encode(target, p, [input, input], square, grid)?)
        } else {
            source
        };
        let images = [input, map.as_ref().unwrap_or(input)];
        if !heavy {
            return PASS.encode(target, p, images, roi, u);
        }
        let grid = image_grid::grid_scale(p, input);
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let step = (roi.height() / 16).max(32) as usize;
        for y in (roi.y0..roi.y1).step_by(step) {
            let band = IRect::new(roi.x0, y, roi.x1, (y + step as i32).min(roi.y1));
            let mut u = u.clone();
            u.f32(172, (y - roi.y0) as f32);
            PASS.encode_into(target, grid, images, band, u, &out)?;
        }
        Ok(out)
    }
}

//! AE 26's layer outlines in the Composition viewer (measured in AE 26.2 at
//! 25 % and 50 %):
//!
//! - The layer the Selection or Rotation tool would pick (not a selected or
//!   locked one; nothing while Alt is held, a layer is dragged or the comp
//!   plays), and the layers a marquee is about to select, get a mark at each
//!   corner of their bounds: 1 pt lines in the label color along both
//!   edges, each 17.5 % of the bounds' longer side on screen (they meet on
//!   short edges), over everything.
//! - Null layers are outlined dotted in their label color, and so are the
//!   parts of every other layer outside the comp (on the pasteboard): 1 pt
//!   on, 1 pt off. A selected layer gets the corner marks there too.

use bae_anim::EvaluatedComp;
use bae_anim::glam::DMat4;
use bae_model::{LayerKind, PrimPath};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, vec2};

use crate::render::{self, Affine, View};

/// The corner marks' length: this share of the bounds' longer side.
const MARK: f32 = 0.175;

/// The corner marks of `quad` (screen corners, in order): per corner, the
/// end of the mark along the previous edge, the corner, the end along the
/// next edge.
pub(super) fn marks(quad: &[Pos2; 4]) -> [[Pos2; 3]; 4] {
    let longest = (0..4)
        .map(|i| quad[i].distance(quad[(i + 1) % 4]))
        .fold(0.0, f32::max);
    let reach = MARK * longest;
    let along = |from: Pos2, to: Pos2| {
        let len = from.distance(to);
        if len <= 0.0 {
            from
        } else {
            from + (to - from) * (reach.min(len / 2.0) / len)
        }
    };
    std::array::from_fn(|i| {
        let c = quad[i];
        [along(c, quad[(i + 3) % 4]), c, along(c, quad[(i + 1) % 4])]
    })
}

/// The corner marks of `quad` in `color`.
pub(super) fn paint_marks(painter: &Painter, quad: &[Pos2; 4], color: Color32) {
    let stroke = Stroke::new(1.0, color);
    for m in marks(quad) {
        painter.add(Shape::line(m.to_vec(), stroke));
    }
}

/// The corner marks of `layer`'s bounds (nothing without bounds).
pub(super) fn paint_layer_marks(
    painter: &Painter,
    layer: &bae_anim::EvaluatedLayer,
    view: &View,
    color: Color32,
) {
    if let Some(q) = render::bounds_quad(layer, view, &Affine::new(DMat4::IDENTITY)) {
        paint_marks(painter, &q, color);
    }
}

/// Dotted outlines of the null layers and of the parts of the other layers
/// outside `comp_rect` (the comp on screen); the corner marks of the
/// `selected` ones there. `color` gives a layer's outline color.
pub(super) fn paint_outlines(
    painter: &Painter,
    comp: &EvaluatedComp,
    view: &View,
    comp_rect: Rect,
    selected: &[PrimPath],
    color: impl Fn(&PrimPath) -> Color32,
) {
    let outer = Affine::new(DMat4::IDENTITY);
    let dots = Dots::new(painter);
    let mut mesh = egui::Mesh::with_texture(dots.texture);
    let mut solid = Vec::new();
    let selected = crate::common::PathSet::new(selected);
    for l in comp
        .layers
        .iter()
        .filter(|l| l.visible && !matches!(l.kind, LayerKind::Camera | LayerKind::Light))
    {
        let Some(q) = render::bounds_quad(l, view, &outer) else {
            continue;
        };
        // Looked up for the layers drawn only (most lie inside the comp).
        let mut c = None;
        let mut c = || *c.get_or_insert_with(|| color(&l.path));
        let null = l.kind == LayerKind::Null;
        let mut outside = false;
        for i in 0..4 {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            if null {
                dots.add(&mut mesh, a, b, c());
                continue;
            }
            for [a, b] in outside_parts(a, b, comp_rect) {
                outside = true;
                dots.add(&mut mesh, a, b, c());
            }
        }
        if outside && selected.contains(&l.path) {
            let c = c();
            let stroke = Stroke::new(1.0, c);
            for m in marks(&q) {
                for [a, b] in [[m[0], m[1]], [m[1], m[2]]] {
                    for part in outside_parts(a, b, comp_rect) {
                        solid.push(Shape::line_segment(part, stroke));
                    }
                }
            }
        }
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
    painter.extend(solid);
}

/// The pieces of segment `a`–`b` outside `r` (at most two).
pub(super) fn outside_parts(a: Pos2, b: Pos2, r: Rect) -> Vec<[Pos2; 2]> {
    // Liang–Barsky: the part of the segment inside `r` is t0..t1.
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    let mut inside = true;
    for (p, q) in [
        (-d.x, a.x - r.left()),
        (d.x, r.right() - a.x),
        (-d.y, a.y - r.top()),
        (d.y, r.bottom() - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                inside = false;
            }
            continue;
        }
        let t = q / p;
        if p < 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
    }
    let at = |t: f32| a + d * t;
    if !inside || t0 >= t1 {
        return vec![[a, b]];
    }
    let mut out = Vec::new();
    // Ignore slivers of rounding (an edge lying on the comp's edge).
    if t0 * d.length() > 0.01 {
        out.push([a, at(t0)]);
    }
    if (1.0 - t1) * d.length() > 0.01 {
        out.push([at(t1), b]);
    }
    out
}

/// 1 pt on, 1 pt off: quads over a repeating two-texel texture, one per
/// segment however long it is.
struct Dots {
    texture: egui::TextureId,
}

impl Dots {
    fn new(painter: &Painter) -> Self {
        let ctx = painter.ctx();
        let id = egui::Id::new("bae.viewer.dots");
        let handle = match ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
            Some(h) => h,
            None => {
                let image =
                    egui::ColorImage::new([2, 1], vec![Color32::WHITE, Color32::TRANSPARENT]);
                let h = ctx.load_texture(
                    "bae.viewer.dots",
                    image,
                    egui::TextureOptions::NEAREST_REPEAT,
                );
                ctx.data_mut(|d| d.insert_temp(id, h.clone()));
                h
            }
        };
        Self {
            texture: handle.id(),
        }
    }

    /// A dotted 1 pt line from `a` to `b`. The dots follow the screen's
    /// grid (along x for flat lines, y for steep ones), so they stay put
    /// while an edge is clipped.
    fn add(&self, mesh: &mut egui::Mesh, a: Pos2, b: Pos2, color: Color32) {
        let d = b - a;
        let len = d.length();
        if len <= 0.0 {
            return;
        }
        let n = vec2(-d.y, d.x) * (0.5 / len);
        let flat = d.x.abs() >= d.y.abs();
        let u = |p: Pos2| if flat { p.x } else { p.y } / 2.0;
        let base = mesh.vertices.len() as u32;
        for (p, v) in [(a - n, 0.0), (b - n, 0.0), (b + n, 1.0), (a + n, 1.0)] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: p,
                uv: egui::pos2(u(p), v),
                color,
            });
        }
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn marks_are_a_share_of_the_longer_side_and_meet_on_short_edges() {
        // 300 × 200 pt: 52.5 pt marks along both edges.
        let q = [
            pos2(0.0, 0.0),
            pos2(300.0, 0.0),
            pos2(300.0, 200.0),
            pos2(0.0, 200.0),
        ];
        let near = |a: [Pos2; 3], b: [Pos2; 3]| (0..3).all(|i| a[i].distance(b[i]) < 1e-3);
        let m = marks(&q);
        assert!(near(
            m[0],
            [pos2(0.0, 52.5), pos2(0.0, 0.0), pos2(52.5, 0.0)]
        ));
        assert!(near(
            m[2],
            [pos2(300.0, 147.5), pos2(300.0, 200.0), pos2(247.5, 200.0)]
        ));
        // 500 × 50: the marks along the short edges meet in the middle.
        let q = [
            pos2(0.0, 0.0),
            pos2(500.0, 0.0),
            pos2(500.0, 50.0),
            pos2(0.0, 50.0),
        ];
        let m = marks(&q);
        assert!(near(
            m[0],
            [pos2(0.0, 25.0), pos2(0.0, 0.0), pos2(87.5, 0.0)]
        ));
    }

    #[test]
    fn outside_parts_of_a_segment() {
        let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
        // Crossing the left edge.
        assert_eq!(
            outside_parts(pos2(-50.0, 10.0), pos2(50.0, 10.0), r),
            [[pos2(-50.0, 10.0), pos2(0.0, 10.0)]]
        );
        // Through the comp: both ends.
        assert_eq!(
            outside_parts(pos2(-50.0, 10.0), pos2(150.0, 10.0), r),
            [
                [pos2(-50.0, 10.0), pos2(0.0, 10.0)],
                [pos2(100.0, 10.0), pos2(150.0, 10.0)]
            ]
        );
        // Inside, outside.
        assert!(outside_parts(pos2(10.0, 10.0), pos2(90.0, 90.0), r).is_empty());
        assert_eq!(
            outside_parts(pos2(-10.0, -10.0), pos2(-10.0, 50.0), r),
            [[pos2(-10.0, -10.0), pos2(-10.0, 50.0)]]
        );
    }
}

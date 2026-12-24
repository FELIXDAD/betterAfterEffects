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

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Weak};

use bae_anim::glam::{DMat4, DVec2};
use bae_anim::{EvaluatedComp, EvaluatedLayer};
use bae_model::{LayerKind, PrimPath, Stage};
use bae_ui::theme;
use egui::epaint::Vertex;
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, vec2};

use super::prefs::ViewerPrefs;
use crate::common::{self, PathSet};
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
/// outside the comp, as drawn last: only those of layers that changed since are
/// worked out again.
#[derive(Default)]
pub(super) struct Outlines {
    of: Option<Of>,
    /// The comp they are of.
    comp: Weak<EvaluatedComp>,
    /// Its path and the revision its layers' label colors are of.
    colored: Option<(PrimPath, u64)>,
    /// Not with a guess of how large a text is.
    settled: bool,
    layers: Vec<Known>,
    /// Quads of four vertices, in the order of the layers.
    mesh: Arc<Mesh>,
    /// How many layers were worked out so far.
    #[cfg(test)]
    pub(super) worked_out: usize,
}

/// What all outlines depend on.
#[derive(PartialEq)]
struct Of {
    view: View,
    /// The comp on screen.
    comp_rect: Rect,
    /// The color for each label.
    colors: [Color32; 17],
}

/// What a layer's outline depends on besides: with the same it is the same.
#[derive(PartialEq)]
struct Look {
    null: bool,
    three_d: bool,
    bounds: (DVec2, DVec2),
    world: DMat4,
}

struct Known {
    path: PrimPath,
    look: Option<Look>,
    /// Asked for when something of it is drawn (most layers lie inside the comp).
    color: Option<Color32>,
    /// Its part of the mesh's vertices.
    vertices: Range<usize>,
}

impl Look {
    /// `None` for a layer without an outline.
    fn of(layer: &EvaluatedLayer) -> Option<Self> {
        if !layer.visible || matches!(layer.kind, LayerKind::Camera | LayerKind::Light) {
            return None;
        }
        Some(Self {
            null: layer.kind == LayerKind::Null,
            three_d: render::is_3d(layer),
            bounds: render::layer_bounds(layer)?,
            world: layer.world_matrix,
        })
    }

    fn draw(&self, of: &Of, mut color: impl FnMut() -> Color32, out: &mut Vec<Vertex>) {
        let world = Affine::new(self.world);
        let Some(q) = render::quad(self.bounds, &world, &of.view, self.three_d) else {
            return;
        };
        if self.null {
            for i in 0..4 {
                dot(out, q[i], q[(i + 1) % 4], color());
            }
        } else if !q.iter().all(|p| of.comp_rect.contains(*p)) {
            for i in 0..4 {
                for [a, b] in outside_parts(q[i], q[(i + 1) % 4], of.comp_rect) {
                    dot(out, a, b, color());
                }
            }
        }
    }
}

impl Outlines {
    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        stage: &Stage,
        comp: &Arc<EvaluatedComp>,
        view: &View,
        comp_rect: Rect,
        prefs: &ViewerPrefs,
    ) {
        let texture = dots_texture(painter);
        let label = |i| prefs.handle_color(theme::label_color(i));
        let of = Of {
            view: *view,
            comp_rect,
            colors: std::array::from_fn(label),
        };
        // The layers with another label color since.
        let recolored = match (&self.of, &self.colored) {
            (Some(was), Some((path, at))) if was.colors == of.colors && *path == comp.path => {
                common::changed_layers(stage, path, *at, |attr| attr == "label")
            }
            _ => None,
        };
        let recolored: Option<Vec<PrimPath>> = recolored.map(|l| l.into_iter().collect());
        self.colored = Some((comp.path.clone(), stage.revision()));
        let anew = self.of.as_ref() != Some(&of) || self.mesh.texture_id != texture;
        self.of = Some(of);
        let same_comp = std::ptr::eq(self.comp.as_ptr(), Arc::as_ptr(comp));
        let same_colors = recolored.as_ref().is_some_and(Vec::is_empty);
        if anew || !same_comp || !same_colors || !self.settled {
            self.follow(stage, comp, texture, anew, recolored.as_deref());
            #[cfg(test)]
            self.compare_with_all_anew(stage, comp);
        }
        if !self.mesh.is_empty() {
            painter.add(Shape::Mesh(self.mesh.clone()));
        }
    }

    /// Works out what changed, all of them with `anew`. The layers keep their
    /// colors but for `recolored` (`None`: all of them may have another).
    fn follow(
        &mut self,
        stage: &Stage,
        comp: &Arc<EvaluatedComp>,
        texture: egui::TextureId,
        anew: bool,
        recolored: Option<&[PrimPath]>,
    ) {
        let Some(of) = &self.of else { return };
        let recolored = recolored.map(PathSet::new);
        let was = std::mem::take(&mut self.layers);
        let mut mesh = Arc::unwrap_or_clone(std::mem::take(&mut self.mesh));
        let drawn = std::mem::take(&mut mesh.vertices);
        mesh.texture_id = texture;
        mesh.vertices.reserve(drawn.len());
        self.layers.reserve(comp.layers.len());
        // Which of them is expected next, and where the others are.
        let mut next = 0;
        let mut places: Option<HashMap<&PrimPath, usize>> = None;
        let ((), estimated) = render::estimates_text(|| {
            for l in &comp.layers {
                let at = match was.get(next) {
                    Some(k) if k.path == l.path => Some(next),
                    _ => {
                        let all = || was.iter().enumerate().map(|(i, k)| (&k.path, i)).collect();
                        places.get_or_insert_with(all).get(&l.path).copied()
                    }
                };
                next = at.map_or(next, |at| at + 1);
                let look = Look::of(l);
                let keeps_color = recolored.as_ref().is_some_and(|r| !r.contains(&l.path));
                let known = at.map(|at| &was[at]).filter(|_| keeps_color);
                let mut color = known.and_then(|k| k.color);
                let first = mesh.vertices.len();
                match known.filter(|k| !anew && k.look == look) {
                    Some(k) => mesh.vertices.extend_from_slice(&drawn[k.vertices.clone()]),
                    None => {
                        #[cfg(test)]
                        {
                            self.worked_out += 1;
                        }
                        let label = || super::layer_label(stage, &l.path);
                        let color = || {
                            *color.get_or_insert_with(|| {
                                of.colors.get(label()).copied().unwrap_or(of.colors[0])
                            })
                        };
                        if let Some(look) = &look {
                            look.draw(of, color, &mut mesh.vertices);
                        }
                    }
                }
                self.layers.push(Known {
                    path: l.path.clone(),
                    look,
                    color,
                    vertices: first..mesh.vertices.len(),
                });
            }
        });
        // The same two triangles for each quad.
        let quads = mesh.vertices.len() / 4;
        mesh.indices.truncate(quads * 6);
        for quad in mesh.indices.len() / 6..quads {
            let at = 4 * quad as u32;
            (mesh.indices).extend_from_slice(&[at, at + 1, at + 2, at, at + 2, at + 3]);
        }
        self.mesh = Arc::new(mesh);
        self.comp = Arc::downgrade(comp);
        self.settled = !estimated;
    }

    /// In every test that shows a comp: what is kept is what it would be from the start.
    #[cfg(test)]
    fn compare_with_all_anew(&self, stage: &Stage, comp: &Arc<EvaluatedComp>) {
        let of = self.of.as_ref().map(|of| Of {
            view: of.view,
            comp_rect: of.comp_rect,
            colors: of.colors,
        });
        let mut all = Self {
            of,
            ..Self::default()
        };
        all.follow(stage, comp, self.mesh.texture_id, true, None);
        assert!(!all.settled || !self.settled || all.mesh == self.mesh);
    }
}

/// The corner marks of the `selected` layers outside `comp_rect` (the comp on
/// screen). `color` gives a layer's outline color.
pub(super) fn paint_selected_outside(
    painter: &Painter,
    comp: &EvaluatedComp,
    view: &View,
    comp_rect: Rect,
    selected: &[PrimPath],
    color: impl Fn(&PrimPath) -> Color32,
) {
    if selected.is_empty() {
        return;
    }
    let mut solid = Vec::new();
    for l in common::layers_in(comp, selected) {
        let Some(look) = Look::of(l).filter(|look| !look.null) else {
            continue;
        };
        let world = Affine::new(look.world);
        let Some(q) = render::quad(look.bounds, &world, view, look.three_d) else {
            continue;
        };
        if q.iter().all(|p| comp_rect.contains(*p)) {
            continue;
        }
        let stroke = Stroke::new(1.0, color(&l.path));
        for m in marks(&q) {
            for [a, b] in [[m[0], m[1]], [m[1], m[2]]] {
                let parts = outside_parts(a, b, comp_rect);
                solid.extend(parts.map(|part| Shape::line_segment(part, stroke)));
            }
        }
    }
    painter.extend(solid);
}

/// The pieces of segment `a`–`b` outside `r` (at most two).
pub(super) fn outside_parts(a: Pos2, b: Pos2, r: Rect) -> impl Iterator<Item = [Pos2; 2]> {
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
    let parts = if !inside || t0 >= t1 {
        [Some([a, b]), None]
    } else {
        // Ignore slivers of rounding (an edge lying on the comp's edge).
        let len = d.length();
        [
            (t0 * len > 0.01).then(|| [a, at(t0)]),
            ((1.0 - t1) * len > 0.01).then(|| [at(t1), b]),
        ]
    };
    parts.into_iter().flatten()
}

/// 1 pt on, 1 pt off: the repeating two-texel texture of the quads, one per
/// segment however long it is.
fn dots_texture(painter: &Painter) -> egui::TextureId {
    let ctx = painter.ctx();
    let id = egui::Id::new("bae.viewer.dots");
    if let Some(known) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return known.id();
    }
    let handle = ctx.load_texture(
        "bae.viewer.dots",
        egui::ColorImage::new([2, 1], vec![Color32::WHITE, Color32::TRANSPARENT]),
        egui::TextureOptions::NEAREST_REPEAT,
    );
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    handle.id()
}

/// The quad of a dotted 1 pt line from `a` to `b`. The dots follow the
/// screen's grid (along x for flat lines, y for steep ones), so they stay put
/// while an edge is clipped.
fn dot(out: &mut Vec<Vertex>, a: Pos2, b: Pos2, color: Color32) {
    let d = b - a;
    let len = d.length();
    if len <= 0.0 {
        return;
    }
    let n = vec2(-d.y, d.x) * (0.5 / len);
    let flat = d.x.abs() >= d.y.abs();
    let corner = |p: Pos2, v: f32| Vertex {
        pos: p,
        uv: egui::pos2(if flat { p.x } else { p.y } / 2.0, v),
        color,
    };
    out.extend_from_slice(&[
        corner(a - n, 0.0),
        corner(b - n, 0.0),
        corner(b + n, 1.0),
        corner(a + n, 1.0),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn outside_parts(a: Pos2, b: Pos2, r: Rect) -> Vec<[Pos2; 2]> {
        super::outside_parts(a, b, r).collect()
    }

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

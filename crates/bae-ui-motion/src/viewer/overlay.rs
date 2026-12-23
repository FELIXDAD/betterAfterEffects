//! Viewer overlays for layer-local mask and shape paths.

use bae_anim::EvaluatedComp;
use bae_anim::glam::{DMat4, DVec2, DVec3};
use bae_model::{BezierPath, PrimPath, Stage, Value};
use bae_motion::query;
use egui::{Color32, Painter, Pos2, Shape, Stroke};

use crate::render::View;

/// Draw the wireframes of visible component layers in a collapsed composition:
/// where the pre-comps around them (`outer`) place 3D layers, and where they
/// place 2D ones (`flat`, also under a 3D pre-comp layer).
pub(super) fn precomp_bounds(
    painter: &Painter,
    layer: &bae_anim::EvaluatedLayer,
    view: &View,
    outer: &crate::render::Affine,
    flat: &crate::render::Affine,
    color: Color32,
) {
    if !layer.switches.collapse_transformation {
        return;
    }
    let bae_anim::LayerSource::Comp {
        nested: Some(comp), ..
    } = &layer.source
    else {
        return;
    };
    let outer = outer.then(&layer.world_matrix);
    let flat = flat.then(&layer.flat_matrix);
    for child in comp.layers.iter().filter(|l| {
        l.visible
            && !matches!(
                l.kind,
                bae_model::LayerKind::Camera | bae_model::LayerKind::Light
            )
    }) {
        let three_d = crate::render::is_3d(child);
        let place = if three_d { &outer } else { &flat };
        if let Some(quad) = crate::render::projected_bounds(child, view, place, three_d) {
            painter.add(Shape::closed_line(quad.to_vec(), Stroke::new(1.0, color)));
        }
        precomp_bounds(painter, child, view, &outer, &flat, color);
    }
}

/// Screen position of a point in a layer's space.
pub(super) fn to_screen(view: &View, m: &DMat4, p: [f64; 2]) -> Pos2 {
    let w = m.project_point3(DVec3::new(p[0], p[1], 0.0));
    view.to_screen(DVec2::new(w.x, w.y))
}

/// `path` (in the space `m` maps to comp space) as lines on the screen: as few as can be, and
/// straight where the path is, for every selected layer has its paths drawn in every frame.
pub(crate) fn path_shapes(path: &BezierPath, m: &DMat4, view: &View, stroke: Stroke) -> Vec<Shape> {
    let n = path.vertices.len();
    if n == 0 || !path.is_consistent() {
        return Vec::new();
    }
    let segments = if path.closed { n } else { n - 1 };
    let mut points = Vec::with_capacity(n);
    let mut from = to_screen(view, m, path.vertices[0]);
    points.push(from);
    for i in 0..segments {
        let j = (i + 1) % n;
        let to = to_screen(view, m, path.vertices[j]);
        let (out, back) = (path.out_tangents[i], path.in_tangents[j]);
        if out != [0.0; 2] || back != [0.0; 2] {
            let add = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
            let c = to_screen(view, m, add(path.vertices[i], out));
            let d = to_screen(view, m, add(path.vertices[j], back));
            flatten([from, c, d, to], &mut points);
        }
        points.push(to);
        from = to;
    }
    if path.closed {
        points.pop();
    }
    // The corners of a line are pointed, and the point of a sharp one is far off: a line ends
    // there and another begins.
    let n = points.len();
    let sharp = |&k: &usize| {
        let [a, b, c] = [k + n - 1, k, k + 1].map(|k| points[k % n]);
        (b - a).dot(c - b) < 0.0
    };
    let mut ends: Vec<usize> = match path.closed {
        true => (0..n).filter(sharp).collect(),
        false => (1..n.max(2) - 1).filter(sharp).collect(),
    };
    match (path.closed, ends.first().copied()) {
        (true, None) => return vec![Shape::closed_line(points, stroke)],
        (false, None) => return vec![Shape::line(points, stroke)],
        // Around to where the first begins.
        (true, Some(first)) => ends.push(first + n),
        (false, Some(_)) => {
            ends.insert(0, 0);
            ends.push(n - 1);
        }
    }
    let line = |from: usize, to: usize| (from..=to).map(|k| points[k % n]).collect();
    (ends.windows(2))
        .map(|e| Shape::line(line(e[0], e[1]), stroke))
        .collect()
}

/// Points between the ends of a curve, close enough that a line through them is nowhere more than
/// a tenth of a pixel off.
fn flatten(curve: [Pos2; 4], out: &mut Vec<Pos2>) {
    let [a, b, c, d] = curve.map(Pos2::to_vec2);
    let bend = (a - 2.0 * b + c).length().max((b - 2.0 * c + d).length());
    // (Half the second derivative, 6 * `bend` at most, over 4 n^2.)
    let steps = (0.75 * bend / 0.1).sqrt().ceil().clamp(1.0, 200.0);
    for i in 1..steps as usize {
        let t = i as f32 / steps;
        let u = 1.0 - t;
        let at = u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
        out.push(at.to_pos2());
    }
}

/// A mask's outline color (its `color` attribute).
pub(crate) fn mask_color(stage: &Stage, mask: &PrimPath) -> Color32 {
    let c = stage
        .prim(mask)
        .and_then(|v| query::static_value(&v, "color"))
        .and_then(|v| match v {
            Value::Color(c) => Some(c),
            _ => None,
        })
        .unwrap_or([1.0, 1.0, 0.0, 1.0]);
    let u = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(u(c[0]), u(c[1]), u(c[2]))
}

/// Show a mask or shape path being edited in the evaluated comp, so the
/// picture follows the drag (#593): the mask's shape, or the Path item's
/// `path` in the layer's contents (copied on write: contents are shared).
pub(crate) fn apply_path_preview(comp: &mut EvaluatedComp, prim: &PrimPath, path: &BezierPath) {
    fn holds(items: &[bae_anim::EvaluatedPrim], prim: &PrimPath) -> bool {
        items
            .iter()
            .any(|i| i.path == *prim || holds(&i.children, prim))
    }
    fn patch(
        items: &mut std::sync::Arc<[bae_anim::EvaluatedPrim]>,
        prim: &PrimPath,
        path: &BezierPath,
    ) -> bool {
        let Some(i) = items
            .iter()
            .position(|item| item.path == *prim || holds(&item.children, prim))
        else {
            return false;
        };
        let item = &mut std::sync::Arc::make_mut(items)[i];
        if item.path != *prim {
            return patch(&mut item.children, prim, path);
        }
        std::sync::Arc::make_mut(&mut item.attrs)
            .insert("path".into(), Value::Bezier(path.clone()));
        true
    }
    for layer in &mut comp.layers {
        if let Some(m) = layer.masks.iter_mut().find(|m| m.path == *prim) {
            m.shape = path.clone();
            return;
        }
        if patch(&mut layer.contents, prim, path) {
            return;
        }
    }
}

/// Mask vertices stay in layer space, including masks used as effect
/// parameters. Embed the camera's plane homography so the same map and its
/// inverse serve the outline, vertex handles and pointer edits.
pub(crate) fn mask_matrix(
    comp: &EvaluatedComp,
    layer: &bae_anim::EvaluatedLayer,
    view: Option<&View>,
) -> DMat4 {
    if !layer.switches.three_d {
        return layer.world_matrix;
    }
    let size = DVec2::new(comp.width.into(), comp.height.into());
    let camera = view
        .and_then(|v| v.camera)
        .map_or_else(|| super::view3d::active_camera(comp, size), |(c, _)| c);
    let h = camera.plane_homography(&layer.world_matrix, size);
    let column = |v: DVec3| bae_anim::glam::DVec4::new(v.x, v.y, 0., v.z);
    DMat4::from_cols(
        column(h.x_axis),
        column(h.y_axis),
        bae_anim::glam::DVec4::Z,
        column(h.z_axis),
    )
}

/// Mask outlines of the selected layers.
pub(super) fn masks(
    painter: &Painter,
    stage: &Stage,
    comp: &EvaluatedComp,
    view: &View,
    selected: &[PrimPath],
) {
    for l in crate::common::layers_in(comp, selected) {
        for m in l
            .masks
            .iter()
            .filter(|m| crate::masks::shown(stage, &l.path, &m.path))
        {
            let stroke = Stroke::new(1.0, mask_color(stage, &m.path));
            painter.extend(path_shapes(
                &m.shape,
                &mask_matrix(comp, l, Some(view)),
                view,
                stroke,
            ));
        }
    }
}

/// A path the pen and vertex tools can edit: a mask of a selected layer, or a
/// Bezier Path in a selected shape layer.
#[derive(Clone, Debug)]
pub(crate) struct EditablePath {
    /// The mask or shape Path prim.
    pub prim: PrimPath,
    /// Its value at the current time, in its own space.
    pub path: BezierPath,
    /// Path space → comp space.
    pub to_comp: DMat4,
    pub color: Color32,
}

impl EditablePath {
    pub fn screen(&self, view: &View, i: usize) -> Pos2 {
        to_screen(view, &self.to_comp, self.path.vertices[i])
    }

    /// Comp space → path space.
    pub fn to_local(&self, p: DVec2) -> [f64; 2] {
        let v = self
            .to_comp
            .inverse()
            .project_point3(DVec3::new(p.x, p.y, 0.0));
        [v.x, v.y]
    }
}

/// Editable paths of the selected layers, topmost layer first: masks, then
/// (with `shapes`, the settings their colors follow) the Bezier paths of shape
/// layers.
pub(crate) fn editable_paths(
    stage: &Stage,
    comp: &EvaluatedComp,
    selected: &[PrimPath],
    shapes: Option<super::prefs::ViewerPrefs>,
    view: Option<&View>,
) -> Vec<EditablePath> {
    let mut out = Vec::new();
    for l in crate::common::layers_in(comp, selected) {
        // A locked mask cannot be selected or edited (AE).
        for m in l.masks.iter().filter(|m| {
            crate::masks::shown(stage, &l.path, &m.path) && !crate::masks::locked(stage, &m.path)
        }) {
            out.push(EditablePath {
                prim: m.path.clone(),
                path: m.shape.clone(),
                to_comp: mask_matrix(comp, l, view),
                color: mask_color(stage, &m.path),
            });
        }
        if let Some(prefs) = shapes
            && l.kind == bae_model::LayerKind::Shape
        {
            let label = stage
                .prim(&l.path)
                .and_then(|v| query::static_value(&v, "label"))
                .and_then(|v| v.as_f64())
                .map_or(8, |v| v as usize);
            let color = prefs.handle_color(bae_ui::theme::label_color(label));
            shape_paths(&l.contents, &l.world_matrix, color, &mut out);
        }
    }
    out
}

pub(super) fn shape_paths(
    items: &[bae_anim::EvaluatedPrim],
    m: &DMat4,
    color: Color32,
    out: &mut Vec<EditablePath>,
) {
    use bae_model::PrimType;
    for item in items {
        match item.prim_type.as_ref() {
            Some(t) if *t == PrimType::PATH => {
                if let Some(Value::Bezier(b)) = item.get("path") {
                    out.push(EditablePath {
                        prim: item.path.clone(),
                        path: b.clone(),
                        to_comp: *m,
                        color,
                    });
                }
            }
            Some(t) if *t == PrimType::SHAPE_GROUP => {
                let gm = *m * crate::render::group_matrix(item);
                shape_paths(&item.children, &gm, color, out);
            }
            // A group's `contents` folder (or an untyped container).
            Some(t) if *t == PrimType::FOLDER => shape_paths(&item.children, m, color, out),
            Some(_) => {}
            None => shape_paths(&item.children, m, color, out),
        }
    }
}

/// Vertex squares (AE: hollow; `filled` ones are selected).
pub(super) fn vertices(painter: &Painter, view: &View, p: &EditablePath, filled: Option<usize>) {
    for i in 0..p.path.vertices.len() {
        let r = egui::Rect::from_center_size(p.screen(view, i), egui::vec2(view.point, view.point));
        if filled == Some(i) {
            painter.rect_filled(r, 0.0, p.color);
        } else {
            painter.rect_filled(r, 0.0, Color32::from_black_alpha(160));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, p.color), egui::StrokeKind::Middle);
        }
    }
}

/// What the pointer is over on an editable path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PathHit {
    Vertex { path: usize, index: usize },
    Segment { path: usize, segment: usize, t: f64 },
}

/// Pick radius of vertices and segments, points.
const VERTEX_PICK: f32 = 5.0;
const SEGMENT_PICK: f32 = 4.0;

/// The vertex (first) or segment of `paths` under `pos`.
pub(crate) fn hit(paths: &[EditablePath], view: &View, pos: Pos2) -> Option<PathHit> {
    for (pi, p) in paths.iter().enumerate() {
        for i in 0..p.path.vertices.len() {
            if p.screen(view, i).distance(pos) <= VERTEX_PICK {
                return Some(PathHit::Vertex { path: pi, index: i });
            }
        }
    }
    let mut best: Option<(f32, PathHit)> = None;
    for (pi, p) in paths.iter().enumerate() {
        if !p.path.is_consistent() {
            continue;
        }
        for seg in 0..bae_motion::path::segment_count(&p.path) {
            let at = |t: f64| {
                to_screen(
                    view,
                    &p.to_comp,
                    bae_motion::path::point_at(&p.path, seg, t),
                )
            };
            const N: usize = 32;
            let (mut bt, mut bd) = (0.0, f32::MAX);
            for k in 0..=N {
                let t = k as f64 / N as f64;
                let d = at(t).distance(pos);
                if d < bd {
                    (bt, bd) = (t, d);
                }
            }
            // Refine around the best sample.
            let (mut lo, mut hi) = (
                (bt - 1.0 / N as f64).max(0.0),
                (bt + 1.0 / N as f64).min(1.0),
            );
            for _ in 0..20 {
                let a = lo + (hi - lo) / 3.0;
                let b = hi - (hi - lo) / 3.0;
                if at(a).distance(pos) < at(b).distance(pos) {
                    hi = b;
                } else {
                    lo = a;
                }
            }
            let t = (lo + hi) / 2.0;
            let d = at(t).distance(pos);
            if d <= SEGMENT_PICK && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((
                    d,
                    PathHit::Segment {
                        path: pi,
                        segment: seg,
                        t,
                    },
                ));
            }
        }
    }
    best.map(|(_, h)| h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_is_followed_closely() {
        // A quarter of a circle, to within 0.03 %.
        let (r, k) = (500.0, 500.0 * 0.552_284_7);
        let ends = [Pos2::new(r, 0.0), Pos2::new(0.0, r)];
        let curve = [ends[0], Pos2::new(r, k), Pos2::new(k, r), ends[1]];
        let mut points = vec![ends[0]];
        flatten(curve, &mut points);
        points.push(ends[1]);
        assert!(points.len() < 60, "{}", points.len());
        for pair in points.windows(2) {
            let middle = pair[0] + (pair[1] - pair[0]) / 2.0;
            assert!((middle.to_vec2().length() - r).abs() < 0.25, "{middle:?}");
        }
        let mut straight = Vec::new();
        let [a, d] = ends;
        flatten([a, a + (d - a) / 3.0, a + (d - a) / 1.5, d], &mut straight);
        assert!(straight.is_empty());
    }
}

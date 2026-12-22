//! Editing mask paths with the Selection tool (AE-SHP-044): click a vertex to
//! select it (Shift adds or removes), drag selected vertices, drag a selected
//! vertex's direction handle (a smooth vertex keeps its opposite handle in line),
//! arrow keys nudge and Delete removes selected vertices. Each gesture is one
//! `path.set_vertices` / `path.delete_vertex` (one undo step).

use bae_anim::glam::{DVec2, DVec3};
use bae_model::{BezierPath, PrimPath};
use bae_motion::query::{self, CompInfo};
use bae_ui::PanelContext;
use egui::{Painter, Pos2, Stroke};
use serde_json::json;

use super::overlay::{self, EditablePath};
use crate::render::View;
use crate::session::SharedSession;

/// Selected vertices of one path, and the masks selected whole.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct VertexSelection {
    pub prim: Option<PrimPath>,
    pub indices: Vec<usize>,
    /// Masks selected as a whole: their Timeline rows (AE selects only whole
    /// masks there), read from the session every frame. All their vertices
    /// show selected and move together.
    pub masks: Vec<PrimPath>,
}

impl VertexSelection {
    /// Deselect the vertices (the whole masks are the session's).
    pub fn clear(&mut self) {
        self.prim = None;
        self.indices.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.prim.is_none() || self.indices.is_empty()
    }

    fn has(&self, prim: &PrimPath, i: usize) -> bool {
        self.masks.contains(prim) || self.prim.as_ref() == Some(prim) && self.indices.contains(&i)
    }

    /// The selected vertices of `p`.
    fn of(&self, p: &EditablePath) -> Vec<usize> {
        if self.masks.contains(&p.prim) {
            (0..p.path.vertices.len()).collect()
        } else if self.prim.as_ref() == Some(&p.prim) {
            self.indices.clone()
        } else {
            Vec::new()
        }
    }
}

/// What the pointer is over on the editable paths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    /// A direction handle of a selected vertex.
    Handle {
        path: usize,
        index: usize,
        out: bool,
    },
    Vertex {
        path: usize,
        index: usize,
    },
}

/// The handle (of a selected vertex) or vertex under `pos`.
pub(super) fn hit(
    paths: &[EditablePath],
    sel: &VertexSelection,
    view: &View,
    pos: Pos2,
) -> Option<Hit> {
    for (pi, p) in paths.iter().enumerate() {
        for i in sel.of(p) {
            if i >= p.path.vertices.len() {
                continue;
            }
            for (out, t) in [
                (false, p.path.in_tangents[i]),
                (true, p.path.out_tangents[i]),
            ] {
                if t[0].hypot(t[1]) < 1e-9 {
                    continue;
                }
                let v = p.path.vertices[i];
                let h = overlay::to_screen(view, &p.to_comp, [v[0] + t[0], v[1] + t[1]]);
                if h.distance(pos) <= 5.0 {
                    return Some(Hit::Handle {
                        path: pi,
                        index: i,
                        out,
                    });
                }
            }
        }
    }
    match overlay::hit(paths, view, pos) {
        Some(overlay::PathHit::Vertex { path, index }) => Some(Hit::Vertex { path, index }),
        _ => None,
    }
}

/// A press on a vertex: select it (Shift toggles; an already selected vertex
/// keeps the selection so several can be dragged).
pub(super) fn press_vertex(sel: &mut VertexSelection, prim: &PrimPath, i: usize, shift: bool) {
    if sel.prim.as_ref() != Some(prim) {
        sel.prim = Some(prim.clone());
        sel.indices.clear();
    }
    if shift {
        if let Some(k) = sel.indices.iter().position(|x| *x == i) {
            sel.indices.remove(k);
        } else {
            sel.indices.push(i);
        }
    } else if !sel.indices.contains(&i) {
        sel.indices = vec![i];
    }
}

/// A drag of vertices or a handle.
pub(super) struct PathDrag {
    path: EditablePath,
    now: BezierPath,
    what: Hit,
    indices: Vec<usize>,
    /// Other masks selected whole: they move with the dragged vertices.
    others: Vec<(EditablePath, BezierPath)>,
    start: DVec2,
    /// Guide and grid lines the grabbed vertex snaps to (`(vertical, at)`,
    /// comp pixels) and how near it must come.
    lines: Vec<(bool, f64)>,
    line_snap: f64,
}

impl PathDrag {
    pub fn new(path: EditablePath, what: Hit, sel: &VertexSelection, start: DVec2) -> Self {
        PathDrag {
            now: path.path.clone(),
            indices: sel.of(&path),
            path,
            what,
            others: Vec::new(),
            start,
            lines: Vec::new(),
            line_snap: 0.0,
        }
    }

    /// Move these masks (selected whole) along with a vertex drag.
    pub fn with_others(mut self, others: Vec<EditablePath>) -> Self {
        self.others = others
            .into_iter()
            .filter(|p| p.prim != self.path.prim)
            .map(|p| {
                let now = p.path.clone();
                (p, now)
            })
            .collect();
        self
    }

    /// Snap the grabbed vertex to these guide and grid lines (AE: Snap to
    /// Guides / Grid apply to mask and shape vertices too).
    pub fn with_lines(mut self, lines: Vec<(bool, f64)>, distance: f64) -> Self {
        self.lines = lines;
        self.line_snap = distance;
        self
    }

    /// `d` moved so the grabbed vertex lands on a line within reach, each axis
    /// on its own.
    fn snapped(&self, mut d: DVec2) -> DVec2 {
        let Hit::Vertex { index, .. } = self.what else {
            return d;
        };
        let Some(v) = self.path.path.vertices.get(index) else {
            return d;
        };
        let at = self
            .path
            .to_comp
            .project_point3(DVec3::new(v[0], v[1], 0.0));
        let to = DVec2::new(at.x, at.y) + d;
        for (vertical, value) in [(true, to.x), (false, to.y)] {
            if let Some((_, line)) = self
                .lines
                .iter()
                .filter(|(vv, l)| *vv == vertical && (value - l).abs() <= self.line_snap)
                .min_by(|a, b| (value - a.1).abs().total_cmp(&(value - b.1).abs()))
            {
                if vertical {
                    d.x += line - value;
                } else {
                    d.y += line - value;
                }
            }
        }
        d
    }

    fn local_vector(&self, d: DVec2) -> [f64; 2] {
        local_vector(&self.path, self.start, d)
    }

    /// Follow the pointer (comp space).
    pub fn update(&mut self, p: DVec2, shift: bool) {
        let mut d = p - self.start;
        let base = &self.path.path;
        self.now = base.clone();
        match self.what {
            Hit::Vertex { .. } => {
                if shift {
                    if d.x.abs() > d.y.abs() {
                        d.y = 0.0;
                    } else {
                        d.x = 0.0;
                    }
                }
                let d = self.snapped(d);
                let l = self.local_vector(d);
                for &i in &self.indices {
                    if let Some(v) = self.now.vertices.get_mut(i) {
                        *v = [v[0] + l[0], v[1] + l[1]];
                    }
                }
                for (p, now) in &mut self.others {
                    let l = local_vector(p, self.start, d);
                    *now = p.path.clone();
                    for v in &mut now.vertices {
                        *v = [v[0] + l[0], v[1] + l[1]];
                    }
                }
            }
            Hit::Handle { index, out, .. } => {
                let v = base.vertices[index];
                let (own, other) = if out {
                    (base.out_tangents[index], base.in_tangents[index])
                } else {
                    (base.in_tangents[index], base.out_tangents[index])
                };
                let l = self.local_vector(d);
                let new = [own[0] + l[0], own[1] + l[1]];
                // A smooth vertex (handles in line) keeps the opposite handle in
                // line, with its own length.
                let cross = own[0] * other[1] - own[1] * other[0];
                let dot = own[0] * other[0] + own[1] * other[1];
                let lo = other[0].hypot(other[1]);
                let ln = new[0].hypot(new[1]);
                let smooth = lo > 1e-9
                    && own[0].hypot(own[1]) > 1e-9
                    && dot < 0.0
                    && cross.abs() < 1e-6 * lo.max(1.0) * own[0].hypot(own[1]).max(1.0);
                let opposite =
                    (smooth && ln > 1e-9).then(|| [-new[0] / ln * lo, -new[1] / ln * lo]);
                let _ = v;
                if out {
                    self.now.out_tangents[index] = new;
                    if let Some(o) = opposite {
                        self.now.in_tangents[index] = o;
                    }
                } else {
                    self.now.in_tangents[index] = new;
                    if let Some(o) = opposite {
                        self.now.out_tangents[index] = o;
                    }
                }
            }
        }
    }

    pub fn changed(&self) -> bool {
        self.now != self.path.path
    }

    /// One undo step, for every mask moved.
    pub fn commit(&self, cx: &mut PanelContext<'_>, session: &SharedSession, info: &CompInfo) {
        if self.others.is_empty() {
            set_vertices(cx, session, info, &self.path.prim, &self.now);
            return;
        }
        let group = bae_model::UndoGroup::new();
        for (prim, path) in self.previews() {
            let mut params = vertices_params(cx, session, info, &prim, &path);
            params[bae_model::UNDO_GROUP] = json!(group);
            cx.invoke_with("path.set_vertices", params);
        }
    }

    /// Every path being moved and its value now.
    pub fn previews(&self) -> Vec<(PrimPath, BezierPath)> {
        std::iter::once((self.path.prim.clone(), self.now.clone()))
            .chain(
                self.others
                    .iter()
                    .map(|(p, now)| (p.prim.clone(), now.clone())),
            )
            .collect()
    }

    /// The path being edited, for drawing.
    pub fn preview(&self) -> EditablePath {
        EditablePath {
            path: self.now.clone(),
            ..self.path.clone()
        }
    }

    pub fn prim(&self) -> &PrimPath {
        &self.path.prim
    }
}

pub(super) fn set_vertices(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    info: &CompInfo,
    prim: &PrimPath,
    path: &BezierPath,
) {
    set_vertices_with_edit(cx, session, info, prim, path, None);
}

pub(super) fn edit_only_current_mask(cx: &PanelContext<'_>, prim: &PrimPath) -> bool {
    cx.stage
        .prim(prim)
        .is_some_and(|v| v.is_a(&bae_model::PrimType::MASK))
        && !crate::prefs::current(cx.resources)
            .bool("composition.preserve_constant_vertex_feather_count")
}

/// `d` (comp space) in `p`'s layer space.
fn local_vector(p: &EditablePath, start: DVec2, d: DVec2) -> [f64; 2] {
    // A perspective displacement depends on where the drag started.
    let a = p.to_local(start);
    let b = p.to_local(start + d);
    [b[0] - a[0], b[1] - a[1]]
}

fn vertices_params(
    cx: &PanelContext<'_>,
    session: &SharedSession,
    info: &CompInfo,
    prim: &PrimPath,
    path: &BezierPath,
) -> serde_json::Value {
    let time = session.lock().time(&info.path);
    let mut params = serde_json::to_value(path).unwrap();
    params["path"] = json!(prim);
    params["time"] = json!(query::to_key_time(cx.stage, prim, time));
    params
}

pub(super) fn set_vertices_with_edit(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    info: &CompInfo,
    prim: &PrimPath,
    path: &BezierPath,
    edit: Option<bae_motion::path::MaskTopologyEdit>,
) {
    let mut params = vertices_params(cx, session, info, prim, path);
    if let Some(edit) = edit
        && crate::prefs::current(cx.resources)
            .bool("composition.preserve_constant_vertex_feather_count")
    {
        params["topology"] = json!(edit);
    }
    cx.invoke_with("path.set_vertices", params);
}

/// Delete with vertices selected: remove them (highest index first, one
/// command each; AE keeps at least one vertex).
pub(super) fn delete(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    info: &CompInfo,
    paths: &[EditablePath],
    sel: &VertexSelection,
) -> bool {
    let Some(p) = paths.iter().find(|p| sel.prim.as_ref() == Some(&p.prim)) else {
        return false;
    };
    let mut idx: Vec<usize> = sel
        .indices
        .iter()
        .copied()
        .filter(|i| *i < p.path.vertices.len())
        .collect();
    idx.sort_unstable();
    idx.dedup();
    if idx.is_empty() {
        return false;
    }
    let keep = p.path.vertices.len().saturating_sub(idx.len());
    if keep == 0 {
        idx.remove(0);
    }
    let mut path = p.path.clone();
    for &i in idx.iter().rev() {
        path = bae_motion::path::remove(&path, i);
    }
    // One undo step: the whole path at once.
    set_vertices_with_edit(
        cx,
        session,
        info,
        &p.prim,
        &path,
        Some(bae_motion::path::MaskTopologyEdit::RemoveVertices(idx)),
    );
    true
}

/// The paths of a selected shape group (AE, before one of them is edited):
/// each vertex a small dot, the first one ringed.
pub(super) fn paint_dots(painter: &Painter, view: &View, paths: &[EditablePath]) {
    for p in paths {
        for i in 0..p.path.vertices.len() {
            let c = p.screen(view, i);
            painter.circle_filled(c, 3.0, p.color);
            if i == 0 {
                painter.circle_stroke(c, 5.0, Stroke::new(1.0, p.color));
            }
        }
    }
}

/// Mask paths of the selected layers with their vertices (selected ones filled)
/// and the handles of the selected vertices.
pub(super) fn paint(painter: &Painter, view: &View, paths: &[EditablePath], sel: &VertexSelection) {
    // AE 26 with Path Point Size 5: hollow 7 pt squares, selected ones filled
    // 9 pt, the first vertex ringed by an 11 pt square.
    let square = |c: egui::Pos2, side: f32| {
        egui::Rect::from_center_size(
            egui::pos2(c.x.round() + 0.5, c.y.round() + 0.5),
            egui::vec2(side, side),
        )
    };
    for p in paths {
        for i in 0..p.path.vertices.len() {
            let vs = p.screen(view, i);
            if sel.has(&p.prim, i) {
                painter.rect_filled(square(vs, view.point + 4.0), 0.0, p.color);
                let v = p.path.vertices[i];
                for t in [p.path.in_tangents[i], p.path.out_tangents[i]] {
                    if t[0].hypot(t[1]) < 1e-9 {
                        continue;
                    }
                    let h = overlay::to_screen(view, &p.to_comp, [v[0] + t[0], v[1] + t[1]]);
                    painter.line_segment([vs, h], Stroke::new(1.0, p.color));
                    painter.circle_filled(h, view.point / 2.0 + 0.5, p.color);
                }
            } else {
                painter.rect_stroke(
                    square(vs, view.point + 2.0),
                    0.0,
                    Stroke::new(1.0, p.color),
                    egui::StrokeKind::Inside,
                );
            }
            if i == 0 {
                painter.rect_stroke(
                    square(vs, view.point + 6.0),
                    0.0,
                    Stroke::new(1.0, p.color),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
}

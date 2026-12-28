//! Selection, Rotation and Pan Behind tools in the Composition viewer.
//!
//! Selection tool: click a layer to select it (Shift adds or removes), click
//! empty space to deselect; drag a layer to move the selected layers (Shift
//! constrains to one axis; snapping per the Tools panel switch, Cmd/Ctrl
//! inverts it while held); drag a bounding-box handle to scale (Shift keeps the
//! proportions); drag in empty space for a marquee (Shift adds); click and drag
//! mask vertices and handles of the selected layers ([`super::path_edit`]).
//! The layer a click would pick, and those a marquee touches, show their
//! corners ([`super::outlines`]); a marquee selects when the button goes up.
//!
//! Rotation tool (W): drag a layer to rotate the selected layers around their
//! anchor points, Shift in 45° steps (a 3D layer's rings in 15° steps). Pan Behind tool (Y): drag the anchor point
//! to move it while the layer stays in place; drag elsewhere on the layer to pan
//! its content behind the anchor point.

use bae_anim::glam::{DMat4, DVec2, DVec3};
use bae_anim::{EvaluatedComp, EvaluatedLayer};
use bae_model::{BezierPath, PrimPath};
use bae_motion::query::{self, CompInfo};
use bae_ui::PanelContext;
use bae_ui::theme;
use egui::{CursorIcon, Painter, PointerButton, Pos2, Rect, Response, Ui};
use serde_json::json;

use super::free_transform::FreeTransform;
use super::gizmo3d::{self, Gizmo, Part, Style};
use super::group_edit;
use super::overlay::{self, EditablePath};
use super::path_edit::{self, PathDrag, VertexSelection};
use super::transform::{self, Kind, TransformDrag};
use crate::render::{self, Affine, View};
use crate::session::SharedSession;
use crate::tools::{AxisMode, Tool};

/// What a press landed on.
#[derive(Clone, Debug, PartialEq)]
enum Press {
    /// On the free-transform box.
    Free,
    Path(path_edit::Hit),
    Handle(PrimPath, transform::Handle),
    /// Inside a selected shape group's box, or on one of its handles.
    Group(PrimPath),
    GroupHandle(PrimPath, usize),
    /// A part of a 3D layer's gizmo.
    Gizmo(PrimPath, Part),
    /// A selected camera's or light's point of interest.
    Target(PrimPath),
    Anchor(PrimPath),
    Layer(PrimPath),
    /// Alt on a path's vertex, handle or segment: the whole path (AE).
    Whole {
        path: usize,
        index: usize,
    },
    /// A segment of a path edited point by point: its two vertices.
    Segment {
        path: usize,
        segment: usize,
    },
    /// Editing points: a drag anywhere else is a marquee around vertices
    /// (AE, even on another layer); a click leaves point editing.
    Points,
    Empty,
}

struct Marquee {
    origin: Pos2,
    /// Selection when the marquee started (kept with Shift).
    base: Vec<PrimPath>,
    /// The selection it makes when the button goes up (AE: until then the
    /// layers it touches only show their corners).
    hits: Vec<PrimPath>,
}

/// A marquee around path vertices.
struct PointMarquee {
    origin: Pos2,
    /// Vertices selected when it started (kept with Shift).
    base: VertexSelection,
}

/// State of the selection-type tools.
#[derive(Default)]
pub(crate) struct SelectState {
    pub(crate) drag: Option<TransformDrag>,
    pub(crate) vertices: VertexSelection,
    press: Option<(Press, Pos2)>,
    /// Shift was down at the press (AE decides gizmo or marquee by it).
    shift_at_press: bool,
    marquee: Option<Marquee>,
    points_marquee: Option<PointMarquee>,
    path_drag: Option<PathDrag>,
    /// Free Transform Points box.
    pub(crate) free: Option<FreeTransform>,
    /// The shape groups selected (their Timeline rows) and the last one
    /// selected (a double-click goes deeper from it).
    pub(crate) groups: Vec<PrimPath>,
    pub(crate) group: Option<PrimPath>,
    /// A drag of the selected groups: the one grabbed first.
    pub(super) group_drags: Vec<group_edit::GroupDrag>,
    /// Alt was down when it started: the copies take the drag (AE).
    pub(super) group_copy: bool,
    /// A camera's or light's point of interest being dragged.
    target: Option<super::target_drag::TargetDrag>,
    /// The layer of a Layer panel: only its masks are edited, whichever layers are
    /// selected, and those stay so.
    pub(super) masks_of: Option<PrimPath>,
}

impl SelectState {
    /// What is dragged goes where the hand is now. Called before the picture and its
    /// handles are made of it: [`frame`] comes after them, and they would be where the
    /// hand was a picture ago.
    pub(super) fn follow(&mut self, ui: &Ui, resp: &Response, snapping: bool, view: &View) {
        let Some(pos) = resp.interact_pointer_pos().or(resp.hover_pos()) else {
            return;
        };
        let (shift, command) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        let p = view.to_comp(pos);
        if let Some(d) = &mut self.drag {
            d.update(p, shift, snap_reach(snapping != command, view));
        }
        if let Some((lead, others)) = self.group_drags.split_first_mut() {
            lead.update(p, shift);
            for d in others {
                d.follow(lead, p, shift);
            }
        }
        if let Some(d) = &mut self.path_drag {
            d.update(p, shift);
        }
    }

    /// The masks or shape paths a vertex drag or free transform is changing,
    /// and their previewed values.
    pub(super) fn path_previews(&self) -> Vec<(PrimPath, BezierPath)> {
        if let Some(d) = &self.path_drag {
            return d.previews();
        }
        self.free
            .as_ref()
            .filter(|f| f.dragging())
            .map(|f| (f.prim.clone(), f.preview().clone()))
            .into_iter()
            .collect()
    }

    /// A drag is in progress.
    pub(crate) fn busy(&self) -> bool {
        self.drag.is_some()
            || self.target.is_some()
            || self.marquee.is_some()
            || self.points_marquee.is_some()
            || self.path_drag.is_some()
            || self.free.as_ref().is_some_and(|f| f.dragging())
            || !self.group_drags.is_empty()
    }
}

/// The group a press at `pos` selects: with `direct` (Cmd/Ctrl) the
/// innermost one under it on the topmost shape layer there; else, with
/// `selected` a group, a group beside it (same parent) under the pointer.
fn pick_group(
    stage: &bae_model::Stage,
    comp: &EvaluatedComp,
    view: &View,
    pos: Pos2,
    direct: bool,
    selected: Option<&PrimPath>,
) -> Option<(PrimPath, PrimPath)> {
    if direct {
        let l = layers_at(stage, comp, view, pos)
            .filter_map(|p| comp.layer(&p))
            .find(|l| l.kind == bae_model::LayerKind::Shape)?;
        let g = group_edit::groups_at(l, view, pos).pop()?;
        return Some((l.path.clone(), g));
    }
    let g = selected?;
    let l = comp
        .layers
        .iter()
        .find(|l| g.as_str().starts_with(&format!("{}/", l.path)))?;
    let sibling = group_edit::groups_at(l, view, pos)
        .into_iter()
        .find(|h| h != g && h.parent() == g.parent())?;
    Some((l.path.clone(), sibling))
}

/// The masks selected whole among `paths`.
fn whole_paths(paths: &[EditablePath], sel: &VertexSelection) -> Vec<EditablePath> {
    paths
        .iter()
        .filter(|p| sel.masks.contains(&p.prim))
        .cloned()
        .collect()
}

/// The topmost unlocked layer under `pos`.
pub(super) fn hit_layer(
    stage: &bae_model::Stage,
    comp: &EvaluatedComp,
    view: &View,
    pos: Pos2,
) -> Option<PrimPath> {
    layers_at(stage, comp, view, pos).next()
}

/// The edges of the layers not in `moving`, extended across the comp: the
/// left and right of their bounds as vertical lines, top and bottom as
/// horizontal ones (comp space).
fn extended_edges(comp: &EvaluatedComp, moving: &[PrimPath]) -> Vec<(bool, f64)> {
    let mut out = Vec::new();
    for l in comp.layers.iter().filter(|l| {
        l.visible
            && !moving.contains(&l.path)
            && !matches!(
                l.kind,
                bae_model::LayerKind::Camera | bae_model::LayerKind::Light
            )
    }) {
        let Some((a, b)) = render::layer_bounds(l) else {
            continue;
        };
        let m = Affine::new(l.world_matrix);
        let corners = [a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)].map(|p| m.apply(p));
        let (lo, hi) = corners.iter().fold(
            (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        out.extend([(true, lo.x), (true, hi.x), (false, lo.y), (false, hi.y)]);
    }
    out
}

/// The unlocked layers under `pos`, topmost first.
pub(super) fn layers_at<'a>(
    stage: &'a bae_model::Stage,
    comp: &'a EvaluatedComp,
    view: &'a View,
    pos: Pos2,
) -> impl Iterator<Item = PrimPath> + 'a {
    let outer = Affine::new(DMat4::IDENTITY);
    comp.layers
        .iter()
        .filter(|l| {
            l.visible && !l.switches.guide || l.kind == bae_model::LayerKind::Null || eye_layer(l)
        })
        .filter(move |l| {
            render::bounds_quad(l, view, &outer).is_some_and(|q| render::quad_contains(&q, pos))
                || eye_near(l, view, pos)
        })
        // After the hit test: only the few layers under the pointer ask the
        // stage (this runs on every frame the pointer is over the viewer).
        .filter(|l| !query::is_locked(stage, &l.path))
        .map(|l| l.path.clone())
}

/// Cameras and lights: picked by their position.
fn eye_layer(l: &bae_anim::EvaluatedLayer) -> bool {
    matches!(
        l.kind,
        bae_model::LayerKind::Camera | bae_model::LayerKind::Light
    )
}

/// A camera or light whose position is near `pos` in a 3D view (not the
/// camera the view looks through).
fn eye_near(l: &bae_anim::EvaluatedLayer, view: &View, pos: Pos2) -> bool {
    if !eye_layer(l) {
        return false;
    }
    let m = l.camera.as_ref().map_or(l.world_matrix, |c| c.world_matrix);
    let eye = m.w_axis.truncate();
    if view
        .camera
        .is_some_and(|(c, _)| c.position().distance(eye) < 1e-6)
    {
        return false;
    }
    view.project(eye, true)
        .is_some_and(|p| p.distance(pos) <= transform::ANCHOR_PICK)
}

/// Whether a convex quad and a rectangle overlap (separating axes).
fn quad_overlaps(q: &[Pos2; 4], r: Rect) -> bool {
    let rc = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    let mut axes = vec![egui::vec2(1.0, 0.0), egui::vec2(0.0, 1.0)];
    for i in 0..4 {
        let e = q[(i + 1) % 4] - q[i];
        axes.push(egui::vec2(-e.y, e.x));
    }
    axes.iter().all(|a| {
        let proj = |pts: &[Pos2]| {
            pts.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                let d = p.x * a.x + p.y * a.y;
                (lo.min(d), hi.max(d))
            })
        };
        let (a0, a1) = proj(q);
        let (b0, b1) = proj(&rc);
        a0 <= b1 && b0 <= a1
    })
}

/// The shape groups selected in the Timeline whose layers stay selected.
fn selected_shape_groups(
    stage: &bae_model::Stage,
    s: &crate::session::Session,
    selected: &[PrimPath],
) -> Vec<PrimPath> {
    s.selected_groups
        .iter()
        .filter_map(|id| crate::session::group_prim(id))
        .filter(|g| {
            stage
                .prim(g)
                .is_some_and(|v| v.is_a(&bae_model::PrimType::SHAPE_GROUP))
                && selected.iter().any(|l| g.as_str().starts_with(l.as_str()))
        })
        .collect()
}

/// Select shape group `g` of `layer` (its Timeline row); `add`: to the
/// groups selected (AE: Shift).
fn select_group(s: &mut crate::session::Session, layer: &PrimPath, g: &PrimPath, add: bool) {
    let row = format!("{layer}#{g}");
    if add && s.selected_layers.contains(layer) {
        if !s.selected_groups.contains(&row) {
            s.selected_groups.push(row);
        }
    } else {
        s.selected_layers = vec![layer.clone()];
        s.selected_groups = vec![row];
    }
    s.selected_props.clear();
    s.selected_keys.clear();
}

fn is_shape_path(stage: &bae_model::Stage, p: &PrimPath) -> bool {
    stage
        .prim(p)
        .is_some_and(|v| v.is_a(&bae_model::PrimType::PATH))
}

fn is_mask(stage: &bae_model::Stage, p: &PrimPath) -> bool {
    stage
        .prim(p)
        .is_some_and(|v| v.is_a(&bae_model::PrimType::MASK))
}

/// The masks among `paths` selected whole: their Timeline rows are selected.
pub(super) fn whole_masks(
    stage: &bae_model::Stage,
    s: &crate::session::Session,
    paths: &[EditablePath],
) -> Vec<PrimPath> {
    s.selected_groups
        .iter()
        .filter_map(|id| crate::session::group_prim(id))
        .filter(|m| is_mask(stage, m) && paths.iter().any(|p| &p.prim == m))
        .collect()
}

/// Select `masks` whole (their Timeline rows; `add`: to the masks selected).
fn select_masks(
    stage: &bae_model::Stage,
    s: &mut crate::session::Session,
    masks: &[PrimPath],
    add: bool,
) {
    if !add {
        s.selected_groups.clear();
        s.selected_props.clear();
        s.selected_keys.clear();
        s.selected_effects.clear();
    }
    for m in masks {
        let Some(layer) = query::owning_layer(stage, m) else {
            continue;
        };
        let row = format!("{layer}#{m}");
        if !s.selected_groups.contains(&row) {
            s.selected_groups.push(row);
        }
        if !s.selected_layers.contains(&layer) {
            s.selected_layers.push(layer);
        }
    }
}

fn deselect_masks(stage: &bae_model::Stage, s: &mut crate::session::Session) {
    s.selected_groups
        .retain(|id| !crate::session::group_prim(id).is_some_and(|p| is_mask(stage, &p)));
}

/// Edit ▸ Select All while editing paths (AE): part of a path selected →
/// all of it (a mask, selected whole); a whole mask → every mask on its layer;
/// a whole shape path → every shape on its layer. False when there is
/// nothing more to select on the paths: Select All then selects the layers.
pub(super) fn select_all(
    stage: &bae_model::Stage,
    session: &SharedSession,
    sel: &mut VertexSelection,
    paths: &[EditablePath],
) -> bool {
    let mut s = session.lock();
    let mut masks = whole_masks(stage, &s, paths);
    if let Some(prim) = sel.prim.clone()
        && let Some(p) = paths.iter().find(|p| p.prim == prim)
    {
        let n = p.path.vertices.len();
        let all = (0..n).all(|i| sel.indices.contains(&i));
        if is_mask(stage, &prim) {
            sel.clear();
            if !all {
                select_masks(stage, &mut s, &[prim], false);
                return true;
            }
            masks.push(prim);
        } else if !all {
            sel.indices = (0..n).collect();
            return true;
        } else {
            let Some(layer) = query::owning_layer(stage, &prim) else {
                return false;
            };
            let shapes: Vec<String> = layer
                .child("contents")
                .map(|c| stage.children(&c))
                .unwrap_or_default()
                .into_iter()
                .filter(|c| {
                    stage.prim(c).is_some_and(|v| {
                        v.is_a(&bae_model::PrimType::SHAPE_GROUP)
                            || v.is_a(&bae_model::PrimType::PATH)
                    })
                })
                .map(|c| format!("{layer}#{c}"))
                .collect();
            sel.clear();
            untarget_paths(stage, &mut s);
            s.selected_groups = shapes;
            return true;
        }
    }
    let Some(layer) = masks.first().and_then(|m| query::owning_layer(stage, m)) else {
        return false;
    };
    let on_layer: Vec<PrimPath> = paths
        .iter()
        .filter(|p| {
            is_mask(stage, &p.prim) && query::owning_layer(stage, &p.prim).as_ref() == Some(&layer)
        })
        .map(|p| p.prim.clone())
        .collect();
    if on_layer.iter().all(|m| masks.contains(m)) {
        deselect_masks(stage, &mut s);
        return false;
    }
    select_masks(stage, &mut s, &on_layer, false);
    true
}

/// Edit ▸ Deselect All while editing paths: the vertices and masks only
/// (AE); false when none is selected.
pub(super) fn deselect_paths(
    stage: &bae_model::Stage,
    session: &SharedSession,
    sel: &mut VertexSelection,
    paths: &[EditablePath],
) -> bool {
    let mut s = session.lock();
    let any = !sel.is_empty()
        || !whole_masks(stage, &s, paths).is_empty()
        || !targeted_paths(stage, &s, sel).is_empty();
    if any {
        sel.clear();
        deselect_masks(stage, &mut s);
        untarget_paths(stage, &mut s);
    }
    any
}

/// Alt+` / Shift+Alt+`: the next (previous) mask on the layer, selected
/// whole; after the last comes the first.
pub(super) fn step_mask(
    stage: &bae_model::Stage,
    session: &SharedSession,
    sel: &mut VertexSelection,
    paths: &[EditablePath],
    next: bool,
) -> bool {
    let mut s = session.lock();
    let mut current = whole_masks(stage, &s, paths);
    current.extend(sel.prim.clone().filter(|p| is_mask(stage, p)));
    let Some(layer) = current
        .first()
        .and_then(|m| query::owning_layer(stage, m))
        .or_else(|| s.selected_layers.first().cloned())
    else {
        return false;
    };
    let masks: Vec<&PrimPath> = paths
        .iter()
        .map(|p| &p.prim)
        .filter(|m| is_mask(stage, m) && query::owning_layer(stage, m).as_ref() == Some(&layer))
        .collect();
    if masks.is_empty() {
        return false;
    }
    let at: Vec<usize> = masks
        .iter()
        .enumerate()
        .filter(|(_, m)| current.contains(m))
        .map(|(i, _)| i)
        .collect();
    let n = masks.len();
    let i = match (next, at.first(), at.last()) {
        (true, _, Some(&last)) => (last + 1) % n,
        (false, Some(&first), _) => (first + n - 1) % n,
        (true, ..) => 0,
        (false, ..) => n - 1,
    };
    sel.clear();
    select_masks(stage, &mut s, &[masks[i].clone()], false);
    true
}

/// Shape paths the Selection tool edits point by point (AE: the Path selected
/// in the Timeline, by a click on one of its vertices or just drawn with the
/// Pen). Merely selecting the layer only outlines them.
pub(super) fn targeted_paths(
    stage: &bae_model::Stage,
    s: &crate::session::Session,
    vertices: &VertexSelection,
) -> Vec<PrimPath> {
    let mut out: Vec<PrimPath> = s
        .selected_groups
        .iter()
        .filter_map(|id| crate::session::group_prim(id))
        .chain(
            s.selected_props
                .iter()
                .filter(|(_, attr)| attr == bae_motion::path::PATH_ATTR)
                .map(|(p, _)| p.clone()),
        )
        .chain(vertices.prim.clone())
        .filter(|p| is_shape_path(stage, p))
        .collect();
    out.dedup();
    out
}

/// Select `path` (its Timeline row) as AE does after a click on one of its
/// vertices or after drawing it: its layer stays selected, groups do not.
pub(crate) fn target_path(
    stage: &bae_model::Stage,
    s: &mut crate::session::Session,
    path: &PrimPath,
) {
    let Some(layer) = query::owning_layer(stage, path) else {
        return;
    };
    s.selected_groups = vec![format!("{layer}#{path}")];
    s.selected_props.clear();
    s.selected_keys.clear();
    s.selected_effects.clear();
    if !s.selected_layers.contains(&layer) {
        s.selected_layers = vec![layer];
    }
}

/// Leave point editing: the paths' rows and Path properties are deselected.
fn untarget_paths(stage: &bae_model::Stage, s: &mut crate::session::Session) {
    s.selected_groups
        .retain(|id| !crate::session::group_prim(id).is_some_and(|p| is_shape_path(stage, &p)));
    s.selected_props
        .retain(|(p, attr)| !(attr == bae_motion::path::PATH_ATTR && is_shape_path(stage, p)));
}

/// Paths whose vertices the Selection tool, the arrow keys and Delete edit:
/// the masks of the selected layers and the targeted shape paths.
pub(super) fn point_paths(
    stage: &bae_model::Stage,
    comp: &EvaluatedComp,
    session: &SharedSession,
    vertices: &VertexSelection,
    prefs: super::prefs::ViewerPrefs,
    view: Option<&View>,
) -> Vec<EditablePath> {
    let (selected, targets) = {
        let s = session.lock();
        (
            s.selected_layers.clone(),
            targeted_paths(stage, &s, vertices),
        )
    };
    let mut out = overlay::editable_paths(stage, comp, &selected, None, view);
    if !targets.is_empty() {
        let shapes: Vec<EditablePath> =
            overlay::editable_paths(stage, comp, &selected, Some(prefs), view)
                .into_iter()
                .filter(|p| targets.contains(&p.prim) && !out.iter().any(|q| q.prim == p.prim))
                .collect();
        out.extend(shapes);
    }
    out
}

/// The vertices of `paths` inside `r`: on the path of `prefer` when it has
/// any there, else on the first path that has.
fn vertices_in(
    paths: &[EditablePath],
    view: &View,
    r: Rect,
    prefer: Option<&PrimPath>,
) -> Option<(PrimPath, Vec<usize>)> {
    let inside = |p: &EditablePath| -> Vec<usize> {
        (0..p.path.vertices.len())
            .filter(|i| r.contains(p.screen(view, *i)))
            .collect()
    };
    if let Some(p) = prefer.and_then(|pr| paths.iter().find(|p| &p.prim == pr)) {
        let v = inside(p);
        if !v.is_empty() {
            return Some((p.prim.clone(), v));
        }
    }
    paths.iter().find_map(|p| {
        let v = inside(p);
        (!v.is_empty()).then(|| (p.prim.clone(), v))
    })
}

fn label_color(stage: &bae_model::Stage, layer: &PrimPath) -> egui::Color32 {
    let label = stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "label"))
        .and_then(|v| v.as_f64())
        .map_or(8, |v| v as usize);
    theme::label_color(label)
}

fn handle_cursor(h: transform::Handle) -> CursorIcon {
    match h {
        0 | 4 => CursorIcon::ResizeNwSe,
        2 | 6 => CursorIcon::ResizeNeSw,
        1 | 5 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeHorizontal,
    }
}

/// How near a drag snaps, in comp pixels, where it does.
fn snap_reach(on: bool, view: &View) -> Option<f64> {
    on.then(|| f64::from(transform::SNAP_DISTANCE / view.scale.max(1e-6)))
}

/// Input of the Selection, Rotation and Pan Behind tools for one viewer frame.
/// Returns a cursor to show instead of the tool's own.
#[allow(clippy::too_many_arguments)]
pub(super) fn frame(
    state: &mut SelectState,
    ui: &Ui,
    resp: &Response,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    info: &CompInfo,
    comp: &EvaluatedComp,
    view: &View,
    tool: Tool,
    painter: &Painter,
    eval: &mut crate::common::EvalCache,
) -> Option<CursorIcon> {
    if !matches!(tool, Tool::Selection | Tool::Rotation | Tool::PanBehind) {
        state.press = None;
        state.marquee = None;
        state.points_marquee = None;
        return None;
    }
    let stage = cx.stage;
    let tools = crate::tools::shared(cx.resources);
    let options = tools.lock().options.clone();
    let (shift, command, alt, primary_down, pressed) = ui.input(|i| {
        (
            i.modifiers.shift,
            i.modifiers.command,
            i.modifiers.alt,
            i.pointer.primary_down(),
            i.pointer.primary_pressed(),
        )
    });
    let alone = state.masks_of.is_some();
    let selected = match &state.masks_of {
        Some(layer) => vec![layer.clone()],
        None => session.lock().selected_layers.clone(),
    };
    let prefs = super::prefs::ViewerPrefs::current(cx.resources);
    // The bar's Toggle Mask and Shape Path Visibility off: no paths to edit.
    let show_paths = alone || session.lock().view_options.paths;
    // AE's three states of a shape layer under the Selection tool: the layer
    // selected (its paths outlined), a group selected (double-click: its
    // paths' vertices show as dots and a click on one edits that path), a
    // path targeted (its vertices are squares to click, drag and marquee).
    let group_now = selected_shape_groups(stage, &session.lock(), &selected).pop();
    let targets = targeted_paths(stage, &session.lock(), &state.vertices);
    let shape_paths = if show_paths && tool == Tool::Selection {
        overlay::editable_paths(stage, comp, &selected, Some(prefs), Some(view))
    } else {
        Vec::new()
    };
    let mut paths: Vec<EditablePath> = if tool == Tool::Selection && show_paths {
        let mut v = overlay::editable_paths(stage, comp, &selected, None, Some(view));
        v.extend(
            shape_paths
                .iter()
                .filter(|p| {
                    targets.contains(&p.prim)
                        || group_now
                            .as_ref()
                            .is_some_and(|g| p.prim.as_str().starts_with(&format!("{g}/")))
                })
                .cloned(),
        );
        v
    } else {
        Vec::new()
    };
    // Paths of the selected group that are not being edited: dots.
    let dotted: Vec<PrimPath> = paths
        .iter()
        .filter(|p| !targets.contains(&p.prim) && is_shape_path(stage, &p.prim))
        .map(|p| p.prim.clone())
        .collect();
    state.vertices.masks = whole_masks(stage, &session.lock(), &paths);
    let points_mode = tool == Tool::Selection
        && (alone
            || targets.iter().any(|t| paths.iter().any(|p| &p.prim == t))
            || !state.vertices.is_empty()
            || !state.vertices.masks.is_empty());
    // A shape layer's path in Free Transform (double-clicked) stays editable.
    if state
        .free
        .as_ref()
        .is_some_and(|f| !paths.iter().any(|p| p.prim == f.prim))
    {
        for p in overlay::editable_paths(stage, comp, &selected, Some(prefs), Some(view)) {
            if !paths.iter().any(|q| q.prim == p.prim) {
                paths.push(p);
            }
        }
    }
    if state
        .vertices
        .prim
        .as_ref()
        .is_some_and(|p| !paths.iter().any(|e| &e.prim == p))
    {
        state.vertices.clear();
    }
    let hover = resp.hover_pos();
    let pointer = resp.interact_pointer_pos().or(hover);

    // Free Transform Points: follow the model; Enter / Esc end it; the menu
    // command or a double-click on a mask path starts it.
    if let Some(f) = state.free.as_mut() {
        match paths.iter().find(|p| p.prim == f.prim) {
            Some(p) => f.sync(p),
            None => state.free = None,
        }
    }
    let request = !alone && std::mem::take(&mut tools.lock().free_transform_request);
    if request && tool == Tool::Selection {
        // The path with selected vertices, else the one selected in the
        // Timeline, else the first.
        let in_timeline = {
            let s = session.lock();
            s.selected_props
                .iter()
                .filter(|(_, attr)| attr == "path")
                .map(|(p, _)| p.clone())
                .chain(
                    s.selected_groups
                        .iter()
                        .filter_map(|id| crate::session::group_prim(id)),
                )
                .find(|p| paths.iter().any(|e| &e.prim == p))
        };
        let prim = state
            .vertices
            .prim
            .clone()
            .or(in_timeline)
            .or_else(|| paths.first().map(|p| p.prim.clone()));
        if let Some(p) = prim.and_then(|prim| paths.iter().find(|p| p.prim == prim)) {
            let sel = if state.vertices.prim.as_ref() == Some(&p.prim) {
                state.vertices.indices.clone()
            } else {
                Vec::new()
            };
            state.free = FreeTransform::new(p, &sel);
        }
    }
    if state.free.as_ref().is_some_and(|f| !f.dragging())
        && ui.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter))
    {
        state.free = None;
    }
    if tool == Tool::Selection
        && bae_ui::clicks::double_clicked(resp)
        && let Some(pos) = hover
        && let Some(hit) = overlay::hit(&paths, view, pos)
    {
        // A double-click on a segment transforms the whole path (its first
        // click selected that segment); on a vertex, the vertices selected.
        let (pi, on_vertex) = match hit {
            overlay::PathHit::Vertex { path, .. } => (path, true),
            overlay::PathHit::Segment { path, .. } => (path, false),
        };
        let sel = if on_vertex && state.vertices.prim.as_ref() == Some(&paths[pi].prim) {
            state.vertices.indices.clone()
        } else {
            Vec::new()
        };
        // AE: double-clicking a path (of the selected group too) edits it in
        // Free Transform Points.
        if is_shape_path(stage, &paths[pi].prim) {
            target_path(stage, &mut session.lock(), &paths[pi].prim);
        }
        state.free = FreeTransform::new(&paths[pi], &sel);
        state.path_drag = None;
    } else if tool == Tool::Selection
        && !alone
        && bae_ui::clicks::double_clicked(resp)
        && let Some(pos) = hover
    {
        // AE: double-clicking a text layer edits its text (Type tool, all of it
        // selected); a shape layer, its path under the pointer (or its first)
        // in Free Transform; a pre-comp opens its composition; any other layer
        // opens in the Layer panel.
        let under: Vec<PrimPath> = layers_at(stage, comp, view, pos).collect();
        tracing::debug!(
            target: "bae::viewer::input",
            "select double-click at {pos:?}: under {under:?}, alt {}",
            ui.input(|i| i.modifiers.alt)
        );
        if let Some(layer) = under
            .iter()
            .find(|l| selected.contains(l))
            .or(under.first())
        {
            match comp.layer(layer).map(|l| l.kind) {
                Some(bae_model::LayerKind::Text) => {
                    crate::layer_panel::edit_text(cx, layer);
                }
                Some(bae_model::LayerKind::Shape) => {
                    // AE: the group under the pointer is selected (its box,
                    // its paths' vertices as dots); a click on a vertex then
                    // edits that path, a double-click on the path transforms
                    // its points.
                    // Shift adds it to the groups selected.
                    state.group = comp
                        .layer(layer)
                        .and_then(|l| group_edit::group_at(l, view, pos, state.group.as_ref()));
                    if let Some(g) = &state.group {
                        // The Timeline selects its row too.
                        select_group(&mut session.lock(), layer, g, shift);
                        state.vertices.clear();
                    }
                }
                Some(_) => {
                    crate::layer_panel::open_clicked(
                        cx,
                        session,
                        layer,
                        ui.input(|i| i.modifiers.alt),
                        tool,
                        eval,
                    );
                }
                None => {}
            }
        }
    }

    // The shape group selected in the Timeline shows its box (AE: a shape
    // tool's new group, a group row clicked); the viewer selects groups there.
    // Read again: a double-click above may have selected a group.
    state.groups = {
        let s = session.lock();
        match alone {
            true => Vec::new(),
            false => selected_shape_groups(stage, &s, &s.selected_layers),
        }
    };
    if state
        .group
        .as_ref()
        .is_none_or(|g| !state.groups.contains(g))
    {
        state.group = state.groups.last().cloned();
    }
    // Each selected group's layer and box.
    let group_quads = |state: &SelectState| -> Vec<(PrimPath, PrimPath, [Pos2; 4])> {
        state
            .groups
            .iter()
            .filter_map(|g| {
                let l = comp
                    .layers
                    .iter()
                    .find(|l| g.as_str().starts_with(l.path.as_str()))?;
                let f = group_edit::group(l, g)?;
                Some((l.path.clone(), g.clone(), group_edit::quad(l, &f, view)?))
            })
            .collect()
    };
    // What is under the pointer.
    let style = gizmo_style(tool, options.gizmo);
    let target = |pos: Pos2, state: &SelectState| -> Press {
        // AE: Alt-clicking a path's segment, vertex or handle selects the
        // whole path (Alt+Shift: adds masks).
        if tool == Tool::Selection && alt {
            let on = match path_edit::hit(&paths, &state.vertices, view, pos) {
                Some(
                    path_edit::Hit::Handle { path, index, .. }
                    | path_edit::Hit::Vertex { path, index },
                ) => Some((path, index)),
                None => match overlay::hit(&paths, view, pos) {
                    Some(overlay::PathHit::Segment { path, segment, .. }) => Some((path, segment)),
                    _ => None,
                },
            };
            if let Some((path, index)) = on {
                return Press::Whole { path, index };
            }
        }
        // Vertices (and the handles of selected ones) come first: AE edits
        // a point of the selected group's path at a click.
        if tool == Tool::Selection
            && let Some(h) = path_edit::hit(&paths, &state.vertices, view, pos)
        {
            return Press::Path(h);
        }
        // AE: a click on a mask's (or edited path's) segment selects that
        // segment, also before any of its points is selected.
        if tool == Tool::Selection
            && let Some(overlay::PathHit::Segment { path, segment, .. }) =
                overlay::hit(&paths, view, pos)
            && !dotted.contains(&paths[path].prim)
        {
            return Press::Segment { path, segment };
        }
        if matches!(tool, Tool::Selection | Tool::Rotation) {
            let quads = group_quads(state);
            for (_, g, q) in &quads {
                if tool == Tool::Selection
                    && let Some(h) = group_edit::handles(q)
                        .iter()
                        .position(|p| p.distance(pos) <= transform::HANDLE_PICK)
                {
                    return Press::GroupHandle(g.clone(), h);
                }
            }
            if let Some((_, g, _)) = quads.iter().find(|(.., q)| render::quad_contains(q, pos)) {
                return Press::Group(g.clone());
            }
        }
        // Editing points: everything else is a marquee or leaves the path.
        if points_mode {
            return Press::Points;
        }
        if style.is_some()
            && let Some(l) = super::target_drag::hit(comp, view, &selected, pos)
        {
            return Press::Target(l);
        }
        for l in crate::common::layers_in(comp, &selected) {
            if let Some(style) = style
                && let Some(g) = Gizmo::of(l, view, gizmo_axes(style, options.axis_mode))
                && let Some(part) = g.hit(view, pos, style)
            {
                return Press::Gizmo(l.path.clone(), part);
            }
            if tool == Tool::PanBehind
                && transform::anchor_screen(l, view).distance(pos) <= transform::ANCHOR_PICK
            {
                return Press::Anchor(l.path.clone());
            }
            if tool == Tool::Selection
                && let Some(hs) = transform::handles(l, view)
                && let Some(h) = hs
                    .iter()
                    .position(|p| p.distance(pos) <= transform::HANDLE_PICK)
            {
                return Press::Handle(l.path.clone(), h);
            }
        }
        // AE: a selected layer under the pointer is the one edited, even below
        // others; Shift-click adds the topmost one.
        // Lazily: the hover asks this on every frame, and with comp-sized
        // layers most of a heavy comp is under the pointer.
        let mut first = None;
        let mut pick = None;
        for l in layers_at(stage, comp, view, pos) {
            if shift || selected.contains(&l) {
                pick = Some(l);
                break;
            }
            first.get_or_insert(l);
        }
        match pick.or(first) {
            Some(l) => Press::Layer(l),
            None => Press::Empty,
        }
    };

    if pressed
        && resp.hovered()
        && let Some(pos) = hover
    {
        let on_box = match state.free.as_mut() {
            Some(f) => f.press(view, pos),
            None => false,
        };
        if !on_box && state.free.is_some() {
            // A click away from the box ends free transform.
            state.free = None;
        }
        let mut t = if on_box {
            Press::Free
        } else {
            target(pos, state)
        };
        // AE: Cmd/Ctrl (the Direct Selection tool) selects the innermost
        // group under the pointer on a shape layer; with a group selected, a
        // click on a group beside it selects that one; Shift adds them.
        if tool == Tool::Selection
            && !alone
            && matches!(t, Press::Layer(_) | Press::Empty | Press::Points)
            && let Some((layer, g)) =
                pick_group(stage, comp, view, pos, command, state.group.as_ref())
        {
            select_group(&mut session.lock(), &layer, &g, shift);
            state.groups = {
                let s = session.lock();
                selected_shape_groups(stage, &s, &s.selected_layers)
            };
            state.vertices.clear();
            state.group = Some(g.clone());
            t = Press::Group(g);
        }
        tracing::debug!(target: "bae::viewer::input", "select press at {pos:?}: {t:?}");
        // A press on a mask selected whole keeps it whole: a drag moves all
        // the masks selected, a click then selects only what it hit.
        let in_whole = |path: usize| !shift && state.vertices.masks.contains(&paths[path].prim);
        match &t {
            Press::Whole { path, .. } => {
                let prim = paths[*path].prim.clone();
                if is_mask(stage, &prim) {
                    state.vertices.clear();
                    select_masks(stage, &mut session.lock(), &[prim], shift);
                } else {
                    target_path(stage, &mut session.lock(), &prim);
                    state.vertices.indices = (0..paths[*path].path.vertices.len()).collect();
                    state.vertices.prim = Some(prim);
                }
            }
            Press::Path(path_edit::Hit::Vertex { path, .. }) if in_whole(*path) => {}
            Press::Segment { path, .. } if in_whole(*path) => {}
            Press::Path(path_edit::Hit::Vertex { path, index }) => {
                let prim = paths[*path].prim.clone();
                path_edit::press_vertex(&mut state.vertices, &prim, *index, shift);
                if !shift {
                    deselect_masks(stage, &mut session.lock());
                }
                // A vertex of the selected group's path: that path is now the
                // one edited (AE selects its Timeline row).
                if is_shape_path(stage, &prim) && !targets.contains(&prim) {
                    target_path(stage, &mut session.lock(), &prim);
                }
            }
            Press::Path(_) => {}
            Press::Segment { path, segment } => {
                if !shift {
                    deselect_masks(stage, &mut session.lock());
                }
                let p = &paths[*path];
                let n = p.path.vertices.len().max(1);
                let pair = [*segment, (*segment + 1) % n];
                if state.vertices.prim.as_ref() != Some(&p.prim) || !shift {
                    state.vertices.prim = Some(p.prim.clone());
                    if !pair.iter().all(|i| state.vertices.indices.contains(i)) || !shift {
                        state.vertices.indices.clear();
                    }
                }
                for i in pair {
                    if !state.vertices.indices.contains(&i) {
                        state.vertices.indices.push(i);
                    }
                }
            }
            Press::Points => {}
            _ if !shift => state.vertices.clear(),
            _ => {}
        }
        if !matches!(t, Press::Group(_) | Press::GroupHandle(..)) && !state.groups.is_empty() {
            let groups = std::mem::take(&mut state.groups);
            state.group = None;
            session
                .lock()
                .selected_groups
                .retain(|id| crate::session::group_prim(id).is_none_or(|g| !groups.contains(&g)));
        }
        state.vertices.masks = whole_masks(stage, &session.lock(), &paths);
        state.press = Some((t, pos));
        state.shift_at_press = shift;
    }

    // Clicks (press and release without a drag): layer selection.
    // The second click of a double-click is the double-click's (AE: it
    // selects a group, edits text …), not a click of its own.
    if resp.clicked_by(PointerButton::Primary) {
        tracing::debug!(
            target: "bae::viewer::input",
            "select click: double {}, press {:?}",
            bae_ui::clicks::double_clicked(resp),
            state.press
        );
    }
    if resp.clicked_by(PointerButton::Primary)
        && !bae_ui::clicks::double_clicked(resp)
        && let Some((press, at_press)) = state.press.clone()
    {
        let mut s = session.lock();
        let whole = |path: usize| !shift && state.vertices.masks.contains(&paths[path].prim);
        match press {
            Press::Path(path_edit::Hit::Vertex { path, index }) if whole(path) => {
                deselect_masks(stage, &mut s);
                state.vertices = VertexSelection {
                    prim: Some(paths[path].prim.clone()),
                    indices: vec![index],
                    masks: Vec::new(),
                };
            }
            Press::Segment { path, segment } if whole(path) => {
                deselect_masks(stage, &mut s);
                let n = paths[path].path.vertices.len().max(1);
                state.vertices = VertexSelection {
                    prim: Some(paths[path].prim.clone()),
                    indices: vec![segment, (segment + 1) % n],
                    masks: Vec::new(),
                };
            }
            Press::Layer(h) if shift => {
                if let Some(i) = s.selected_layers.iter().position(|p| *p == h) {
                    s.selected_layers.remove(i);
                } else {
                    s.selected_layers.push(h);
                }
            }
            Press::Layer(h) => {
                s.selected_layers = vec![h];
                s.selected_keys.clear();
                s.selected_props.clear();
                s.selected_groups.clear();
                s.selected_effects.clear();
            }
            Press::Empty if !shift => s.deselect_all(),
            Press::Points if alone => {
                state.vertices.clear();
                deselect_masks(stage, &mut s);
            }
            Press::Points => {
                // AE: a click away from the points leaves point editing and
                // selects the layer under the pointer (a selected one first).
                state.vertices.clear();
                untarget_paths(stage, &mut s);
                let under: Vec<PrimPath> = layers_at(stage, comp, view, at_press).collect();
                let pick = under
                    .iter()
                    .find(|l| selected.contains(l))
                    .or(under.first())
                    .cloned();
                s.selected_layers = pick.into_iter().collect();
                s.selected_keys.clear();
                s.selected_props.clear();
                s.selected_groups.clear();
                s.selected_effects.clear();
            }
            _ => {}
        }
    }

    // Drags start.
    if resp.drag_started_by(PointerButton::Primary)
        && let Some((press, origin)) = state.press.clone()
    {
        let at = view.to_comp(origin);
        session.lock().stop();
        match press {
            Press::Group(ref grabbed) | Press::GroupHandle(ref grabbed, _) => {
                let kind = match press {
                    Press::GroupHandle(_, h) => group_edit::Kind::Scale(h),
                    _ if tool == Tool::Rotation => group_edit::Kind::Rotate,
                    _ => group_edit::Kind::Move,
                };
                // The grabbed group first; the other selected groups follow.
                let drag = |g: &PrimPath, kind| {
                    let l = comp
                        .layers
                        .iter()
                        .find(|l| g.as_str().starts_with(l.path.as_str()))?;
                    group_edit::GroupDrag::new(l, &group_edit::group(l, g)?, kind, at)
                };
                state.group_copy = alt;
                state.group_drags = drag(grabbed, kind)
                    .into_iter()
                    .chain(
                        state
                            .groups
                            .iter()
                            .filter(|g| *g != grabbed)
                            .filter_map(|g| drag(g, group_edit::Kind::Move)),
                    )
                    .collect();
            }
            Press::Free => {}
            Press::Path(_) | Press::Whole { .. } => {
                let h = match press {
                    Press::Whole { path, index } => path_edit::Hit::Vertex { path, index },
                    Press::Path(h) => h,
                    _ => unreachable!(),
                };
                let (path_edit::Hit::Handle { path: pi, .. }
                | path_edit::Hit::Vertex { path: pi, .. }) = h;
                // (The composition's guides are not the layer's.)
                let lines = match alone {
                    true => Vec::new(),
                    false => super::guides::snap_lines(
                        stage,
                        info,
                        &session.lock().view_options,
                        &bae_ui::settings::GridGuides::current(cx.resources),
                    ),
                };
                let reach = f64::from(transform::SNAP_DISTANCE / view.scale.max(1e-6));
                state.path_drag = Some(
                    PathDrag::new(paths[pi].clone(), h, &state.vertices, at)
                        .with_lines(lines, reach)
                        .with_others(whole_paths(&paths, &state.vertices)),
                );
            }
            Press::Handle(layer, handle) => {
                if let Some(bounds) = comp.layer(&layer).and_then(render::layer_bounds) {
                    let mut layers = vec![layer.clone()];
                    layers.extend(selected.iter().filter(|l| **l != layer).cloned());
                    state.drag = Some(primary_first(
                        TransformDrag::new(stage, comp, &layers, Kind::Scale { handle, bounds }),
                        &layer,
                    ));
                }
            }
            // AE 26.2: Shift held at the press grabs only the arrows and the
            // knob; elsewhere on the gizmo or a selected 3D layer it draws a
            // marquee that adds to the selection.
            Press::Gizmo(_, part)
                if state.shift_at_press && !matches!(part, Part::Arrow(_) | Part::Knob) =>
            {
                state.marquee = Some(Marquee {
                    origin,
                    hits: selected.clone(),
                    base: selected.clone(),
                });
            }
            Press::Layer(layer)
                if state.shift_at_press
                    && selected.contains(&layer)
                    && style.is_some()
                    && comp
                        .layer(&layer)
                        .is_some_and(|l| Gizmo::of(l, view, AxisMode::Local).is_some()) =>
            {
                state.marquee = Some(Marquee {
                    origin,
                    hits: selected.clone(),
                    base: selected.clone(),
                });
            }
            Press::Target(layer) => {
                state.target = comp
                    .layer(&layer)
                    .and_then(|l| super::target_drag::TargetDrag::new(comp, l, view, at));
            }
            Press::Gizmo(layer, Part::Knob) => {
                // The knob moves the layer with the view, at its depth.
                if let Some(l) = comp.layer(&layer)
                    && let Some(g) = Gizmo::of(l, view, AxisMode::Local)
                    && let Some((camera, size)) = view.camera
                {
                    let plane = transform::ViewPlane {
                        camera,
                        size,
                        depth: camera.view().transform_point3(g.origin).z,
                    };
                    let mut drag = TransformDrag::new(
                        stage,
                        comp,
                        std::slice::from_ref(&layer),
                        Kind::Move { start: at },
                    )
                    .with_plane(Some(plane));
                    drag.knob = true;
                    state.drag = Some(drag);
                }
            }
            Press::Gizmo(layer, part) => {
                if let Some(style) = style
                    && let Some(l) = comp.layer(&layer)
                    && let Some(g) = Gizmo::of(l, view, gizmo_axes(style, options.axis_mode))
                    && let Some(kind) =
                        gizmo_drag(&g, l, view, part, at, options.rotation_sets_orientation)
                {
                    let mut layers = vec![layer.clone()];
                    layers.extend(
                        selected
                            .iter()
                            .filter(|p| **p != layer && comp.layer(p).is_some_and(render::is_3d))
                            .cloned(),
                    );
                    state.drag = Some(primary_first(
                        TransformDrag::new(stage, comp, &layers, kind),
                        &layer,
                    ));
                }
            }
            Press::Anchor(layer) => {
                let anchor = comp
                    .layer(&layer)
                    .map(|l| {
                        let a = l.world_matrix.transform_point3(l.transform.anchor_point);
                        DVec2::new(a.x, a.y)
                    })
                    .unwrap_or(at);
                let drag = TransformDrag::new(
                    stage,
                    comp,
                    std::slice::from_ref(&layer),
                    // AE: Alt/Opt-drag moves only the anchor point (the
                    // layer shifts with it).
                    Kind::Anchor {
                        start: at,
                        mode: if ui.input(|i| i.modifiers.alt) {
                            transform::AnchorDrag::AnchorOnly
                        } else {
                            transform::AnchorDrag::Compensate
                        },
                    },
                );
                state.drag = Some(drag.with_snapping(comp, &layer, anchor, options.snap_features));
            }
            Press::Layer(layer) => {
                let layers = {
                    let mut s = session.lock();
                    if !s.selected_layers.contains(&layer) {
                        if shift {
                            s.selected_layers.push(layer.clone());
                        } else {
                            s.selected_layers = vec![layer.clone()];
                        }
                    }
                    s.selected_layers.clone()
                };
                let grabbed = comp.layer(&layer);
                let kind = match tool {
                    Tool::Rotation => {
                        let center = grabbed
                            .map(|l| view.to_comp(transform::anchor_screen(l, view)))
                            .unwrap_or(at);
                        Kind::Rotate {
                            center,
                            start: at,
                            last: 0.0,
                            orientation: options.rotation_sets_orientation,
                        }
                    }
                    Tool::PanBehind => Kind::Anchor {
                        start: at,
                        mode: transform::AnchorDrag::Pan,
                    },
                    _ => Kind::Move { start: at },
                };
                // A 3D layer moves parallel to the view, at its depth.
                let plane = grabbed
                    .filter(|l| {
                        render::is_3d(l)
                            || matches!(
                                l.kind,
                                bae_model::LayerKind::Camera | bae_model::LayerKind::Light
                            )
                    })
                    .and_then(|l| {
                        let (camera, size) = view.camera?;
                        let a = match &l.camera {
                            // A camera moves at its own depth (its anchor is the point of interest).
                            Some(c) => c.world_matrix.w_axis.truncate(),
                            None => l.world_matrix.transform_point3(l.transform.anchor_point),
                        };
                        Some(transform::ViewPlane {
                            camera,
                            size,
                            depth: camera.view().transform_point3(a).z,
                        })
                    });
                let drag = TransformDrag::new(stage, comp, &layers, kind).with_plane(plane);
                let mut lines = super::guides::snap_lines(
                    stage,
                    info,
                    &session.lock().view_options,
                    &bae_ui::settings::GridGuides::current(cx.resources),
                );
                // Snap to edges extended beyond layer bounds: the other
                // layers' edges as lines across the comp.
                if options.snap_edges {
                    lines.extend(extended_edges(comp, &layers));
                }
                let reach = f64::from(transform::SNAP_DISTANCE / view.scale.max(1e-6));
                let drag = drag
                    .with_snapping(comp, &layer, at, options.snap_features)
                    .with_lines(lines, reach);
                state.drag = Some(primary_first(drag, &layer));
            }
            Press::Empty if tool == Tool::Selection => {
                let base = if shift { selected.clone() } else { Vec::new() };
                if !shift {
                    session.lock().deselect_all();
                }
                state.marquee = Some(Marquee {
                    origin,
                    hits: base.clone(),
                    base,
                });
            }
            Press::Empty => {}
            Press::Segment { path, segment } => {
                let index = state.vertices.indices.first().copied().unwrap_or(segment);
                state.path_drag = Some(
                    PathDrag::new(
                        paths[path].clone(),
                        path_edit::Hit::Vertex { path, index },
                        &state.vertices,
                        at,
                    )
                    .with_others(whole_paths(&paths, &state.vertices)),
                );
            }
            Press::Points => {
                if !shift {
                    deselect_masks(stage, &mut session.lock());
                }
                state.points_marquee = Some(PointMarquee {
                    origin,
                    base: if shift {
                        state.vertices.clone()
                    } else {
                        VertexSelection::default()
                    },
                });
            }
        }
    }

    // Drags follow the pointer.
    let snap = snap_reach(options.snapping != command, view);
    if let Some(d) = state.drag.as_mut()
        && let Some(pos) = pointer
    {
        d.update(view.to_comp(pos), shift, snap);
        // What others on a shared project see this user editing.
        let props = d.props(stage);
        session.lock().note_editing(props);
        if primary_down {
            let mut s = session.lock();
            let time = s.time(&info.path);
            let auto_key = s.auto_key;
            for e in d
                .edits
                .iter()
                .take(64)
                .filter(|e| e.now.position != e.start.position)
            {
                transform::position_edits(stage, &e.path, e.now.position, &mut |attr, value| {
                    s.moving_layers.push(crate::DragSample {
                        path: e.path.clone(),
                        attr: attr.into(),
                        value,
                        time,
                        auto_key,
                    });
                });
            }
        }
        // AE's Info panel: the moved layer's position and how far it moved.
        if matches!(d.kind, Kind::Move { .. })
            && let Some(e) = d.edits.first()
        {
            let (p, p0) = (e.now.position, e.start.position);
            session.lock().info.moved =
                Some((e.path.clone(), [p.x, p.y], [p.x - p0.x, p.y - p0.y]));
        }
        // AE: the Pan Behind tool on the anchor point reports how far
        // Position moved with it.
        if matches!(
            d.kind,
            Kind::Anchor {
                mode: transform::AnchorDrag::Compensate,
                ..
            }
        ) && let Some(e) = d.edits.first()
        {
            let (p, p0) = (e.now.position, e.start.position);
            let mut s = session.lock();
            let sep = bae_ui::tr(", ");
            s.info.note = Some((
                s.selected_layers.clone(),
                format!(
                    "{}\n{} {:.1}{sep}{:.1}",
                    bae_ui::tr("Position Delta (with Anchor Point):"),
                    bae_ui::tr("Position:"),
                    p.x - p0.x,
                    p.y - p0.y
                ),
            ));
        }
    }
    if let Some(t) = state.target.as_mut()
        && let Some(pos) = pointer
    {
        t.update(view.to_comp(pos), session);
    }
    if let Some((lead, others)) = state.group_drags.split_first_mut()
        && let Some(pos) = pointer
    {
        let p = view.to_comp(pos);
        lead.update(p, shift);
        for d in others {
            d.follow(lead, p, shift);
        }
    }
    if let Some(d) = state.path_drag.as_mut()
        && let Some(pos) = pointer
    {
        d.update(view.to_comp(pos), shift);
    }
    if let Some(f) = state.free.as_mut()
        && f.dragging()
        && let Some(pos) = pointer
    {
        f.update(view, pos, shift, command);
    }
    if let Some(m) = state.marquee.as_mut()
        && let Some(pos) = pointer
    {
        let r = Rect::from_two_pos(m.origin, pos);
        // AE: a Shift-marquee adds the layers it covers and deselects the
        // selected ones among them (`base` is empty without Shift).
        let mut sel = m.base.clone();
        let outer = Affine::new(DMat4::IDENTITY);
        for l in &comp.layers {
            if query::is_locked(stage, &l.path) {
                continue;
            }
            if let Some(q) = render::bounds_quad(l, view, &outer)
                && quad_overlaps(&q, r)
            {
                if let Some(i) = sel.iter().position(|p| *p == l.path) {
                    sel.remove(i);
                } else {
                    sel.push(l.path.clone());
                    let c = prefs.handle_color(label_color(stage, &l.path));
                    super::outlines::paint_marks(painter, &q, c);
                }
            }
        }
        // Keep the comp's stacking order.
        let order = query::comp_layers(stage, &info.path);
        sel.sort_by_key(|l| order.iter().position(|x| x == l));
        m.hits = sel;
        transform::paint_marquee(painter, r);
    }
    if let Some(m) = &state.points_marquee
        && let Some(pos) = pointer
    {
        let r = Rect::from_two_pos(m.origin, pos);
        let edited: Vec<EditablePath> = paths
            .iter()
            .filter(|p| !dotted.contains(&p.prim))
            .cloned()
            .collect();
        let prefer = m.base.prim.clone().or_else(|| targets.first().cloned());
        let mut sel = m.base.clone();
        if let Some((prim, idx)) = vertices_in(&edited, view, r, prefer.as_ref()) {
            if sel.prim.as_ref() != Some(&prim) {
                sel = VertexSelection {
                    prim: Some(prim),
                    ..VertexSelection::default()
                };
            }
            for i in idx {
                if !sel.indices.contains(&i) {
                    sel.indices.push(i);
                }
            }
        }
        state.vertices = sel;
        transform::paint_marquee(painter, r);
    }

    // Drags end.
    if !primary_down {
        let time = session.lock().time(&info.path);
        if let Some(d) = state.drag.take()
            && d.changed()
        {
            let edits = d.commit(stage, time);
            if !edits.is_empty() {
                // Timeline ▸ Enable Auto-keyframe: the moved properties get keys.
                let auto_key = session.lock().auto_key;
                cx.invoke_with(
                    "attr.set_many",
                    json!({ "edits": edits, "auto_key": auto_key }),
                );
            }
        }
        if let Some(t) = state.target.take() {
            if t.changed() {
                let revision = stage.revision();
                cx.invoke_with("attr.set_many", json!({ "edits": t.commit(stage, time) }));
                super::target_drag::end_preview(session, Some(revision));
            } else {
                super::target_drag::end_preview(session, None);
            }
        }
        if let Some(d) = state.path_drag.take()
            && d.changed()
        {
            d.commit(cx, session, info);
        }
        let drags = std::mem::take(&mut state.group_drags);
        if drags.iter().any(|d| d.changed()) {
            let edits: Vec<_> = drags.iter().flat_map(|d| d.commit(stage, time)).collect();
            if state.group_copy {
                // AE: an Alt-drag leaves the groups where they were and
                // transforms their copies, which become the selection.
                let prims: Vec<&PrimPath> = drags.iter().map(|d| &d.group).collect();
                let mut parents: Vec<PrimPath> = prims.iter().filter_map(|g| g.parent()).collect();
                parents.dedup();
                let before = parents.iter().flat_map(|p| stage.children(p)).collect();
                session
                    .lock()
                    .expect(crate::session::Pending::NewContent { parents, before });
                cx.invoke_with(
                    "content.duplicate",
                    json!({ "prims": prims, "edits": edits }),
                );
            } else {
                cx.invoke_with("attr.set_many", json!({ "edits": edits }));
            }
        }
        if let Some(f) = state.free.as_mut() {
            f.release(cx, session, info);
        }
        if let Some(m) = state.marquee.take() {
            let mut s = session.lock();
            if s.selected_layers != m.hits {
                s.selected_layers = m.hits;
                s.selected_keys.clear();
            }
        }
        // A marquee around no point leaves point editing (AE).
        if state.points_marquee.take().is_some() && state.vertices.is_empty() {
            state.vertices.clear();
            untarget_paths(stage, &mut session.lock());
        }
        state.press = None;
    }

    // Paint: the selected shape layers' paths outlined in the label color
    // (AE), then vertices, snap guides, the hover outline.
    let moving: Option<&PrimPath> = state
        .path_drag
        .as_ref()
        .map(|d| d.prim())
        .or(state.free.as_ref().map(|f| &f.prim));
    // AE strokes them about 1.5 pt wide.
    for p in shape_paths.iter().filter(|p| Some(&p.prim) != moving) {
        painter.extend(overlay::path_shapes(
            &p.path,
            &p.to_comp,
            view,
            egui::Stroke::new(1.5, p.color),
        ));
    }
    let mut shown = paths.clone();
    if let Some(f) = &state.free {
        if let Some(p) = shown.iter_mut().find(|p| p.prim == f.prim) {
            p.path = f.preview().clone();
        }
        f.paint(painter, view);
    }
    if let Some(d) = &state.path_drag {
        let preview = d.preview();
        if let Some(p) = shown.iter_mut().find(|p| &p.prim == d.prim()) {
            *p = preview.clone();
        }
        let stroke = egui::Stroke::new(1.0, preview.color);
        painter.extend(overlay::path_shapes(
            &preview.path,
            &preview.to_comp,
            view,
            stroke,
        ));
    }
    let (dots, points): (Vec<EditablePath>, Vec<EditablePath>) =
        shown.into_iter().partition(|p| dotted.contains(&p.prim));
    path_edit::paint(painter, view, &points, &state.vertices);
    path_edit::paint_dots(painter, view, &dots);
    if alone {
        let on = hover.filter(|_| !state.busy());
        return match (&state.free, on) {
            (Some(f), Some(pos)) => f.cursor(view, pos),
            _ => None,
        };
    }
    for (layer, g, q) in group_quads(state) {
        let c = label_color(stage, &layer);
        group_edit::paint(painter, &q, view, c);
        if let Some(l) = comp.layer(&layer)
            && let Some(f) = group_edit::group(l, &g)
        {
            group_edit::paint_anchor(painter, l, &f, view, c);
        }
    }
    if let Some(d) = &state.drag {
        d.paint_guides(painter, view, info);
    }
    // The 3D gizmo of the selected 3D layers (rings for the Rotation tool).
    if style.is_some() {
        super::target_drag::paint(painter, comp, view, &selected, |l| {
            prefs.handle_color(label_color(stage, l))
        });
    }
    if let Some(style) = style {
        let active = match (&state.drag, hover) {
            (Some(d), _) => d
                .part()
                .zip(d.edits.first())
                .map(|(a, e)| (e.path.clone(), a)),
            (None, Some(pos)) => match target(pos, state) {
                Press::Gizmo(l, a) => Some((l, a)),
                _ => None,
            },
            _ => None,
        };
        // Turning a ring shows only that ring, on the layer grabbed (AE).
        let turn = state
            .drag
            .as_ref()
            .and_then(|d| Some((&d.edits.first()?.path, d.turn(view)?)));
        // Moving and scaling show only the part dragged and AE's readouts.
        let grabbed = state
            .drag
            .as_ref()
            .and_then(|d| d.edits.first().map(|e| (&e.path, d)));
        let pointer = hover.unwrap_or_default();
        for l in crate::common::layers_in(comp, &selected) {
            let Some(g) = Gizmo::of(l, view, gizmo_axes(style, options.axis_mode)) else {
                continue;
            };
            if let Some((p, d)) = grabbed
                && let Some((part, start, now, position)) = d.moved()
            {
                if *p == l.path
                    && let Some(from) = view.project(start, true)
                {
                    let distance = (now - start).length();
                    gizmo3d::paint_move(painter, &g, view, part, from, pointer, distance, position);
                }
                continue;
            }
            if let Some((p, d)) = grabbed
                && let Some((world, position)) = d.knob_moved()
            {
                if *p == l.path
                    && let Some(from) = view.project(g.origin - world, true)
                {
                    gizmo3d::paint_knob_move(painter, &g, view, from, position);
                }
                continue;
            }
            if let Some((p, d)) = grabbed
                && let Some((part, factor, scale)) = d.scaled()
            {
                if *p == l.path {
                    gizmo3d::paint_scale(painter, &g, view, style, part, pointer, factor, scale);
                }
                continue;
            }
            match turn {
                Some((p, (axis, pointer, turned))) => {
                    if *p == l.path {
                        g.paint_turn(painter, view, style, axis, pointer, turned);
                    }
                }
                None => {
                    let on = active
                        .as_ref()
                        .filter(|(p, _)| *p == l.path)
                        .map(|(_, a)| *a);
                    g.paint(painter, view, style, on);
                }
            }
        }
    }
    let mut cursor = None;
    if let Some(f) = &state.free
        && let Some(pos) = hover
        && let Some(c) = f.cursor(view, pos)
    {
        return Some(c);
    }
    if !state.busy()
        && let Some(pos) = hover
    {
        match target(pos, state) {
            Press::Handle(_, h) => cursor = Some(handle_cursor(h)),
            // AE: Alt over a selected group's box shows the duplicate pointer.
            Press::Group(_) | Press::GroupHandle(..) if alt => {
                cursor = Some(CursorIcon::Copy);
            }
            // AE: the layer a click would pick shows its corners (Selection
            // and Rotation tools, not with Alt held).
            Press::Layer(l)
                if !selected.contains(&l)
                    && matches!(tool, Tool::Selection | Tool::Rotation)
                    && !ui.input(|i| i.modifiers.alt) =>
            {
                if let Some(el) = comp.layer(&l) {
                    let c = prefs.handle_color(label_color(stage, &l));
                    super::outlines::paint_layer_marks(painter, el, view, c);
                }
            }
            _ => {}
        }
    }
    cursor
}

/// The 3D gizmo of `tool` (the Selection tool's follows the 3D Gizmo mode).
fn gizmo_style(tool: Tool, mode: crate::tools::GizmoMode) -> Option<Style> {
    use crate::tools::GizmoMode;
    match (tool, mode) {
        // AE 26.2: the Rotation tool shows the Universal gizmo; its arcs set
        // Orientation or Rotation as the tool's Set option says.
        (Tool::Selection, GizmoMode::Rotation) => Some(Style::Rings),
        (Tool::Rotation, _) | (Tool::Selection, GizmoMode::Universal) => Some(Style::Universal),
        (Tool::Selection, GizmoMode::Scale) => Some(Style::Scale),
        (Tool::Selection, GizmoMode::Position) => Some(Style::Arrows),
        _ => None,
    }
}

/// Scaling is along the layer's own axes whatever the axis mode.
fn gizmo_axes(style: Style, mode: crate::tools::AxisMode) -> crate::tools::AxisMode {
    if style == Style::Scale {
        crate::tools::AxisMode::Local
    } else {
        mode
    }
}

/// The drag a press on gizmo `part` of `l` at comp pixel `at` starts;
/// `orientation`: rings set Orientation (not X / Y / Z Rotation).
fn gizmo_drag(
    g: &Gizmo,
    l: &EvaluatedLayer,
    view: &View,
    part: Part,
    at: DVec2,
    orientation: bool,
) -> Option<Kind> {
    let (camera, size) = view.camera?;
    // Scaling is along the layer's own axes, whatever the gizmo shows.
    let scale = |axes: [bool; 3], dir: DVec3| {
        Some(Kind::AxisScale {
            part,
            scale: axes,
            origin: g.origin,
            dir,
            camera: Box::new(camera),
            size,
            start: gizmo3d::along(&camera, size, at, g.origin, dir)?,
        })
    };
    let own = || Gizmo::of(l, view, crate::tools::AxisMode::Local).map(|g| g.axes);
    match part {
        Part::Ring(axis) => Some(Kind::Spin {
            axis,
            center: view.project(g.origin, true).map_or(at, |c| view.to_comp(c)),
            start: at,
            now: at,
            last: 0.0,
            sign: gizmo3d::spin_sign(&camera, g.origin, g.axes[axis]),
            orientation,
        }),
        Part::Arrow(axis) => Some(Kind::Axis {
            axis,
            origin: g.origin,
            dir: g.axes[axis],
            camera: Box::new(camera),
            size,
            start: gizmo3d::along(&camera, size, at, g.origin, g.axes[axis]).unwrap_or(0.0),
            press: at,
        }),
        Part::Plane(axis) => Some(Kind::PlaneMove {
            axis,
            origin: g.origin,
            normal: g.axes[axis],
            camera: Box::new(camera),
            size,
            start: gizmo3d::on_plane(&camera, size, at, g.origin, g.axes[axis])?,
        }),
        Part::Square(axis) => scale(std::array::from_fn(|i| i == axis), own()?[axis]),
        Part::Edge(axis) => {
            // Toward the bar: between the two axes as drawn.
            let g = Gizmo::of(l, view, crate::tools::AxisMode::Local)?;
            let dir = (g.shown((axis + 1) % 3) + g.shown((axis + 2) % 3)).normalize_or_zero();
            scale(std::array::from_fn(|i| i != axis), dir)
        }
        // The knob is a move with the view, started where it is pressed.
        Part::Knob => None,
        Part::Center => Some(Kind::UniformScale {
            start: at,
            length: f64::from(gizmo3d::screen_size(view) / view.scale.max(1e-6)),
        }),
    }
}

/// Put the edit of `primary` first (scale and rotate measure on it).
fn primary_first(mut d: TransformDrag, primary: &PrimPath) -> TransformDrag {
    if let Some(i) = d.edits.iter().position(|e| &e.path == primary) {
        d.edits.swap(0, i);
    }
    d
}

/// The box `masks` leave of their layer (left, top, right, bottom), without
/// feather and expansion; `None` when they can leave any of it.
fn shown_by_masks(masks: &[bae_anim::EvaluatedMask]) -> Option<[f64; 4]> {
    let mut shown: Option<Option<[f64; 4]>> = None;
    for mask in masks.iter().filter(|m| m.mode != "none") {
        let own = (!mask.inverted)
            .then(|| {
                let path = bae_vector::path::to_bez_path(&mask.shape);
                let r = bae_vector::kurbo::Shape::bounding_box(&path);
                (!path.is_empty()).then_some([r.x0, r.y0, r.x1, r.y1])
            })
            .flatten();
        let combine =
            |a: [f64; 4], b: [f64; 4], lo: fn(f64, f64) -> f64, hi: fn(f64, f64) -> f64| {
                [
                    lo(a[0], b[0]),
                    lo(a[1], b[1]),
                    hi(a[2], b[2]),
                    hi(a[3], b[3]),
                ]
            };
        shown = Some(match (mask.mode.as_str(), shown) {
            // A first mask that takes away starts from the whole layer.
            ("subtract", None) => None,
            ("subtract", Some(before)) => before,
            (_, None) => own,
            ("intersect" | "darken", Some(before)) => match (before, own) {
                (Some(a), Some(b)) => Some(combine(a, b, f64::max, f64::min)),
                (before, own) => before.or(own),
            },
            (_, Some(before)) => before
                .zip(own)
                .map(|(a, b)| combine(a, b, f64::min, f64::max)),
        });
    }
    shown.flatten()
}

/// The middle of a layer's content, in its own pixels.
fn content_center(comp: &EvaluatedComp, layer: &EvaluatedLayer) -> Option<DVec2> {
    use bae_model::LayerKind;
    if matches!(
        layer.kind,
        LayerKind::Camera | LayerKind::Light | LayerKind::Audio
    ) {
        return None;
    }
    let [left, top, width, height] = bae_anim::layer_source_rect(comp, layer, false);
    let (min, max) = (
        DVec2::new(left, top),
        DVec2::new(left + width, top + height),
    );
    if width <= 0.0 && height <= 0.0 {
        return None;
    }
    let (a, b) = match shown_by_masks(&layer.masks) {
        Some([x0, y0, x1, y1]) => {
            let (a, b) = (min.max(DVec2::new(x0, y0)), max.min(DVec2::new(x1, y1)));
            // Masks beside the content hide it: its own middle.
            if a.x < b.x && a.y < b.y {
                (a, b)
            } else {
                (min, max)
            }
        }
        None => (min, max),
    };
    Some((a + b) / 2.0)
}

/// Cmd/Ctrl double-click on the Pan Behind tool button (AE): the anchor point of
/// each selected layer moves to the center of its content, the layer stays in
/// place (Layer > Transform > Center Anchor Point in Layer Content). The content
/// is what `sourceRectAtTime` measures (a text's ink, not its box), within the
/// layer's masks (AE 26.2.1).
pub(super) fn center_anchors(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    info: &CompInfo,
    comp: &EvaluatedComp,
) {
    let (selected, time) = {
        let s = session.lock();
        (s.selected_layers.clone(), s.time(&info.path))
    };
    let mut edits = Vec::new();
    for l in crate::common::layers_in(comp, &selected) {
        let Some(center) = content_center(comp, l) else {
            continue;
        };
        let c = Affine::new(l.world_matrix).apply(center);
        let anchor = l.world_matrix.transform_point3(l.transform.anchor_point);
        let start = DVec2::new(anchor.x, anchor.y);
        let mut d = TransformDrag::new(
            cx.stage,
            comp,
            std::slice::from_ref(&l.path),
            Kind::Anchor {
                start,
                mode: transform::AnchorDrag::Compensate,
            },
        );
        d.update(c, false, None);
        edits.extend(d.commit(cx.stage, time));
    }
    if !edits.is_empty() {
        cx.invoke_with("attr.set_many", json!({ "edits": edits }));
    }
}

//! Transform drags of the selected layers in the Composition viewer: move
//! (Selection tool, with snapping), scale by a bounding-box handle (Selection
//! tool), rotate (Rotation tool) and move the anchor point (Pan Behind tool).
//! The drag is previewed by overriding the evaluated transforms and becomes one
//! `attr.set_many` on release (one undo step). Arrow-key nudging is here too.

use bae_anim::glam::{DMat4, DVec2, DVec3};
use bae_anim::{EvaluatedComp, EvaluatedLayer, Transform};
use bae_model::{LayerKind, PrimPath, Stage, Time, Value};
use bae_motion::query::{self, CompInfo};
use bae_ui::PanelContext;
use egui::{Color32, Painter, Pos2, Rect, Stroke};
use serde_json::json;

use bae_render::Camera;

use super::gizmo3d::Part;
use crate::render::{self, Affine, View};
use crate::session::SharedSession;

/// Snapping distance on screen (points): AE 26 snaps within 20 physical
/// pixels at 150 % (13.3 DIP) and not at 24 (16 DIP) (R1, transform-tools.md
/// §4).
pub(super) const SNAP_DISTANCE: f32 = 20.0 / 1.5;
/// Pick radius of bounding-box handles and the anchor point (points).
pub(super) const HANDLE_PICK: f32 = 5.0;
pub(super) const ANCHOR_PICK: f32 = 8.0;

/// One layer a drag changes.
pub(crate) struct LayerEdit {
    pub path: PrimPath,
    pub start: Transform,
    pub now: Transform,
    /// Parent space → comp space.
    parent: DMat4,
    three_d: bool,
}

impl LayerEdit {
    fn of(stage: &Stage, comp: &EvaluatedComp, l: &EvaluatedLayer) -> Self {
        let _ = stage;
        LayerEdit {
            path: l.path.clone(),
            start: l.transform,
            now: l.transform,
            parent: l
                .parent
                .map_or(DMat4::IDENTITY, |i| comp.layers[i].world_matrix),
            // Cameras and lights are always 3D.
            three_d: l.switches.three_d || matches!(l.kind, LayerKind::Camera | LayerKind::Light),
        }
    }

    /// A comp-space vector in parent space.
    fn to_parent(&self, d: DVec2) -> DVec3 {
        self.parent
            .inverse()
            .transform_vector3(DVec3::new(d.x, d.y, 0.0))
    }

    /// Layer space → comp space at the start of the drag.
    fn world(&self) -> DMat4 {
        self.parent * self.start.matrix(self.three_d)
    }
}

/// A bounding-box handle: corners and edge midpoints clockwise from the top left
/// (0 top left, 1 top, 2 top right, 3 right, 4 bottom right, 5 bottom, 6 bottom
/// left, 7 left).
pub(super) type Handle = usize;

/// Layer-space position of `handle` on `bounds`, and which axes it scales.
fn handle_point(bounds: (DVec2, DVec2), handle: Handle) -> (DVec2, bool, bool) {
    let (a, b) = bounds;
    let c = [a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)];
    let i = handle / 2;
    if handle.is_multiple_of(2) {
        (c[i], true, true)
    } else {
        let m = (c[i] + c[(i + 1) % 4]) / 2.0;
        // Handles 1 and 5 are on the top and bottom edges.
        (m, !i.is_multiple_of(2), i.is_multiple_of(2))
    }
}

/// The screen positions of a layer's handles (see [`Handle`]).
pub(super) fn handles(l: &EvaluatedLayer, view: &View) -> Option<[Pos2; 8]> {
    let q = render::bounds_quad(l, view, &Affine::new(DMat4::IDENTITY))?;
    let mut out = [Pos2::ZERO; 8];
    for i in 0..4 {
        out[2 * i] = q[i];
        out[2 * i + 1] = q[i] + (q[(i + 1) % 4] - q[i]) / 2.0;
    }
    Some(out)
}

/// The anchor point of a layer on screen (far off screen behind the camera).
pub(super) fn anchor_screen(l: &EvaluatedLayer, view: &View) -> Pos2 {
    let a = l.world_matrix.transform_point3(l.transform.anchor_point);
    view.project(a, render::is_3d(l))
        .unwrap_or(Pos2::new(f32::MAX, f32::MAX))
}

/// What a Pan Behind (Anchor Point) drag changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AnchorDrag {
    /// The anchor point; Position compensates so the layer stays.
    Compensate,
    /// The anchor point only (Alt/Opt): the layer shifts with it (AE).
    AnchorOnly,
    /// Dragging elsewhere on the layer: the content pans behind the anchor.
    Pan,
}

/// What a drag does.
pub(crate) enum Kind {
    Move {
        start: DVec2,
    },
    Scale {
        handle: Handle,
        bounds: (DVec2, DVec2),
    },
    Rotate {
        center: DVec2,
        start: DVec2,
        /// Unwrapped angle change of the last frame (degrees).
        last: f64,
        /// Set Orientation (not Rotation) on 3D layers.
        orientation: bool,
    },
    Anchor {
        start: DVec2,
        mode: AnchorDrag,
    },
    /// A 3D layer's axis arrow: Position along `dir` (comp space, unit).
    Axis {
        axis: usize,
        origin: DVec3,
        dir: DVec3,
        camera: Box<Camera>,
        size: DVec2,
        /// Where along the axis the drag started.
        start: f64,
        /// The press (comp pixels): Shift moves 10 times as far from it.
        press: DVec2,
    },
    /// A 3D layer's plane square: Position in the plane through `origin`
    /// across `normal`, by where the pointer meets it.
    PlaneMove {
        axis: usize,
        origin: DVec3,
        normal: DVec3,
        camera: Box<Camera>,
        size: DVec2,
        /// Where the pointer met the plane at the start.
        start: DVec3,
    },
    /// A 3D layer's scale square or triangle edge (`part`): Scale the axes
    /// in `scale` by how far along `dir` the pointer is from `origin`,
    /// relative to where it started.
    AxisScale {
        part: Part,
        scale: [bool; 3],
        origin: DVec3,
        dir: DVec3,
        camera: Box<Camera>,
        size: DVec2,
        start: f64,
    },
    /// The Scale gizmo's centre knob: all three axes, twice as large for a
    /// drag right (or up) by `length` comp pixels.
    UniformScale {
        start: DVec2,
        length: f64,
    },
    /// A 3D layer's rotation ring: X / Y / Z Rotation (or Orientation) `axis`.
    Spin {
        axis: usize,
        center: DVec2,
        start: DVec2,
        /// The pointer now.
        now: DVec2,
        last: f64,
        /// +1 or −1: a clockwise drag turns this way about the axis.
        sign: f64,
        orientation: bool,
    },
}

/// Shift turns a ring in steps of this many degrees.
const SPIN_STEP: f64 = 15.0;

/// The plane a 3D layer moves in when dragged: parallel to the view at the
/// grabbed layer's depth.
#[derive(Clone, Copy)]
pub(crate) struct ViewPlane {
    pub camera: Camera,
    pub size: DVec2,
    pub depth: f64,
}

/// The point that snaps and what it snaps to (comp space).
struct Snapping {
    feature: DVec2,
    targets: Vec<DVec2>,
}

/// The 9 snap features of a layer: bounds corners, edge midpoints and center
/// (comp space).
/// A layer's snapping features (AE): its 9 bound points, its anchor point
/// (`anchor`), the vertices of its masks and shape paths and, with `inner`,
/// the features of the layers inside a collapsed pre-comp.
fn features(l: &EvaluatedLayer, anchor: bool, inner: bool, out: &mut Vec<DVec2>) {
    if inner
        && l.switches.collapse_transformation
        && let bae_anim::LayerSource::Comp {
            nested: Some(nested),
            ..
        } = &l.source
    {
        let (m, flat) = (Affine::new(l.world_matrix), Affine::new(l.flat_matrix));
        for n in nested
            .layers
            .iter()
            .filter(|n| n.visible && !matches!(n.kind, LayerKind::Camera | LayerKind::Light))
        {
            let mut own = Vec::new();
            features(n, true, true, &mut own);
            // 2D layers stay 2D, also in a 3D pre-comp.
            let m = if render::is_3d(n) { &m } else { &flat };
            out.extend(own.into_iter().map(|p| m.apply(p)));
        }
    }
    if anchor {
        let a = l.world_matrix.transform_point3(l.transform.anchor_point);
        out.push(DVec2::new(a.x, a.y));
    }
    let mut paths = Vec::new();
    for m in &l.masks {
        paths.push((m.shape.clone(), l.world_matrix));
    }
    if l.kind == LayerKind::Shape {
        let mut shapes = Vec::new();
        super::overlay::shape_paths(
            &l.contents,
            &l.world_matrix,
            egui::Color32::TRANSPARENT,
            &mut shapes,
        );
        paths.extend(shapes.into_iter().map(|p| (p.path, p.to_comp)));
    }
    for (path, m) in paths {
        let m = Affine::new(m);
        out.extend(
            path.vertices
                .iter()
                .map(|v| m.apply(DVec2::new(v[0], v[1]))),
        );
    }
    if let Some((a, b)) = render::layer_bounds(l) {
        let m = Affine::new(l.world_matrix);
        let c = (a + b) / 2.0;
        for p in [
            a,
            DVec2::new(c.x, a.y),
            DVec2::new(b.x, a.y),
            DVec2::new(b.x, c.y),
            b,
            DVec2::new(c.x, b.y),
            DVec2::new(a.x, b.y),
            DVec2::new(a.x, c.y),
            c,
        ] {
            out.push(m.apply(p));
        }
    }
}

/// A drag of the selected layers.
pub(crate) struct TransformDrag {
    pub edits: Vec<LayerEdit>,
    pub kind: Kind,
    snapping: Option<Snapping>,
    /// The point snapped to in the last frame (comp space).
    guide: Option<DVec2>,
    /// The grabbed feature where it is now, while snapping is on (AE
    /// highlights it).
    feature_now: Option<DVec2>,
    /// Guides and grid lines the snapping point snaps to (View ▸ Snap to
    /// Guides / Grid): `(vertical, at)` comp pixels, within `line_snap`.
    lines: Vec<(bool, f64)>,
    line_snap: f64,
    /// 3D layers move in this plane (Move).
    plane: Option<ViewPlane>,
    /// A move from the 3D gizmo's knob: Shift moves ten times as far
    /// instead of locking an axis (AE 26.2).
    pub knob: bool,
}

impl TransformDrag {
    /// A drag of `layers` (they must be in `comp`).
    pub fn new(stage: &Stage, comp: &EvaluatedComp, layers: &[PrimPath], kind: Kind) -> Self {
        let edits = crate::common::layers_in(comp, layers)
            .map(|l| LayerEdit::of(stage, comp, l))
            .collect();
        TransformDrag {
            edits,
            kind,
            snapping: None,
            guide: None,
            feature_now: None,
            lines: Vec::new(),
            line_snap: 0.0,
            plane: None,
            knob: false,
        }
    }

    /// Guide and grid lines to snap to, within `distance` comp pixels.
    pub fn with_lines(mut self, lines: Vec<(bool, f64)>, distance: f64) -> Self {
        self.lines = lines;
        self.line_snap = distance;
        self
    }

    /// 3D layers move parallel to the view (through `plane`'s camera).
    pub fn with_plane(mut self, plane: Option<ViewPlane>) -> Self {
        self.plane = plane;
        self
    }

    /// Snapping as AE 26 does it (R1, transform-tools.md §4): only one point
    /// snaps — for a move, the feature of the grabbed layer nearest the grab
    /// point; for an anchor drag, the anchor — point to point to the features
    /// of the other visible layers (and, dragging the anchor, of its own
    /// layer). A layer's features are its 9 bound points, its anchor point and
    /// its mask and shape path vertices (AE). The comp frame is not a target.
    pub fn with_snapping(
        mut self,
        comp: &EvaluatedComp,
        primary: &PrimPath,
        grab: DVec2,
        inner: bool,
    ) -> Self {
        let anchor = matches!(
            self.kind,
            Kind::Anchor {
                mode: AnchorDrag::Compensate,
                ..
            }
        );
        if !matches!(self.kind, Kind::Move { .. }) && !anchor {
            return self;
        }
        let moving: Vec<&PrimPath> = self.edits.iter().map(|e| &e.path).collect();
        let mut own = Vec::new();
        let mut targets = Vec::new();
        for l in &comp.layers {
            if moving.contains(&&l.path) {
                // Dragging the anchor: not to itself.
                if &l.path == primary {
                    features(l, !anchor, inner, &mut own);
                }
            } else if l.visible && !matches!(l.kind, LayerKind::Camera | LayerKind::Light) {
                features(l, true, inner, &mut targets);
            }
        }
        let feature = if anchor {
            targets.extend(own);
            grab
        } else {
            match own
                .iter()
                .min_by(|a, b| a.distance(grab).total_cmp(&b.distance(grab)))
            {
                Some(f) => *f,
                None => return self,
            }
        };
        self.snapping = Some(Snapping { feature, targets });
        self
    }

    /// Follow the pointer (comp space). `snap`: snapping distance in comp
    /// pixels, when snapping is on for this frame.
    pub fn update(&mut self, p: DVec2, shift: bool, snap: Option<f64>) {
        self.guide = None;
        self.feature_now = None;
        // Move and anchor drags: the pointer offset, axis-locked with Shift
        // (moves), then snapped.
        let offset = match self.kind {
            Kind::Move { start } | Kind::Anchor { start, .. } => {
                let lock = shift && !self.knob && matches!(self.kind, Kind::Move { .. });
                let axis = |mut d: DVec2| {
                    if lock {
                        // AE 26: |dx| ≥ |dy| locks horizontally (R1).
                        if (p - start).x.abs() >= (p - start).y.abs() {
                            d.y = 0.0;
                        } else {
                            d.x = 0.0;
                        }
                    }
                    d
                };
                let fast = if shift && self.knob { 10.0 } else { 1.0 };
                let mut d = axis((p - start) * fast);
                if let Some(t) = self.snap_target(d, snap) {
                    d = axis(t - self.snapping.as_ref().expect("snapping").feature);
                    self.guide = Some(t);
                } else if let Some(s) = &self.snapping {
                    // Guides and grid lines: each axis on its own.
                    let f = s.feature + d;
                    let near = |vertical: bool, v: f64| {
                        self.lines
                            .iter()
                            .filter(|(vv, at)| *vv == vertical && (v - at).abs() <= self.line_snap)
                            .min_by(|a, b| (v - a.1).abs().total_cmp(&(v - b.1).abs()))
                            .map(|(_, at)| *at)
                    };
                    if let Some(x) = near(true, f.x) {
                        d.x += x - f.x;
                    }
                    if let Some(y) = near(false, f.y) {
                        d.y += y - f.y;
                    }
                }
                if snap.is_some() {
                    self.feature_now = self.snapping.as_ref().map(|s| s.feature + d);
                }
                d
            }
            _ => DVec2::ZERO,
        };
        match &mut self.kind {
            Kind::Move { start } => {
                let d = offset;
                let start = *start;
                let world = self.plane.map(|v| {
                    v.camera.unproject(start + d, v.depth, v.size)
                        - v.camera.unproject(start, v.depth, v.size)
                });
                for e in &mut self.edits {
                    e.now.position = e.start.position
                        + match world {
                            Some(w) if e.three_d => e.parent.inverse().transform_vector3(w),
                            _ => e.to_parent(d),
                        };
                }
            }
            Kind::Axis {
                origin,
                dir,
                camera,
                size,
                start,
                press,
                ..
            } => {
                // AE 26.2: Shift moves ten times as fast.
                let q = if shift {
                    *press + (p - *press) * 10.0
                } else {
                    p
                };
                let Some(t) = super::gizmo3d::along(camera, *size, q, *origin, *dir) else {
                    return;
                };
                let w = *dir * (t - *start);
                for e in &mut self.edits {
                    e.now.position = e.start.position + e.parent.inverse().transform_vector3(w);
                }
            }
            Kind::PlaneMove {
                origin,
                normal,
                camera,
                size,
                start,
                ..
            } => {
                let Some(hit) = super::gizmo3d::on_plane(camera, *size, p, *origin, *normal) else {
                    return;
                };
                let w = hit - *start;
                for e in &mut self.edits {
                    e.now.position = e.start.position + e.parent.inverse().transform_vector3(w);
                }
            }
            Kind::AxisScale {
                scale,
                origin,
                dir,
                camera,
                size,
                start,
                ..
            } => {
                let Some(t) = super::gizmo3d::along(camera, *size, p, *origin, *dir) else {
                    return;
                };
                if start.abs() < 1e-6 {
                    return;
                }
                let ratio = t / *start;
                // AE 26.2: Shift scales all three axes alike.
                let scale = if shift { [true; 3] } else { *scale };
                for e in &mut self.edits {
                    for i in (0..3).filter(|&i| scale[i]) {
                        e.now.scale[i] = e.start.scale[i] * ratio;
                    }
                }
            }
            Kind::UniformScale { start, length } => {
                let d = p - *start;
                let ratio = 1.0 + (d.x - d.y) / length.max(1e-6);
                for e in &mut self.edits {
                    e.now.scale = e.start.scale * ratio;
                }
            }
            Kind::Spin {
                axis,
                center,
                start,
                now,
                last,
                sign,
                orientation,
            } => {
                *now = p;
                let a0 = (*start - *center).to_angle().to_degrees();
                let a1 = (p - *center).to_angle().to_degrees();
                let mut delta = a1 - a0;
                delta += ((*last - delta) / 360.0).round() * 360.0;
                *last = delta;
                delta *= *sign;
                let i = *axis;
                let pick = |t: &Transform| {
                    if *orientation {
                        t.orientation[i]
                    } else {
                        t.rotation[i]
                    }
                };
                if shift && let Some(e0) = self.edits.first() {
                    let r0 = pick(&e0.start);
                    delta = ((r0 + delta) / SPIN_STEP).round() * SPIN_STEP - r0;
                }
                for e in &mut self.edits {
                    if *orientation {
                        e.now.orientation[i] = e.start.orientation[i] + delta;
                    } else {
                        e.now.rotation[i] = e.start.rotation[i] + delta;
                    }
                }
            }
            Kind::Scale { handle, bounds } => {
                let Some(e0) = self.edits.first() else {
                    return;
                };
                let (hp, ax, ay) = handle_point(*bounds, *handle);
                // The pointer in the layer's space as if its scale were 100 %.
                let mut unit = e0.start;
                unit.scale = DVec3::new(100.0, 100.0, unit.scale.z);
                let m = e0.parent * unit.matrix(e0.three_d);
                let x = m.inverse().transform_point3(DVec3::new(p.x, p.y, 0.0));
                let a = e0.start.anchor_point;
                let q = DVec2::new(x.x - a.x, x.y - a.y);
                let d = DVec2::new(hp.x - a.x, hp.y - a.y);
                let s0 = e0.start.scale;
                let (mut rx, mut ry) = (1.0, 1.0);
                if shift && ax && ay {
                    // A corner keeps the proportions with the larger of the two
                    // ratios (AE 26: max(|sx|, |sy|), R1 transform-tools.md §1).
                    let ratio = |q: f64, d: f64, s: f64| {
                        if d.abs() > 1e-9 && s.abs() > 1e-9 {
                            100.0 * q / d / s
                        } else {
                            1.0
                        }
                    };
                    let (sx, sy) = (ratio(q.x, d.x, s0.x), ratio(q.y, d.y, s0.y));
                    let m = if sx.abs() >= sy.abs() { sx } else { sy };
                    (rx, ry) = (m, m);
                } else if shift {
                    // Keep the proportions: the handle moves along its line
                    // through the anchor.
                    let dd = DVec2::new(
                        if ax { s0.x * d.x / 100.0 } else { 0.0 },
                        if ay { s0.y * d.y / 100.0 } else { 0.0 },
                    );
                    let qq = DVec2::new(if ax { q.x } else { 0.0 }, if ay { q.y } else { 0.0 });
                    if dd.length_squared() > 1e-12 {
                        let k = qq.dot(dd) / dd.length_squared();
                        (rx, ry) = (k, k);
                    }
                } else {
                    if ax && d.x.abs() > 1e-9 && s0.x.abs() > 1e-9 {
                        rx = 100.0 * q.x / d.x / s0.x;
                    }
                    if ay && d.y.abs() > 1e-9 && s0.y.abs() > 1e-9 {
                        ry = 100.0 * q.y / d.y / s0.y;
                    }
                }
                for e in &mut self.edits {
                    let s = e.start.scale;
                    e.now.scale = DVec3::new(s.x * rx, s.y * ry, s.z);
                }
            }
            Kind::Rotate {
                center,
                start,
                last,
                orientation,
            } => {
                let a0 = (*start - *center).to_angle().to_degrees();
                let a1 = (p - *center).to_angle().to_degrees();
                let mut delta = a1 - a0;
                // Unwrap: the change closest to last frame's.
                delta += ((*last - delta) / 360.0).round() * 360.0;
                *last = delta;
                if let Some(e0) = self.edits.first() {
                    let r0 = if *orientation && e0.three_d {
                        e0.start.orientation.z
                    } else {
                        e0.start.rotation.z
                    };
                    if shift {
                        // 45° steps of the resulting rotation.
                        delta = ((r0 + delta) / 45.0).round() * 45.0 - r0;
                    }
                }
                for e in &mut self.edits {
                    if *orientation && e.three_d {
                        e.now.orientation.z = e.start.orientation.z + delta;
                    } else {
                        e.now.rotation.z = e.start.rotation.z + delta;
                    }
                }
            }
            Kind::Anchor { mode, .. } => {
                let mode = *mode;
                let d = offset;
                for e in &mut self.edits {
                    let local = e
                        .world()
                        .inverse()
                        .transform_vector3(DVec3::new(d.x, d.y, 0.0));
                    match mode {
                        AnchorDrag::Compensate => {
                            e.now.anchor_point = e.start.anchor_point + local;
                            e.now.position = e.start.position + e.to_parent(d);
                        }
                        AnchorDrag::AnchorOnly => e.now.anchor_point = e.start.anchor_point + local,
                        AnchorDrag::Pan => e.now.anchor_point = e.start.anchor_point - local,
                    }
                }
            }
        }
    }

    /// The target within `snap` comp pixels of the snapping point moved by `d`.
    fn snap_target(&self, d: DVec2, snap: Option<f64>) -> Option<DVec2> {
        let (thr, s) = (snap?, self.snapping.as_ref()?);
        let f = s.feature + d;
        s.targets
            .iter()
            .filter(|t| t.distance(f) <= thr)
            .min_by(|a, b| a.distance(f).total_cmp(&b.distance(f)))
            .copied()
    }

    /// Snapping as AE shows it: the grabbed feature as a small square while
    /// snapping is on, filled once it snaps, with a target mark on the point
    /// snapped to.
    pub fn paint_guides(&self, painter: &Painter, view: &View, _info: &CompInfo) {
        let color = Color32::from_rgb(0x52, 0xb8, 0xff);
        let stroke = Stroke::new(1.0, color);
        if let Some(f) = self.feature_now {
            let r = Rect::from_center_size(view.to_screen(f), egui::vec2(7.0, 7.0));
            if self.guide.is_some() {
                painter.rect_filled(r, 0.0, color);
            } else {
                painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
            }
        }
        if let Some(t) = self.guide {
            let c = view.to_screen(t);
            painter.circle_stroke(c, 5.0, stroke);
            painter.line_segment([c - egui::vec2(8.0, 0.0), c + egui::vec2(8.0, 0.0)], stroke);
            painter.line_segment([c - egui::vec2(0.0, 8.0), c + egui::vec2(0.0, 8.0)], stroke);
        }
    }

    /// The gizmo part a 3D gizmo drag holds.
    pub fn part(&self) -> Option<Part> {
        match self.kind {
            Kind::Axis { axis, .. } => Some(Part::Arrow(axis)),
            Kind::PlaneMove { axis, .. } => Some(Part::Plane(axis)),
            Kind::AxisScale { part, .. } => Some(part),
            Kind::UniformScale { .. } => Some(Part::Center),
            Kind::Spin { axis, .. } => Some(Part::Ring(axis)),
            _ => None,
        }
    }

    /// An arrow or plane drag: the part, where the gizmo's origin started and
    /// is now (comp space), and the grabbed layer's new position.
    pub fn moved(&self) -> Option<(Part, DVec3, DVec3, DVec3)> {
        let origin = match self.kind {
            Kind::Axis { origin, .. } | Kind::PlaneMove { origin, .. } => origin,
            _ => return None,
        };
        let e = self.edits.first()?;
        let world = e
            .parent
            .transform_vector3(e.now.position - e.start.position);
        Some((self.part()?, origin, origin + world, e.now.position))
    }

    /// A knob drag: how far the grabbed layer moved (comp space) and its new
    /// position.
    pub fn knob_moved(&self) -> Option<(DVec3, DVec3)> {
        if !self.knob {
            return None;
        }
        let e = self.edits.first()?;
        let world = e
            .parent
            .transform_vector3(e.now.position - e.start.position);
        Some((world, e.now.position))
    }

    /// A gizmo scale: the part, the factor and the grabbed layer's new Scale.
    pub fn scaled(&self) -> Option<(Part, f64, DVec3)> {
        let axis = match self.kind {
            Kind::AxisScale { scale, .. } => scale.iter().position(|&s| s)?,
            Kind::UniformScale { .. } => 0,
            _ => return None,
        };
        let e = self.edits.first()?;
        let factor = if e.start.scale[axis].abs() > 1e-9 {
            e.now.scale[axis] / e.start.scale[axis]
        } else {
            1.0
        };
        Some((self.part()?, factor, e.now.scale))
    }

    /// A ring drag: its axis, the pointer at the start and now (screen), and
    /// the degrees turned.
    pub fn turn(&self, view: &View) -> Option<(usize, [Pos2; 2], f64)> {
        let Kind::Spin {
            axis,
            start,
            now,
            orientation,
            ..
        } = self.kind
        else {
            return None;
        };
        let e = self.edits.first()?;
        let turned = if orientation {
            e.now.orientation[axis] - e.start.orientation[axis]
        } else {
            e.now.rotation[axis] - e.start.rotation[axis]
        };
        Some((axis, [view.to_screen(start), view.to_screen(now)], turned))
    }

    /// Whether anything changed.
    pub fn changed(&self) -> bool {
        self.edits.iter().any(|e| e.now != e.start)
    }

    /// The `attr.set_many` edits of the drag.
    /// How far the masks of `e`'s layer move (layer space) so they stay
    /// where they are while Pan Behind slides the content under them (AE).
    pub fn mask_shift(&self, e: &LayerEdit) -> Option<DVec2> {
        matches!(
            self.kind,
            Kind::Anchor {
                mode: AnchorDrag::Pan,
                ..
            }
        )
        .then(|| {
            let d = e.now.anchor_point - e.start.anchor_point;
            DVec2::new(d.x, d.y)
        })
        .filter(|d| *d != DVec2::ZERO)
    }

    /// The properties the drag changes so far (prim, attribute), for what
    /// others on a shared project see this user editing.
    pub fn props(&self, stage: &Stage) -> Vec<(PrimPath, String)> {
        self.commit(stage, Time::ZERO)
            .iter()
            .filter_map(|e| {
                let path = PrimPath::new(e["path"].as_str()?).ok()?;
                Some((path, e["attr"].as_str()?.to_owned()))
            })
            .collect()
    }

    pub fn commit(&self, stage: &Stage, time: Time) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        for e in &self.edits {
            if let Some(d) = self.mask_shift(e) {
                mask_edits(stage, &e.path, d, &mut out);
            }
            let t = query::to_key_time(stage, &e.path, time);
            let mut push = |attr: &str, v: Value| {
                out.push(json!({"path": e.path, "attr": attr, "time": t, "value": v}));
            };
            let v3 = |v: DVec3| Value::Vec3([v.x, v.y, v.z]);
            if e.now.position != e.start.position {
                position_edits(stage, &e.path, e.now.position, &mut push);
            }
            if e.now.anchor_point != e.start.anchor_point {
                push("transform:anchor_point", v3(e.now.anchor_point));
            }
            if e.now.scale != e.start.scale {
                push("transform:scale", v3(e.now.scale));
            }
            if e.now.rotation.x != e.start.rotation.x {
                push("transform:rotation_x", Value::Float(e.now.rotation.x));
            }
            if e.now.rotation.y != e.start.rotation.y {
                push("transform:rotation_y", Value::Float(e.now.rotation.y));
            }
            if e.now.rotation.z != e.start.rotation.z {
                push("transform:rotation", Value::Float(e.now.rotation.z));
            }
            if e.now.orientation != e.start.orientation {
                push("transform:orientation", v3(e.now.orientation));
            }
        }
        out
    }
}

/// The edits that move every mask path of `layer` by `d` (layer space), each
/// keyframe of an animated one.
fn mask_edits(stage: &Stage, layer: &PrimPath, d: DVec2, out: &mut Vec<serde_json::Value>) {
    let Ok(folder) = layer.child("masks") else {
        return;
    };
    for mask in stage.children(&folder) {
        let Some(spec) = query::attr_spec(stage, &mask, "path") else {
            continue;
        };
        let shifted = |v: &Value| match v {
            Value::Bezier(b) => {
                let mut b = b.clone();
                for p in &mut b.vertices {
                    *p = [p[0] + d.x, p[1] + d.y];
                }
                Some(Value::Bezier(b))
            }
            _ => None,
        };
        if spec.keyframes.is_empty() {
            if let Some(v) = spec.value.as_ref().and_then(shifted) {
                out.push(json!({"path": mask, "attr": "path", "time": Time::ZERO, "value": v}));
            }
        } else {
            for (t, k) in &spec.keyframes {
                if let Some(v) = shifted(&k.value) {
                    out.push(json!({"path": mask, "attr": "path", "time": t, "value": v}));
                }
            }
        }
    }
}

/// Position edits of a layer: `transform:position`, or X / Y / Z Position when
/// its dimensions are separated.
pub(super) fn position_edits(
    stage: &Stage,
    layer: &PrimPath,
    p: DVec3,
    push: &mut impl FnMut(&str, Value),
) {
    let separate = stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "transform:separate_dimensions"))
        .and_then(|v| v.as_bool())
        == Some(true);
    if separate {
        push("transform:position_x", Value::Float(p.x));
        push("transform:position_y", Value::Float(p.y));
        push("transform:position_z", Value::Float(p.z));
    } else {
        push("transform:position", Value::Vec3([p.x, p.y, p.z]));
    }
}

/// Arrow keys (`motion.layer.nudge_position`): move the selected layers by
/// `(dx, dy)` screen pixels at magnification `mag` (AE: 1 pixel at the current
/// magnification, Shift 10), one undo step.
pub(crate) fn nudge_layers(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    dx: f64,
    dy: f64,
    mag: f64,
) -> bool {
    let (comp_path, layers, time) = {
        let s = session.lock();
        let Some(c) = s.active_comp.clone() else {
            return false;
        };
        let t = s.time(&c);
        (c, s.selected_layers.clone(), t)
    };
    if layers.is_empty() {
        return false;
    }
    // The shared cache: only layers edited since the last nudge are compiled
    // again (compiling all of a big comp per key press took milliseconds).
    let eval = crate::common::action_eval(cx.resources);
    let Ok(comp) = eval.evaluate_comp(cx.stage, &comp_path, time) else {
        return false;
    };
    let mag = if mag > 0.0 { mag } else { 1.0 };
    let d = DVec2::new(dx / mag, dy / mag);
    let mut drag = TransformDrag::new(cx.stage, &comp, &layers, Kind::Move { start: DVec2::ZERO });
    drag.update(d, false, None);
    let edits = drag.commit(cx.stage, time);
    if edits.is_empty() {
        return false;
    }
    cx.invoke_with("attr.set_many", json!({ "edits": edits }));
    true
}

/// The marquee rectangle.
pub(super) fn paint_marquee(painter: &Painter, r: Rect) {
    painter.rect_filled(r, 0.0, Color32::from_white_alpha(18));
    painter.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, Color32::from_gray(200)),
        egui::StrokeKind::Middle,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_points_and_axes() {
        let b = (DVec2::new(0.0, 0.0), DVec2::new(100.0, 50.0));
        assert_eq!(handle_point(b, 0), (DVec2::new(0.0, 0.0), true, true));
        assert_eq!(handle_point(b, 1), (DVec2::new(50.0, 0.0), false, true));
        assert_eq!(handle_point(b, 3), (DVec2::new(100.0, 25.0), true, false));
        assert_eq!(handle_point(b, 4), (DVec2::new(100.0, 50.0), true, true));
        assert_eq!(handle_point(b, 5), (DVec2::new(50.0, 50.0), false, true));
        assert_eq!(handle_point(b, 7), (DVec2::new(0.0, 25.0), true, false));
    }
}

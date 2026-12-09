//! A two-node camera's or a spot / parallel light's point of interest, as AE
//! 26.2 lets you drag it in the 3D views: its target mark moves in the view's
//! plane through it, the layer's Position stays, and the layer turns to follow
//! (previewed live, one undo step).

use bae_anim::glam::{DMat4, DVec2, DVec3};
use bae_anim::{AutoOrientRotation, EvaluatedComp, EvaluatedLayer, LightType};
use bae_model::{AttrSpec, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_render::Camera;
use egui::{Color32, Painter, Pos2};
use serde_json::json;

use crate::render::View;
use crate::session::SharedSession;

const OWNER: &str = "target";
/// How close to the target mark a press grabs it (points).
pub(super) const PICK: f32 = 8.0;

/// The point of interest of `l` (comp space), when it aims at one.
pub(super) fn target(comp: &EvaluatedComp, l: &EvaluatedLayer) -> Option<DVec3> {
    let parent = l
        .parent
        .map_or(DMat4::IDENTITY, |p| comp.layers[p].world_matrix);
    if let Some(c) = &l.camera {
        return c
            .two_node
            .then(|| parent.transform_point3(c.point_of_interest));
    }
    let light = l.light.as_ref()?;
    (matches!(light.light_type, LightType::Spot | LightType::Parallel)
        && matches!(l.transform.auto_orient, AutoOrientRotation::YawPitch { .. }))
    .then(|| parent.transform_point3(light.point_of_interest))
}

/// The target marks of the selected cameras and lights (AE's crosshair).
pub(super) fn paint(
    painter: &Painter,
    comp: &EvaluatedComp,
    view: &View,
    selected: &[PrimPath],
    color: impl Fn(&PrimPath) -> Color32,
) {
    for l in comp.layers.iter().filter(|l| selected.contains(&l.path)) {
        if let Some(p) = target(comp, l).and_then(|t| view.project(t, true)) {
            super::paint_anchor_point(painter, p, color(&l.path));
        }
    }
}

pub(super) struct TargetDrag {
    pub layer: PrimPath,
    /// The point of interest at the press (parent space, and comp space).
    start: DVec3,
    world: DVec3,
    to_parent: DMat4,
    camera: Camera,
    size: DVec2,
    /// Where the press met the view plane through the target.
    grab: DVec3,
    /// The point of interest now (parent space).
    now: DVec3,
}

impl TargetDrag {
    pub fn new(comp: &EvaluatedComp, l: &EvaluatedLayer, view: &View, at: DVec2) -> Option<Self> {
        let (camera, size) = view.camera?;
        let world = target(comp, l)?;
        let to_parent = l
            .parent
            .map_or(DMat4::IDENTITY, |p| comp.layers[p].world_matrix)
            .inverse();
        let grab = super::gizmo3d::on_plane(&camera, size, at, world, camera.direction())?;
        let start = to_parent.transform_point3(world);
        Some(TargetDrag {
            layer: l.path.clone(),
            start,
            world,
            to_parent,
            camera,
            size,
            grab,
            now: start,
        })
    }

    /// Follows the pointer (comp pixels) and previews the result.
    pub fn update(&mut self, p: DVec2, session: &SharedSession) {
        let Some(hit) = super::gizmo3d::on_plane(
            &self.camera,
            self.size,
            p,
            self.world,
            self.camera.direction(),
        ) else {
            return;
        };
        self.now = self.start + self.to_parent.transform_vector3(hit - self.grab);
        let v = self.now;
        session.lock().key_preview = Some(crate::session::KeyPreview {
            owner: OWNER,
            specs: vec![bae_anim::AttrOverride {
                prim: self.layer.clone(),
                attr: bae_anim::schema::transform::POINT_OF_INTEREST.into(),
                spec: AttrSpec::with_value(Value::Vec3([v.x, v.y, v.z])),
            }],
            committed: None,
        });
    }

    pub fn changed(&self) -> bool {
        self.now != self.start
    }

    /// The `attr.set_many` edit (keyed at `time` when animated).
    pub fn commit(&self, stage: &Stage, time: Time) -> Vec<serde_json::Value> {
        let t = query::to_key_time(stage, &self.layer, time);
        let v = self.now;
        vec![json!({
            "path": self.layer,
            "attr": bae_anim::schema::transform::POINT_OF_INTEREST,
            "time": t,
            "value": Value::Vec3([v.x, v.y, v.z]),
        })]
    }
}

/// Ends the live preview: kept until the commit's command has run
/// (`revision`: the stage's before it), dropped at once otherwise.
pub(super) fn end_preview(session: &SharedSession, committed: Option<u64>) {
    let mut s = session.lock();
    match (committed, s.key_preview.as_mut()) {
        (_, Some(k)) if k.owner != OWNER => {}
        (Some(revision), Some(k)) => k.committed = Some((revision, std::time::Instant::now())),
        _ => s.key_preview = None,
    }
}

/// Whether `pos` is on the target mark of a selected camera or light.
pub(super) fn hit(
    comp: &EvaluatedComp,
    view: &View,
    selected: &[PrimPath],
    pos: Pos2,
) -> Option<PrimPath> {
    comp.layers
        .iter()
        .filter(|l| selected.contains(&l.path))
        .find(|l| {
            target(comp, l)
                .and_then(|t| view.project(t, true))
                .is_some_and(|p| p.distance(pos) <= PICK)
        })
        .map(|l| l.path.clone())
}

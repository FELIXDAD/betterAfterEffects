//! Create all tracked layers and their animation in a single document transaction.
use super::{Kept, SOLUTION, Solution};
use crate::{
    CreateLayer, LayersOutput,
    names::{localized, next_numbered},
    query,
    util::{ensure_unlocked, fail, set, write_attr},
};
use bae_anim::{
    LayerTiming,
    camera_points::{LINK, Link, Recorded, Removed, check, key_frame, recorded, unit},
    glam::{DMat3, DQuat, DVec3, EulerRot},
};
use bae_model::{
    AttrSpec, Command, CommandError, Keyframe, PrimPath, Stage, Time, Transaction, Value,
    effect::camera_tracks,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc};

/// The Character panel's size in a new project.
const TEXT_SIZE: f64 = 36.;
pub(super) const GROUND: &str = "tracker:ground";
/// The camera made from the solution.
pub const CAMERA: &str = "tracker:camera";
/// The reconstruction with what was measured, its frames at the times the layer
/// shows them now: the last one first when the layer was turned around. Without
/// samples when those are damaged.
pub fn solution(stage: &Stage, fx: &PrimPath) -> Result<Solution, CommandError> {
    let (mut solve, recorded) = cameras(stage, fx)?;
    let Some(recorded) = recorded else {
        return Ok(solve);
    };
    if let Some(points) = recorded.points() {
        for (i, f) in solve.frames.iter_mut().enumerate() {
            f.samples = points.samples(i).collect();
        }
        let link = recorded.link();
        solve.kept = link.measured.clone().map(|measured| Kept {
            measured,
            removed: link.removed.clone(),
        });
    }
    Ok(solve)
}
/// [`solution`] without what was measured, which is in the recording if there
/// is one. Without the points someone deleted.
fn cameras(
    stage: &Stage,
    fx: &PrimPath,
) -> Result<(Solution, Option<Arc<Recorded>>), CommandError> {
    let prim = stage.prim(fx);
    let data = prim.as_ref().and_then(|p| p.value(SOLUTION));
    let Some(Value::Bytes(data)) = data else {
        return Err(fail("Camera has not been solved"));
    };
    let mut solve: Solution = serde_json::from_slice(data).map_err(|e| fail(e.to_string()))?;
    if let Some([start, stretch]) = timing(stage, fx) {
        let now = query::key_timing(stage, fx);
        let start_time = Time(start as i64);
        let then = LayerTiming {
            start_time,
            stretch,
            ..now
        };
        for f in &mut solve.frames {
            f.time = query::moved_time(f.time, &then, &now);
        }
    }
    let recorded = prim.as_ref().and_then(recorded);
    for r in recorded.iter().flat_map(|r| &r.link().removed) {
        if r.frame.is_none() {
            solve.points.retain(|id, _| !r.ids.contains(id));
        }
    }
    Ok((solve, recorded))
}
/// The layer's start time and stretch when it was recorded.
fn timing(stage: &Stage, fx: &PrimPath) -> Option<[f64; 2]> {
    match super::attr(stage, fx, super::TIMING)? {
        Value::FloatList(timing) => timing.try_into().ok(),
        _ => None,
    }
}
/// Points deleted from a recording: only noted, so that it takes no time; the
/// solution and the measurements stay what they are until it is solved again.
fn without(
    stage: &Stage,
    fx: &PrimPath,
    recorded: Option<Arc<Recorded>>,
    removed: Removed,
) -> Result<Link, CommandError> {
    let mut link = match recorded {
        Some(recorded) => recorded.link().clone(),
        // An older project: the measurements are in the solution.
        None => {
            let prim = stage.prim(fx);
            let data = prim.as_ref().and_then(|p| p.value(SOLUTION));
            let Some(Value::Bytes(data)) = data else {
                return Err(fail("Camera has not been solved"));
            };
            let solve: Solution = serde_json::from_slice(data).map_err(|e| fail(e.to_string()))?;
            let (first, steps) = Link::grid(solve.frames.iter().map(|f| f.time));
            let now = query::key_timing(stage, fx);
            let then = timing(stage, fx).unwrap_or([now.start_time.0 as f64, now.stretch]);
            Link {
                solution: check(data),
                measured: None,
                first,
                steps,
                start: then[0] as i64,
                stretch: then[1],
                removed: Vec::new(),
            }
        }
    };
    link.removed.push(removed);
    Ok(link)
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Ground,
    /// Only the camera (the Create Camera button).
    Camera,
    Text,
    Solid,
    Null,
    Shadow,
    /// A text layer, solid or null at every point.
    Texts,
    Solids,
    Nulls,
    Delete,
}
#[derive(Deserialize, JsonSchema)]
pub struct Params {
    pub effect: PrimPath,
    pub points: BTreeSet<u32>,
    pub time: Time,
    pub action: Action,
}

/// Where the solver's world lies in the composition, as AE 26.2 places it
/// before a ground plane is set: the camera at a key frame of the solve stands
/// one zoom in front of the composition's center, and moves by the
/// composition's height from there to the last frame.
pub(super) struct World {
    pub rotation: DQuat,
    pub offset: DVec3,
    /// Composition pixels in one unit of the solver.
    pub unit: f64,
}
impl World {
    pub fn new(solve: &Solution) -> Self {
        let camera = solve.frames[key_frame(solve.method, solve.frames.len())].camera;
        let [width, height] = solve.size.map(f64::from);
        let unit = unit(height, solve.method, &solve.frames, &solve.points);
        let rotation = camera.quat().conjugate();
        let eye = DVec3::new(width * 0.5, height * 0.5, -camera.zoom);
        Self {
            rotation,
            offset: eye - rotation * camera.position() * unit,
            unit,
        }
    }
    fn position(&self, v: DVec3) -> [f64; 3] {
        (self.rotation * v * self.unit + self.offset).to_array()
    }
}
/// Where a target lies: its center, and its axes (x right, y down, z into the
/// surface).
#[derive(Clone, Copy)]
pub struct Plane {
    pub origin: DVec3,
    pub basis: DQuat,
}
impl Plane {
    /// The plane through `points` as a camera at `eye` turned by `camera`
    /// sees it. One or two points, or points on a line, face the camera.
    pub fn through(points: &[DVec3], eye: DVec3, camera: DQuat) -> Option<Self> {
        if points.is_empty() {
            return None;
        }
        let origin = points.iter().sum::<DVec3>() / points.len() as f64;
        let mut normal = camera * DVec3::Z;
        if points.len() >= 3 {
            let mut covariance = DMat3::ZERO;
            for p in points {
                let d = *p - origin;
                covariance += DMat3::from_cols(d * d.x, d * d.y, d * d.z);
            }
            let (v, q) = super::math::eigen(covariance.to_cols_array_2d());
            let mut order = [0, 1, 2];
            order.sort_by(|&a, &b| v[a].total_cmp(&v[b]));
            if v[order[1]] > 1e-9 * v[order[2]].max(1e-10) {
                let k = order[0];
                normal = DVec3::new(q[0][k], q[1][k], q[2][k]);
                if normal.dot(origin - eye) < 0. {
                    normal = -normal;
                }
            }
        }
        let right = camera * DVec3::X;
        let x = (right - normal * normal.dot(right))
            .try_normalize()
            .unwrap_or_else(|| normal.any_orthonormal_vector());
        Some(Self {
            origin,
            basis: DQuat::from_mat3(&DMat3::from_cols(x, normal.cross(x), normal)),
        })
    }
}
fn euler(q: DQuat) -> [f64; 3] {
    let (x, y, z) = q.to_euler(EulerRot::XYZ);
    [x, y, z].map(f64::to_degrees)
}
pub struct Attach;
impl Command for Attach {
    type Params = Params;
    type Output = LayersOutput;
    const ID: &'static str = "camera_tracker.attach";
    const TITLE: &'static str = "3D Camera Tracker";
    const DESCRIPTION: &'static str =
        "Set the ground plane or attach content to selected reconstructed points.";
    fn run(&self, tx: &mut Transaction<'_>, p: Params) -> Result<LayersOutput, CommandError> {
        let source = crate::effect::layer_of_effect(&p.effect)
            .ok_or_else(|| fail("Missing tracked layer"))?;
        ensure_unlocked(tx.stage(), [&source])?;
        let comp =
            query::owning_comp(tx.stage(), &source).ok_or_else(|| fail("Missing composition"))?;
        let info =
            query::comp_info(tx.stage(), &comp).ok_or_else(|| fail("Missing composition"))?;
        let (solve, recorded) = cameras(tx.stage(), &p.effect)?;
        // The frame shown at the current time, or the nearest after it.
        let (index, frame) = solve
            .frames
            .iter()
            .enumerate()
            .min_by_key(|(_, f)| (f.time > p.time, f.time.0.abs_diff(p.time.0)))
            .ok_or_else(|| fail("Missing solved frame"))?;
        let shown: BTreeSet<u32> = match (&recorded, p.points.is_empty()) {
            (_, true) => BTreeSet::new(),
            (Some(recorded), _) => {
                let points = recorded.points().into_iter();
                points
                    .flat_map(|r| r.samples(index))
                    .map(|s| s.id)
                    .collect()
            }
            (None, _) => frame.samples.iter().map(|s| s.id).collect(),
        };
        if p.action != Action::Camera && p.points.is_empty() || !p.points.is_subset(&shown) {
            return Err(fail("Select visible track points"));
        }
        if p.action == Action::Delete {
            let across = super::attr(tx.stage(), &p.effect, &bae_model::effect::param_attr(306))
                != Some(Value::Bool(false));
            let removed = Removed {
                ids: p.points.into_iter().collect(),
                frame: (!across).then_some(index as u32),
            };
            let link = without(tx.stage(), &p.effect, recorded, removed)?;
            super::let_go(tx, &p.effect)?;
            set(tx, &p.effect, LINK, link.value())?;
            set(tx, &p.effect, "tracker:needs_solve", Value::Bool(true))?;
            return Ok(LayersOutput { paths: vec![] });
        }
        let eye = frame.camera;
        let points: Vec<_> = p
            .points
            .iter()
            .filter_map(|id| Some((*id, DVec3::from_array(solve.points.get(id)?.world))))
            .collect();
        let places: Vec<_> = points.iter().map(|(_, p)| *p).collect();
        let target = Plane::through(&places, eye.position(), eye.quat())
            .ok_or_else(|| fail("Select solved track points"));
        if p.action == Action::Ground {
            let target = target?;
            let mut data = target.origin.to_array().to_vec();
            data.extend(target.basis.to_array());
            set(tx, &p.effect, GROUND, Value::FloatList(data))?;
            // Objects created after a new ground definition share a new camera.
            set(tx, &p.effect, CAMERA, Value::PrimRef(PrimPath::root()))?;
            return Ok(LayersOutput { paths: vec![] });
        }
        let mut world = World::new(&solve);
        if let Some(Value::FloatList(g)) = super::attr(tx.stage(), &p.effect, GROUND)
            && g.len() == 7
        {
            // The normal points from the camera into the ground: AE's +Y (down).
            world.rotation = DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2)
                * DQuat::from_array([g[3], g[4], g[5], g[6]]).conjugate();
            world.offset = -(world.rotation * DVec3::new(g[0], g[1], g[2])) * world.unit;
        }
        let first = solve.frames[0].camera;
        let mut paths = vec![];
        let existing = super::attr(tx.stage(), &p.effect, CAMERA)
            .and_then(|v| v.as_prim_ref().cloned())
            .filter(|c| {
                query::layer_kind(tx.stage(), c).as_deref() == Some("camera")
                    && query::owning_comp(tx.stage(), c).as_ref() == Some(&comp)
            });
        if existing.is_none() {
            let cam = create(
                tx,
                json!({"comp":comp,"kind":"camera","name":localized("3D Tracker Camera"),"camera":{"camera_type":"one_node","zoom":first.zoom}}),
            )?;
            let mut position = AttrSpec::default();
            let mut orientation = AttrSpec::default();
            let mut zoom = AttrSpec::default();
            let mut previous = euler(world.rotation * first.quat());
            for f in &solve.frames {
                let t = query::to_key_time(tx.stage(), &cam, f.time);
                position.keyframes.insert(
                    t,
                    Keyframe::linear(Value::Vec3(world.position(f.camera.position()))),
                );
                let mut angles = euler(world.rotation * f.camera.quat());
                for (a, b) in angles.iter_mut().zip(previous) {
                    *a = b + (*a - b + 180.).rem_euclid(360.) - 180.;
                }
                previous = angles;
                orientation
                    .keyframes
                    .insert(t, Keyframe::linear(Value::Vec3(angles)));
                zoom.keyframes
                    .insert(t, Keyframe::linear(Value::Float(f.camera.zoom)));
            }
            write_attr(tx, &cam, "transform:position", position)?;
            write_attr(tx, &cam, "transform:orientation", orientation)?;
            if solve.settings.shot == 2 {
                write_attr(tx, &cam, "camera:zoom", zoom)?;
            }
            set(tx, &p.effect, CAMERA, Value::PrimRef(cam.clone()))?;
            paths.push(cam);
        }
        if p.action == Action::Camera {
            return Ok(LayersOutput { paths });
        }
        let target = target?;
        let target_size = bae_anim::Evaluator::new()
            .evaluate_attribute(
                tx.stage(),
                &p.effect,
                &bae_model::effect::param_attr(409),
                p.time,
            )
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(100.);
        let side = info.height;
        let folder = query::layers_folder(&comp);
        let color = |id: u32| {
            let [r, g, b] = camera_tracks::color(id).map(|c| f64::from(c) / 255.);
            [r, g, b, 1.]
        };
        let each = matches!(p.action, Action::Texts | Action::Solids | Action::Nulls);
        for (i, &(id, point)) in points.iter().enumerate() {
            if i > 0 && !each {
                break;
            }
            // One object lies on the target, objects at the points face the
            // front.
            let (place, orientation) = if each {
                (point, [0.; 3])
            } else {
                (target.origin, euler(world.rotation * target.basis))
            };
            let named = |tx: &mut Transaction<'_>, name: &'static str| {
                next_numbered(tx, &folder, localized(name))
            };
            let (layer, scale) = match p.action {
                Action::Text | Action::Texts => {
                    let (text, scale) = if each {
                        ((i + 1).to_string(), 100.)
                    } else {
                        // The font's height fills the target.
                        let scale = target_size * f64::from(side) / TEXT_SIZE;
                        (localized("Text").to_owned(), scale)
                    };
                    let layer = json!({"comp":comp,"kind":"text","name":text,"text":text,"font_size":TEXT_SIZE,"color":[0.92,0.92,0.92,1.]});
                    (layer, scale)
                }
                Action::Null | Action::Nulls => {
                    let name = named(tx, "Track Null");
                    (
                        json!({"comp":comp,"kind":"null","name":name,"size":[20,20],"color":color(id)}),
                        100.,
                    )
                }
                Action::Shadow => {
                    let name = named(tx, "Shadow Catcher");
                    (
                        json!({"comp":comp,"kind":"solid","name":name,"size":[side,side],"color":[1.,1.,1.,1.]}),
                        2. * target_size,
                    )
                }
                _ => {
                    let name = named(tx, "Track Solid");
                    (
                        json!({"comp":comp,"kind":"solid","name":name,"size":[side,side],"color":color(id)}),
                        target_size,
                    )
                }
            };
            let object = create(tx, layer)?;
            set(tx, &object, "three_d", Value::Bool(true))?;
            for (key, value) in [
                ("transform:position", world.position(place)),
                ("transform:orientation", orientation),
                ("transform:scale", [scale; 3]),
            ] {
                set(tx, &object, key, Value::Vec3(value))?;
            }
            match p.action {
                Action::Shadow => set(tx, &object, "material:accepts_shadows", Value::Int(2))?,
                Action::Null | Action::Nulls => {}
                _ => set(tx, &object, "material:casts_shadows", Value::Int(1))?,
            }
            paths.push(object);
        }
        if p.action == Action::Shadow
            && !query::comp_layers(tx.stage(), &comp)
                .iter()
                .any(|l| query::layer_kind(tx.stage(), l).as_deref() == Some("light"))
        {
            // Right of and above the camera by the size of the picture.
            let aside = DVec3::new(f64::from(info.width), -f64::from(info.height), 0.);
            let at = eye.position() + eye.quat() * aside / world.unit;
            paths.push(create(
                tx,
                json!({"comp":comp,"kind":"light","position_3d":world.position(at),"light":{"light_type":"point","intensity":100.,"casts_shadows":true,"shadow_darkness":100.,"shadow_diffusion":0.}}),
            )?);
        }
        Ok(LayersOutput { paths })
    }
}
fn create(tx: &mut Transaction<'_>, args: serde_json::Value) -> Result<PrimPath, CommandError> {
    let params = serde_json::from_value(args).map_err(|e| fail(e.to_string()))?;
    Ok(CreateLayer.run(tx, params)?.path)
}

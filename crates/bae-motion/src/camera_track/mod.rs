//! Sparse reconstruction in AE coordinates (+X right, +Y down, +Z forward).
pub const FEATURES_SHADER: &str = include_str!("features.wgsl");
pub mod attach;
mod geometry;
mod initialize;
mod math;
use crate::{
    query,
    util::{ensure_unlocked, fail, set},
};
use bae_anim::glam::{DAffine2, DQuat, DVec2, DVec3};
use bae_model::{Command, CommandError, PrimPath, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn attr(stage: &Stage, path: &PrimPath, key: &str) -> Option<Value> {
    stage.prim(path).and_then(|p| query::static_value(&p, key))
}
pub const MATCH_NAME: &str = "ADBE 3D Tracker";
pub const ERROR: &str = "tracker:average_error";
pub const SOLUTION: &str = "tracker:solution";
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Settings {
    pub shot: i64,
    pub angle: f64,
    pub method: i64,
    pub detailed: bool,
}
impl Settings {
    pub fn read(stage: &Stage, fx: &PrimPath) -> Self {
        let get = |id| attr(stage, fx, &bae_model::effect::param_attr(id));
        Self {
            shot: get(403)
                .and_then(|v| v.as_f64().map(|n| n as i64))
                .unwrap_or(1),
            angle: get(414).and_then(|v| v.as_f64()).unwrap_or(0.),
            method: get(410)
                .and_then(|v| v.as_f64().map(|n| n as i64))
                .unwrap_or(1),
            detailed: get(36) == Some(Value::Bool(true)),
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Sample {
    pub id: u32,
    pub pixel: [f32; 2],
}
impl Sample {
    pub fn xy(self) -> DVec2 {
        DVec2::new(self.pixel[0] as f64, self.pixel[1] as f64)
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Pose {
    pub center: [f64; 3],
    pub rotation: [f64; 4],
    pub zoom: f64,
}
impl Pose {
    fn new(zoom: f64) -> Self {
        Self {
            center: [0.; 3],
            rotation: DQuat::IDENTITY.to_array(),
            zoom,
        }
    }
    pub fn quat(self) -> DQuat {
        DQuat::from_array(self.rotation)
    }
    pub fn position(self) -> DVec3 {
        DVec3::from_array(self.center)
    }
    /// Pixel relative to the optical centre.
    pub fn pixel(self, world: DVec3) -> Option<DVec2> {
        let p = self.quat().conjugate() * (world - self.position());
        (p.z > 1e-6).then(|| p.truncate() * (self.zoom / p.z))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Landmark {
    pub world: [f64; 3],
    pub error: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Frame {
    pub time: Time,
    /// Maps composition pixels back to the analyzed layer for overlays and export.
    pub layer_from_comp: [f64; 6],
    pub camera: Pose,
    pub samples: Vec<Sample>,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Solution {
    pub settings: Settings,
    pub size: [u32; 2],
    pub frames: Vec<Frame>,
    pub points: BTreeMap<u32, Landmark>,
    pub error: f64,
}

pub const SHORT: &str = "Too few frames. Extend the layer to at least two frames.";
pub const FEATURES: &str =
    "Too few distinct features. Try Detailed Analysis or use footage with more texture.";
pub const LINKS: &str =
    "Track points were lost. Split at cuts or try Detailed Analysis for fast motion.";
pub const DEPTH: &str =
    "Insufficient parallax. Try Tripod Pan for rotation or Mostly Flat Scene for a plane.";
pub const UNSTABLE: &str =
    "No consistent camera motion. Mask moving objects or split the shot and analyze again.";
pub struct Measurements {
    pub time: Time,
    pub samples: Vec<Sample>,
    pub layer_from_comp: [f64; 6],
}

pub fn solve(
    size: [u32; 2],
    mut frames: Vec<Measurements>,
    settings: Settings,
    cancelled: impl Fn() -> bool,
) -> Result<Solution, String> {
    if frames.len() < 2 || size.contains(&0) {
        return Err(SHORT.into());
    }
    let check = || {
        if cancelled() {
            Err("Tracking stopped".to_string())
        } else {
            Ok(())
        }
    };
    let width = f64::from(size[0]);
    let specified = if settings.shot == 4 {
        if !(0. < settings.angle && settings.angle < 180.) {
            return Err("Specify a horizontal angle of view between 0 and 180 degrees".into());
        }
        Some(crate::camera::lens::zoom_from_angle(settings.angle, width))
    } else {
        None
    };
    check()?;
    let scale = width.max(f64::from(size[1]));
    if frames.iter().any(|f| f.samples.len() < 6) {
        return Err(FEATURES.into());
    }
    initialize::split_tracks(&mut frames, size, check)?;
    let attempt = |method| {
        reconstruct(
            &frames,
            scale,
            Settings { method, ..settings },
            specified,
            check,
        )
    };
    let reconstruction = attempt(settings.method).or_else(|error| {
        // Pure rotation can have poor two-view support on a noisy or blurred
        // shot. Verify a constrained model across the shot before giving up.
        if settings.method != 1 {
            return Err(error);
        }
        check()?;
        attempt(5).or_else(|_| {
            check()?;
            attempt(4)
        })
    })?;
    let Reconstruction {
        cameras,
        points,
        error,
    } = reconstruction;
    Ok(Solution {
        settings,
        size,
        points,
        error,
        frames: frames
            .into_iter()
            .zip(cameras)
            .map(|(f, camera)| Frame {
                time: f.time,
                layer_from_comp: f.layer_from_comp,
                samples: f.samples,
                camera,
            })
            .collect(),
    })
}

struct Reconstruction {
    cameras: Vec<Pose>,
    points: BTreeMap<u32, Landmark>,
    error: f64,
}

fn reconstruct(
    frames: &[Measurements],
    scale: f64,
    settings: Settings,
    specified: Option<f64>,
    check: impl Fn() -> Result<(), String> + Copy,
) -> Result<Reconstruction, String> {
    let initialize::Seed {
        start,
        mut zoom,
        pan,
        plane,
        mut scene,
    } = initialize::choose(frames, scale, settings, specified, check)?;
    let variable = settings.shot == 2;
    let mut cameras = vec![Pose::new(zoom); frames.len()];
    let mut by_point: BTreeMap<u32, Vec<(usize, DVec2)>> = BTreeMap::new();
    for (i, frame) in frames.iter().enumerate() {
        let samples = &frame.samples;
        for &s in samples {
            by_point.entry(s.id).or_default().push((i, s.xy()));
        }
    }
    let seeds: std::collections::BTreeSet<_> = scene.keys().copied().collect();
    // Grow in both directions from the selected reference. Newly visible points
    // need a real baseline before joining the depth solve.
    for i in (start + 1..frames.len()).chain((0..start).rev()) {
        let samples = &frames[i].samples;
        check()?;
        let previous = if i > start { i - 1 } else { i + 1 };
        cameras[i] = geometry::refine(cameras[previous], samples, &scene, pan, variable, true)
            .ok_or(LINKS)?;
        for s in samples {
            if seeds.contains(&s.id) {
                continue;
            }
            let obs = &by_point[&s.id];
            let &(j, xy) = if i > start {
                &obs[obs.partition_point(|(j, _)| *j < start)]
            } else {
                &obs[obs.partition_point(|(j, _)| *j <= start) - 1]
            };
            // Update short-baseline depths as the camera moves away. The first
            // pair alone can have less parallax than the measurement noise.
            if scene.contains_key(&s.id)
                && (pan || plane.is_some() || !matches!(i.abs_diff(j), 4 | 12 | 24 | 48))
            {
                continue;
            }
            let c = cameras[j];
            let ray = c.quat() * (xy / c.zoom).extend(1.);
            let point = if pan {
                Some(ray * zoom)
            } else if let Some(normal) = plane {
                let depth = (zoom - normal.dot(c.position())) / normal.dot(ray);
                (depth > 0. && depth.is_finite()).then(|| c.position() + ray * depth)
            } else if i != j && c.position().distance(cameras[i].position()) > 0.025 {
                let first = obs.partition_point(|(k, _)| *k < i.min(j));
                let end = obs.partition_point(|(k, _)| *k <= i.max(j));
                geometry::triangulate(obs[first..end].iter().map(|&(k, xy)| (cameras[k], xy)))
            } else {
                None
            };
            if let Some(p) = point
                && c.pixel(p).is_some_and(|v| v.distance(xy) < 2.)
                && cameras[i].pixel(p).is_some_and(|v| v.distance(s.xy()) < 2.)
            {
                scene.insert(s.id, p);
            }
        }
    }
    // Block coordinate bundle adjustment: solve 3D points against all their rays, then
    // re-estimate each camera against the same world. The seed camera fixes the gauge.
    let rounds = if pan || plane.is_some() {
        1
    } else if settings.detailed {
        10
    } else {
        5
    };
    for _ in 0..rounds {
        check()?;
        if !pan && plane.is_none() {
            for (&id, obs) in &by_point {
                if let Some(p) = geometry::adjust_point(&cameras, obs, scene.get(&id).copied()) {
                    scene.insert(id, p);
                }
            }
        }
        for (i, frame) in frames.iter().enumerate() {
            if i == start {
                continue;
            }
            let samples = &frame.samples;
            check()?;
            cameras[i] = geometry::refine(cameras[i], samples, &scene, pan, variable, false)
                .ok_or(UNSTABLE)?;
        }
        if specified.is_none() && !variable && !pan && plane.is_none() {
            let (mut num, mut den) = (0., 0.);
            for (i, frame) in frames.iter().enumerate() {
                let samples = &frame.samples;
                for s in samples {
                    if let Some(x) = scene.get(&s.id).and_then(|&p| cameras[i].pixel(p)) {
                        let u = x / zoom;
                        let w = 1. / (1. + x.distance_squared(s.xy()));
                        num += w * u.dot(s.xy());
                        den += w * u.length_squared();
                    }
                }
            }
            if den > 0. {
                zoom = (num / den).clamp(scale * 0.1, scale * 10.);
                for c in &mut cameras {
                    c.zoom = zoom;
                }
            }
        }
    }
    // Keep the exported world aligned to the first camera, regardless of seed.
    let origin = cameras[0];
    let inverse = origin.quat().conjugate();
    for c in &mut cameras {
        c.center = (inverse * (c.position() - origin.position())).to_array();
        c.rotation = (inverse * c.quat()).normalize().to_array();
    }
    for p in scene.values_mut() {
        *p = inverse * (*p - origin.position());
    }
    let mut points = BTreeMap::new();
    let (mut sum, mut count) = (0., 0);
    for (id, p) in scene {
        let obs = &by_point[&id];
        let err: Option<f64> = obs
            .iter()
            .map(|&(i, xy)| {
                cameras[i]
                    .pixel(p)
                    .map(|v| v.distance(xy))
                    .filter(|e| *e <= 8.)
            })
            .sum();
        if let Some(e) = err
            && obs.len() >= 2
            && e / (obs.len() as f64) < 4.
        {
            sum += e;
            count += obs.len();
            points.insert(
                id,
                Landmark {
                    world: p.to_array(),
                    error: e / (obs.len() as f64),
                },
            );
        }
    }
    if points.len() < 6
        || frames.iter().zip(&cameras).any(|(f, c)| {
            f.samples
                .iter()
                .filter(|s| {
                    points
                        .get(&s.id)
                        .and_then(|p| c.pixel(DVec3::from_array(p.world)))
                        .is_some_and(|v| v.distance(s.xy()) < 4.)
                })
                .take(6)
                .count()
                < 6
        })
    {
        return Err(UNSTABLE.into());
    }
    Ok(Reconstruction {
        cameras,
        points,
        error: sum / count as f64,
    })
}
pub const RECORDED_SETTINGS: &str = "tracker:settings";
pub struct Record;
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Recording {
    pub effect: PrimPath,
    pub settings: Settings,
    pub error: f64,
    pub data: Value,
    pub samples: bae_model::AttrSpec,
}
impl Recording {
    /// Build the command payload on the analysis thread. Applying it replaces two attributes.
    pub fn prepare(
        stage: &Stage,
        effect: &PrimPath,
        solution: &Solution,
    ) -> Result<Self, CommandError> {
        use bae_model::{AttrSpec, Keyframe, effect::camera_tracks::TrackPoint};
        let half = DVec2::new(solution.size[0] as f64, solution.size[1] as f64) * 0.5;
        let timing = query::key_timing(stage, effect);
        let mut samples = AttrSpec::default();
        for f in &solution.frames {
            let mut rows = Vec::with_capacity(f.samples.len() * TrackPoint::BYTES);
            let layer = DAffine2::from_cols_array(&f.layer_from_comp);
            for s in &f.samples {
                let xy = s.xy() + half;
                let (projected, error) = solution
                    .points
                    .get(&s.id)
                    .and_then(|p| {
                        Some((f.camera.pixel(DVec3::from_array(p.world))? + half, p.error))
                    })
                    .unwrap_or((xy, -1.));
                TrackPoint {
                    id: s.id,
                    source: layer.transform_point2(xy).as_vec2().to_array(),
                    projected: layer.transform_point2(projected).as_vec2().to_array(),
                    error: error as f32,
                }
                .append(&mut rows);
            }
            samples.keyframes.insert(
                timing.layer_time(f.time),
                Keyframe::hold(Value::Bytes(rows)),
            );
        }
        let data = Value::Bytes(serde_json::to_vec(solution).map_err(|e| fail(e.to_string()))?);
        Ok(Self {
            effect: effect.clone(),
            settings: solution.settings,
            error: solution.error,
            data,
            samples,
        })
    }
}
impl Command for Record {
    type Params = Recording;
    type Output = ();
    const ID: &'static str = "camera_tracker.record";
    const TITLE: &'static str = "Solve Camera";
    const DESCRIPTION: &'static str =
        "Store the reconstructed camera and its measured track points.";
    fn run(&self, tx: &mut Transaction<'_>, p: Recording) -> Result<(), CommandError> {
        let layer = crate::effect::layer_of_effect(&p.effect)
            .ok_or_else(|| fail("Missing camera tracker"))?;
        ensure_unlocked(tx.stage(), [&layer])?;
        if attr(tx.stage(), &p.effect, "match_name")
            .as_ref()
            .and_then(Value::as_str)
            != Some(MATCH_NAME)
            || Settings::read(tx.stage(), &p.effect) != p.settings
        {
            return Err(fail("Camera tracker changed"));
        }
        if !matches!(&p.data, Value::Bytes(data) if !data.is_empty())
            || p.samples.keyframes.is_empty()
            || !p.error.is_finite()
        {
            return Err(fail("Invalid camera reconstruction"));
        }
        if query::attr_spec(tx.stage(), &p.effect, attach::CAMERA).is_some() {
            set(
                tx,
                &p.effect,
                attach::CAMERA,
                Value::PrimRef(PrimPath::root()),
            )?;
        }
        if query::attr_spec(tx.stage(), &p.effect, attach::GROUND).is_some() {
            set(tx, &p.effect, attach::GROUND, Value::FloatList(vec![]))?;
        }
        crate::util::write_attr(
            tx,
            &p.effect,
            &bae_model::effect::param_attr(bae_model::effect::camera_tracks::DISPLAY_POINTS),
            p.samples,
        )?;
        set(tx, &p.effect, ERROR, Value::Float(p.error))?;
        set(
            tx,
            &p.effect,
            RECORDED_SETTINGS,
            Value::String(serde_json::to_string(&p.settings).map_err(|e| fail(e.to_string()))?),
        )?;
        set(tx, &p.effect, SOLUTION, p.data)?;
        set(tx, &p.effect, "tracker:needs_solve", Value::Bool(false))
    }
}

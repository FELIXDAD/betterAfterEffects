//! Sparse reconstruction in AE coordinates (+X right, +Y down, +Z forward).
pub mod attach;
mod bundle;
mod geometry;
pub(crate) mod math;
mod shot;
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
/// What the shot was solved as ([`Method::name`]).
pub const METHOD: &str = "tracker:method";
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
    /// The zoom of the specified angle of view in a picture `width` pixels
    /// wide, or `None` when it is to be found.
    pub fn zoom(self, width: u32) -> Result<Option<f64>, &'static str> {
        if self.shot != 4 {
            return Ok(None);
        }
        if self.angle <= 0. {
            return Err(ANGLE);
        }
        let zoom = crate::camera::lens::zoom_from_angle(self.angle, f64::from(width));
        if zoom >= crate::camera::MIN_ZOOM {
            Ok(Some(zoom))
        } else {
            Err(WIDE)
        }
    }
}
/// The widest angle of view, in hundredths of a degree, of a camera whose
/// picture is `width` pixels wide.
pub fn widest_angle(width: u32) -> f64 {
    let half = f64::from(width) / 2. / crate::camera::MIN_ZOOM;
    (2. * half.atan().to_degrees() * 100.).floor() / 100.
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
    #[serde(with = "packed")]
    #[schemars(with = "String")]
    pub samples: Vec<Sample>,
}
/// What a shot was solved as (the effect's "Method Used").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Method {
    #[default]
    Typical,
    Flat,
    Tripod,
}
/// The samples are most of a solution: twelve bytes each, in base64. Older
/// projects have them as plain JSON.
mod packed {
    use super::Sample;
    use bae_model::base64_bytes;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(samples: &[Sample], s: S) -> Result<S::Ok, S::Error> {
        let rows = samples.iter().flat_map(|s| {
            let [x, y] = s.pixel.map(f32::to_le_bytes);
            [s.id.to_le_bytes(), x, y]
        });
        base64_bytes::serialize(rows.collect::<Vec<_>>().as_flattened(), s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Sample>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Samples {
            Packed(String),
            Plain(Vec<Sample>),
        }
        let text = match Samples::deserialize(d)? {
            Samples::Packed(text) => text,
            Samples::Plain(samples) => return Ok(samples),
        };
        let bytes = base64_bytes::decode(&text).map_err(D::Error::custom)?;
        let rows = bytes.as_chunks::<4>().0.as_chunks::<3>().0;
        let samples = rows.iter().map(|&[id, x, y]| Sample {
            id: u32::from_le_bytes(id),
            pixel: [x, y].map(f32::from_le_bytes),
        });
        Ok(samples.collect())
    }
}
impl Method {
    /// Its name in the Solve Method menu.
    pub fn name(self) -> &'static str {
        match self {
            Method::Typical => "Typical",
            Method::Flat => "Mostly Flat Scene",
            Method::Tripod => "Tripod Pan",
        }
    }
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Solution {
    pub settings: Settings,
    #[serde(default)]
    pub method: Method,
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
// Short enough for the column the analysis' progress is in.
pub const ANGLE: &str = "Enter an angle of view";
/// `@0` is the [`widest_angle`].
pub const WIDE: &str = "Maximum angle: @0°";
pub struct Measurements {
    pub time: Time,
    pub samples: Vec<Sample>,
    pub layer_from_comp: [f64; 6],
}

const STOPPED: &str = "Tracking stopped";

/// Step 2: the cameras and points that explain the measurements.
pub fn solve(
    size: [u32; 2],
    frames: Vec<Measurements>,
    settings: Settings,
    cancelled: impl Fn() -> bool + Sync,
) -> Result<Solution, String> {
    if frames.len() < 2 || size.contains(&0) {
        return Err(SHORT.into());
    }
    let zoom = settings.zoom(size[0])?;
    if cancelled() {
        return Err(STOPPED.into());
    }
    if frames.iter().any(|f| f.samples.len() < 6) {
        return Err(FEATURES.into());
    }
    let shot = shot::Shot::new(&frames, size, zoom, settings.shot == 2);
    if shot.cut() {
        return Err(LINKS.into());
    }
    // Threads of its own: previews wait for the shared ones.
    let threads = rayon::ThreadPoolBuilder::new()
        .build()
        .map_err(|e| e.to_string())?;
    let solved = threads.install(|| shot.solve(settings, &cancelled))?;
    let method = solved.method;
    let (cameras, points, error) = shot.export(solved)?;
    Ok(Solution {
        settings,
        method,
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

pub const RECORDED_SETTINGS: &str = "tracker:settings";
/// The layer's start time and stretch when its solution was recorded, whose
/// frames are at the composition's times of then.
const TIMING: &str = "tracker:timing";
pub struct Record;
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Recording {
    pub effect: PrimPath,
    pub settings: Settings,
    pub method: Method,
    pub error: f64,
    pub data: Value,
    pub samples: bae_model::AttrSpec,
    pub timing: Value,
}
impl Recording {
    /// Build the command payload on the analysis thread. Applying it replaces two attributes.
    pub fn prepare(
        stage: &Stage,
        effect: &PrimPath,
        solution: &Solution,
    ) -> Result<Self, CommandError> {
        use bae_model::{
            AttrSpec, Keyframe,
            effect::camera_tracks::{self, Shot, TrackPoint},
        };
        let half = DVec2::new(solution.size[0] as f64, solution.size[1] as f64) * 0.5;
        let timing = query::key_timing(stage, effect);
        let unit = attach::World::new(solution).unit;
        let depth = |f: &Frame, s: &Sample| {
            let z = attach::depth(f.camera, solution.points.get(&s.id)?);
            (z > 1e-6).then_some(z * unit)
        };
        // AE: the marks of the nearest points are full size, the others' as
        // much smaller as they are farther.
        let mut depths: Vec<_> = solution
            .frames
            .iter()
            .flat_map(|f| f.samples.iter().filter_map(move |s| depth(f, s)))
            .collect();
        let near = depths.len() / 10;
        let near = if depths.is_empty() {
            1.
        } else {
            *depths.select_nth_unstable_by(near, f64::total_cmp).1
        };
        let mut samples = AttrSpec::default();
        for f in &solution.frames {
            let mut rows = Vec::with_capacity(camera_tracks::bytes(f.samples.len()));
            Shot {
                zoom: f.camera.zoom as f32,
                near: near as f32,
            }
            .append(&mut rows);
            let layer = DAffine2::from_cols_array(&f.layer_from_comp);
            for s in &f.samples {
                let xy = s.xy() + half;
                let (projected, depth) = depth(f, s)
                    .and_then(|z| {
                        let p = DVec3::from_array(solution.points[&s.id].world);
                        Some((f.camera.pixel(p)? + half, z))
                    })
                    .unwrap_or((xy, -1.));
                TrackPoint {
                    id: s.id,
                    source: layer.transform_point2(xy).as_vec2().to_array(),
                    projected: layer.transform_point2(projected).as_vec2().to_array(),
                    depth: depth as f32,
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
            method: solution.method,
            error: solution.error,
            data,
            samples,
            timing: Value::FloatList(vec![timing.start_time.0 as f64, timing.stretch]),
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
            || !matches!(&p.timing, Value::FloatList(_))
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
        let method = p.method.name().to_owned();
        set(tx, &p.effect, METHOD, Value::String(method))?;
        set(
            tx,
            &p.effect,
            RECORDED_SETTINGS,
            Value::String(serde_json::to_string(&p.settings).map_err(|e| fail(e.to_string()))?),
        )?;
        set(tx, &p.effect, SOLUTION, p.data)?;
        set(tx, &p.effect, TIMING, p.timing)?;
        set(tx, &p.effect, "tracker:needs_solve", Value::Bool(false))
    }
}

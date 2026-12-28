//! Sparse reconstruction in AE coordinates (+X right, +Y down, +Z forward).
pub mod attach;
mod bundle;
mod geometry;
mod math;
mod shot;
use crate::{
    query,
    util::{ensure_unlocked, fail, set},
};
use bae_anim::camera_points::{LINK, Link, MEASURED, Removed, Samples, check, measured_attr};
use bae_model::effect::camera_tracks::DISPLAY_POINTS;
use bae_model::{Command, CommandError, PrimPath, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn attr(stage: &Stage, path: &PrimPath, key: &str) -> Option<Value> {
    stage.prim(path).and_then(|p| query::static_value(&p, key))
}
pub const MATCH_NAME: &str = "ADBE 3D Tracker";
pub const ERROR: &str = "tracker:average_error";
/// What the shot was solved as ([`method_name`]).
pub const METHOD: &str = "tracker:method";
pub use bae_anim::camera_points::{Frame, Landmark, Method, Pose, SOLUTION, Sample};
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
    /// The method the user chose; Detect Automatically begins with this one.
    fn first_method(self) -> Method {
        match self.method {
            4 => Method::Flat,
            5 => Method::Tripod,
            _ => Method::Typical,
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
/// What the shot was solved as, by its name in the Solve Method menu.
pub fn method_name(method: Method) -> &'static str {
    match method {
        Method::Typical => "Typical",
        Method::Flat => "Mostly Flat Scene",
        Method::Tripod => "Tripod Pan",
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Solution {
    pub settings: Settings,
    #[serde(default)]
    pub method: Method,
    pub size: [u32; 2],
    pub frames: Vec<Frame>,
    pub points: BTreeMap<u32, Landmark>,
    pub error: f64,
    /// Where the samples are from, when the project has them already.
    #[serde(skip)]
    pub kept: Option<Kept>,
}
/// Measurements a project keeps, and the points deleted from them since.
#[derive(Clone, Debug)]
pub struct Kept {
    pub measured: String,
    pub removed: Vec<Removed>,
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

/// Why a method gave no cameras.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    Features,
    Links,
    Depth,
    /// Of a camera no layer can be made.
    Wide,
    Stopped,
    /// The points are so many pixels off on average.
    Off(f64),
    /// Only this share of the measurements is where the cameras see it: they would be
    /// made up.
    Few(f64),
    /// In `frame` only `near` of the `seen` points are where the camera sees them.
    Lost {
        frame: usize,
        near: usize,
        seen: usize,
    },
}

/// One line for each method tried, `Method\tReason\t@0\t@1…`, under [`UNSTABLE`].
pub const OFF: &str = "track points are @0 pixels off on average";
pub const LOST: &str = "at frame @0 only @1 of @2 track points fit";
pub const FEW: &str = "only @0% of the track points fit";
pub const NO_PARALLAX: &str = "not enough parallax";
pub const NO_START: &str = "too few track points in several places";
pub const NO_LINKS: &str = "track points were lost";
pub const NO_CAMERA: &str = "the angle of view is wider than a camera's";

impl Trouble {
    /// The message where it is the only trouble, and its line among others.
    fn told(self) -> (&'static str, &'static str, Vec<String>) {
        match self {
            Self::Features => (FEATURES, NO_START, vec![]),
            Self::Links => (LINKS, NO_LINKS, vec![]),
            Self::Depth => (DEPTH, NO_PARALLAX, vec![]),
            Self::Wide => (UNSTABLE, NO_CAMERA, vec![]),
            Self::Stopped => (STOPPED, STOPPED, vec![]),
            Self::Off(by) => (UNSTABLE, OFF, vec![format!("{by:.1}")]),
            Self::Few(share) => (UNSTABLE, FEW, vec![format!("{:.0}", share * 100.)]),
            Self::Lost { frame, near, seen } => {
                let numbers = [frame + 1, near, seen];
                (UNSTABLE, LOST, numbers.map(|n| n.to_string()).to_vec())
            }
        }
    }
}

/// What the panel says of a shot no method solved: what is the matter, and where that
/// differs, what with each method.
fn failed(tried: &[(Method, Trouble)]) -> String {
    let told: Vec<_> = tried.iter().map(|(m, t)| (*m, t.told())).collect();
    let same = told.windows(2).all(|t| t[0].1.0 == t[1].1.0);
    let head = match told.first() {
        Some((_, (message, ..))) if same => *message,
        _ => UNSTABLE,
    };
    if same && head != UNSTABLE {
        return head.into();
    }
    let lines = told.iter().map(|(method, (_, reason, numbers))| {
        let mut line = vec![method_name(*method), reason];
        line.extend(numbers.iter().map(String::as_str));
        line.join("\t")
    });
    std::iter::once(head.to_owned())
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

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
    let solved = threads.install(|| shot.solve(settings, &cancelled));
    let (method, (cameras, points, error)) = solved.map_err(|tried| failed(&tried))?;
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
        kept: None,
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
    /// [`method_name`].
    pub method: String,
    pub error: f64,
    /// The cameras and the points in space.
    pub data: Value,
    /// Which measurements belong to them ([`Link`]).
    pub points: Value,
    /// The measurements, packed, when the effect does not have them yet.
    pub measured: Option<Value>,
    pub timing: Value,
}
impl Recording {
    /// Build the command payload on the analysis thread. Applying it replaces a few attributes.
    pub fn prepare(
        stage: &Stage,
        effect: &PrimPath,
        solution: &Solution,
    ) -> Result<Self, CommandError> {
        /// A [`Solution`] as every version reads it, its samples elsewhere.
        #[derive(Serialize)]
        struct Stored<'a> {
            settings: Settings,
            method: Method,
            size: [u32; 2],
            frames: Vec<Frame>,
            points: &'a BTreeMap<u32, Landmark>,
            error: f64,
        }
        let timing = query::key_timing(stage, effect);
        let frames = solution.frames.iter().map(|f| Frame {
            samples: Vec::new(),
            ..*f
        });
        let data = serde_json::to_vec(&Stored {
            settings: solution.settings,
            method: solution.method,
            size: solution.size,
            frames: frames.collect(),
            points: &solution.points,
            error: solution.error,
        })
        .map_err(|e| fail(e.to_string()))?;
        let (measured, kept) = match &solution.kept {
            Some(kept) => (None, kept.clone()),
            None => {
                let frames = solution.frames.iter().map(|f| f.samples.as_slice());
                let packed = Samples::new(frames).pack();
                let kept = Kept {
                    measured: check(&packed),
                    removed: Vec::new(),
                };
                (Some(Value::Bytes(packed.into())), kept)
            }
        };
        let (first, steps) = Link::grid(solution.frames.iter().map(|f| f.time));
        let link = Link {
            solution: check(&data),
            measured: Some(kept.measured),
            first,
            steps,
            start: timing.start_time.0,
            stretch: timing.stretch,
            removed: kept.removed,
        };
        Ok(Self {
            effect: effect.clone(),
            settings: solution.settings,
            method: method_name(solution.method).to_owned(),
            error: solution.error,
            data: Value::Bytes(data.into()),
            points: link.value(),
            measured,
            timing: Value::FloatList(vec![timing.start_time.0 as f64, timing.stretch]),
        })
    }
}
/// What was made from the effect's last solution is no longer its own.
fn let_go(tx: &mut Transaction<'_>, effect: &PrimPath) -> Result<(), CommandError> {
    if query::attr_spec(tx.stage(), effect, attach::CAMERA).is_some() {
        let none = Value::PrimRef(PrimPath::root());
        set(tx, effect, attach::CAMERA, none)?;
    }
    if query::attr_spec(tx.stage(), effect, attach::GROUND).is_some() {
        set(tx, effect, attach::GROUND, Value::FloatList(vec![]))?;
    }
    Ok(())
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
        let link = Link::read(Some(&p.points));
        let (Value::Bytes(data), Some(link)) = (&p.data, link) else {
            return Err(fail("Invalid camera reconstruction"));
        };
        let held = |attr: &str| query::attr_spec(tx.stage(), &p.effect, attr).is_some();
        let own = link.measured.as_deref().map(measured_attr);
        let stored = own.as_deref().is_some_and(held);
        if link.solution != check(data)
            || link.measured.is_none()
            || !(stored || matches!(&p.measured, Some(Value::Bytes(_))))
            || !p.error.is_finite()
            || !matches!(&p.timing, Value::FloatList(_))
        {
            return Err(fail("Invalid camera reconstruction"));
        }
        // The measurements of earlier analyses, and an older version's marks.
        let marks = bae_model::effect::param_attr(DISPLAY_POINTS);
        let prim = tx.stage().prim(&p.effect);
        let names = prim.iter().flat_map(|p| p.attr_names());
        let gone: Vec<_> = names
            .filter(|n| n.starts_with(MEASURED) && Some(*n) != own.as_deref() || *n == marks)
            .map(str::to_owned)
            .collect();
        for attr in gone {
            tx.clear_attr(&p.effect, &attr)?;
        }
        if let (Some(attr), Some(packed), false) = (&own, p.measured, stored) {
            set(tx, &p.effect, attr, packed)?;
        }
        let_go(tx, &p.effect)?;
        set(tx, &p.effect, ERROR, Value::Float(p.error))?;
        set(tx, &p.effect, METHOD, Value::String(p.method))?;
        set(
            tx,
            &p.effect,
            RECORDED_SETTINGS,
            Value::String(serde_json::to_string(&p.settings).map_err(|e| fail(e.to_string()))?),
        )?;
        // Side by side: of two analyses at once the same one keeps both.
        set(tx, &p.effect, SOLUTION, p.data)?;
        set(tx, &p.effect, LINK, p.points)?;
        set(tx, &p.effect, TIMING, p.timing)?;
        set(tx, &p.effect, "tracker:needs_solve", Value::Bool(false))
    }
}

//! Talking to `bae-aex-runner`, the process AE plug-ins run in (spec §2.4).
//!
//! * Control: length-prefixed JSON over the runner's stdin/stdout
//!   ([`bae_ipc`]), one request in flight.
//! * Frames: input and output pixels in shared memory the runner maps
//!   (grown on demand, reused); the input first, the output right after it.
//! * Crashes and hangs: the runner's end of the channel closing, or no reply
//!   in time, fails the call and stops the runner.
//! * Its error output (what the plug-in asked for and did not get, its
//!   crash report, the plug-in's own messages) goes to BAE's log, line by
//!   line ([`log_runner_output`]).

#[cfg(windows)]
use std::fs::File as RunnerInput;
use std::io;
#[cfg(unix)]
use std::os::unix::net::UnixStream as RunnerInput;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bae_ipc::shm::{Shm, ShmSpec};
use bae_ipc::{read_message, write_message};
use bae_platform::process::Helper;
use serde::{Deserialize, Serialize};

use crate::answers::{Answers, Question};
use crate::caps::EffectCaps;
use crate::definitions::{Definition, Told};
use crate::general::{Answer, General, Question as Asked};
use crate::keys::{KeySet, KeysHeld};
use crate::layers::{CompList, ListTold, ListsHeld};
use crate::memory::{self, Watch};
use crate::params::{ParamDescriptor, ParamValue};
use crate::turns::{Turn, Turns};
use crate::ui::{Rgba, UiAnswer, UiEvent, UiEventKind};

/// How long loading (global and parameter setup) may take.
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// How long idle hooks may take; how long a frame is always waited for
/// ([`Patience::FRAME`]).
pub const RENDER_TIMEOUT: Duration = Duration::from_secs(10);

/// The CPU time a runner process has used so far, where the platform tells
/// (`bae_platform::process::cpu_time`): whether it still works on a frame.
pub type CpuTime = fn(&Helper) -> Option<Duration>;

/// How long a frame's reply is waited for. A slow frame is not cut short
/// while the plug-in works on it; a runner that waits for something that
/// will not come is stopped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patience {
    /// Always waited for.
    pub min: Duration,
    /// Past `min`, the runner is stopped once its process used less than
    /// `idle_cpu` of a CPU for this long (its own idle threads aside).
    pub stall: Duration,
    /// The share of a CPU below which the process counts as not working.
    pub idle_cpu: f64,
    /// Stopped after this long however it works (a plug-in in an endless
    /// loop; AE would wait for the user to press Esc).
    pub limit: Duration,
    /// Stopped after this long when its CPU time cannot be told.
    pub unwatched: Duration,
    /// How often the process is looked at.
    pub every: Duration,
}

impl Patience {
    /// A frame: 10 s, then as long as the runner keeps at least 1 % of a
    /// CPU busy in every 30 s (a GPU plug-in waiting on the GPU still does),
    /// at most 10 minutes; 2 minutes where its CPU time cannot be told.
    pub const FRAME: Patience = Patience {
        min: RENDER_TIMEOUT,
        stall: Duration::from_secs(30),
        idle_cpu: 0.01,
        limit: Duration::from_secs(10 * 60),
        unwatched: Duration::from_secs(2 * 60),
        every: Duration::from_secs(1),
    };

    /// Why to stop waiting, `elapsed` after the request with the process
    /// not working for `quiet` (`None`: its CPU time is unknown).
    pub fn give_up(&self, elapsed: Duration, quiet: Option<Duration>) -> Option<String> {
        if elapsed < self.min {
            return None;
        }
        if elapsed >= self.limit {
            return Some(format!(
                "the plug-in was still not done after {} s and was stopped",
                self.limit.as_secs()
            ));
        }
        match quiet {
            Some(q) if q >= self.stall => Some(format!(
                "the plug-in stopped working on the frame (no CPU use for {} s) and was stopped",
                q.as_secs()
            )),
            None if elapsed >= self.unwatched => Some(format!(
                "the plug-in did not answer within {} s and was stopped",
                self.unwatched.as_secs()
            )),
            _ => None,
        }
    }
}

/// Bits per channel of the frames an effect renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Depth {
    /// 8-bit ARGB.
    Eight,
    /// 16-bit ARGB, 0–32768.
    Sixteen,
    /// 32-bit float ARGB, 0–1 (brighter than white allowed).
    Float,
}

impl Depth {
    /// Bytes per pixel.
    pub fn pixel_bytes(self) -> usize {
        match self {
            Depth::Eight => 4,
            Depth::Sixteen => 8,
            Depth::Float => 16,
        }
    }

    /// Bytes from one row of a world `width` pixels wide to the next.
    pub fn row_bytes(self, width: u32) -> usize {
        (width as usize * self.pixel_bytes()).next_multiple_of(ROW_ALIGN)
    }

    /// Bytes of a world of `width` × `height` pixels.
    pub fn world_bytes(self, width: u32, height: u32) -> usize {
        self.row_bytes(width) * height as usize
    }
}

/// AE's worlds have rows of whole multiples of this many bytes, and begin at
/// one.
pub const ROW_ALIGN: usize = 64;

/// When a frame is: `time / scale` seconds, frames `step` apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameTime {
    /// Time in `scale` units.
    pub time: i32,
    /// Frame duration in `scale` units.
    pub step: i32,
    /// Units per second.
    pub scale: u32,
}

/// Pixels `left..right` × `top..bottom`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    /// First column.
    pub left: i32,
    /// First row.
    pub top: i32,
    /// Column after the last.
    pub right: i32,
    /// Row after the last.
    pub bottom: i32,
}

impl Rect {
    /// `width × height` at the origin.
    pub fn sized(width: u32, height: u32) -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        }
    }

    /// Columns.
    pub fn width(&self) -> u32 {
        (self.right - self.left).max(0) as u32
    }

    /// Rows.
    pub fn height(&self) -> u32 {
        (self.bottom - self.top).max(0) as u32
    }
}

/// The effect's layer: where it is in its comp, in comp seconds, and what
/// it is (what AEGP's layer queries answer).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerInfo {
    /// Comp time of the layer's time 0.
    pub start: f64,
    /// In point.
    pub in_point: f64,
    /// Out point.
    pub out_point: f64,
    /// Comp seconds per layer second (time stretch).
    pub stretch: f64,
    /// Its Quality switch is at Draft (or Wireframe).
    pub draft: bool,
    /// How wide its pixels are to their height.
    pub pixel_aspect: f64,
    /// How long its source is, in layer seconds (its comp for one without an
    /// end of its own).
    pub duration: f64,
    /// An adjustment layer.
    pub adjustment: bool,
    /// A 3D layer.
    pub three_d: bool,
    /// The effect gets one colour all over: a solid's, without masks or other effects
    /// before it.
    pub solid: bool,
    /// Its content's bounds in its pixels at full resolution (left, top,
    /// right, bottom), before effects.
    pub bounds: [f64; 4],
    /// The background colour of its comp (RGB, 0–1).
    pub comp_background: [f64; 3],
    /// Its pixels to comp pixels (AE's world) at the frame's time, as AE's
    /// `A_Matrix4`: row vectors, the translation in the last row. `None`
    /// for frames rendered ahead, whose layer is not placed yet.
    pub to_world: Option<[[f64; 4]; 4]>,
    /// What it holds.
    pub kind: LayerKind,
    /// AE's layer id: the same for the layer in every frame, different for
    /// other layers.
    pub id: u32,
}

/// A layer played backwards is asked for this much before (AE 26.2.1), in
/// layer seconds: at an edge, the frame that ends there.
pub const BACKWARDS: f64 = 1.0 / 3000.0;

impl LayerInfo {
    fn back(&self) -> f64 {
        if self.stretch < 0.0 { BACKWARDS } else { 0.0 }
    }

    /// The comp time of layer time `t`, seconds.
    pub fn to_comp(&self, t: f64) -> f64 {
        self.start + (t + self.back()) * self.stretch
    }

    /// The layer time at comp time `t`, seconds.
    pub fn to_layer(&self, t: f64) -> f64 {
        (t - self.start) / self.stretch - self.back()
    }

    /// The layer time it begins at and how long it lasts, layer seconds: one
    /// played backwards begins at its comp out point.
    pub fn span(&self) -> [f64; 2] {
        let first = if self.stretch < 0.0 {
            self.out_point
        } else {
            self.in_point
        };
        [
            (first - self.start) / self.stretch,
            (self.out_point - self.in_point) / self.stretch.abs(),
        ]
    }
}

/// What a layer holds (AE's layer object types).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerKind {
    /// Footage, a solid, a nested comp.
    #[default]
    Av,
    /// A text layer.
    Text,
    /// A shape layer.
    Shape,
    /// A 3D model.
    Model,
    /// A camera.
    Camera,
    /// A light.
    Light,
}

/// [`LayerInfo::to_world`] of a layer placed as its comp.
pub const IDENTITY: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// A time of the effect's own layer, as a plug-in asks for it (`time /
/// scale` seconds of layer time).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerTime {
    /// Time in `scale` units.
    pub time: i32,
    /// Units per second.
    pub scale: u32,
}

impl LayerTime {
    /// Seconds of layer time.
    pub fn seconds(&self) -> f64 {
        f64::from(self.time) / f64::from(self.scale)
    }

    /// The same time as `time / scale`.
    pub fn is(&self, time: i32, scale: u32) -> bool {
        i64::from(self.time) * i64::from(scale) == i64::from(time) * i64::from(self.scale)
    }
}

/// A layer besides the input, rows of pixels after the input's in the
/// frame memory: the effect's own layer at another time (a SmartFX checkout
/// then), or the layer a layer parameter is set to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OtherFrame {
    /// When, as the plug-in asked (in the effect's layer time).
    pub at: LayerTime,
    /// The layer parameter whose layer it is; 0 for the effect's own layer.
    #[serde(default)]
    pub param: u32,
    /// A layer render the plug-in asked for (AEGP_RenderAndCheckoutLayerFrame);
    /// `param` and `at` do not apply then.
    #[serde(default)]
    pub render: Option<LayerRender>,
    /// Pixels across.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// Where its first pixel is, in the same pixels as the input's.
    pub origin: [i32; 2],
}

impl OtherFrame {
    /// Layer parameter `param`'s layer (0: the effect's own) at `at`, when it
    /// has no pixels then (it has not started, or is over).
    pub fn empty(param: u32, at: LayerTime) -> OtherFrame {
        OtherFrame {
            at,
            param,
            render: None,
            width: 0,
            height: 0,
            origin: [0, 0],
        }
    }

    /// Bytes of its pixels at `depth`.
    pub fn len(&self, depth: Depth) -> usize {
        depth.world_bytes(self.width, self.height)
    }
}

/// What a frame's effect is told besides its parameter values and pixels:
/// its parameters over time, its comp and its layer's masks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameContext {
    /// The parameters over time.
    pub animation: Animation,
    /// The effect's comp.
    pub comp: Option<CompInfo>,
    /// The masks of the effect's layer, top first.
    pub masks: Vec<MaskPath>,
    /// More times and layer parameters that the frame's other layers are the
    /// pixels of (a still layer looks the same at all times): which one, not
    /// counting layer renders, then as [`OtherFrame::param`] and `at`.
    #[serde(default)]
    pub same: Vec<(u32, u32, LayerTime)>,
    /// The layer parameters on the effect's own layer whose picture is not its input: the
    /// layer without its masks or the effects before this one. The plug-in that asks for
    /// one gets it as another layer's.
    #[serde(default)]
    pub apart: Vec<u32>,
    /// What the plug-in keeps of the effect besides its parameters.
    #[serde(default)]
    pub kept: Kept,
    /// The comp's shutter angle and phase in degrees when the layer is motion
    /// blurred: a plug-in that blurs its own motion goes by them.
    #[serde(default)]
    pub shutter: Option<[f64; 2]>,
    /// What its layers sound like, as far as the plug-in asked before.
    #[serde(default)]
    pub sounds: Vec<Sound>,
    /// The frame is rendered ahead: the comp's layers are as in an earlier one. A
    /// plug-in that asks what they are at this one's time gets no frame
    /// ([`Reply::NeedsTimes`]): it is rendered when its time comes.
    #[serde(default)]
    pub ahead: bool,
    /// Which of its layer's effects it is, the first one 0.
    #[serde(default)]
    pub place: Option<u32>,
    /// The effects on its layer, itself among them, for a plug-in that calls the others
    /// ([`LayerDetail::Effects`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beside: Vec<BesideEffect>,
    /// OCIO manages the project's colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocio: Option<OcioNames>,
    /// Some of [`Self::masks`] may be otherwise at other times.
    #[serde(default)]
    pub masks_move: bool,
    /// The comp at other times the plug-in asked about before ([`PreRendered::moments_at`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moments: Vec<Moment>,
}

/// The layers of the effect's comp and the masks of its layer at another time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// Comp time, seconds.
    pub time: f64,
    /// The comp's layers then.
    pub layers: Vec<CompLayer>,
    /// The masks then ([`FrameContext::masks`]).
    pub masks: Vec<MaskPath>,
}

/// What a plug-in is told of a project OCIO manages the colours of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OcioNames {
    /// The configuration, as After Effects names it, or its file.
    pub configuration: String,
    /// Where that can be read.
    pub file: Option<PathBuf>,
    /// The working colour space; empty: none.
    pub working: String,
}

/// An effect on the layer of the one that renders, which may call it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BesideEffect {
    /// Its plug-in's file, and which of the file's effects it is; `None` for one of BAE's.
    pub plugin: Option<(PathBuf, u32)>,
    /// Which use of the effect.
    pub instance: u64,
    /// One value per parameter.
    pub values: Vec<ParamValue>,
    /// Its parameters over time ([`Animation::params`]).
    pub params: Vec<ParamKeys>,
    /// What the plug-in keeps of it besides its parameters.
    pub kept: Kept,
}

impl FrameContext {
    /// All of it but the sounds.
    pub fn silent(&self) -> Self {
        FrameContext {
            animation: self.animation.clone(),
            comp: self.comp.clone(),
            masks: self.masks.clone(),
            same: self.same.clone(),
            apart: self.apart.clone(),
            kept: self.kept.clone(),
            shutter: self.shutter,
            sounds: Vec::new(),
            ahead: self.ahead,
            place: self.place,
            beside: self.beside.clone(),
            ocio: self.ocio.clone(),
            masks_move: self.masks_move,
            moments: self.moments.clone(),
        }
    }
}

/// A stretch of a layer's sound that a plug-in asks for (PF_CHECKOUT_LAYER_AUDIO).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SoundAsk {
    /// The layer parameter (0: the effect's own layer).
    pub param: u32,
    /// From when, in the effect's layer's time: `start` / `scale` seconds.
    pub start: i64,
    /// How long, over the same `scale`.
    pub duration: i64,
    /// Parts of a second.
    pub scale: u32,
    /// Samples a second.
    pub rate: u32,
}

impl SoundAsk {
    /// How many samples that is (AE cuts a part of one).
    pub fn samples(&self) -> i64 {
        let all = self.duration.max(0) as u128 * u128::from(self.rate);
        (all / u128::from(self.scale.max(1))) as i64
    }
}

/// [`SoundAsk`]'s sound: stereo samples at its rate, -1 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    /// What was asked for.
    pub ask: SoundAsk,
    /// How many samples there are: what was asked for by the layer's stretch, below 0
    /// for one that is played backwards.
    pub samples: i64,
    /// Left, right, left, right …; silence follows when there are fewer.
    pub pcm: Pcm,
}

/// The samples of [`Sound`], sent as bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pcm(pub Vec<f32>);

#[derive(Serialize, Deserialize)]
struct PcmBytes(#[serde(with = "bae_model::base64_bytes")] Vec<u8>);

impl Serialize for Pcm {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        PcmBytes(self.0.iter().flat_map(|v| v.to_le_bytes()).collect()).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Pcm {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let bytes = PcmBytes::deserialize(d)?.0;
        let (each, _) = bytes.as_chunks::<4>();
        Ok(Pcm(each.iter().map(|b| f32::from_le_bytes(*b)).collect()))
    }
}

/// What a plug-in keeps of one use of its effect besides the parameters (AE's
/// sequence data, flattened), as the project has it
/// ([`bae_model::effect::STATE_ATTR`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// Tells it from another one; 0: there is nothing, the effect is new.
    pub id: u64,
    /// `None`: nothing, or the runner has it already.
    pub data: Option<KeptData>,
}

/// The bytes of [`Kept`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptData(#[serde(with = "bae_model::base64_bytes")] pub Vec<u8>);

impl Kept {
    /// These bytes.
    pub fn new(data: Vec<u8>) -> Self {
        Kept {
            id: Self::id(&data),
            data: Some(KeptData(data)),
        }
    }

    fn id(data: &[u8]) -> u64 {
        use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};
        let id = BuildHasherDefault::<DefaultHasher>::default().hash_one(data);
        id.max(1)
    }
}

/// A mask of the effect's layer as the PF Path suites see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaskPath {
    /// Its PF_PathID (never 0).
    pub id: u32,
    /// Its name.
    pub name: String,
    /// The last vertex joins the first.
    pub closed: bool,
    /// Inverted.
    pub inverted: bool,
    /// Its mode (PF_MaskMode).
    pub mode: u8,
    /// Vertices in layer pixels at full resolution: position, then the in
    /// and out tangents relative to it.
    pub vertices: Vec<[f64; 6]>,
    /// Mask Opacity, 0–100.
    #[serde(default)]
    pub opacity: f64,
    /// Mask Feather (x, y), pixels.
    #[serde(default)]
    pub feather: [f64; 2],
    /// Mask Expansion, pixels.
    #[serde(default)]
    pub expansion: f64,
    /// Linear feather falloff (else smooth).
    #[serde(default)]
    pub linear_falloff: bool,
    /// Variable-width feather points: segment, position in it (0–1),
    /// radius, corner angle, tension, then 1 for hold and 1 for inner.
    #[serde(default)]
    pub feathers: Vec<[f64; 7]>,
}

/// A marker of a comp or of a layer, or one a plug-in makes, as AE's marker values have it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marker {
    /// In the comp's time or the layer's.
    pub time: bae_model::Time,
    /// How long it lasts, as a ratio (seconds).
    pub duration: [i64; 2],
    /// Comment, chapter, web link, frame target, cue point name.
    pub texts: [String; 5],
    /// The cue point's parameters: name and value.
    pub parameters: Vec<(String, String)>,
    /// Label colour, 0 none.
    pub label: i32,
    /// The cue point is one to go to, not an event.
    pub navigation: bool,
    /// What it lasts for is not stretched in a comp this one is nested in.
    pub protected: bool,
}

/// How a project shows time, as far as plug-ins are told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeDisplay {
    /// In frames, not in timecode.
    pub frames: bool,
    /// The comp's timecode leaves numbers out, to go with the clock.
    pub drop_frame: bool,
}

/// The default camera a comp keeps, when it is not AE's own for the comp's size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DefaultCamera {
    /// Where it is, as a layer's ([`LayerInfo::to_world`]).
    pub to_world: [[f64; 4]; 4],
    /// Pixels.
    pub zoom: f64,
    /// What it looks at.
    pub point_of_interest: [f64; 3],
    /// It turns towards that.
    pub two_node: bool,
    /// Depth of Field is on.
    pub depth_of_field: bool,
    /// Pixels.
    pub focus_distance: f64,
    /// Pixels.
    pub aperture: f64,
    /// Percent.
    pub blur_level: f64,
}

/// The colour space a project works in, as an ICC profile says it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkingColors {
    /// Its name, AE's where it has one.
    pub name: String,
    /// Red, green and blue as XYZ under a white of D50.
    pub colorants: [[f64; 3]; 3],
    /// From its codes to light.
    pub curve: ToneCurve,
}

/// From a colour's code to light.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToneCurve {
    /// 1: it is light.
    Power(f64),
    /// That of sRGB.
    Srgb,
    /// The light of codes from 0 to 1, evenly.
    Points(Vec<u16>),
}

/// A comp as AEGP's comp queries see it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CompInfo {
    /// Its item id.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixel aspect ratio.
    pub pixel_aspect: f64,
    /// Frames per second as a ratio (numerator, denominator).
    pub frame_rate: [u32; 2],
    /// Duration, seconds.
    pub duration: f64,
    /// Background colour (RGB, 0–1).
    pub background: [f64; 3],
    /// Work area start and duration, seconds.
    pub work_area: [f64; 2],
    /// The time its first frame shows as, seconds.
    pub display_start: f64,
    /// Shutter angle and phase, degrees.
    pub shutter: [f64; 2],
    /// Enable Motion Blur.
    pub motion_blur: bool,
    /// Motion blur samples per frame.
    pub motion_blur_samples: u32,
    /// Motion blur adaptive sample limit.
    pub motion_blur_adaptive_limit: u32,
    /// Enable Frame Blending.
    pub frame_blending: bool,
    /// Draft 3D.
    pub draft_3d: bool,
    /// Hide Shy Layers.
    pub hide_shy_layers: bool,
    /// Preserve resolution when nested.
    pub preserve_resolution: bool,
    /// Preserve frame rate when nested or in the render queue.
    pub preserve_frame_rate: bool,
    /// The render's resolution as AE's downsample factor (1 full, 2 half).
    pub downsample: u32,
    /// Its label colour, 0 none.
    #[serde(default)]
    pub label: i32,
    /// Its comment in the Project panel.
    #[serde(default)]
    pub comment: String,
    /// Its default camera; none: AE's own for its size.
    #[serde(default)]
    pub default_camera: Option<DefaultCamera>,
    /// The file the project is in; none before it is saved.
    #[serde(default)]
    pub project: Option<String>,
    /// How time is shown in it.
    #[serde(default)]
    pub display: TimeDisplay,
    /// Its markers in the order of their times.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// The project's working space, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<WorkingColors>,
}

/// What the effect's parameters do over time, for AE's Param Utils suite:
/// the document state they come from and the animated ones' keyframes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Animation {
    /// The document state (equal states: equal inputs at every time; 0 when
    /// not known).
    pub document: u64,
    /// Animated parameters, by index in the effect's parameters (the input
    /// layer left out).
    pub params: Vec<ParamKeys>,
}

/// An animated parameter's keyframes, and whether an expression drives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamKeys {
    /// Index in the effect's parameters (the input layer left out).
    pub param: u32,
    /// Its keyframes in time order.
    pub keys: Vec<ParamKey>,
    /// The expression that drives it, if one does.
    pub expression: Option<String>,
    /// With an expression: its values at the layer times (seconds) the plug-in
    /// asked for before ([`PreRendered::values_at`]).
    #[serde(default)]
    pub samples: Vec<(f64, ParamValue)>,
    /// Its keyframes as BAE evaluates them, for its value between them
    /// (none for a layer parameter).
    pub curve: Option<ParamCurve>,
}

/// A parameter's keyframes in BAE's terms: `bae_anim::Curve` of them gives
/// its value (BAE's) at every time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamCurve {
    /// Keyframes by layer time, BAE's values.
    pub keys: Vec<(bae_model::Time, bae_model::Keyframe)>,
    /// Interpolated along a spatial path (`bae_anim::CurveKind::Spatial`).
    pub spatial: bool,
    /// BAE layer pixels per plug-in pixel ([`ParamValue::of`]).
    pub s: f64,
}

/// One keyframe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamKey {
    /// Layer time, seconds.
    pub time: f64,
    /// The value there.
    pub value: ParamValue,
    /// Its value holds until the next keyframe.
    pub hold: bool,
}

/// A layer of the effect's comp as AEGP's layer queries see it: the comp's
/// layers are sent top first, the effect's own among them. Unlike
/// [`LayerInfo`], its bounds are not known.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompLayer {
    /// AE's layer id.
    pub id: u32,
    /// Comp time of the layer's time 0.
    pub start: f64,
    /// In point.
    pub in_point: f64,
    /// Out point.
    pub out_point: f64,
    /// Comp seconds per layer second.
    pub stretch: f64,
    /// An adjustment layer.
    pub adjustment: bool,
    /// A 3D layer.
    pub three_d: bool,
    /// What it holds.
    pub kind: LayerKind,
    /// Its pixels to comp pixels, as [`LayerInfo::to_world`].
    pub to_world: Option<[[f64; 4]; 4]>,
    /// Its effects in stack order (their AE match names).
    pub effects: Vec<String>,
    /// Its layer streams at the frame's time, before expressions.
    #[serde(default)]
    pub streams: Vec<LayerStream>,
    /// What it is besides its pixels (AE's Layer and Item suites).
    #[serde(default)]
    pub facts: Option<LayerFacts>,
    /// Its property tree (AE's Dynamic Stream suite), for plug-ins that walk
    /// layers' properties.
    #[serde(default, with = "shared_tree")]
    pub tree: Option<Arc<StreamNode>>,
    /// The effects in the tree ([`StreamNode::definition`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub definitions: Vec<Definition>,
    /// A text layer's character contours in its pixels (AE's text
    /// outlines; mode, opacity and feathers unused), sent with the tree.
    #[serde(default)]
    pub text_outlines: Vec<MaskPath>,
    /// The comp it shows, sent with the tree.
    #[serde(default)]
    pub nested: Option<NestedComp>,
    /// The keyframes of its own properties, and its markers, for a plug-in that asks for
    /// them ([`LayerDetail::Keys`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<KeySet>,
}

mod shared_tree {
    use super::*;

    pub fn serialize<S: serde::Serializer>(
        v: &Option<Arc<StreamNode>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v.as_deref().serialize(s)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Arc<StreamNode>>, D::Error> {
        Ok(Option::<StreamNode>::deserialize(d)?.map(Arc::new))
    }
}

/// A comp in the effect's comp, for plug-ins that walk into it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NestedComp {
    /// What it is.
    pub info: CompInfo,
    /// Its time then, seconds.
    pub time: f64,
    /// Its layers, top first.
    pub layers: Vec<CompLayer>,
}

/// A property group or property of a layer as AE's Dynamic Stream suite
/// sees it, at the frame's time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StreamNode {
    /// AE's match name (`ADBE Transform Group`, `ADBE Position` …).
    pub match_name: String,
    /// Its name as AE shows it.
    pub name: String,
    /// A group or a property.
    pub group: StreamGroup,
    /// A property's value type.
    pub kind: StreamKind,
    /// A property's components (colours alpha first).
    pub value: [f64; 4],
    /// A path property's path.
    pub path: Option<MaskPath>,
    /// A text property's text.
    pub text: Option<String>,
    /// Keyframed or driven by an expression.
    pub animated: bool,
    /// Of an effect: which it is, one of [`CompLayer::definitions`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<u64>,
    /// A group's members, in order.
    pub children: Vec<StreamNode>,
}

/// What a [`StreamNode`] is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamGroup {
    /// A property.
    #[default]
    Leaf,
    /// A group whose members have fixed names (Transform).
    Named,
    /// A group of members the user adds (Masks, Effects, shape contents).
    Indexed,
}

/// A property's value type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamKind {
    /// No value (groups, and properties BAE has no value for).
    #[default]
    NoData,
    /// One number.
    OneD,
    /// Two numbers.
    TwoD,
    /// A 2D point in the layer.
    TwoDSpatial,
    /// Three numbers.
    ThreeD,
    /// A 3D point.
    ThreeDSpatial,
    /// A colour.
    Color,
    /// A mask or shape path.
    Path,
    /// A text document.
    Text,
    /// Markers.
    Marker,
    /// A mask of the layer's, by its number.
    Mask,
    /// A layer, by its id (0: none).
    Layer,
    /// Data of an effect's own.
    Data,
}

/// A layer's name, switches, compositing and source, as AE's Layer suite
/// reports them. Modes are BAE's project tokens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LayerFacts {
    /// Its name.
    pub name: String,
    /// Blending mode (`normal`, `classic_color_burn` …).
    pub blend: String,
    /// Preserve Underlying Transparency.
    pub preserve_transparency: bool,
    /// Its track matte: the matte layer's id and the mode (`alpha` …).
    pub matte: Option<(u32, String)>,
    /// Its parent layer's id.
    pub parent: Option<u32>,
    /// Video switch.
    pub enabled: bool,
    /// Within its in and out points and not left out by another layer's
    /// solo.
    pub active: bool,
    /// Audio switch.
    pub audio: bool,
    /// Effects switch (fx).
    pub effects: bool,
    /// Solo.
    pub solo: bool,
    /// Shy.
    pub shy: bool,
    /// Locked.
    pub locked: bool,
    /// Motion blur switch.
    pub motion_blur: bool,
    /// Collapse Transformations / Continuous Rasterization.
    pub collapse: bool,
    /// Guide layer.
    pub guide: bool,
    /// Environment layer.
    pub environment: bool,
    /// Lock Markers.
    pub markers_locked: bool,
    /// Hide Locked Masks.
    pub hide_locked_masks: bool,
    /// Time remapping is on.
    pub time_remap: bool,
    /// A null object.
    pub null: bool,
    /// `off`, `frame_mix`, `pixel_motion`.
    pub frame_blending: String,
    /// `off`, `along_path`, `towards_point_of_interest`.
    pub auto_orient: String,
    /// `best`, `draft`, `wireframe`.
    pub quality: String,
    /// Bicubic sampling (bilinear otherwise).
    pub bicubic: bool,
    /// Label colour, 0 none.
    pub label: i32,
    /// Its source item.
    pub source: Option<SourceItem>,
    /// Of a light its kind (`point`, `spot` …), and the layer an environment light shows.
    #[serde(default)]
    pub light: Option<(String, Option<u32>)>,
}

/// A layer's source: a comp, footage or a solid.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceItem {
    /// AE's item id.
    pub id: u32,
    /// `comp`, `footage` or `solid`.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Width and height in pixels.
    pub size: [u32; 2],
    /// Seconds (0 for stills).
    pub duration: f64,
    /// Frames per second as a ratio.
    pub frame_rate: [u32; 2],
    /// Pixel aspect ratio.
    pub pixel_aspect: f64,
    /// It has video.
    pub has_video: bool,
    /// It has audio.
    pub has_audio: bool,
    /// Its label colour, 0 none.
    #[serde(default)]
    pub label: i32,
    /// Its comment in the Project panel.
    #[serde(default)]
    pub comment: String,
}

/// A layer stream's value (AEGP_LayerStream `which`), its components in
/// AE's units (colours alpha first), and whether it is animated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerStream {
    /// The AEGP_LayerStream.
    pub which: i32,
    /// Its components (one to four).
    pub value: [f64; 4],
    /// Keyframed or driven by an expression.
    pub animated: bool,
    /// It has an expression that is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<StreamExpression>,
}

/// A layer stream's expression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamExpression {
    /// As it was written.
    pub source: String,
    /// What it gives now, for a plug-in that asks ([`LayerDetail::Keys`]).
    pub value: Option<[f64; 4]>,
}

/// A layer property's value as its layer stream has it, in AE's units; `None` for what
/// is no stream's.
pub fn stream_numbers(value: &bae_model::Value) -> Option<[f64; 4]> {
    use bae_model::Value;
    Some(match value {
        Value::Float(v) => [*v, 0.0, 0.0, 0.0],
        Value::Int(v) => [*v as f64, 0.0, 0.0, 0.0],
        Value::Bool(v) => [f64::from(u8::from(*v)), 0.0, 0.0, 0.0],
        Value::Vec2([x, y]) => [*x, *y, 0.0, 0.0],
        Value::Vec3([x, y, z]) => [*x, *y, *z, 0.0],
        // AEGP_ColorVal: alpha first.
        Value::Color([r, g, b, a]) => [*a, *r, *g, *b],
        Value::Time(t) => [t.as_seconds(), 0.0, 0.0, 0.0],
        // The falloff's place in AE's menu.
        Value::Enum(v) => {
            let menu = ["none", "smooth", "inverse_square_clamped"];
            let place = menu.iter().position(|m| m == v)?;
            [place as f64 + 1.0, 0.0, 0.0, 0.0]
        }
        _ => return None,
    })
}

/// A layer rendered for a plug-in through AEGP's layer render options: the
/// layer with its masks and its first `effects` effects, at a comp time.
/// An adjustment layer short of its effects is what is below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerRender {
    /// The layer's id.
    pub layer: u32,
    /// How many of its effects apply.
    pub effects: u32,
    /// Comp time.
    pub time: LayerTime,
}

/// What SMART_PRE_RENDER says about a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreRendered {
    /// What the output covers.
    pub bounds: Rect,
    /// The layers at other times the plug-in asks for: its own (0) or a
    /// layer parameter's, and when.
    pub times: Vec<(u32, LayerTime)>,
    /// What of its input (its layer at the frame's time) the plug-in checks
    /// out for the asked output; `None` when it checks none out.
    #[serde(default)]
    pub input: Option<Rect>,
    /// The layer renders it asks for (AEGP_RenderAndCheckoutLayerFrame).
    #[serde(default)]
    pub renders: Vec<LayerRender>,
    /// The layer times (seconds) it asks for the value of a parameter with an
    /// expression at, that BAE did not send ([`ParamKeys::samples`]).
    #[serde(default)]
    pub values_at: Vec<f64>,
    /// The comp times (seconds) it asks what the comp is at, that BAE did not send
    /// ([`FrameContext::moments`]).
    #[serde(default)]
    pub moments_at: Vec<f64>,
    /// Whether its picture goes by the time itself, as the parameters are now
    /// (`NON_PARAM_VARY`, `WIDE_TIME_INPUT` after QUERY_DYNAMIC_FLAGS); `None`: it was
    /// not asked, or does not say.
    #[serde(default)]
    pub varies: Option<bool>,
    /// What the plug-in mixed into what the frame is kept under (`GuidMixInPtr`).
    #[serde(default)]
    pub mixed: Option<u64>,
    /// It asks for its layer with the colours under transparent pixels
    /// (`preserve_rgb_of_zero_alpha`): AE tells it of all of a masked layer then.
    #[serde(default)]
    pub whole: bool,
}

/// The input and output of a frame (rows of pixels, no padding), placed in
/// AE's layer pixels at the render scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// Input pixels across.
    pub width: u32,
    /// Input rows.
    pub height: u32,
    /// Where the input's first pixel is (not the layer's corner when an
    /// effect before this one grew the layer).
    pub origin: [i32; 2],
    /// Bits per channel.
    pub depth: Depth,
    /// Render scale: 0.5 at half resolution (AE's downsample factor).
    pub scale: f64,
    /// The output: it may reach outside the input (a glow).
    pub output: Rect,
    /// What the plug-in is asked for, wherever its layer ends: AE asks for the same
    /// all through a frame. `None`: for the output.
    #[serde(default)]
    pub asked: Option<Rect>,
    /// Where the effect's layer is in its comp.
    pub layer: LayerInfo,
    /// The working colour space is linear (else gamma-encoded).
    pub linear: bool,
}

impl Frame {
    /// Bytes of input pixels.
    pub fn input_len(&self) -> usize {
        self.depth.world_bytes(self.width, self.height)
    }

    /// Bytes of output pixels.
    pub fn output_len(&self) -> usize {
        self.depth
            .world_bytes(self.output.width(), self.output.height())
    }
}

/// Where each region of the frame memory starts: a multiple of this, the
/// largest page size BAE runs on (Apple silicon), so the GPU can bind a
/// region (and wrap it as a buffer of its own).
pub const REGION_ALIGN: usize = 16384;

/// Bytes after every world's pixels that are still its memory. AE 26.2.1
/// leaves at least this many after the last row of every world it gives or
/// makes (4 KiB more than the pixels, then rounded up by the allocator: measured
/// on macOS): a plug-in that writes a little past the end (a vector's width) does
/// no harm there.
pub const WORLD_SLACK: usize = 4096;

/// Bytes of frame memory that stay when later frames need less.
const KEPT_FRAME_MEMORY: usize = 512 << 20;

/// Where a frame's pixels are in the frame memory: the input, the other
/// frames in their order, the output; each region aligned, with at least
/// [`WORLD_SLACK`] bytes after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameLayout {
    /// The input.
    pub input: std::ops::Range<usize>,
    /// The other frames.
    pub others: Vec<std::ops::Range<usize>>,
    /// The output.
    pub output: std::ops::Range<usize>,
    /// Bytes of frame memory it needs (whole pages).
    pub len: usize,
}

impl FrameLayout {
    /// The layout of `frame` with `others`.
    pub fn new(frame: &Frame, others: &[OtherFrame]) -> FrameLayout {
        let mut at = 0;
        let mut region = |len: usize| {
            let start = at;
            at = (start + len + WORLD_SLACK).next_multiple_of(REGION_ALIGN);
            start..start + len
        };
        let input = region(frame.input_len());
        let others = others.iter().map(|o| region(o.len(frame.depth))).collect();
        let output = region(frame.output_len());
        FrameLayout {
            input,
            others,
            output,
            len: at.max(REGION_ALIGN),
        }
    }
}

/// The runner's frame memory as BAE maps it: where it is and how big, and
/// which one (it is made anew when it grows).
#[derive(Clone, Copy, Debug)]
pub struct FrameMemory {
    /// Its first byte (page-aligned).
    pub ptr: *mut u8,
    /// Bytes (whole pages).
    pub len: usize,
    /// Changes when the memory is made anew.
    pub id: u64,
    /// Windows: the file mapping it is a view of.
    #[cfg(windows)]
    pub mapping: *mut std::ffi::c_void,
}

/// What an effect is, after its global and parameter setup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectInfo {
    /// Display name.
    pub name: String,
    /// Effects-menu category.
    pub category: String,
    /// AE's identity of the effect.
    pub match_name: String,
    /// What it can do, from the flags it reported at global setup.
    pub caps: EffectCaps,
    /// Its parameters (the input layer left out).
    pub params: Vec<ParamDescriptor>,
    /// Optional caption set through the Effect UI suite.
    #[serde(default)]
    pub options_button: Option<String>,
    /// The plug-in asked for idle time (AEGP_RegisterIdleHook).
    #[serde(default)]
    pub idle: bool,
}

/// What a script a plug-in ran gave: its result as text or its error, and
/// the project's timestamp after it.
pub type ScriptOutcome = (Result<String, String>, u64);

/// A UI selector. Buttons use the parameter index during IPC.
// There are only a few at a time.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum DialogAction {
    /// PF_Cmd_USER_CHANGED_PARAM for a button: it may open a window.
    Button(u32),
    /// PF_Cmd_USER_CHANGED_PARAM after the user changed a parameter the plug-in
    /// asked to be told about: it may change others and its controls.
    Changed(u32),
    /// Only PF_Cmd_UPDATE_PARAMS_UI: which controls it shows with the values
    /// there are.
    Update,
    /// Nothing but its sequence setup: what the plug-in keeps of a new one is in
    /// [`DialogResult::kept`].
    New,
    /// PF_Cmd_EVENT on a control the plug-in draws itself.
    Event(UiEvent),
    /// PF_Cmd_DO_DIALOG.
    Options,
    /// PF_Cmd_ABOUT.
    About,
}

impl DialogAction {
    /// No window belongs to it: a runner that stays does it, and the user is
    /// not told that a plug-in is at work.
    pub fn is_quiet(self) -> bool {
        matches!(
            self,
            DialogAction::Changed(_)
                | DialogAction::Update
                | DialogAction::New
                | DialogAction::Event(_)
        )
    }
}

impl DialogAction {
    /// The user may do something in a window of the plug-in's until it answers.
    pub fn may_take_long(self) -> bool {
        match self {
            DialogAction::Update | DialogAction::New => false,
            DialogAction::Event(event) => event.kind == UiEventKind::Click,
            // (It may say something about the value.)
            DialogAction::Changed(_) => true,
            DialogAction::Button(_) | DialogAction::Options | DialogAction::About => true,
        }
    }
}

/// Per-instance controls. Strings belong to BAE after the callback returns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamUi {
    /// Row label.
    pub name: String,
    /// PF_PUI_DISABLED.
    pub disabled: bool,
    /// PF_PUI_INVISIBLE.
    pub hidden: bool,
    /// Popup entries, including separators.
    pub choices: Option<Vec<String>>,
    /// Button caption, distinct from the row label.
    pub caption: Option<String>,
}

/// The UI of changed parameters by one-based index.
pub type ParamControls = std::collections::BTreeMap<u32, ParamUi>;

/// A user interaction on one effect, at full resolution.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dialog {
    /// Action at the current layer time.
    pub action: DialogAction,
    /// Which use of the effect it is: what the plug-in keeps for a control from
    /// one [`DialogAction::Event`] to the next.
    pub instance: u64,
    /// Win32 owner HWND. Never pass process-local Cocoa pointers.
    pub owner: usize,
    /// Layer time.
    pub at: FrameTime,
    /// Layer geometry and timing.
    pub layer: LayerInfo,
    /// In parameter order, without the input.
    pub values: Vec<ParamValue>,
    /// Previous UI changes to the instance.
    pub controls: ParamControls,
    /// Layers of the containing comp.
    pub comp: Vec<CompLayer>,
    /// Comp settings, animation and masks.
    pub context: FrameContext,
}

/// One interaction's changes, indexed like the selector's parameter list.
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct DialogResult {
    /// Values flagged as changed by the plug-in.
    pub values: Vec<(u32, bae_model::Value)>,
    /// Cosmetic changes.
    pub controls: ParamControls,
    /// About text or a message for the user.
    pub message: String,
    /// After a [`DialogAction::Event`].
    pub ui: Option<UiAnswer>,
    /// What the plug-in keeps besides its parameters, if that changed.
    #[serde(default)]
    pub kept: Option<KeptData>,
    /// Its frames are to be drawn again, whether anything of it changed or not: something
    /// else did that they go by (`PF_OutFlag_FORCE_RERENDER`, `PF_ForceRerender`).
    #[serde(default)]
    pub again: bool,
}

/// Asks the user for a colour, with this title and starting from this one
/// (PF_AppColorPickerDialog): `None` if they cancel.
pub type PickColor<'a> = &'a mut dyn FnMut(&str, Rgba) -> Option<Rgba>;

/// Runs a script a plug-in asks for while the user uses it ([`Reply::Script`]).
pub type RunScript<'a> = &'a mut dyn FnMut(&str) -> ScriptOutcome;

/// A request to the runner.
#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    /// Every effect of a plug-in file (a scan: each is set up, then let go).
    Describe {
        /// `.plugin` bundle or `.aex`.
        plugin: PathBuf,
    },
    /// Load one effect; the runner serves it until it exits.
    Load {
        /// `.plugin` bundle or `.aex`.
        plugin: PathBuf,
        /// Which of the file's effects (PiPL order).
        effect: u32,
    },
    /// A single interactive call in a dedicated runner.
    Dialog {
        /// Plug-in file.
        plugin: PathBuf,
        /// PiPL effect index.
        effect: u32,
        /// State when the user pressed the button.
        dialog: Box<Dialog>,
    },
    /// The requested upstream frame, premultiplied ARGB8 in shared memory.
    DialogPixels {
        /// Frame size, zero on failure.
        size: [u32; 2],
        /// New mapping on the first frame or after resizing.
        shm: Option<ShmSpec>,
    },
    /// Render a frame of an instance (set up on first use).
    Render {
        /// Which use of the effect.
        instance: u64,
        /// When.
        at: FrameTime,
        /// One value per parameter.
        values: Vec<ParamValue>,
        /// Input and output frame.
        frame: Frame,
        /// The layer at the other times the plug-in asks for, in the frame
        /// memory after the input.
        others: Vec<OtherFrame>,
        /// Shared memory to map first (the first frame, or after growing).
        shm: Option<ShmSpec>,
        /// The layers of the effect's comp.
        #[serde(default)]
        comp: ListTold,
        /// What the effect is told besides values and pixels.
        #[serde(default)]
        context: FrameContext,
    },
    /// What SMART_PRE_RENDER says for the whole input `frame` at this time
    /// (`frame.output` is ignored).
    Bounds {
        /// Which use of the effect.
        instance: u64,
        /// When.
        at: FrameTime,
        /// One value per parameter.
        values: Vec<ParamValue>,
        /// The input.
        frame: Frame,
        /// The layers of the effect's comp.
        #[serde(default)]
        comp: ListTold,
        /// What the effect is told besides values and pixels.
        #[serde(default)]
        context: FrameContext,
    },
    /// Idle time: the plug-in's idle hooks run, with what AE would say is
    /// the active item and the project's timestamp.
    Idle {
        /// The active comp, if a comp is active.
        active_comp: Option<CompInfo>,
        /// Changes whenever the project changes.
        stamp: u64,
    },
    /// What the script a plug-in asked to run (a [`Reply::Script`]) gave: its
    /// result as text, or its error.
    ScriptDone {
        /// The result, or the error.
        result: Result<String, String>,
        /// The project's timestamp after it (it changes when the script
        /// changed the project).
        stamp: u64,
    },
    /// The answer to [`Reply::PickColor`].
    Picked(Option<Rgba>),
    /// The answer to [`Reply::Asks`].
    Answer(Answer),
    /// An instance is no longer used.
    Forget {
        /// Which.
        instance: u64,
    },
}

/// The runner's answer.
#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    /// [`Request::Describe`]: each effect, or why it could not be set up.
    Described(Vec<Result<EffectInfo, String>>),
    /// [`Request::Load`].
    Loaded(EffectInfo),
    /// The editor wants its input at this comp time and downsample factor.
    DialogFrame(LayerTime, u32),
    /// The plug-in wants the user to pick a colour ([`PickColor`]).
    PickColor {
        /// What the picker says it is for.
        title: String,
        /// The colour it starts from.
        color: Rgba,
    },
    /// The user closed the dialog.
    Dialog(DialogResult),
    /// The output is in the shared memory.
    Rendered,
    /// [`Self::Rendered`], but the plug-in asked for values BAE did not send, and got the
    /// nearest ones: all times it asked at ([`PreRendered::values_at`]). Or it did not
    /// ask for these of the sounds it was sent ([`FrameContext::sounds`]). Or it asked what
    /// the comp is at these times ([`PreRendered::moments_at`]), and was told of the frame's.
    RenderedAsking(Vec<f64>, Vec<SoundAsk>, Vec<f64>),
    /// [`Request::Bounds`].
    Bounds(PreRendered),
    /// Done.
    Done,
    /// [`Request::Idle`]: done, and the plug-in wants its next idle time soon, whether
    /// something changes or not (AEGP_CauseIdleRoutinesToBeCalled).
    IdleAgain,
    /// The plug-in or the runner failed.
    Failed(String),
    /// The plug-in asked more about the comp's layers than BAE sent (no
    /// [`CompLayer::facts`] or [`CompLayer::tree`]): render again with it.
    NeedsLayers(LayerDetail),
    /// The runner has not the list of layers it was told the number of ([`ListTold`]), and has
    /// forgotten all others. Again, with all of it.
    NeedsList,
    /// The plug-in asked for a layer at another time only when it rendered: from now
    /// on [`Request::Bounds`] says so before. Render again.
    NeedsTimes,
    /// The plug-in asked for sounds BAE did not send ([`FrameContext::sounds`]).
    /// Render again with them.
    NeedsSounds(Vec<SoundAsk>),
    /// The plug-in cancelled the frame (`PF_Interrupt_CANCEL`) and gave no
    /// reason.
    Cancelled,
    /// While a command runs: run this ExtendScript (AEGP_ExecuteScript) and
    /// answer [`Request::ScriptDone`].
    Script {
        /// The script.
        source: String,
    },
    /// While a command runs: the plug-in wants to know of others installed with it.
    /// Answered with [`Request::Answer`].
    Asks(Asked),
}

/// What a plug-in may ask about the comp's layers besides where they are:
/// BAE sends it once it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LayerDetail {
    /// Their names, switches and sources ([`CompLayer::facts`]).
    Facts,
    /// The keyframes of their own properties, and their markers ([`CompLayer::keys`]), and
    /// what their expressions give ([`StreamExpression::value`]).
    Keys,
    /// Their properties too ([`CompLayer::tree`]), and nested comps.
    Trees,
    /// All that the effects on its own layer are set to ([`FrameContext::beside`]).
    Effects,
}

/// Why a call did not complete.
#[derive(Debug)]
pub enum RunnerError {
    /// The runner could not be started.
    Start(String),
    /// The runner exited (the plug-in crashed) or did not answer in time;
    /// it has been stopped.
    Crashed(String),
    /// The plug-in reported an error.
    Failed(String),
    /// The plug-in asked more about layers than BAE sent
    /// ([`Reply::NeedsLayers`]).
    NeedsLayers(LayerDetail),
    /// The plug-in asked for layers at other times than BAE knew of
    /// ([`Reply::NeedsTimes`]).
    NeedsTimes,
    /// The plug-in asked for these sounds ([`Reply::NeedsSounds`]).
    NeedsSounds(Vec<SoundAsk>),
    /// The plug-in cancelled the frame ([`Reply::Cancelled`]).
    Cancelled,
    /// NVIDIA's CUDA driver crashed under the plug-in, as it does when the
    /// graphics card has no memory left: the plug-in's runners start without CUDA
    /// from now on ([`Runner::start_for`]), and it renders on the processor. Try
    /// again.
    CudaCrashed,
    /// The plug-in has a window open where the user does not see it, but is to
    /// ([`crate::windows`]): the runner was stopped. The next one is where they see it.
    Unseen,
    /// The frame was no longer wanted past [`Patience::min`]
    /// ([`Runner::set_wanted`]): the runner was stopped. Not the plug-in's
    /// fault.
    Abandoned,
    /// The runner held this many bytes, more than there is room for ([`crate::memory`]):
    /// it was stopped. The plug-in would do the same again.
    TooMuchMemory(u64),
}

/// How the text of [`RunnerError::TooMuchMemory`] starts.
pub const TOO_MUCH_MEMORY: &str = "the plug-in took more memory than there is: ";

impl RunnerError {
    /// How much memory the plug-in held of which `text` says that it was
    /// [`RunnerError::TooMuchMemory`].
    pub fn memory_taken(text: &str) -> Option<&str> {
        let rest = text.strip_prefix(TOO_MUCH_MEMORY)?;
        Some(rest.split_once(';')?.0)
    }
}

impl std::fmt::Display for RunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunnerError::Start(m) => write!(f, "{NO_RUNNER}: {m}"),
            RunnerError::Crashed(m) | RunnerError::Failed(m) => write!(f, "{m}"),
            RunnerError::NeedsLayers(LayerDetail::Facts) => {
                write!(f, "the plug-in asks about layers what BAE did not send")
            }
            RunnerError::NeedsLayers(LayerDetail::Keys) => {
                write!(f, "the plug-in asks for layers' keyframes BAE did not send")
            }
            RunnerError::NeedsLayers(LayerDetail::Trees) => {
                write!(f, "the plug-in walks layers' properties BAE did not send")
            }
            RunnerError::NeedsLayers(LayerDetail::Effects) => {
                write!(
                    f,
                    "the plug-in calls the effects beside it, which BAE did not send"
                )
            }
            RunnerError::NeedsSounds(_) => write!(f, "the plug-in asks what a layer sounds like"),
            RunnerError::NeedsTimes => {
                write!(f, "the plug-in asks for a layer at a time BAE did not send")
            }
            RunnerError::Cancelled => write!(f, "the plug-in cancelled the frame"),
            RunnerError::CudaCrashed => {
                write!(
                    f,
                    "CUDA crashed under the plug-in, which starts again without it"
                )
            }
            RunnerError::Unseen => {
                write!(f, "the plug-in opened a window; it starts again to show it")
            }
            RunnerError::Abandoned => write!(
                f,
                "the frame was no longer wanted; the plug-in working on it was stopped"
            ),
            RunnerError::TooMuchMemory(bytes) => write!(
                f,
                "{TOO_MUCH_MEMORY}{}; it was stopped, try smaller settings",
                memory::gigabytes(*bytes)
            ),
        }
    }
}

impl std::error::Error for RunnerError {}

/// How many times a frame is told of its comp at ([`FrameContext::moments`]).
pub const MOST_MOMENTS: usize = 64;

/// Before the names of the suites a plug-in that did not start asked for and
/// BAE does not have, in what the runner says of it.
pub const NOT_PROVIDED: &str = "it asked for suites BAE does not have: ";
/// Before the names of the DLLs a plug-in needs to be loaded and this computer does not have.
pub const NOT_HERE: &str = "it needs files that are not on this computer: ";
/// How [`RunnerError::Start`] begins.
pub const NO_RUNNER: &str = "cannot start the plug-in runner";
/// In what is said of a plug-in that cancelled its start (`PF_Interrupt_CANCEL`), as it does
/// when the user closes the window it asks something in.
pub const CLOSED: &str = "failed (512)";

/// How the messages of a runner BAE stopped for not answering in time
/// start ([`Patience::give_up`], a load or describe past its time).
const NOT_ANSWERING: [&str; 3] = [
    "the plug-in did not answer within",
    "the plug-in stopped working",
    "the plug-in was still not done",
];

impl RunnerError {
    /// BAE stopped the runner because it did not answer in time (a hang),
    /// rather than the runner ending by itself.
    pub fn timed_out(&self) -> bool {
        matches!(self, RunnerError::Crashed(m) if NOT_ANSWERING.iter().any(|s| m.starts_with(s)))
    }
}

/// How a runner that ended by itself ended, for the message that says the
/// plug-in crashed: the Windows exception (`access violation, 0xC0000005`)
/// or the signal (`SIGSEGV`) that ended it, or its exit code.
pub fn ending(status: std::process::ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return match signal_name(signal) {
                Some(name) => name.to_owned(),
                None => format!("signal {signal}"),
            };
        }
    }
    match status.code() {
        // Windows: a process an exception ended exits with its code.
        Some(code) if code < 0 => {
            let code = code as u32;
            match exception_name(code) {
                Some(name) => format!("{name}, 0x{code:08X}"),
                None => format!("exception 0x{code:08X}"),
            }
        }
        Some(code) => format!("exit code {code}"),
        None => status.to_string(),
    }
}

/// What Windows exception `code` (an NTSTATUS) is, for the ones a crashing
/// plug-in ends with.
pub fn exception_name(code: u32) -> Option<&'static str> {
    Some(match code {
        0x8000_0003 => "breakpoint",
        0xC000_0005 => "access violation",
        0xC000_0006 => "in-page error",
        0xC000_001D => "illegal instruction",
        0xC000_0025 => "noncontinuable exception",
        0xC000_008C => "array bounds exceeded",
        0xC000_008E => "floating-point division by zero",
        0xC000_0094 => "integer division by zero",
        0xC000_0095 => "integer overflow",
        0xC000_0096 => "privileged instruction",
        0xC000_00FD => "stack overflow",
        0xC000_0135 => "a DLL was not found",
        0xC000_0142 => "a DLL failed to initialise",
        0xC000_0374 => "heap corruption",
        0xC000_0409 => "stack buffer overrun or fast fail",
        0xC000_0417 => "invalid C runtime parameter",
        0xE06D_7363 => "C++ exception",
        _ => return None,
    })
}

/// The name of Unix signal `signal` (`SIGSEGV`), for the ones a crashing
/// plug-in ends with.
pub fn signal_name(signal: i32) -> Option<&'static str> {
    Some(match signal {
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        #[cfg(target_os = "macos")]
        10 => "SIGBUS",
        #[cfg(not(target_os = "macos"))]
        7 => "SIGBUS",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return None,
    })
}

/// Writes a runner's error output to BAE's log, line by line, with its
/// process id (several run at once): its crash report and what the plug-in
/// asked for and did not get as warnings, the suites it was given as debug,
/// the rest (the plug-in's own messages, `BAE_AEX_TRACE` and
/// `BAE_AEX_TIMING` lines) as info. Without this it went to BAE's own error
/// output, which is no log file (none at all for the Windows app).
/// Whether the runner said it crashed in CUDA's driver.
fn log_runner_output(output: impl io::Read, pid: u32, plugin: &Path) -> bool {
    use std::io::BufRead;
    let mut output = io::BufReader::new(output);
    let mut line = Vec::new();
    let mut cuda = false;
    loop {
        line.clear();
        match output.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break cuda,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end();
        if text.is_empty() {
            continue;
        }
        let said = text.strip_prefix("bae-aex-runner: ").unwrap_or(text);
        cuda |= said.starts_with("crashed") && said.contains(" at nvcuda");
        if let Some(message) = said.strip_prefix(TELLS_THE_USER)
            && let Ok(message) = serde_json::from_str::<String>(message)
            && let Some(show) = ON_MESSAGE.get()
        {
            show(plugin, &message);
        }
        match runner_line_level(text) {
            tracing::Level::WARN => tracing::warn!(target: "bae_aex_runner", pid, "{said}"),
            tracing::Level::DEBUG => tracing::debug!(target: "bae_aex_runner", pid, "{said}"),
            _ => tracing::info!(target: "bae_aex_runner", pid, "{said}"),
        }
    }
}

/// The log level of a line of a runner's error output.
fn runner_line_level(line: &str) -> tracing::Level {
    let Some(said) = line.strip_prefix("bae-aex-runner: ") else {
        return tracing::Level::INFO;
    };
    let warns = [
        "crashed",
        "stack:",
        "suite not provided",
        "callback not provided",
        "refused",
    ];
    if warns.iter().any(|w| said.starts_with(w)) {
        tracing::Level::WARN
    } else if said.starts_with("suite ") {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    }
}

/// What a plug-in stopped at when it took it back ([`Kept`]): the plug-in and
/// the [`Kept::id`]. Data from another system or another version, say. The next
/// runner starts without it, or every frame would stop one.
static LEFT_OUT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

/// The plug-in files CUDA's driver crashed under ([`RunnerError::CudaCrashed`]).
/// Others keep it: the driver's Direct3D side needs it itself.
static WITHOUT_CUDA: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// How long a runner whose output ended is given to finish exiting, so the
/// crash message can say how it ended.
const CRASH_WAIT: Duration = Duration::from_secs(1);

/// How long a runner waits for others to start ([`Runner::starts_alone`]).
const LONGEST_TURN: Duration = Duration::from_secs(10);

/// Environment variable with which every window a plug-in opens is seen, to find out whether
/// one does something else where nobody sees it ([`crate::windows`]).
pub const SEEN_ENV: &str = "BAE_AEX_SEEN";

/// Environment variable with the number of the process a runner nobody sees ends with
/// (Windows): one that waits for an answer does not read that its input has ended.
pub const ENDS_WITH_ENV: &str = "BAE_AEX_ENDS_WITH";

/// What a runner's line begins with that is for the user, the text as JSON after it.
pub const TELLS_THE_USER: &str = "tells the user: ";

type OnMessage = Box<dyn Fn(&Path, &str) + Send + Sync>;
static ON_MESSAGE: std::sync::OnceLock<OnMessage> = std::sync::OnceLock::new();

/// What plug-ins tell the user (AEGP_ReportInfo) goes to `show`, with the plug-in's file.
pub fn on_message(show: impl Fn(&Path, &str) + Send + Sync + 'static) {
    let _ = ON_MESSAGE.set(Box::new(show));
}

/// Tells a runner the file that has what plug-ins keep in AE's preferences.
pub const PREFERENCES_ENV: &str = "BAE_AEX_PREFERENCES";

static PREFERENCES: Mutex<Option<String>> = Mutex::new(None);

/// Runners started from now on keep plug-ins' preferences in `file`.
pub fn keep_preferences_in(file: &Path) {
    let file = file.to_string_lossy().into_owned();
    *PREFERENCES.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
}

/// A running `bae-aex-runner`.
pub struct Runner {
    child: Helper,
    /// Open until the runner is let go.
    stdin: Option<RunnerInput>,
    replies: Receiver<io::Result<Vec<u8>>>,
    shm: Option<Shm>,
    /// Counts the frame memories made.
    shm_id: u64,
    /// The runner mapped the current `shm`.
    mapped: bool,
    alive: bool,
    /// Tells whether it works on a frame ([`Runner::watch_cpu`]).
    cpu: Option<CpuTime>,
    patience: Patience,
    /// How long a question no window belongs to may take, its plug-in's start
    /// included.
    answer_within: Duration,
    /// Tells whether the frame it renders is still wanted
    /// ([`Runner::set_wanted`]).
    wanted: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
    /// [`Runner::take_asked`].
    asked: Vec<f64>,
    /// [`Runner::take_moments`].
    moments: Vec<f64>,
    /// [`Runner::take_unheard`].
    unheard: Vec<SoundAsk>,
    /// How long a plug-in may take to load.
    load_timeout: Duration,
    /// [`Runner::starts_alone`], until it has started.
    alone: Option<&'static Turns>,
    /// The [`Kept::id`] it has of each instance: the data is sent once, not
    /// with every frame.
    kept: std::collections::HashMap<u64, u64>,
    /// The layers' keyframes it has.
    keys: KeysHeld,
    /// The lists of layers it has.
    lists: ListsHeld,
    /// The effects it was told of.
    told: Told,
    /// The plug-in and which of its effects.
    serves: String,
    /// The [`Kept::id`] sent with the request it works on.
    restores: Option<u64>,
    /// What it said to [`Runner::bounds`].
    answers: Answers,
    /// The plug-in file, and what [`log_runner_output`] found once its error output
    /// ended; none for a runner without CUDA.
    cuda_crashed: Option<(PathBuf, Receiver<bool>)>,
    /// The general plug-in it starts for its own ([`crate::general`]).
    starting: Option<PathBuf>,
    /// The plug-in file it was started for, if BAE looks for windows of its.
    plugin: Option<PathBuf>,
    /// Nobody sees its windows.
    unseen: bool,
    /// [`Self::wants_idle_again`].
    idle_again: bool,
    /// [`Self::is_for_user`].
    for_user: bool,
    /// When the user is to see a window it opens.
    shows: crate::windows::Shows,
    windows: crate::windows::Open,
}

/// [`Runner::serves`].
fn serves(plugin: &Path, effect: u32) -> String {
    format!("{} {effect}", plugin.display())
}

impl Runner {
    /// Starts `program` (the runner executable).
    pub fn start(program: &Path) -> Result<Runner, RunnerError> {
        Self::started(program, None, false)
    }

    /// [`Runner::start`] for the plug-in file `plugin`: without CUDA when that
    /// crashed under it before. On Windows nobody sees what windows it opens, unless the
    /// user wants to ([`crate::windows`]).
    pub fn start_for(program: &Path, plugin: &Path) -> Result<Runner, RunnerError> {
        let unseen = !crate::windows::take_shown(plugin) && std::env::var_os(SEEN_ENV).is_none();
        let mut runner = Self::started(program, Some(plugin), unseen)?;
        runner.plugin = Some(plugin.to_owned());
        Ok(runner)
    }

    /// [`Runner::start_for`] for something of the plug-in's that the user clicked on: its
    /// windows are for them.
    pub fn start_for_user(program: &Path, plugin: &Path) -> Result<Runner, RunnerError> {
        let mut runner = Self::started(program, Some(plugin), false)?;
        runner.for_user = true;
        Ok(runner)
    }

    fn started(program: &Path, plugin: Option<&Path>, unseen: bool) -> Result<Runner, RunnerError> {
        let without = WITHOUT_CUDA.lock().unwrap_or_else(PoisonError::into_inner);
        let cuda = plugin.filter(|p| !without.iter().any(|w| w == p));
        drop(without);
        let mut set: Vec<(&str, &str)> = Vec::new();
        if plugin.is_some() && cuda.is_none() {
            set.push(("CUDA_VISIBLE_DEVICES", "-1"));
        }
        let preferences = PREFERENCES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(file) = &preferences {
            set.push((PREFERENCES_ENV, file));
        }
        // Where it asks something nobody sees, nobody would ever end it.
        let bae = std::process::id().to_string();
        if cfg!(windows) && unseen {
            set.push((ENDS_WITH_ENV, &bae));
        }
        #[cfg(unix)]
        let (mut child, stdin, mut stdout, stderr, unseen) = {
            use std::os::fd::OwnedFd;
            let _ = unseen;
            let (stdin, its) =
                RunnerInput::pair().map_err(|e| RunnerError::Start(e.to_string()))?;
            let mut child = Command::new(program)
                .stdin(Stdio::from(OwnedFd::from(its)))
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .envs(set.iter().copied())
                .spawn()
                .map_err(|e| RunnerError::Start(format!("{}: {e}", program.display())))?;
            let stdout = child.stdout.take().expect("piped stdout");
            let stderr = child.stderr.take().expect("piped stderr");
            (child, stdin, stdout, stderr, false)
        };
        #[cfg(windows)]
        let bae_platform::unseen::Started {
            process: mut child,
            stdin,
            mut stdout,
            stderr,
            unseen,
        } = bae_platform::unseen::start(program, &set, unseen)
            .map_err(|e| RunnerError::Start(format!("{}: {e}", program.display())))?;
        let pid = child.id();
        // Read until the runner ends, or it would block once the pipe is
        // full.
        let (said, cuda_crashed) = channel();
        let whose = plugin.unwrap_or(Path::new("")).to_owned();
        if let Err(e) = std::thread::Builder::new()
            .name("bae-aex-runner-log".into())
            .spawn(move || said.send(log_runner_output(stderr, pid, &whose)))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunnerError::Start(e.to_string()));
        }
        let (tx, replies) = channel();
        std::thread::Builder::new()
            .name("bae-aex-runner-reader".into())
            .spawn(move || {
                loop {
                    let message = read_message(&mut stdout);
                    let end = message.is_err();
                    if tx.send(message).is_err() || end {
                        break;
                    }
                }
            })
            .map_err(|e| RunnerError::Start(e.to_string()))?;
        Ok(Runner {
            child,
            stdin: Some(stdin),
            replies,
            shm: None,
            shm_id: 0,
            mapped: false,
            alive: true,
            cpu: None,
            patience: Patience::FRAME,
            answer_within: Duration::from_secs(60),
            wanted: None,
            asked: Vec::new(),
            moments: Vec::new(),
            unheard: Vec::new(),
            load_timeout: LOAD_TIMEOUT,
            alone: None,
            kept: Default::default(),
            keys: KeysHeld::default(),
            lists: ListsHeld::default(),
            told: Told::default(),
            serves: String::new(),
            restores: None,
            answers: Answers::default(),
            cuda_crashed: cuda.map(|plugin| (plugin.to_owned(), cuda_crashed)),
            starting: None,
            plugin: None,
            unseen,
            idle_again: false,
            for_user: false,
            shows: Default::default(),
            windows: Default::default(),
        })
    }

    /// `context` as it is sent about `instance`.
    fn told(&mut self, instance: u64, context: &FrameContext) -> FrameContext {
        let mut context = context.clone();
        if self.leaves_out(&context.kept) {
            context.kept = Kept::default();
        }
        let id = context.kept.id;
        if self.kept.insert(instance, id) == Some(id) {
            context.kept.data = None;
        } else {
            self.restores = Some(id).filter(|id| *id != 0);
        }
        context
    }

    fn leaves_out(&self, kept: &Kept) -> bool {
        let all = LEFT_OUT.lock().unwrap_or_else(PoisonError::into_inner);
        all.iter()
            .any(|(s, id)| *id == kept.id && *s == self.serves)
    }

    /// For work nobody waits for: `lower` lowers the process's priority, and a
    /// plug-in gets twice the time to load, as others may keep the processor
    /// from it.
    pub fn stay_in_background(&mut self, lower: impl FnOnce(&Helper)) {
        lower(&self.child);
        self.load_timeout = 2 * LOAD_TIMEOUT;
    }

    /// A frame past [`Patience::min`] that `wanted` says nobody wants any
    /// more (a preview moved on) is given up: the runner is stopped
    /// ([`RunnerError::Abandoned`]). `None`: every frame is waited for (an
    /// export).
    pub fn set_wanted(&mut self, wanted: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>) {
        self.wanted = wanted;
    }

    /// It was started for something the user clicked on ([`Runner::start_for_user`]).
    pub fn is_for_user(&self) -> bool {
        self.for_user
    }

    /// Whether nobody sees its windows.
    pub fn is_unseen(&self) -> bool {
        self.unseen
    }

    /// The user `clicked` on something of the plug-in's, which is what it is asked about
    /// from now on: with a window nobody sees it is stopped ([`RunnerError::Unseen`]).
    pub fn set_clicked(&mut self, clicked: bool) {
        self.shows = match clicked {
            true => crate::windows::Shows::AtOnce,
            false => crate::windows::Shows::Asked,
        };
    }

    /// The first thing the plug-in does in this runner, a frame or an answer to a
    /// question no window belongs to, waits for its turn: some plug-ins get in
    /// each other's way then, and stand still for seconds.
    pub fn starts_alone(&mut self, turns: &'static Turns) {
        self.alone = Some(turns);
    }

    fn turn(&mut self) -> Option<Turn<'static>> {
        self.alone.take()?.take(LONGEST_TURN)
    }

    /// Frames are waited for as long as `cpu` shows the runner working
    /// ([`Patience`]); without it, for [`Patience::unwatched`].
    pub fn watch_cpu(&mut self, cpu: CpuTime) {
        self.cpu = Some(cpu);
    }

    /// What `measure` finds of its process.
    pub fn measure<T>(&self, measure: fn(&Helper) -> Option<T>) -> Option<T> {
        measure(&self.child).filter(|_| self.alive)
    }

    /// `comp` as a message has it: what the runner has is left out.
    fn told_layers(&mut self, comp: &[CompLayer]) -> Vec<CompLayer> {
        let mut comp = comp.to_vec();
        self.keys.leave_out(&mut comp);
        self.told.tell(&mut comp);
        comp
    }

    /// `comp` as it is sent: its number, where the runner has all of it.
    fn list_told(&mut self, comp: &CompList) -> ListTold {
        let id = comp.id();
        if id == 0 {
            return ListTold::default();
        }
        let has = self.lists.has(id) && self.keys.has(comp);
        self.lists.name(id);
        let layers = match has {
            true => {
                self.keys.name(comp);
                None
            }
            false => Some(self.told_layers(comp)),
        };
        ListTold { id, layers }
    }

    /// Tests: as if it had been told of `comp`.
    #[doc(hidden)]
    pub fn assume_told(&mut self, comp: &CompList) {
        self.lists.name(comp.id());
    }

    /// It says [`Reply::NeedsList`]: as if it was told of nothing yet.
    fn tell_all_again(&mut self) {
        tracing::debug!("{}: the list of layers is sent again", self.serves);
        self.lists.clear();
        self.keys = KeysHeld::default();
        self.kept.clear();
    }

    /// Waits for frames with `patience` instead of [`Patience::FRAME`].
    pub fn set_patience(&mut self, patience: Patience) {
        self.patience = patience;
    }

    /// Invoke a UI selector on a separate runner. The user controls how long
    /// the window is open. EOF and process crashes still end the wait, and so
    /// does a plug-in that hangs where no window can be open.
    pub fn dialog(
        &mut self,
        plugin: PathBuf,
        effect: u32,
        mut dialog: Dialog,
        mut input: impl FnMut(LayerTime, u32) -> Option<([u32; 2], Vec<u8>)>,
        pick: PickColor<'_>,
        script: RunScript<'_>,
    ) -> Result<DialogResult, RunnerError> {
        let within = (!dialog.action.may_take_long()).then_some(self.answer_within);
        let _turn = within.map(|_| self.turn());
        let instance = dialog.instance;
        self.serves = serves(&plugin, effect);
        let left_out = self.leaves_out(&dialog.context.kept);
        dialog.context = self.told(instance, &dialog.context);
        dialog.comp = self.told_layers(&dialog.comp);
        self.send(&Request::Dialog {
            plugin,
            effect,
            dialog: Box::new(dialog),
        })?;
        loop {
            let reply = match within {
                Some(within) => self.receive_while(within, crate::windows::Open::any)?,
                None => {
                    let mut watch = Watch::default();
                    loop {
                        let look = std::time::Instant::now() + memory::EVERY;
                        if let Some(message) = self.message(look, &mut watch)? {
                            break self.reply(message)?;
                        }
                    }
                }
            };
            match reply {
                Reply::Dialog(mut result) => {
                    if left_out {
                        // The project keeps what it has.
                        result.kept = None;
                    }
                    if let Some(KeptData(data)) = &result.kept {
                        self.kept.insert(instance, Kept::id(data));
                    }
                    return Ok(result);
                }
                Reply::PickColor { title, color } => {
                    let picked = pick(&title, color);
                    self.send(&Request::Picked(picked))?;
                }
                Reply::Script { source } => {
                    let (result, stamp) = script(&source);
                    self.send(&Request::ScriptDone { result, stamp })?;
                }
                Reply::DialogFrame(at, scale) => {
                    let (size, shm) = if let Some((size, pixels)) = input(at, scale) {
                        self.frame_memory(pixels.len())?;
                        let buf = self.shm.as_mut().unwrap();
                        buf.map[..pixels.len()].copy_from_slice(&pixels);
                        (size, (!self.mapped).then(|| buf.spec()))
                    } else {
                        ([0, 0], None)
                    };
                    self.send(&Request::DialogPixels { size, shm })?;
                    if size != [0, 0] {
                        self.mapped = true;
                    }
                }
                _ => return Err(self.stop("unexpected dialog reply".into())),
            }
        }
    }

    /// Process to grant foreground activation for a user-initiated dialog.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether the runner is still serving (it is stopped after a crash or
    /// a hang).
    pub fn alive(&self) -> bool {
        self.alive
    }

    /// The runner's output ended: it crashed. Says how it ended, once it
    /// has ([`CRASH_WAIT`]).
    fn crashed(&mut self) -> RunnerError {
        let end = std::time::Instant::now() + CRASH_WAIT;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if std::time::Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => break None,
            }
        };
        let why = match status {
            Some(status) => format!("the plug-in crashed ({})", ending(status)),
            None => "the plug-in crashed".into(),
        };
        if let Some((plugin, said)) = self.cuda_crashed.take()
            && said.recv_timeout(CRASH_WAIT) == Ok(true)
        {
            tracing::warn!(
                "{}: {why} in CUDA's driver; it runs without CUDA from now on",
                plugin.display()
            );
            let mut all = WITHOUT_CUDA.lock().unwrap_or_else(PoisonError::into_inner);
            all.push(plugin);
            drop(all);
            self.stop(why);
            return RunnerError::CudaCrashed;
        }
        self.stop(why)
    }

    fn stop(&mut self, why: String) -> RunnerError {
        self.alive = false;
        self.windows = Default::default();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(plugin) = self.starting.take()
            && let Some(general) = General::installed()
        {
            tracing::warn!(
                "{}: stopped when it was started for a plug-in that asks for its suite ({why}); \
                 plug-ins do without it from now on",
                plugin.display()
            );
            general.failed(&plugin);
            // (It is no fault of what the plug-in keeps.)
            self.restores = None;
        }
        if let Some(id) = self.restores.take() {
            tracing::warn!(
                "{}: stopped when it took back what it keeps in the project ({why}); it starts \
                 without that now",
                self.serves
            );
            let mut all = LEFT_OUT.lock().unwrap_or_else(PoisonError::into_inner);
            all.push((self.serves.clone(), id));
        }
        RunnerError::Crashed(why)
    }

    fn exchange(&mut self, request: &Request, timeout: Duration) -> Result<Reply, RunnerError> {
        self.send(request)?;
        self.receive(timeout)
    }

    /// Writes `request` to the runner (with the frame memory, the first
    /// time a render uses it).
    fn send(&mut self, request: &Request) -> Result<(), RunnerError> {
        if !self.alive {
            return Err(RunnerError::Crashed(
                "the plug-in runner has stopped".into(),
            ));
        }
        match request {
            Request::Bounds { .. } | Request::Answer(_) => {}
            Request::Render { instance, at, .. } => self.answers.drawn(*instance, *at),
            _ => self.answers.clear(),
        }
        let stdin = self.stdin.as_mut().expect("open until dropped");
        if let Err(e) = write_message(stdin, request) {
            return Err(self.stop(format!("the plug-in runner is gone: {e}")));
        }
        #[cfg(unix)]
        if let (
            Request::Render { shm: Some(_), .. } | Request::DialogPixels { shm: Some(_), .. },
            Some(shm),
        ) = (request, &self.shm)
            && let Err(e) = shm.send_fd(self.stdin.as_ref().expect("open until dropped"))
        {
            return Err(self.stop(format!("cannot share the frame memory: {e}")));
        }
        Ok(())
    }

    /// The runner's next message.
    fn receive(&mut self, timeout: Duration) -> Result<Reply, RunnerError> {
        self.receive_while(timeout, |_| false)
    }

    /// [`Self::receive`], but a plug-in with a window open that `waits` for the user is not
    /// stuck: it has all the time they need.
    fn receive_while(
        &mut self,
        timeout: Duration,
        waits: fn(&crate::windows::Open) -> bool,
    ) -> Result<Reply, RunnerError> {
        let mut watch = Watch::default();
        loop {
            let until = std::time::Instant::now() + timeout;
            match self.message(until, &mut watch)? {
                Some(message) => return self.reply(message),
                None if waits(&self.windows) => {}
                None => {
                    return Err(self.stop(format!(
                        "the plug-in did not answer within {} s and was stopped",
                        timeout.as_secs()
                    )));
                }
            }
        }
    }

    /// The runner's next message if one comes before `until`; its memory is looked at
    /// meanwhile ([`crate::memory`]).
    fn message(
        &mut self,
        until: std::time::Instant,
        watch: &mut Watch,
    ) -> Result<Option<io::Result<Vec<u8>>>, RunnerError> {
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match self.replies.recv_timeout(left.min(memory::EVERY)) {
                Ok(message) => match self.answered(message)? {
                    None => continue,
                    message => return Ok(message),
                },
                Err(RecvTimeoutError::Disconnected) => return Err(self.crashed()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Some(bytes) = watch.look(&self.child) {
                (self.restores, self.starting) = (None, None);
                self.stop("it took too much memory".into());
                return Err(RunnerError::TooMuchMemory(bytes));
            }
            #[cfg(windows)]
            if let Some(plugin) = &self.plugin
                && (self.windows).look(self.child.id(), plugin, self.unseen, self.shows)
            {
                (self.restores, self.starting) = (None, None);
                self.stop("it opened a window".into());
                return Err(RunnerError::Unseen);
            }
            if left <= memory::EVERY {
                return Ok(None);
            }
        }
    }

    /// Answers `message` if it is a question of its plug-in's ([`Reply::Asks`]); what else
    /// it is is for others.
    fn answered(
        &mut self,
        message: io::Result<Vec<u8>>,
    ) -> Result<Option<io::Result<Vec<u8>>>, RunnerError> {
        // (Few are as short as this, and none so often that reading them twice matters.)
        const QUESTION: &[u8] = b"{\"Asks\":";
        let Ok(bytes) = &message else {
            return Ok(Some(message));
        };
        if !bytes.starts_with(QUESTION) {
            return Ok(Some(message));
        }
        let Ok(Reply::Asks(question)) = bae_model::read_json::<Reply>(bytes) else {
            return Ok(Some(message));
        };
        self.starting = None;
        let answer = match General::installed() {
            Some(general) => general.answer(&question),
            None => question.unknown(),
        };
        if let Answer::Plugin(plugin) = &answer {
            self.starting = plugin.clone();
        }
        self.send(&Request::Answer(answer))?;
        Ok(None)
    }

    /// The runner's reply to a frame, waited for with [`Patience`]: as long
    /// as the runner works on it.
    fn receive_frame(&mut self) -> Result<Reply, RunnerError> {
        let p = self.patience;
        let asked = std::time::Instant::now();
        let mut last = (asked, self.cpu.and_then(|f| f(&self.child)));
        let mut working = asked;
        let mut watch = Watch::default();
        loop {
            if let Some(message) = self.message(last.0 + p.every, &mut watch)? {
                return self.reply(message);
            }
            let now = std::time::Instant::now();
            let cpu = self.cpu.and_then(|f| f(&self.child));
            let quiet = match (last.1, cpu) {
                (Some(before), Some(after)) => {
                    let used = after.saturating_sub(before).as_secs_f64();
                    if used >= p.idle_cpu * (now - last.0).as_secs_f64() {
                        working = now;
                    }
                    Some(now - working)
                }
                _ => None,
            };
            last = (now, cpu);
            if let Some(why) = p.give_up(now - asked, quiet) {
                return Err(self.stop(why));
            }
            if now - asked >= p.min && self.wanted.as_ref().is_some_and(|w| !w()) {
                (self.restores, self.starting) = (None, None);
                self.stop("the frame was no longer wanted".into());
                return Err(RunnerError::Abandoned);
            }
        }
    }

    /// A message read from the runner as its reply.
    fn reply(&mut self, message: io::Result<Vec<u8>>) -> Result<Reply, RunnerError> {
        let reply = match message {
            Ok(bytes) => bae_model::read_json::<Reply>(&bytes)
                .map_err(|e| self.stop(format!("bad reply from the plug-in runner: {e}")))?,
            Err(_) => return Err(self.crashed()),
        };
        (self.restores, self.starting) = (None, None);
        #[cfg(windows)]
        self.windows.answered();
        match reply {
            Reply::Failed(m) => Err(RunnerError::Failed(m)),
            Reply::Cancelled => Err(RunnerError::Cancelled),
            r => Ok(r),
        }
    }

    /// Sends a frame's request ([`Self::exchange`]) and waits for its reply
    /// with [`Patience`].
    fn exchange_frame(&mut self, request: &Request) -> Result<Reply, RunnerError> {
        let renders = matches!(request, Request::Render { .. });
        let _turn = renders.then(|| self.turn());
        self.send(request)?;
        self.receive_frame()
    }

    /// [`Self::exchange`] for what loads the plug-in, which may wait for the user.
    fn loads(&mut self, request: &Request) -> Result<Reply, RunnerError> {
        self.send(request)?;
        self.receive_while(self.load_timeout, crate::windows::Open::any)
    }

    /// Every effect of a plug-in file.
    pub fn describe(
        &mut self,
        plugin: &Path,
    ) -> Result<Vec<Result<EffectInfo, String>>, RunnerError> {
        let request = Request::Describe {
            plugin: plugin.to_owned(),
        };
        match self.loads(&request)? {
            Reply::Described(e) => Ok(e),
            other => Err(RunnerError::Failed(format!("unexpected reply {other:?}"))),
        }
    }

    /// Loads effect `effect` of `plugin` to render with.
    pub fn load(&mut self, plugin: &Path, effect: u32) -> Result<EffectInfo, RunnerError> {
        self.serves = serves(plugin, effect);
        let request = Request::Load {
            plugin: plugin.to_owned(),
            effect,
        };
        match self.loads(&request)? {
            Reply::Loaded(e) => Ok(e),
            other => Err(RunnerError::Failed(format!("unexpected reply {other:?}"))),
        }
    }

    /// What `instance`'s output covers for the whole input `frame`.
    pub fn bounds(
        &mut self,
        instance: u64,
        at: FrameTime,
        values: &[ParamValue],
        frame: Frame,
        comp: &CompList,
        context: &FrameContext,
    ) -> Result<PreRendered, RunnerError> {
        let question = Question {
            instance,
            at,
            values,
            frame,
            comp,
            context,
        };
        if let Some(said) = self.answers.to(&question) {
            return Ok(said);
        }
        let mut again = false;
        loop {
            let request = Request::Bounds {
                instance,
                at,
                values: values.to_vec(),
                frame,
                comp: self.list_told(comp),
                context: self.told(instance, context),
            };
            return match self.exchange_frame(&request)? {
                Reply::Bounds(said) => {
                    self.answers.keep(&question, &said);
                    Ok(said)
                }
                Reply::NeedsList if !again => {
                    self.tell_all_again();
                    again = true;
                    continue;
                }
                Reply::NeedsLayers(what) => Err(RunnerError::NeedsLayers(what)),
                other => Err(RunnerError::Failed(format!("unexpected reply {other:?}"))),
            };
        }
    }

    /// The frame memory, at least `len` bytes (made anew, and mapped by the
    /// runner on the next render, when it is smaller). BAE writes a frame's
    /// pixels into it as [`FrameLayout`] places them, then
    /// [`Self::render_in_place`].
    pub fn frame_memory(&mut self, len: usize) -> Result<FrameMemory, RunnerError> {
        let fits = self.frame_memory_fits(len);
        let len = len.next_multiple_of(REGION_ALIGN).max(REGION_ALIGN);
        if !fits {
            let shm = Shm::create(len)
                .map_err(|e| RunnerError::Failed(format!("cannot make frame memory: {e}")))?;
            self.shm = Some(shm);
            self.shm_id += 1;
            self.mapped = false;
        }
        let shm = self.shm.as_mut().unwrap();
        Ok(FrameMemory {
            ptr: shm.map.as_mut_ptr(),
            len: shm.map.len(),
            id: self.shm_id,
            #[cfg(windows)]
            mapping: shm.map.section(),
        })
    }

    /// Whether the frame memory there is stays for a frame of `len` bytes (0:
    /// any): it is large enough, and not many times that, left from a frame
    /// with many layers.
    pub fn frame_memory_fits(&self, len: usize) -> bool {
        self.shm.as_ref().is_some_and(|s| {
            let there = s.map.len();
            len == 0 || (there >= len && (there <= KEPT_FRAME_MEMORY || there / 4 <= len))
        })
    }

    /// Renders the frame in the frame memory ([`Self::frame_memory`], laid
    /// out as [`FrameLayout`] says) for `instance`: the output is there
    /// when this returns.
    #[allow(clippy::too_many_arguments)]
    pub fn render_in_place(
        &mut self,
        instance: u64,
        at: FrameTime,
        values: &[ParamValue],
        frame: Frame,
        others: &[OtherFrame],
        comp: &CompList,
        context: &FrameContext,
    ) -> Result<(), RunnerError> {
        let mut again = false;
        loop {
            let context = self.told(instance, context);
            let comp = self.list_told(comp);
            let shm = self
                .shm
                .as_ref()
                .ok_or_else(|| RunnerError::Failed("no frame memory to render in".into()))?;
            let request = Request::Render {
                instance,
                at,
                values: values.to_vec(),
                frame,
                others: others.to_vec(),
                shm: (!self.mapped).then(|| shm.spec()),
                comp,
                context,
            };
            let reply = self.exchange_frame(&request)?;
            // (All of these come from a runner that has the frame memory.)
            self.mapped |= matches!(
                reply,
                Reply::Rendered
                    | Reply::RenderedAsking(..)
                    | Reply::NeedsLayers(_)
                    | Reply::NeedsTimes
                    | Reply::NeedsSounds(_)
                    | Reply::NeedsList
            );
            return match reply {
                Reply::Rendered => Ok(()),
                Reply::RenderedAsking(times, unheard, moments) => {
                    (self.asked, self.unheard, self.moments) = (times, unheard, moments);
                    Ok(())
                }
                Reply::NeedsList if !again => {
                    self.tell_all_again();
                    again = true;
                    continue;
                }
                Reply::NeedsLayers(what) => Err(RunnerError::NeedsLayers(what)),
                Reply::NeedsTimes => Err(RunnerError::NeedsTimes),
                Reply::NeedsSounds(asks) => Err(RunnerError::NeedsSounds(asks)),
                other => Err(RunnerError::Failed(format!("unexpected reply {other:?}"))),
            };
        }
    }

    /// The times the last frame asked for values at, if it did not get one of them
    /// ([`Reply::RenderedAsking`]).
    pub fn take_asked(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.asked)
    }

    /// The comp times the last frame asked about and was not told of
    /// ([`Reply::RenderedAsking`]).
    pub fn take_moments(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.moments)
    }

    /// The sounds the last frame was sent and did not ask for
    /// ([`Reply::RenderedAsking`]).
    pub fn take_unheard(&mut self) -> Vec<SoundAsk> {
        std::mem::take(&mut self.unheard)
    }

    /// Renders `input` (`frame.input_len()` bytes) and `others` for
    /// `instance` through the frame memory; the output is in the returned
    /// slice until the next call.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        instance: u64,
        at: FrameTime,
        values: &[ParamValue],
        frame: Frame,
        input: &[u8],
        others: &[(OtherFrame, &[u8])],
        comp: &CompList,
        context: &FrameContext,
    ) -> Result<&[u8], RunnerError> {
        let meta: Vec<OtherFrame> = others.iter().map(|(o, _)| *o).collect();
        let layout = FrameLayout::new(&frame, &meta);
        self.frame_memory(layout.len)?;
        let map = &mut self.shm.as_mut().unwrap().map;
        map[layout.input.clone()].copy_from_slice(input);
        for ((_, pixels), r) in others.iter().zip(&layout.others) {
            map[r.clone()].copy_from_slice(pixels);
        }
        self.render_in_place(instance, at, values, frame, &meta, comp, context)?;
        Ok(&self.shm.as_ref().unwrap().map[layout.output])
    }

    /// Idle time for the plug-in's idle hooks; `script` runs the scripts
    /// they ask for, giving the result as text or the error, and the
    /// project's timestamp after it. The timestamp after the hooks.
    pub fn idle(
        &mut self,
        active_comp: Option<&CompInfo>,
        stamp: u64,
        script: &mut dyn FnMut(&str) -> ScriptOutcome,
    ) -> Result<u64, RunnerError> {
        self.idle_again = false;
        let mut stamp = stamp;
        let request = Request::Idle {
            active_comp: active_comp.cloned(),
            stamp,
        };
        let waits = crate::windows::Open::any;
        self.send(&request)?;
        let mut reply = self.receive_while(RENDER_TIMEOUT, waits)?;
        loop {
            match reply {
                Reply::Done => return Ok(stamp),
                Reply::IdleAgain => {
                    self.idle_again = true;
                    return Ok(stamp);
                }
                Reply::Script { source } => {
                    let result;
                    (result, stamp) = script(&source);
                    self.send(&Request::ScriptDone { result, stamp })?;
                    reply = self.receive_while(RENDER_TIMEOUT, waits)?;
                }
                other => {
                    return Err(RunnerError::Failed(format!("unexpected reply {other:?}")));
                }
            }
        }
    }

    /// Whether the plug-in asked for more in its last idle time.
    pub fn wants_idle_again(&self) -> bool {
        self.idle_again
    }

    /// `instance` is no longer used.
    pub fn forget(&mut self, instance: u64) -> Result<(), RunnerError> {
        self.kept.remove(&instance);
        self.exchange(&Request::Forget { instance }, LOAD_TIMEOUT)
            .map(drop)
    }
}

/// How long a runner that is let go has to set its plug-in down (sequence
/// and global setdowns, as AE does at quit) and exit.
const SETDOWN_TIMEOUT: Duration = Duration::from_secs(2);

impl Drop for Runner {
    fn drop(&mut self) {
        // The end of its input: the runner sets the plug-in down and exits.
        drop(self.stdin.take());
        if self.alive {
            let end = std::time::Instant::now() + SETDOWN_TIMEOUT;
            while std::time::Instant::now() < end {
                match self.child.try_wait() {
                    Ok(Some(_)) => return,
                    Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                    Err(_) => break,
                }
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod patience_tests {
    use super::*;

    /// A frame is always waited for 10 s; then as long as the runner works
    /// on it, up to 10 minutes; a runner that stopped working for 30 s is
    /// stopped; without its CPU time, after 2 minutes.
    #[test]
    fn a_frame_is_waited_for_while_the_runner_works_on_it() {
        let p = Patience::FRAME;
        let s = Duration::from_secs;
        // The old limit: a frame still being worked on is not cut short.
        assert_eq!(p.give_up(s(5), Some(s(5))), None);
        assert_eq!(p.give_up(s(11), Some(s(0))), None);
        assert_eq!(p.give_up(s(300), Some(s(1))), None);
        // Not working for 30 s.
        assert!(p.give_up(s(31), Some(s(29))).is_none());
        let why = p.give_up(s(45), Some(s(30))).unwrap();
        assert!(why.contains("stopped working"), "{why}");
        // Stuck, but never before 10 s.
        assert_eq!(p.give_up(s(9), Some(s(60))), None);
        // An endless loop: 10 minutes.
        assert!(
            p.give_up(s(600), Some(s(0)))
                .unwrap()
                .contains("still not done")
        );
        // Not watched: 2 minutes.
        assert_eq!(p.give_up(s(119), None), None);
        assert!(p.give_up(s(120), None).unwrap().contains("did not answer"));
    }
}

#[cfg(test)]
mod ending_tests {
    use super::*;

    /// A runner's crash report and what the plug-in did not get are
    /// warnings in BAE's log; the suites it got, debug; the rest, info.
    #[test]
    fn runner_lines_are_logged_by_what_they_say() {
        use tracing::Level;
        for (line, level) in [
            (
                "bae-aex-runner: crashed during SMART_RENDER: access violation",
                Level::WARN,
            ),
            (
                "bae-aex-runner: stack: Effect.aex+0x10 < bae-aex-runner.exe+0x20",
                Level::WARN,
            ),
            (
                "bae-aex-runner: suite not provided: PF Foo Suite v2",
                Level::WARN,
            ),
            (
                "bae-aex-runner: callback not provided: AEGP Item Suite #16",
                Level::WARN,
            ),
            (
                "bae-aex-runner: refused a call from the plug-in (host.rs:1, error 516)",
                Level::WARN,
            ),
            ("bae-aex-runner: suite AEGP Layer Suite v11", Level::DEBUG),
            ("bae-aex-runner: the plug-in reports: hello", Level::INFO),
            ("a plug-in's own printf", Level::INFO),
        ] {
            assert_eq!(runner_line_level(line), level, "{line}");
        }
    }

    /// A runner an exception or a signal ended says which; one that
    /// exited, its code.
    #[test]
    fn how_a_runner_ended_is_named() {
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            let ended = |code: u32| ending(std::process::ExitStatus::from_raw(code));
            assert_eq!(ended(0xC000_0005), "access violation, 0xC0000005");
            assert_eq!(ended(0xC000_0374), "heap corruption, 0xC0000374");
            assert_eq!(ended(0xC000_1234), "exception 0xC0001234");
            assert_eq!(ended(1), "exit code 1");
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            // Wait statuses: the signal in the low bits, the exit code above.
            let ended = |raw: i32| ending(std::process::ExitStatus::from_raw(raw));
            assert_eq!(ended(11), "SIGSEGV");
            assert_eq!(ended(6), "SIGABRT");
            assert_eq!(ended(3 << 8), "exit code 3");
        }
        assert_eq!(exception_name(0xE06D_7363), Some("C++ exception"));
        assert_eq!(exception_name(0), None);
    }
}

/// A layer about which nothing is said.
#[cfg(test)]
pub(crate) fn layer_of(id: u32) -> CompLayer {
    CompLayer {
        id,
        start: 0.0,
        in_point: 0.0,
        out_point: 1.0,
        stretch: 1.0,
        adjustment: false,
        three_d: false,
        kind: LayerKind::Av,
        to_world: None,
        effects: Vec::new(),
        streams: Vec::new(),
        facts: None,
        tree: None,
        text_outlines: Vec::new(),
        nested: None,
        keys: None,
        definitions: Vec::new(),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// What a frame's sound costs on its way: a fifth of a second. `cargo test
    /// -p bae-aex-host --lib sound_cost -- --ignored --nocapture`, optimized.
    #[test]
    #[ignore = "a measurement"]
    fn sound_cost() {
        let ask = SoundAsk {
            param: 1,
            start: 0,
            duration: 5,
            scale: 25,
            rate: 44_100,
        };
        let sound = Sound {
            ask,
            samples: ask.samples(),
            pcm: Pcm((0..8820 * 2).map(|i| (i as f32 * 0.01).sin()).collect()),
        };
        let began = std::time::Instant::now();
        for _ in 0..100 {
            let bytes = serde_json::to_vec(&sound).unwrap();
            let read: Sound = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(read.samples, 8820);
        }
        println!("{:.3} ms", began.elapsed().as_secs_f64() * 10.0);
    }

    /// Every region of a frame's memory has room after it, as AE's worlds
    /// have: also one exactly as long as the alignment (64 × 64, 8 bits).
    #[test]
    fn frame_regions_have_room_after_them() {
        let frame = Frame {
            width: 64,
            height: 64,
            origin: [0; 2],
            depth: Depth::Eight,
            scale: 1.0,
            output: Rect {
                left: 0,
                top: 0,
                right: 64,
                bottom: 64,
            },
            asked: None,
            layer: layer(),
            linear: false,
        };
        let layout = FrameLayout::new(&frame, &[]);
        assert_eq!(layout.input, 0..16384);
        assert!(layout.output.start >= layout.input.end + WORLD_SLACK);
        assert_eq!(layout.output.start % REGION_ALIGN, 0);
        assert!(layout.len >= layout.output.end + WORLD_SLACK);
    }

    /// A crash in CUDA's driver is not the plug-in's: its next runners have no CUDA,
    /// those of others keep it.
    #[test]
    fn after_a_crash_in_cuda_a_plug_in_does_without() {
        let (glow, blur) = (Path::new("Glow.aex"), Path::new("Blur.aex"));
        let end = |name: &str, at: &str, plugin: &Path| {
            let body = format!(
                "head -c 1 >/dev/null; echo \"cuda '$CUDA_VISIBLE_DEVICES'\" >&2; echo \
                 'bae-aex-runner: crashed during PARAMS_SETUP: access violation (0xC0000005) \
                 writing 0x293c at {at}+0x46' >&2; [ \"$CUDA_VISIBLE_DEVICES\" = -1 ] && exit 7; exit 5"
            );
            let program = script_at(name, &body);
            let mut runner = Runner::start_for(&program, plugin).unwrap();
            runner.describe(plugin).unwrap_err().to_string()
        };
        let own = |code: i32| format!("the plug-in crashed (exit code {code})");
        assert_eq!(end("other", "Glow.aex", glow), own(5));
        let cuda = RunnerError::CudaCrashed.to_string();
        assert_eq!(end("cuda", "nvcuda64.dll", glow), cuda);
        // Without it now, and what crashes then is the plug-in's.
        assert_eq!(end("again", "nvcuda64.dll", glow), own(7));
        assert_eq!(end("blur", "Blur.aex", blur), own(5));
    }

    /// A runner that writes much more than a pipe holds to its error output
    /// is not held up by it: the output is read as it comes.
    #[test]
    fn a_runner_s_error_output_is_read_as_it_comes() {
        let mut chatty = script(
            "chatty",
            "head -c 1 >/dev/null; yes 'bae-aex-runner: suite AEGP Layer Suite v11' | head -n 50000 >&2; exit 3",
        );
        let asked = std::time::Instant::now();
        let e = chatty.describe(Path::new("x.plugin")).unwrap_err();
        assert!(
            matches!(&e, RunnerError::Crashed(m) if m == "the plug-in crashed (exit code 3)"),
            "{e:?}"
        );
        assert!(
            asked.elapsed() < Duration::from_secs(20),
            "{:?}",
            asked.elapsed()
        );
    }

    /// A runner that does not answer is stopped as a hang; one that ends by
    /// itself is a crash.
    #[test]
    fn a_hang_is_told_from_a_crash() {
        let mut blind = script("blind-hang", "exec sleep 30");
        blind.set_patience(quick());
        let e = blind.receive_frame().unwrap_err();
        assert!(e.timed_out(), "{e:?}");
        let mut killed = script("killed-hang", "head -c 1 >/dev/null; kill -KILL $$");
        let e = killed.describe(Path::new("x.plugin")).unwrap_err();
        assert!(!e.timed_out(), "{e:?}");
        let p = Patience::FRAME;
        for why in [
            p.give_up(Duration::from_secs(45), Some(Duration::from_secs(30))),
            p.give_up(Duration::from_secs(600), Some(Duration::ZERO)),
            p.give_up(Duration::from_secs(120), None),
        ] {
            assert!(RunnerError::Crashed(why.unwrap()).timed_out());
        }
    }

    /// A question no window belongs to is not waited for without end; with a
    /// click a window may open, which the user closes when they like.
    #[test]
    fn a_plugin_that_hangs_on_a_quiet_question_is_stopped() {
        use crate::ui::{Modifiers, UiEvent};
        let ask = |action| {
            let at = FrameTime {
                time: 0,
                step: 1,
                scale: 30,
            };
            let dialog = Dialog {
                action,
                instance: 1,
                owner: 0,
                at,
                layer: layer(),
                values: Vec::new(),
                controls: ParamControls::new(),
                comp: Vec::new(),
                context: FrameContext::default(),
            };
            let mut slow = script("quiet-hang", "sleep 1; exit 3");
            slow.answer_within = Duration::from_millis(200);
            let done = slow.dialog(
                "x.plugin".into(),
                0,
                dialog,
                |_, _| None,
                &mut |_, _| None,
                &mut |_| (Err("no scripts".into()), 0),
            );
            assert!(!slow.alive());
            done.unwrap_err()
        };
        let event = |kind| {
            DialogAction::Event(UiEvent {
                param: 1,
                panel: 1,
                over: None,
                kind,
                frame: [0; 4],
                scale: 1.0,
                interface: crate::ui::Interface::DARK,
                point: [0; 2],
                clicks: 1,
                modifiers: Modifiers::default(),
            })
        };
        for action in [
            DialogAction::Update,
            event(UiEventKind::Draw),
            event(UiEventKind::Hover),
        ] {
            assert!(ask(action).timed_out(), "{action:?}");
        }
        for action in [DialogAction::Options, event(UiEventKind::Click)] {
            assert!(!ask(action).timed_out(), "{action:?}");
        }
    }

    /// A plug-in that stops when it gets back what it keeps in the project does
    /// so once: the next runner starts it without that, in a frame and in a
    /// question, and the project keeps it.
    #[test]
    fn what_stops_a_plugin_is_left_out_the_next_time() {
        // Ends when a request brings the data, answers any other.
        let start = |name: &str| {
            let body = r#"while true; do
len=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' '); [ "$len" ] || exit
case "$(dd bs=1 count=$len 2>/dev/null)" in *'"data":"'*) kill -SEGV $$ ;; esac
printf '\x11\0\0\0{"Failed":"fine"}'
done"#;
            let mut runner = script(name, body);
            let loaded = runner.load(Path::new("spoilt.plugin"), 0);
            assert!(matches!(loaded, Err(RunnerError::Failed(_))), "{loaded:?}");
            runner
        };
        let at = FrameTime {
            time: 0,
            step: 1,
            scale: 30,
        };
        let frame = Frame {
            width: 8,
            height: 8,
            origin: [0; 2],
            depth: Depth::Eight,
            scale: 1.0,
            output: Rect::default(),
            asked: None,
            layer: layer(),
            linear: false,
        };
        let bounds = |runner: &mut Runner, kept: &[u8]| {
            let context = FrameContext {
                kept: Kept::new(kept.to_vec()),
                ..FrameContext::default()
            };
            runner
                .bounds(1, at, &[], frame, &CompList::default(), &context)
                .unwrap_err()
        };
        let mut first = start("spoilt");
        assert!(matches!(
            bounds(&mut first, b"old"),
            RunnerError::Crashed(_)
        ));
        let mut second = start("spoilt");
        for _ in 0..2 {
            assert!(matches!(
                bounds(&mut second, b"old"),
                RunnerError::Failed(_)
            ));
        }
        // Other data is still tried.
        assert!(matches!(
            bounds(&mut second, b"new"),
            RunnerError::Crashed(_)
        ));
    }

    /// A runner that is killed while it works on a call says how it ended.
    #[test]
    fn a_crash_says_how_the_runner_ended() {
        // It reads the call first, so the call is sent before it ends.
        let mut killed = script("killed", "head -c 1 >/dev/null; kill -KILL $$");
        let e = killed.describe(Path::new("x.plugin")).unwrap_err();
        assert!(
            matches!(&e, RunnerError::Crashed(m) if m == "the plug-in crashed (SIGKILL)"),
            "{e:?}"
        );
        let mut exits = script("exits", "head -c 1 >/dev/null; exit 3");
        let e = exits.describe(Path::new("x.plugin")).unwrap_err();
        assert!(
            matches!(&e, RunnerError::Crashed(m) if m == "the plug-in crashed (exit code 3)"),
            "{e:?}"
        );
    }

    fn layer() -> LayerInfo {
        LayerInfo {
            start: 0.0,
            in_point: 0.0,
            out_point: 1.0,
            stretch: 1.0,
            draft: false,
            pixel_aspect: 1.0,
            duration: 1.0,
            adjustment: false,
            three_d: false,
            solid: false,
            bounds: [0.0, 0.0, 8.0, 8.0],
            comp_background: [0.0; 3],
            to_world: None,
            kind: LayerKind::Av,
            id: 1,
        }
    }

    /// A runner that is a Bash script with `body`.
    fn script(name: &str, body: &str) -> Runner {
        Runner::start(&script_at(name, body)).unwrap()
    }

    fn script_at(name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("bae-aex-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// [`Patience::FRAME`] in tenths of seconds.
    fn quick() -> Patience {
        let ms = Duration::from_millis;
        Patience {
            min: ms(300),
            stall: ms(600),
            idle_cpu: 0.01,
            limit: ms(5000),
            unwatched: ms(1500),
            every: ms(100),
        }
    }

    fn watched(mut runner: Runner) -> Runner {
        runner.watch_cpu(bae_platform::process::cpu_time);
        runner.set_patience(quick());
        runner
    }

    /// A slow frame the runner keeps working on gets its answer, past the
    /// time a stuck one is stopped after.
    #[test]
    fn a_slow_frame_is_not_cut_short() {
        let mut slow = watched(script(
            "slow",
            "while [ $SECONDS -lt 2 ]; do :; done\nprintf '\\012\\000\\000\\000\"Rendered\"'\nexec sleep 30",
        ));
        let asked = std::time::Instant::now();
        let reply = slow.receive_frame();
        assert!(matches!(reply, Ok(Reply::Rendered)), "{reply:?}");
        assert!(asked.elapsed() >= Duration::from_millis(1000));
        assert!(slow.alive());
    }

    /// A preview's frame nobody wants any more is given up once `min` has
    /// passed, never before, however the runner works on it; the runner is
    /// stopped. One still wanted is waited for.
    #[test]
    fn a_frame_nobody_wants_is_given_up_after_the_first_seconds() {
        let mut busy = watched(script("unwanted", "while :; do :; done"));
        let wanted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let w = wanted.clone();
        busy.set_wanted(Some(std::sync::Arc::new(move || {
            w.load(std::sync::atomic::Ordering::Relaxed)
        })));
        let asked = std::time::Instant::now();
        let flip = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            wanted.store(false, std::sync::atomic::Ordering::Relaxed);
        });
        let e = busy.receive_frame().unwrap_err();
        flip.join().unwrap();
        let took = asked.elapsed();
        assert!(matches!(e, RunnerError::Abandoned), "{e:?}");
        assert!(
            took >= Duration::from_millis(300) && took < Duration::from_millis(1500),
            "{took:?}"
        );
        assert!(!busy.alive());
    }

    /// A runner that waits (no CPU use) is stopped once `stall` passed; one
    /// in an endless loop at `limit`; one whose CPU time is not watched at
    /// `unwatched`.
    #[test]
    fn a_stuck_runner_is_stopped() {
        let mut idle = watched(script("idle", "exec sleep 30"));
        let asked = std::time::Instant::now();
        let e = idle.receive_frame().unwrap_err();
        let took = asked.elapsed();
        assert!(
            matches!(&e, RunnerError::Crashed(m) if m.contains("stopped working")),
            "{e:?}"
        );
        assert!(
            took >= Duration::from_millis(600) && took < Duration::from_millis(3000),
            "{took:?}"
        );
        assert!(!idle.alive());

        let mut busy = watched(script("busy", "while :; do :; done"));
        let asked = std::time::Instant::now();
        let e = busy.receive_frame().unwrap_err();
        assert!(
            matches!(&e, RunnerError::Crashed(m) if m.contains("still not done")),
            "{e:?}"
        );
        assert!(asked.elapsed() >= Duration::from_millis(4500));

        let mut blind = script("blind", "exec sleep 30");
        blind.set_patience(quick());
        let asked = std::time::Instant::now();
        let e = blind.receive_frame().unwrap_err();
        assert!(
            matches!(&e, RunnerError::Crashed(m) if m.contains("did not answer")),
            "{e:?}"
        );
        let took = asked.elapsed();
        assert!(
            took >= Duration::from_millis(1500) && took < Duration::from_millis(3000),
            "{took:?}"
        );
    }

    /// A runner that exits at once is a crash: the call fails, the runner is
    /// stopped and later calls fail without waiting.
    #[test]
    fn a_runner_that_exits_is_a_crash() {
        let mut runner = Runner::start(Path::new("/usr/bin/true")).unwrap();
        assert!(matches!(
            runner.describe(Path::new("x.plugin")),
            Err(RunnerError::Crashed(_))
        ));
        assert!(!runner.alive());
        assert!(matches!(
            runner.load(Path::new("x.plugin"), 0),
            Err(RunnerError::Crashed(_))
        ));
    }
}

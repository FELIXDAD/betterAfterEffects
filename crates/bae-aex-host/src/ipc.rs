//! Talking to `bae-aex-runner`, the process AE plug-ins run in (spec §2.4).
//!
//! * Control: length-prefixed JSON over the runner's stdin/stdout
//!   ([`bae_ipc`]), one request in flight.
//! * Frames: input and output pixels in shared memory the runner maps
//!   (grown on demand, reused); the input first, the output right after it.
//! * Crashes and hangs: the runner's end of the channel closing, or no reply
//!   in time, fails the call and stops the runner.

use std::io;
#[cfg(unix)]
use std::os::unix::net::UnixStream as RunnerInput;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::ChildStdin as RunnerInput;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use bae_ipc::shm::{Shm, ShmSpec};
use bae_ipc::{read_message, write_message};
use serde::{Deserialize, Serialize};

use crate::caps::EffectCaps;
use crate::params::{ParamDescriptor, ParamValue};

/// How long loading (global and parameter setup) may take.
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a frame may take.
pub const RENDER_TIMEOUT: Duration = Duration::from_secs(10);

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
}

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
    /// An adjustment layer.
    pub adjustment: bool,
    /// A 3D layer.
    pub three_d: bool,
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
    /// Bytes of its pixels at `depth`.
    pub fn len(&self, depth: Depth) -> usize {
        self.width as usize * self.height as usize * depth.pixel_bytes()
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

/// A comp as AEGP's comp queries see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// The render's resolution as AE's downsample factor (1 full, 2 half).
    pub downsample: u32,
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
    #[serde(default)]
    pub tree: Option<StreamNode>,
    /// A text layer's character contours in its pixels (AE's text
    /// outlines; mode, opacity and feathers unused), sent with the tree.
    #[serde(default)]
    pub text_outlines: Vec<MaskPath>,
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
}

/// A layer stream's value (AEGP_LayerStream `which`), its components in
/// AE's units (colours alpha first), and whether it is animated.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerStream {
    /// The AEGP_LayerStream.
    pub which: i32,
    /// Its components (one to four).
    pub value: [f64; 4],
    /// Keyframed or driven by an expression.
    pub animated: bool,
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
    /// The other times of its own layer the plug-in asks for.
    pub times: Vec<LayerTime>,
    /// What of its input (its layer at the frame's time) the plug-in checks
    /// out for the asked output; `None` when it checks none out.
    #[serde(default)]
    pub input: Option<Rect>,
    /// The layer renders it asks for (AEGP_RenderAndCheckoutLayerFrame).
    #[serde(default)]
    pub renders: Vec<LayerRender>,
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
    /// Where the effect's layer is in its comp.
    pub layer: LayerInfo,
    /// The working colour space is linear (else gamma-encoded).
    pub linear: bool,
}

impl Frame {
    /// Bytes of input pixels.
    pub fn input_len(&self) -> usize {
        self.width as usize * self.height as usize * self.depth.pixel_bytes()
    }

    /// Bytes of output pixels.
    pub fn output_len(&self) -> usize {
        self.output.width() as usize * self.output.height() as usize * self.depth.pixel_bytes()
    }
}

/// Where each region of the frame memory starts: a multiple of this, the
/// largest page size BAE runs on (Apple silicon), so the GPU can bind a
/// region (and wrap it as a buffer of its own).
pub const REGION_ALIGN: usize = 16384;

/// Where a frame's pixels are in the frame memory: the input, the other
/// frames in their order, the output; each region aligned.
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
            at = (start + len).next_multiple_of(REGION_ALIGN);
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
    /// The plug-in asked for idle time (AEGP_RegisterIdleHook).
    #[serde(default)]
    pub idle: bool,
}

/// What a script a plug-in ran gave: its result as text or its error, and
/// the project's timestamp after it.
pub type ScriptOutcome = (Result<String, String>, u64);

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
        comp: Vec<CompLayer>,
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
        comp: Vec<CompLayer>,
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
    /// The output is in the shared memory.
    Rendered,
    /// [`Request::Bounds`].
    Bounds(PreRendered),
    /// Done.
    Done,
    /// The plug-in or the runner failed.
    Failed(String),
    /// The plug-in walked a layer's properties BAE did not send (no
    /// [`CompLayer::tree`]): render again with them.
    NeedsLayerTrees,
    /// While a command runs: run this ExtendScript (AEGP_ExecuteScript) and
    /// answer [`Request::ScriptDone`].
    Script {
        /// The script.
        source: String,
    },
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
    /// The plug-in walked layers' properties BAE did not send
    /// ([`Reply::NeedsLayerTrees`]).
    NeedsLayerTrees,
}

impl std::fmt::Display for RunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunnerError::Start(m) => write!(f, "cannot start the plug-in runner: {m}"),
            RunnerError::Crashed(m) | RunnerError::Failed(m) => write!(f, "{m}"),
            RunnerError::NeedsLayerTrees => {
                write!(f, "the plug-in walks layers' properties BAE did not send")
            }
        }
    }
}

impl std::error::Error for RunnerError {}

/// A running `bae-aex-runner`.
pub struct Runner {
    child: Child,
    /// Open until the runner is let go.
    stdin: Option<RunnerInput>,
    replies: Receiver<io::Result<Vec<u8>>>,
    shm: Option<Shm>,
    /// Counts the frame memories made.
    shm_id: u64,
    /// The runner mapped the current `shm`.
    mapped: bool,
    alive: bool,
}

impl Runner {
    /// Starts `program` (the runner executable).
    pub fn start(program: &Path) -> Result<Runner, RunnerError> {
        let mut cmd = Command::new(program);
        cmd.stdout(Stdio::piped()).stderr(Stdio::inherit());
        #[cfg(unix)]
        let stdin = {
            use std::os::fd::OwnedFd;
            let (host, child) =
                RunnerInput::pair().map_err(|e| RunnerError::Start(e.to_string()))?;
            cmd.stdin(Stdio::from(OwnedFd::from(child)));
            host
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.stdin(Stdio::piped()).creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| RunnerError::Start(format!("{}: {e}", program.display())))?;
        #[cfg(windows)]
        let stdin = child.stdin.take().expect("piped stdin");
        let mut stdout = child.stdout.take().expect("piped stdout");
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
        })
    }

    /// Whether the runner is still serving (it is stopped after a crash or
    /// a hang).
    pub fn alive(&self) -> bool {
        self.alive
    }

    fn stop(&mut self, why: String) -> RunnerError {
        self.alive = false;
        let _ = self.child.kill();
        let _ = self.child.wait();
        RunnerError::Crashed(why)
    }

    fn exchange(&mut self, request: &Request, timeout: Duration) -> Result<Reply, RunnerError> {
        if !self.alive {
            return Err(RunnerError::Crashed(
                "the plug-in runner has stopped".into(),
            ));
        }
        let stdin = self.stdin.as_mut().expect("open until dropped");
        if let Err(e) = write_message(stdin, request) {
            return Err(self.stop(format!("the plug-in runner is gone: {e}")));
        }
        #[cfg(unix)]
        if let (Request::Render { shm: Some(_), .. }, Some(shm)) = (request, &self.shm)
            && let Err(e) = shm.send_fd(self.stdin.as_ref().expect("open until dropped"))
        {
            return Err(self.stop(format!("cannot share the frame memory: {e}")));
        }
        self.receive(timeout)
    }

    /// The runner's next message.
    fn receive(&mut self, timeout: Duration) -> Result<Reply, RunnerError> {
        let reply = match self.replies.recv_timeout(timeout) {
            Ok(Ok(bytes)) => serde_json::from_slice::<Reply>(&bytes)
                .map_err(|e| self.stop(format!("bad reply from the plug-in runner: {e}")))?,
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                return Err(self.stop("the plug-in crashed".into()));
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err(self.stop(format!(
                    "the plug-in did not answer within {} s and was stopped",
                    timeout.as_secs()
                )));
            }
        };
        match reply {
            Reply::Failed(m) => Err(RunnerError::Failed(m)),
            r => Ok(r),
        }
    }

    /// Every effect of a plug-in file.
    pub fn describe(
        &mut self,
        plugin: &Path,
    ) -> Result<Vec<Result<EffectInfo, String>>, RunnerError> {
        let request = Request::Describe {
            plugin: plugin.to_owned(),
        };
        match self.exchange(&request, LOAD_TIMEOUT)? {
            Reply::Described(e) => Ok(e),
            other => Err(RunnerError::Failed(format!("unexpected reply {other:?}"))),
        }
    }

    /// Loads effect `effect` of `plugin` to render with.
    pub fn load(&mut self, plugin: &Path, effect: u32) -> Result<EffectInfo, RunnerError> {
        let request = Request::Load {
            plugin: plugin.to_owned(),
            effect,
        };
        match self.exchange(&request, LOAD_TIMEOUT)? {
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
        comp: &[CompLayer],
        context: &FrameContext,
    ) -> Result<PreRendered, RunnerError> {
        let request = Request::Bounds {
            instance,
            at,
            values: values.to_vec(),
            frame,
            comp: comp.to_vec(),
            context: context.clone(),
        };
        match self.exchange(&request, RENDER_TIMEOUT)? {
            Reply::Bounds(p) => Ok(p),
            Reply::NeedsLayerTrees => Err(RunnerError::NeedsLayerTrees),
            other => Err(RunnerError::Failed(format!("unexpected reply {other:?}"))),
        }
    }

    /// The frame memory, at least `len` bytes (made anew, and mapped by the
    /// runner on the next render, when it is smaller). BAE writes a frame's
    /// pixels into it as [`FrameLayout`] places them, then
    /// [`Self::render_in_place`].
    pub fn frame_memory(&mut self, len: usize) -> Result<FrameMemory, RunnerError> {
        let len = len.next_multiple_of(REGION_ALIGN).max(REGION_ALIGN);
        if self.shm.as_ref().is_none_or(|s| s.map.len() < len) {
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

    /// Bytes of the frame memory there is now (0 before the first frame).
    pub fn frame_memory_len(&self) -> usize {
        self.shm.as_ref().map_or(0, |s| s.map.len())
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
        comp: &[CompLayer],
        context: &FrameContext,
    ) -> Result<(), RunnerError> {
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
            comp: comp.to_vec(),
            context: context.clone(),
        };
        match self.exchange(&request, RENDER_TIMEOUT)? {
            Reply::Rendered => {
                self.mapped = true;
                Ok(())
            }
            Reply::NeedsLayerTrees => {
                self.mapped = true;
                Err(RunnerError::NeedsLayerTrees)
            }
            other => Err(RunnerError::Failed(format!("unexpected reply {other:?}"))),
        }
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
        comp: &[CompLayer],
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
        let mut stamp = stamp;
        let request = Request::Idle {
            active_comp: active_comp.cloned(),
            stamp,
        };
        let mut reply = self.exchange(&request, RENDER_TIMEOUT)?;
        loop {
            match reply {
                Reply::Done => return Ok(stamp),
                Reply::Script { source } => {
                    let result;
                    (result, stamp) = script(&source);
                    reply =
                        self.exchange(&Request::ScriptDone { result, stamp }, RENDER_TIMEOUT)?;
                }
                other => {
                    return Err(RunnerError::Failed(format!("unexpected reply {other:?}")));
                }
            }
        }
    }

    /// `instance` is no longer used.
    pub fn forget(&mut self, instance: u64) -> Result<(), RunnerError> {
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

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

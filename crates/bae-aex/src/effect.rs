//! An AE effect as a BAE render effect (spec §2.6): the GPU writes each
//! frame as AE pixels straight into the runner's frame memory, the plug-in
//! renders it in its runner process, and the GPU reads the output from there.
//!
//! A plug-in that crashes or hangs takes only its runner down: the frame
//! passes its input through, the user is told, and the runner starts again
//! on the next frame. Three crashes within a minute disable the effect for
//! the session, as AE does.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_aex_host::caps::EffectCaps;
use bae_aex_host::ipc::{
    Animation, CompInfo, CompLayer, DefaultCamera, Depth, Frame, FrameContext, FrameLayout,
    FrameMemory, FrameTime, IDENTITY, Kept, LayerDetail, LayerInfo, LayerKind, LayerRender,
    LayerTime, MaskPath, NestedComp, OtherFrame, ParamCurve, ParamKey, ParamKeys, PreRendered,
    Rect, Runner, RunnerError, Sound, SoundAsk,
};
use bae_aex_host::layers::CompList;
use bae_aex_host::params::{ParamDescriptor, ParamKind, ParamValue};
use bae_aex_host::turns::Turns;
use bae_gpu::wgpu;
use bae_model::{EffectDef, PrimPath, Time, Value};
use bae_platform::memory::Swing;
use bae_plugin::{Notice, NoticeKind, Notices};
use bae_render::effect::MaskSelect;
use bae_render::effect::{EffectScene, LayerDependency, LayerStage, SceneLayer};
use bae_render::source::texels_for;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};
use parking_lot::Mutex;

use crate::gpu_frame::{FrameBuffers, FramePasses};
use crate::learned::{AtOnce, Found};
use crate::several::{CHEAP, Dearer, Of, Span, TRIAL, place, size_of};

pub mod dialog;
pub mod drawn;
mod excess;
mod idle;
mod moments;
pub mod scripts;

pub use idle::idle;

/// How much memory the plug-in took that a failed effect's `message` says was stopped for
/// that, its layer drawn without it.
pub fn memory_taken(message: &str) -> Option<&str> {
    RunnerError::memory_taken(message).filter(|_| !message.ends_with(OWN_INSTEAD))
}

/// The end of the message of a plug-in that failed where BAE has an effect of its own.
const OWN_INSTEAD: &str = "BAE's own is there instead";

/// Crashes within [`CRASH_WINDOW`] that disable the effect.
const MAX_CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(60);

/// Logs a plug-in frame's timing (`bae_aex::timing` at debug level, e.g.
/// `--log bae_aex::timing=debug`): where a frame's time goes.
macro_rules! timing {
    ($($arg:tt)*) => {
        tracing::debug!(target: "bae_aex::timing", $($arg)*)
    };
}

/// One effect of a plug-in file and the runner that serves it.
pub struct Plugin {
    /// The plug-in file.
    pub path: PathBuf,
    /// Which of its effects.
    pub effect: u32,
    /// Its display name (notices).
    pub name: String,
    runner_exe: PathBuf,
    notices: Notices,
    state: Mutex<State>,
    ahead: Mutex<Ahead>,
    /// The plug-in asks for layers' names, switches and sources (AE's Layer
    /// suite), or walks their properties (the Dynamic Stream suite): learned
    /// the first time it asked for what BAE did not send, kept for the next
    /// sessions. The others' frames do not carry them.
    asks_layers: std::sync::atomic::AtomicBool,
    walks_layers: std::sync::atomic::AtomicBool,
    asks_keys: std::sync::atomic::AtomicBool,
    /// It asks for all of its layer, whatever masks leave of it ([`PreRendered::whole`]);
    /// learned likewise.
    asks_whole: std::sync::atomic::AtomicBool,
    /// It said what it covers without something it asked for: where the frame has room for
    /// it is not known, and it is planned again.
    misplaced: std::sync::atomic::AtomicBool,
    /// It calls the other effects on its layer (AEGP_EffectCallGeneric), as the others.
    calls_effects: std::sync::atomic::AtomicBool,
    match_name: String,
    learned: Arc<crate::learned::Learned>,
    /// Its runner waits in [`WARM_UP_QUEUE`] or warms up ([`Plugin::prepare`]).
    queued: std::sync::atomic::AtomicBool,
    /// The most memory its own runner held, and what it held after the last call.
    holds: std::sync::atomic::AtomicU64,
    rests: Arc<std::sync::atomic::AtomicU64>,
    /// That runner's process (0: none yet).
    pid: std::sync::atomic::AtomicU32,
    /// The most any runner of its held.
    peak: Arc<std::sync::atomic::AtomicU64>,
    /// The most a runner of its held in a frame, with the frame's pixels, which
    /// BAE holds for it (0: none has rendered one).
    weighs: std::sync::atomic::AtomicU64,
    /// The plug-in file and graphics card, with which goes what is found out about
    /// several runners.
    with: std::sync::OnceLock<String>,
    /// How many times [`CHEAP`] its frames took, all together.
    took: std::sync::atomic::AtomicU32,
    dearer: Mutex<Dearer>,
    /// It was seen writing into its input without saying so: its input is
    /// written into the frame memory every frame ([`crate::input_reuse`]).
    writes_input: std::sync::atomic::AtomicBool,
    /// What it took too much memory for: it does not draw that again.
    excess: excess::Known,
    idles: idle::Idles,
}

/// A runner's frame memory as a GPU buffer, and which memory it is.
type MemoryBuffer = Option<(u64, FrameBuffers)>;

#[derive(Default)]
struct State {
    runner: Option<Runner>,
    /// The runner's frame memory on the GPU (it goes with the runner).
    memory: MemoryBuffer,
    crashes: Vec<Instant>,
    disabled: bool,
    /// The runner's plug-in asked for idle time (AEGP idle hooks).
    idle: bool,
    /// The active comp and project stamp its idle hooks last saw.
    idled: Option<idle::Seen>,
    /// How many times in a row they did not come to an end.
    idle_failures: u8,
    /// When the runner last rendered or answered (it is stopped after
    /// [`OWN_IDLE`] without).
    used: Option<Instant>,
    /// How long after the ones before them the last frames came.
    gaps: [Duration; 8],
    /// When a frame that failed was last asked for again ([`ONCE_MORE`]).
    once_more: Option<Instant>,
    /// It did not start for want of the graphics card's memory: not before then.
    not_before: Option<Instant>,
    /// The input its runner's frame memory holds ([`crate::input_reuse`]).
    last_input: crate::input_reuse::LastInput,
}

impl State {
    fn note_use(&mut self, now: Instant) {
        let gap = self.used.map(|t| now.saturating_duration_since(t));
        // (Less is another call for the same frame; after more, a start is no matter.)
        let frame = Duration::from_millis(50)..Duration::from_secs(60);
        if let Some(gap) = gap.filter(|gap| frame.contains(gap)) {
            self.gaps.rotate_right(1);
            self.gaps[0] = gap;
        }
        self.used = Some(now);
    }

    /// Whether it is called over and over (a frame has several calls, playback a frame
    /// after another) and not later than usual: it would only have to start again.
    fn in_use(&self, now: Instant) -> bool {
        let usual = self.gaps.iter().max().copied().unwrap_or_default();
        self.used
            .is_some_and(|t| now.saturating_duration_since(t) < 2 * usual)
    }
}

/// Why a plug-in did not start that starts when there is room again.
const FULL_CARD: &str = "the graphics card has no memory left for the plug-in";

/// Why a frame failed that is to be planned again: its plug-in stopped or failed,
/// and there is more room for it now ([`make_room`]).
const ONCE_MORE: &str = "the plug-in renders the frame once more, with more memory";

/// The plug-ins of the registered effects (for idle time).
static PLUGINS: Mutex<Vec<std::sync::Weak<AexEffect>>> = Mutex::new(Vec::new());

/// Frames of an MFR-safe plug-in rendered ahead of their time (export, RAM
/// preview), each in a runner of its own while BAE goes on.
#[derive(Default)]
struct Ahead {
    /// Runners free to take a frame, with when each became free (it is
    /// stopped after [`AHEAD_IDLE`]).
    idle: Vec<((Runner, MemoryBuffer), Instant)>,
    /// Runners there is no memory for any more, with since when: they take no
    /// frame, and stop once the GPU has read their last one.
    leaving: Vec<((Runner, MemoryBuffer), Instant)>,
    /// Runners started, idle, rendering or leaving.
    runners: usize,
    /// What they and the ones starting hold of [`AHEAD_SLOTS`].
    charged: u64,
    /// Runners being started (and warmed up) in the background.
    starting: usize,
    /// Frames being rendered or rendered.
    frames: Vec<AheadFrame>,
    /// Frames rendered ahead that were used, and that were not.
    used: u64,
    discarded: u64,
    /// A frame rendered ahead failed (the plug-in asked for something only
    /// a frame's own time gives), or a runner to render ahead in could not
    /// start: the plug-in renders no more ahead.
    off: bool,
}

/// A frame rendered ahead: which, how, and its rendering.
struct AheadFrame {
    effect: PrimPath,
    /// Comp time.
    time: Time,
    values: Vec<ParamValue>,
    /// The [`Kept::id`] it was rendered with.
    kept: u64,
    /// The layer's masks it was rendered with.
    masks: Vec<MaskPath>,
    /// The state of the project whose layers and camera the plug-in was told of.
    document: Option<u64>,
    frame: Frame,
    /// What it covers, in layer pixels at the render scale.
    output: IRect,
    /// Where its output is in its runner's frame memory.
    at: u64,
    job: std::thread::JoinHandle<Rendered>,
    /// When it was started: one never asked for holds its runner until it
    /// is stopped with the idle ones ([`Plugin::reclaim`]).
    started: Instant,
}

/// A frame rendered ahead, done: the runner back (`None`: it died), its
/// output still in the runner's frame memory until the frame is taken.
/// The times it asked for values at, if it did not get one ([`Runner::take_asked`]).
/// And when it was rendered.
/// (What it asked for at other times: values, and the comp.)
type Rendered = (
    Option<(Runner, MemoryBuffer)>,
    Result<[Vec<f64>; 2], String>,
    Option<Span>,
);

/// Times at which a frame gets the values of parameters with expressions: a
/// simulation's steps up to it.
const MOST_VALUE_TIMES: usize = 4096;
/// How often a frame is planned again with the values its plug-in asked for
/// ([`AexEffect::again_with_values`]): one that asks elsewhere every time stays without.
const MOST_VALUE_ROUNDS: u32 = 2;

/// Bytes of a frame's pixels that are never too many ([`too_large`]).
const ROOM_FOR_ANY_FRAME: u64 = 512 << 20;

/// Side of the frame a runner started to render ahead renders first.
const WARM_UP_SIDE: u32 = 64;
/// The instance that frame is rendered for: its own, so no effect
/// instance's state sees it.
const WARM_UP_INSTANCE: u64 = u64::MAX;

/// What a plug-in said of a frame's picture in its pre-render.
#[derive(Debug)]
struct Said {
    of: OfFrame,
    /// It goes by the time itself.
    varies: bool,
    /// What the plug-in mixed into what the frame is kept under.
    mixed: Option<u64>,
}

/// A frame of an effect: with the same parameters while the document is the same.
#[derive(Debug, PartialEq)]
struct OfFrame {
    effect: PrimPath,
    at: Time,
    document: u64,
    scale: u64,
}

impl Said {
    /// Frames kept: planned at once are a few of a comp's.
    const MOST: usize = 256;

    fn of(params: &EffectParams<'_>) -> OfFrame {
        OfFrame {
            effect: params.effect.path.clone(),
            at: params.comp_time,
            document: params.document,
            scale: params.scale.to_bits(),
        }
    }
}

/// The frame a runner started to render ahead renders first, off the render
/// thread ([`Plugin::start_ahead_runners`]): a small grey ramp with the
/// effect's parameters, for an instance of its own that is set down after.
pub(crate) struct WarmUp {
    at: FrameTime,
    values: Vec<ParamValue>,
    frame: Frame,
    comp: CompList,
    context: FrameContext,
}

impl WarmUp {
    /// Renders the frame in `runner` (a failure only means no warm-up: the
    /// real frames report their own).
    fn run(&self, runner: &mut Runner) {
        let input = ramp(&self.frame);
        let rendered = runner.render(
            WARM_UP_INSTANCE,
            self.at,
            &self.values,
            self.frame,
            &input,
            &[],
            &self.comp,
            &self.context,
        );
        if let Err(e) = rendered {
            tracing::debug!("warming a runner up: {e}");
        }
        if runner.alive() {
            let _ = runner.forget(WARM_UP_INSTANCE);
        }
    }
}

/// The frame an effect's own runner warms up with before a viewer asks for
/// one ([`Plugin::prepare`]): the small ramp, 8 bits, with the plug-in's
/// own default values for its `params` parameters, on a layer of its size
/// at time 0.
fn default_warm_up(params: usize) -> WarmUp {
    let side = WARM_UP_SIDE;
    WarmUp {
        at: FrameTime {
            time: 0,
            step: 1,
            scale: 30,
        },
        values: vec![ParamValue::None; params],
        frame: Frame {
            width: side,
            height: side,
            origin: [0, 0],
            depth: Depth::Eight,
            scale: 1.0,
            output: Rect::sized(side, side),
            asked: None,
            layer: LayerInfo {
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
                bounds: [0.0, 0.0, f64::from(side), f64::from(side)],
                comp_background: [0.0; 3],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
        },
        comp: CompList::default(),
        context: FrameContext::default(),
    }
}

/// An opaque grey ramp (black to white left to right) as AE pixels of
/// `frame`'s size and depth: a frame most effects do some work on.
fn ramp(frame: &Frame) -> Vec<u8> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let bytes = frame.depth.row_bytes(frame.width);
    let mut row = Vec::with_capacity(bytes);
    for x in 0..w {
        let v = x as f32 / (w.max(2) - 1) as f32;
        match frame.depth {
            Depth::Eight => {
                let c = (v * 255.0).round() as u8;
                row.extend_from_slice(&[255, c, c, c]);
            }
            Depth::Sixteen => {
                let c = (v * 32768.0).round() as u16;
                for p in [32768, c, c, c] {
                    row.extend_from_slice(&p.to_ne_bytes());
                }
            }
            Depth::Float => {
                for p in [1.0, v, v, v] {
                    row.extend_from_slice(&f32::to_ne_bytes(p));
                }
            }
        }
    }
    row.resize(bytes, 0);
    row.repeat(h)
}

/// What the system must have free (without swapping) for another runner
/// to start ahead of time (warming up, [`Plugin::prepare`], or rendering
/// ahead, [`Plugin::start_ahead_runners`]): a
/// Sapphire runner holds 0.1–0.4 GB once it rendered (ten effects, 30
/// runners: 3.8 GB at most), a 4K float frame in and out another 0.27 GB;
/// 2 GiB leaves the rest to the frames being rendered and the preview cache.
const WARM_UP_ROOM: u64 = 2 << 30;

/// What warming a plug-in's own runner up did ([`Plugin::prepare`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Warmed {
    /// Started, loaded and rendered the warm-up frame.
    Started,
    /// Its runner was up already, or the plug-in is disabled.
    Ready,
    /// It was rendering (and starts its runner itself).
    Busy,
    /// The system has less than [`WARM_UP_ROOM`] free.
    NoRoom,
    /// The runner did not start or load.
    Failed,
}

/// Plug-ins waiting to warm their own runner up, in the order they were
/// asked for, and whether the thread doing it runs.
struct WarmUpQueue {
    plugins: Vec<(std::sync::Weak<Plugin>, WarmUp)>,
    /// Threads warming up ([`warm_up_threads`]).
    running: usize,
}

static WARM_UP_QUEUE: Mutex<WarmUpQueue> = Mutex::new(WarmUpQueue {
    plugins: Vec::new(),
    running: 0,
});

/// Plug-ins warmed up at once with memory to spare ([`warm_up_threads`]).
/// Ten Sapphire effects one after another took about 5 s, the user's
/// first edit after coming back waiting for the rest; a few of them spend
/// 2 s in their first frame however busy the machine is.
const WARM_UP_PARALLEL: usize = 3;

/// Threads warming plug-ins up: [`WARM_UP_PARALLEL`] while the system has
/// twice [`WARM_UP_ROOM`] free (`available`), else one.
fn warm_up_threads(available: Option<u64>) -> usize {
    match available {
        Some(free) if free >= 2 * WARM_UP_ROOM => WARM_UP_PARALLEL,
        _ => 1,
    }
}

/// The system has [`WARM_UP_ROOM`] free for another runner (or does not
/// tell).
fn room_for_runner() -> bool {
    free_for_runners().is_none_or(|free| free >= WARM_UP_ROOM)
}

/// Warms the queued plug-ins' runners up, one after another on each of up
/// to [`warm_up_threads`] threads, while memory allows; a thread ends when
/// the queue is empty, or when memory got short and others still run.
fn warm_up_queued() {
    // (Later, when a frame needs it, it starts in any case.)
    let room = || room_for_runner() && (!ONE_BY_ONE || card_has_room());
    loop {
        let next = {
            let mut queue = WARM_UP_QUEUE.lock();
            let allowed = warm_up_threads(free_for_runners());
            if queue.plugins.is_empty() || queue.running > allowed {
                queue.running -= 1;
                return;
            }
            queue.plugins.remove(0)
        };
        let (plugin, warm) = next;
        if let Some(plugin) = plugin.upgrade() {
            plugin.warm_own(&warm, room);
            plugin
                .queued
                .store(false, std::sync::atomic::Ordering::Release);
        }
    }
}

/// A runner rendering frames ahead that took none for this long is
/// stopped: playback and idle caching hand them frames back to back, so
/// one idle for 30 s belongs to a preview that ended; starting one again
/// costs 40–90 ms in the background (#1084).
const AHEAD_IDLE: Duration = Duration::from_secs(30);

/// [`AHEAD_IDLE`] while the system has less than [`WARM_UP_ROOM`] free.
const AHEAD_IDLE_SHORT: Duration = Duration::from_secs(5);

/// The effect's own runner unused for this long is stopped, unless its
/// plug-in asked for idle time (AEGP idle hooks): an effect not rendered
/// for half an hour is not one the user is working with (or no longer in
/// the project). Starting it again costs its next frame 20–90 ms and the
/// plug-in's first-frame setup: ten Sapphire effects took 5.2 s more on
/// the first edit after their runners had been stopped. A viewer the user
/// comes back to warms them up again in the background.
const OWN_IDLE: Duration = Duration::from_secs(30 * 60);

/// [`OWN_IDLE`] while the system has less than [`WARM_UP_ROOM`] free: the
/// memory is needed then.
const OWN_IDLE_SHORT: Duration = Duration::from_secs(5 * 60);

/// What the graphics card has to have left for runners nothing uses to stay. Each holds
/// some of it, 90 MB on average: with 42 of 60 plug-ins of all makers open a card of
/// 16 GB, of which another program held 12.5, was full, and Sapphire, Deep Glow 2,
/// Tracery, Boa and Thicc Stroke did not start.
const CARD_ROOM: u64 = 3 << 29;

/// Effects' own runners that stay on Windows where the card's memory is not known.
const FEW_OWN: usize = 16;

/// [`OWN_IDLE`] while the card is short of memory, and beyond the [`FEW_OWN`].
const OWN_IDLE_CROWDED: Duration = Duration::from_secs(10);

/// [`OWN_IDLE`] when a plug-in needs the room at once ([`make_room`]).
const OWN_IDLE_NEEDED: Duration = Duration::from_secs(2);

/// How long a plug-in the card had no memory for is not started again.
const FULL_CARD_WAIT: Duration = Duration::from_secs(30);

/// The memory the graphics card has left for all programs, where that is known.
fn card_left() -> Option<u64> {
    let total = bae_render::effect::graphics_card_total()?;
    let used = bae_platform::memory::graphics_card_used()?;
    Some(total.saturating_sub(used))
}

fn card_is_full() -> bool {
    card_left().is_some_and(|left| left < CARD_ROOM)
}

/// Runners that render ahead are started one after another, whichever plug-in's, each only
/// while the graphics card has room ([`card_has_room`]), not all at once. Many plug-ins use the card
/// without a word to BAE (Sapphire with CUDA), so every one of them is taken for such a
/// plug-in. On Windows: the driver of a card of 24 GB, of which a renderer held 20, was
/// reset when seven started at the same moment, and the computer stood still. (A Mac's
/// graphics memory is the system's, which is looked at for each.)
const ONE_BY_ONE: bool = cfg!(windows);

/// How long after one was ready the next is started: by then it has rendered frames, and
/// what it holds of the card can be seen.
const SETTLED: Duration = Duration::from_millis(500);

/// How long after the card had no room it is asked again.
const CARD_WAIT: Duration = Duration::from_secs(10);

/// Whether the graphics card has room for a runner no frame waits for: what BAE, other
/// programs and the runners there leave of it. The first answer takes Windows 0.1 s: not
/// for the render thread.
fn card_has_room() -> bool {
    let total = bae_render::effect::graphics_card_total();
    let fits = |total| room_on_card(total, bae_platform::memory::graphics_card_used());
    total.is_none_or(fits)
}

/// The same for a card of `total` bytes of which so many are `used`: a quarter of it stays
/// free, and at least 4 GiB. One that has no memory of its own to speak of uses the
/// system's; of a real one nobody can say anything about, none.
fn room_on_card(total: u64, used: Option<u64>) -> bool {
    let left = |used| total.saturating_sub(used);
    total < 2 << 30 || used.is_some_and(|used| left(used) >= (total / 4).max(4 << 30))
}

/// Whose turn it is to start a runner rendering ahead ([`ONE_BY_ONE`]).
#[derive(Default)]
struct Starts(Mutex<(bool, Option<Instant>)>);

static STARTS: Starts = Starts(Mutex::new((false, None)));

/// The one start at a time. When it is over the next may follow after `then`.
struct Turn<'a> {
    starts: &'a Starts,
    then: Duration,
}

impl Starts {
    /// A turn at `now`, if nobody has one and the last one is long enough ago.
    fn turn(&self, now: Instant) -> Option<Turn<'_>> {
        let mut starts = self.0.lock();
        let (taken, not_before) = &mut *starts;
        if *taken || not_before.is_some_and(|t| now < t) {
            return None;
        }
        *taken = true;
        Some(Turn {
            starts: self,
            then: Duration::ZERO,
        })
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.starts.0.lock() = (false, Some(Instant::now() + self.then));
    }
}

/// The graphics card is as good as full, as the reclaimer saw it last: runners that
/// render ahead stop after their frame.
static CARD_FULL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How often [`reclaim_idle`] looks for idle runners.
const RECLAIM_EVERY: Duration = Duration::from_secs(5);

/// Memory the runners rendering ahead may hold, all plug-ins together: an
/// eighth of the memory (16 GB: 2 GiB). Without a known memory size, 1 GiB.
fn ahead_budget() -> u64 {
    ahead_budget_for(bae_platform::memory::total_bytes())
}

/// [`ahead_budget`] with `total` bytes of memory.
fn ahead_budget_for(total: Option<u64>) -> u64 {
    total.map_or(1 << 30, |total| total / 8)
}

/// Memory runners rendering ahead leave to the system and other programs.
const LEAVE_FREE: u64 = 3 << 30;

/// What stays free if all of them took the most they ever did at once. Less than
/// [`LEAVE_FREE`]: they seldom do (Deep Glow 2 at 4K, three of 1.8 GB: 4 GB together).
const LEFT_AT_WORK: u64 = 1 << 30;

/// What a runner rendering ahead frames of `frame_bytes` (input and
/// output together) is counted with against [`ahead_budget`] before one has
/// rendered a frame ([`Plugin::weighs`]): 8 times that, at least 64 MiB. Measured: S_Glow at 4K 8 bpc (66 MB in and out)
/// holds 0.59 GB; ten Sapphire effects at 1080p (17 MB) 70 MB a runner.
/// 16 GB then keeps 4 runners rendering 8-bit 4K ahead, 16 at 1080p.
fn runner_charge(frame_bytes: usize) -> u64 {
    (frame_bytes as u64).saturating_mul(8).max(64 << 20)
}

/// The memory the runners rendering ahead hold, counted across plug-ins
/// against [`ahead_budget`]: a runner's [`runner_charge`] is taken before it
/// starts and given back when it stops (idle for [`AHEAD_IDLE`], dead, or
/// not started). The first runner is always allowed. A plug-in that finds
/// no room renders its frames at their time in its own runner, without
/// waiting.
#[derive(Debug, Default)]
struct Slots(std::sync::atomic::AtomicU64);

impl Slots {
    /// Takes `bytes` if they fit in `cap` with what is taken (or nothing
    /// is).
    fn take(&self, bytes: u64, cap: u64) -> bool {
        use std::sync::atomic::Ordering;
        let taken = self
            .0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n == 0 || n.saturating_add(bytes) <= cap).then_some(n.saturating_add(bytes))
            })
            .is_ok();
        self.publish();
        taken
    }

    /// Gives `bytes` back.
    fn give(&self, bytes: u64) {
        use std::sync::atomic::Ordering;
        let _ = self.0.try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            Some(n.saturating_sub(bytes))
        });
        self.publish();
    }

    /// The app's slots tell the RAM preview what the runners hold of their
    /// share ([`bae_platform::memory::helpers`]).
    fn publish(&self) {
        if std::ptr::eq(self, &AHEAD_SLOTS) {
            bae_platform::memory::helpers()
                .set_held(self.0.load(std::sync::atomic::Ordering::Acquire));
        }
    }

    /// Runners turned out to hold `bytes` more.
    fn add(&self, bytes: u64) {
        self.0.fetch_add(bytes, std::sync::atomic::Ordering::AcqRel);
        self.publish();
    }

    /// Bytes taken.
    fn held(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Bytes taken.
    #[cfg(test)]
    fn taken(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// The app's runners rendering ahead ([`Slots`], [`ahead_budget`]).
static AHEAD_SLOTS: Slots = Slots(std::sync::atomic::AtomicU64::new(0));

/// Starts the thread that stops idle runners ([`reclaim_idle`]) once.
fn start_reclaimer() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    bae_aex_host::memory::make_room_with(give_memory_back);
    // A plug-in's runner is in use: the runners' share of the memory is
    // set aside from what the RAM preview may grow into.
    bae_platform::memory::helpers().set_share(ahead_budget());
    bae_platform::memory::helpers().swing_with(swing);
    let spawned = std::thread::Builder::new()
        .name("bae-aex-reclaim".into())
        .spawn(|| {
            loop {
                std::thread::sleep(RECLAIM_EVERY);
                reclaim_idle(Instant::now());
            }
        });
    if let Err(e) = spawned {
        tracing::debug!("idle runners are not stopped: {e}");
    }
}

/// Stops the registered plug-ins' runners idle too long
/// ([`Plugin::reclaim`]).
fn reclaim_idle(now: Instant) {
    let room = room_for_runner();
    let left = card_left();
    let full = left.is_some_and(|left| left < CARD_ROOM);
    CARD_FULL.store(full, std::sync::atomic::Ordering::Relaxed);
    // Dropped here, off the plug-ins' locks.
    drop(idle_runners(
        &plugins_open(),
        now,
        &AHEAD_SLOTS,
        room,
        left,
        cfg!(windows),
    ));
}

fn plugins_open() -> Vec<Arc<Plugin>> {
    PLUGINS
        .lock()
        .iter()
        .filter_map(std::sync::Weak::upgrade)
        .map(|effect| effect.plugin.clone())
        .collect()
}

/// The runners of `plugins` that are to stop, with `left` of the graphics card's memory;
/// where that is not known, those beyond the [`FEW_OWN`] if they `count`.
fn idle_runners(
    plugins: &[Arc<Plugin>],
    now: Instant,
    slots: &Slots,
    room: bool,
    left: Option<u64>,
    count: bool,
) -> Vec<Runner> {
    let crowded = match left {
        Some(left) => (left < CARD_ROOM).then_some(now),
        None if count => used_before(plugins.iter().filter_map(|p| p.last_used()).collect()),
        None => None,
    };
    plugins
        .iter()
        .flat_map(|p| p.reclaim(now, slots, room, crowded))
        .collect()
}

/// Of effects' own runners last used at `used`: the time before which they are more
/// than [`FEW_OWN`].
fn used_before(mut used: Vec<Instant>) -> Option<Instant> {
    used.sort_unstable();
    let more = used.len().checked_sub(FEW_OWN)?;
    used.get(more).copied()
}

/// Stops the runners nothing uses, not those of effects that come up again and again
/// ([`State::in_use`]): `but` did not start, or stopped, maybe for want of memory (the
/// graphics card's, which no plug-in says). Returns once they ended; whether there were
/// any. They start again when their effects are next asked for.
fn make_room(but: &Plugin) -> bool {
    let idle = in_the_way(&plugins_open(), but, Instant::now(), &AHEAD_SLOTS);
    let any = !idle.is_empty();
    if any {
        tracing::info!(
            "{}: {} idle plug-in runner(s) stopped for it",
            but.name,
            idle.len()
        );
    }
    // Setting plug-ins down takes them up to 2 s each: all at once.
    std::thread::scope(|scope| {
        for runner in idle {
            scope.spawn(|| drop(runner));
        }
    });
    any
}

/// Whether any of `plugins` but one has a runner that may be idle.
fn others_run(plugins: &[Arc<Plugin>], but: &Plugin) -> bool {
    let ahead = |p: &Plugin| p.ahead.try_lock().is_some_and(|ahead| ahead.runners > 0);
    plugins
        .iter()
        .filter(|plugin| !std::ptr::eq(Arc::as_ptr(plugin), but))
        .any(|p| p.last_used().is_some() || ahead(p))
}

/// The runners of `plugins` but one that nothing uses at the moment.
fn in_the_way(plugins: &[Arc<Plugin>], but: &Plugin, now: Instant, slots: &Slots) -> Vec<Runner> {
    let idle = OWN_IDLE_NEEDED;
    plugins
        .iter()
        .filter(|plugin| !std::ptr::eq(Arc::as_ptr(plugin), but))
        .flat_map(|p| p.stop_idle(now, slots, idle, idle))
        .collect()
}

/// Stops the runners nothing uses, without waiting for them; whether there were any
/// ([`bae_aex_host::memory::make_room_with`]).
fn give_memory_back() -> bool {
    let (now, idle) = (Instant::now(), OWN_IDLE_NEEDED);
    let plugins = plugins_open();
    let stop = |p: &Arc<Plugin>| p.stop_idle(now, &AHEAD_SLOTS, idle, idle);
    let idle: Vec<Runner> = plugins.iter().flat_map(stop).collect();
    !idle.is_empty()
        && std::thread::Builder::new()
            .spawn(move || drop(idle))
            .is_ok()
}

/// Environment variable setting how many runners an MFR-safe plug-in
/// renders frames ahead in (measurements; default [`pool_size`]'s rule).
pub const RUNNERS_ENV: &str = "BAE_AEX_RUNNERS";

/// Runners an MFR-safe plug-in renders frames in at once: half the cores,
/// one per 2 GiB of memory, at most eight, with the frames in flight (input
/// and output, `frame_bytes` each) in 1/16 of memory; as far as there is room
/// for what they hold ([`room_for`]). Without a known memory size, one. (CC Particle
/// World at 1080p on 12 cores: 135 ms a frame in one, 45 in four, 35 in six.)
fn pool_size(frame_bytes: usize) -> usize {
    if let Some(n) = std::env::var(RUNNERS_ENV)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
    {
        return n;
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) / 2;
    let memory = bae_platform::memory::total_bytes().unwrap_or(0);
    let by_memory = (memory >> 31) as usize;
    let by_frames = (memory / 16 / frame_bytes.max(1) as u64) as usize;
    cores.min(by_memory).min(by_frames).clamp(1, 8)
}

/// Memory the runners of all effects hold that are not for rendering ahead.
fn own_runners_hold() -> u64 {
    let plugins = PLUGINS.lock();
    let all = plugins.iter().filter_map(std::sync::Weak::upgrade);
    all.map(|e| e.plugin.holds.load(std::sync::atomic::Ordering::Relaxed))
        .sum()
}

/// Environment variable with how much memory the system is said to have free, in MB, before
/// any runner takes some, for measurements and tests.
pub const FREE_ENV: &str = "BAE_AEX_FREE";

/// The memory the system has for plug-ins' runners. They need it while they work on a
/// frame: programs' memory that lies idle is there for them, unlike for the preview's
/// frames, which stay. (Without it a Mac with 16 GB whose preview is full has 2 to 3 GB,
/// and every plug-in rendered in one runner.)
fn free_for_runners() -> Option<u64> {
    use bae_platform::memory::{available_bytes, reclaimable_bytes};
    Some(for_runners(available_bytes()?, reclaimable_bytes()?))
}

/// Of `reclaimable` memory, of which `available` needs nothing to be compressed: no more
/// than that once it is less than [`LEFT_AT_WORK`].
fn for_runners(available: u64, reclaimable: u64) -> u64 {
    match available < LEFT_AT_WORK {
        true => available,
        false => reclaimable.max(available),
    }
}

/// The memory the system has free.
fn free_memory() -> Option<u64> {
    use std::sync::atomic::Ordering::Relaxed;
    static SET: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let set = SET.get_or_init(|| Some(std::env::var(FREE_ENV).ok()?.parse::<u64>().ok()? << 20));
    let Some(set) = set else {
        return free_for_runners();
    };
    let own = plugins_open().iter().map(|p| p.rests.load(Relaxed)).sum();
    let ahead = |r: &AheadRunner| bae_platform::process::memory_of_pid(r.pid.load(Relaxed));
    let ahead: u64 = AHEAD_RUNNERS.lock().iter().filter_map(ahead).sum();
    Some(set.saturating_sub(own).saturating_sub(ahead))
}

/// The runners that render ahead, of all plug-ins, those being started too: the process
/// (0: not there yet), [`Plugin::peak`] and [`Plugin::rests`].
static AHEAD_RUNNERS: Mutex<Vec<AheadRunner>> = Mutex::new(Vec::new());

struct AheadRunner {
    pid: Arc<std::sync::atomic::AtomicU32>,
    peak: Arc<std::sync::atomic::AtomicU64>,
    rests: Arc<std::sync::atomic::AtomicU64>,
}

/// The process of a runner that did not start, or that takes no frame any more.
const NO_PROCESS: u32 = u32::MAX;

/// What all runners take for their next frames beside what they hold now: between two
/// frames some give most of it back. Those that render ahead all work at once, effects'
/// own ones one after another.
fn taken_again() -> u64 {
    use std::sync::atomic::Ordering::Relaxed;
    let own = |p: &Arc<Plugin>| p.holds.load(Relaxed).saturating_sub(p.rests.load(Relaxed));
    let mut takes = plugins_open().iter().map(own).max().unwrap_or(0);
    AHEAD_RUNNERS.lock().retain(|runner| {
        let holds = match runner.pid.load(Relaxed) {
            0 => Some(0),
            NO_PROCESS => None,
            pid => bae_platform::process::memory_of_pid(pid),
        };
        takes += holds.map_or(0, |now| runner.peak.load(Relaxed).saturating_sub(now));
        holds.is_some()
    });
    takes
}

/// How what all runners hold will change from now ([`bae_platform::memory::HelperMemory`]).
fn swing() -> Swing {
    use std::sync::atomic::Ordering::Relaxed;
    let holds = |pid| match pid {
        0 | NO_PROCESS => None,
        pid => bae_platform::process::memory_of_pid(pid),
    };
    let own = plugins_open().into_iter().filter_map(|p| {
        let now = holds(p.pid.load(Relaxed))?;
        Some([now, p.holds.load(Relaxed), p.rests.load(Relaxed)])
    });
    let own: Vec<_> = own.collect();
    let ahead = AHEAD_RUNNERS.lock();
    let ahead = ahead.iter().filter(|r| r.pid.load(Relaxed) != NO_PROCESS);
    let ahead = ahead.map(|r| {
        let now = holds(r.pid.load(Relaxed)).unwrap_or(0);
        [now, r.peak.load(Relaxed), r.rests.load(Relaxed)]
    });
    swing_of(&own, ahead)
}

/// The same by what each holds now, held at most, and holds between two frames. Those
/// that render ahead all work at once, effects' `own` ones one after another.
fn swing_of(own: &[[u64; 3]], ahead: impl Iterator<Item = [u64; 3]>) -> Swing {
    let up = |[now, most, _]: &[u64; 3]| most.saturating_sub(*now);
    let down = |[now, _, rests]: &[u64; 3]| now.saturating_sub(*rests);
    let mut swing = Swing {
        up: own.iter().map(up).max().unwrap_or(0),
        down: own.iter().map(down).sum(),
    };
    for runner in ahead {
        swing.up += up(&runner);
        swing.down += down(&runner);
    }
    swing
}

/// How many more runners that hold `each` there is memory for: of `free` in the
/// system, [`LEAVE_FREE`] stays; `held` by all runners is at most `budget`, but
/// for the first `few`.
fn room_for(each: u64, free: Option<u64>, held: u64, budget: u64, few: usize) -> usize {
    let each = each.max(1);
    let left = budget.saturating_sub(held) / each;
    let free = free.map_or(u64::MAX, |free| free.saturating_sub(LEAVE_FREE) / each);
    left.max(few as u64).min(free).min(64) as usize
}

/// The same by what they take while all of them work: the others `taken_again` more than
/// they hold now, and [`LEFT_AT_WORK`] stays free.
fn room_at_work(each: u64, free: Option<u64>, taken_again: u64) -> usize {
    let left = |free: u64| free.saturating_sub(taken_again + LEFT_AT_WORK) / each.max(1);
    free.map_or(usize::MAX, |free| left(free) as usize)
}

/// Runners rendering ahead a plug-in has whatever they hold, while the system
/// has memory: one per 8 GiB, at most four (Deep Glow 2 at 4K holds 1.2 GB).
fn few_runners() -> usize {
    let memory = bae_platform::memory::total_bytes().unwrap_or(0);
    ((memory >> 33) as usize).clamp(1, 4)
}

impl Plugin {
    /// Looks at what its `runner` held in the frame of `frame_bytes` it rendered.
    fn weigh(&self, runner: &Runner, frame_bytes: usize) {
        let held = runner.measure(bae_platform::process::most_memory);
        self.peak
            .fetch_max(held.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
        let held = held.map_or_else(|| runner_charge(frame_bytes), |b| b + frame_bytes as u64);
        self.weighs
            .fetch_max(held.max(1), std::sync::atomic::Ordering::Relaxed);
    }

    /// A runner that rendered a frame ahead is free again, or leaves when all
    /// hold more than they may by now.
    fn free_again(&self, ahead: &mut Ahead, runner: (Runner, MemoryBuffer), slots: &Slots) {
        // All count with what the largest held.
        let each = self.weighs.load(std::sync::atomic::Ordering::Relaxed);
        let more = (ahead.runners + ahead.starting) as u64 * each;
        if more > ahead.charged {
            slots.add(more - ahead.charged);
            ahead.charged = more;
        }
        // (What leaves is as good as gone.)
        let gone = ahead.leaving.len() as u64 * each;
        let held = (own_runners_hold() + slots.held()).saturating_sub(gone);
        let free = free_memory().map(|free| free + gone);
        let others = ahead.runners.saturating_sub(ahead.leaving.len());
        let too_much = held > ahead_budget() && others > few_runners();
        let short = |free| free < LEAVE_FREE || free < taken_again();
        let card = CARD_FULL.load(std::sync::atomic::Ordering::Relaxed);
        if too_much || card || free.is_some_and(short) {
            tracing::debug!("{}: a runner leaves, memory is short", self.name);
            let (pid, order) = (runner.0.pid(), std::sync::atomic::Ordering::Relaxed);
            AHEAD_RUNNERS.lock().retain(|r| r.pid.load(order) != pid);
            ahead.leaving.push((runner, Instant::now()));
        } else {
            Self::give_back(ahead, Some(runner));
        }
    }

    /// `effect` of the plug-in at `path`, run by `runner_exe`.
    pub fn new(
        path: PathBuf,
        effect: u32,
        name: String,
        runner_exe: PathBuf,
        notices: Notices,
        match_name: String,
        learned: Arc<crate::learned::Learned>,
    ) -> Self {
        use LayerDetail as Detail;
        let looks = [Detail::Facts, Detail::Trees, Detail::Keys, Detail::Effects];
        if looks.iter().any(|what| learned.layers(&match_name, *what)) {
            bae_render::effect::known_to_look_around(&match_name);
        }
        Plugin {
            path,
            effect,
            name,
            runner_exe,
            notices,
            state: Mutex::default(),
            ahead: Mutex::default(),
            asks_layers: learned.layers(&match_name, LayerDetail::Facts).into(),
            walks_layers: learned.layers(&match_name, LayerDetail::Trees).into(),
            asks_keys: learned.layers(&match_name, LayerDetail::Keys).into(),
            asks_whole: learned.whole(&match_name).into(),
            misplaced: Default::default(),
            calls_effects: learned.layers(&match_name, LayerDetail::Effects).into(),
            match_name,
            learned,
            queued: std::sync::atomic::AtomicBool::new(false),
            holds: Default::default(),
            rests: Default::default(),
            pid: Default::default(),
            peak: Default::default(),
            weighs: Default::default(),
            with: Default::default(),
            took: Default::default(),
            dearer: Default::default(),
            writes_input: Default::default(),
            excess: Default::default(),
            idles: Default::default(),
        }
    }

    /// Starts a runner for it, whose windows nobody sees.
    pub(crate) fn start_runner(&self) -> Result<Runner, RunnerError> {
        self.started(Runner::start_for)
    }

    /// Starts one for what the user clicked on.
    pub(crate) fn start_runner_for_user(&self) -> Result<Runner, RunnerError> {
        self.started(Runner::start_for_user)
    }

    fn started(
        &self,
        start: fn(&std::path::Path, &std::path::Path) -> Result<Runner, RunnerError>,
    ) -> Result<Runner, RunnerError> {
        // Of runners whose first frames follow one another at once, every
        // fourth takes 2 s more (on Windows 30 s were seen); with 100 ms
        // between them none does.
        static SAPPHIRE: Turns = Turns::new(Duration::from_millis(100));
        let mut runner = start(&self.runner_exe, &self.path)?;
        if self.match_name.starts_with("S_") {
            runner.starts_alone(&SAPPHIRE);
        }
        Ok(runner)
    }

    fn notice(&self, kind: NoticeKind, detail: String) {
        self.notices.post(Notice {
            kind,
            plugin: self.name.clone(),
            detail,
        });
    }

    /// It asks for `what` about layers: from now on its frames come with that.
    fn asks_for(&self, what: LayerDetail) {
        let seen = match what {
            LayerDetail::Facts => &self.asks_layers,
            LayerDetail::Keys => &self.asks_keys,
            LayerDetail::Trees => &self.walks_layers,
            LayerDetail::Effects => &self.calls_effects,
        };
        seen.store(true, std::sync::atomic::Ordering::Relaxed);
        bae_render::effect::looks_around_from_now(&self.match_name);
        self.learned.learn_layers(&self.match_name, what);
    }

    /// Runs `call` with the effect's runner, started and loaded when there
    /// is none: a crash is noted (three in a minute disable the effect).
    fn with_runner<T>(
        &self,
        call: impl FnOnce(&mut Runner) -> Result<T, RunnerError>,
    ) -> Result<T, String> {
        self.with_served(|r, _| call(r))
    }

    /// [`Self::with_runner`], with the runner's frame memory on the GPU.
    fn with_served<T>(
        &self,
        call: impl FnOnce(&mut Runner, &mut MemoryBuffer) -> Result<T, RunnerError>,
    ) -> Result<T, String> {
        self.with_served_input(|runner, memory, _| call(runner, memory))
    }

    /// [`Self::with_served`], with what input its frame memory holds.
    fn with_served_input<T>(
        &self,
        call: impl FnOnce(
            &mut Runner,
            &mut MemoryBuffer,
            &mut crate::input_reuse::LastInput,
        ) -> Result<T, RunnerError>,
    ) -> Result<T, String> {
        let mut state = self.state_for_a_frame()?;
        if state.disabled {
            return Err("disabled".into());
        }
        self.start_own(&mut state)?;
        start_reclaimer();
        state.note_use(Instant::now());
        let state = &mut *state;
        // A preview's frame nobody wants any more is given up after the
        // first seconds; an export's is not.
        let runner = state.runner.as_mut().unwrap();
        runner.set_wanted(bae_render::effect::frame_wanted());
        let result = call(runner, &mut state.memory, &mut state.last_input);
        if let Some(runner) = state.runner.as_mut() {
            runner.set_wanted(None);
        }
        let runner = state.runner.as_ref();
        self.note_memory(runner);
        match result {
            Ok(v) => Ok(v),
            // Not the plug-in's fault: no crash counted, nobody told.
            Err(e @ (RunnerError::Abandoned | RunnerError::CudaCrashed | RunnerError::Unseen)) => {
                tracing::debug!("{}: {e}", self.name);
                state.runner = None;
                state.memory = None;
                Err(e.to_string())
            }
            // Once more would be the same: not even with what others give back.
            Err(e @ RunnerError::TooMuchMemory(bytes)) => {
                state.runner = None;
                state.memory = None;
                self.say_excess(&bae_aex_host::memory::gigabytes(bytes));
                Err(e.to_string())
            }
            Err(RunnerError::Crashed(why)) => {
                state.runner = None;
                state.memory = None;
                let now = Instant::now();
                state
                    .crashes
                    .retain(|t| now.duration_since(*t) < CRASH_WINDOW);
                state.crashes.push(now);
                if state.crashes.len() == 1 && make_room(self) {
                    tracing::info!("{}: {why}; the frame once more", self.name);
                    return Err(ONCE_MORE.into());
                }
                if state.crashes.len() >= MAX_CRASHES {
                    state.disabled = true;
                    self.notice(NoticeKind::Disabled, why.clone());
                } else {
                    self.notice(NoticeKind::Crashed, why.clone());
                }
                Err(why)
            }
            // Effect caches key on the trees: the frame renders again
            // with them when asked for next.
            Err(RunnerError::NeedsLayers(what)) => {
                self.asks_for(what);
                Err(RunnerError::NeedsLayers(what).to_string())
            }
            // Nor is this one: its runner knows of them now.
            Err(e @ (RunnerError::NeedsTimes | RunnerError::NeedsSounds(_))) => Err(e.to_string()),
            // No fault: FMT Metallic Paint does until its idle hook has made
            // the layer it needs. The frame is without the effect all the same.
            Err(e @ RunnerError::Cancelled) => Err(e.to_string()),
            Err(e) => {
                let now = Instant::now();
                let lately = |t: Instant| now.duration_since(t) < CRASH_WINDOW;
                if !state.once_more.is_some_and(lately) && make_room(self) {
                    tracing::info!("{}: {e}; the frame once more", self.name);
                    state.once_more = Some(now);
                    state.runner = None;
                    state.memory = None;
                    return Err(ONCE_MORE.into());
                }
                self.notice(NoticeKind::RenderFailed, e.to_string());
                Err(e.to_string())
            }
        }
    }

    /// Looks at what its own runner holds.
    fn note_memory(&self, runner: Option<&Runner>) {
        use bae_platform::process::{memory, most_memory};
        use std::sync::atomic::Ordering::Relaxed;
        let holds = |what| runner.and_then(|r| r.measure(what)).unwrap_or(0);
        self.holds.store(holds(most_memory), Relaxed);
        self.rests.store(holds(memory), Relaxed);
        self.pid.store(runner.map_or(0, Runner::pid), Relaxed);
    }

    /// Starts and loads the effect's own runner when it has none alive. A
    /// plug-in that does not load is disabled (the user is told).
    fn start_own(&self, state: &mut State) -> Result<(), String> {
        self.leave_outgrown(state);
        if state.runner.as_ref().is_some_and(|r| r.alive()) {
            return Ok(());
        }
        let started = Instant::now();
        if state.not_before.is_some_and(|t| started < t) {
            return Err(FULL_CARD.into());
        }
        // (Windows takes a while to answer the first time: only where there is something to
        // stop for it.)
        if others_run(&plugins_open(), self) && card_is_full() {
            make_room(self);
        }
        let mut runner = self.start_runner().map_err(|e| e.to_string())?;
        let mut loaded = runner.load(&self.path, self.effect);
        // What it says or does for want of the graphics card's memory differs with
        // every plug-in: any of it once more, with room and without CUDA.
        if let Err(e) = &loaded
            && (matches!(e, RunnerError::CudaCrashed | RunnerError::Unseen) || make_room(self))
        {
            tracing::info!("{}: {e}; it starts once more", self.name);
            runner = self.start_runner().map_err(|e| e.to_string())?;
            loaded = runner.load(&self.path, self.effect);
        }
        runner.watch_cpu(bae_platform::process::cpu_time);
        match loaded {
            Ok(info) => {
                (state.idle, state.idled) = (info.idle, None);
                timing!(
                    "{}: runner started and loaded in {}",
                    self.name,
                    ms(started)
                );
            }
            Err(e) if card_is_full() => {
                tracing::warn!("{}: {FULL_CARD} ({e})", self.name);
                state.not_before = Some(Instant::now() + FULL_CARD_WAIT);
                self.notice(NoticeKind::RenderFailed, FULL_CARD.into());
                return Err(FULL_CARD.into());
            }
            Err(e) => {
                state.disabled = true;
                self.notice(NoticeKind::LoadFailed, e.to_string());
                return Err(e.to_string());
            }
        }
        state.runner = Some(runner);
        state.memory = None;
        Ok(())
    }

    /// Stops its runner if that kept more memory from every frame, each done too soon to be
    /// looked at ([`bae_aex_host::memory`]): the next one starts without.
    fn leave_outgrown(&self, state: &mut State) {
        use bae_aex_host::memory::too_much;
        let most = self.holds.load(std::sync::atomic::Ordering::Relaxed);
        let now = |r: &Runner| r.measure(bae_platform::process::memory);
        if !too_much(most) || !state.runner.as_ref().and_then(now).is_some_and(too_much) {
            return;
        }
        tracing::info!("{}: its runner grew too large, another starts", self.name);
        self.holds.store(0, std::sync::atomic::Ordering::Relaxed);
        state.memory = None;
        let runner = state.runner.take();
        // The GPU may still read its last frame.
        let _ = std::thread::Builder::new().spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            drop(runner);
        });
    }

    /// Tells the user that it took too much memory.
    fn say_excess(&self, bytes: &str) {
        self.notice(NoticeKind::TooMuchMemory, bytes.into());
    }

    /// Gets the effect's own runner ready in the background: started,
    /// loaded and through `warm` (its first frame, when a GPU plug-in
    /// compiles its pipelines), so the first frame a viewer asks for does
    /// not wait for that. Plug-ins warm up one after another on one thread,
    /// on up to three with memory to spare ([`warm_up_threads`],
    /// [`warm_up_queued`]), each only while the system has
    /// [`WARM_UP_ROOM`] free. Does nothing for a plug-in whose runner is up,
    /// that is queued already, or that is disabled.
    pub(crate) fn prepare(self: &Arc<Self>, warm: impl FnOnce() -> WarmUp) {
        use std::sync::atomic::Ordering;
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        let ready = self
            .state
            .try_lock()
            .is_none_or(|s| s.disabled || s.runner.as_ref().is_some_and(|r| r.alive()));
        if ready {
            self.queued.store(false, Ordering::Release);
            return;
        }
        let mut queue = WARM_UP_QUEUE.lock();
        queue.plugins.push((Arc::downgrade(self), warm()));
        let threads = warm_up_threads(free_for_runners()).min(queue.running + queue.plugins.len());
        while queue.running < threads {
            match std::thread::Builder::new()
                .name("bae-aex-warm-up".into())
                .spawn(warm_up_queued)
            {
                Ok(_) => queue.running += 1,
                Err(e) => {
                    tracing::debug!("no runner warm-up: {e}");
                    if queue.running == 0 {
                        for (plugin, _) in queue.plugins.drain(..) {
                            if let Some(plugin) = plugin.upgrade() {
                                plugin.queued.store(false, Ordering::Release);
                            }
                        }
                    }
                    break;
                }
            }
        }
    }

    /// [`Self::prepare`]'s work on the warm-up thread. A plug-in busy
    /// rendering is skipped: that render starts its runner itself.
    fn warm_own(&self, warm: &WarmUp, room: impl Fn() -> bool) -> Warmed {
        if !room() {
            timing!("{}: no runner warm-up, memory is short", self.name);
            return Warmed::NoRoom;
        }
        let Some(mut state) = self.state.try_lock() else {
            return Warmed::Busy;
        };
        if state.disabled || state.runner.as_ref().is_some_and(|r| r.alive()) {
            return Warmed::Ready;
        }
        let began = Instant::now();
        if let Err(e) = self.start_own(&mut state) {
            tracing::debug!("{}: no runner warm-up: {e}", self.name);
            return Warmed::Failed;
        }
        let loaded = Instant::now();
        if let Some(runner) = state.runner.as_mut() {
            warm.run(runner);
        }
        state.note_use(Instant::now());
        start_reclaimer();
        timing!(
            "{}: own runner started and loaded in {}, warmed up in {}",
            self.name,
            ms_between(began, loaded),
            ms(loaded)
        );
        Warmed::Started
    }

    /// An idle runner for a frame rendered ahead, if one is ready.
    fn ahead_runner(&self) -> Option<(Runner, MemoryBuffer)> {
        self.ahead.lock().idle.pop().map(|(r, _)| r)
    }

    /// How many more runners to render ahead in `pool` asks for, as far
    /// as `slots` has room in `cap` at `charge` each: what they take is
    /// charged to `ahead`.
    fn take_ahead_slots(
        ahead: &mut Ahead,
        pool: usize,
        slots: &Slots,
        cap: u64,
        charge: u64,
    ) -> usize {
        let missing = pool.saturating_sub(ahead.runners + ahead.starting);
        let n = (0..missing).take_while(|_| slots.take(charge, cap)).count();
        ahead.charged += charge * n as u64;
        n
    }

    /// A runner rendering ahead stopped or did not start: its share of
    /// what `ahead` holds goes back to `slots`.
    fn release_ahead(ahead: &mut Ahead, slots: &Slots) {
        let alive = (ahead.runners + ahead.starting).max(1) as u64;
        let share = ahead.charged / alive;
        let share = if alive == 1 { ahead.charged } else { share };
        ahead.charged -= share;
        slots.give(share);
    }

    /// Stops the runners left idle too long ([`AHEAD_IDLE`] for those
    /// rendering ahead; for the effect's own one [`OWN_IDLE`], or
    /// [`OWN_IDLE_SHORT`] without `room` in memory, unless its plug-in
    /// asked for idle time), giving their slots back to `slots`.
    /// A plug-in rendering at the time is left alone. The runners come
    /// back to be dropped off the locks (setting a plug-in down takes up
    /// to 2 s); the next frame that needs one starts it again.
    /// One used before `crowded` goes after [`OWN_IDLE_CROWDED`].
    fn reclaim(
        &self,
        now: Instant,
        slots: &Slots,
        room: bool,
        crowded: Option<Instant>,
    ) -> Vec<Runner> {
        let in_the_way = |t| crowded.is_some_and(|c| t < c);
        let own_idle = match (self.last_used().is_some_and(in_the_way), room) {
            (true, _) => OWN_IDLE_CROWDED,
            (_, true) => OWN_IDLE,
            _ => OWN_IDLE_SHORT,
        };
        let card = CARD_FULL.load(std::sync::atomic::Ordering::Relaxed);
        let ahead_idle = match room && !card {
            true => AHEAD_IDLE,
            false => AHEAD_IDLE_SHORT,
        };
        self.stop_idle(now, slots, own_idle, ahead_idle)
    }

    /// When its own runner last rendered or answered; none without one, and while it
    /// works.
    fn last_used(&self) -> Option<Instant> {
        let state = self.state.try_lock()?;
        state.runner.as_ref().and(state.used)
    }

    /// Stops the runners idle for `own_idle` and `ahead_idle`.
    fn stop_idle(
        &self,
        now: Instant,
        slots: &Slots,
        own_idle: Duration,
        ahead_idle: Duration,
    ) -> Vec<Runner> {
        let mut stopped = Vec::new();
        if let Some(mut ahead) = self.ahead.try_lock() {
            // Frames rendered ahead that nothing asked for (the preview
            // stopped): their runners count as idle since then.
            let (stale, frames): (Vec<_>, Vec<_>) = std::mem::take(&mut ahead.frames)
                .into_iter()
                .partition(|f| {
                    f.job.is_finished() && now.saturating_duration_since(f.started) >= ahead_idle
                });
            ahead.frames = frames;
            for f in stale {
                ahead.discarded += 1;
                match f.job.join().map_or(None, |(r, ..)| r) {
                    Some(runner) => ahead.idle.push((runner, f.started)),
                    None => {
                        Self::release_ahead(&mut ahead, slots);
                        ahead.runners -= 1;
                    }
                }
            }
            let (old, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut ahead.idle)
                .into_iter()
                .partition(|(_, since)| now.saturating_duration_since(*since) >= ahead_idle);
            ahead.idle = keep;
            let (gone, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut ahead.leaving)
                .into_iter()
                .partition(|(_, since)| {
                    now.saturating_duration_since(*since) >= Duration::from_secs(1)
                });
            ahead.leaving = stay;
            let old: Vec<_> = old.into_iter().chain(gone).collect();
            for _ in &old {
                Self::release_ahead(&mut ahead, slots);
                ahead.runners -= 1;
            }
            stopped.extend(old.into_iter().map(|((r, _), _)| r));
        }
        if let Some(mut state) = self.state.try_lock()
            && !state.idle
            && state
                .used
                .is_some_and(|t| now.saturating_duration_since(t) >= own_idle)
            && !state.in_use(now)
            && let Some(runner) = state.runner.take()
        {
            state.memory = None;
            self.holds.store(0, std::sync::atomic::Ordering::Relaxed);
            stopped.push(runner);
            bae_render::effect::readiness_lost();
        }
        if !stopped.is_empty() {
            timing!("{}: {} idle runner(s) stopped", self.name, stopped.len());
        }
        stopped
    }

    /// Starts the runners frames are rendered ahead in, up to `pool`, each
    /// on a thread of its own, all at once: a runner that is not ready yet
    /// takes no frame, and the render thread never waits for one to start.
    /// Each renders `warm` first (made only when a runner starts), so one-time
    /// work in the plug-in (a GPU plug-in compiling its pipelines on its first
    /// frame in a process) happens meanwhile rather than on a frame the
    /// render thread waits for.
    fn start_ahead_runners(self: &Arc<Self>, pool: usize, warm: impl FnOnce() -> WarmUp) {
        let mut ahead = self.ahead.lock();
        // They failed, nothing is missing, or the system is short of memory (as
        // for warming runners up): the frames render in the effect's own runner.
        if ahead.off || pool <= ahead.runners + ahead.starting || !room_for_runner() {
            return;
        }
        let (pool, mut turn) = match ONE_BY_ONE {
            true => match STARTS.turn(Instant::now()) {
                Some(turn) => (ahead.runners + ahead.starting + 1, Some(turn)),
                None => return,
            },
            false => (pool, None),
        };
        // Its own runner's first frame tells what one takes.
        let weighs = self.weighs.load(std::sync::atomic::Ordering::Relaxed);
        let charge = weighs.max(64 << 20);
        let held = own_runners_hold() + AHEAD_SLOTS.held();
        let free = free_memory();
        let alive = (ahead.runners + ahead.starting).saturating_sub(ahead.leaving.len());
        let few = few_runners().saturating_sub(alive);
        let more = room_for(charge, free, held, ahead_budget(), few);
        let more = more.min(room_at_work(charge, free, taken_again()));
        if weighs == 0 || more == 0 {
            return;
        }
        let pool = pool.min(ahead.runners + ahead.starting + more);
        // (`more` looked at the budget.)
        let slots = Self::take_ahead_slots(&mut ahead, pool, &AHEAD_SLOTS, u64::MAX, charge);
        if slots == 0 {
            return;
        }
        start_reclaimer();
        let warm = Arc::new(warm());
        for i in 0..slots {
            let plugin = Arc::clone(self);
            let warm = Arc::clone(&warm);
            let pid = Arc::new(std::sync::atomic::AtomicU32::new(0));
            AHEAD_RUNNERS.lock().push(AheadRunner {
                pid: pid.clone(),
                peak: self.peak.clone(),
                rests: self.rests.clone(),
            });
            let process = pid.clone();
            let spawned = std::thread::Builder::new()
                .name("bae-aex-runner-start".into())
                .spawn({
                    let turn = turn.take();
                    move || {
                        let room = || !ONE_BY_ONE || card_has_room();
                        plugin.start_ahead_runner(&warm, &process, room, turn);
                    }
                });
            match spawned {
                Ok(_) => ahead.starting += 1,
                Err(e) => {
                    pid.store(NO_PROCESS, std::sync::atomic::Ordering::Relaxed);
                    tracing::debug!("{}: no runner to render ahead: {e}", self.name);
                    let unused = charge * (slots - i) as u64;
                    ahead.charged -= unused;
                    AHEAD_SLOTS.give(unused);
                    break;
                }
            }
        }
    }

    /// Starts, loads and warms up a runner to render ahead in; ready, it
    /// waits among the idle ones. One that cannot start, or dies warming
    /// up, turns rendering ahead off for the plug-in (as a frame rendered
    /// ahead that fails does), so runners are not started over and over.
    /// `process` is told which it is. Without `room` for it on the graphics card
    /// none is started for a while.
    fn start_ahead_runner(
        &self,
        warm: &WarmUp,
        process: &std::sync::atomic::AtomicU32,
        room: impl Fn() -> bool,
        mut turn: Option<Turn<'_>>,
    ) {
        use std::sync::atomic::Ordering::Relaxed;
        let mut then = |wait| {
            if let Some(turn) = &mut turn {
                turn.then = wait;
            }
        };
        if !room() {
            tracing::info!(
                "{}: no other process, the graphics card has little left",
                self.name
            );
            process.store(NO_PROCESS, Relaxed);
            let mut ahead = self.ahead.lock();
            Self::release_ahead(&mut ahead, &AHEAD_SLOTS);
            ahead.starting -= 1;
            then(CARD_WAIT);
            return;
        }
        let began = Instant::now();
        let started = self.start_runner().and_then(|mut r| {
            process.store(r.pid(), Relaxed);
            r.watch_cpu(bae_platform::process::cpu_time);
            r.load(&self.path, self.effect)?;
            Ok(r)
        });
        let runner = match started {
            Ok(mut runner) => {
                let loaded = Instant::now();
                warm.run(&mut runner);
                timing!(
                    "{}: runner to render ahead started and loaded in {}, warmed up in {}",
                    self.name,
                    ms_between(began, loaded),
                    ms(loaded)
                );
                if !runner.alive() {
                    tracing::debug!("{}: a runner to render ahead died warming up", self.name);
                }
                runner.alive().then_some(runner)
            }
            Err(e) => {
                tracing::debug!("{}: no runner to render ahead: {e}", self.name);
                None
            }
        };
        if runner.is_none() {
            process.store(NO_PROCESS, Relaxed);
        }
        let mut ahead = self.ahead.lock();
        match runner {
            Some(runner) => {
                ahead.starting -= 1;
                then(SETTLED);
                ahead.runners += 1;
                ahead.idle.push(((runner, None), Instant::now()));
            }
            None => {
                ahead.off = true;
                Self::release_ahead(&mut ahead, &AHEAD_SLOTS);
                ahead.starting -= 1;
            }
        }
    }

    /// Gives a frame rendered ahead's runner back (`None`: it died, and
    /// its slot goes back to [`AHEAD_SLOTS`]).
    fn give_back(ahead: &mut Ahead, runner: Option<(Runner, MemoryBuffer)>) {
        match runner {
            Some(r) => ahead.idle.push((r, Instant::now())),
            None => {
                Self::release_ahead(ahead, &AHEAD_SLOTS);
                ahead.runners -= 1;
            }
        }
    }

    /// Discards the frames of `effect` rendered ahead that are not among
    /// `wanted` (comp times), counting them.
    fn drop_unwanted(&self, effect: &PrimPath, wanted: &[Time]) {
        let mut ahead = self.ahead.lock();
        let (stale, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut ahead.frames)
            .into_iter()
            .partition(|f| f.effect == *effect && !wanted.contains(&f.time));
        ahead.frames = keep;
        for f in stale {
            let runner = f.job.join().map_or(None, |(r, ..)| r);
            Self::give_back(&mut ahead, runner);
            ahead.discarded += 1;
            tracing::debug!(
                "{}: frame at {} s rendered ahead was not asked for ({} used, {} discarded)",
                self.name,
                f.time.as_seconds(),
                ahead.used,
                ahead.discarded
            );
        }
    }
}

/// An AE effect in BAE's render graph.
pub struct AexEffect {
    pub(crate) def: EffectDef,
    plugin: std::sync::Arc<Plugin>,
    params: Vec<ParamDescriptor>,
    caps: EffectCaps,
    pub(crate) options_button: Option<String>,
    /// BAE's own of it.
    pub(crate) own: Option<Own>,
    /// What BAE draws in its place.
    pub(crate) ours: Option<Ours>,
    /// Where it is registered.
    pub(crate) registries: Option<bae_plugin::AppEffectRegistries>,
    /// It is what renders the effect now: the plug-in failed.
    gave_up: std::sync::atomic::AtomicBool,
    /// What the plug-in keeps of a new one, once asked ([`dialog::new_state`]).
    new_state: std::sync::OnceLock<Option<Vec<u8>>>,
    /// How far from the frame's (layer seconds) the plug-in asked for the
    /// value of a parameter with an expression while it rendered, by effect
    /// ([`Self::learn_values`]).
    values_off: Mutex<HashMap<PrimPath, Vec<f64>>>,
    /// The same of a small frame before the first ([`Self::try_values`]).
    values_off_first: Mutex<Vec<f64>>,
    /// What it asked about its comp at other times ([`Effect::scene_times`]).
    moments: Mutex<moments::Moments>,
    /// Frames planned again for that, and how often ([`Self::again_with_values`]).
    values_again: Mutex<HashMap<(PrimPath, Time), u32>>,
    /// It read a layer at another time while it drew, without SmartFX and without having
    /// declared that it does.
    read_times: std::sync::atomic::AtomicBool,
    /// What it said of the frames planned last ([`Effect::kept_by`]), newest last.
    said: Mutex<std::collections::VecDeque<Said>>,
    /// The sounds it asked for.
    listening: Mutex<crate::sound::Listening>,
    /// It asked for one ([`Effect::listens`]).
    listens: std::sync::atomic::AtomicBool,
    /// The frames that were planned again for what a comp sounds like.
    asked_comps: Mutex<std::collections::HashSet<(PrimPath, Time)>>,
    /// It was tried for them once ([`Self::try_values`]).
    values_tried: std::sync::atomic::AtomicBool,
}

/// What BAE draws in the place of a plug-in's effect, for the effects that use
/// nothing only the plug-in has (it says which: [`Effect::resolve_alias_by_keys`]).
#[derive(Clone)]
pub(crate) struct Ours {
    pub effect: Arc<dyn Effect>,
    /// An effect of the project has used something of that.
    pub plugin_too: bool,
}

/// The plug-in draws after all, but not on the UI thread, which would wait for it: a
/// frame without the effect, and then the next one elsewhere ([`Effect::may_wait`]).
struct Elsewhere(EffectDef);

impl Effect for Elsewhere {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        _input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        bae_gpu::warm_up::request_redraw();
        Err(bae_render::warming_up(&self.0.name))
    }
}

/// An effect of BAE's that a plug-in takes the place of, for when that fails.
#[derive(Clone)]
pub(crate) struct Own {
    pub registries: bae_plugin::AppEffectRegistries,
    pub effect: bae_app::Entry<dyn Effect>,
    pub def: bae_app::Entry<EffectDef>,
}

impl Own {
    /// What is registered as `id`, unless that is a plug-in's effect: then what
    /// it took the place of.
    pub(crate) fn of(registries: &bae_plugin::AppEffectRegistries, id: &str) -> Option<Self> {
        let effect = registries.effects.snapshot().entry(id)?.clone();
        let def = registries.definitions.snapshot().entry(id)?.clone();
        if def.item().plugin.is_some() {
            return dialog::find(&def.item().match_name)?.own.clone();
        }
        Some(Own {
            registries: registries.clone(),
            effect,
            def,
        })
    }

    /// It is the effect again, for everybody.
    fn comes_back(&self) {
        let (e, d) = (&self.effect, &self.def);
        let effects = &self.registries.effects;
        let back = effects.replace(e.owner().clone(), e.id().clone(), e.item().clone());
        let definitions = &self.registries.definitions;
        let def = definitions.replace(d.owner().clone(), d.id().clone(), d.item().clone());
        if let Some(e) = back.err().or(def.err()) {
            tracing::warn!("{}: {e}", d.id());
        }
    }
}

impl AexEffect {
    /// Registered effects receive idle time and interactive selectors.
    pub(crate) fn track(effect: &Arc<Self>) {
        let mut plugins = PLUGINS.lock();
        plugins.retain(|p| p.strong_count() > 0);
        plugins.push(Arc::downgrade(effect));
    }

    /// The effect `def` (parameters `params`) rendered by `plugin`.
    pub fn new(
        def: EffectDef,
        plugin: std::sync::Arc<Plugin>,
        params: Vec<ParamDescriptor>,
        caps: EffectCaps,
    ) -> Self {
        AexEffect {
            def,
            plugin,
            params,
            caps,
            options_button: None,
            own: None,
            ours: None,
            registries: None,
            gave_up: Default::default(),
            new_state: Default::default(),
            values_off: Mutex::default(),
            moments: Mutex::default(),
            values_off_first: Mutex::default(),
            values_again: Mutex::default(),
            read_times: Default::default(),
            said: Default::default(),
            listening: Default::default(),
            listens: Default::default(),
            asked_comps: Default::default(),
            values_tried: Default::default(),
        }
    }

    /// It again in the registry, with `ours` in its place (`None`: the plug-in draws
    /// everything): viewers take it for another effect and draw their frames anew.
    pub(crate) fn again(&self, ours: Option<Ours>) {
        let Some(registries) = &self.registries else {
            return;
        };
        let mut effect = Self::new(
            self.def.clone(),
            self.plugin.clone(),
            self.params.clone(),
            self.caps,
        );
        effect.options_button = self.options_button.clone();
        effect.own = self.own.clone();
        effect.ours = ours;
        effect.registries = Some(registries.clone());
        let effect = Arc::new(effect);
        Self::track(&effect);
        let id = bae_render::effect::registry_id(&self.def.match_name);
        let owner = bae_app::Owner::plugin(crate::catalog::OWNER);
        if let Err(e) = registries.effects.replace(owner, id.as_ref(), effect) {
            tracing::warn!("{id}: {e}");
        }
    }

    /// Whether an expression drives one of its parameters.
    fn has_expression(params: &EffectParams<'_>) -> bool {
        params.parameter_keys.iter().any(|k| k.expression.is_some())
    }

    /// A frame is planned without what the plug-in would say of it.
    fn without_answer(&self, why: &str) {
        if why != idle::BUSY {
            tracing::warn!("{}: {why}", self.def.name);
        }
    }

    /// Before the first frame with an expression: where the plug-in asks for
    /// values while it renders, from a small frame, so that one has them too.
    fn try_values(&self, params: &EffectParams<'_>) {
        if self
            .values_tried
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let trial = self.warm_up(params, self.depth(params));
        // (It renders a frame of its own into the frame memory.)
        let asked = self.plugin.with_served_input(|runner, _, last| {
            last.forget();
            trial.run(runner);
            Ok(runner.take_asked())
        });
        match asked {
            Ok(asked) => {
                let now = params.time.as_seconds();
                *self.values_off_first.lock() = asked.iter().map(|t| t - now).collect();
            }
            Err(e) if e == idle::BUSY => {
                self.values_tried
                    .store(false, std::sync::atomic::Ordering::Relaxed);
            }
            Err(_) => {}
        }
    }

    /// The plug-in asked `effect` for the values of parameters with expressions at
    /// `times` (layer seconds) while it rendered the frame at `now`, and did not get them
    /// all: from now on frames get them at the times as far from theirs.
    fn learn_values(&self, effect: &PrimPath, now: f64, times: &[f64]) {
        if times.is_empty() {
            return;
        }
        let mut all = self.values_off.lock();
        let off = all.entry(effect.clone()).or_default();
        // What it asked for with other settings goes in time.
        if off.len() > times.len().max(64) {
            off.clear();
        }
        off.extend(times.iter().map(|t| t - now));
        off.sort_unstable_by(f64::total_cmp);
        off.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    }

    /// [`Self::learn_values`] of `effect`, from its frames or the first small one.
    fn learned_values(&self, effect: &PrimPath) -> Vec<f64> {
        let all = self.values_off.lock();
        let own = all.get(effect).cloned();
        own.unwrap_or_else(|| self.values_off_first.lock().clone())
    }

    /// Whether the frame is to be planned again: its plug-in asked for the values of
    /// parameters with expressions at `times`, and got wrong ones for some. After
    /// [`MOST_VALUE_ROUNDS`] the frame stays, and says so.
    fn again_with_values(&self, params: &EffectParams<'_>, times: &[f64]) -> bool {
        let frame = (params.effect.path.clone(), params.time);
        let mut again = self.values_again.lock();
        if times.is_empty() {
            again.remove(&frame);
            return false;
        }
        self.learn_values(&frame.0, params.time.as_seconds(), times);
        // (Only those that never came are left in it.)
        if again.len() > 1000 {
            again.clear();
        }
        let rounds = again.entry(frame).or_default();
        *rounds += 1;
        if *rounds <= MOST_VALUE_ROUNDS {
            return true;
        }
        *rounds = MOST_VALUE_ROUNDS;
        let why = "it asked for an animated parameter at other times in every try: \
                   some values are of the nearest time";
        tracing::warn!("{}: {why}", self.def.name);
        bae_render::effect::effect_failed(&self.def.name, why);
        false
    }

    /// The parameter values at this frame, in the plug-in's order; points in
    /// AE's downsampled layer pixels (`s` layer pixels each, 2 at half
    /// resolution). A value BAE does not have keeps the plug-in's own.
    fn values(&self, params: &EffectParams<'_>, s: f64) -> Vec<ParamValue> {
        self.params
            .iter()
            .map(|p| Self::value(params, p, self.stored(params, p), s))
            .collect()
    }

    /// What the project has for `p`: an old one under the id BAE gave it
    /// before, until `effect.renumber_params` has run (never on a project
    /// that is only linked to).
    fn stored<'a>(&self, params: &'a EffectParams<'_>, p: &ParamDescriptor) -> Option<&'a Value> {
        let former = p
            .former_id
            .filter(|id| self.params.iter().all(|q| q.disk_id != *id));
        former
            .and_then(|id| params.value(id.0))
            .or_else(|| params.value(p.disk_id.0))
    }

    /// What the plug-in is told besides values and pixels: its parameters
    /// over time, its comp and its layer's masks.
    fn context(&self, params: &EffectParams<'_>) -> FrameContext {
        FrameContext {
            animation: self.animation(params),
            comp: params.comp.map(|c| comp_info(c, params.scale)),
            masks: masks(params),
            same: Vec::new(),
            apart: self.own_layers(params).iter().map(|(i, _)| *i).collect(),
            kept: Self::kept(params),
            shutter: (params.motion_blur).then_some([params.shutter_angle, params.shutter_phase]),
            sounds: Vec::new(),
            ahead: false,
            place: Self::own_place(params).map(|(_, place)| place),
            beside: Self::beside(params),
            ocio: params.ocio.map(ocio_names),
            masks_move: params.masks_move,
            moments: params
                .moments
                .iter()
                .map(|m| self.moment(params, m))
                .collect(),
        }
    }

    /// The comp at another time, for a plug-in that asked about it.
    fn moment(
        &self,
        params: &EffectParams<'_>,
        m: &bae_render::effect::Moment,
    ) -> bae_aex_host::ipc::Moment {
        let mut layers = self.comp_layers(params, &m.layers, true);
        for l in &mut layers {
            // (They are of all times, and the frame's own has them.)
            (l.keys, l.definitions) = (None, Vec::new());
        }
        bae_aex_host::ipc::Moment {
            time: m.time.as_seconds(),
            layers,
            masks: (1..).zip(&m.masks).map(mask_path).collect(),
        }
    }

    /// Whether the frame is to be planned again: its plug-in asked what the comp is at
    /// `times`, and was told of the frame's. After some tries the frame stays, and says so.
    fn again_with_moments(&self, params: &EffectParams<'_>, times: &[f64]) -> bool {
        let now = params.comp_time.as_seconds();
        let mut moments = self.moments.lock();
        moments
            .again(&params.effect.path, now, times)
            .unwrap_or_else(|| {
                let why = "it asked what the comp is at other times in every try: \
                           some of it is as in the frame";
                tracing::warn!("{}: {why}", self.def.name);
                bae_render::effect::effect_failed(&self.def.name, why);
                false
            })
    }

    /// The effect's layer in its comp, and which of the layer's effects it is.
    fn own_place<'a>(
        params: &EffectParams<'a>,
    ) -> Option<(&'a bae_render::effect::SceneLayer, u32)> {
        params.comp_layers.iter().find_map(|l| {
            let at = l
                .effects
                .iter()
                .position(|(path, _)| *path == params.effect.path)?;
            Some((l, at as u32))
        })
    }

    /// The effects on its layer as the plug-ins they are would get them, once the plug-in
    /// called one ([`LayerDetail::Effects`]).
    fn beside(params: &EffectParams<'_>) -> Vec<bae_aex_host::ipc::BesideEffect> {
        let given = Self::own_place(params).and_then(|(layer, _)| layer.given.as_ref());
        let given = given.map_or(&[][..], |g| g);
        let one = |g: &bae_render::effect::GivenEffect| {
            let Some(other) = dialog::find(&g.effect.effect) else {
                return Default::default();
            };
            let params = EffectParams {
                effect: &g.effect,
                parameter_keys: &g.keys,
                parameter_samples: &[],
                seed: EffectParams::new(&g.effect).seed,
                ..*params
            };
            bae_aex_host::ipc::BesideEffect {
                plugin: Some((other.plugin.path.clone(), other.plugin.effect)),
                instance: params.seed,
                values: other.values(&params, 1.0 / params.scale),
                params: other.animation(&params).params,
                kept: Self::kept(&params),
            }
        };
        given.iter().map(one).collect()
    }

    /// Whether arbitrary data is between two keyframes now: the plug-in says
    /// what it is there.
    fn data_moves(&self, params: &EffectParams<'_>) -> bool {
        let data = self.params.iter().filter(|p| {
            matches!(p.kind, ParamKind::ArbitraryData { .. }) && !p.flags.cannot_interp
        });
        data.filter_map(|p| params.parameter_keys.iter().find(|k| k.id == p.disk_id.0))
            .any(|k| {
                let next = k.keys.partition_point(|key| key.time <= params.time);
                next > 0 && next < k.keys.len() && !k.keys[next - 1].hold()
            })
    }

    /// What the plug-in keeps of the effect besides its parameters.
    fn kept(params: &EffectParams<'_>) -> Kept {
        match params.value(bae_model::effect::STATE_PARAM) {
            Some(Value::Bytes(data)) => Kept::new(data.to_vec()),
            _ => Kept::default(),
        }
    }

    /// The parameters over time (AE's Param Utils suite): the document
    /// state and the animated ones' keyframes, valued as [`Self::values`].
    fn animation(&self, params: &EffectParams<'_>) -> Animation {
        let s = 1.0 / params.scale;
        Animation {
            document: params.document,
            params: params
                .parameter_keys
                .iter()
                .filter_map(|k| {
                    let index = self.params.iter().position(|p| p.disk_id.0 == k.id)?;
                    let p = &self.params[index];
                    let layer = matches!(p.kind, ParamKind::Layer { .. });
                    Some(ParamKeys {
                        param: index as u32,
                        keys: k
                            .keys
                            .iter()
                            .map(|key| ParamKey {
                                time: key.time.as_seconds(),
                                value: Self::value(params, p, Some(&key.keyframe.value), s),
                                hold: key.hold(),
                            })
                            .collect(),
                        expression: k.expression.clone(),
                        samples: match k.expression {
                            Some(_) => Self::samples(params, p, k.id, s),
                            None => Vec::new(),
                        },
                        curve: (!layer).then(|| ParamCurve {
                            keys: k
                                .keys
                                .iter()
                                .map(|key| (key.time, key.keyframe.clone()))
                                .collect(),
                            spatial: k.spatial,
                            s,
                        }),
                    })
                })
                .collect(),
        }
    }

    /// Parameter `p`'s values at the times of [`Effect::parameter_times`].
    fn samples(
        params: &EffectParams<'_>,
        p: &ParamDescriptor,
        id: u32,
        s: f64,
    ) -> Vec<(f64, ParamValue)> {
        params
            .parameter_samples
            .iter()
            .filter_map(|sample| {
                let (_, value) = sample.values.iter().find(|(i, _)| *i == id)?;
                let value = Self::value(params, p, Some(value), s);
                Some((sample.time.as_seconds(), value))
            })
            .collect()
    }

    /// A parameter's value as the plug-in gets it (`s`: layer pixels per
    /// BAE pixel at the render scale).
    fn value(
        params: &EffectParams<'_>,
        p: &ParamDescriptor,
        value: Option<&Value>,
        s: f64,
    ) -> ParamValue {
        match (&p.kind, value) {
            (ParamKind::Layer { .. }, Some(Value::PrimRef(layer))) => {
                ParamValue::Layer(ae_layer_id(params.comp_layers, layer))
            }
            // Set to None: no layer (0), not the parameter's default.
            (ParamKind::Layer { .. }, Some(Value::String(_))) => ParamValue::Layer(0),
            (ParamKind::Path { .. }, Some(Value::PrimRef(mask))) => {
                let at = params.mask_paths.iter().position(|m| m.path == *mask);
                ParamValue::Mask(at.map_or(0, |at| at as u32 + 1))
            }
            (ParamKind::Path { .. }, _) => ParamValue::Mask(0),
            (kind, Some(v)) => ParamValue::of(kind, v, s).unwrap_or(ParamValue::None),
            // A point without a stored value (an instance from before its
            // default was stored): its default on the layer, as AE places it.
            (kind, None) => {
                let b = params.layer_bounds;
                let bounds = [b.x0, b.y0, b.x1, b.y1].map(f64::from);
                ParamValue::default_point(kind, bounds, s).unwrap_or(ParamValue::None)
            }
        }
    }

    /// The project's depth, or the deepest below it the plug-in renders
    /// (float needs SmartFX).
    fn depth(&self, params: &EffectParams<'_>) -> Depth {
        if params.float && self.caps.float_color && self.caps.smart_render {
            Depth::Float
        } else if (params.float || params.sixteen_bpc) && self.caps.deep_color {
            Depth::Sixteen
        } else {
            Depth::Eight
        }
    }

    /// Where the effect's layer is in its comp.
    fn layer(params: &EffectParams<'_>) -> LayerInfo {
        let stretch = params.layer_time_scale;
        LayerInfo {
            start: params.comp_time.as_seconds() - params.time.as_seconds() * stretch,
            in_point: params.layer_in.as_seconds(),
            out_point: params.layer_out.as_seconds(),
            stretch,
            draft: params.layer_draft,
            pixel_aspect: params.layer_pixel_aspect,
            duration: match params.layer_duration.as_seconds() {
                0.0 => (params.layer_out - params.layer_in).as_seconds() / stretch.abs(),
                known => known,
            },
            adjustment: params.layer_adjustment,
            three_d: params.layer_3d,
            solid: params.layer_solid,
            bounds: [
                f64::from(params.layer_bounds.x0),
                f64::from(params.layer_bounds.y0),
                f64::from(params.layer_bounds.x1),
                f64::from(params.layer_bounds.y1),
            ],
            comp_background: [0, 1, 2].map(|i| f64::from(params.comp_background[i])),
            // Without a comp (an effect rendered on its own) the layer is
            // the comp.
            to_world: Some(
                params
                    .scene
                    .map_or(IDENTITY, |s| s.world.to_cols_array_2d()),
            ),
            kind: kind_of(params.layer_kind),
            id: params
                .effect
                .path
                .parent()
                .and_then(|p| p.parent())
                .as_ref()
                .map_or(0, |l| ae_layer_id(params.comp_layers, l)),
        }
    }

    /// Layer controls bound to a layer other than the effect's own.
    fn layer_inputs<'a>(
        &'a self,
        effect: &'a bae_render::RenderEffect,
    ) -> impl Iterator<Item = (u32, &'a PrimPath)> {
        let own = effect.path.parent().and_then(|p| p.parent());
        self.params
            .iter()
            .filter(|p| matches!(p.kind, ParamKind::Layer { .. }))
            .filter_map(move |p| match effect.param(p.disk_id.0) {
                Some(Value::PrimRef(layer)) if Some(layer) != own.as_ref() => {
                    Some((p.index, layer))
                }
                _ => None,
            })
    }

    /// What the layers sound like that the plug-in asks for.
    fn listen(
        &self,
        params: &EffectParams<'_>,
        asks: &[SoundAsk],
    ) -> Result<Vec<Sound>, RunnerError> {
        let layer_of = |index| {
            let p = self.params.iter().find(|p| p.index == index)?;
            params.value(p.disk_id.0)?.as_prim_ref().cloned()
        };
        // Once for each frame.
        let again = || {
            let mut asked = self.asked_comps.lock();
            if asked.len() >= 1024 {
                asked.clear();
            }
            asked.insert((params.effect.path.clone(), params.comp_time))
        };
        crate::sound::listen(params, asks, layer_of, again)
    }

    /// How much of the layer layer parameter `index` is set to the plug-in gets: what the
    /// menu beside it says, its source at first (AE).
    fn stage_of(&self, params: &EffectParams<'_>, index: u32) -> LayerStage {
        let param = self.params.iter().find(|p| p.index == index);
        let menu = param.map(|p| bae_model::effect::layer_stage_id(p.disk_id.0));
        match menu.and_then(|id| params.popup(id)) {
            Some(2) => LayerStage::Masks,
            Some(3) => LayerStage::EffectsAndMasks,
            _ => LayerStage::Source,
        }
    }

    fn param_layers(&self, params: &EffectParams<'_>) -> Vec<(u32, LayerDependency)> {
        self.layer_inputs(params.effect)
            .map(|(index, layer)| {
                (
                    index,
                    LayerDependency {
                        layer: layer.clone(),
                        time: params.comp_time,
                        stage: self.stage_of(params, index),
                    },
                )
            })
            .collect()
    }

    /// The layer parameters on the effect's own layer that get another picture than its
    /// input: the layer as the menu beside them says, never with effects (AE 26.2.1).
    fn own_layers(&self, params: &EffectParams<'_>) -> Vec<(u32, LayerDependency)> {
        let effect = params.effect;
        let Some(own) = effect.path.parent().and_then(|p| p.parent()) else {
            return Vec::new();
        };
        let after_others = Self::own_place(params).is_some_and(|(_, place)| place > 0);
        let masked = params
            .mask_paths
            .iter()
            .any(|m| m.mode != bae_render::MaskMode::None);
        if !after_others && (!masked || params.layer_adjustment) {
            return Vec::new();
        }
        let is_own = |p: &&ParamDescriptor| match (&p.kind, effect.param(p.disk_id.0)) {
            (ParamKind::Layer { .. }, Some(Value::PrimRef(layer))) => *layer == own,
            (ParamKind::Layer { default_self }, None) => *default_self,
            _ => false,
        };
        let gets = self.params.iter().filter(is_own).map(|p| {
            let stage = self.stage_of(params, p.index);
            let dep = LayerDependency {
                layer: own.clone(),
                time: params.comp_time,
                stage,
            };
            (p.index, dep)
        });
        gets.filter(|(_, d)| after_others || d.stage == LayerStage::Source)
            .collect()
    }

    /// Whether the plug-in may read layers at other times: with SmartFX, or without it
    /// when it declared that, or did.
    fn reads_times(&self) -> bool {
        self.caps.smart_render
            || self.caps.wide_time_input
            || self.read_times.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether the plug-in says how large its picture is: with SmartFX, or without it
    /// when it declared that it makes a larger or a smaller one.
    fn says_size(&self) -> bool {
        self.caps.smart_render || self.caps.expands_buffer || self.caps.shrinks_buffer
    }

    /// [`EffectParams::asked`], `s` layer pixels to a texel.
    fn asked(params: &EffectParams<'_>, s: f64) -> Option<Rect> {
        let a = roi_at_input_scale(params.asked?, params.scale, s);
        Some(Rect {
            left: a.x0,
            top: a.y0,
            right: a.x1,
            bottom: a.y1,
        })
    }

    fn at(params: &EffectParams<'_>) -> FrameTime {
        let ([scale, step], stretch) = (ae_time_base(params.frame_rate), params.layer_time_scale);
        // A frame is `step`, whatever becomes of 1000/1001.
        let rate = f64::from(params.frame_rate.num) / f64::from(params.frame_rate.den.max(1));
        let mut seconds = params.time.as_seconds();
        if stretch == 1.0 {
            return FrameTime {
                time: (seconds * rate * f64::from(step)).round() as i32,
                step: step as i32,
                scale,
            };
        }
        let [scale, step] = stretched([scale, step], stretch);
        if stretch < 0.0 {
            seconds -= bae_aex_host::ipc::BACKWARDS;
        }
        FrameTime {
            time: (seconds * f64::from(scale)).round() as i32,
            step: if stretch < 0.0 {
                -(step as i32)
            } else {
                step as i32
            },
            scale,
        }
    }

    /// The whole layer, in its pixels at the render scale.
    fn whole_input(params: &EffectParams<'_>) -> IRect {
        let (s, b) = (params.scale, params.layer_bounds);
        IRect::new(
            (f64::from(b.x0) * s).floor() as i32,
            (f64::from(b.y0) * s).floor() as i32,
            (f64::from(b.x1) * s).ceil() as i32,
            (f64::from(b.y1) * s).ceil() as i32,
        )
    }

    /// SMART_PRE_RENDER for all of `input` (layer pixels at the render
    /// scale): what the output covers and the layers at other times the
    /// plug-in asks for.
    fn pre_render(
        &self,
        params: &EffectParams<'_>,
        input: IRect,
        asked: Option<IRect>,
    ) -> Result<PreRendered, String> {
        let frame = Frame {
            width: input.width(),
            height: input.height(),
            origin: [input.x0, input.y0],
            depth: self.depth(params),
            scale: params.scale,
            output: asked.map_or(Rect::default(), |r| Rect {
                left: r.x0,
                top: r.y0,
                right: r.x1,
                bottom: r.y1,
            }),
            asked: Self::asked(params, 1.0 / params.scale),
            layer: Self::layer(params),
            linear: params.linear,
        };
        let values = self.values(params, 1.0 / params.scale);
        let asked_at = Instant::now();
        let pre = self.plugin.excess.keep_from(params, input, || {
            self.plugin.with_runner(|r| {
                r.bounds(
                    params.seed,
                    Self::at(params),
                    &values,
                    frame,
                    &self.comp(params, true),
                    &self.context(params),
                )
            })
        });
        timing!(
            "{}: pre-render at {} s in {}",
            self.def.name,
            params.comp_time.as_seconds(),
            ms(asked_at)
        );
        if let Ok(pre) = &pre {
            self.hear(params, pre);
        }
        pre
    }

    /// Keeps what the plug-in said of whether the frame's picture is another one.
    fn hear(&self, params: &EffectParams<'_>, pre: &PreRendered) {
        if !self.says_when() {
            return;
        }
        let mut said = self.said.lock();
        let of = Said::of(params);
        said.retain(|s| s.of != of);
        if said.len() == Said::MOST {
            said.pop_front();
        }
        said.push_back(Said {
            of,
            varies: match pre.varies {
                // (Its other times are the plug-in's to ask for, by themselves.)
                Some(varies) => {
                    varies || self.caps.automatic_wide_time_input && !self.caps.wide_time_input
                }
                None => self.goes_by_time(),
            },
            mixed: pre.mixed,
        });
    }

    /// It tells frames apart in its pre-render: by what it mixes in, or by whether it
    /// varies as its parameters are.
    fn says_when(&self) -> bool {
        self.caps.smart_render && (self.caps.mix_guid_dependencies || self.caps.query_dynamic_flags)
    }

    /// Its pictures go by the time itself, as it said when it was set up.
    fn goes_by_time(&self) -> bool {
        self.caps.non_param_vary || self.caps.wide_time_input || self.caps.automatic_wide_time_input
    }

    /// What else than the plug-in's word makes the pictures of an effect go by the time.
    /// Data of its own changes between keyframes too, where BAE has only the first one's.
    fn moves(&self, params: &EffectParams<'_>) -> bool {
        self.data_moves(params) || self.listening.lock().any(&params.effect.path)
    }

    /// The layers of the effect's comp, as AEGP's layer queries see them;
    /// `placed`: with where they are (not for a frame rendered ahead of a plug-in that never
    /// asked about layers: they are as now).
    fn comp(&self, params: &EffectParams<'_>, placed: bool) -> CompList {
        let time = params.comp_time.as_seconds();
        let new = || {
            let layers = self.comp_layers(params, params.comp_layers, placed);
            CompList::new(layers, time)
        };
        let Some(table) = params.comp_table else {
            return new();
        };
        let registries = self.registries.as_ref();
        let of = (
            registries.map_or(0, |r| Arc::as_ptr(&r.definitions) as usize),
            placed,
            params.comp_time,
            params.scale.to_bits(),
        );
        let mut lists = LISTS.lock();
        let same =
            |(other, of_other, _): &(Arc<[_]>, _, _)| Arc::ptr_eq(other, table) && *of_other == of;
        if let Some((_, _, list)) = lists.iter().rev().find(|l| same(l)) {
            return list.clone();
        }
        drop(lists);
        let list = new();
        lists = LISTS.lock();
        if lists.len() == LISTS_KEPT {
            lists.pop_front();
        }
        lists.push_back((table.clone(), of, list.clone()));
        list
    }

    /// [`Self::comp`] of the `layers` of a comp.
    fn comp_layers(
        &self,
        params: &EffectParams<'_>,
        layers: &[bae_render::effect::SceneLayer],
        placed: bool,
    ) -> Vec<CompLayer> {
        let one = |l: &bae_render::effect::SceneLayer| {
            let mut definitions = Vec::new();
            let tree = l.tree.as_deref().map(|t| {
                let kind = l.facts.as_deref().map_or("", |f| f.kind.as_str());
                let definition = |name: &str| {
                    let registry = &self.registries.as_ref()?.definitions;
                    registry.get(&bae_render::effect::registry_id(name))
                };
                let id = |layer: &PrimPath| ae_layer_id(layers, layer);
                let (tree, effects) = crate::tree::stream_tree(kind, t, &definition, &id);
                definitions = effects;
                Arc::new(tree)
            });
            CompLayer {
                id: l.ae_id.unwrap_or_else(|| layer_id(&l.path)),
                start: l.start_time.as_seconds(),
                in_point: l.in_point.as_seconds(),
                out_point: l.out_point.as_seconds(),
                stretch: l.time_scale,
                adjustment: l.adjustment,
                three_d: l.three_d,
                kind: match l.facts.as_deref().map(|f| f.kind.as_str()) {
                    Some("camera") => LayerKind::Camera,
                    Some("light") => LayerKind::Light,
                    _ => kind_of(l.kind),
                },
                to_world: placed.then(|| l.world.to_cols_array_2d()),
                effects: l.effects.iter().map(|(_, e)| e.clone()).collect(),
                streams: l.properties.iter().filter_map(layer_stream).collect(),
                keys: l.curves.as_deref().map(key_set),
                facts: l.facts.as_deref().map(|f| layer_facts(layers, l, f)),
                tree,
                definitions,
                text_outlines: l
                    .text_outlines
                    .iter()
                    .flat_map(|paths| paths.iter().map(crate::tree::outline))
                    .collect(),
                nested: l.nested.as_ref().map(|n| NestedComp {
                    info: comp_info(&n.comp, params.scale),
                    time: n.time.as_seconds(),
                    layers: self.comp_layers(params, &n.layers, placed),
                }),
            }
        };
        layers.iter().map(one).collect()
    }

    /// What BAE renders for a layer render the plug-in asks for: the
    /// layer with its masks and first effects at that comp time. Nothing for a
    /// collapsed comp without effects (AE 26.2.1 has no pixels for it).
    fn render_dependency(params: &EffectParams<'_>, r: LayerRender) -> Option<LayerDependency> {
        let layer = params
            .comp_layers
            .iter()
            .find(|l| l.ae_id.unwrap_or_else(|| layer_id(&l.path)) == r.layer)?;
        let stage = match layer.effects.get(r.effects as usize) {
            Some((effect, _)) => LayerStage::BeforeEffect {
                effect: effect.clone(),
                native_motion_blur: true,
            },
            None => {
                let shows_comp = |f: &bae_render::effect::LayerFacts| {
                    f.collapse && f.source.as_ref().is_some_and(|s| s.kind == "comp")
                };
                if layer.effects.is_empty() && layer.facts.as_deref().is_some_and(shows_comp) {
                    return None;
                }
                LayerStage::Rendered
            }
        };
        Some(LayerDependency {
            layer: layer.path.clone(),
            time: Time::from_seconds(r.time.seconds()),
            stage,
        })
    }

    /// At layer time `t`: the layer that layer parameter `param` is set to, or
    /// (0) the effect's own before it.
    fn layer_at(
        &self,
        params: &EffectParams<'_>,
        (param, t): (u32, LayerTime),
    ) -> Option<LayerDependency> {
        let time = Time::from_seconds(
            params.comp_time.as_seconds()
                + (t.seconds() - params.time.as_seconds()) * params.layer_time_scale,
        );
        if param == 0 {
            let layer = params.effect.path.parent()?.parent()?;
            let effect = params.effect.path.clone();
            return Some(LayerDependency::before_effect(layer, time, effect));
        }
        let mut layers = self.param_layers(params).into_iter();
        let mut own = self.own_layers(params).into_iter();
        let (_, now) =
            (layers.find(|(p, _)| *p == param)).or_else(|| own.find(|(p, _)| *p == param))?;
        Some(LayerDependency { time, ..now })
    }

    /// Bytes of one frame's input and output (the layer at the render
    /// scale).
    fn frame_bytes(&self, params: &EffectParams<'_>) -> usize {
        let b = params.layer_bounds;
        let side = |v: u32| (f64::from(v) * params.scale).ceil() as usize;
        2 * side(b.width()) * side(b.height()) * self.depth(params).pixel_bytes()
    }

    /// The comp times to render ahead from this frame (export, RAM
    /// preview): for an MFR-safe plug-in in the rendered comp, the next
    /// ones its other runners can take that are not rendering yet.
    fn ahead_times(&self, params: &EffectParams<'_>) -> Vec<Time> {
        if !self.renders_ahead(params) {
            return Vec::new();
        }
        let (of, now) = (self.of(params), params.comp_time);
        let two = |next: &Time| TRIAL.lock().wants_two(&of, now, *next);
        // (By the frame's number: a preview plans frames before those ahead of them are
        // rendered.)
        let every_other = |next: &Time| place(now, *next, 2) == 0;
        let turn = match (self.at_once(params), params.ahead.first()) {
            (Some(AtOnce::Many), _) => None,
            (Some(_), next) => Some(next.is_some_and(every_other)),
            (None, next) => Some(next.is_some_and(two)),
        };
        let ahead = self.plugin.ahead.lock();
        if ahead.off {
            return Vec::new();
        }
        // As many as there are runners for: the others would be drawn up to
        // this effect for nothing.
        let runners = (ahead.runners + ahead.starting).saturating_sub(ahead.leaving.len());
        let runners = match turn {
            None => runners,
            // One beside this frame, or none.
            Some(turn) => runners.min(usize::from(turn)),
        };
        params
            .ahead
            .iter()
            .take(runners)
            .filter(|t| {
                !ahead
                    .frames
                    .iter()
                    .any(|f| f.effect == params.effect.path && f.time == **t)
            })
            .copied()
            .collect()
    }

    /// Its frames, for [`TRIAL`].
    fn of(&self, params: &EffectParams<'_>) -> Of {
        let b = params.layer_bounds;
        let pixels = f64::from(b.width()) * f64::from(b.height()) * params.scale.powi(2);
        Of {
            plugin: self.plugin.match_name.clone(),
            effect: params.effect.path.clone(),
            size: size_of(pixels as u64),
        }
    }

    /// What was found out about several runners for frames like this one, if
    /// anything was.
    fn found(&self, params: &EffectParams<'_>) -> Option<Found> {
        let (plugin, with) = (&self.plugin, self.plugin.with.get()?);
        plugin
            .learned
            .several(&plugin.match_name, with, self.of(params).size)
    }

    /// How many frames to render at once; `None`: that is still to be found out.
    fn at_once(&self, params: &EffectParams<'_>) -> Option<AtOnce> {
        if std::env::var_os(RUNNERS_ENV).is_some() {
            return Some(AtOnce::Many);
        }
        self.found(params).map(|found| found.at_once)
    }

    /// Its own runner rendered this frame at `span`: how long frames take is what
    /// tells whether several runners are worth it.
    fn note_own(&self, gpu: &bae_gpu::GpuContext, params: &EffectParams<'_>, span: Span) {
        use std::sync::atomic::Ordering::Relaxed;
        let plugin = &self.plugin;
        let took = span.1 - span.0;
        let cheap = (took.as_micros() / CHEAP.as_micros()).min(100);
        plugin.took.fetch_add(cheap as u32, Relaxed);
        let with = plugin.with.get_or_init(|| {
            let (len, modified) = crate::catalog::stamp(&plugin.path);
            let card = gpu.adapter_info();
            format!("{len} {modified} {} {}", card.name, card.driver_info)
        });
        if params.aside || !self.can_render_ahead(params) {
            return;
        }
        let of = self.of(params);
        let learn = |found| {
            plugin
                .learned
                .learn_several(&plugin.match_name, with, of.size, found);
        };
        match self.at_once(params) {
            Some(AtOnce::Many) => {}
            Some(_) => {
                let found = self.found(params);
                let mut dearer = plugin.dearer.lock();
                if found.is_some_and(|found| dearer.again(&of.effect, found, took)) {
                    learn(None);
                }
            }
            None => {
                let ahead = plugin.ahead.lock();
                let beside = ahead.frames.iter().any(|f| f.effect == of.effect);
                drop(ahead);
                let mut trial = TRIAL.lock();
                if beside {
                    trial.beside(&of, span);
                } else if let Some(found) = trial.alone(&of, span) {
                    tracing::info!(
                        "{}: frames rendered at once from now on: {:?} (two are {:.2} times the \
                         frames of one, which takes {:.1} ms)",
                        plugin.name,
                        found.at_once,
                        found.times,
                        found.ms
                    );
                    learn(Some(found));
                }
            }
        }
    }

    /// Whether it renders the frames that come next with this one.
    fn renders_ahead(&self, params: &EffectParams<'_>) -> bool {
        self.can_render_ahead(params)
            && self.at_once(params) != Some(AtOnce::One)
            && !TRIAL.lock().has_other(&self.of(params))
    }

    /// Whether it may.
    fn can_render_ahead(&self, params: &EffectParams<'_>) -> bool {
        // Frames rendered ahead carry no other layers.
        // A plug-in on the GPU renders in one runner: each runner would hold
        // a device context of its own (600 MiB under CUDA) for a GPU that is
        // busy anyway.
        let on_gpu = self.caps.gpu_render_f32
            && self.depth(params) == Depth::Float
            && bae_aex_host::gpu_enabled();
        self.caps.threaded_rendering
            && !on_gpu
            && !self.listening.lock().any(&params.effect.path)
            && !params.ahead.is_empty()
            && params.translated_values.is_none()
            && self.layer_inputs(params.effect).next().is_none()
            // Nor the comp at other times.
            && !self.moments.lock().any(&params.effect.path)
            // Nor other values of parameters with expressions.
            && (!Self::has_expression(params)
                || self.learned_values(&params.effect.path).is_empty())
    }

    /// The frame runners started to render ahead render first: this
    /// frame's parameters and comp on a small ramp.
    fn warm_up(&self, params: &EffectParams<'_>, depth: Depth) -> WarmUp {
        let side = WARM_UP_SIDE;
        WarmUp {
            at: Self::at(params),
            values: self.values(params, 1.0 / params.scale),
            frame: Frame {
                width: side,
                height: side,
                origin: [0, 0],
                depth,
                scale: params.scale,
                output: Rect::sized(side, side),
                asked: None,
                layer: Self::layer(params),
                linear: params.linear,
            },
            comp: self.comp(params, false),
            context: self.context(params),
        }
    }

    /// The layer before this effect at comp time `t`.
    fn before_at(params: &EffectParams<'_>, t: Time) -> Option<LayerDependency> {
        let layer = params.effect.path.parent()?.parent()?;
        Some(LayerDependency::before_effect(
            layer,
            t,
            params.effect.path.clone(),
        ))
    }

    /// Starts the frames to render ahead ([`Self::ahead_times`]) in runners
    /// of their own: the layer before this effect at each time (BAE
    /// rendered it first) with the parameters there. `output_roi`: what is needed of this
    /// one.
    fn render_ahead(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        depth: Depth,
        output_roi: IRect,
    ) -> Result<(), String> {
        if params.aside {
            // (The rendered comp's own frames say which are wanted.)
            return Ok(());
        }
        let mut window = params.ahead.to_vec();
        window.push(params.comp_time);
        self.plugin.drop_unwanted(&params.effect.path, &window);
        let at_once = self.at_once(params);
        // Its frames take long enough for another process to matter.
        let slow = self.plugin.took.load(std::sync::atomic::Ordering::Relaxed) > 1
            || std::env::var_os(RUNNERS_ENV).is_some();
        if (slow || at_once.is_some())
            && self.can_render_ahead(params)
            && !self.plugin.ahead.lock().off
        {
            TRIAL.lock().frame(&self.of(params), at_once.is_some());
        }
        let times = self.ahead_times(params);
        if slow && self.renders_ahead(params) {
            let pool = pool_size(self.frame_bytes(params)) - 1;
            let pool = match at_once {
                Some(AtOnce::Many) => pool,
                _ => pool.min(1),
            };
            self.plugin
                .start_ahead_runners(pool, || self.warm_up(params, depth));
        }
        if times.is_empty() {
            return Ok(());
        }
        let passes = FramePasses::get(ctx.gpu);
        // Each frame's input goes into its runner's frame memory on the GPU;
        // the runners start once all of it is there.
        let mut started = Vec::new();
        for t in times {
            let image = Self::before_at(params, t).and_then(|d| ctx.effect_layer(&d).cloned());
            let Some(i) = params.history.iter().position(|(h, _)| *h == t) else {
                continue;
            };
            let Some(image) = image else {
                continue;
            };
            let then = params.history_at.get(i);
            let asked = then.and_then(|then| then.asked);
            if self.caps.smart_render && params.asked.is_some() && asked.is_none() {
                // Nobody knows what it will be asked for.
                continue;
            }
            let sample = &params.history[i].1;
            // Where the layer is then (AEGP_GetLayerToWorldXform).
            let scene = match (params.scene, then) {
                (Some(s), Some(then)) => Some(EffectScene {
                    world: then.world,
                    ..s.clone()
                }),
                (Some(_), None) => continue,
                (None, _) => None,
            };
            let texels = image.texel_size();
            if texels.contains(&0) {
                continue;
            }
            let (origin, [w, h]) = self.world(params, &image);
            let step = (t.flicks() - params.comp_time.flicks()) as f64 / params.layer_time_scale;
            let p = EffectParams {
                effect: sample,
                time: Time::from_flicks(params.time.flicks() + step.round() as i64),
                comp_time: t,
                scene: scene.as_ref(),
                asked,
                mask_paths: then.map_or(params.mask_paths, |then| &then.masks),
                comp_layers: then
                    .and_then(|then| then.layers.as_deref())
                    .unwrap_or(params.comp_layers),
                comp_table: then
                    .and_then(|then| then.layers.as_ref())
                    .or(params.comp_table),
                ..*params
            };
            // Whether it can be told what the layers are then, the camera too.
            let told = then.is_some_and(|then| then.layers.is_some());
            let s = image.pixel_scale;
            let input = IRect::new(
                origin[0],
                origin[1],
                origin[0] + w as i32,
                origin[1] + h as i32,
            );
            let out = if self.says_size() || self.reads_times() {
                match self.pre_render(&p, input, None) {
                    Ok(pre)
                        if pre.times.is_empty()
                            && pre.renders.is_empty()
                            && pre.values_at.is_empty() =>
                    {
                        let b = pre.bounds;
                        let all = IRect::new(b.left, b.top, b.right, b.bottom);
                        let at_input = |r| roi_at_input_scale(r, params.scale, s);
                        let (asked, now) = (p.asked.map(at_input), at_input(output_roi));
                        match ahead_output(all, asked, now, self.caps.smart_render) {
                            Some(out) => out,
                            None => continue,
                        }
                    }
                    _ => continue,
                }
            } else {
                input
            };
            let [ow, oh] = texels_for(space_rect(out, s), s);
            let frame = Frame {
                width: w,
                height: h,
                origin,
                depth,
                scale: 1.0 / s,
                output: Rect {
                    left: out.x0,
                    top: out.y0,
                    right: out.x0 + ow as i32,
                    bottom: out.y0 + oh as i32,
                },
                layer: Self::layer(&p),
                linear: p.linear,
                asked: Self::asked(&p, s),
            };
            let values = self.values(&p, s);
            let Some((mut runner, mut memory)) = self.plugin.ahead_runner() else {
                break;
            };
            let layout = FrameLayout::new(&frame, &[]);
            let (frames, frame_memory) =
                match memory_buffer(ctx, &mut runner, &mut memory, layout.len) {
                    Ok(b) => b,
                    Err(e) => {
                        Plugin::give_back(&mut self.plugin.ahead.lock(), Some((runner, memory)));
                        return Err(e.to_string());
                    }
                };
            let alpha = (image.alpha, params.hidden_colors);
            passes.to_ae(
                ctx.gpu,
                ctx.encoder(),
                &image.texture,
                (from_texel(origin, &image), texels),
                [w, h],
                alpha,
                depth,
                frames.target(),
                layout.input.start as u64,
            );
            frames.record_written(ctx.encoder(), 0..layout.output.start);
            started.push((
                t,
                values,
                frame,
                out,
                layout,
                runner,
                memory,
                (frames, frame_memory),
                p.seed,
                Self::at(&p),
                (
                    self.comp(&p, told),
                    FrameContext {
                        ahead: !told,
                        ..self.context(&p)
                    },
                ),
            ));
        }
        if started.is_empty() {
            return Ok(());
        }
        flush(ctx)?;
        for (
            t,
            values,
            frame,
            out,
            layout,
            mut runner,
            memory,
            (frames, frame_memory),
            seed,
            at,
            (comp, context),
        ) in started
        {
            frames.deliver(ctx.gpu, frame_memory, 0..layout.output.start)?;
            let job_values = values.clone();
            let (kept, masks) = (context.kept.id, context.masks.clone());
            let document = (!context.ahead).then_some(params.document);
            let job = std::thread::spawn(move || {
                let began = Instant::now();
                let result = runner
                    .render_in_place(seed, at, &job_values, frame, &[], &comp, &context)
                    .map(|()| [runner.take_asked(), runner.take_moments()])
                    .map_err(|e| e.to_string());
                let span = (began, Instant::now());
                let runner = runner.alive().then_some((runner, memory));
                (runner, result, Some(span))
            });
            self.plugin.ahead.lock().frames.push(AheadFrame {
                effect: params.effect.path.clone(),
                time: t,
                values,
                kept,
                masks,
                document,
                frame,
                output: out,
                at: layout.output.start as u64,
                job,
                started: Instant::now(),
            });
        }
        Ok(())
    }

    /// This frame if it was rendered ahead with the same parameters, input
    /// and layer, covering `out`: what it covers, its output read into a new
    /// image (on the GPU, from the runner's frame memory).
    fn take_ahead(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        values: &[ParamValue],
        frame: &Frame,
        out: IRect,
    ) -> Result<Option<GpuImage>, String> {
        let mut ahead = self.plugin.ahead.lock();
        let Some(i) = ahead
            .frames
            .iter()
            .position(|f| f.effect == params.effect.path && f.time == params.comp_time)
        else {
            return Ok(None);
        };
        let f = ahead.frames.swap_remove(i);
        let (runner, result, span) = f
            .job
            .join()
            .unwrap_or_else(|_| (None, Err("its thread panicked".into()), None));
        if self.at_once(params).is_none() {
            let span = span.filter(|_| result.is_ok());
            TRIAL.lock().ahead(&self.of(params), span);
        }
        let expected = Frame {
            output: f.frame.output,
            // (Only a plug-in that can draw a part is told.)
            asked: match self.caps.smart_render {
                true => frame.asked,
                false => f.frame.asked,
            },
            ..*frame
        };
        let why = match &result {
            Err(e) => format!("the plug-in failed: {e}"),
            Ok([asked, _]) if !asked.is_empty() => {
                self.learn_values(&params.effect.path, params.time.as_seconds(), asked);
                "it asked for parameters at other times".into()
            }
            Ok([_, moments]) if !moments.is_empty() => {
                self.moments.lock().note(
                    &params.effect.path,
                    params.comp_time.as_seconds(),
                    moments,
                );
                "it asked what the comp is at other times".into()
            }
            Ok(_) if f.values != values || f.kept != Self::kept(params).id => {
                "its parameters changed".into()
            }
            Ok(_) if f.frame != expected => "its input or layer changed".into(),
            Ok(_) if !(1..).zip(params.mask_paths).map(mask_path).eq(f.masks) => {
                "its masks changed".into()
            }
            Ok(_) if f.document.is_some_and(|d| d != params.document) => {
                "the project changed".into()
            }
            Ok(_) if !f.output.contains(&out) => "it covers less than asked".into(),
            Ok(_) => String::new(),
        };
        let at = f.time.as_seconds();
        // It would take as much again now.
        let excess = result
            .as_ref()
            .err()
            .filter(|_| f.values == values)
            .cloned();
        let excess = excess.filter(|e| RunnerError::memory_taken(e).is_some());
        let mut runner = runner;
        let frames = runner.as_mut().and_then(|(r, m)| {
            let frames = m.as_ref().map(|(_, b)| b.clone())?;
            Some((frames, r.frame_memory(0).ok()?))
        });
        let taken = match (result, frames) {
            (Ok(_), Some((frames, frame_memory))) if why.is_empty() => {
                ahead.used += 1;
                tracing::debug!(
                    "{}: frame at {at} s rendered ahead used ({} used, {} discarded)",
                    self.def.name,
                    ahead.used,
                    ahead.discarded
                );
                let image = self.read_output(
                    ctx,
                    &frames,
                    frame_memory,
                    f.at,
                    frame.depth,
                    f.output,
                    f.frame,
                );
                Some(image)
            }
            (result, _) => {
                ahead.discarded += 1;
                // What it asked about layers for the first time the next ones get.
                let asks = result.as_ref().err().and_then(|e| {
                    let all = [
                        LayerDetail::Facts,
                        LayerDetail::Keys,
                        LayerDetail::Trees,
                        LayerDetail::Effects,
                    ];
                    let says =
                        |what: &LayerDetail| *e == RunnerError::NeedsLayers(*what).to_string();
                    let untold = f.document.is_none() && *e == RunnerError::NeedsTimes.to_string();
                    all.into_iter()
                        .find(says)
                        .or(untold.then_some(LayerDetail::Facts))
                });
                if let Some(what) = asks {
                    self.plugin.asks_for(what);
                }
                ahead.off |= result.is_err() && asks.is_none() && excess.is_none();
                tracing::debug!(
                    "{}: frame at {at} s rendered ahead discarded, {why} ({} used, {} discarded)",
                    self.def.name,
                    ahead.used,
                    ahead.discarded
                );
                None
            }
        };
        match runner {
            Some(runner) => {
                self.plugin.weigh(&runner.0, self.frame_bytes(params));
                self.plugin.free_again(&mut ahead, runner, &AHEAD_SLOTS);
            }
            None => Plugin::give_back(&mut ahead, None),
        }
        if let Some(why) = excess {
            let bytes = RunnerError::memory_taken(&why).unwrap_or_default();
            self.plugin.say_excess(bytes);
            return Err(why);
        }
        taken.transpose()
    }

    /// What the plug-in gets for `image`, its input: where that starts in AE's layer pixels,
    /// and its texels. For one that asks for all of a masked layer it is all that was
    /// planned, also where an effect before left nothing around its picture.
    fn world(&self, params: &EffectParams<'_>, image: &GpuImage) -> ([i32; 2], [u32; 2]) {
        let (origin, size) = (Self::origin(image), image.texel_size());
        let on_grid = (image.pixel_scale * params.scale - 1.0).abs() < 1e-9;
        let whole = params.input_rect.filter(|_| on_grid);
        let Some(whole) = whole.filter(|_| self.draws_beyond_masks()) else {
            return (origin, size);
        };
        let [w, h] = size.map(|v| v as i32);
        let all = whole.union(&IRect::new(
            origin[0],
            origin[1],
            origin[0] + w,
            origin[1] + h,
        ));
        ([all.x0, all.y0], all.size())
    }

    /// Where `image` starts in AE's layer pixels.
    fn origin(image: &GpuImage) -> [i32; 2] {
        let s = image.pixel_scale;
        [image.rect.x0, image.rect.y0].map(|v| (f64::from(v) / s).floor() as i32)
    }

    /// A frame's output in the frame memory from byte `at` (AE pixels,
    /// covering `out` in layer pixels) read into a new image on the GPU.
    #[allow(clippy::too_many_arguments)]
    fn read_output(
        &self,
        ctx: &mut EncodeContext<'_>,
        frames: &FrameBuffers,
        memory: FrameMemory,
        at: u64,
        depth: Depth,
        out: IRect,
        frame: Frame,
    ) -> Result<GpuImage, String> {
        let s = 1.0 / frame.scale;
        let mut image = ctx
            .allocate(space_rect(out, s), s)
            .map_err(|e| e.to_string())?;
        let size = image.texel_size();
        let len = depth.world_bytes(size[0], size[1]);
        frames.fetch(
            ctx.gpu,
            ctx.encoder(),
            memory,
            at as usize..at as usize + len,
        )?;
        FramePasses::get(ctx.gpu).from_ae(
            ctx.gpu,
            ctx.encoder(),
            frames.target(),
            at,
            size,
            depth,
            &image.texture,
            [0, 0],
        );
        image.alpha = ImageAlpha::Premultiplied;
        Ok(image)
    }

    fn render_cpu(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, String> {
        let texels = input.texel_size();
        if texels.contains(&0) || output_roi.is_empty() {
            return Ok(input.clone());
        }
        let (origin, [w, h]) = self.world(params, input);
        let depth = self.depth(params);
        let began = Instant::now();
        if let Err(e) = self.render_ahead(ctx, params, depth, output_roi) {
            tracing::debug!("{}: rendering ahead: {e}", self.def.name);
        }
        let ahead_done = Instant::now();
        // A SmartFX effect renders the requested output, others draw over
        // their input; `s` layer pixels to a texel.
        let s = input.pixel_scale;
        let input_rect = IRect::new(
            origin[0],
            origin[1],
            origin[0] + w as i32,
            origin[1] + h as i32,
        );
        let out = if self.caps.smart_render {
            roi_at_input_scale(output_roi, params.scale, s)
        } else if self.says_size() {
            let at_input = EffectParams {
                scale: 1.0 / s,
                asked: params.asked.map(|a| roi_at_input_scale(a, params.scale, s)),
                ..*params
            };
            let b = self.pre_render(&at_input, input_rect, None)?.bounds;
            IRect::new(b.left, b.top, b.right, b.bottom)
        } else {
            input_rect
        };
        let space = space_rect(out, s);
        let [ow, oh] = texels_for(space, s);
        let frame = Frame {
            width: w,
            height: h,
            origin,
            depth,
            scale: 1.0 / s,
            output: Rect {
                left: out.x0,
                top: out.y0,
                right: out.x0 + ow as i32,
                bottom: out.y0 + oh as i32,
            },
            layer: Self::layer(params),
            linear: params.linear,
            asked: Self::asked(params, s),
        };
        let values = self.values(params, s);
        if let Some(image) = self.take_ahead(ctx, params, &values, &frame, out)? {
            timing!(
                "{}: frame at {} s rendered ahead: starting frames ahead {}, waiting for it {}",
                self.def.name,
                params.comp_time.as_seconds(),
                ms_between(began, ahead_done),
                ms(ahead_done)
            );
            return Ok(image);
        }
        let take_done = Instant::now();
        // The other layers the plug-in reads, which BAE rendered for it
        // (`layer_dependencies`): those its layer parameters are set to,
        // the layer renders it asks for, its own layer at other times.
        // A layer has no pixels before it starts and after it ends: none are
        // sent, and the plug-in gets nothing, as in AE.
        let mut others: Vec<(OtherFrame, Option<GpuImage>)> = Vec::new();
        let mut same = Vec::new();
        let now = Self::at(params);
        let other = |at: LayerTime, param: u32, render: Option<LayerRender>, image: GpuImage| {
            let [w, h] = image.texel_size();
            let o = OtherFrame {
                at,
                param,
                render,
                width: w,
                height: h,
                origin: Self::origin(&image),
            };
            (o, Some(image))
        };
        for (param, dep) in self.param_layers(params) {
            let Some(image) = ctx.effect_layer(&dep).cloned() else {
                continue;
            };
            let at = LayerTime {
                time: now.time,
                scale: now.scale,
            };
            others.push(other(at, param, None, image));
        }
        if self.reads_times() {
            let pre = self.pre_render(params, input_rect, None)?;
            for r in pre.renders {
                let image =
                    Self::render_dependency(params, r).and_then(|d| ctx.effect_layer(&d).cloned());
                others.push(match image {
                    Some(image) => other(r.time, 0, Some(r), image),
                    None => {
                        let mut empty = OtherFrame::empty(0, r.time);
                        empty.render = Some(r);
                        (empty, None)
                    }
                });
            }
            for (param, t) in pre.times {
                let image = self
                    .layer_at(params, (param, t))
                    .and_then(|d| ctx.effect_layer(&d).cloned());
                // A still layer is one image at all times: sent once.
                let there = others
                    .iter()
                    .filter(|(o, _)| o.render.is_none())
                    .position(|(o, i)| {
                        (o.param == 0) == (param == 0) && same_image(i.as_ref(), image.as_ref())
                    });
                match (there, image) {
                    (Some(i), _) => same.push((i as u32, param, t)),
                    (None, Some(image)) => others.push(other(t, param, None, image)),
                    (None, None) => others.push((OtherFrame::empty(param, t), None)),
                }
            }
        }
        let meta: Vec<OtherFrame> = others.iter().map(|(o, _)| *o).collect();
        let layout = FrameLayout::new(&frame, &meta);
        if let Some(why) = too_large(layout.len, free_for_runners()) {
            return Err(why);
        }
        let mut context = self.context(params);
        context.same = same;
        let expected = self.listening.lock().at(&params.effect.path, now);
        if !expected.is_empty() {
            context.sounds = self.listen(params, &expected).map_err(|e| e.to_string())?;
        }
        let comp = self.comp(params, true);
        let passes = FramePasses::get(ctx.gpu);
        let mut steps = [take_done; 4];
        let writes_input = self.caps.writes_input_buffer
            || self
                .plugin
                .writes_input
                .load(std::sync::atomic::Ordering::Relaxed);
        let plugin = &self.plugin;
        let (frames, frame_memory, asked) = plugin.with_served_input(|runner, memory, last| {
            steps[0] = Instant::now();
            let (frames, frame_memory) = memory_buffer(ctx, runner, memory, layout.len)?;
            // The same input as the frame memory holds (dragging a
            // parameter) is not converted again.
            let key = input
                .content_key()
                .filter(|_| !writes_input)
                .map(|content| crate::input_reuse::InputKey {
                    content,
                    runner: runner.pid(),
                    memory: frame_memory.id,
                    at: (layout.input.start, layout.input.end),
                    depth,
                    size: [w, h],
                    alpha: input.alpha,
                    from: from_texel(origin, input),
                });
            let kept = key.as_ref().is_some_and(|k| last.holds(k));
            if !kept {
                last.forget();
                // The frame's pixels into the frame memory, on the GPU; the
                // plug-in renders once they are there.
                passes.to_ae(
                    ctx.gpu,
                    ctx.encoder(),
                    &input.texture,
                    (from_texel(origin, input), texels),
                    [w, h],
                    (input.alpha, params.hidden_colors),
                    depth,
                    frames.target(),
                    layout.input.start as u64,
                );
            }
            for ((o, image), r) in others.iter().zip(&layout.others) {
                let Some(image) = image else { continue };
                // (Its own layer at other times.)
                let hidden = params.hidden_colors && o.param == 0 && o.render.is_none();
                passes.to_ae(
                    ctx.gpu,
                    ctx.encoder(),
                    &image.texture,
                    ([0, 0], [o.width, o.height]),
                    [o.width, o.height],
                    (image.alpha, hidden),
                    depth,
                    frames.target(),
                    r.start as u64,
                );
            }
            let written = match kept {
                true => layout.input.end..layout.output.start,
                false => 0..layout.output.start,
            };
            frames.record_written(ctx.encoder(), written.clone());
            flush(ctx).map_err(RunnerError::Failed)?;
            frames
                .deliver(ctx.gpu, frame_memory, written)
                .map_err(RunnerError::Failed)?;
            // What its rows held as the plug-in got it, to see after whether
            // it wrote into it.
            let row_bytes = depth.row_bytes(w);
            // SAFETY: the input's rows in the frame memory, which is BAE's
            // until the request (and the plug-in's during it).
            let sample = || unsafe {
                crate::input_reuse::sample(
                    frame_memory.ptr.add(layout.input.start),
                    row_bytes,
                    h as usize,
                )
            };
            if let (Some(key), false) = (key, kept) {
                last.hold(key, sample());
            }
            steps[1] = Instant::now();
            let mut rounds = 0;
            while let Err(e) =
                runner.render_in_place(params.seed, now, &values, frame, &meta, &comp, &context)
            {
                // It drew with silence: again, with what it listens to.
                let RunnerError::NeedsSounds(asks) = &e else {
                    return Err(e);
                };
                self.listens
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                rounds += 1;
                if rounds > crate::sound::MOST_ROUNDS {
                    let why = "the plug-in asks for ever more sounds";
                    return Err(RunnerError::Failed(why.into()));
                }
                self.listening.lock().note(&params.effect.path, asks, now);
                context.sounds.extend(self.listen(params, asks)?);
            }
            if key.is_some() && !last.unchanged(sample()) {
                self.plugin
                    .writes_input
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                tracing::info!(
                    "{}: the plug-in writes into its input: it is written every frame",
                    self.def.name
                );
            }
            let asked = runner.take_asked();
            let unheard = runner.take_unheard();
            if !unheard.is_empty() {
                let mut listening = self.listening.lock();
                listening.unheard(&params.effect.path, &unheard, now);
            }
            self.plugin.weigh(runner, layout.len);
            steps[2] = Instant::now();
            Ok((frames, frame_memory, (asked, runner.take_moments())))
        })?;
        self.note_own(ctx.gpu, params, (steps[1], steps[2]));
        let (asked, moments) = asked;
        let again = self.again_with_values(params, &asked);
        if self.again_with_moments(params, &moments) || again {
            return Err(MORE_VALUES.into());
        }
        let image = self.read_output(
            ctx,
            &frames,
            frame_memory,
            layout.output.start as u64,
            depth,
            out,
            frame,
        );
        steps[3] = Instant::now();
        timing!(
            "{}: frame at {} s ({}x{} {:?}, input {:?} at {} layer px/texel, output {:?}, render \
             scale {}): starting frames ahead {}, looking for it ahead {}, runner (start) {}, \
             pixels to the frame memory (GPU) {}, plug-in in its runner {}, reading its output \
             {}, all {}",
            self.def.name,
            params.comp_time.as_seconds(),
            w,
            h,
            depth,
            input.rect,
            input.pixel_scale,
            output_roi,
            params.scale,
            ms_between(began, ahead_done),
            ms_between(ahead_done, take_done),
            ms_between(take_done, steps[0]),
            ms_between(steps[0], steps[1]),
            ms_between(steps[1], steps[2]),
            ms_between(steps[2], steps[3]),
            ms(began)
        );
        image
    }
}

/// What makes a list of layers another one than the table it is of: whose effects are known in
/// it, whether it has their places, its time and the resolution.
type ListOf = (usize, bool, Time, u64);

/// A table, what makes the list another one, and the list.
type Made = (Arc<[SceneLayer]>, ListOf, CompList);

/// The lists of layers made lately, with the tables they are of: every plug-in of a frame gets
/// the same one ([`AexEffect::comp`]).
static LISTS: Mutex<VecDeque<Made>> = Mutex::new(VecDeque::new());

/// A frame has a few: its own, and those of the frames that come next.
const LISTS_KEPT: usize = 12;

/// Milliseconds since `t`, for [`timing!`].
fn ms(t: Instant) -> String {
    ms_between(t, Instant::now())
}

fn ms_between(a: Instant, b: Instant) -> String {
    format!(
        "{:.2} ms",
        b.saturating_duration_since(a).as_secs_f64() * 1000.0
    )
}

/// Submits what `ctx` recorded so far and waits for the GPU to finish it
/// (before the plug-in reads what the GPU wrote).
fn flush(ctx: &mut EncodeContext<'_>) -> Result<(), String> {
    let fresh = ctx
        .gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae.aex-effect"),
        });
    let recorded = ctx.replace_encoder(fresh);
    let index = ctx.gpu.queue().submit([recorded.finish()]);
    ctx.gpu
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })
        .map(drop)
        .map_err(|e| format!("waiting for the GPU: {e}"))
}

/// The times (seconds) a plug-in asks for before it renders the frame at
/// `now`, and one step more before the first: a simulation moves by the
/// difference to the step before.
fn with_step_before(mut times: Vec<f64>, now: f64) -> Vec<f64> {
    times.sort_unstable_by(f64::total_cmp);
    if let Some(&first) = times.first() {
        let next = times.get(1).copied().unwrap_or(now);
        if next > first {
            times.push(first - (next - first));
        }
    }
    times
}

/// Whether two layers at other times are the same pixels: one image of the
/// frame, or both nothing.
fn same_image(a: Option<&GpuImage>, b: Option<&GpuImage>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            a.texture == b.texture
                && (a.rect, a.origin, a.alpha) == (b.rect, b.origin, b.alpha)
                && a.pixel_scale == b.pixel_scale
        }
        (None, None) => true,
        _ => false,
    }
}

/// Why a frame of `len` bytes is not rendered with `free` bytes of memory
/// left: a simulation that starts late reads its layers at every step before,
/// which for moving ones can be more than there is.
fn too_large(len: usize, free: Option<u64>) -> Option<String> {
    let len = len as u64;
    (len > ROOM_FOR_ANY_FRAME && free.is_some_and(|free| len > free / 2)).then(|| {
        format!(
            "the layers it reads at other times take {} MiB, more than there is memory for",
            len >> 20
        )
    })
}

/// The runner's frame memory, at least `len` bytes, and its buffers on the
/// GPU (made again with the memory). Before the memory is made anew, the
/// GPU finishes what reads the old one.
fn memory_buffer(
    ctx: &mut EncodeContext<'_>,
    runner: &mut Runner,
    cache: &mut MemoryBuffer,
    len: usize,
) -> Result<(FrameBuffers, FrameMemory), RunnerError> {
    if cache.is_some() && !runner.frame_memory_fits(len) {
        flush(ctx).map_err(RunnerError::Failed)?;
        *cache = None;
    }
    let memory = runner.frame_memory(len)?;
    if let Some((id, frames)) = cache
        && *id == memory.id
    {
        return Ok((frames.clone(), memory));
    }
    let frames = FrameBuffers::new(ctx.gpu, memory).map_err(RunnerError::Failed)?;
    *cache = Some((memory.id, frames.clone()));
    Ok((frames, memory))
}

fn kind_of(kind: bae_render::effect::LayerKind) -> LayerKind {
    match kind {
        bae_render::effect::LayerKind::Av => LayerKind::Av,
        bae_render::effect::LayerKind::Text => LayerKind::Text,
        bae_render::effect::LayerKind::Shape => LayerKind::Shape,
        bae_render::effect::LayerKind::Model => LayerKind::Model,
    }
}

/// A layer property as AE's layer stream (AEGP_LayerStream) of the same
/// meaning, its value in AE's units; `None` for properties AE has no layer
/// stream for.
fn layer_stream(p: &bae_render::effect::LayerProperty) -> Option<bae_aex_host::ipc::LayerStream> {
    let which = layer_stream_of(p.attr)?;
    let value = bae_aex_host::ipc::stream_numbers(&p.value)?;
    Some(bae_aex_host::ipc::LayerStream {
        which,
        value,
        animated: p.animated,
        expression: (p.expression.as_ref()).map(|e| bae_aex_host::ipc::StreamExpression {
            source: e.source.to_string(),
            value: (e.value.as_ref()).and_then(bae_aex_host::ipc::stream_numbers),
        }),
    })
}

/// The AEGP_LayerStream property `attr` is.
fn layer_stream_of(attr: &str) -> Option<i32> {
    Some(match attr {
        // (A camera's or light's point of interest is where AE has others' anchor point.)
        "transform:anchor_point" | "transform:point_of_interest" => 0,
        "transform:position" => 1,
        "transform:scale" => 2,
        "transform:rotation" => 3,
        "transform:opacity" => 4,
        "audio:levels" => 5,
        "time_remap" => 7,
        "transform:rotation_x" => 8,
        "transform:rotation_y" => 9,
        "transform:orientation" => 10,
        "camera:zoom" => 11,
        "camera:depth_of_field" => 12,
        "camera:focus_distance" => 13,
        "camera:aperture" => 14,
        "camera:blur_level" => 15,
        "light:intensity" => 16,
        "light:color" => 17,
        "light:cone_angle" => 18,
        "light:cone_feather" => 19,
        "light:shadow_darkness" => 20,
        "light:shadow_diffusion" => 21,
        "material:accepts_shadows" => 22,
        "material:accepts_lights" => 23,
        "material:ambient" => 24,
        "material:diffuse" => 25,
        "material:specular_intensity" => 26,
        "material:specular_shininess" => 27,
        "material:casts_shadows" | "light:casts_shadows" => 28,
        "material:light_transmission" => 29,
        "material:metal" => 30,
        "camera:iris_shape" => 32,
        "camera:iris_rotation" => 33,
        "camera:iris_roundness" => 34,
        "camera:iris_aspect_ratio" => 35,
        "camera:iris_diffraction_fringe" => 36,
        "camera:highlight_gain" => 37,
        "camera:highlight_threshold" => 38,
        "camera:highlight_saturation" => 39,
        "light:falloff" => 40,
        "light:radius" => 41,
        "light:falloff_distance" => 42,
        "material:reflection_intensity" => 43,
        "material:reflection_sharpness" => 44,
        "material:reflection_rolloff" => 45,
        "material:transparency" => 46,
        "material:transparency_rolloff" => 47,
        "material:index_of_refraction" => 48,
        "light:background_visible" => 56,
        "light:background_opacity" => 57,
        "light:background_blur" => 58,
        "material:shadow_color" => 59,
        _ => return None,
    })
}

/// The keyframes of a layer's own data as a runner has them, made once in a state of the
/// document and gone with it.
fn key_set(curves: &bae_render::effect::LayerCurves) -> bae_aex_host::keys::KeySet {
    use bae_aex_host::keys::{KeySet, StreamKeys};
    let make = || -> Arc<[StreamKeys]> {
        let marker = |m: &bae_render::effect::MarkerFacts| {
            let text = serde_json::to_string(&ae_marker(m)).unwrap_or_default();
            (m.time, bae_model::Keyframe::linear(Value::String(text)))
        };
        let own = curves.curves.iter().filter_map(|c| {
            Some(StreamKeys {
                which: layer_stream_of(c.attr)?,
                keys: c.keys.clone(),
                spatial: c.spatial,
            })
        });
        let markers = StreamKeys {
            which: 6,
            keys: curves.markers.iter().map(marker).collect(),
            spatial: false,
        };
        own.chain([markers]).collect()
    };
    let streams = curves.made(make).map_or_else(make, |made| (*made).clone());
    KeySet {
        id: curves.hash(),
        streams: Some(streams),
    }
}

/// The layer's masks. Their numbers: AE's are 1, 2, … on every layer, and plug-ins keep
/// them in 16 bits (Sapphire).
fn masks(params: &EffectParams<'_>) -> Vec<MaskPath> {
    (1..).zip(params.mask_paths).map(mask_path).collect()
}

/// A mask as the PF Path suites see it: AE's mode numbers, vertices with
/// their tangents (relative, as BAE keeps them), named as its prim.
fn mask_path((id, m): (u32, &bae_render::RenderMask)) -> MaskPath {
    let shape = &m.shape;
    let at = |v: &[[f64; 2]], i: usize| v.get(i).copied().unwrap_or([0.0; 2]);
    MaskPath {
        id,
        name: m.path.name().to_owned(),
        closed: shape.closed,
        inverted: m.inverted,
        mode: match m.mode {
            bae_render::MaskMode::None => 0,
            bae_render::MaskMode::Add => 1,
            bae_render::MaskMode::Subtract => 2,
            bae_render::MaskMode::Intersect => 3,
            bae_render::MaskMode::Lighten => 4,
            bae_render::MaskMode::Darken => 5,
            bae_render::MaskMode::Difference => 6,
        },
        vertices: (0..shape.vertices.len())
            .map(|i| {
                let [x, y] = shape.vertices[i];
                let [ix, iy] = at(&shape.in_tangents, i);
                let [ox, oy] = at(&shape.out_tangents, i);
                [x, y, ix, iy, ox, oy]
            })
            .collect(),
        opacity: f64::from(m.opacity) * 100.0,
        feather: m.feather.map(f64::from),
        expansion: f64::from(m.expansion),
        linear_falloff: m.linear_falloff,
        feathers: shape
            .feather
            .iter()
            .map(|f| {
                [
                    f64::from(f.segment),
                    f.t,
                    f.radius,
                    f.corner_angle,
                    f.tension,
                    f64::from(u8::from(f.hold)),
                    f64::from(u8::from(f.inner)),
                ]
            })
            .collect(),
    }
}

/// A marker as AE's marker values have it.
fn ae_marker(m: &bae_render::effect::MarkerFacts) -> bae_aex_host::ipc::Marker {
    let named = |(name, value): &(String, String)| {
        let name = bae_interop_ae::names::decode_segment(name)?.match_name;
        Some((name, value.clone()))
    };
    let texts = [
        &m.comment,
        &m.chapter,
        &m.url,
        &m.frame_target,
        &m.cue_point_name,
    ];
    bae_aex_host::ipc::Marker {
        time: m.time,
        duration: [m.duration.flicks(), Time::FLICKS_PER_SECOND],
        texts: texts.map(String::clone),
        parameters: m.parameters.iter().filter_map(named).collect(),
        label: m.label as i32,
        navigation: !m.event,
        protected: m.protected,
    }
}

/// A comp as AEGP's comp queries see it, rendered at `scale`.
pub fn comp_info(c: &bae_render::effect::CompFacts, scale: f64) -> CompInfo {
    CompInfo {
        id: c.ae_id,
        name: c.name.clone(),
        width: c.size[0],
        height: c.size[1],
        pixel_aspect: c.pixel_aspect,
        frame_rate: ae_time_base(c.frame_rate),
        duration: c.duration.as_seconds(),
        background: c.background.map(f64::from),
        work_area: c.work_area.map(|t| t.as_seconds()),
        display_start: c.display_start.as_seconds(),
        shutter: c.shutter,
        motion_blur: c.motion_blur,
        motion_blur_samples: c.motion_blur_samples,
        motion_blur_adaptive_limit: c.motion_blur_adaptive_limit,
        frame_blending: c.frame_blending,
        draft_3d: c.draft_3d,
        hide_shy_layers: c.hide_shy_layers,
        preserve_resolution: c.preserve_resolution,
        preserve_frame_rate: c.preserve_frame_rate,
        label: c.label as i32,
        comment: c.comment.clone(),
        default_camera: c.default_camera.map(|c| DefaultCamera {
            to_world: c.world_matrix.to_cols_array_2d(),
            zoom: c.zoom,
            point_of_interest: c.point_of_interest.to_array(),
            two_node: c.two_node,
            depth_of_field: c.depth_of_field,
            focus_distance: c.focus_distance,
            aperture: c.aperture,
            blur_level: c.blur_level,
        }),
        downsample: (1.0 / scale).round().max(1.0) as u32,
        project: c.project.as_ref().map(|p| p.to_string_lossy().into_owned()),
        display: bae_aex_host::ipc::TimeDisplay {
            frames: c.in_frames,
            drop_frame: c.drop_frame,
        },
        markers: c.markers.iter().map(ae_marker).collect(),
        colors: c.working_space.as_ref().and_then(working_colors),
    }
}

/// A working space as an ICC profile says it: its colours under a white of D50.
fn working_colors(
    (name, space): &(String, bae_color::ColorSpace),
) -> Option<bae_aex_host::ipc::WorkingColors> {
    use bae_aex_host::ipc::{ToneCurve, WorkingColors};
    use bae_color::{Adaptation, TransferFunction as Curve, math, primaries::white};
    let gamut = space.gamut()?;
    let adapted = Adaptation::Bradford.matrix(gamut.white, white::D50);
    let xyz = math::mul(&adapted, &gamut.rgb_to_xyz());
    Some(WorkingColors {
        name: name.clone(),
        colorants: [0, 1, 2].map(|c| xyz.map(|row| row[c])),
        curve: match space.transfer()? {
            Curve::Linear => ToneCurve::Power(1.0),
            Curve::Gamma(g) => ToneCurve::Power(g),
            Curve::Srgb => ToneCurve::Srgb,
            curve => ToneCurve::Points(
                (0..256)
                    .map(|i| curve.decode(f64::from(i) / 255.0).clamp(0.0, 1.0) * 65535.0)
                    .map(|v| v.round() as u16)
                    .collect(),
            ),
        },
    })
}

/// AE's units of time in a comp at `rate`: how many are a second, and how many
/// a frame, as its projects have them (`cdta`) and plug-ins see them (AE 26.2.1
/// at eighteen rates). Particles are born at random by them: CC Particle World's
/// are AE's own with these, and others with one a frame.
fn ae_time_base(rate: bae_model::FrameRate) -> [u32; 2] {
    let (mut num, mut den) = (u64::from(rate.num.max(1)), u64::from(rate.den.max(1)));
    if den % 1001 == 0 {
        // 29.97 is just that in AE.
        (num, den) = ((num * 1000 + den / 2) / den, 1000);
    }
    let common = {
        let (mut a, mut b) = (num, den);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    finest([(num / common) as u32, (den / common) as u32])
}

/// `[second, frame]`, doubled while a second fits 15 bits.
fn finest([mut second, mut frame]: [u32; 2]) -> [u32; 2] {
    while second > 0 && second * 2 <= i16::MAX as u32 {
        (second, frame) = (second * 2, frame * 2);
    }
    [second, frame]
}

/// `[second, frame]` on the clock of a layer that takes `stretch` times as long.
fn stretched([second, frame]: [u32; 2], stretch: f64) -> [u32; 2] {
    // (AE counts with 16 bits after the point: 120% of 25600 is 30719.)
    let stretch = (stretch.abs() * 65536.0).round() / 65536.0;
    finest([(f64::from(second) * stretch).max(1.0) as u32, frame])
}

/// A layer's AEGP id: its AE id when it has one (what scripts read as
/// `Layer.id`), else its path's hash.
fn ae_layer_id(layers: &[bae_render::effect::SceneLayer], layer: &PrimPath) -> u32 {
    layers
        .iter()
        .find(|l| &l.path == layer)
        .and_then(|l| l.ae_id)
        .unwrap_or_else(|| layer_id(layer))
}

fn ocio_names(project: &bae_color::OcioProject) -> bae_aex_host::ipc::OcioNames {
    bae_aex_host::ipc::OcioNames {
        configuration: project.configuration.clone(),
        file: bae_color::ocio::file_of(&project.configuration),
        working: project.working.clone(),
    }
}

/// Why a frame is planned again with more values ([`AexEffect::again_with_values`]).
const MORE_VALUES: &str = "the plug-in asks for an animated parameter at more times";

/// Whether the frame failed (`e`) only for what BAE did not say of its
/// `layers`, and can, or because CUDA crashed or the user is to see a window of its:
/// planned again, it comes.
fn asked_more(e: &str, layers: &[bae_render::effect::SceneLayer]) -> bool {
    let again = [
        RunnerError::NeedsTimes,
        RunnerError::CudaCrashed,
        RunnerError::Unseen,
        RunnerError::NeedsSounds(Vec::new()),
    ];
    e == ONCE_MORE
        || e == MORE_VALUES
        || again.iter().any(|a| e == a.to_string())
        || asked_for_layers(e, layers)
}

/// The texel of `image` that is the first of a world which starts at `origin`.
fn from_texel(origin: [i32; 2], image: &GpuImage) -> [i32; 2] {
    let at = AexEffect::origin(image);
    [origin[0] - at[0], origin[1] - at[1]]
}

/// Whether a frame with `layers` failed with `e` for want of something about them that the
/// next one comes with.
fn asked_for_layers(e: &str, layers: &[bae_render::effect::SceneLayer]) -> bool {
    let asked = |what| e == RunnerError::NeedsLayers(what).to_string();
    // Layers of a document have an id.
    layers.iter().any(|l| l.ae_id.is_some())
        && (asked(LayerDetail::Facts) && layers.iter().all(|l| l.facts.is_none())
            || asked(LayerDetail::Keys) && layers.iter().all(|l| l.curves.is_none())
            || asked(LayerDetail::Trees) && layers.iter().all(|l| l.tree.is_none())
            || asked(LayerDetail::Effects) && layers.iter().all(|l| l.given.is_none()))
}

/// What AE's Layer suite reports of comp layer `l` besides its pixels.
fn layer_facts(
    layers: &[bae_render::effect::SceneLayer],
    l: &bae_render::effect::SceneLayer,
    f: &bae_render::effect::LayerFacts,
) -> bae_aex_host::ipc::LayerFacts {
    bae_aex_host::ipc::LayerFacts {
        name: f.name.clone(),
        blend: l.blend_mode.token().to_owned(),
        preserve_transparency: l.preserve_transparency,
        matte: l
            .track_matte
            .as_ref()
            .map(|(path, mode)| (ae_layer_id(layers, path), mode.token().to_owned())),
        parent: f.parent.as_ref().map(|p| ae_layer_id(layers, p)),
        enabled: f.enabled,
        // (`visible` is the eye and no other layer's solo.)
        active: l.active && (l.visible || !f.enabled),
        audio: f.audio,
        effects: f.effects,
        solo: f.solo,
        shy: f.shy,
        locked: f.locked,
        motion_blur: f.motion_blur,
        collapse: f.collapse,
        guide: f.guide,
        environment: f.environment,
        markers_locked: f.markers_locked,
        hide_locked_masks: f.hide_locked_masks,
        time_remap: f.time_remap,
        null: f.null,
        frame_blending: f.frame_blending.clone(),
        auto_orient: f.auto_orient.clone(),
        quality: f.quality.clone(),
        bicubic: f.bicubic,
        label: f.label as i32,
        source: f.source.as_ref().map(|s| bae_aex_host::ipc::SourceItem {
            id: s.ae_id,
            kind: s.kind.to_owned(),
            name: s.name.clone(),
            size: s.size,
            duration: s.duration.as_seconds(),
            frame_rate: [s.frame_rate.num, s.frame_rate.den],
            pixel_aspect: s.pixel_aspect,
            has_video: s.has_video,
            has_audio: s.has_audio,
            label: s.label as i32,
            comment: s.comment.clone(),
        }),
        light: f.light.as_ref().map(|(kind, source)| {
            let source = source.as_ref().map(|path| ae_layer_id(layers, path));
            (kind.clone(), source)
        }),
    }
}

/// An AE layer id for `layer`: its path's hash, the same in every frame (0
/// is no layer in AE).
fn layer_id(layer: &PrimPath) -> u32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    layer.hash(&mut h);
    (h.finish() as u32).max(1)
}

/// The space pixels of an image covering `out` (layer pixels at the render
/// scale, `s` space pixels each).
/// `roi` (layer pixels at the render scale `render_scale`) in the layer
/// pixels of an input `s` space pixels to a texel, the scale the plug-in
/// renders at. The renderer may hand an effect its input at another
/// resolution than the frame's (an image sequence's first frame, before a
/// reduced copy exists): asking for the region in the frame's pixels would
/// have the plug-in render only part of its layer.
fn roi_at_input_scale(roi: IRect, render_scale: f64, s: f64) -> IRect {
    let k = 1.0 / (render_scale * s);
    if (k - 1.0).abs() < 1e-9 {
        return roi;
    }
    IRect::new(
        (f64::from(roi.x0) * k).floor() as i32,
        (f64::from(roi.y0) * k).floor() as i32,
        (f64::from(roi.x1) * k).ceil() as i32,
        (f64::from(roi.y1) * k).ceil() as i32,
    )
}

/// What of `all` its effect covers a frame rendered ahead gets, as the frame's own time
/// asks for it: S_UltraGlow's glow of a layer of 200 by 120 pixels is 25900 by 19500, 3 GB
/// and a second a frame. Where nobody says what will be `asked` for, it is what is needed
/// `now` and a tenth around it. A plug-in that draws no `part` of it draws all.
fn ahead_output(all: IRect, asked: Option<IRect>, now: IRect, part: bool) -> Option<IRect> {
    if !part {
        return Some(all);
    }
    let [w, h] = [now.width(), now.height()].map(|n| n as i32 / 10);
    let around = IRect::new(now.x0 - w, now.y0 - h, now.x1 + w, now.y1 + h);
    let out = all.intersect(&asked.unwrap_or(around));
    (!out.is_empty()).then_some(out)
}

fn space_rect(out: IRect, s: f64) -> IRect {
    IRect::new(
        (f64::from(out.x0) * s).round() as i32,
        (f64::from(out.y0) * s).round() as i32,
        (f64::from(out.x1) * s).round() as i32,
        (f64::from(out.y1) * s).round() as i32,
    )
}

impl Effect for AexEffect {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    /// BAE's own once the plug-in failed, also where the effects were taken from
    /// the registry before (an export).
    fn resolve_alias(
        &self,
        instance: &bae_render::RenderEffect,
    ) -> Option<(Arc<dyn Effect>, bae_render::RenderEffect)> {
        let own = self.own.as_ref()?;
        let gave_up = self.gave_up.load(std::sync::atomic::Ordering::Relaxed);
        gave_up.then(|| (own.effect.item().clone(), instance.clone()))
    }

    /// What BAE draws in its place, where it does.
    fn resolve_alias_by_keys(
        &self,
        instance: &bae_render::RenderEffect,
        keys: &mut dyn FnMut(&[u32]) -> Vec<bae_render::effect::ParameterKeys>,
    ) -> Option<(Arc<dyn Effect>, bae_render::RenderEffect)> {
        if let Some(ours) = &self.ours {
            let drawn = ours.effect.resolve_alias_by_keys(instance, keys);
            if drawn.is_some() {
                return drawn;
            }
            if !ours.plugin_too {
                crate::catalog::plugin_draws_too(self, ours);
                if bae_render::is_interactive_thread() {
                    return Some((Arc::new(Elsewhere(self.def.clone())), instance.clone()));
                }
            }
        }
        self.resolve_alias(instance)
    }

    /// The frames BAE draws are other ones.
    fn variant(&self) -> u64 {
        u64::from(self.ours.is_some())
    }

    /// Starts and warms up the plug-in's own runner in the background.
    fn prepare(&self) {
        if self.ours.as_ref().is_some_and(|ours| !ours.plugin_too) {
            return;
        }
        self.plugin.prepare(|| default_warm_up(self.params.len()));
    }

    /// Its frames wait on its runner for as long as the plug-in works.
    fn may_wait(&self) -> bool {
        self.ours.as_ref().is_none_or(|ours| ours.plugin_too)
    }

    /// AE's rule: a picture is reused across times unless the plug-in says
    /// its output varies with more than its parameters (`NON_PARAM_VARY`)
    /// or it reads other times (`WIDE_TIME_INPUT`). One that says so frame by frame
    /// ([`Self::kept_by`]) does as in its last two; not heard yet, it does.
    fn varies_with_time(&self, params: &EffectParams<'_>) -> bool {
        if self.moves(params) {
            return true;
        }
        if !self.says_when() {
            return self.goes_by_time();
        }
        let said = self.said.lock();
        let mut last = said
            .iter()
            .rev()
            .filter(|s| s.of.effect == params.effect.path);
        match (last.next(), last.next()) {
            (Some(a), Some(b)) => a.varies || a.mixed != b.mixed,
            (Some(a), None) => a.varies || a.mixed.is_some(),
            // (Where BAE draws in its place the plug-in is not asked.)
            (None, _) => self.ours.is_none(),
        }
    }

    /// AE 26.2.1 draws a frame again when the plug-in mixes something else into what it is
    /// kept under (`GuidMixInPtr`), or says that it varies as its parameters are
    /// (QUERY_DYNAMIC_FLAGS), whatever it said when it was set up. Not known: it does.
    fn kept_by(&self, params: &EffectParams<'_>) -> (bool, u64) {
        if !self.says_when() {
            return (self.varies_with_time(params), 0);
        }
        let of = Said::of(params);
        let said = || {
            let said = self.said.lock();
            let said = said.iter().find(|s| s.of == of);
            said.map(|s| (s.varies, s.mixed.unwrap_or(0)))
        };
        // Not known yet, it would be another picture than the same one in the next frame,
        // when it is. (It is asked this before it draws anyway, and its answer is kept.)
        let said = said().or_else(|| {
            let _ = self.pre_render(params, Self::whole_input(params), None);
            said()
        });
        let (varies, mixed) = said.unwrap_or((true, 0));
        (varies || self.moves(params), mixed)
    }

    /// Effects say what they cover (SMART_PRE_RENDER, or FRAME_SETUP), in the same
    /// layer pixels at the render scale as BAE's bounds.
    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if !self.says_size() || input.is_empty() {
            return input;
        }
        use std::sync::atomic::Ordering::Relaxed;
        match self.pre_render(params, input, None) {
            Ok(p) => {
                if p.whole && !self.plugin.asks_whole.swap(true, Relaxed) {
                    self.plugin.learned.learn_whole(&self.plugin.match_name);
                    self.plugin.misplaced.store(true, Relaxed);
                }
                IRect::new(p.bounds.left, p.bounds.top, p.bounds.right, p.bounds.bottom)
            }
            // The render fails the same way and passes its input through, or by then BAE
            // knows what the plug-in asks for.
            Err(e) => {
                self.without_answer(&e);
                if asked_for_layers(&e, params.comp_layers) {
                    self.plugin.misplaced.store(true, Relaxed);
                }
                input
            }
        }
    }

    /// With SmartFX the input of a shape or text is where that has pixels; its size and
    /// place on the comp are told beside it (AE 26.2.1).
    fn gets_only_ink(&self) -> bool {
        self.caps.smart_render
    }

    /// One that asks for the colours under transparent pixels gets all of a masked layer
    /// (AE 26.2.1), the others where masks leave something.
    fn draws_beyond_masks(&self) -> bool {
        let asks = &self.plugin.asks_whole;
        self.caps.smart_render && asks.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn takes_hidden_colors(&self) -> bool {
        self.draws_beyond_masks()
    }

    /// AE 26.2.1 asks a plug-in for what the comp shows of the layer and a
    /// tenth of the comp around it, in the viewer and in the render queue.
    /// Pixel Sorter sorts and S_FilmEffect grains just what it is asked for.
    fn beyond_seen(&self) -> f64 {
        0.1
    }

    /// Plug-ins may ask where their layer is (AEGP_GetLayerToWorldXform):
    /// the scene carries its matrix.
    fn uses_scene(&self, _params: &EffectParams<'_>) -> bool {
        true
    }

    // Preserve the placement of continuously rasterized vector footage
    // sampled alongside another layer. Shapes and text always use the
    // composition grid, including their frames rendered ahead.
    fn filters_transformed_vectors(&self, instance: &bae_render::RenderEffect) -> bool {
        self.caps.smart_render && self.layer_inputs(instance).next().is_some()
    }

    /// Plug-ins may look other layers up and render them through AEGP.
    fn uses_comp_layers(&self) -> bool {
        true
    }

    fn layer_detail(&self) -> bae_render::effect::LayerDetail {
        use bae_render::effect::LayerDetail as Detail;
        let on =
            |flag: &std::sync::atomic::AtomicBool| flag.load(std::sync::atomic::Ordering::Relaxed);
        if on(&self.plugin.calls_effects) {
            Detail::Effects
        } else if on(&self.plugin.walks_layers) {
            Detail::Trees
        } else if on(&self.plugin.asks_keys) {
            Detail::Keys
        } else if on(&self.plugin.asks_layers) {
            Detail::Facts
        } else {
            Detail::Placement
        }
    }

    fn listens(&self) -> bool {
        self.listens.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Plug-ins may read keyframes and ask whether their inputs changed
    /// (the Param Utils suite).
    fn parameter_keys(&self) -> bool {
        true
    }

    /// Its input is known by its content: the same input the runner's frame
    /// memory holds is not converted again ([`crate::input_reuse`]).
    fn traces_inputs(&self) -> bool {
        true
    }

    /// Plug-ins may read their layer's masks (the PF Path suites).
    fn path_dependencies(&self, _params: &EffectParams<'_>) -> Option<MaskSelect> {
        Some(MaskSelect::All)
    }

    /// The effect's layer at the other times a plug-in checks it
    /// out at (an echo, a motion analysis), and before it at the times
    /// rendered ahead: BAE renders them first.
    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        // The ones of BAE's own too: it draws the frame in which the plug-in fails.
        let own = self.own.iter();
        let own = own.flat_map(|own| own.effect.item().layer_dependencies(params));
        let param_layers = self.param_layers(params).into_iter().map(|(_, d)| d);
        let param_layers = param_layers.chain(own);
        if !self.reads_times() {
            return param_layers.collect();
        }
        let input = Self::whole_input(params);
        let mut layers: Vec<LayerDependency> = match self.pre_render(params, input, None) {
            Ok(p) => {
                // (It may be any layer of the comp.)
                if !p.renders.is_empty() {
                    bae_render::effect::looks_around_from_now(&self.plugin.match_name);
                }
                let times = p.times.into_iter().filter_map(|t| self.layer_at(params, t));
                let renders = p.renders.into_iter();
                times
                    .chain(renders.filter_map(|r| Self::render_dependency(params, r)))
                    .collect()
            }
            Err(e) => {
                self.without_answer(&e);
                Vec::new()
            }
        };
        layers.extend(param_layers);
        layers
    }

    /// Frames it renders ahead ([`Self::render_ahead`]) with this one.
    fn starts_ahead(&self, params: &EffectParams<'_>) -> Vec<(Time, LayerDependency)> {
        let times = self.ahead_times(params).into_iter();
        times
            .filter_map(|t| Some((t, Self::before_at(params, t)?)))
            .collect()
    }

    /// Where to evaluate the expressions of its parameters (in layer time)
    /// besides the frame's time: where the plug-in asks for them before it
    /// renders this frame, and as far from it as it asked while it rendered
    /// others.
    fn parameter_times(&self, params: &EffectParams<'_>) -> Vec<Time> {
        if !Self::has_expression(params) {
            return Vec::new();
        }
        self.try_values(params);
        let now = params.time.as_seconds();
        let learned = self.learned_values(&params.effect.path);
        let mut times: Vec<f64> = learned.iter().map(|o| now + o).collect();
        if self.caps.smart_render {
            match self.pre_render(params, Self::whole_input(params), None) {
                Ok(pre) => times.extend(with_step_before(pre.values_at, now)),
                Err(e) => tracing::debug!("{}: {e}", self.def.name),
            }
        }
        let mut times: Vec<Time> = times.into_iter().map(Time::from_seconds).collect();
        times.sort_unstable();
        times.dedup();
        times.truncate(MOST_VALUE_TIMES);
        times
    }

    fn scene_times(&self, params: &EffectParams<'_>) -> Vec<Time> {
        let moments = self.moments.lock();
        let times = moments.of(&params.effect.path, params.comp_time.as_seconds());
        times.into_iter().map(Time::from_seconds).collect()
    }

    /// What of its input a SmartFX plug-in checks out for `output`
    /// (SMART_PRE_RENDER): only that is rendered for it. Others get their
    /// whole input, as in AE.
    fn required_input(&self, params: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        // An output over all the input needs all of it: no need to ask.
        if !self.caps.smart_render || output.is_empty() || output.contains(&available) {
            return available;
        }
        match self.pre_render(params, available, Some(output)) {
            Ok(PreRendered { input: Some(r), .. }) => {
                IRect::new(r.left, r.top, r.right, r.bottom).intersect(&available)
            }
            Ok(_) => available,
            Err(e) => {
                self.without_answer(&e);
                available
            }
        }
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // (A frame planned before the plug-in failed.)
        if let Some(own) = &self.own
            && self.gave_up.load(std::sync::atomic::Ordering::Relaxed)
        {
            return own.effect.item().render(ctx, params, input, output_roi);
        }
        self.plugin.planned_with_it()?;
        // (Drawn where it was thought to be, it would be cut off there.)
        let misplaced = &self.plugin.misplaced;
        if misplaced.swap(false, std::sync::atomic::Ordering::Relaxed) {
            bae_gpu::warm_up::request_redraw();
            let why = format!("{}: it draws elsewhere than planned", self.def.name);
            return Err(RenderError::Unfinished(why));
        }
        let excess = &self.plugin.excess;
        match excess.keep_from(params, input.rect, || {
            self.render_cpu(ctx, params, input, output_roi)
        }) {
            Ok(image) => Ok(image),
            // From now on frames come with what it asked for: this one again,
            // too, not without the effect.
            Err(e) if asked_more(&e, params.comp_layers) => {
                if e == RunnerError::NeedsTimes.to_string() {
                    self.read_times
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                bae_gpu::warm_up::request_redraw();
                Err(RenderError::Unfinished(e))
            }
            // The picture before stays until its idle hooks are done.
            Err(e) if e == idle::BUSY => {
                let _ = self.plugin.planned_with_it();
                Err(RenderError::Unfinished(e))
            }
            Err(e) => {
                tracing::warn!("{}: {e}", self.def.name);
                // The frame shows the layer without the effect: an export
                // says so. A frame given up because nobody wanted it any
                // more is not a failure.
                if e == RunnerError::Abandoned.to_string() {
                    return Ok(input.clone());
                }
                let own = self.own.as_ref();
                let asks = [
                    LayerDetail::Facts,
                    LayerDetail::Keys,
                    LayerDetail::Trees,
                    LayerDetail::Effects,
                ];
                let asks = asks.map(|what| RunnerError::NeedsLayers(what).to_string());
                let own = own.filter(|_| !asks.contains(&e));
                let Some(own) = own else {
                    bae_render::effect::effect_failed(&self.def.name, &e);
                    return Ok(input.clone());
                };
                // (It does not look like the plug-in's.)
                let instead = format!("{e}; {OWN_INSTEAD}");
                bae_render::effect::effect_failed(&self.def.name, &instead);
                if !self
                    .gave_up
                    .swap(true, std::sync::atomic::Ordering::Relaxed)
                {
                    tracing::warn!("{}: BAE's own renders it from now on", self.def.name);
                    own.comes_back();
                }
                own.effect.item().render(ctx, params, input, output_roi)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first frame a plug-in reads layers' properties in is rendered again
    /// with them, once: never without end when there are none to send.
    #[test]
    fn a_frame_is_planned_again_only_for_properties_that_exist() {
        let main = PrimPath::new("/comps/main").unwrap();
        let mut comp = bae_render::RenderComp::new(main, 8, 8);
        let solid = bae_render::LayerContent::Solid {
            color: [1.0; 4],
            width: 8,
            height: 8,
        };
        let path = PrimPath::new("/comps/main/layers/a").unwrap();
        comp.layers = vec![bae_render::RenderLayer::new(path, solid)];
        let detail = bae_render::effect::LayerDetail::Placement;
        let mut layers = bae_render::graph::scene_layers(&comp, None, detail);
        let [facts, trees] = [LayerDetail::Facts, LayerDetail::Trees]
            .map(|what| RunnerError::NeedsLayers(what).to_string());
        assert!(!asked_more(&facts, &layers), "nothing is known of them");
        layers[0].ae_id = Some(7);
        assert!(asked_more(&facts, &layers) && asked_more(&trees, &layers));
        assert!(!asked_more("SMART_RENDER failed (512)", &layers));
        assert!(asked_more(&RunnerError::NeedsTimes.to_string(), &[]));
        layers[0].facts = Some(Arc::default());
        assert!(!asked_more(&facts, &layers) && asked_more(&trees, &layers));
        let keys = RunnerError::NeedsLayers(LayerDetail::Keys).to_string();
        assert!(asked_more(&keys, &layers));
        layers[0].curves = Some(Arc::default());
        assert!(!asked_more(&keys, &layers));
        layers[0].tree = Some(Arc::new(bae_render::effect::TreeNode {
            prim_type: "Layer".into(),
            attrs: Vec::new(),
            children: Vec::new(),
        }));
        assert!(!asked_more(&trees, &layers));
        assert!(!asked_more(&trees, &[]));
    }

    /// A layer's keyframes are made ready for runners once, and go with the state of the
    /// document they are of: dragging a layer does not pile them up.
    #[test]
    fn keyframes_go_with_their_state() {
        let curves = Arc::new(bae_render::effect::LayerCurves::default());
        let (first, again) = (key_set(&curves), key_set(&curves));
        let streams = first.streams.as_ref().unwrap();
        assert!(Arc::ptr_eq(streams, again.streams.as_ref().unwrap()));
        let held = Arc::downgrade(streams);
        drop((first, again));
        assert!(held.upgrade().is_some());
        drop(curves);
        assert!(held.upgrade().is_none());
    }

    /// The requested region follows the input when the renderer hands it at
    /// another resolution than the frame's; at the frame's it is unchanged.
    #[test]
    fn the_requested_region_is_in_the_inputs_pixels() {
        let roi = IRect::new(0, 0, 960, 540);
        // Half-resolution frame, half-resolution input: as asked.
        assert_eq!(roi_at_input_scale(roi, 0.5, 2.0), roi);
        // Half-resolution frame, full-resolution input: the whole layer.
        assert_eq!(
            roi_at_input_scale(roi, 0.5, 1.0),
            IRect::new(0, 0, 1920, 1080)
        );
        // Odd edges grow outwards.
        assert_eq!(
            roi_at_input_scale(IRect::new(-3, 5, 7, 9), 0.5, 1.0),
            IRect::new(-6, 10, 14, 18)
        );
        assert_eq!(
            roi_at_input_scale(IRect::new(1, 1, 3, 3), 1.0, 2.0),
            IRect::new(0, 0, 2, 2)
        );
    }

    /// A process that stands in for a runner: it runs until its input
    /// closes (when the runner is dropped).
    fn stand_in() -> Runner {
        #[cfg(windows)]
        let program = std::path::Path::new(r"C:\Windows\System32\more.com");
        #[cfg(not(windows))]
        let program = std::path::Path::new("/bin/cat");
        Runner::start(program).unwrap()
    }

    /// Memory is taken while it fits under the cap (the first runner
    /// always) and given back; giving back more than was taken does not
    /// wrap.
    #[test]
    fn runner_memory_is_taken_up_to_the_cap_and_given_back() {
        let mb = 1u64 << 20;
        let slots = Slots::default();
        // The first is allowed even when it alone is over the cap.
        assert!(slots.take(300 * mb, 200 * mb));
        assert!(!slots.take(mb, 200 * mb));
        slots.give(300 * mb);
        assert!(slots.take(100 * mb, 200 * mb) && slots.take(100 * mb, 200 * mb));
        assert!(!slots.take(mb, 200 * mb));
        slots.give(100 * mb);
        assert!(slots.take(100 * mb, 200 * mb));
        slots.give(900 * mb);
        assert_eq!(slots.taken(), 0);
    }

    /// An eighth of the memory, at 8 times a runner's frames (input and
    /// output): 16 GB keeps 4 runners rendering 8-bit 4K, 16 at 1080p.
    #[test]
    fn the_runner_budget_follows_the_memory_and_the_frames() {
        let gb = 1u64 << 30;
        let budget = ahead_budget_for(Some(16 * gb));
        assert_eq!(budget, 2 * gb);
        let frame = |w: u64, h: u64| (2 * w * h * 4) as usize;
        assert_eq!(budget / runner_charge(frame(3840, 2160)), 4);
        assert_eq!(budget / runner_charge(frame(1920, 1080)), 16);
        assert_eq!(runner_charge(frame(64, 64)), 64 << 20);
        assert_eq!(ahead_budget_for(None), gb);
        assert!(ahead_budget() > 0);
    }

    /// A frame rendered ahead gets what its time asks for, from a plug-in that can draw a
    /// part.
    #[test]
    fn a_frame_ahead_gets_no_more_than_it_is_asked_for() {
        let glow = IRect::new(-12850, -9700, 13050, 9800);
        let comp = IRect::new(-20, -12, 220, 132);
        let now = IRect::new(0, 0, 200, 120);
        assert_eq!(ahead_output(glow, Some(comp), now, true), Some(comp));
        assert_eq!(ahead_output(now, Some(comp), now, true), Some(now));
        // Nobody says.
        assert_eq!(ahead_output(glow, None, now, true), Some(comp));
        // It draws all or nothing.
        assert_eq!(ahead_output(glow, Some(comp), now, false), Some(glow));
        let away = IRect::new(500, 0, 700, 120);
        assert_eq!(ahead_output(now, Some(away), now, true), None);
    }

    /// More runners only as long as 3 GB stay free, and all together hold no
    /// more than their share.
    #[test]
    fn there_is_room_for_as_many_runners_as_the_memory_allows() {
        let (mb, gb) = (1u64 << 20, 1u64 << 30);
        // 16 GB: 2 GB for runners. Deep Glow 2 at 4K holds 1170 MB: its own
        // is all there is room for; S_Glow's 590 MB leave room for two more.
        let room = |each, free, held| room_for(each, Some(free), held, 2 * gb, 0);
        assert_eq!(room(1170 * mb, 8 * gb, 1170 * mb), 0);
        assert_eq!(room(590 * mb, 8 * gb, 590 * mb), 2);
        assert_eq!(room(64 * mb, 8 * gb, 34 * mb), 31);
        // Little is free.
        assert_eq!(room(64 * mb, 3 * gb + 200 * mb, 34 * mb), 3);
        assert_eq!(room(64 * mb, 2 * gb, 34 * mb), 0);
        // The system does not tell.
        assert_eq!(room_for(590 * mb, None, 0, 2 * gb, 0), 3);
        // The first two are only for the system's memory to allow.
        let few_of = |each, free| room_for(each, Some(free), each, 2 * gb, 2);
        let few = |free| few_of(1170 * mb, free);
        assert_eq!([few(8 * gb), few(5 * gb), few(4 * gb)], [2, 1, 0]);
        // Runners that hold 0.6 GB between two frames and 3.3 GB in one: with its own and
        // one more there is no room for a third, though 6.4 GB are free then.
        let work = |free, others: u64| room_at_work(3300 * mb, Some(free), others * (2700 * mb));
        assert_eq!([work(7 * gb, 1), work(6400 * mb, 2)], [1, 0]);
        assert_eq!(few_of(3300 * mb, 6500 * mb), 1);
    }

    /// Own runners work one after another, those that render ahead at once.
    #[test]
    fn what_runners_hold_goes_up_and_down() {
        let own = [[100, 600, 100], [150, 1800, 100], [900, 900, 200]];
        let ahead = [[0, 1800, 100], [1800, 1800, 100]];
        let swing = swing_of(&own, ahead.into_iter());
        assert_eq!((swing.up, swing.down), (1650 + 1800, 50 + 700 + 1700));
        assert_eq!(swing_of(&[], std::iter::empty()), Swing::default());
    }

    /// A preview that filled the memory it may have leaves plug-ins their runners, until
    /// next to nothing is left.
    #[test]
    fn a_full_preview_leaves_room_for_runners() {
        let (mb, gb) = (1u64 << 20, 1u64 << 30);
        let runners = |available, reclaimable| {
            let free = for_runners(available, reclaimable);
            room_for(590 * mb, Some(free), 590 * mb, 2 * gb, 2)
        };
        // (As a Mac with 16 GB said, playing 4K.)
        assert_eq!(runners(2600 * mb, 5100 * mb), 2);
        assert_eq!(runners(900 * mb, 5100 * mb), 0);
        // Windows says the same twice.
        assert_eq!(for_runners(7 * gb, 7 * gb), 7 * gb);
    }

    /// A plug-in starts only as many runners to render ahead as the memory
    /// the others left allows: none, and its frames render in its own
    /// runner.
    #[test]
    fn a_plugin_starts_only_the_runners_the_budget_leaves() {
        let mb = 1u64 << 20;
        let slots = Slots::default();
        let mut ahead = Ahead::default();
        // Others hold 300 of 400 MB.
        assert!(slots.take(300 * mb, 400 * mb));
        let take =
            |ahead: &mut Ahead| Plugin::take_ahead_slots(ahead, 2, &slots, 400 * mb, 100 * mb);
        assert_eq!(take(&mut ahead), 1);
        assert_eq!((slots.taken(), ahead.charged), (400 * mb, 100 * mb));
        ahead.starting = 1;
        assert_eq!(take(&mut ahead), 0);
        // The others give theirs back: this one gets its second.
        slots.give(300 * mb);
        assert_eq!(take(&mut ahead), 1);
        assert_eq!(ahead.charged, 200 * mb);
        // Its runners stop: all of it goes back.
        ahead.starting = 2;
        Plugin::release_ahead(&mut ahead, &slots);
        ahead.starting = 1;
        Plugin::release_ahead(&mut ahead, &slots);
        assert_eq!((slots.taken(), ahead.charged), (0, 0));
    }

    /// Beyond the few effects used last the others are in the way; one that comes up
    /// again and again stays, however long a frame takes.
    #[test]
    fn runners_nothing_uses_go_first() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let few = FEW_OWN as u64;
        assert_eq!(used_before((0..few).map(at).collect()), Some(at(0)));
        assert_eq!(used_before((0..5).map(at).collect()), None);
        assert_eq!(
            used_before((0..few + 4).rev().map(at).collect()),
            Some(at(4))
        );

        let mut once = State::default();
        once.note_use(at(0));
        assert!(!once.in_use(at(3)));
        // Three calls a frame, a frame every 8 s.
        let mut playing = State::default();
        for frame in 0..3 {
            for call in 0..3 {
                playing.note_use(at(8 * frame) + Duration::from_millis(100 * call));
            }
        }
        assert!(playing.in_use(at(24)));
        assert!(!playing.in_use(at(40)));
    }

    /// `n` plug-ins with a runner each, the first used last at `t0`, the others a second
    /// after each other.
    fn opened(n: u64, t0: Instant) -> Vec<Arc<Plugin>> {
        let one = |i| {
            let plugin = unstartable(&format!("Open {i}"));
            let mut state = plugin.state.lock();
            state.runner = Some(stand_in());
            state.note_use(t0 + Duration::from_secs(i));
            drop(state);
            plugin
        };
        (0..n).map(one).collect()
    }

    fn running(plugins: &[Arc<Plugin>]) -> Vec<bool> {
        let runs = |p: &Arc<Plugin>| p.state.lock().runner.is_some();
        plugins.iter().map(runs).collect()
    }

    /// The computer that stood still had a card of 24 GB, of which a renderer held 20:
    /// not one more process then. Without other programs there is room.
    #[test]
    fn processes_no_frame_waits_for_leave_the_card_to_others() {
        let gb = |gb: f64| (gb * f64::from(1 << 30)) as u64;
        let room = |total, used| room_on_card(gb(total), Some(gb(used)));
        assert_eq!(
            [20., 18.5, 10., 3.].map(|u| room(24., u)),
            [false, false, true, true]
        );
        assert_eq!([5., 3.].map(|u| room(8., u)), [false, true]);
        assert_eq!([1., 0.5].map(|u| room(4., u)), [false, false]);
        // Windows does not say.
        assert!(!room_on_card(gb(24.), None));
        // Graphics in the processor use the system's memory, which is looked at too.
        assert!(room_on_card(128 << 20, Some(100 << 20)) && room_on_card(128 << 20, None));
    }

    /// One start at a time, whichever plug-in's, and a pause after it.
    #[test]
    fn runners_start_one_after_another() {
        let starts = Starts::default();
        let now = Instant::now();
        let mut turn = starts.turn(now).unwrap();
        assert!(starts.turn(now + SETTLED).is_none());
        turn.then = SETTLED;
        drop(turn);
        assert!(starts.turn(now).is_none());
        let turn = starts.turn(Instant::now() + SETTLED).unwrap();
        // Nothing had to be started: the next may at once.
        drop(turn);
        assert!(starts.turn(Instant::now()).is_some());
    }

    /// Without room on the card nothing is started, and the plug-in may render ahead
    /// later; one that cannot start does not.
    #[test]
    fn no_runner_starts_on_a_full_card() {
        let starts = Starts::default();
        let plugin = unstartable("Full");
        let start = |room: bool| {
            plugin.ahead.lock().starting = 1;
            let process = std::sync::atomic::AtomicU32::new(0);
            let turn = starts.turn(Instant::now() + 2 * CARD_WAIT);
            plugin.start_ahead_runner(&default_warm_up(1), &process, || room, turn);
            assert_eq!(process.into_inner(), NO_PROCESS);
            let ahead = plugin.ahead.lock();
            (ahead.starting, ahead.runners, ahead.off)
        };
        assert_eq!(start(false), (0, 0, false));
        assert!(starts.turn(Instant::now() + CARD_WAIT / 2).is_none());
        assert_eq!(start(true), (0, 0, true));
    }

    /// Of a card nearly full the runners unused for 10 s go, those used since and one
    /// that renders a frame every 15 s stay; with room on it none goes.
    #[test]
    fn a_card_nearly_full_gets_room() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let slots = Slots::default();
        let plugins = opened(6, t0);
        plugins[0].state.lock().note_use(at(15));
        let stop = |now, left| idle_runners(&plugins, now, &slots, true, Some(left), true).len();
        assert_eq!(stop(at(30), CARD_ROOM), 0);
        assert_eq!(stop(at(13), CARD_ROOM - 1), 3);
        assert_eq!(running(&plugins), [true, false, false, false, true, true]);
        assert_eq!(stop(at(29), CARD_ROOM - 1), 2);
        assert_eq!(running(&plugins), [true, false, false, false, false, false]);
        // One that needs room at once does not stop itself.
        assert!(in_the_way(&plugins, &plugins[0], at(90), &slots).is_empty());
        assert_eq!(in_the_way(&plugins, &plugins[1], at(90), &slots).len(), 1);
    }

    /// Where the card's memory is not known the [`FEW_OWN`] used last stay.
    #[test]
    fn of_many_runners_a_few_stay() {
        let t0 = Instant::now();
        let slots = Slots::default();
        let few = FEW_OWN as u64;
        let plugins = opened(few + 4, t0);
        let now = t0 + Duration::from_secs(few + 60);
        let stop = |count| idle_runners(&plugins, now, &slots, true, None, count).len();
        assert_eq!(stop(false), 0);
        assert_eq!(stop(true), 4);
        assert_eq!(stop(true), 0);
        let stay = running(&plugins);
        assert!(!stay[..4].contains(&true) && !stay[4..].contains(&false));
    }

    /// A frame that needs more plug-ins than there is room for: every one starts at
    /// most once more, none in the frames after, whichever rule applies and however
    /// long a frame takes.
    #[test]
    fn plugins_of_every_frame_stay_whatever_the_room() {
        let slots = Slots::default();
        for (left, frame) in [(Some(CARD_ROOM / 3), 30), (None, 30), (Some(0), 4)] {
            let plugins: Vec<_> = (0..FEW_OWN + 6)
                .map(|i| unstartable(&format!("Frame {i}")))
                .collect();
            let t0 = Instant::now();
            let mut starts = [0; 5];
            for (n, started) in starts.iter_mut().enumerate() {
                for (i, plugin) in plugins.iter().enumerate() {
                    let part = Duration::from_secs(frame) * i as u32 / plugins.len() as u32;
                    let now = t0 + Duration::from_secs(frame) * n as u32 + part;
                    if plugin.state.lock().runner.is_none() {
                        drop(in_the_way(&plugins, plugin, now, &slots));
                        plugin.state.lock().runner = Some(stand_in());
                        *started += 1;
                    }
                    // Some call a plug-in ten times for a frame.
                    for call in 0..10 {
                        let call = now + Duration::from_millis(call);
                        plugin.state.lock().note_use(call);
                    }
                    drop(idle_runners(&plugins, now, &slots, true, left, true));
                }
            }
            assert_eq!(starts[0], plugins.len());
            assert!(starts[1] <= plugins.len(), "{starts:?}");
            assert_eq!(starts[2..], [0; 3], "{left:?}, a frame in {frame} s");
        }
    }

    /// Runners rendering ahead idle for 30 s (also those holding a frame
    /// nothing took) and the effect's own runner unused for 30 minutes, 5
    /// when memory is short, are stopped and what they held is given back;
    /// then the plug-in starts runners to render ahead again. Busy ones,
    /// recent ones and the runner of a plug-in that asked for idle time
    /// stay.
    #[test]
    fn idle_runners_are_stopped_and_start_again_when_needed() {
        let mb = 1u64 << 20;
        let plugin = unstartable("Idle");
        let slots = Slots::default();
        let take =
            |ahead: &mut Ahead| Plugin::take_ahead_slots(ahead, 2, &slots, 400 * mb, 100 * mb);
        let t0 = Instant::now();
        {
            let mut ahead = plugin.ahead.lock();
            assert_eq!(take(&mut ahead), 2);
            ahead.idle.push(((stand_in(), None), t0));
            ahead
                .idle
                .push(((stand_in(), None), t0 + Duration::from_secs(20)));
            ahead.runners = 2;
            let mut state = plugin.state.lock();
            state.runner = Some(stand_in());
            state.used = Some(t0);
        }
        // A frame rendered ahead that nothing asked for holds the third.
        {
            let mut ahead = plugin.ahead.lock();
            assert_eq!(
                Plugin::take_ahead_slots(&mut ahead, 3, &slots, 400 * mb, 100 * mb),
                1
            );
            ahead.runners = 3;
            let job = std::thread::spawn(|| -> Rendered {
                (Some((stand_in(), None)), Ok(Default::default()), None)
            });
            while !job.is_finished() {
                std::thread::sleep(Duration::from_millis(5));
            }
            ahead.frames.push(AheadFrame {
                effect: PrimPath::new("/comp/layers/solid/effects/fx").unwrap(),
                time: Time::ZERO,
                values: Vec::new(),
                kept: 0,
                masks: Vec::new(),
                document: None,
                frame: default_warm_up(0).frame,
                output: IRect::new(0, 0, 1, 1),
                at: 0,
                job,
                started: t0,
            });
        }
        // 10 s later: nothing is idle long enough.
        assert!(
            plugin
                .reclaim(t0 + Duration::from_secs(10), &slots, true, None)
                .is_empty()
        );
        // 31 s: the first runner rendering ahead and the one whose frame
        // nothing took.
        let stopped = plugin.reclaim(t0 + Duration::from_secs(31), &slots, true, None);
        assert_eq!(stopped.len(), 2);
        {
            let ahead = plugin.ahead.lock();
            assert_eq!(
                (ahead.runners, ahead.frames.len(), ahead.discarded),
                (1, 0, 1)
            );
        }
        assert_eq!(slots.taken(), 100 * mb);
        assert!(plugin.state.lock().runner.is_some());
        // 6 minutes: the other one; the own runner stays while memory
        // allows, and goes when it is short.
        let lost = bae_render::effect::readiness_generation();
        let stopped = plugin.reclaim(t0 + Duration::from_secs(360), &slots, true, None);
        assert_eq!(stopped.len(), 1);
        assert_eq!(slots.taken(), 0);
        assert!(plugin.state.lock().runner.is_some());
        assert_eq!(bae_render::effect::readiness_generation(), lost);
        let stopped = plugin.reclaim(t0 + Duration::from_secs(360), &slots, false, None);
        assert_eq!(stopped.len(), 1);
        assert!(plugin.state.lock().runner.is_none());
        assert!(bae_render::effect::readiness_generation() > lost);
        // With room, 30 minutes.
        let roomy = unstartable("Roomy");
        roomy.state.lock().runner = Some(stand_in());
        roomy.state.lock().used = Some(t0);
        assert!(
            roomy
                .reclaim(t0 + Duration::from_secs(29 * 60), &slots, true, None)
                .is_empty()
        );
        assert_eq!(
            roomy
                .reclaim(t0 + Duration::from_secs(30 * 60), &slots, true, None)
                .len(),
            1
        );
        // Playback again: the plug-in starts its runners to render ahead.
        {
            let mut ahead = plugin.ahead.lock();
            assert!(!ahead.off);
            assert_eq!((ahead.runners, ahead.idle.len(), ahead.charged), (0, 0, 0));
            assert_eq!(take(&mut ahead), 2);
        }
        // A plug-in with idle hooks keeps its own runner; one rendering is
        // left alone.
        let hooked = unstartable("Hooked");
        {
            let mut state = hooked.state.lock();
            state.runner = Some(stand_in());
            state.used = Some(t0);
            state.idle = true;
        }
        assert!(
            hooked
                .reclaim(t0 + Duration::from_secs(3600), &slots, true, None)
                .is_empty()
        );
        let busy = unstartable("Busy");
        busy.state.lock().runner = Some(stand_in());
        busy.state.lock().used = Some(t0);
        let rendering = busy.state.lock();
        assert!(
            busy.reclaim(t0 + Duration::from_secs(3600), &slots, true, None)
                .is_empty()
        );
        drop(rendering);
        assert_eq!(
            busy.reclaim(t0 + Duration::from_secs(3600), &slots, true, None)
                .len(),
            1
        );
    }

    /// A frame the plug-in could not render shows the layer without it and
    /// says so: an export lists the effect with its frames.
    #[test]
    fn a_frame_the_plugin_could_not_render_is_reported() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let def = EffectDef {
            match_name: "TEST Broken".into(),
            name: "Broken".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let effect = AexEffect::new(
            def,
            unstartable("Broken"),
            Vec::new(),
            EffectCaps::default(),
        );
        let input = bae_render::testing::upload(
            &gpu,
            IRect::new(0, 0, 4, 2),
            1.0,
            &[[0.2, 0.4, 0.6, 1.0]; 8],
        )
        .unwrap();
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/broken").unwrap(),
            effect: "TEST Broken".into(),
            enabled: true,
            params: Vec::new(),
        };
        let params = EffectParams::new(&instance);
        let _ = bae_render::effect::take_effect_failures();
        let out =
            bae_render::testing::render_effect(&gpu, &effect, &params, &input, input.rect).unwrap();
        // The input, unchanged.
        let pixels = bae_render::testing::read_pixels(&gpu, &out).unwrap();
        assert!((pixels[0][0] - 0.2).abs() < 1e-3, "{:?}", pixels[0]);
        let failures = bae_render::effect::take_effect_failures();
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert_eq!(failures[0].effect, "Broken");
        assert!(
            failures[0].message.contains("runner"),
            "{}",
            failures[0].message
        );
    }

    /// An effect of BAE's own that a plug-in takes the place of renders the frame
    /// the plug-in could not, and every one after it: it is registered again.
    #[test]
    fn baes_own_effect_comes_back_when_the_plugin_fails() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static RENDERED: AtomicU32 = AtomicU32::new(0);
        struct Baes(EffectDef);
        impl Effect for Baes {
            fn def(&self) -> &EffectDef {
                &self.0
            }
            fn render(
                &self,
                _: &mut EncodeContext<'_>,
                _: &EffectParams<'_>,
                input: &GpuImage,
                _: IRect,
            ) -> Result<GpuImage, RenderError> {
                RENDERED.fetch_add(1, Ordering::Relaxed);
                Ok(input.clone())
            }
        }
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let def = |plugin| EffectDef {
            match_name: "TEST Own".into(),
            name: "Own".into(),
            category: String::new(),
            plugin,
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let registries = bae_plugin::AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let (owner, id) = (
            bae_app::Owner::Core,
            bae_render::effect::registry_id("TEST Own"),
        );
        let baes = Arc::new(Baes(def(None)));
        let (effects, definitions) = (&registries.effects, &registries.definitions);
        effects.replace(owner.clone(), id.as_ref(), baes).unwrap();
        definitions
            .replace(owner, id.as_ref(), Arc::new(def(None)))
            .unwrap();

        let own = Own::of(&registries, &id).unwrap();
        let theirs = def(Some(bae_model::effect::PluginRef {
            id: crate::catalog::OWNER.into(),
            version: "1".into(),
        }));
        let caps = EffectCaps::default();
        let mut effect = AexEffect::new(theirs.clone(), unstartable("Own"), Vec::new(), caps);
        effect.own = Some(own);
        let effect = Arc::new(effect);
        AexEffect::track(&effect);
        let plugin = bae_app::Owner::plugin(crate::catalog::OWNER);
        effects
            .replace(plugin.clone(), id.as_ref(), effect.clone())
            .unwrap();
        definitions
            .replace(plugin, id.as_ref(), Arc::new(theirs))
            .unwrap();
        // Found once more, the plug-in still has it.
        assert!(
            Own::of(&registries, &id)
                .unwrap()
                .def
                .item()
                .plugin
                .is_none()
        );

        let rect = IRect::new(0, 0, 4, 2);
        let input = bae_render::testing::upload(&gpu, rect, 1.0, &[[0.2; 4]; 8]).unwrap();
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/own").unwrap(),
            effect: "TEST Own".into(),
            enabled: true,
            params: Vec::new(),
        };
        assert!(effect.resolve_alias(&instance).is_none());
        let params = EffectParams::new(&instance);
        bae_render::testing::render_effect(&gpu, &*effect, &params, &input, rect).unwrap();
        assert_eq!(RENDERED.load(Ordering::Relaxed), 1);
        // The frame is not what the plug-in makes of it: an export says so.
        assert_eq!(bae_render::effect::take_effect_failures().len(), 1);
        let registered = definitions.snapshot().get(&id).unwrap().clone();
        assert!(registered.plugin.is_none());
        assert!(effects.snapshot().get(&id).unwrap().def().plugin.is_none());
        // A frame that was planned with the plug-in's: it is not started again.
        bae_render::testing::render_effect(&gpu, &*effect, &params, &input, rect).unwrap();
        assert_eq!(RENDERED.load(Ordering::Relaxed), 2);
        assert!(bae_render::effect::take_effect_failures().is_empty());
        // Whoever has the plug-in's still, gets it too.
        let (now, same) = effect.resolve_alias(&instance).unwrap();
        assert!(now.def().plugin.is_none() && same == instance);
    }

    /// Where Deep Glow is installed BAE draws it, but not an effect with something
    /// only the plug-in has, and not once the user turned that off. Each time it is
    /// another effect in the registry: viewers draw their frames anew.
    #[test]
    fn baes_glow_stands_in_for_the_installed_one() {
        use bae_render::effect::{DEEP_GLOW_ID, ParameterKeys};
        struct Glow(EffectDef);
        impl Effect for Glow {
            fn def(&self) -> &EffectDef {
                &self.0
            }
            fn stand_in(&self, plugin: &EffectDef) -> Option<Arc<dyn Effect>> {
                Some(Arc::new(Glow(plugin.clone())))
            }
            /// It draws what has no parameter 9.
            fn resolve_alias_by_keys(
                &self,
                instance: &bae_render::RenderEffect,
                keys: &mut dyn FnMut(&[u32]) -> Vec<ParameterKeys>,
            ) -> Option<(Arc<dyn Effect>, bae_render::RenderEffect)> {
                let draws = instance.param(9).is_none() && keys(&[9]).is_empty();
                let glow: Arc<dyn Effect> = Arc::new(Glow(self.0.clone()));
                draws.then(|| (glow, instance.clone()))
            }
            fn render(
                &self,
                _: &mut EncodeContext<'_>,
                _: &EffectParams<'_>,
                input: &GpuImage,
                _: IRect,
            ) -> Result<GpuImage, RenderError> {
                Ok(input.clone())
            }
        }
        let def = |name: &str| EffectDef {
            match_name: format!("TEST {name}"),
            name: name.into(),
            category: "Plugin Everything".into(),
            plugin: Some(bae_model::effect::PluginRef {
                id: crate::catalog::OWNER.into(),
                version: "1".into(),
            }),
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let registries = bae_plugin::AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let effects = &registries.effects;
        effects
            .register_arc(bae_app::Owner::Core, DEEP_GLOW_ID, Arc::new(Glow(def(""))))
            .unwrap();
        let theirs = def("Deep Glow");
        let plugin = unstartable("Deep Glow");
        let mut first = AexEffect::new(theirs.clone(), plugin, Vec::new(), EffectCaps::default());
        first.registries = Some(registries.clone());
        let drawn = |def| crate::catalog::drawn_by_bae(&registries, def, &Vec::new());
        let ours = drawn(&theirs);
        assert!(ours.is_some());
        assert!(drawn(&def("Other")).is_none());
        first.again(ours);

        let id = bae_render::effect::registry_id("TEST Deep Glow").into_owned();
        let now = || effects.get(&id).unwrap();
        let instance = |params| bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/glow").unwrap(),
            effect: "TEST Deep Glow".into(),
            enabled: true,
            params,
        };
        let plain = instance(Vec::new());
        let other = instance(vec![(9, Value::Int(2))]);
        let draws = |e: &bae_render::RenderEffect| {
            now()
                .resolve_alias_by_keys(e, &mut |_| Vec::new())
                .is_some()
        };
        assert!(draws(&plain));
        assert!(!now().may_wait() && now().variant() == 1);

        // The plug-in is needed too now, and viewers have to wait for it elsewhere.
        let export = now();
        assert!(!draws(&other));
        assert!(!Arc::ptr_eq(&export, &now()) && now().may_wait());
        assert!(draws(&plain) && !draws(&other));
        let before = now();
        assert!(!draws(&other) && Arc::ptr_eq(&before, &now()), "once");
        // An export that began before goes on with what it has.
        let exported = export.resolve_alias_by_keys(&other, &mut |_| Vec::new());
        assert!(exported.is_none() && Arc::ptr_eq(&before, &now()));
        // Its value at another time counts.
        let keyed = now().resolve_alias_by_keys(&plain, &mut |ids| {
            let keys = |id: &u32| ParameterKeys {
                id: *id,
                keys: Vec::new(),
                spatial: false,
                expression: None,
            };
            ids.iter().map(keys).collect()
        });
        assert!(keyed.is_none());

        let glow = &crate::catalog::REPLACEMENTS[0];
        crate::catalog::draw(glow, false);
        assert!(!draws(&plain) && now().may_wait() && now().variant() == 0);
        crate::catalog::draw(glow, true);
        assert!(draws(&plain) && now().variant() == 1);
    }

    /// The time units of AE's projects (`cdta` of comps at these rates).
    #[test]
    fn time_is_counted_as_in_ae() {
        let base = |num, den| ae_time_base(bae_model::FrameRate { num, den });
        assert_eq!(base(24, 1), [24576, 1024]);
        assert_eq!(base(25, 1), [25600, 1024]);
        assert_eq!(base(30, 1), [30720, 1024]);
        assert_eq!(base(2997, 125), [23976, 1000]);
        assert_eq!(base(2997, 100), [23976, 800]);
        assert_eq!(base(2997, 50), [23976, 400]);
        // BAE's own rates are AE's decimal ones.
        assert_eq!(base(24000, 1001), [23976, 1000]);
        assert_eq!(base(30000, 1001), [23976, 800]);
        assert_eq!(base(60000, 1001), [23976, 400]);
        // What plug-ins are told in comps of other rates.
        for (rate, scale, step) in [
            (6, 24576, 4096),
            (10, 20480, 2048),
            (12, 24576, 2048),
            (15, 30720, 2048),
            (48, 24576, 512),
            (50, 25600, 512),
            (60, 30720, 512),
            (99, 25344, 256),
            (100, 25600, 256),
            (120, 30720, 256),
        ] {
            assert_eq!(base(rate, 1), [scale, step], "{rate} fps");
        }
        assert_eq!(base(12_500, 1000), [25600, 2048]);
        assert_eq!(base(14_985, 1000), [23976, 1600]);
    }

    /// `in_data`'s clock on a layer that is stretched or played backwards, as AE
    /// 26.2.1 told a plug-in.
    #[test]
    fn a_stretched_layers_clock_is_ae_s() {
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/blurs").unwrap(),
            effect: "TEST Blurs".into(),
            enabled: true,
            params: Vec::new(),
        };
        let mut params = EffectParams::new(&instance);
        let mut at = |rate: [u32; 2], stretch, seconds| {
            params.frame_rate = bae_model::FrameRate::new(rate[0], rate[1]);
            (params.layer_time_scale, params.time) = (stretch, Time::from_seconds(seconds));
            let at = AexEffect::at(&params);
            (at.time, at.step, at.scale)
        };
        assert_eq!(at([25, 1], 1.0, 0.4), (10240, 1024, 25600));
        assert_eq!(at([25, 1], 2.0, 0.1), (5120, 1024, 51200));
        assert_eq!(at([25, 1], 0.5, 0.8), (20480, 2048, 25600));
        assert_eq!(at([25, 1], 1.2, 0.5 / 1.2), (12800, 1024, 30719));
        assert_eq!(at([25, 1], -1.0, 2.6), (66551, -1024, 25600));
        assert_eq!(at([25, 1], -2.0, 1.25), (63983, -1024, 51200));
        assert_eq!(at([60, 1], 1.0, 0.5), (15360, 512, 30720));
        // Whole frames of 29.97 stay whole for hours.
        let frame = 200_000;
        let seconds = f64::from(frame) * 1001.0 / 30000.0;
        assert_eq!(at([30000, 1001], 1.0, seconds), (frame * 800, 800, 23976));
    }

    /// Frame memory for a frame with many layers does not stay for one with
    /// few; a frame that would take most of the memory left is not tried.
    #[test]
    fn frame_memory_for_many_layers_is_given_back() {
        let page = bae_aex_host::ipc::REGION_ALIGN;
        let mut runner = stand_in();
        assert!(!runner.frame_memory_fits(0));
        runner.frame_memory(4 * page).unwrap();
        let fits = [0, page, 4 * page, 5 * page].map(|len| runner.frame_memory_fits(len));
        assert_eq!(fits, [true, true, true, false]);
        runner.frame_memory(600 << 20).unwrap();
        let fits = [0, 1 << 20, 200 << 20].map(|len| runner.frame_memory_fits(len));
        assert_eq!(fits, [true, false, true]);
        assert_eq!(runner.frame_memory(1 << 20).unwrap().len, 1 << 20);

        let gib = 1 << 30;
        assert_eq!(too_large(gib, Some(3 << 30)), None);
        assert_eq!(too_large(gib, None), None);
        assert_eq!(too_large(100 << 20, Some(0)), None);
        assert!(too_large(gib, Some(1 << 30)).unwrap().contains("1024 MiB"));
    }

    /// A still layer at several times is one image of the frame.
    #[test]
    fn the_same_image_at_other_times_is_known() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let image = || {
            let rect = IRect::new(0, 0, 2, 1);
            bae_render::testing::upload(&gpu, rect, 1.0, &[[0.5; 4]; 2]).unwrap()
        };
        let (a, b) = (image(), image());
        let mut moved = a.clone();
        moved.rect = IRect::new(1, 0, 3, 1);
        assert!(same_image(Some(&a), Some(&a.clone())));
        assert!(!same_image(Some(&a), Some(&b)));
        assert!(!same_image(Some(&a), Some(&moved)));
        assert!(!same_image(Some(&a), None));
        assert!(same_image(None, None));
    }

    /// The expressions of a parameter are evaluated where the plug-in asked for
    /// them, as far from each frame; nothing is without an expression.
    #[test]
    fn values_asked_for_are_evaluated_for_the_next_frames() {
        let def = EffectDef {
            match_name: "TEST Slow".into(),
            name: "Slow".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let effect = AexEffect::new(def, unstartable("Slow"), Vec::new(), EffectCaps::default());
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/slow").unwrap(),
            effect: "TEST Slow".into(),
            enabled: true,
            params: Vec::new(),
        };
        let keys = |expression: Option<&str>| {
            [bae_render::effect::ParameterKeys {
                id: 1,
                keys: Vec::new(),
                spatial: false,
                expression: expression.map(str::to_owned),
            }]
        };
        let (driven, still) = (keys(Some("wiggle(2, 9)")), keys(None));
        let times = |keys: &[bae_render::effect::ParameterKeys], at: f64| {
            let params = EffectParams {
                parameter_keys: keys,
                time: Time::from_seconds(at),
                ..EffectParams::new(&instance)
            };
            effect.parameter_times(&params)
        };
        assert_eq!(times(&driven, 2.0), []);
        effect.learn_values(&instance.path, 2.0, &[1.5, 1.75, 1.5]);
        effect.learn_values(&instance.path, 3.0, &[2.5]);
        assert_eq!(times(&driven, 4.0), [3.5, 3.75].map(Time::from_seconds));
        assert_eq!(times(&still, 4.0), []);

        // Many more than 64 times, by another setting others: those of before go.
        let steps = |n: u32| (0..n).map(move |k| 5.0 - f64::from(k) / f64::from(n));
        let at = |n| steps(n).map(Time::from_seconds).rev().collect::<Vec<_>>();
        let params = EffectParams {
            time: Time::from_seconds(5.0),
            ..EffectParams::new(&instance)
        };
        let ask = |n| effect.again_with_values(&params, &steps(n).collect::<Vec<_>>());
        assert!(ask(300));
        assert!(at(300).iter().all(|t| times(&driven, 5.0).contains(t)));
        assert!(!effect.again_with_values(&params, &[]), "it got them");
        assert!(ask(301) && ask(302));
        let got = times(&driven, 5.0);
        assert!(at(302).iter().all(|t| got.contains(t)) && got.len() < 700);
        // Elsewhere in every try: the frame stays, and says so.
        assert!(!ask(303));
        assert_eq!(bae_render::effect::take_effect_failures().len(), 1);
        // Another effect of the same plug-in has its own.
        let other = PrimPath::new("/comp/layers/solid/effects/other").unwrap();
        assert_eq!(effect.learned_values(&other), [0.0; 0]);

        let grid = with_step_before(vec![1.0, 0.5, 0.75], 1.25);
        assert_eq!(grid, [0.5, 0.75, 1.0, 0.25]);
        assert_eq!(with_step_before(vec![1.0], 1.25), [1.0, 0.75]);
        assert_eq!(with_step_before(Vec::new(), 1.25), [0.0; 0]);
    }

    /// A path parameter is the mask the user chose, by the id the plug-in finds it by
    /// among the layer's masks; none chosen, or one that is gone, is none.
    #[test]
    fn a_path_parameter_is_the_chosen_mask() {
        let path = |name: &str| {
            let mask = format!("/comp/layers/solid/masks/{name}");
            PrimPath::new(&mask).unwrap()
        };
        let mask = |name: &str| bae_render::RenderMask {
            path: path(name),
            shape: Default::default(),
            mode: bae_render::MaskMode::Add,
            inverted: false,
            opacity: 1.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            motion: Vec::new(),
        };
        let masks = [mask("a"), mask("b")];
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/along").unwrap(),
            effect: "TEST Along".into(),
            enabled: true,
            params: Vec::new(),
        };
        let params = EffectParams {
            mask_paths: &masks,
            ..EffectParams::new(&instance)
        };
        let param = bae_aex_host::params::ParamDescriptor {
            index: 1,
            disk_id: bae_aex_host::params::DiskId(5),
            former_id: None,
            name: bae_aex_host::params::ParamName::new("Path".to_owned()).unwrap(),
            kind: ParamKind::Path { default_mask: 0 },
            flags: Default::default(),
            ui: Default::default(),
            custom_ui_size: None,
        };
        let told = |value: Option<Value>| AexEffect::value(&params, &param, value.as_ref(), 1.0);
        // (What goes to the runner with every frame.)
        let sent = super::masks(&params);
        let sent: Vec<_> = sent.iter().map(|m| (m.name.as_str(), m.id)).collect();
        assert_eq!(sent, [("a", 1), ("b", 2)], "as in AE");
        assert_eq!(told(Some(Value::PrimRef(path("b")))), ParamValue::Mask(2));
        for none in [
            None,
            Some(Value::String(String::new())),
            Some(Value::PrimRef(path("gone"))),
        ] {
            assert_eq!(told(none), ParamValue::Mask(0));
        }
    }

    /// Data only the plug-in can read changes between its keyframes: a frame
    /// there is not the one of another time, unless it holds.
    #[test]
    fn data_between_keyframes_is_drawn_at_every_time() {
        use bae_aex_host::params::{DiskId, ParamFlags, ParamName};
        use bae_model::{Interpolation, Keyframe};
        let def = EffectDef {
            match_name: "TEST Data".into(),
            name: "Data".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let param = |cannot_interp: bool| ParamDescriptor {
            index: 1,
            disk_id: DiskId(5),
            former_id: None,
            name: ParamName::new("Data".to_owned()).unwrap(),
            kind: ParamKind::ArbitraryData {
                arb_type: 1,
                default_flat: vec![0],
            },
            flags: ParamFlags {
                cannot_interp,
                ..ParamFlags::default()
            },
            ui: Default::default(),
            custom_ui_size: None,
        };
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/data").unwrap(),
            effect: "TEST Data".into(),
            enabled: true,
            params: Vec::new(),
        };
        let keys = |hold: bool| {
            let key = |time: f64, value: u8| {
                let mut keyframe = Keyframe::linear(bae_model::Value::Bytes(vec![value].into()));
                if hold {
                    keyframe.interp_out = Interpolation::Hold;
                }
                let time = Time::from_seconds(time);
                bae_render::effect::ParameterKey { time, keyframe }
            };
            [bae_render::effect::ParameterKeys {
                id: 5,
                keys: vec![key(1.0, 1), key(3.0, 2)],
                spatial: false,
                expression: None,
            }]
        };
        let varies = |cannot: bool, hold: bool| {
            let params = vec![param(cannot)];
            let caps = EffectCaps::default();
            let effect = AexEffect::new(def.clone(), unstartable("Data"), params, caps);
            [0.5, 1.0, 2.0, 3.0].map(|at| {
                effect.varies_with_time(&EffectParams {
                    parameter_keys: &keys(hold),
                    time: Time::from_seconds(at),
                    ..EffectParams::new(&instance)
                })
            })
        };
        assert_eq!(varies(false, false), [false, true, true, false]);
        assert_eq!(varies(false, true), [false; 4]);
        assert_eq!(varies(true, false), [false; 4]);
    }

    /// AE 26.2.1 draws a frame of a still layer again when the plug-in mixes something else
    /// into what it is kept under, or says that it varies as its parameters are now. What it
    /// did not say yet is taken for another picture.
    #[test]
    fn a_frame_is_another_picture_when_the_plug_in_says_so() {
        let def = EffectDef {
            match_name: "TEST Says".into(),
            name: "Says".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/says").unwrap(),
            effect: "TEST Says".into(),
            enabled: true,
            params: Vec::new(),
        };
        let at = |frame: i32| EffectParams {
            comp_time: Time::from_seconds(f64::from(frame)),
            document: 1,
            ..EffectParams::new(&instance)
        };
        // How the frames 0..4 are kept, and whether it goes by the time after them, for a
        // plug-in with these flags that says this of each.
        let kept = |caps: EffectCaps, says: fn(i32) -> (Option<bool>, Option<u64>)| {
            let effect = AexEffect::new(def.clone(), unstartable("Says"), Vec::new(), caps);
            let kept = [0, 1, 2, 3].map(|frame| {
                let (varies, mixed) = says(frame);
                let said = PreRendered {
                    bounds: Rect::default(),
                    times: Vec::new(),
                    input: None,
                    renders: Vec::new(),
                    values_at: Vec::new(),
                    moments_at: Vec::new(),
                    varies,
                    mixed,
                    whole: false,
                };
                effect.hear(&at(frame), &said);
                effect.kept_by(&at(frame))
            });
            // Another edit, or a frame it was not asked about.
            for unknown in [
                at(9),
                EffectParams {
                    document: 2,
                    ..at(1)
                },
            ] {
                assert_eq!(effect.kept_by(&unknown).0, effect.says_when() || kept[0].0);
            }
            (kept, effect.varies_with_time(&at(3)))
        };
        let smart = EffectCaps {
            smart_render: true,
            ..EffectCaps::default()
        };
        let mixes = EffectCaps {
            mix_guid_dependencies: true,
            ..smart
        };
        let asked = EffectCaps {
            non_param_vary: true,
            query_dynamic_flags: true,
            ..smart
        };
        let vary = EffectCaps {
            non_param_vary: true,
            ..smart
        };
        let quiet = |_| (None, None);
        assert_eq!(kept(smart, quiet), ([(false, 0); 4], false));
        assert_eq!(kept(vary, quiet), ([(true, 0); 4], true));
        // Another picture at every frame, at every other one, at none.
        let every = |f| (None, Some(f as u64 + 7));
        let numbers = [(false, 7), (false, 8), (false, 9), (false, 10)];
        assert_eq!(kept(mixes, every), (numbers, true));
        let pairs = |f| (None, Some(f as u64 / 2));
        let numbers = [(false, 0), (false, 0), (false, 1), (false, 1)];
        assert_eq!(kept(mixes, pairs), (numbers, false));
        assert_eq!(kept(mixes, |_| (None, Some(5))), ([(false, 5); 4], false));
        // It varies as it said when it was set up, or not as its parameters are now.
        let still = |_| (Some(false), None);
        assert_eq!(kept(asked, still), ([(false, 0); 4], false));
        let moves = |_| (Some(true), None);
        assert_eq!(kept(asked, moves), ([(true, 0); 4], true));
        assert_eq!(kept(asked, quiet), ([(true, 0); 4], true));
    }

    /// A project saved with BAE up to 0.2.1 has the value of a parameter that
    /// repeats an id under BAE's own number; an id another parameter has is
    /// that one's.
    #[test]
    fn an_old_projects_value_is_found_under_the_former_id() {
        use bae_aex_host::params::{DiskId, ParamName};
        let param = |index: u32, id: u32, former: Option<u32>| ParamDescriptor {
            index,
            disk_id: DiskId(id),
            former_id: former.map(DiskId),
            name: ParamName::new(format!("p{index}")).unwrap(),
            kind: ParamKind::Checkbox {
                default: false,
                label: String::new(),
            },
            flags: Default::default(),
            ui: Default::default(),
            custom_ui_size: None,
        };
        let def = EffectDef {
            match_name: "TEST Twice".into(),
            name: "Twice".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let params = vec![
            param(1, 36, None),
            param(2, 1036, Some(160)),
            param(3, 1048, Some(36)),
        ];
        let effect = AexEffect::new(def, unstartable("Twice"), params, EffectCaps::default());
        let values = |params: &[(u32, bool)]| {
            let instance = bae_render::RenderEffect {
                path: PrimPath::new("/comp/layers/solid/effects/twice").unwrap(),
                effect: "TEST Twice".into(),
                enabled: true,
                params: params
                    .iter()
                    .map(|&(id, on)| (id, Value::Bool(on)))
                    .collect(),
            };
            effect.values(&EffectParams::new(&instance), 1.0)
        };
        let none = ParamValue::None;
        let on = |on| ParamValue::Bool(on);
        assert_eq!(
            values(&[(36, true), (160, true)]),
            [on(true), on(true), none.clone()]
        );
        assert_eq!(
            values(&[(1036, true), (1048, false)]),
            [none, on(true), on(false)]
        );
    }

    /// The comp's shutter only for a layer that is motion blurred.
    #[test]
    fn a_blurred_layers_plug_in_is_told_the_shutter() {
        let def = EffectDef {
            match_name: "TEST Blurs".into(),
            name: "Blurs".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: false,
            gpu: false,
        };
        let effect = AexEffect::new(def, unstartable("Blurs"), vec![], EffectCaps::default());
        let instance = bae_render::RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/blurs").unwrap(),
            effect: "TEST Blurs".into(),
            enabled: true,
            params: Vec::new(),
        };
        let told = |motion_blur| {
            let params = EffectParams {
                motion_blur,
                shutter_angle: 360.0,
                shutter_phase: 0.0,
                ..EffectParams::new(&instance)
            };
            effect.context(&params).shutter
        };
        assert_eq!((told(false), told(true)), (None, Some([360.0, 0.0])));
    }

    /// A plug-in whose runner cannot start (its files are not there).
    fn unstartable(name: &str) -> Arc<Plugin> {
        let dir = std::env::temp_dir().join(format!("bae-aex-warm-{}", std::process::id()));
        Arc::new(Plugin::new(
            dir.join(format!("{name}.plugin")),
            0,
            name.to_owned(),
            dir.join("no-runner"),
            Notices::default(),
            format!("TEST {name}"),
            Arc::new(crate::learned::Learned::load(dir.join("learned.json"))),
        ))
    }

    fn queued(plugin: &Plugin) -> bool {
        plugin.queued.load(std::sync::atomic::Ordering::Acquire)
    }

    /// A frame given up because nobody wanted it any more stops the runner
    /// but is not a crash: three of them do not disable the effect.
    #[test]
    fn frames_given_up_are_not_crashes() {
        #[cfg(windows)]
        let program = std::path::Path::new(r"C:\Windows\System32\more.com");
        #[cfg(not(windows))]
        let program = std::path::Path::new("/bin/cat");
        let plugin = unstartable("GivenUp");
        for _ in 0..3 {
            plugin.state.lock().runner = Some(Runner::start(program).unwrap());
            let e = plugin
                .with_runner(|_| -> Result<(), RunnerError> { Err(RunnerError::Abandoned) })
                .unwrap_err();
            assert_eq!(e, RunnerError::Abandoned.to_string());
            assert!(plugin.state.lock().runner.is_none());
        }
        let state = plugin.state.lock();
        assert!(!state.disabled);
        assert!(state.crashes.is_empty());
    }

    /// Three plug-ins warm up at once while twice the room a runner needs is
    /// free, one at a time below that or when the memory is unknown.
    #[test]
    fn plugins_warm_up_three_at_once_with_memory_to_spare() {
        let gib = 1u64 << 30;
        assert_eq!(warm_up_threads(Some(8 * gib)), 3);
        assert_eq!(warm_up_threads(Some(2 * WARM_UP_ROOM)), 3);
        assert_eq!(warm_up_threads(Some(2 * WARM_UP_ROOM - 1)), 1);
        assert_eq!(warm_up_threads(Some(gib)), 1);
        assert_eq!(warm_up_threads(None), 1);
    }

    /// The runner warms up only while memory allows, and not for a
    /// plug-in that is rendering or disabled.
    #[test]
    fn the_runner_warms_up_only_when_there_is_room_and_nothing_else_runs_it() {
        let plugin = unstartable("Room");
        let warm = default_warm_up(3);
        assert_eq!(warm.values.len(), 3);
        assert_eq!(plugin.warm_own(&warm, || false), Warmed::NoRoom);
        {
            let _rendering = plugin.state.lock();
            assert_eq!(plugin.warm_own(&warm, || true), Warmed::Busy);
        }
        assert_eq!(plugin.warm_own(&warm, || true), Warmed::Failed);
        // A runner that does not start is not a plug-in that does not load:
        // the effect is not disabled for it.
        assert!(!plugin.state.lock().disabled);
        plugin.state.lock().disabled = true;
        assert_eq!(plugin.warm_own(&warm, || true), Warmed::Ready);
    }

    /// Plug-ins asked to get ready are queued once each, warmed up one
    /// after another on one thread that ends with the queue; a plug-in can
    /// be queued again after. A disabled one is not queued.
    #[test]
    fn plugins_warm_up_one_after_another_once_each() {
        let disabled = unstartable("Disabled");
        disabled.state.lock().disabled = true;
        disabled.prepare(|| panic!("no warm-up frame for a disabled plug-in"));
        assert!(!queued(&disabled));

        let plugins: Vec<_> = ["A", "B", "C"].map(unstartable).into();
        let made = std::sync::atomic::AtomicUsize::new(0);
        let warm = || {
            made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            default_warm_up(0)
        };
        for p in &plugins {
            p.prepare(warm);
            // Asked again while it waits: queued once.
            p.prepare(warm);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while plugins.iter().any(|p| queued(p)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(plugins.iter().all(|p| !queued(p)));
        assert!(made.load(std::sync::atomic::Ordering::Relaxed) <= 6);
        assert!(made.load(std::sync::atomic::Ordering::Relaxed) >= 3);
        while WARM_UP_QUEUE.lock().running > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(WARM_UP_QUEUE.lock().running, 0);
        assert!(plugins.iter().all(|p| p.state.lock().runner.is_none()));
        // Done: it may be asked again.
        let before = made.load(std::sync::atomic::Ordering::Relaxed);
        plugins[0].prepare(warm);
        assert_eq!(made.load(std::sync::atomic::Ordering::Relaxed), before + 1);
    }

    /// The warm-up frame is opaque, black to white, in each depth's units.
    #[test]
    fn the_warm_up_ramp_is_opaque_black_to_white() {
        let frame = |depth| Frame {
            width: 3,
            height: 2,
            origin: [0, 0],
            depth,
            scale: 1.0,
            output: Rect::sized(3, 2),
            layer: LayerInfo {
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
                bounds: [0.0, 0.0, 3.0, 2.0],
                comp_background: [0.0; 3],
                to_world: None,
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        };
        let eight = ramp(&frame(Depth::Eight));
        assert_eq!(eight.len(), frame(Depth::Eight).input_len());
        assert_eq!(
            &eight[..12],
            &[255, 0, 0, 0, 255, 128, 128, 128, 255, 255, 255, 255]
        );
        let row = Depth::Eight.row_bytes(3);
        assert_eq!(eight[..12], eight[row..row + 12]);
        let sixteen = ramp(&frame(Depth::Sixteen));
        let px = |b: &[u8], i: usize| u16::from_ne_bytes([b[2 * i], b[2 * i + 1]]);
        assert_eq!(sixteen.len(), frame(Depth::Sixteen).input_len());
        assert_eq!(
            (px(&sixteen, 0), px(&sixteen, 1), px(&sixteen, 9)),
            (32768, 0, 32768)
        );
        let float = ramp(&frame(Depth::Float));
        let f = |i: usize| f32::from_ne_bytes(float[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!(float.len(), frame(Depth::Float).input_len());
        assert_eq!((f(0), f(1), f(5), f(9)), (1.0, 0.0, 0.5, 1.0));
    }
}

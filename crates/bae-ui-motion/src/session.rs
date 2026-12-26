//! Motion workspace session state shared by its panels: the active comp, the current
//! time of every open comp, selections, playback and live drag previews.
//!
//! This is view state (what AE keeps per session: CTI, selection, open comps), not
//! project data; nothing here is saved in the project or synchronized. Project data
//! changes only through commands ([`bae_ui::PanelContext::invoke_with`]).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

mod sound;
use sound::Sound;

use bae_model::{FrameRate, PrimPath, Stage, Time, TimeRange, Value};
use bae_motion::KeyRef;
use bae_motion::query::{self, CompInfo};

/// What the timeline reveals under a layer (AE U / UU / P S R T A).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// U: properties with keyframes or expressions.
    Animated,
    /// UU: properties whose value differs from the default.
    Modified,
    /// P, S, R, T, A (Shift adds): exactly these layer attributes.
    Attrs(Vec<String>),
    /// Exactly these properties (Reveal Expression Errors).
    Props(Vec<(PrimPath, String)>),
}

/// Digits typed on the numeric keypad in quick succession pick layer 1–999
/// (AE); Shift toggles it in the selection held when typing began.
#[derive(Clone, Debug)]
pub(crate) struct LayerNumber {
    pub at: Instant,
    pub number: usize,
    pub toggle: bool,
    pub before: Vec<PrimPath>,
}

/// Window > Motion Sketch, armed by Start Capture.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchArm {
    pub layer: PrimPath,
    /// Capture speed, percent of real time.
    pub speed: f64,
    /// Smoothing: how far (pixels) the recorded path may stray from the kept
    /// keyframes.
    pub smoothing: f64,
}

/// The prim of a Timeline group row (`layer#/…/Rectangle_1`, `…#animator`), if
/// it stands for one (not Contents, Transform …).
pub fn group_prim(id: &str) -> Option<PrimPath> {
    for suffix in ["#animator", "#selector"] {
        if let Some(p) = id.strip_suffix(suffix) {
            return PrimPath::new(p).ok();
        }
    }
    let (_, rest) = id.split_once('#')?;
    (rest.starts_with('/') && !rest.contains('#'))
        .then(|| PrimPath::new(rest).ok())
        .flatten()
}

/// The Timeline's id of a layer content group (shape item, mask, effect,
/// text animator or selector): [`group_prim`]'s inverse.
pub fn group_id(prim: &PrimPath) -> Option<String> {
    let parent = prim.parent()?;
    if parent.name() == "animators" {
        return Some(format!("{prim}#animator"));
    }
    if parent.parent().is_some_and(|p| p.name() == "animators") {
        return Some(format!("{prim}#selector"));
    }
    let layer = prim.layer()?;
    Some(format!("{layer}#{prim}"))
}

/// A property's key in [`Session::hidden_rows`].
pub(crate) fn hidden_prop_key(path: &PrimPath, attr: &str) -> String {
    format!("{path}\u{1f}{attr}")
}

/// The top-level shape groups of the shape layer `layer`.
pub(crate) fn shape_groups(stage: &Stage, layer: &PrimPath) -> Vec<PrimPath> {
    layer.child(query::CONTENTS).map_or_else(
        |_| Vec::new(),
        |contents| {
            stage
                .children(&contents)
                .into_iter()
                .filter(|g| {
                    stage
                        .prim(g)
                        .is_some_and(|v| v.is_a(&bae_model::PrimType::SHAPE_GROUP))
                })
                .collect()
        },
    )
}

/// Real-time playback of one comp.
#[derive(Clone, Debug)]
pub struct Playback {
    pub comp: PrimPath,
    pub(crate) shortcut: PreviewShortcut,
    pub(crate) caching: Option<CachePass>,
    pub(crate) cache_report: Option<CacheReport>,
    started: Instant,
    /// The frame shown and the frame this run started from (comp frames).
    frame: i64,
    start: i64,
    rate: FrameRate,
    /// Frames per second of the clock: Preview ▸ Frame Rate (the comp's on Auto).
    fps: f64,
    ordinal: u64,
    /// The display's refresh rate in millihertz while the surface presents
    /// every picture it gets, and whether that is the rate of the pictures
    /// ([`Self::frames_per_refresh`]).
    refresh: Option<u32>,
    display_clock: bool,
    /// The first picture is not there yet ([`Session::hold_first_frame`]).
    holding: bool,
    /// A picture is due and the one before has not reached the surface yet.
    waiting_for_picture: bool,
    /// The clock stands still here, and the sound with it, until the picture
    /// has caught up.
    frozen: Option<Duration>,
    /// Ticks since a viewer drew the comp: without one nothing is waited for.
    unseen: u32,
    /// The mix playing along, if any.
    sound: Option<Sound>,
    /// The work area this run was started for: editing it restarts playback.
    work_area: TimeRange,
    revision: Option<u64>,
    /// Range played (Preview panel ▸ Range); playback loops or stops at its end.
    pub range: TimeRange,
    /// The current time before playing: where the indicator stays
    /// ([`Session::indicator`]), and where the time goes back to on stop when
    /// Move Time To Preview Time is off.
    before: Time,
    /// When playback was asked for: the pre-roll waits a little at most.
    requested: Instant,
    /// Options of this run instead of its shortcut's (Composition ▸ Preview
    /// ▸ Audio).
    options: Option<Box<PreviewOptions>>,
}

/// Longest the clock waits for playback's first frame (a cold start).
const PREROLL_MAX: Duration = Duration::from_millis(250);

/// Ticks without a viewer that draws the comp after which none is waited for.
const UNSEEN_MAX: u32 = 10;

/// Pictures this late are made up for by showing the next ones sooner, where
/// the display can. The sound is off by no more than anyone notices.
const MADE_UP: Duration = Duration::from_millis(40);

impl Playback {
    /// How long the preview has been playing, by its clock.
    fn clock(&self, now: Instant) -> Duration {
        self.frozen
            .unwrap_or_else(|| now.saturating_duration_since(self.started))
    }

    /// Stops the clock where it is.
    fn freeze(&mut self, now: Instant) {
        self.frozen = Some(self.clock(now));
    }

    /// The clock is at `at` and runs on.
    fn run_from(&mut self, at: Duration, now: Instant) {
        self.frozen = None;
        self.started = now.checked_sub(at).unwrap_or(now);
    }

    /// The frame due by the clock, counted from the start (across loops).
    fn ordinal_at(&self, now: Instant) -> u64 {
        (self.clock(now).as_secs_f64() * self.fps) as u64
    }

    /// The comp time at `clock`, exactly (not a frame's): where the sound is.
    /// `None` after the end of a range that does not repeat.
    fn position(&self, clock: Duration, repeat: bool) -> Option<Time> {
        let span = self.range.duration().0.max(1);
        let from = self.rate.frame_to_time(self.start).0 - self.range.start.0;
        let at = from + Time::from_seconds(clock.as_secs_f64()).0;
        (repeat || at < span).then(|| self.range.start + Time(at.rem_euclid(span)))
    }

    /// The frames due in one refresh of the display (of 60 Hz when it does
    /// not say): it can show one of them, and the others are no drops.
    pub(crate) fn frames_per_refresh(&self) -> u64 {
        let ratio = self.fps * 1000.0 / f64::from(self.refresh.unwrap_or(60_000).max(1));
        // 59.94 and 60 are the same.
        ((ratio - 0.05).ceil() as u64).max(1)
    }

    fn frame_range(&self) -> (i64, i64) {
        let first = self.rate.time_to_frame(self.range.start);
        let last = self
            .rate
            .time_to_frame(Time(self.range.end.0 - 1))
            .max(first);
        (first, last)
    }

    fn deadline(&self) -> Instant {
        self.started + Duration::from_secs_f64((self.ordinal + 1) as f64 / self.fps)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PlaybackStats {
    pub fps: f64,
    pub dropped: u64,
    drawn: Option<Time>,
    next_source: u64,
    sample: Option<Instant>,
    frames: u32,
    slow: bool,
}

/// Preview panel ▸ Range (AE's choices for the Spacebar shortcut).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PreviewRange {
    WorkArea,
    #[default]
    WorkAreaExtended,
    EntireDuration,
    /// The `n` frames up to and including the current time (AE's Alt+Numpad
    /// 0, 5 frames); not a Preview panel choice.
    #[serde(skip)]
    Before(u32),
}

impl PreviewRange {
    pub(crate) fn bounds(self, info: &CompInfo, now: Time) -> TimeRange {
        let wa = info.work_area;
        match self {
            PreviewRange::WorkArea => wa,
            // The work area, grown to take in the current time (AE).
            PreviewRange::WorkAreaExtended => {
                let end = (info.duration).max(info.frame_duration());
                let start = wa.start.min(now);
                let stop = if now >= wa.end {
                    (now + info.frame_duration()).min(end)
                } else {
                    wa.end
                };
                TimeRange::new(start, stop)
            }
            PreviewRange::EntireDuration => TimeRange::new(Time::ZERO, info.duration),
            PreviewRange::Before(n) => {
                let frame = info.frame_duration();
                let end = (now + frame).min(info.duration.max(frame));
                let start = Time((end.0 - frame.0 * i64::from(n.max(1))).max(0));
                TimeRange::new(start, end)
            }
        }
    }
}

/// The three independently configurable Preview panel shortcuts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PreviewShortcut {
    #[default]
    Space,
    Numpad,
    ShiftNumpad,
}

impl PreviewShortcut {
    pub(crate) const ALL: [Self; 3] = [Self::Space, Self::Numpad, Self::ShiftNumpad];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Space => "Spacebar",
            Self::Numpad => "Numpad 0",
            Self::ShiftNumpad => "Shift + Numpad 0",
        }
    }

    pub(crate) fn defaults(self) -> PreviewOptions {
        let mut options = PreviewOptions::default();
        if self != Self::Space {
            options.range = PreviewRange::WorkArea;
            options.from_current = false;
            options.cache_before = true;
        }
        if self == Self::ShiftNumpad {
            options.skip = 1;
        }
        options
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CacheEnd {
    Complete,
    Capacity,
    Unavailable,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CacheReport {
    pub reason: CacheEnd,
    pub retained: i64,
    pub requested: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct CachePass {
    /// Frame numbers in composition time. The last cached frame is next - step.
    pub first: i64,
    pub next: i64,
    pub step: i64,
    pub base: i64,
    pub frames: i64,
}

impl CachePass {
    fn new(pb: &Playback, options: &PreviewOptions) -> Self {
        let first = if options.cache_from_current && pb.range.contains(pb.before) {
            pb.rate.time_to_frame(pb.before)
        } else {
            pb.rate.time_to_frame(pb.range.start)
        };
        let base = pb.rate.time_to_frame(pb.range.start);
        let step = i64::from(options.skip) + 1;
        let first = first - (first - base).rem_euclid(step);
        let count = pb.rate.time_to_frame(Time(pb.range.end.0 - 1)) - base + 1;
        let frames = ((count.max(1) - 1) / step + 1) * step;
        Self {
            first,
            next: first,
            step,
            base,
            frames,
        }
    }

    pub fn frame(&self, cursor: i64) -> i64 {
        self.base + (cursor - self.base).rem_euclid(self.frames)
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PreviewProfiles {
    pub selected: PreviewShortcut,
    /// Prefer an open Active Camera view when previewing a 3D composition.
    pub favor_active_camera: bool,
    pub profiles: [PreviewOptions; 3],
}

impl Default for PreviewProfiles {
    fn default() -> Self {
        Self {
            selected: PreviewShortcut::Space,
            favor_active_camera: true,
            profiles: PreviewShortcut::ALL.map(PreviewShortcut::defaults),
        }
    }
}

/// Settings applied when this shortcut starts a preview.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PreviewOptions {
    pub video: bool,
    pub audio: bool,
    pub cache_before: bool,
    pub cache_from_current: bool,
    pub play_cached: bool,
    pub fullscreen: bool,
    pub repeat: bool,
    pub range: PreviewRange,
    /// Play From: the current time (else the start of the range).
    pub from_current: bool,
    /// Frame Rate: `None` = Auto (the comp's).
    pub fps: Option<f64>,
    /// Frames skipped between the frames played.
    pub skip: u32,
    /// Resolution while playing: `None` = Auto (the viewer's), else 1 (Full),
    /// 2 (Half), 3 (Third), 4 (Quarter).
    pub resolution: Option<u32>,
    /// On stop, the current time moves to the last frame played.
    pub move_time: bool,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        PreviewOptions {
            video: true,
            audio: true,
            cache_before: false,
            cache_from_current: false,
            play_cached: true,
            fullscreen: false,
            repeat: true,
            range: PreviewRange::default(),
            from_current: true,
            fps: None,
            skip: 0,
            resolution: None,
            move_time: true,
        }
    }
}

/// A value being dragged in a panel, previewed by the viewer before the command runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Scrub {
    pub auto_key: bool,
    pub path: PrimPath,
    pub attr: String,
    pub value: Value,
    /// The same property on the other selected layers (or selected across
    /// layers), changing with it: path and its value.
    pub peers: Vec<(PrimPath, Value)>,
    /// Comp time of the drag (a keyframe there when the property is animated).
    pub time: Time,
    /// The drag ended and its command was sent: still shown until it runs
    /// (the stage revision then changes), so the panels never flash the old
    /// value. With the revision it was sent at.
    pub committed: Option<(u64, Instant)>,
}

impl Scrub {
    /// Every prim the drag changes, with its value.
    pub fn targets(&self) -> impl Iterator<Item = (&PrimPath, &Value)> {
        std::iter::once((&self.path, &self.value)).chain(self.peers.iter().map(|(p, v)| (p, v)))
    }

    /// What the evaluators show while the drag lasts: each target's attribute
    /// as the commit will leave it ([`bae_motion::keys::specs_with_edits`]).
    pub fn overrides(&self, stage: &Stage) -> Vec<bae_anim::AttrOverride> {
        let edits = self.targets().filter(|(p, _)| stage.has_prim(p));
        let edits = edits.map(|(p, v)| bae_motion::keys::ValueEdit {
            path: p.clone(),
            attr: self.attr.clone(),
            time: query::to_key_time(stage, p, self.time),
            value: v.clone(),
        });
        bae_motion::keys::specs_with_edits(stage, edits.collect(), self.auto_key)
            .into_iter()
            .map(|(prim, attr, spec)| bae_anim::AttrOverride { prim, attr, spec })
            .collect()
    }

    /// The previewed value of `attr` of `path`, if the drag changes it.
    pub fn value_for(&self, path: &PrimPath, attr: &str) -> Option<&Value> {
        if self.attr != attr {
            return None;
        }
        self.targets().find(|(p, _)| *p == path).map(|(_, v)| v)
    }
}

/// The properties a keyframe drag changes, as they will be when it ends.
#[derive(Clone, Debug)]
pub struct KeyPreview {
    /// The panel mode dragging ("graph", "bars"): only it clears an
    /// unfinished preview.
    pub owner: &'static str,
    pub specs: Vec<bae_anim::AttrOverride>,
    /// The drag ended and its command was sent (stage revision then): shown
    /// until it has run, like [`Scrub::committed`].
    pub committed: Option<(u64, Instant)>,
}

/// Copied keyframes (of one or more layers), or values of one layer's
/// properties without keyframes.
#[derive(Clone, Debug)]
pub struct KeyClipboard {
    pub props: Vec<CopiedProp>,
    /// Values (one key at offset 0 each), not keyframes: Paste sets them, or
    /// keys them at the current time on animated properties.
    pub values: bool,
}

/// One property's part of a [`KeyClipboard`].
#[derive(Clone, Debug)]
pub struct CopiedProp {
    /// Which copied layer it is from, in selection order: Paste puts the
    /// first copied layer's keys on the first selected layer, and so on (AE).
    pub layer: usize,
    /// The property's prim relative to its layer (`""`: the layer itself,
    /// `effects/Blur`).
    pub rel: String,
    pub attr: String,
    /// Offsets from the earliest keyframe copied from any of the properties.
    pub keys: Vec<bae_motion::CopiedKey>,
    /// Its expression, when the property itself was selected (AE copies
    /// everything a selected property has).
    pub expression: Option<bae_model::Expression>,
}

/// Something a command is about to create, selected once it exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pending {
    /// Open the comp in the viewer and timeline.
    Comp(PrimPath),
    /// Select the layer (and open its comp).
    Layer(PrimPath),
    /// Select the layers a command adds to the comp (duplicate, split): those
    /// not in `before`.
    NewLayers {
        /// The comp.
        comp: PrimPath,
        /// Its layers before the command.
        before: Vec<PrimPath>,
    },
    /// Add the layers a command adds to the comp to the selection (Lift /
    /// Extract Work Area: the later pieces of split layers join the selected
    /// ones, as in AE).
    AddedLayers {
        /// The comp.
        comp: PrimPath,
        /// Its layers before the command.
        before: Vec<PrimPath>,
    },
    /// Select the effects a command adds to layers (Effect menu, Effects &
    /// Presets): those not in `before`.
    NewEffects {
        /// The layers.
        layers: Vec<PrimPath>,
        /// Their effects before the command.
        before: Vec<PrimPath>,
    },
    /// Open the comps a command creates (those not in `before`; New Comp
    /// from Selection) and, with `queue`, add them to the Render Queue.
    NewComps { before: Vec<PrimPath>, queue: bool },
    /// Select the shape group a command adds to a shape layer (AE: a shape
    /// tool's new group is selected, its box shown): the first of `layer`'s
    /// groups not in `before`.
    NewGroup {
        /// The shape layer.
        layer: PrimPath,
        /// Its groups before the command.
        before: Vec<PrimPath>,
    },
    /// Select the items a command adds to these containers (a layer's or
    /// group's contents): their Timeline rows, those not in `before`.
    NewContent {
        parents: Vec<PrimPath>,
        before: Vec<PrimPath>,
    },
    /// Select the project items a command adds: those not in `before`.
    NewItems { before: Vec<PrimPath> },
    /// Keep these keys selected although they do not exist yet: the selection
    /// already names where a queued command (a keyframe drag) puts them, and
    /// panels drawn before it runs must not drop them (#551).
    Keys(Vec<KeyRef>),
}

#[derive(Debug, Default)]
pub struct Session {
    /// Directory of the AEP opened as this untitled project.
    pub footage_project_dir: Option<std::path::PathBuf>,
    pub(crate) locating: Option<crate::import::locate::Pending>,
    pub(crate) loading_lut: Option<crate::effects::lut::Load>,
    /// Automatically key animatable UI value edits.
    pub auto_key: bool,
    pub(crate) held_viewer_time: Option<(PrimPath, Time)>,
    /// While following someone (Window ▸ Collaborators): the comp and time
    /// [`crate::presence::follow`] last put the view on; the user's own move
    /// away from it stops following.
    pub(crate) follow_view: Option<(PrimPath, Time)>,
    /// This user's mouse pointer (in which panel, where), for the others on
    /// a shared project ([`Session::my_pointer`]).
    pub my_pointer: Option<(bae_ui::PanelId, bae_ui::pointers::PointerAt)>,
    pub(crate) channel_frame: Option<Arc<crate::gpu_preview::ChannelFrame>>,
    /// Last UI frame in which a visible timeline requested per-layer CPU timings.
    pub(crate) timing_column_frame: Option<u64>,
    pub(crate) layer_times: HashMap<PrimPath, std::time::Duration>,
    /// Effect Controls shows this effect's input histogram (AE's Levels):
    /// the effect and the UI frame it was drawn in.
    pub(crate) histogram_wanted: Option<(PrimPath, u64)>,
    /// The latest histogram the viewer took, and the effect, comp time and
    /// stage revision it stands for.
    pub(crate) histogram: Option<Arc<bae_render::probe::Histogram>>,
    pub(crate) histogram_stamp: Option<(PrimPath, Time, u64)>,
    /// How long the viewer's last rendered frame took (AE's Frame Render
    /// Time under the Timeline).
    pub(crate) frame_render_time: Option<std::time::Duration>,
    /// Comp shown in the viewer and timeline.
    pub active_comp: Option<PrimPath>,
    /// The comp active before it (AE's Switch Between Current and Last
    /// Accessed Composition, Shift+Esc).
    pub(crate) last_comp: Option<PrimPath>,
    /// Comps opened in the timeline (tabs), in opening order.
    pub open_comps: Vec<PrimPath>,
    /// The Composition Navigator's path: the active comp and the comps it was
    /// opened through (double-clicking pre-comp layers), the containing comp
    /// first.
    pub(crate) comp_flow: Vec<PrimPath>,
    pub(crate) mini_flow_options: crate::timeline::navigation::FlowOptions,
    pub(crate) mini_flow: Option<crate::timeline::navigation::MiniFlow>,
    times: HashMap<PrimPath, Time>,
    pub selected_layers: Vec<PrimPath>,
    pub selected_keys: Vec<KeyRef>,
    /// Properties selected in the timeline outline (`path`, `attr`).
    pub selected_props: Vec<(PrimPath, String)>,
    /// Per layer: outline rows hidden with Alt/Opt+Shift-click (group ids,
    /// [`hidden_prop_key`] for properties) until the layer is twirled or a
    /// reveal key is pressed.
    pub(crate) hidden_rows: HashMap<PrimPath, HashSet<String>>,
    /// The Essential Graphics panel's primary comp (none chosen: the active
    /// comp).
    pub essential_comp: Option<PrimPath>,
    /// The mask or shape path whose vertices the Composition viewer has
    /// selected (Ctrl+T then runs Free Transform Points, AE).
    pub(crate) vertex_path: Option<PrimPath>,
    /// Composition viewers opened locked to a comp (View > Split with New
    /// Locked Viewer), by panel id, until they take it.
    pub(crate) viewer_pins: HashMap<String, PrimPath>,
    /// Their indices.
    pub(crate) vertex_indices: Vec<usize>,
    /// Vertices of `vertex_path` the viewer selects next (after Set First
    /// Vertex renumbers them).
    pub(crate) vertex_request: Option<Vec<usize>>,
    /// Selected group rows of the Timeline (their row ids, e.g. a shape group,
    /// mask, effect or text animator; [`group_prim`] gives the prim).
    pub selected_groups: Vec<String>,
    pub(crate) reveal_tracker: Option<PrimPath>,
    /// Effects selected in Effect Controls: the viewer draws their point
    /// controls (AE).
    pub selected_effects: Vec<PrimPath>,
    /// Where Shift-click ranges start (the last plain click on an effect).
    effect_anchor: Option<PrimPath>,
    /// The last effect clicked plainly or with Shift (the anchor after a
    /// Cmd-click takes one away, AE 26.2).
    effect_lead: Option<PrimPath>,
    /// The Timeline group row (mask, shape item) last clicked without Shift:
    /// where a Shift-click range starts.
    pub(crate) group_anchor: Option<String>,
    /// The match name of the last applied effect (Effect ▸ Last Effect).
    pub(crate) last_effect: Option<String>,
    /// An effect's Point parameter whose crosshair button is on in Effect
    /// Controls: the next click in the Composition panel places it (AE).
    pub(crate) point_pick: Option<(PrimPath, u32)>,
    /// The open Effect Controls panels by panel id and the layer each is
    /// locked to (`None`: it follows the selection).
    pub(crate) controls_views: std::collections::BTreeMap<String, Option<PrimPath>>,
    /// Latest request to re-evaluate a generated source without editing project data.
    pub(crate) solid_reload: Option<(u64, PrimPath)>,
    /// Which of the projects open in this window one after another this is:
    /// two can have the same paths.
    pub(crate) project: u64,
    /// Edit ▸ Purge generation: viewers drop their rendered frames when it
    /// changes.
    pub(crate) purge: u64,
    /// Edit ▸ Purge ▸ Snapshot generation: viewers drop their snapshots
    /// when it changes.
    pub(crate) snapshot_purge: u64,
    /// The Graph Editor Set: properties whose graph switch is on (`path`, `attr`).
    pub graph_set: Vec<(PrimPath, String)>,
    /// The Timeline shows the Graph Editor instead of layer bars (Shift+F3).
    pub graph_editor: bool,
    /// The open keyframe dialog (Keyframe Interpolation / Velocity).
    pub key_dialog: Option<crate::timeline::KeyDialog>,
    /// Project panel selection.
    pub selected_items: Vec<PrimPath>,
    pub playback: Option<Playback>,
    pub(crate) playback_stats: PlaybackStats,
    pace: crate::pace_log::PaceLog,
    pub(crate) output: Option<bae_media::playback::AudioOutput>,
    output_config: bae_media::playback::OutputConfig,
    output_devices: Arc<bae_media::playback::OutputDevices>,
    refreshing_devices: bool,
    audio_mapping: (bool, bool),
    pub(crate) master_db: f32,
    retry_audio_after: Option<Instant>,
    /// That no device is there was said to somebody who played sound.
    no_sound_said: bool,
    opening_audio: bool,
    audio_clock: bool,
    mute_slow_preview: bool,
    last_scrub: Option<Time>,
    /// The composition, the edit and the scan of the footage it was made of.
    mix_revision: Option<(PrimPath, u64, u64)>,
    mix_has_audio: bool,
    /// The Footage panel's preview owns the device (its own sound).
    footage_sound: bool,
    /// Preview panel options (range, play from, frame rate, skip …).
    pub preview: PreviewProfiles,
    /// Options the next playback runs with instead of the shortcut's (taken
    /// when it starts).
    next_options: Option<PreviewOptions>,
    /// The viewer's resolution was chosen (Full, Half …): off, it is on Auto
    /// and follows the magnification, AE's default ("(Half)" at 50 %). The
    /// chosen resolution itself is the comp's (`resolution`, as in
    /// Composition Settings).
    pub fixed_resolution: bool,
    /// View ▸ rulers, guides, grid and safe areas (the viewer's options).
    pub(crate) view_options: crate::viewer::guides::ViewOptions,
    /// The same options of each Layer and Footage viewer (by panel id) and
    /// the item it shows, whose guides it edits.
    pub(crate) source_views: HashMap<String, crate::viewer::guides::SourceViewOptions>,
    /// Each comp's 3D views (View ▸ Switch 3D View).
    pub(crate) views3d: HashMap<PrimPath, crate::viewer::view3d::Views>,
    /// What F10, F11 and F12 switch to (View ▸ Assign 3D View Shortcut).
    pub(crate) view_shortcuts: crate::viewer::view3d::Shortcuts,
    /// View ▸ View Options: the layer controls the viewers draw.
    pub(crate) layer_controls: crate::viewer::view_options::LayerControls,
    /// The region of interest a viewer shows and its comp ([left, top, right,
    /// bottom], comp pixels), for Composition ▸ Crop Comp to Region of Interest.
    pub(crate) roi: Option<(PrimPath, [f64; 4])>,
    /// The comp was cropped to its region of interest: viewers turn it off.
    pub(crate) roi_cropped: bool,
    /// View ▸ Panel Background Color.
    pub(crate) panel_background: crate::viewer::view_options::PanelBackground,
    /// The layer the Layer panel shows (opened from the Timeline).
    pub(crate) layer_panel: Option<PrimPath>,
    pub(crate) open_liquify: Option<PrimPath>,
    pub(crate) liquify_tool: usize,
    /// An expression just added (Alt+click on the stopwatch, Animation ▸ Add
    /// Expression): the Timeline focuses its field with the text selected, so
    /// typing replaces it (AE). Dropped after a second if never shown.
    pub(crate) focus_expression: Option<(PrimPath, String, Instant)>,
    /// A project item to rename in the Project panel (the Timeline's Rename
    /// on empty space renames its comp there, AE 26).
    pub(crate) rename_item: Option<PrimPath>,
    /// Layer ▸ Reveal ▸ … in Project: the item the Project panel selects and
    /// scrolls to next frame.
    pub(crate) reveal_in_project: Option<PrimPath>,
    /// Animation ▸ Browse Presets…: the Effects & Presets panel shows
    /// * Animation Presets next frame (AE opens them in Bridge).
    pub(crate) browse_presets: bool,
    /// Text the Project panel's search takes next frame (Find Missing Footage).
    pub(crate) project_search: Option<String>,
    /// File ▸ Interpret Footage ▸ Remember Interpretation: `footage.interpret`
    /// parameters (without `items`) for Apply Interpretation.
    pub(crate) remembered_interpretation: Option<serde_json::Value>,
    /// Frames in the GPU preview cache (the timeline's green bar): comp,
    /// stage revision, cached spans.
    pub(crate) cached_preview: Option<(PrimPath, u64, Vec<TimeRange>)>,
    pub reveal: HashMap<PrimPath, Reveal>,
    /// The project revision and selection sizes [`Session::sync`] last
    /// checked the selections against (each panel syncs every frame).
    validated: Option<(u64, [usize; 7])>,
    pub(crate) reveal_style_groups: Vec<String>,
    pub scrub: Option<Scrub>,
    /// The layers being dragged in a viewer, by the viewers drawn in this UI
    /// pass ([`Session::animate_peers`] empties it before).
    pub(crate) moving_layers: Vec<crate::DragSample>,
    pub(crate) remote_drags: crate::remote_drag::RemoteDrags,
    /// The properties this user dragged, typed into or changed, and when
    /// (newest last): what a shared project's others see them editing
    /// ([`Session::editing_props`]).
    editing_now: Vec<(PrimPath, String, Instant)>,
    /// The layer whose Timeline row (or one of its property rows) the pointer
    /// is on: AE marks its corners in the viewer.
    pub timeline_hover: Option<PrimPath>,
    /// A keyframe drag in progress (Graph Editor, layer bars): the dragged
    /// properties as the release will leave them, evaluated live like a value
    /// drag (#593).
    pub key_preview: Option<KeyPreview>,
    pub clipboard: Option<KeyClipboard>,
    /// Vector artwork other programs copied; whoever copied last wins.
    pub artwork: crate::artwork::Clipboard,
    /// Layers on the clipboard (Edit > Copy with layers selected); the last
    /// copy wins over [`Session::clipboard`].
    pub layer_clipboard: Vec<bae_motion::CopiedLayer>,
    /// Copied Project panel items, which only the Project panel pastes (AE).
    pub(crate) item_clipboard: Vec<bae_motion::items::CopiedItem>,
    /// A comp was opened or a layer added for the user: the Timeline comes in front of the
    /// Project panel, so that the next key is for that.
    pub(crate) timeline_front: bool,
    /// Layer contents on the clipboard (Copy with groups selected); the last copy
    /// wins over the other clipboards.
    pub content_clipboard: Vec<bae_motion::CopiedContent>,
    /// Expressions on the clipboard (Edit ▸ Copy Expression Only, Copy with
    /// Property Links on properties): Paste puts them on the selected
    /// properties, or on the same properties of the selected layers (AE).
    pub(crate) expression_clipboard: Vec<crate::expr::CopiedExpression>,
    pending: Vec<(Pending, u32)>,
    /// New comps to add to the Render Queue (the dialogs host takes them).
    pub(crate) queue_comps: Vec<PrimPath>,
    /// Names of items commands are about to create (path, name), so default
    /// names given in the same frame stay unique.
    reserved: Vec<(PrimPath, String)>,
    /// When U was last pressed (UU detection).
    pub(crate) last_u: Option<Instant>,
    /// When L was last pressed to reveal the audio waveform on a second press.
    pub(crate) last_l: Option<Instant>,
    /// When M was last pressed (MM: every mask property).
    pub(crate) last_m: Option<Instant>,
    /// When E was last pressed (EE: the expressions).
    pub(crate) last_e: Option<Instant>,
    pub(crate) last_f: Option<Instant>,
    /// When S was last pressed (SS: only the selected properties).
    pub(crate) last_s: Option<Instant>,
    /// A layer number being typed on the numeric keypad.
    pub(crate) layer_number: Option<LayerNumber>,
    /// Motion Sketch armed (Start Capture): the next drag in the Composition
    /// panel records this layer's position.
    pub motion_sketch: Option<SketchArm>,
    /// What the viewer reports to the Info panel.
    pub info: crate::ae_panels::info::Readout,
    /// Timeline actions asked for while another panel had focus (F4 Switches /
    /// Modes, Shift+F4 Parent & Link, Select All Visible Keyframes …): the
    /// Timeline runs them on its next frame.
    pub timeline_toggles: Vec<&'static str>,
    /// The frame the Composition viewer shows and its key (Lumetri Scopes).
    pub scope_frame: Option<(bae_gpu::wgpu::Texture, u64)>,
    /// Working pixels before the display conversion, when a scope requests them.
    pub scope_source: Option<bae_render::GpuImage>,
    /// The Character panel's settings for new text (set while no text layer is
    /// selected, as in AE; `None`: the defaults).
    pub text_defaults: Option<bae_model::TextDocument>,
    /// Character panel menu ▸ Use Smart Quotes turned off.
    pub(crate) straight_quotes: bool,
    /// Viewer selection at a specific source-text frame, retained across panel focus changes.
    pub(crate) text_selection: Option<(PrimPath, Time, std::ops::Range<usize>)>,
    /// Where the insertion point is in the text being edited, while no
    /// characters are selected: kerning set then is that of the two beside it.
    pub(crate) text_caret: Option<(PrimPath, Time, usize)>,
    /// Edit ▸ Paste Text and Match Formatting: plain text the Type tool types
    /// at its insertion point on its next frame (dropped when nothing is being
    /// edited).
    pub(crate) text_paste: Option<String>,
    /// The formatting of the characters last copied or cut in the Type tool
    /// (Edit ▸ Paste Text Formatting Only).
    pub(crate) text_format_clipboard: Option<(bae_model::TextStyle, bae_model::ParagraphStyle)>,
    /// The footage item the Footage panel shows.
    pub footage_view: Option<PrimPath>,
    /// Composition displayed at the root of the Flowchart panel.
    pub flowchart_root: Option<PrimPath>,
    /// Layer the Flowchart panel shows selected and centred once (Layer ▸
    /// Reveal ▸ Reveal Layer in Project Flowchart).
    pub flowchart_reveal: Option<PrimPath>,
    /// Expression errors of the active comp at the current time (the viewer's
    /// evaluation): the error banner and the timeline's warning icons.
    pub expr_errors: Vec<bae_anim::AttrError>,
}

/// The session as an app resource (`Resources::get::<SharedSession>()`).
#[derive(Clone, Debug, Default)]
pub struct SharedSession(Arc<Mutex<Session>>);

/// A [`SharedSession`] that does not keep the session alive: for holders the
/// session outlives, e.g. the `script.run` command (the session owns the audio
/// output, and the command registry would otherwise keep both after the app
/// is gone).
#[derive(Clone, Debug)]
pub struct WeakSession(std::sync::Weak<Mutex<Session>>);

impl WeakSession {
    pub fn upgrade(&self) -> Option<SharedSession> {
        self.0.upgrade().map(SharedSession)
    }
}

impl Session {
    /// This session with another project open. What the application set up once and what
    /// the user chose for themselves stays; what is of the project goes.
    ///
    /// Every field is named: a new one does not compile until somebody decided. One that
    /// is set when the application starts, or follows a preference, has to stay. Left
    /// out, it was at its default from the first project opened on, and nobody was told.
    fn for_another_project(self) -> Session {
        let Session {
            // The sound device, and what the preferences say of it.
            output,
            output_config,
            output_devices,
            refreshing_devices,
            audio_mapping,
            master_db,
            retry_audio_after,
            opening_audio,
            no_sound_said,
            mute_slow_preview,
            // How the user works, whichever project is open.
            preview,
            mini_flow_options,
            last_effect,
            view_options,
            view_shortcuts,
            layer_controls,
            panel_background,
            remembered_interpretation,
            text_defaults,
            straight_quotes,
            // What was copied, but for layers: their sources are in the project they are from.
            clipboard,
            content_clipboard,
            expression_clipboard,
            text_format_clipboard,
            artwork,
            // Counted on: a viewer compares them with those it saw last.
            project,
            purge,
            snapshot_purge,
            solid_reload,
            // The project's.
            footage_project_dir: _,
            locating: _,
            loading_lut: _,
            auto_key: _,
            held_viewer_time: _,
            follow_view: _,
            my_pointer: _,
            channel_frame: _,
            timing_column_frame: _,
            layer_times: _,
            histogram_wanted: _,
            histogram: _,
            histogram_stamp: _,
            frame_render_time: _,
            active_comp: _,
            last_comp: _,
            open_comps: _,
            comp_flow: _,
            mini_flow: _,
            times: _,
            selected_layers: _,
            selected_keys: _,
            selected_props: _,
            hidden_rows: _,
            essential_comp: _,
            vertex_path: _,
            viewer_pins: _,
            vertex_indices: _,
            vertex_request: _,
            selected_groups: _,
            reveal_tracker: _,
            selected_effects: _,
            effect_anchor: _,
            effect_lead: _,
            group_anchor: _,
            point_pick: _,
            controls_views: _,
            graph_set: _,
            graph_editor: _,
            key_dialog: _,
            selected_items: _,
            playback: _,
            playback_stats: _,
            pace: _,
            audio_clock: _,
            last_scrub: _,
            mix_revision: _,
            mix_has_audio: _,
            footage_sound: _,
            next_options: _,
            fixed_resolution: _,
            source_views: _,
            views3d: _,
            roi: _,
            roi_cropped: _,
            layer_panel: _,
            open_liquify: _,
            liquify_tool: _,
            focus_expression: _,
            rename_item: _,
            reveal_in_project: _,
            browse_presets: _,
            project_search: _,
            cached_preview: _,
            reveal: _,
            validated: _,
            reveal_style_groups: _,
            scrub: _,
            moving_layers: _,
            remote_drags: _,
            editing_now: _,
            timeline_hover: _,
            key_preview: _,
            layer_clipboard: _,
            item_clipboard: _,
            timeline_front: _,
            pending: _,
            queue_comps: _,
            reserved: _,
            last_u: _,
            last_l: _,
            last_m: _,
            last_e: _,
            last_f: _,
            last_s: _,
            layer_number: _,
            motion_sketch: _,
            info: _,
            timeline_toggles: _,
            scope_frame: _,
            scope_source: _,
            text_selection: _,
            text_caret: _,
            text_paste: _,
            footage_view: _,
            flowchart_root: _,
            flowchart_reveal: _,
            expr_errors: _,
        } = self;
        let copied_here = clipboard.is_some()
            || !content_clipboard.is_empty()
            || !expression_clipboard.is_empty();
        Session {
            output,
            output_config,
            output_devices,
            refreshing_devices,
            audio_mapping,
            master_db,
            retry_audio_after,
            opening_audio,
            no_sound_said,
            mute_slow_preview,
            preview,
            mini_flow_options,
            last_effect,
            view_shortcuts,
            layer_controls,
            panel_background,
            remembered_interpretation,
            text_defaults,
            straight_quotes,
            clipboard,
            content_clipboard,
            expression_clipboard,
            text_format_clipboard,
            purge,
            snapshot_purge,
            solid_reload,
            view_options: view_options.for_another_project(),
            artwork: artwork.for_another_project(copied_here),
            project: project + 1,
            ..Session::default()
        }
    }
}

impl SharedSession {
    pub fn downgrade(&self) -> WeakSession {
        WeakSession(Arc::downgrade(&self.0))
    }

    pub fn lock(&self) -> MutexGuard<'_, Session> {
        self.0.lock().unwrap()
    }

    /// A new or opened project in the same window: this same session, which panels, the
    /// script host and the audio warm-up reach it through, with fresh view state
    /// ([`Session::for_another_project`]).
    pub fn replace_project(&self) {
        let mut s = self.lock();
        s.stop();
        let next = std::mem::take(&mut *s).for_another_project();
        *s = next;
    }

    /// Called on a background thread. Device negotiation may block in the OS
    /// (for long on a busy machine: the thread runs at utility QoS), so the
    /// session is held only between driver calls: an app dropped meanwhile
    /// frees its session, and the device opened for it is closed.
    fn open_audio(session: &WeakSession) -> Result<(), String> {
        bae_gpu::warm_up::lower_priority();
        let devices = bae_media::playback::OutputDevices::enumerate();
        let Some(shared) = session.upgrade() else {
            return Ok(());
        };
        shared.lock().output_devices = Arc::new(devices);
        let mut config = shared.lock().output_config.clone();
        drop(shared);
        loop {
            let device = bae_media::playback::AudioOutput::open_with(&config);
            let Some(shared) = session.upgrade() else {
                return Ok(());
            };
            let mut s = shared.lock();
            if s.output_config != config {
                config = s.output_config.clone();
                continue;
            }
            s.opening_audio = false;
            return match device {
                Ok(output) => {
                    output.set_channel_mapping(s.audio_mapping.0, s.audio_mapping.1);
                    output.set_gain(10.0_f32.powf(s.master_db / 20.0));
                    let previous = s.output.replace(output);
                    s.mix_revision = None;
                    s.retry_audio_after = None;
                    drop(s);
                    drop(previous);
                    Ok(())
                }
                Err(error) => {
                    let previous = s.output.take();
                    s.audio_clock = false;
                    s.mix_revision = None;
                    s.retry_audio_after = Some(Instant::now() + std::time::Duration::from_secs(2));
                    drop(s);
                    drop(previous);
                    Err(error)
                }
            };
        }
    }

    /// Reconnect when committed audio preferences change. Keep driver calls off the UI thread.
    pub fn configure_output(&self, device_id: &str, latency_ms: u32) {
        let mut s = self.lock();
        if s.output_config.device_id == device_id && s.output_config.latency_ms == latency_ms {
            return;
        }
        s.output_config = bae_media::playback::OutputConfig {
            device_id: device_id.to_owned(),
            latency_ms,
        };
        if s.opening_audio {
            return;
        }
        s.opening_audio = true;
        drop(s);
        self.spawn_audio_worker(None);
    }

    /// Refresh the device picker when opened after a device was plugged in.
    pub fn refresh_output_devices(&self) {
        let mut s = self.lock();
        if s.refreshing_devices || s.opening_audio {
            return;
        }
        s.refreshing_devices = true;
        drop(s);
        // Weak, like the device worker: enumerating may block in the OS.
        let session = self.downgrade();
        if std::thread::Builder::new()
            .name("bae-audio-endpoints".into())
            .spawn(move || {
                bae_gpu::warm_up::lower_priority();
                let devices = Arc::new(bae_media::playback::OutputDevices::enumerate());
                if let Some(shared) = session.upgrade() {
                    let mut s = shared.lock();
                    s.output_devices = devices;
                    s.refreshing_devices = false;
                }
            })
            .is_err()
        {
            self.lock().refreshing_devices = false;
        }
    }

    /// Opens the output device on its own thread (OS negotiation may block). It
    /// needs no GPU. Does nothing while a device is open or opening.
    pub(crate) fn start_audio(&self) {
        self.start_audio_for(None);
    }

    /// [`Self::start_audio`] for somebody who plays sound: `heard` is told when there is no
    /// device for it.
    fn start_audio_for(&self, heard: Option<bae_ui::Actions>) {
        {
            let mut s = self.lock();
            if s.opening_audio
                || s.output
                    .as_ref()
                    .is_some_and(|output| !output.device_lost())
            {
                return;
            }
            s.opening_audio = true;
        }
        self.spawn_audio_worker(heard);
    }

    fn spawn_audio_worker(&self, heard: Option<bae_ui::Actions>) {
        let session = self.downgrade();
        if let Err(error) = std::thread::Builder::new()
            .name("bae-audio-device".into())
            .spawn(move || {
                if let Err(error) = Self::open_audio(&session) {
                    tracing::warn!(%error, "Audio output unavailable");
                    let once = || {
                        let shared = session.upgrade()?;
                        let said = std::mem::replace(&mut shared.lock().no_sound_said, true);
                        (!said).then_some(())
                    };
                    if let Some(heard) = heard.filter(|_| once().is_some()) {
                        let why = crate::why::NO_SOUND_DEVICE;
                        crate::why::tell(Some(&heard), "Play", why, &error);
                    }
                }
            })
        {
            self.lock().opening_audio = false;
            tracing::warn!(%error, "Could not start the audio device worker");
        }
    }

    /// [`Self::retry_audio`] as `info`'s preview begins: with sound in it, a device that is
    /// not there is said, once while BAE runs.
    pub(crate) fn retry_audio_for(&self, cx: &bae_ui::PanelContext<'_>, info: &CompInfo) {
        let silent = {
            let s = self.lock();
            s.is_playing() || s.no_sound_said || s.output.is_some() || !s.preview_options().audio
        };
        let heard = cx.resources.get::<bae_ui::Actions>().filter(|_| !silent);
        let files = crate::footage_status::found(cx.resources);
        let heard = heard.filter(|_| {
            let mix = bae_media::mix::AudioMix::with_files(cx.stage, &info.path, &|asset| {
                files.file(asset)
            });
            !mix.is_empty()
        });
        self.retry_audio_with(heard.cloned());
    }

    /// A user can connect a device after starting the application.
    pub(crate) fn retry_audio(&self) {
        self.retry_audio_with(None);
    }

    fn retry_audio_with(&self, heard: Option<bae_ui::Actions>) {
        let needed = {
            let s = self.lock();
            match s.retry_audio_after {
                Some(at) => Instant::now() >= at,
                // Never opened or lost: open it now rather than wait for a failure.
                None => s
                    .output
                    .as_ref()
                    .is_none_or(bae_media::playback::AudioOutput::device_lost),
            }
        };
        if needed {
            self.start_audio_for(heard);
        }
    }
}

/// Module setup already started the device. As the first warm-up task this
/// only reopens a failed or lost one, on its own thread, so it never holds up
/// the GPU tasks.
/// Weak: the warm-up thread keeps its tasks while it runs them all.
impl bae_gpu::WarmUp for WeakSession {
    fn name(&self) -> &str {
        "audio output"
    }

    fn priority(&self) -> u8 {
        0
    }

    fn run(&self, _gpu: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        if let Some(session) = self.upgrade() {
            session.start_audio();
        }
        Ok(())
    }
}

/// Frames to wait for a pending item before giving up (the command failed).
const PENDING_FRAMES: u32 = 30;

impl Session {
    /// Whether something copied in BAE is there to paste.
    pub(crate) fn has_copied(&self) -> bool {
        self.clipboard.is_some()
            || !self.layer_clipboard.is_empty()
            || !self.content_clipboard.is_empty()
            || !self.expression_clipboard.is_empty()
    }

    /// Puts expressions on the clipboard; the other clipboards empty, so Paste
    /// pastes them (the last copy wins).
    pub(crate) fn set_expression_clipboard(&mut self, clip: Vec<crate::expr::CopiedExpression>) {
        self.artwork.copied_here();
        self.expression_clipboard = clip;
        self.clipboard = None;
        self.layer_clipboard.clear();
        self.content_clipboard.clear();
        self.item_clipboard.clear();
    }

    /// Puts project items on the clipboard; the other clipboards empty.
    pub(crate) fn copied_items(&mut self, items: Vec<bae_motion::items::CopiedItem>) {
        self.set_expression_clipboard(Vec::new());
        self.item_clipboard = items;
    }

    /// Select effects the way AE does from Effect Controls, the Flowchart or
    /// Reveal in Effect Controls: the effects (not their layers) become what
    /// Clear, Copy and Duplicate act on. Their Timeline rows are selected with
    /// them, their layers stay selected, keyframes and properties are not.
    pub(crate) fn select_effects(&mut self, effects: Vec<PrimPath>) {
        let mut layers: Vec<PrimPath> = Vec::new();
        self.selected_groups.clear();
        for e in &effects {
            if let Some(l) = bae_motion::effect::layer_of_effect(e) {
                self.selected_groups.push(format!("{l}#{e}"));
                if !layers.contains(&l) {
                    layers.push(l);
                }
            }
        }
        if !layers.is_empty() {
            self.selected_layers = layers;
        }
        self.selected_keys.clear();
        self.selected_props.clear();
        self.selected_effects = effects;
    }

    /// A click on an effect in Effect Controls or the Timeline, as AE 26.2
    /// selects (docs/reference/ae/interaction/effects-selection-clipboard.md):
    /// a plain click selects only it (one already in a multiple selection
    /// keeps it, to drag them), Cmd toggles it, Shift selects the range from
    /// the anchor among its layer's effects instead of the selection.
    pub(crate) fn click_effect(&mut self, stage: &Stage, effect: &PrimPath, mods: egui::Modifiers) {
        let order = bae_motion::effect::layer_of_effect(effect)
            .map(|l| bae_motion::effect::effects_of(stage, &l))
            .unwrap_or_default();
        let mut picked = self.selected_effects.clone();
        if mods.command {
            if let Some(i) = picked.iter().position(|e| e == effect) {
                picked.remove(i);
                self.effect_anchor = self.effect_lead.clone();
            } else {
                picked.push(effect.clone());
            }
        } else if mods.shift
            && let Some(from) = self
                .effect_anchor
                .as_ref()
                .and_then(|a| order.iter().position(|e| e == a))
            && let Some(to) = order.iter().position(|e| e == effect)
        {
            picked = order[from.min(to)..=from.max(to)].to_vec();
            self.effect_lead = Some(effect.clone());
        } else {
            if !(picked.len() > 1 && picked.contains(effect)) {
                picked = vec![effect.clone()];
            }
            self.effect_anchor = Some(effect.clone());
            self.effect_lead = Some(effect.clone());
        }
        self.select_effects(picked);
    }

    /// Effect Controls highlights the effects among the selected Timeline
    /// group rows (AE keeps both panels on one selection).
    pub(crate) fn sync_effects_from_groups(&mut self) {
        self.selected_effects = self
            .selected_groups
            .iter()
            .filter_map(|g| group_prim(g))
            .filter(|p| bae_motion::effect::layer_of_effect(p).is_some())
            .collect();
    }

    /// Cached preview spans displayed on the timeline for this composition revision.
    pub fn cached_frames(&self, comp: &PrimPath, revision: u64) -> &[TimeRange] {
        match &self.cached_preview {
            Some((path, rev, spans)) if path == comp && *rev == revision => spans,
            _ => &[],
        }
    }

    /// This user is changing these properties now (a value or layer drag, a
    /// value being typed, a change just made).
    pub fn note_editing(&mut self, props: impl IntoIterator<Item = (PrimPath, String)>) {
        self.note_editing_at(props, Instant::now());
    }

    /// [`Session::note_editing`] as of `at` (tests: someone who stopped).
    pub fn note_editing_at(
        &mut self,
        props: impl IntoIterator<Item = (PrimPath, String)>,
        at: Instant,
    ) {
        for (path, attr) in props {
            self.editing_now
                .retain(|(p, a, _)| !(*p == path && *a == attr));
            self.editing_now.push((path, attr, at));
        }
        // Only the last minute matters (what others see is a few seconds).
        self.editing_now
            .retain(|(.., at)| at.elapsed() < std::time::Duration::from_secs(60));
    }

    /// The properties this user changed or is changing within `within`
    /// ([`Session::note_editing`]), oldest first.
    pub fn editing_props(&self, within: std::time::Duration) -> Vec<(PrimPath, String)> {
        self.editing_now
            .iter()
            .filter(|(.., at)| at.elapsed() <= within)
            .map(|(p, a, _)| (p.clone(), a.clone()))
            .collect()
    }

    /// What panels evaluate in place of the stage while something is dragged:
    /// the value drag ([`Scrub`]) and the keyframe drag ([`KeyPreview`]).
    pub fn live_overrides(&self, stage: &Stage) -> Vec<bae_anim::AttrOverride> {
        let mut out: Vec<bae_anim::AttrOverride> = self
            .key_preview
            .iter()
            .flat_map(|k| k.specs.iter().cloned())
            .filter(|o| stage.has_prim(&o.prim))
            .collect();
        if let Some(s) = &self.scrub {
            for o in s.overrides(stage) {
                out.retain(|x| !(x.prim == o.prim && x.attr == o.attr));
                out.push(o);
            }
        }
        self.add_peer_overrides(stage, &mut out);
        out
    }

    /// The latest background enumeration for the audio preferences.
    pub fn output_devices(&self) -> &bae_media::playback::OutputDevices {
        &self.output_devices
    }
    /// The device worker will publish an updated stream or picker.
    pub fn audio_device_pending(&self) -> bool {
        self.opening_audio || self.refreshing_devices
    }
    /// Device-reported buffer duration of the active output stream.
    pub fn audio_buffer_ms(&self) -> Option<f64> {
        let output = self.output.as_ref().filter(|o| !o.device_lost())?;
        Some(1000.0 * f64::from(output.buffer_frames()?) / f64::from(output.sample_rate()))
    }
    /// Apply the channel mapping to the active stream and any replacement device.
    pub fn set_audio_mapping(&mut self, left_to_second: bool, right_to_first: bool) {
        self.audio_mapping = (left_to_second, right_to_first);
        if let Some(output) = &self.output {
            output.set_channel_mapping(left_to_second, right_to_first);
        }
    }

    /// The warmed device the preview is currently using.
    pub fn audio_output_info(&self) -> Option<(&str, u16, u32)> {
        let output = self.output.as_ref().filter(|o| !o.device_lost())?;
        let (name, channels) = output.device_info();
        Some((name, channels, output.sample_rate()))
    }

    pub(crate) fn text_range(&self, layer: Option<&PrimPath>) -> Option<std::ops::Range<usize>> {
        let (owner, time, range) = self.text_selection.as_ref()?;
        (Some(owner) == layer
            && *time == self.active_time()
            && self.selected_layers.as_slice() == std::slice::from_ref(owner))
        .then(|| range.clone())
    }

    /// [`Self::text_caret`] in `layer`, as [`Self::text_range`].
    pub(crate) fn caret(&self, layer: Option<&PrimPath>) -> Option<usize> {
        let (owner, time, at) = self.text_caret.as_ref()?;
        (Some(owner) == layer
            && *time == self.active_time()
            && self.selected_layers.as_slice() == std::slice::from_ref(owner))
        .then_some(*at)
    }

    /// No text is edited any more, or it is not known where.
    pub(crate) fn no_text_selection(&mut self) {
        self.text_selection = None;
        self.text_caret = None;
    }

    /// Current time of `comp` (comp time, on a frame boundary).
    pub fn time(&self, comp: &PrimPath) -> Time {
        self.times.get(comp).copied().unwrap_or(Time::ZERO)
    }

    /// Where the current-time indicator of `comp` is: a preview leaves it where it was (AE), and
    /// a line of its own goes along with the pictures ([`Self::preview_time`]).
    pub fn indicator(&self, comp: &PrimPath) -> Time {
        let playing = self.playback.as_ref().filter(|pb| pb.comp == *comp);
        playing.map_or_else(|| self.time(comp), |pb| pb.before)
    }

    /// The time of the picture a preview of `comp` shows, while one runs.
    pub fn preview_time(&self, comp: &PrimPath) -> Option<Time> {
        let playing = self.playback.as_ref().is_some_and(|pb| pb.comp == *comp);
        playing.then(|| self.time(comp))
    }

    /// The layer opened in the Layer panel (from the Timeline), if any.
    pub fn opened_layer(&self) -> Option<&PrimPath> {
        self.layer_panel.as_ref()
    }

    /// Current time of the active comp.
    pub fn active_time(&self) -> Time {
        self.active_comp
            .as_ref()
            .map_or(Time::ZERO, |c| self.time(c))
    }

    /// Move the current time of `comp`, snapped to a frame and kept inside the comp.
    pub fn set_time(&mut self, info: &CompInfo, t: Time) {
        let at = self.update_time(info, t);
        let playing = self
            .playback
            .as_ref()
            .filter(|pb| pb.comp == info.path)
            .map(|pb| pb.range);
        match playing {
            Some(range) if range.contains(at) => {
                if let Some(pb) = &mut self.playback {
                    pb.before = at;
                }
                self.restart_clock(at);
                self.audio_clock = self.audio_clock && self.cue_sound(Duration::ZERO);
            }
            Some(_) => self.stop(),
            None => {}
        }
    }

    /// Pre-roll: while playback has not left its first frame and the viewer
    /// cannot show that frame yet (a cold start), the clock and the sound
    /// wait for it ([`PREROLL_MAX`] at most) instead of skipping it.
    pub(crate) fn hold_first_frame(&mut self, ready: bool) {
        if let Some(pb) = &mut self.playback {
            pb.unseen = 0;
            pb.holding = !ready && pb.ordinal == 0 && pb.requested.elapsed() < PREROLL_MAX;
            if pb.holding {
                pb.started = Instant::now();
            }
        }
    }

    /// Restart the frame clock at `t`: playback continues from there.
    fn restart_clock(&mut self, t: Time) {
        if let Some(pb) = &mut self.playback {
            pb.frame = pb.rate.time_to_frame(t);
            pb.start = pb.frame;
            pb.started = Instant::now();
            pb.ordinal = 0;
            pb.unseen = 0;
            pb.holding = false;
            pb.waiting_for_picture = false;
            pb.frozen = None;
            pb.sound = None;
            self.pace.end();
            self.playback_stats = PlaybackStats {
                sample: Some(pb.started),
                ..Default::default()
            };
        }
    }

    /// Tests: a preview shows the picture at `t`.
    #[cfg(test)]
    pub(crate) fn show_at(&mut self, info: &CompInfo, t: Time) {
        self.update_time(info, t);
    }

    fn update_time(&mut self, info: &CompInfo, t: Time) -> Time {
        let at = info.playhead_time(t);
        self.times.insert(info.path.clone(), at);
        at
    }

    /// Make `comp` the active comp (opening a timeline tab for it).
    /// Where this user's mouse pointer is: over a comp in a viewer, on a
    /// Timeline row at a time, on a property's row.
    pub fn my_pointer(&self) -> Option<bae_ui::pointers::PointerAt> {
        self.my_pointer.as_ref().map(|(_, at)| at.clone())
    }

    pub fn open_comp(&mut self, comp: &PrimPath) {
        if self.active_comp.as_ref() != Some(comp) {
            self.last_comp = self.active_comp.clone();
            self.mini_flow = None;
            self.selected_layers.clear();
            self.selected_keys.clear();
            self.selected_props.clear();
            self.stop();
        }
        if !self.open_comps.contains(comp) {
            self.open_comps.push(comp.clone());
        }
        // A comp on the navigator's path keeps the path; any other starts one.
        if !self.comp_flow.contains(comp) {
            self.comp_flow = vec![comp.clone()];
        }
        self.active_comp = Some(comp.clone());
    }

    /// Open `comp` from a pre-comp layer in `parent`: the navigator's path runs
    /// through `parent` to `comp`.
    pub fn open_from(&mut self, parent: &PrimPath, comp: &PrimPath) {
        match self.comp_flow.iter().position(|c| c == parent) {
            Some(i) => self.comp_flow.truncate(i + 1),
            None => self.comp_flow = vec![parent.clone()],
        }
        self.comp_flow.push(comp.clone());
        self.open_comp(comp);
    }

    /// Close a timeline tab.
    pub fn close_comp(&mut self, comp: &PrimPath) {
        self.open_comps.retain(|c| c != comp);
        if self.active_comp.as_ref() == Some(comp) {
            self.mini_flow = None;
            self.active_comp = self.open_comps.last().cloned();
            self.selected_layers.clear();
            self.selected_keys.clear();
            self.selected_props.clear();
            self.stop();
        }
    }

    /// Select something once a command has created it.
    pub fn expect(&mut self, what: Pending) {
        self.pending.push((what, 0));
    }

    /// Keep `name` taken until the command creating `path` has run.
    pub fn reserve_name(&mut self, path: PrimPath, name: String) {
        self.reserved.push((path, name));
    }

    /// Names reserved for items about to be created under `parent`.
    pub fn reserved_names<'a>(&'a self, parent: &'a PrimPath) -> impl Iterator<Item = String> + 'a {
        self.reserved
            .iter()
            .filter(move |(p, _)| p.parent().as_ref() == Some(parent))
            .map(|(_, n)| n.clone())
    }

    /// Drop references to prims that no longer exist and resolve pending items.
    /// Called once per frame by the panels (cheap).
    pub fn sync(&mut self, stage: &Stage) {
        if let Some((revision, at)) = self.key_preview.as_ref().and_then(|k| k.committed)
            && (stage.revision() != revision || at.elapsed() > Duration::from_millis(500))
        {
            self.key_preview = None;
        }
        if let Some((revision, at)) = self.scrub.as_ref().and_then(|s| s.committed)
            && (stage.revision() != revision
                || at.elapsed() > std::time::Duration::from_millis(500))
        {
            self.scrub = None;
        }
        let pending = std::mem::take(&mut self.pending);
        for (what, age) in pending {
            if let Pending::NewComps { before, queue } = &what {
                let added: Vec<PrimPath> = query::comps(stage)
                    .into_iter()
                    .filter(|c| !before.contains(c))
                    .collect();
                if let Some(first) = added.first() {
                    self.open_comp(first);
                    self.timeline_front = !*queue;
                    if *queue {
                        self.queue_comps.extend(added);
                    }
                } else if age < PENDING_FRAMES {
                    self.pending.push((what, age + 1));
                }
                continue;
            }
            if let Pending::NewItems { before } = &what {
                let mut added = bae_motion::items::items(stage);
                added.retain(|i| !before.contains(i));
                // (Not what is in an added folder.)
                let all = added.clone();
                added.retain(|i| !i.ancestors().any(|a| a != *i && all.contains(&a)));
                if !added.is_empty() {
                    self.selected_items = added;
                } else if age < PENDING_FRAMES {
                    self.pending.push((what, age + 1));
                }
                continue;
            }
            if let Pending::Keys(keys) = &what {
                let landed = keys.iter().all(|k| {
                    query::attr_spec(stage, &k.path, &k.attr)
                        .is_some_and(|s| s.keyframes.contains_key(&k.time))
                });
                if !landed && age < PENDING_FRAMES {
                    self.pending.push((what, age + 1));
                }
                continue;
            }
            if let Pending::NewEffects { layers, before } = &what {
                let added: Vec<PrimPath> = layers
                    .iter()
                    .flat_map(|l| bae_motion::effect::effects_of(stage, l))
                    .filter(|e| !before.contains(e))
                    .collect();
                if !added.is_empty() {
                    // Their Timeline rows too: Clear, Copy and Duplicate act on
                    // them (not on the layer).
                    self.select_effects(added);
                } else if age < PENDING_FRAMES {
                    self.pending.push((what, age + 1));
                }
                continue;
            }
            if let Pending::NewGroup { layer, before } = &what {
                match shape_groups(stage, layer)
                    .into_iter()
                    .find(|g| !before.contains(g))
                {
                    Some(g) => self.selected_groups = vec![format!("{layer}#{g}")],
                    None if age < PENDING_FRAMES => self.pending.push((what, age + 1)),
                    None => {}
                }
                continue;
            }
            if let Pending::NewContent { parents, before } = &what {
                let rows: Vec<String> = parents
                    .iter()
                    .flat_map(|p| stage.children(p))
                    .filter(|c| !before.contains(c))
                    .filter_map(|c| Some(format!("{}#{c}", query::owning_layer(stage, &c)?)))
                    .collect();
                if !rows.is_empty() {
                    self.selected_groups = rows;
                } else if age < PENDING_FRAMES {
                    self.pending.push((what, age + 1));
                }
                continue;
            }
            if let Pending::AddedLayers { comp, before } = &what {
                let added: Vec<PrimPath> = query::comp_layers(stage, comp)
                    .into_iter()
                    .filter(|l| !before.contains(l))
                    .collect();
                if !added.is_empty() {
                    self.selected_layers.retain(|l| stage.has_prim(l));
                    self.selected_layers.extend(added);
                } else if age < PENDING_FRAMES {
                    self.pending.push((what, age + 1));
                }
                continue;
            }
            if let Pending::NewLayers { comp, before } = &what {
                let added: Vec<PrimPath> = query::comp_layers(stage, comp)
                    .into_iter()
                    .filter(|l| !before.contains(l))
                    .collect();
                if !added.is_empty() {
                    self.selected_layers = added;
                    self.selected_keys.clear();
                } else if age < PENDING_FRAMES {
                    self.pending.push((what, age + 1));
                }
                continue;
            }
            let path = match &what {
                Pending::Comp(p) | Pending::Layer(p) => p,
                Pending::NewLayers { .. }
                | Pending::AddedLayers { .. }
                | Pending::NewEffects { .. }
                | Pending::NewGroup { .. }
                | Pending::NewContent { .. }
                | Pending::Keys(_)
                | Pending::NewItems { .. }
                | Pending::NewComps { .. } => {
                    unreachable!("handled above")
                }
            };
            if stage.has_prim(path) {
                match what {
                    Pending::Comp(c) => {
                        self.open_comp(&c);
                        self.timeline_front = true;
                    }
                    Pending::Layer(l) => {
                        self.timeline_front = true;
                        if let Some(c) = query::owning_comp(stage, &l) {
                            self.open_comp(&c);
                        }
                        self.selected_layers = vec![l];
                        self.selected_keys.clear();
                    }
                    Pending::NewLayers { .. }
                    | Pending::AddedLayers { .. }
                    | Pending::NewEffects { .. }
                    | Pending::NewGroup { .. }
                    | Pending::NewContent { .. }
                    | Pending::Keys(_)
                    | Pending::NewItems { .. }
                    | Pending::NewComps { .. } => {}
                }
            } else if age < PENDING_FRAMES {
                self.pending.push((what, age + 1));
            }
        }
        // A reservation ends when its item exists or its command gave up.
        let waiting: Vec<PrimPath> = self
            .pending
            .iter()
            .filter_map(|(w, _)| match w {
                Pending::Comp(p) | Pending::Layer(p) => Some(p.clone()),
                Pending::NewLayers { .. }
                | Pending::AddedLayers { .. }
                | Pending::NewEffects { .. }
                | Pending::NewGroup { .. }
                | Pending::NewContent { .. }
                | Pending::Keys(_)
                | Pending::NewItems { .. }
                | Pending::NewComps { .. } => None,
            })
            .collect();
        self.reserved
            .retain(|(p, _)| !stage.has_prim(p) && waiting.contains(p));
        self.open_comps
            .retain(|c| query::comp_info(stage, c).is_some());
        if self
            .active_comp
            .as_ref()
            .is_some_and(|c| query::comp_info(stage, c).is_none())
        {
            self.active_comp = self.open_comps.last().cloned();
            self.stop();
        }
        // AE: a locked layer cannot be selected, so locking one deselects it.
        let gone = |owner: &PrimPath, time: Time| {
            self.selected_layers.as_slice() != std::slice::from_ref(owner)
                || time != self.active_time()
        };
        let selection = self.text_selection.as_ref();
        let caret = self.text_caret.as_ref();
        if selection.is_some_and(|(o, t, _)| gone(o, *t))
            || caret.is_some_and(|(o, t, _)| gone(o, *t))
        {
            self.no_text_selection();
        }
        // The checks below only drop entries the project no longer has (or
        // locked): nothing to redo while neither changed.
        let fingerprint = |s: &Self| {
            [
                s.selected_layers.len(),
                s.selected_items.len(),
                s.selected_keys.len(),
                s.reveal.len(),
                s.selected_props.len(),
                s.graph_set.len(),
                s.selected_effects.len(),
            ]
        };
        if self.pending.is_empty() && self.validated == Some((stage.revision(), fingerprint(self)))
        {
            return;
        }
        self.selected_layers
            .retain(|l| stage.has_prim(l) && !query::is_locked(stage, l));
        self.selected_items.retain(|l| stage.has_prim(l));
        let expected: Vec<&KeyRef> = self
            .pending
            .iter()
            .filter_map(|(w, _)| match w {
                Pending::Keys(keys) => Some(keys.iter()),
                _ => None,
            })
            .flatten()
            .collect();
        let selected = std::mem::take(&mut self.selected_keys);
        self.selected_keys = selected
            .into_iter()
            .filter(|k| {
                expected.contains(&k)
                    || query::attr_spec(stage, &k.path, &k.attr)
                        .is_some_and(|s| s.keyframes.contains_key(&k.time))
            })
            .collect();
        self.reveal.retain(|l, _| stage.has_prim(l));
        self.selected_props
            .retain(|(p, _)| stage.has_prim(p) && query::locked_layer_of(stage, p).is_none());
        self.graph_set.retain(|(p, _)| stage.has_prim(p));
        self.selected_effects.retain(|e| stage.has_prim(e));
        self.validated = Some((stage.revision(), fingerprint(self)));
    }

    /// The audio device is playing preview samples right now.
    pub fn audio_audible(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(bae_media::playback::AudioOutput::audible)
    }

    /// Keep the meters moving through the last audible scrub sample.
    pub(crate) fn monitoring_audio(&self) -> bool {
        (self.audio_clock || self.last_scrub.is_some())
            && self
                .output
                .as_ref()
                .is_some_and(|output| !output.finished())
    }

    pub(crate) fn apply_preview_options(
        &mut self,
        shortcut: PreviewShortcut,
        options: PreviewOptions,
        info: Option<&CompInfo>,
    ) {
        let old = std::mem::replace(
            &mut self.preview.profiles[shortcut as usize],
            options.clone(),
        );
        let Some(info) = info else { return };
        let now = self.time(&info.path);
        let range = self.preview_range(info, now);
        let Some(pb) = self.playback.as_mut().filter(|pb| pb.shortcut == shortcut) else {
            return;
        };
        let range_changed = old.range != options.range;
        if range_changed || old.skip != options.skip || old.resolution != options.resolution {
            pb.cache_report = None;
        }
        if range_changed {
            pb.range = range;
        }
        pb.fps = options
            .fps
            .unwrap_or_else(|| info.frame_rate.as_f64())
            .max(1e-3);
        if pb.caching.is_some() {
            if !options.video || !options.cache_before {
                self.finish_cache(info, false);
            } else if range_changed
                || old.skip != options.skip
                || old.resolution != options.resolution
                || old.cache_from_current != options.cache_from_current
            {
                pb.caching = Some(CachePass::new(pb, &options));
            }
        } else if range_changed
            || old.audio != options.audio
            || old.fps != options.fps
            || old.video != options.video
            || old.skip != options.skip
        {
            let range = pb.range;
            let at = if range.contains(now) {
                now
            } else {
                range.start
            };
            self.update_time(info, at);
            self.restart_clock(at);
            let use_audio = self.sound_clocks(info);
            if !use_audio && let Some(output) = &self.output {
                output.stop();
            }
            self.audio_clock = use_audio && self.cue_sound(Duration::ZERO);
        }
    }

    pub fn preview_options(&self) -> &PreviewOptions {
        if let Some(options) = self
            .playback
            .as_ref()
            .and_then(|p| p.options.as_deref())
            .or(self.next_options.as_ref())
        {
            return options;
        }
        let shortcut = self
            .playback
            .as_ref()
            .map_or(self.preview.selected, |p| p.shortcut);
        &self.preview.profiles[shortcut as usize]
    }

    pub fn fullscreen_preview(&self) -> bool {
        self.is_playing() && self.preview_options().fullscreen && self.preview_options().video
    }

    pub fn is_playing(&self) -> bool {
        self.playback.is_some()
    }

    /// While playing: up to which frame, counted from the first and across
    /// loops, the pictures have reached the window.
    pub fn preview_pictures(&self) -> Option<u64> {
        self.is_playing().then_some(self.playback_stats.next_source)
    }

    /// Playback follows the audio device's clock (it plays the comp's mix).
    #[cfg(test)]
    pub(crate) fn audio_clock(&self) -> bool {
        self.audio_clock
    }

    /// The device is being opened; an output device is open.
    #[cfg(test)]
    pub(crate) fn audio_device(&self) -> (bool, bool) {
        (self.opening_audio, self.output.is_some())
    }

    /// The range Preview ▸ Range plays for the current time `now`.
    pub fn preview_range(&self, info: &CompInfo, now: Time) -> TimeRange {
        self.preview_options().range.bounds(info, now)
    }

    /// Where playback of `info` would start and the range it plays (Preview
    /// panel options): the current time inside the range (not on its last
    /// frame) when playing from the current time, else the range's start.
    pub fn play_start(&self, info: &CompInfo) -> (Time, TimeRange) {
        let now = self.time(&info.path);
        let range = self.preview_range(info, now);
        let from = if self.preview_options().from_current
            && range.contains(now)
            && now + info.frame_duration() < range.end
        {
            now
        } else {
            range.start
        };
        (from, range)
    }

    /// Start playing the active comp (Preview panel options): from the current
    /// time or the start of the range, through the range.
    pub fn play(&mut self, info: &CompInfo) {
        let now = self.time(&info.path);
        let (from, range) = self.play_start(info);
        let fps = self
            .preview_options()
            .fps
            .unwrap_or_else(|| info.frame_rate.as_f64())
            .max(1e-3);
        let options = self.next_options.take().map(Box::new);
        let started = Instant::now();
        self.times.insert(info.path.clone(), from);
        let frame = info.frame_rate.time_to_frame(from);
        self.playback = Some(Playback {
            shortcut: self.preview.selected,
            caching: None,
            cache_report: None,
            comp: info.path.clone(),
            started,
            frame,
            start: frame,
            rate: info.frame_rate,
            fps,
            ordinal: 0,
            refresh: None,
            display_clock: false,
            holding: false,
            waiting_for_picture: false,
            frozen: None,
            unseen: 0,
            sound: None,
            work_area: info.work_area,
            revision: None,
            range,
            before: now,
            requested: started,
            options,
        });
        self.pace.end();
        self.playback_stats = PlaybackStats {
            sample: Some(started),
            ..Default::default()
        };
    }

    /// Another preview frame rate plays at another speed: the sound does not
    /// drive the clock then (AE plays it only at the comp's rate).
    fn sound_clocks(&self, info: &CompInfo) -> bool {
        self.preview_options().audio
            && self
                .preview_options()
                .fps
                .is_none_or(|fps| (fps - info.frame_rate.as_f64()).abs() < 1e-3)
    }

    /// Refresh the producer's snapshot once per composition edit. Timeline seeks
    /// reuse the same producer, snapshot and open decoders.
    fn prepare_mix(&mut self, cx: &bae_ui::PanelContext<'_>, info: &CompInfo) -> bool {
        let Some(output) = &self.output else {
            return false;
        };
        let revision = cx.stage.revision();
        // The journal of edits starts with the first read.
        let _ = cx.stage.changes_since(revision);
        let files = crate::footage_status::found(cx.resources);
        if let Some((comp, seen, found)) = self.mix_revision.as_mut()
            && comp == &info.path
            && *found == files.generation
        {
            // Most edits change nothing one hears: the sound plays on.
            if !bae_media::mix::may_differ(cx.stage, *seen) {
                *seen = revision;
                return false;
            }
        }
        let mix =
            bae_media::mix::AudioMix::with_files(cx.stage, &info.path, &|asset| files.file(asset))
                .with_cache(
                    cx.resources
                        .get::<Arc<bae_media::conform::ConformedAudio>>()
                        .cloned(),
                );
        self.mix_has_audio = !mix.is_empty();
        output.prepare(mix);
        self.mix_revision = Some((info.path.clone(), revision, files.generation));
        true
    }

    /// Gets the prepared mix ready for the playing preview's clock at `due`;
    /// [`Session::tick`] plays it when it is. `false` without sound in it.
    fn cue_sound(&mut self, due: Duration) -> bool {
        let repeat = self.preview_options().repeat;
        let (Some(output), Some(pb)) = (&self.output, self.playback.as_mut()) else {
            return false;
        };
        let at = pb.position(due, repeat).filter(|_| self.mix_has_audio);
        let Some(at) = at else {
            pb.sound = None;
            output.stop();
            return false;
        };
        output.set_muted(false);
        output.cue(at, pb.range, repeat);
        pb.sound = Some(Sound::cued(due, Instant::now()));
        true
    }

    /// Play the prepared mix from `at` at once (audio scrubbing); without
    /// sound in it, silence whatever the device still plays from an earlier
    /// seek.
    fn sound(&self, at: Time, range: TimeRange, repeat: bool) -> bool {
        let Some(output) = &self.output else {
            return false;
        };
        if self.mix_has_audio {
            output.set_muted(false);
            output.seek(at, range, repeat);
            true
        } else {
            output.stop();
            false
        }
    }

    /// Alt+Numpad 0: the `frames` frames up to and including the current time,
    /// with the Numpad 0 shortcut's other settings (AE's "Preview number of
    /// frames", 5 by default).
    pub(crate) fn preview_frames_before(
        &mut self,
        cx: &bae_ui::PanelContext<'_>,
        info: &CompInfo,
        frames: u32,
    ) {
        let mut options = self.preview.profiles[PreviewShortcut::Numpad as usize].clone();
        options.range = PreviewRange::Before(frames);
        options.from_current = false;
        self.next_options = Some(options);
        self.preview(cx, info);
        self.next_options = None;
    }

    /// Composition ▸ Preview ▸ Audio: the comp's sound alone (the viewer
    /// stays dark), once, from the current time to the end (Numpad .) or
    /// over the work area (Alt+Numpad .).
    pub(crate) fn preview_audio(
        &mut self,
        cx: &bae_ui::PanelContext<'_>,
        info: &CompInfo,
        work_area: bool,
    ) {
        let mut options = self.preview_options().clone();
        options.video = false;
        options.audio = true;
        options.cache_before = false;
        options.fullscreen = false;
        options.repeat = false;
        options.fps = None;
        options.skip = 0;
        options.from_current = !work_area;
        options.range = if work_area {
            PreviewRange::WorkArea
        } else {
            PreviewRange::EntireDuration
        };
        self.next_options = Some(options);
        self.preview(cx, info);
        self.next_options = None;
    }

    pub(crate) fn preview(&mut self, cx: &bae_ui::PanelContext<'_>, info: &CompInfo) {
        self.footage_sound = false;
        self.mute_slow_preview =
            crate::prefs::current(cx.resources).bool("previews.mute_audio_when_not_realtime");
        self.prepare_mix(cx, info);
        self.play(info);
        let options = self.preview_options().clone();
        if options.video
            && options.cache_before
            && cx.resources.get::<Arc<bae_gpu::GpuContext>>().is_some()
        {
            let pb = self.playback.as_mut().unwrap();
            pb.caching = Some(CachePass::new(pb, &options));
            self.audio_clock = false;
            return;
        }
        self.audio_clock = self.sound_clocks(info) && self.cue_sound(Duration::ZERO);
    }

    pub(crate) fn scrub_to(
        &mut self,
        cx: &bae_ui::PanelContext<'_>,
        info: &CompInfo,
        time: Time,
        sound: bool,
    ) {
        if self.is_playing() || !sound {
            self.stop();
        }
        self.set_time(info, time);
        let at = self.time(&info.path);
        if sound && self.last_scrub != Some(at) {
            self.prepare_mix(cx, info);
            let end = (at + Time::from_seconds(0.08)).min(info.duration);
            if self.sound(at, TimeRange::new(at, end), false) {
                self.last_scrub = Some(at);
            }
        }
    }

    /// Stop playing. The device goes silent from its next buffer, whatever
    /// started the sound (playback, a scrub, a reseek the flags missed).
    pub fn stop(&mut self) {
        if let Some(output) = &self.output {
            output.stop();
            output.set_muted(false);
        }
        self.playback = None;
        self.pace.end();
        self.last_scrub = None;
        self.audio_clock = false;
    }

    /// Play `asset`'s own sound from `from` over `0..duration` (the Footage
    /// panel's preview). The composition's mix is prepared again when it plays.
    pub(crate) fn sound_footage(
        &mut self,
        cx: &bae_ui::PanelContext<'_>,
        asset: &PrimPath,
        from: Time,
        duration: Time,
        repeat: bool,
    ) {
        let Some(output) = &self.output else {
            return;
        };
        let files = crate::footage_status::found(cx.resources);
        let mix =
            bae_media::mix::AudioMix::from_footage(cx.stage, asset, &|asset| files.file(asset))
                .with_cache(
                    cx.resources
                        .get::<Arc<bae_media::conform::ConformedAudio>>()
                        .cloned(),
                );
        self.mix_revision = None;
        if mix.is_empty() {
            output.stop();
            return;
        }
        output.set_muted(false);
        output.prepare(mix);
        output.seek(from, TimeRange::new(Time::ZERO, duration), repeat);
        self.footage_sound = true;
    }

    /// Silence the Footage panel's preview sound.
    pub(crate) fn stop_footage_sound(&mut self) {
        if std::mem::take(&mut self.footage_sound)
            && let Some(output) = &self.output
        {
            output.stop();
        }
    }

    /// Keep the audio mix current while playing (once per composition edit):
    /// a new mix comes in where the clock is (a late device or a live layer
    /// edit). The shell ticks the clock. Stopped,
    /// edits do not rebuild the mix on the UI thread: starting playback and
    /// audio scrubbing prepare it when they need it.
    pub(crate) fn update_preview(&mut self, cx: &bae_ui::PanelContext<'_>, info: &CompInfo) {
        let mute =
            crate::prefs::current(cx.resources).bool("previews.mute_audio_when_not_realtime");
        if self.mute_slow_preview != mute
            && let Some(output) = &self.output
        {
            output.set_muted(mute && self.audio_clock && self.playback_stats.slow);
        }
        self.mute_slow_preview = mute;
        // A viewer locked to another comp keeps the playing comp's mix.
        if self
            .playback
            .as_ref()
            .is_some_and(|pb| pb.comp != info.path)
        {
            return;
        }
        if self.playback.is_some()
            && self.prepare_mix(cx, info)
            && let Some(pb) = &self.playback
            && pb.caching.is_none()
        {
            let clock = pb.clock(Instant::now());
            let due = pb.sound.as_ref().map_or(clock, |s| s.next_due(clock));
            self.audio_clock = self.sound_clocks(info) && self.cue_sound(due);
        }
    }

    /// Stop playing (Spacebar): the current time stays on the last frame shown,
    /// or goes back when Move Time To Preview Time is off.
    pub fn stop_preview(&mut self, info: &CompInfo) {
        let move_time = self.preview_options().move_time;
        if self.preview_options().play_cached
            && self
                .playback
                .as_ref()
                .and_then(|p| p.caching.as_ref())
                .is_some_and(|pass| pass.next > pass.first)
        {
            self.finish_cache(info, true);
            return;
        }
        let before = self
            .playback
            .as_ref()
            .filter(|p| p.comp == info.path)
            .map(|p| p.before);
        self.stop();
        if !move_time && let Some(time) = before {
            self.set_time(info, time);
        }
    }

    /// How far a viewer has come with the cache.
    pub(crate) fn keep_caching(&mut self, pass: CachePass) {
        if let Some(pb) = self.playback.as_mut() {
            pb.caching = Some(pass);
            pb.unseen = 0;
        }
    }

    pub(crate) fn finish_cache(&mut self, info: &CompInfo, limit_to_cached: bool) {
        let Some(pb) = self.playback.as_mut() else {
            return;
        };
        let Some(pass) = pb.caching.take() else {
            return;
        };
        if limit_to_cached && pass.next > pass.first && pass.next - pass.first < pass.frames {
            pb.range = TimeRange::new(
                pb.rate.frame_to_time(pass.first),
                pb.rate.frame_to_time(pass.next).min(pb.range.end),
            );
        }
        let range = pb.range;
        let at = pb.rate.frame_to_time(pb.start);
        let at = if range.contains(at) { at } else { range.start };
        self.times.insert(info.path.clone(), at);
        self.restart_clock(at);
        self.audio_clock = self.sound_clocks(info) && self.cue_sound(Duration::ZERO);
    }

    /// Edits to the work area or frame rate take effect without restarting the
    /// UI clock on unrelated project changes.
    pub fn sync_playback(&mut self, stage: &Stage) {
        let Some(pb) = self.playback.as_mut() else {
            return;
        };
        if pb.caching.is_some()
            && pb.unseen > UNSEEN_MAX
            && let Some(info) = query::comp_info(stage, &pb.comp)
        {
            // No viewer fills the cache: the Layer panel plays without.
            return self.finish_cache(&info, false);
        }
        if pb.revision == Some(stage.revision()) {
            return;
        }
        if pb.revision.is_some()
            && let Some(pass) = &mut pb.caching
        {
            pass.next = pass.first;
        }
        if pb.revision.is_some() {
            pb.cache_report = None;
        }
        pb.revision = Some(stage.revision());
        let Some(info) = query::comp_info(stage, &pb.comp) else {
            self.stop();
            return;
        };
        if pb.work_area != info.work_area || pb.rate != info.frame_rate {
            let shortcut = pb.shortcut;
            let editing = self.preview.selected;
            self.preview.selected = shortcut;
            self.playback = None;
            self.play(&info);
            self.preview.selected = editing;
            if let Some(pb) = self.playback.as_mut() {
                pb.revision = Some(stage.revision());
                self.audio_clock = self.audio_clock && self.cue_sound(Duration::ZERO);
            }
        }
    }

    /// A Skip 0 video preview needs FIFO so the swapchain cannot discard a
    /// submitted picture in favor of a newer one.
    pub fn ordered_preview(&self) -> bool {
        self.playback.as_ref().is_some_and(|p| p.caching.is_none())
            && self.preview_options().video
            && self.preview_options().skip == 0
    }

    /// When the surface and the preview have the same frequency, FIFO is
    /// already the clock. A second sleep until the next vblank can miss it.
    pub fn set_preview_refresh(&mut self, millihertz: Option<u32>) {
        if let Some(pb) = self.playback.as_mut() {
            pb.refresh = millihertz;
            let step = pb.frames_per_refresh() as f64;
            pb.display_clock =
                millihertz.is_some_and(|hz| (f64::from(hz) - pb.fps * 1000. / step).abs() <= 2.);
        }
    }

    pub fn playback_deadline(&self) -> Option<Instant> {
        self.playback
            .as_ref()
            // A viewer looks after the pictures it waits for.
            .filter(|p| p.unseen > 0 || p.caching.is_none() && !p.waiting_for_picture)
            .map(|p| {
                if p.display_clock {
                    p.started
                } else {
                    p.deadline()
                }
            })
    }

    /// Keeps the clock and the device's sound together ([`sound`]); whether
    /// the device played the range to its end.
    fn follow_sound(&mut self, now: Instant) -> bool {
        let repeat = self.preview_options().repeat;
        let (Some(output), Some(pb)) = (&self.output, self.playback.as_mut()) else {
            return false;
        };
        let clock = pb.clock(now);
        let Some(sound) = pb.sound.as_mut() else {
            return false;
        };
        output.set_loop(repeat);
        let device = sound::Device {
            ready: output.ready(),
            heard: Duration::from_secs_f64(output.elapsed().as_seconds().max(0.)),
        };
        match sound.step(clock, now, device) {
            sound::Step::Run => {}
            sound::Step::Play => output.release(),
            sound::Step::Clock(at) => pb.started = now.checked_sub(at).unwrap_or(now),
            sound::Step::Cue(due) => match pb.position(due, repeat) {
                Some(at) => output.cue(at, pb.range, repeat),
                None => {
                    // Nothing of the range is left to hear.
                    pb.sound = None;
                    output.stop();
                    return false;
                }
            },
        }
        output.finished()
    }

    /// Advance once before building the workspace. A second of the comp takes
    /// a second at any frame rate: playback follows its clock, the device's
    /// while it plays the mix, and steps over the frames that are more than
    /// the display shows. A picture that is not there when it is due is
    /// waited for, and the sound with it: every frame plays, and is in the
    /// cache for the next time (AE). With Skip or without
    /// video, late frames are left out instead. Ordinals count scheduled
    /// frames across loops, even when the event loop wakes several frames late.
    pub fn tick(&mut self, now: Instant) {
        let options = self.preview_options();
        let (repeat, skip, video) = (options.repeat, options.skip, options.video);
        let Some(pb) = self.playback.as_mut() else {
            return;
        };
        if pb.caching.is_some() {
            pb.unseen += 1;
            return;
        }
        self.playback_stats.drawn = None;
        if pb.holding && pb.requested.elapsed() < PREROLL_MAX {
            pb.started = now;
            return;
        }
        pb.unseen += 1;
        // A viewer draws the comp after each tick, if one shows it.
        let each_picture = video && skip == 0 && pb.unseen <= UNSEEN_MAX;
        let frozen = pb.frozen.is_some();
        let finished = self.audio_clock && !frozen && self.follow_sound(now);
        let Some(pb) = self.playback.as_mut() else {
            return;
        };
        let shown = self.playback_stats.next_source > pb.ordinal;
        let due = pb.ordinal_at(now);
        let (ordinal, freeze) = if each_picture {
            // As many frames on for each picture, whatever the clock rounds
            // to: the viewer has those ready. A display that does not say its
            // rate may be faster than 60 Hz.
            let step = pb.frames_per_refresh();
            let next = match pb.refresh {
                Some(_) => pb.ordinal + step,
                None => due.clamp(pb.ordinal + 1, pb.ordinal + step),
            };
            // One refresh, one picture when their rates match: the clock's own
            // rounding would show some twice.
            let early = pb.display_clock && shown && due >= pb.ordinal;
            if due < next && !early {
                return;
            }
            let heard = self.audio_clock && pb.sound.is_some();
            if shown {
                // A display that shows more pictures than there are makes up
                // for a short delay. Behind by more, the sound waits; without
                // sound the clock goes on from here.
                let short = (pb.fps * MADE_UP.as_secs_f64()) as u64;
                let behind = due >= next + step.max(short);
                if behind && !heard {
                    pb.run_from(Duration::from_secs_f64(next as f64 / pb.fps), now);
                }
                (next, behind && heard)
            } else {
                pb.waiting_for_picture = true;
                (pb.ordinal, heard)
            }
        } else {
            pb.waiting_for_picture = false;
            (due.max(pb.ordinal), false)
        };
        if freeze != frozen {
            if let Some(output) = &self.output {
                output.hold_for_video(freeze);
            }
            if freeze {
                pb.freeze(now);
            } else if let Some(at) = pb.frozen {
                pb.run_from(at, now);
                if let Some(sound) = &mut pb.sound {
                    sound.resumed(now);
                }
            }
        }
        let finished = finished && !each_picture;
        let stats = &mut self.playback_stats;
        if ordinal == pb.ordinal && !finished {
            return;
        }
        let (first, last) = pb.frame_range();
        let delta = ordinal - pb.ordinal;
        let until_end = (last - pb.frame + 1) as u64;
        let previous_ordinal = pb.ordinal;
        pb.ordinal = ordinal;
        // The device stops by itself at the end of a range it does not loop.
        let ended = finished || (!repeat && delta >= until_end);
        pb.frame = if ended {
            last
        } else {
            first + (pb.frame - first + delta as i64).rem_euclid(last - first + 1)
        };
        // Skip: only every (skip + 1)th frame is shown.
        let step = i64::from(skip) + 1;
        let shown = pb.frame - (pb.frame - pb.start).rem_euclid(step);
        self.times
            .insert(pb.comp.clone(), pb.rate.frame_to_time(shown.max(first)));
        if ended {
            stats.dropped += (previous_ordinal + until_end).saturating_sub(stats.next_source);
            self.stop();
        }
    }

    /// Called by the viewer for the actual texture used in this UI pass.
    pub(crate) fn drew_preview(&mut self, actual: Time) {
        if let Some(pb) = &mut self.playback {
            pb.unseen = 0;
        }
        // Multiple viewers can paint the same comp in one UI pass.
        // A late viewer must not overwrite an exact presentation.
        if self
            .playback
            .as_ref()
            .is_some_and(|pb| self.playback_stats.drawn != Some(pb.rate.frame_to_time(pb.frame)))
        {
            self.playback_stats.drawn = Some(actual);
        }
    }

    /// Called by the Layer panel for its picture at `time` of `comp`, `ready`
    /// or still to come. It plays when no viewer shows the comp (AE: Space
    /// with the Layer panel in front, whatever panel is active).
    pub(crate) fn drew_layer(&mut self, comp: &PrimPath, time: Time, ready: bool) {
        // A viewer starts the count over in every pass.
        let playing = self.playback.as_mut().filter(|pb| pb.comp == *comp);
        let Some(pb) = playing.filter(|pb| pb.caching.is_none() && pb.unseen > 1) else {
            return;
        };
        pb.unseen = 1;
        if ready {
            self.playback_stats.drawn = Some(time);
        }
    }

    /// Count only frames submitted to the native presentation surface.
    pub fn frame_presented(&mut self, now: Instant) {
        self.artwork.seen();
        let skip = self.preview_options().skip;
        let Some(pb) = self.playback.as_mut() else {
            return;
        };
        // Pictures nobody could have seen, or asked to skip, are no drops.
        let every = pb.frames_per_refresh().max(u64::from(skip) + 1);
        let stats = &mut self.playback_stats;
        let playing = crate::pace_log::Playing {
            comp: &pb.comp,
            rate: pb.rate,
            fps: pb.fps / every as f64,
            every,
        };
        self.pace.presented(now, &playing, stats.drawn);
        if let Some(time) = stats.drawn.take() {
            let (first, last) = pb.frame_range();
            let behind = (pb.frame - pb.rate.time_to_frame(time)).rem_euclid(last - first + 1);
            // A late frame still counts when it reaches the surface. A gap is
            // final only after a newer source frame has actually been shown.
            if let Some(source) = pb.ordinal.checked_sub(behind as u64)
                && source >= stats.next_source
            {
                stats.dropped += (source - stats.next_source).saturating_sub(every - 1);
                stats.next_source = source + 1;
                stats.frames += 1;
                pb.waiting_for_picture &= source != pb.ordinal;
            }
        }
        let elapsed = now.duration_since(*stats.sample.get_or_insert(now));
        if elapsed >= Duration::from_millis(500) {
            // Deliberately skipped frames still play in real time. Allow one
            // presentation boundary per sample window before declaring a drop.
            let requested = pb.fps / every as f64;
            stats.slow = f64::from(stats.frames + 1) < requested * elapsed.as_secs_f64();
            if self.mute_slow_preview
                && self.audio_clock
                && let Some(output) = &self.output
            {
                output.set_muted(stats.slow);
            }
            stats.fps = f64::from(stats.frames) / elapsed.as_secs_f64();
            stats.frames = 0;
            stats.sample = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::FrameRate;

    fn info() -> CompInfo {
        CompInfo {
            path: PrimPath::new("/c").unwrap(),
            name: "c".into(),
            width: 100,
            height: 100,
            pixel_aspect: 1.0,
            frame_rate: FrameRate::FPS_30,
            duration: Time::from_seconds(2.0),
            work_area: TimeRange::new(Time::ZERO, Time::from_seconds(2.0)),
            bg_color: [0.0; 4],
            display_start: Time::ZERO,
        }
    }

    #[test]
    fn preview_range_play_from_and_stop_follow_the_preview_panel() {
        let mut info = info();
        info.work_area = TimeRange::new(Time::from_seconds(0.5), Time::from_seconds(1.0));
        let mut s = Session::default();
        let now = Time::from_seconds(1.5);
        // AE's default: the work area grown to the current time.
        let r = s.preview_range(&info, now);
        assert_eq!(r.start, Time::from_seconds(0.5));
        assert!(r.end > now);
        s.preview.profiles[0].range = PreviewRange::WorkArea;
        assert_eq!(s.preview_range(&info, now), info.work_area);
        s.preview.profiles[0].range = PreviewRange::EntireDuration;
        assert_eq!(s.preview_range(&info, now).end, info.duration);
        // Play From: Start of Range.
        s.preview.profiles[0].range = PreviewRange::WorkArea;
        s.preview.profiles[0].from_current = false;
        s.set_time(&info, Time::from_seconds(0.7));
        s.play(&info);
        assert_eq!(s.time(&info.path), Time::from_seconds(0.5));
        // The indicator stays where it was.
        let was = info.frame_rate.snap(Time::from_seconds(0.7));
        assert_eq!(s.indicator(&info.path), was);
        assert_eq!(s.preview_time(&info.path), Some(Time::from_seconds(0.5)));
        // Move time to preview time off: Spacebar goes back to where it was.
        s.preview.profiles[0].move_time = false;
        s.stop_preview(&info);
        assert!(!s.is_playing());
        assert_eq!(s.time(&info.path), was);
        assert_eq!(s.preview_time(&info.path), None);
        // On: it goes to the picture shown last.
        s.preview.profiles[0].move_time = true;
        s.play(&info);
        s.stop_preview(&info);
        assert_eq!(s.time(&info.path), Time::from_seconds(0.5));
        assert_eq!(s.indicator(&info.path), Time::from_seconds(0.5));
        // Another time while it plays: the preview goes on from there, the indicator too.
        s.play(&info);
        s.set_time(&info, Time::from_seconds(0.8));
        assert!(s.is_playing());
        assert_eq!(s.indicator(&info.path), Time::from_seconds(0.8));
    }

    #[test]
    fn time_is_snapped_and_clamped() {
        let mut s = Session::default();
        let i = info();
        s.set_time(&i, Time::from_seconds(0.51));
        assert_eq!(s.time(&i.path), FrameRate::FPS_30.frame_to_time(15));
        s.set_time(&i, Time::from_seconds(5.0));
        assert_eq!(s.time(&i.path), FrameRate::FPS_30.frame_to_time(59));
        s.set_time(&i, Time(-5));
        assert_eq!(s.time(&i.path), Time::ZERO);
    }

    #[test]
    fn preview_recovers_from_a_slow_presentation_window() {
        let i = info();
        let mut session = Session::default();
        session.preview.selected = PreviewShortcut::ShiftNumpad;
        session.play(&i);
        // Editing another shortcut does not change the running preview's skip.
        session.preview.selected = PreviewShortcut::Space;
        let start = session.playback.as_ref().unwrap().started;
        session.frame_presented(start + Duration::from_millis(500));
        assert!(session.playback_stats.slow);
        for n in (16..=30).step_by(2) {
            let now = start + Duration::from_secs_f64(f64::from(n) / 30.0 + 0.001);
            session.tick(now);
            session.drew_preview(session.time(&i.path));
            session.frame_presented(now);
        }
        assert!(!session.playback_stats.slow);
    }

    /// Behind another panel no viewer fills the cache or shows a picture.
    #[test]
    fn playback_goes_on_without_a_viewer() {
        let i = info();
        let mut s = Session::default();
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        s.tick(start);
        assert!(s.playback_deadline().is_some());
        for n in 1..=30 {
            s.tick(start + Duration::from_millis(16 * n));
        }
        assert_eq!(s.time(&i.path), i.frame_rate.frame_to_time(14));
        // The Layer panel shows every picture, and is waited for.
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        let mut frames = Vec::new();
        for n in 0..60 {
            let now = start + Duration::from_millis(16 * n);
            s.tick(now);
            let time = s.time(&i.path);
            s.drew_layer(&i.path, time, n % 5 != 0);
            s.frame_presented(now);
            frames.push(i.frame_rate.time_to_frame(time));
        }
        frames.dedup();
        assert!(frames.windows(2).all(|f| f[1] == f[0] + 1), "{frames:?}");
        assert!(frames.len() > 20, "{frames:?}");
    }

    #[test]
    fn playback_starts_in_work_area() {
        let mut s = Session::default();
        let mut i = info();
        i.work_area = TimeRange::new(Time::from_seconds(1.0), Time::from_seconds(2.0));
        s.preview.profiles[0].range = PreviewRange::WorkArea;
        s.play(&i);
        assert!(s.is_playing());
        assert_eq!(s.time(&i.path), Time::from_seconds(1.0));
        let seek = i.frame_rate.frame_to_time(42);
        s.set_time(&i, seek);
        assert_eq!(s.playback.as_ref().unwrap().frame, 42);
        s.set_time(&i, Time::ZERO);
        assert!(!s.is_playing());
    }

    #[test]
    fn skip_zero_accepts_every_120_hz_presentation() {
        let mut i = info();
        i.frame_rate = FrameRate::FPS_120;
        let mut s = Session::default();
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        for frame in 0..120 {
            let now =
                start + Duration::from_secs_f64(frame as f64 / 120.) + Duration::from_micros(1);
            s.tick(now);
            let time = i.frame_rate.frame_to_time(frame);
            assert_eq!(s.time(&i.path), time);
            s.drew_preview(time);
            s.frame_presented(now);
        }
        assert_eq!(s.playback_stats.next_source, 120);
        assert_eq!(s.playback_stats.dropped, 0);
    }

    #[test]
    fn fifo_at_the_preview_rate_needs_no_second_timer() {
        let mut i = info();
        i.frame_rate = FrameRate::FPS_120;
        let mut s = Session::default();
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        assert!(s.ordered_preview());
        s.set_preview_refresh(Some(120_000));
        for frame in 0..120 {
            let time = i.frame_rate.frame_to_time(frame);
            assert_eq!(s.time(&i.path), time);
            let now = start + Duration::from_secs_f64(frame as f64 / 120.);
            s.drew_preview(time);
            s.frame_presented(now);
            s.tick(now + Duration::from_millis(7));
        }
        assert_eq!(s.playback_stats.dropped, 0);
        s.set_preview_refresh(Some(144_000));
        assert!(!s.playback.as_ref().unwrap().display_clock);
    }

    #[test]
    fn presentation_counts_distinct_frames_across_lateness_loops_and_seeks() {
        let mut i = info();
        i.frame_rate = FrameRate::FPS_59_94;
        let time = |f| i.frame_rate.frame_to_time(f);
        i.work_area = TimeRange::new(Time::ZERO, time(3));
        let mut s = Session {
            ..Default::default()
        };
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        let next = s.playback_deadline().unwrap();
        s.tick(next - Duration::from_nanos(1));
        assert_eq!(s.time(&i.path), time(0));
        // A late producer holds even the first frame, across many deadlines.
        let mut now = start + Duration::from_millis(500);
        s.tick(now);
        assert_eq!(s.time(&i.path), time(0));
        // A viewer that waits draws again when it has the picture.
        s.playback.as_mut().unwrap().unseen = 0;
        assert!(s.playback_deadline().is_none());
        for (ordinal, frame) in [0, 1, 2, 0, 1, 2].into_iter().enumerate() {
            assert_eq!(s.time(&i.path), time(frame));
            s.drew_preview(time(frame));
            s.frame_presented(now);
            assert_eq!(s.playback_stats.next_source, ordinal as u64 + 1);
            // Shown again: not another picture.
            s.drew_preview(time(frame));
            s.frame_presented(now + Duration::from_millis(1));
            assert_eq!(s.playback_stats.next_source, ordinal as u64 + 1);
            assert!(s.playback_deadline().is_some());
            now += Duration::from_millis(75);
            s.tick(now);
            s.tick(now + Duration::from_millis(70));
        }
        assert_eq!(s.playback_stats.dropped, 0);
        assert!(s.playback_stats.fps < 59.94);
        s.set_time(&i, time(1));
        s.preview.profiles[0].repeat = false;
        now = s.playback.as_ref().unwrap().started + Duration::from_secs(1);
        for frame in [1, 2] {
            assert_eq!(s.time(&i.path), time(frame));
            s.drew_preview(time(frame));
            s.frame_presented(now);
            now += Duration::from_secs(1);
            s.tick(now);
        }
        assert!(!s.is_playing());
        assert_eq!(s.time(&i.path), time(2));
        assert_eq!(s.playback_stats.dropped, 0);
    }

    /// Plays 3 s of wall time of a comp at `fps` on a display that presents
    /// every `present`, with a new picture ready every `draw`; the frames
    /// shown and the preview's statistics.
    fn played(
        fps: FrameRate,
        present: f64,
        draw: f64,
        refresh: Option<u32>,
    ) -> (Vec<i64>, u64, bool) {
        let mut i = info();
        i.frame_rate = fps;
        i.duration = Time::from_seconds(60.0);
        i.work_area = TimeRange::new(Time::ZERO, i.duration);
        let mut s = Session::default();
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        let (mut wall, mut done, mut shown) = (0.0, 0.0, vec![0]);
        while wall < 3.0 {
            let now = start + Duration::from_secs_f64(wall) + Duration::from_micros(1);
            s.set_preview_refresh(refresh);
            s.tick(now);
            // The picture asked for, once the last one is done.
            let asked = fps.time_to_frame(s.time(&i.path));
            if wall >= done && shown.last() != Some(&asked) {
                shown.push(asked);
                done = wall + draw;
            }
            s.drew_preview(fps.frame_to_time(*shown.last().unwrap()));
            s.frame_presented(now);
            wall += present;
        }
        let stats = &s.playback_stats;
        (shown, stats.dropped, stats.slow)
    }

    const RATES: [FrameRate; 8] = [
        FrameRate::FPS_23_976,
        FrameRate::FPS_24,
        FrameRate::FPS_25,
        FrameRate::FPS_29_97,
        FrameRate::FPS_30,
        FrameRate::FPS_59_94,
        FrameRate::FPS_60,
        FrameRate::FPS_120,
    ];

    /// A refresh missed now and then (a frame of the interface that took
    /// longer) does not slow the preview down when the display is faster.
    #[test]
    fn a_missed_refresh_is_made_up_for() {
        let fps = FrameRate::new(240, 1);
        let mut i = info();
        i.frame_rate = fps;
        i.duration = Time::from_seconds(60.0);
        i.work_area = TimeRange::new(Time::ZERO, i.duration);
        let mut s = Session::default();
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        let mut shown = Vec::new();
        for refresh in 0..144 * 3 {
            // One in twelve is missed.
            if refresh % 12 == 5 {
                continue;
            }
            let now = start + Duration::from_secs_f64(f64::from(refresh) / 144.0 + 1e-6);
            s.set_preview_refresh(Some(144_000));
            s.tick(now);
            let frame = fps.time_to_frame(s.time(&i.path));
            if shown.last() != Some(&frame) {
                shown.push(frame);
            }
            s.drew_preview(fps.frame_to_time(frame));
            s.frame_presented(now);
        }
        // Every other frame, all of them, and three seconds in three.
        assert!(shown.windows(2).all(|w| w[1] == w[0] + 2), "{shown:?}");
        assert!(*shown.last().unwrap() >= 720 - 10, "{shown:?}");
        assert_eq!(s.playback_stats.dropped, 0);
    }

    /// User feedback 6: a comp of 120 fps played in slow motion on a display
    /// of 60 Hz, which shows every other frame: each was waited for.
    #[test]
    fn a_second_of_the_comp_takes_a_second_at_any_frame_rate() {
        for fps in RATES {
            for hz in [60.0, 144.0] {
                for refresh in [None, Some((hz * 1000.0) as u32)] {
                    let (shown, dropped, slow) = played(fps, 1.0 / hz, 0.0, refresh);
                    let at = *shown.last().unwrap() as f64 / fps.as_f64();
                    let slack = 1.0 / hz + 2.0 / fps.as_f64();
                    let what = format!("{fps:?} at {hz} Hz ({refresh:?})");
                    assert!((at - 3.0).abs() <= slack, "{what}: {at} s in 3 s");
                    // What the display cannot show is no drop, and not slow.
                    assert_eq!((dropped, slow), (0, false), "{what}");
                    // The same step every time: the viewer has those ready.
                    let step = shown[1] - shown[0];
                    let even = shown.windows(2).all(|w| w[1] - w[0] == step);
                    assert!(even || refresh.is_none(), "{what}: {shown:?}");
                }
            }
        }
        // One refresh, one picture when they match.
        for (fps, refresh) in [
            (FrameRate::FPS_60, 60_000),
            (FrameRate::FPS_120, 120_000),
            (FrameRate::FPS_24, 24_000),
        ] {
            let (shown, dropped, _) = played(fps, 1.0 / fps.as_f64(), 0.0, Some(refresh));
            assert!(shown.windows(2).all(|w| w[1] == w[0] + 1), "{fps:?}");
            assert_eq!(dropped, 0, "{fps:?}");
        }
    }

    /// Pictures that take longer than playing them: the preview is slower,
    /// and none is left out but those the display could not have shown.
    #[test]
    fn a_picture_that_is_not_ready_is_waited_for() {
        for fps in RATES {
            for draw in [0.05, 0.4] {
                let (shown, dropped, slow) = played(fps, 1.0 / 60.0, draw, Some(60_000));
                let over = if fps == FrameRate::FPS_120 { 2 } else { 1 };
                let what = format!("{fps:?}, {draw} s a picture: {shown:?}");
                assert!(shown.windows(2).all(|w| w[1] - w[0] <= over), "{what}");
                assert_eq!(dropped, 0, "{what}");
                // As many as could be drawn.
                let most = (3.0 / draw).min(3.0 * fps.as_f64());
                assert!(shown.len() as f64 >= most * 0.7, "{what}");
                assert!(slow || draw < 1.0 / fps.as_f64() * 1.3, "{what}");
            }
        }
    }

    /// The comp's viewer is not on screen: nothing would ever be drawn, and
    /// the preview goes on without it.
    #[test]
    fn a_preview_nobody_draws_follows_the_clock() {
        let i = info();
        let mut s = Session::default();
        s.play(&i);
        let start = s.playback.as_ref().unwrap().started;
        for n in 1..=60 {
            s.tick(start + Duration::from_millis(n * 16));
        }
        let at = s.time(&i.path).as_seconds();
        // It takes a few frames of the interface to tell.
        assert!((at - 0.96).abs() < 0.25, "{at}");
    }

    /// Waits for a device open started by `retry_audio` (no device in CI).
    /// Waits until the audio worker is done. Opening the device can take
    /// seconds while other tests open and close theirs (each dropped session
    /// closes its output), so the wait is for the condition; the bound only
    /// reports a worker that never ends.
    fn settle(shared: &SharedSession) {
        let start = Instant::now();
        while shared.lock().opening_audio {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(120),
                "the audio worker never finished"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// A session's fields as text, by name.
    fn fields(session: &Session) -> std::collections::BTreeMap<String, String> {
        let mut fields = std::collections::BTreeMap::new();
        let mut name = String::new();
        for line in format!("{session:#?}").lines() {
            // (Those of the session itself are indented once.)
            let own = line
                .strip_prefix("    ")
                .filter(|l| !l.starts_with([' ', '}', ']', ')']));
            let new = own.and_then(|l| l.split_once(": "));
            if let Some((field, value)) = new {
                name = field.to_owned();
                fields.insert(name.clone(), value.to_owned());
            } else if let Some(value) = fields.get_mut(&name) {
                value.push_str(line);
            }
        }
        fields
    }

    /// Everything that is set once, when the application starts or by the user for
    /// themselves, is there in the next project; nothing else is.
    #[test]
    fn another_project_keeps_what_is_not_the_last_ones() {
        struct Copied;
        impl crate::artwork::Source for Copied {
            fn sequence(&self) -> Option<u64> {
                Some(7)
            }
            fn glance(&self) -> (Option<u64>, bool) {
                (Some(7), true)
            }
            fn native(&self) -> Option<Vec<u8>> {
                None
            }
            fn pdf(&self) -> Option<Vec<u8>> {
                None
            }
            fn text(&self) -> Option<String> {
                None
            }
        }
        let comp = PrimPath::new("/comps/a").unwrap();
        let tree = bae_model::PrimTree {
            name: "a".into(),
            spec: Default::default(),
            children: vec![],
        };
        let shared = SharedSession::default();
        let blank = fields(&shared.lock());
        {
            let mut s = shared.lock();
            // The sound.
            s.output_config.latency_ms = 50;
            s.output_devices = Arc::new(bae_media::playback::OutputDevices {
                default_name: "Speakers".into(),
                ..Default::default()
            });
            (s.refreshing_devices, s.opening_audio) = (true, true);
            s.audio_mapping = (true, true);
            s.master_db = -12.0;
            s.retry_audio_after = Some(Instant::now());
            (s.mute_slow_preview, s.no_sound_said) = (true, true);
            // The user's.
            s.preview.favor_active_camera = false;
            s.mini_flow_options.left_to_right ^= true;
            s.last_effect = Some("ADBE Fill".into());
            s.view_options.rulers = true;
            s.view_shortcuts.0.swap(0, 2);
            s.layer_controls.handles = false;
            s.panel_background.custom = [1, 2, 3];
            s.remembered_interpretation = Some(serde_json::json!({"fps": 24}));
            let text = bae_model::TextDocument::new("", "Arial", 40.0);
            s.text_defaults = Some(text.clone());
            s.straight_quotes = true;
            // Copied.
            s.clipboard = Some(KeyClipboard {
                props: vec![],
                values: true,
            });
            s.content_clipboard = vec![bae_motion::CopiedContent {
                path: comp.clone(),
                tree: tree.clone(),
            }];
            s.expression_clipboard = vec![crate::expr::CopiedExpression {
                rel: String::new(),
                attr: "transform:opacity".into(),
                source: "time".into(),
            }];
            s.text_format_clipboard = Some((text.style, text.paragraph));
            s.artwork.source = Some(Arc::new(Copied));
            s.artwork.copied_here();
            // Counted.
            (s.project, s.purge, s.snapshot_purge) = (3, 4, 5);
            s.solid_reload = Some((6, comp.clone()));
            // The project's.
            s.open_comp(&comp);
            s.selected_layers = vec![comp.clone()];
            s.item_clipboard = vec![bae_motion::items::CopiedItem {
                path: comp.clone(),
                tree: tree.clone(),
            }];
            s.timeline_front = true;
            s.layer_clipboard = vec![bae_motion::CopiedLayer {
                path: comp.clone(),
                tree,
                parent: None,
            }];
            s.auto_key = true;
            s.fixed_resolution = true;
        }
        let before = fields(&shared.lock());
        shared.replace_project();
        let after = fields(&shared.lock());
        assert!(shared.lock().artwork.source.is_some());

        let stays = [
            "output_config",
            "output_devices",
            "refreshing_devices",
            "opening_audio",
            "audio_mapping",
            "master_db",
            "retry_audio_after",
            "no_sound_said",
            "mute_slow_preview",
            "preview",
            "mini_flow_options",
            "last_effect",
            "view_options",
            "view_shortcuts",
            "layer_controls",
            "panel_background",
            "remembered_interpretation",
            "text_defaults",
            "straight_quotes",
            "clipboard",
            "content_clipboard",
            "expression_clipboard",
            "text_format_clipboard",
            "artwork",
            "purge",
            "snapshot_purge",
            "solid_reload",
        ];
        assert_eq!(before.len(), blank.len());
        for (name, was) in &before {
            let now = &after[name];
            if name == "project" {
                assert_eq!((was.as_str(), now.as_str()), ("3,", "4,"));
            } else if stays.contains(&name.as_str()) {
                assert_ne!(was, &blank[name], "{name} was not set by this test");
                assert_eq!(now, was, "{name} is lost with another project");
            } else {
                assert_eq!(now, &blank[name], "{name} is the last project's");
            }
        }
    }

    /// Output simulation belongs to what a project is made for, and with nothing of
    /// BAE's own to paste, Paste takes what another program copied before.
    #[test]
    fn another_project_shows_its_own_output_and_pastes_what_there_is() {
        let shared = SharedSession::default();
        {
            let mut s = shared.lock();
            s.view_options.grid = true;
            s.view_options.simulate_output = crate::display_color::SimulateOutput::Rec709;
            s.layer_clipboard = vec![];
        }
        shared.replace_project();
        let s = shared.lock();
        assert!(s.view_options.grid);
        assert_eq!(s.view_options.simulate_output, Default::default());
    }

    #[test]
    fn a_replaced_project_keeps_the_audio_device_and_play_opens_a_missing_one() {
        let shared = SharedSession::default();
        // Nothing opened yet and no failure recorded: Play opens the device.
        shared.retry_audio();
        settle(&shared);
        let opened = shared.lock().output.is_some();
        assert!(
            opened || shared.lock().retry_audio_after.is_some(),
            "an open was attempted"
        );
        shared.lock().open_comp(&PrimPath::new("/c").unwrap());
        shared.replace_project();
        let s = shared.lock();
        assert!(s.open_comps.is_empty());
        assert_eq!(s.output.is_some(), opened);
    }
}

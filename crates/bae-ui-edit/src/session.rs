//! What the panels of the workspace share and no project has: which sequences are open,
//! where the playhead is, what is selected, the tool.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use bae_anim::AttrOverride;
use bae_app::Resources;
use bae_edit::query::{TrackInfo, TrackKind};
use bae_edit::{Edge, Timeline, Trim, nearest_frame, query};
use bae_model::{FrameRate, PrimPath, PrimType, Stage, Time, TimeRange};
use bae_ui_panels::values::Scrub;

use crate::habits::{Habits, PREMIERE};
use crate::monitor::{self, Compare, Pair, Show};
use crate::play::Transport;
use crate::prefs::Prefs;
use crate::subclips::Asked;
use crate::templates::Awaited;
use crate::timeline::speeds::Speeds;

/// The session, as a resource of the app.
#[derive(Clone, Debug, Default)]
pub struct SharedEdit(Arc<Mutex<EditSession>>);

impl SharedEdit {
    /// The two of a window: the program's knows the source's.
    pub(crate) fn both() -> (Self, Self) {
        let (program, source) = (SharedEdit::default(), SharedEdit::default());
        source.lock().deck = Deck::Source;
        program.lock().source = Some(source.clone());
        (program, source)
    }

    pub fn lock(&self) -> MutexGuard<'_, EditSession> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn downgrade(&self) -> WeakEdit {
        WeakEdit(Arc::downgrade(&self.0))
    }
}

/// A session that is kept elsewhere.
pub(crate) struct WeakEdit(Weak<Mutex<EditSession>>);

impl WeakEdit {
    pub fn upgrade(&self) -> Option<SharedEdit> {
        self.0.upgrade().map(SharedEdit)
    }
}

/// What the pointer does in the timeline and in the program monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    // Covers in part: `pr:tool/selection`: not tried beside Premiere by hand yet
    Selection,
    // Covers in part: `pr:tool/track-select-forward`: not tried beside Premiere by hand yet
    TrackForward,
    // Covers in part: `pr:tool/track-select-backward`: not tried beside Premiere by hand yet
    TrackBackward,
    // Covers in part: `pr:tool/ripple-edit`: not tried beside Premiere by hand yet
    Ripple,
    // Covers in part: `pr:tool/rolling-edit`: not tried beside Premiere by hand yet
    Roll,
    // Covers in part: `pr:tool/rate-stretch`: not tried beside Premiere by hand yet
    Stretch,
    // Covers in part: `pr:tool/razor`: not tried beside Premiere by hand yet
    Razor,
    // Covers in part: `pr:tool/slip`: not tried beside Premiere by hand yet
    Slip,
    // Covers in part: `pr:tool/slide`: not tried beside Premiere by hand yet
    Slide,
    // Covers in part: `pr:tool/pen`: on the lines of the timeline only; no curves, no masks
    Pen,
    // Covers in part: `pr:tool/hand`: not tried beside Premiere by hand yet
    Hand,
    // Covers in part: `pr:tool/zoom`: not tried beside Premiere by hand yet
    Zoom,
    // Covers in part: `pr:tool/type`, `pr:tool/vertical-type`: at a point only, no boxes for paragraphs
    Type,
    VerticalType,
    // Covers in part: `pr:tool/rectangle`, `pr:tool/ellipse`, `pr:tool/polygon`: not tried beside Premiere by hand yet
    Rectangle,
    Ellipse,
    Polygon,
    // Covers in part: `pr:tool/ellipse-mask`, `pr:tool/rectangle-mask`, `pr:tool/pen-mask`: on films, not on graphics; not tried beside Premiere by hand yet
    EllipseMask,
    RectangleMask,
    PenMask,
}

impl Tool {
    pub const ALL: [Tool; 20] = [
        Tool::Selection,
        Tool::TrackForward,
        Tool::TrackBackward,
        Tool::Ripple,
        Tool::Roll,
        Tool::Stretch,
        Tool::Razor,
        Tool::Slip,
        Tool::Slide,
        Tool::Pen,
        Tool::Hand,
        Tool::Zoom,
        Tool::Type,
        Tool::VerticalType,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Polygon,
        Tool::EllipseMask,
        Tool::RectangleMask,
        Tool::PenMask,
    ];

    /// What `edit.tool` calls it.
    pub fn id(self) -> &'static str {
        match self {
            Tool::Selection => "selection",
            Tool::TrackForward => "track_select_forward",
            Tool::TrackBackward => "track_select_backward",
            Tool::Ripple => "ripple",
            Tool::Roll => "roll",
            Tool::Stretch => "stretch",
            Tool::Razor => "razor",
            Tool::Slip => "slip",
            Tool::Slide => "slide",
            Tool::Pen => "pen",
            Tool::Hand => "hand",
            Tool::Zoom => "zoom",
            Tool::Type => "type",
            Tool::VerticalType => "vertical_type",
            Tool::Rectangle => "rectangle",
            Tool::Ellipse => "ellipse",
            Tool::Polygon => "polygon",
            Tool::EllipseMask => "ellipse_mask",
            Tool::RectangleMask => "rectangle_mask",
            Tool::PenMask => "pen_mask",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }
}

/// How a sequence is looked at.
#[derive(Clone, Debug)]
pub struct View {
    pub playhead: Time,
    /// The time at the left edge.
    pub from: Time,
    /// Points a second.
    pub scale: f64,
    /// Points the pictures' and the sounds' tracks are scrolled away from the middle.
    pub down: [f32; 2],
    /// How much of the height the pictures have.
    pub split: f32,
    /// How much larger the tracks of each half are, and those that are of another height.
    pub zoom: [f32; 2],
    pub high: HashMap<PrimPath, f32>,
    /// Targets that were none at first, and the other way round.
    pub(crate) turned: HashSet<PrimPath>,
    /// Where the picture and the sound of a source go.
    pub patch: [Patch; 2],
    /// What it was before all of it was asked for: that is gone back to.
    pub before_fit: Option<(f64, Time)>,
    /// It was not drawn yet: all of it is to be seen at first.
    pub fresh: bool,
    /// How many points of time fit in the panel.
    pub wide: f32,
    /// Where the playhead was when it was drawn last.
    pub drawn: Time,
}

impl Default for View {
    fn default() -> Self {
        View {
            playhead: Time::ZERO,
            from: Time::ZERO,
            scale: 40.0,
            down: [0.0; 2],
            split: 0.5,
            zoom: [1.0; 2],
            high: HashMap::new(),
            turned: HashSet::new(),
            patch: Default::default(),
            before_fit: None,
            fresh: true,
            wide: 800.0,
            drawn: Time::ZERO,
        }
    }
}

/// Source Patching: the track one part of a source goes to, the first where none is named.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Patch {
    pub track: Option<PrimPath>,
    /// It is left out.
    pub off: bool,
}

fn at_first(track: &TrackInfo) -> bool {
    track.kind != TrackKind::Video || track.number == 1
}

impl View {
    /// Track Targeting: what goes by tracks is done on these. At first V1 and every sound.
    pub fn targeted(&self, track: &TrackInfo) -> bool {
        at_first(track) != self.turned.contains(&track.path)
    }

    pub fn turn(&mut self, track: &PrimPath) {
        if !self.turned.remove(track) {
            self.turned.insert(track.clone());
        }
    }

    /// The track a source's picture, or its sound, goes to if it does.
    pub fn patched(&self, t: &Timeline, sound: bool) -> Option<usize> {
        let own = self.patch[usize::from(sound)].track.as_ref();
        let kind = match sound {
            true => TrackKind::Audio,
            false => TrackKind::Video,
        };
        let find = |is: &dyn Fn(&TrackInfo) -> bool| t.tracks.iter().position(|t| is(&t.info));
        find(&|t| t.kind == kind && Some(&t.path) == own).or_else(|| find(&|t| t.kind == kind))
    }
}

/// Ends of clips, and what trimming them does.
#[derive(Clone, Debug, PartialEq)]
pub struct Points {
    pub ends: Vec<(PrimPath, Edge)>,
    pub how: Trim,
}

/// What of a clip is drawn in the timeline (Timeline Display Settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shows {
    pub clip_markers: bool,
    pub video_names: bool,
    pub audio_names: bool,
    pub waves: bool,
    /// A picture at the beginning of a clip.
    pub pictures: bool,
    /// The line of its opacity and of its level, with their keyframes.
    pub video_keys: bool,
    pub audio_keys: bool,
    /// Cuts through which the same goes on.
    pub through: bool,
}

impl Default for Shows {
    fn default() -> Self {
        Shows {
            clip_markers: true,
            video_names: true,
            audio_names: false,
            waves: true,
            pictures: true,
            video_keys: true,
            audio_keys: true,
            through: false,
        }
    }
}

/// The markers of the sequences and sources that were asked for, as of a version of the project.
#[derive(Debug, Default)]
pub struct Markers(RefCell<(u64, MarkersOf)>);

type MarkersOf = HashMap<PrimPath, Arc<[query::Marker]>>;

impl Markers {
    pub fn of(&self, stage: &Stage, item: &PrimPath) -> Arc<[query::Marker]> {
        let mut own = self.0.borrow_mut();
        if own.0 != stage.revision() {
            *own = (stage.revision(), HashMap::new());
        }
        if let Some(known) = own.1.get(item) {
            return known.clone();
        }
        let new: Arc<[_]> = query::markers(stage, item).into();
        own.1.insert(item.clone(), new.clone());
        new
    }
}

/// What a session is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deck {
    /// The sequences: the timeline and the program monitor.
    #[default]
    Program,
    /// Whatever can be a clip, looked at by itself: the source monitor. Its in and out points
    /// are this person's alone.
    Source,
}

/// An in and an out point.
pub type Marks = (Option<Time>, Option<Time>);

#[derive(Debug)]
pub struct EditSession {
    pub deck: Deck,
    /// What the source monitor shows, for the program's session.
    pub source: Option<SharedEdit>,
    own_marks: HashMap<PrimPath, Marks>,
    /// What things are called and how they are done.
    pub habits: &'static Habits,
    pub open: Vec<PrimPath>,
    pub active: Option<PrimPath>,
    /// Clips of the sequence in front.
    pub selected: HashSet<PrimPath>,
    /// The clip that has a frame around it in the program monitor, and the layers that are
    /// selected of a graphic: what is shown is of the last one.
    pub(crate) handled: Option<PrimPath>,
    /// The effect the next mask that is drawn is for; none: it masks the clip.
    pub(crate) mask_for: Option<PrimPath>,
    /// A template that was asked for: it is put into the sequence when it comes.
    pub(crate) template: Option<Awaited>,
    /// The masks a clip had before another one was asked for: that is selected when it comes.
    masks: Option<(PrimPath, Vec<PrimPath>)>,
    pub(crate) layers: Vec<PrimPath>,
    /// The caption track that was chosen in the Text panel, and the caption that is to be written
    /// there.
    pub(crate) captions: Option<PrimPath>,
    pub(crate) says: Option<PrimPath>,
    /// Markers that are selected, and all there are.
    pub marked: HashSet<PrimPath>,
    pub markers: Markers,
    /// Items that are selected in the Project panel.
    pub items: Vec<PrimPath>,
    /// An item the Project panel is to bring into view.
    pub(crate) reveal: Option<PrimPath>,
    /// All cameras of a multi-camera clip are seen beside the picture; and those that are chosen
    /// while it plays cut it.
    pub(crate) cameras: bool,
    /// Another picture beside the one at the playhead.
    pub(crate) compare: Option<Compare>,
    /// How the monitor shows its picture.
    pub(crate) show: Show,
    /// The picture that is on the screen, with a number that is another for each.
    pub(crate) seen: Option<(bae_gpu::wgpu::Texture, u64)>,
    pub(crate) records: bool,
    /// What was looked for in the project last (Find).
    pub(crate) asked: serde_json::Value,
    /// Edit points that are selected, instead of clips.
    pub points: Option<Points>,
    /// A gap that is selected, while nothing else is ([`EditSession::gap`]): its track, and a
    /// time in it.
    gap: Option<(PrimPath, Time)>,
    /// A transition that is selected, while nothing else is ([`EditSession::fade`]).
    fade: Option<PrimPath>,
    /// Effects that are selected in Effect Controls.
    pub(crate) effects: Vec<PrimPath>,
    /// How a mask goes along with what is inside it.
    pub(crate) mask_moves: bae_media::follow::Moves,
    /// A value that is dragged there, and is not in the project yet.
    pub(crate) scrub: Option<Scrub>,
    /// A line on a clip that is bent in the timeline, as it is then; and since when it is written.
    pub(crate) bent: Option<AttrOverride>,
    pub(crate) bent_sent: Option<(u64, Instant)>,
    /// The two pictures the program monitor shows while something is dragged.
    pub(crate) pair: Option<Pair>,
    /// The selected cut is trimmed in the monitor: where it was when that began; and whether the
    /// playhead goes along with it as soon as it is somewhere else.
    pub(crate) trims: Option<Time>,
    pub(crate) follows_cut: bool,
    /// The keyframe on such a line that is selected: its clip, attribute and time there.
    pub(crate) key: Option<(PrimPath, &'static str, Time)>,
    /// The lines that say how fast clips go.
    pub(crate) speeds: Speeds,
    /// Clips that were cut or copied.
    pub(crate) copied: Vec<bae_edit::Copied>,
    /// Keyframes or effects that were, after those.
    pub(crate) took: Option<crate::took::Took>,
    /// The clips there were before others were pasted, from when to when: those are selected.
    pasted: Option<(HashSet<PrimPath>, Time, Time)>,
    /// The clips there were before some went to other tracks: they stay selected.
    moved: Option<HashSet<PrimPath>>,
    /// The sequences there were before the user asked for a new one: that is shown.
    pub(crate) before: Option<HashSet<PrimPath>>,
    /// The comps there were before clips were asked to be one; and that, once it is there: it is
    /// opened where comps are made.
    comps: Option<HashSet<PrimPath>>,
    pub(crate) made: Option<PrimPath>,
    /// How the source goes into the sequence once the user has said how it fits (Fit Clip).
    pub(crate) fits: Option<&'static str>,
    /// What a subclip is made of, or the one that is edited, until its window is open.
    pub(crate) part: Option<Asked>,
    /// The page of Modify Clip that is to open, and the footage it is about.
    pub(crate) modifies: Option<(f64, Vec<PrimPath>)>,
    pub tool: Tool,
    /// Dragged things stick to edges (Snap in Timeline).
    pub snap: bool,
    /// A clip brings what it is linked with (Linked Selection).
    pub linked: bool,
    /// Where something ripples the markers of the sequence go along (Ripple Sequence Markers).
    pub markers_along: bool,
    /// What is under the playhead is selected (Selection Follows Playhead); and where that was
    /// looked at last.
    pub follows: bool,
    followed: Option<(PrimPath, Time)>,
    pub shows: Shows,
    /// The default transition of pictures and that of sounds, and how long one is.
    pub(crate) fades: [String; 2],
    pub(crate) prefs: Prefs,
    /// The page of Preferences that is to open.
    pub(crate) page_of_prefs: Option<f64>,
    /// Playing begins again at the end (Loop Playback).
    pub repeat: bool,
    /// Which of the shuttle's keys were down when a panel was drawn last.
    pub(crate) held: [bool; 3],
    /// It plays slowly until this one of them, or that in the middle, is let go.
    creeps: Option<usize>,
    pub(crate) transport: Transport,
    views: HashMap<PrimPath, View>,
    timelines: HashMap<PrimPath, Arc<Timeline>>,
    /// The version of the project all of this is of.
    synced: Option<u64>,
}

impl Default for EditSession {
    fn default() -> Self {
        EditSession {
            deck: Deck::Program,
            source: None,
            own_marks: HashMap::new(),
            habits: &PREMIERE,
            open: Vec::new(),
            active: None,
            selected: HashSet::new(),
            handled: None,
            mask_for: None,
            template: None,
            masks: None,
            layers: Vec::new(),
            captions: None,
            says: None,
            marked: HashSet::new(),
            markers: Markers::default(),
            items: Vec::new(),
            reveal: None,
            cameras: false,
            compare: None,
            show: Show::default(),
            seen: None,
            records: true,
            asked: serde_json::Value::Null,
            points: None,
            gap: None,
            fade: None,
            effects: Vec::new(),
            mask_moves: bae_media::follow::Moves::default(),
            scrub: None,
            bent: None,
            pair: None,
            trims: None,
            follows_cut: false,
            bent_sent: None,
            key: None,
            speeds: Speeds::default(),
            copied: Vec::new(),
            took: None,
            pasted: None,
            moved: None,
            before: None,
            comps: None,
            made: None,
            fits: None,
            part: None,
            modifies: None,
            tool: Tool::default(),
            snap: true,
            linked: true,
            markers_along: true,
            follows: false,
            followed: None,
            shows: Shows::default(),
            fades: PREMIERE.fades.map(str::to_owned),
            prefs: Prefs::default(),
            page_of_prefs: None,
            repeat: false,
            held: [false; 3],
            creeps: None,
            transport: Transport::default(),
            views: HashMap::new(),
            timelines: HashMap::new(),
            synced: None,
        }
    }
}

impl EditSession {
    /// As the project is now: what is gone is not open and not selected any more. A
    /// project that has a sequence shows one. Nothing is done where nothing changed.
    pub fn sync(&mut self, stage: &Stage) {
        if self.fade().is_none() {
            // (It does not come back once the other selection is gone.)
            self.fade = None;
        }
        let read = |p: &PrimPath| self.timelines.contains_key(p);
        if self.synced == Some(stage.revision()) && self.active.as_ref().is_none_or(read) {
            return;
        }
        self.synced = Some(stage.revision());
        if let Some(before) = self.before.take() {
            let all = stage.prims_of(&PrimType::SEQUENCE);
            if let Some(new) = all.iter().find(|p| !before.contains(*p)) {
                self.show(new);
            }
        }
        if let Some((folder, before)) = self.masks.take() {
            let new = stage.children(&folder).into_iter().rev();
            if let Some(new) = { new }.find(|m| !before.contains(m)) {
                self.effects = vec![new];
            }
        }
        if let Some(before) = self.comps.take() {
            let all = stage.prims_of(&PrimType::COMP);
            self.made = all.iter().find(|p| !before.contains(*p)).cloned();
        }
        let deck = self.deck;
        let is = |p: &PrimPath| match deck {
            Deck::Program => query::is_sequence(stage, p),
            Deck::Source => query::source(stage, p).is_some(),
        };
        self.open.retain(is);
        self.views.retain(|p, _| is(p));
        self.items.retain(|p| stage.has_prim(p));
        self.timelines.retain(|p, _| is(p));
        if self.active.as_ref().is_some_and(|p| !is(p)) {
            self.active = self.open.last().cloned();
        }
        if self.active.is_none()
            && deck == Deck::Program
            && let Some(first) = stage.prims_of(&PrimType::SEQUENCE).first()
        {
            self.show(first);
        }
        if let Some(active) = self.active.clone() {
            let there = self.timelines.get_mut(&active);
            if !there.is_some_and(|t| Arc::make_mut(t).refresh(stage)) {
                self.timelines.remove(&active);
                if let Some(new) = Timeline::read(stage, &active) {
                    self.timelines.insert(active.clone(), Arc::new(new));
                }
            }
            if let Some(t) = self.timelines.get(&active) {
                if let Some((before, from, to)) = self.pasted.take() {
                    let new = t.clips().map(|(_, c)| c);
                    let new = new.filter(|c| c.place.start() >= from && c.place.end() <= to);
                    let new = new.map(|c| c.path.clone()).filter(|c| !before.contains(c));
                    let new: HashSet<_> = new.collect();
                    if !new.is_empty() {
                        self.selected = new;
                    }
                }
                // (What the clips became is selected: it can be opened again at once.)
                if let Some(comp) = &self.made {
                    let own = t.clips().filter(|(_, c)| c.source.as_ref() == Some(comp));
                    let own: HashSet<_> = own.map(|(_, c)| c.path.clone()).collect();
                    if !own.is_empty() {
                        self.selected = own;
                    }
                }
                // (On another track a clip has the same name and another path.)
                if let Some(before) = self.moved.take() {
                    let gone = self.selected.iter().filter(|c| t.clip(c).is_none());
                    let there = |gone: &PrimPath| {
                        let mut new = t.clips().filter(|(_, c)| !before.contains(&c.path));
                        let own = new.find(|(_, c)| c.path.name() == gone.name());
                        own.map(|(_, c)| c.path.clone())
                    };
                    let there: Vec<_> = gone.filter_map(there).collect();
                    self.selected.extend(there);
                }
                // (What is locked is not selected any more: PR-TIMELINE-130.)
                let free = |(track, _): (usize, &query::Clip)| !t.tracks[track].info.locked;
                self.selected.retain(|c| t.clip(c).is_some_and(free));
                self.marked.retain(|m| stage.prim(m).is_some());
                let there = |p: &Points| p.ends.iter().all(|(c, _)| t.clip(c).is_some());
                self.points = self.points.take().filter(there);
                self.trims = self.trims.filter(|_| self.points.is_some());
                if std::mem::take(&mut self.follows_cut) {
                    let points = self.points.as_ref();
                    let cut = points.and_then(|p| crate::monitor::cut_of(t, p));
                    if let (Some(cut), Some(view)) = (cut, self.views.get_mut(&active)) {
                        view.playhead = cut;
                    }
                }
                self.fade = self.fade.take().filter(|p| stage.prim(p).is_some());
                self.key = self.key.take().filter(|(clip, attr, at)| {
                    let view = stage.prim(clip);
                    let spec = view.as_ref().and_then(|v| v.attr(attr));
                    spec.is_some_and(|s| s.keyframes.contains_key(at))
                });
            }
        }
    }

    /// Clips are going to other tracks: they stay selected.
    pub(crate) fn moves(&mut self) {
        let all = self.timeline().into_iter().flat_map(|t| t.clips());
        self.moved = Some(all.map(|(_, c)| c.path.clone()).collect());
    }

    /// Clips are being pasted there: they are what is selected afterwards.
    pub(crate) fn pasted(&mut self, from: Time, to: Time) {
        let all = self.timeline().into_iter().flat_map(|t| t.clips());
        let all = all.map(|(_, c)| c.path.clone()).collect();
        self.pasted = Some((all, from, to));
    }

    /// A new sequence is asked for: it is shown when it is there.
    pub(crate) fn awaits(&mut self, stage: &Stage) {
        self.before = Some(
            stage
                .prims_of(&PrimType::SEQUENCE)
                .iter()
                .cloned()
                .collect(),
        );
    }

    /// Clips are asked to be a comp: that is opened when it is there.
    pub(crate) fn awaits_comp(&mut self, stage: &Stage) {
        let all = stage.prims_of(&PrimType::COMP);
        self.comps = Some(all.iter().cloned().collect());
    }

    /// Brings a sequence to the front.
    pub fn show(&mut self, sequence: &PrimPath) {
        if !self.open.contains(sequence) {
            self.open.push(sequence.clone());
        }
        if self.active.as_ref() != Some(sequence) {
            self.transport.stop();
            self.active = Some(sequence.clone());
            self.pick_fade(None);
            self.synced = None;
        }
    }

    pub fn close(&mut self, sequence: &PrimPath) {
        self.open.retain(|p| p != sequence);
        if self.active.as_ref() == Some(sequence) {
            self.transport.stop();
            self.active = self.open.last().cloned();
            self.pick_fade(None);
            self.synced = None;
        }
    }

    /// The sequence in front, laid out.
    pub fn timeline(&self) -> Option<&Arc<Timeline>> {
        self.timelines.get(self.active.as_ref()?)
    }

    /// What is selected, always in the same order.
    pub fn chosen(&self) -> Vec<PrimPath> {
        let mut all: Vec<_> = self.selected.iter().cloned().collect();
        all.sort_unstable();
        all
    }

    pub fn view(&mut self) -> Option<&mut View> {
        let active = self.active.clone()?;
        Some(self.views.entry(active).or_default())
    }

    /// How many points a second is wide.
    pub(crate) fn scale(&self) -> f64 {
        let view = self.active.as_ref().and_then(|p| self.views.get(p));
        view.map_or(0.0, |v| v.scale)
    }

    pub fn playhead(&self) -> Time {
        let view = self.active.as_ref().and_then(|p| self.views.get(p));
        view.map_or(Time::ZERO, |v| v.playhead)
    }

    pub(crate) fn view_of(&self, sequence: &PrimPath) -> Option<&View> {
        self.views.get(sequence)
    }

    pub(crate) fn playhead_of(&self, sequence: &PrimPath) -> Time {
        self.views.get(sequence).map_or(Time::ZERO, |v| v.playhead)
    }

    /// Nothing plays any more, in the source monitor neither.
    pub(crate) fn rest(&mut self) {
        self.stop();
        if let Some(source) = &self.source {
            source.lock().stop();
        }
    }

    /// Another project is open: what was of the old one is gone. The tool and the switches
    /// stay.
    pub(crate) fn forget(&mut self) {
        self.stop();
        self.open.clear();
        self.active = None;
        self.selected.clear();
        self.handled = None;
        self.layers.clear();
        self.items.clear();
        self.marked.clear();
        self.markers = Markers::default();
        self.points = None;
        self.own_marks.clear();
        self.views.clear();
        self.timelines.clear();
        self.synced = None;
        if let Some(source) = &self.source {
            source.lock().forget();
        }
    }

    /// How fast it plays, backwards below nothing. `None`: it does not.
    pub fn plays(&self) -> Option<f64> {
        self.transport.speed()
    }

    pub fn stop(&mut self) {
        self.creeps = None;
        self.transport.stop();
    }

    /// One frame on, or back, and slowly further while the keys are held.
    pub(crate) fn creep(&mut self, on: bool) {
        let way = if on { 1 } else { -1 };
        self.step(way);
        self.play(self.habits.creep * way as f64);
        self.creeps = Some(if on { 2 } else { 0 });
    }

    /// Plays from the playhead to the end of the sequence, from its end on all of it again.
    pub fn play(&mut self, speed: f64) {
        let Some(end) = self.timeline().map(|t| t.duration()) else {
            return;
        };
        let now = self.playhead();
        let from = match speed > 0.0 {
            true if now >= end && self.prefs.on("at_end") => Time::ZERO,
            false if now <= Time::ZERO => end,
            _ => now,
        };
        let range = TimeRange::new(Time::ZERO, end);
        self.creeps = None;
        self.transport.play(from, range, speed, self.repeat);
        self.put_playhead(from);
    }

    /// A mask of `clip` is asked for: it is selected once it is there.
    pub(crate) fn awaits_mask(&mut self, stage: &Stage, clip: &PrimPath) {
        if let Ok(folder) = clip.child("masks") {
            self.masks = Some((folder.clone(), stage.children(&folder)));
        }
    }

    /// How long a transition is that nobody said a length for.
    pub(crate) fn fade_long(&self, sound: bool) -> Time {
        let rate = self.timeline().map(|t| t.sequence.frame_rate);
        self.prefs.fade(sound, rate.unwrap_or(FrameRate::FPS_25))
    }

    /// All of a range, and then it stops at its end.
    pub(crate) fn play_range(&mut self, range: TimeRange) {
        self.creeps = None;
        self.transport.play(range.start, range, 1.0, false);
        self.put_playhead(range.start);
    }

    /// From one marked end to the other (Play In to Out).
    pub fn play_marked(&mut self) {
        if let Some(range) = self.marked() {
            self.transport.play(range.start, range, 1.0, self.repeat);
            self.put_playhead(range.start);
        }
    }

    /// Between the in and the out point; all of it where neither is.
    pub fn marked(&self) -> Option<TimeRange> {
        let t = self.timeline()?;
        let (from, to) = self.marks();
        let from = from.unwrap_or(Time::ZERO);
        let to = to.unwrap_or_else(|| t.duration());
        Some(TimeRange::new(from, to.max(from)))
    }

    /// The in and the out point there are.
    pub fn marks(&self) -> Marks {
        match (self.deck, &self.active) {
            (Deck::Source, Some(item)) if let Some(own) = self.own_marks.get(item) => *own,
            // (Of a part of footage: where that is.)
            _ => self
                .timeline()
                .map_or((None, None), |t| (t.sequence.mark_in, t.sequence.mark_out)),
        }
    }

    /// Those an item was given in the source monitor.
    pub fn marks_of(&self, item: &PrimPath) -> Marks {
        self.own_marks.get(item).copied().unwrap_or_default()
    }

    /// Gives the item in the source monitor others.
    pub fn mark(&mut self, marks: Marks) {
        if let Some(item) = &self.active {
            self.own_marks.insert(item.clone(), marks);
        }
    }

    /// While it plays: the playhead is where the sound is. Every panel that shows it says so
    /// first.
    pub(crate) fn tick(&mut self, stage: &Stage, resources: &Resources, ctx: &egui::Context) {
        let there = |s: &Scrub| crate::controls::arrived(s, stage.revision());
        self.scrub = self.scrub.take().filter(|s| !there(s));
        let sent = |(at, when): (u64, Instant)| {
            at != stage.revision() || when.elapsed() > Duration::from_secs(1)
        };
        if self.bent_sent.is_some_and(sent) {
            (self.bent, self.bent_sent) = (None, None);
        }
        self.speeds.sync(sent);
        self.sync(stage);
        self.prefs.follow(resources);
        self.held = ctx.input(|i| self.habits.shuttle_keys.map(|key| i.key_down(key)));
        if self
            .creeps
            .is_some_and(|key| !(self.held[1] && self.held[key]))
        {
            self.stop();
        }
        let Some(active) = self.active.clone() else {
            self.transport.stop();
            return;
        };
        self.transport.listen(stage, &active, resources);
        let Some(rate) = self.timeline().map(|t| t.sequence.frame_rate) else {
            return;
        };
        let Some(speed) = self.transport.speed() else {
            return;
        };
        match self.transport.now(self.playhead()) {
            Some(now) => {
                // Backwards a frame lasts until the one before it is reached.
                let begun = rate.time_to_frame(now);
                let back = speed < 0.0 && rate.frame_to_time(begun) < now;
                let frame = begun + i64::from(back);
                self.put_playhead(rate.frame_to_time(frame));
                let next = match speed > 0.0 {
                    true => rate.frame_to_time(frame + 1) - now,
                    false => now - rate.frame_to_time(frame - 1),
                };
                let wait = next.as_seconds().max(0.0) / speed.abs();
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            }
            None => {
                let end = self.timeline().map_or(Time::ZERO, |t| t.duration());
                let end = if speed > 0.0 { end } else { Time::ZERO };
                self.put_playhead(end);
            }
        }
    }

    fn put_playhead(&mut self, at: Time) {
        if let Some(view) = self.view() {
            view.playhead = at;
        }
    }

    /// To the frame nearest to `t`, not before the beginning. It stops there.
    pub fn go_to(&mut self, t: Time) {
        let Some(rate) = self.timeline().map(|t| t.sequence.frame_rate) else {
            return;
        };
        self.transport.stop();
        if let Some(view) = self.view() {
            view.playhead = nearest_frame(rate, t.max(Time::ZERO));
        }
    }

    /// The playhead to `t`, also of what is not laid out yet.
    pub(crate) fn look_at(&mut self, t: Time) {
        self.transport.stop();
        self.put_playhead(t.max(Time::ZERO));
    }

    pub fn step(&mut self, frames: i64) {
        if let Some(rate) = self.timeline().map(|t| t.sequence.frame_rate) {
            self.go_to(self.playhead() + Time(rate.frame_duration().0 * frames));
        }
    }

    /// The cut nearest to the playhead behind it, or before it.
    /// `every`: on any track, not only on those that are targeted.
    pub fn next_edit(&self, back: bool, every: bool) -> Option<Time> {
        let now = self.playhead();
        let clips = self.aimed(every)?;
        let ends = clips.flat_map(|(_, c)| [c.place.start(), c.place.end()]);
        match back {
            true => ends.filter(|t| *t < now).max(),
            false => ends.filter(|t| *t > now).min(),
        }
    }

    /// The clips on the targeted tracks; `every`, or where none is targeted: on all of them
    /// (PR-TIMELINE-110 to 112).
    pub fn aimed(&self, every: bool) -> Option<impl Iterator<Item = (usize, &query::Clip)>> {
        let t = self.timeline()?;
        let view = self.views.get(self.active.as_ref()?);
        let own = move |t: &TrackInfo| view.map_or_else(|| at_first(t), |v| v.targeted(t));
        let every = every || !t.tracks.iter().any(|t| own(&t.info));
        let on = move |track: &TrackInfo| every || own(track);
        Some(t.clips().filter(move |(i, _)| on(&t.tracks[*i].info)))
    }

    /// How a switch stands, by the action that turns it.
    pub(crate) fn switched(&self, action: &str) -> Option<bool> {
        Some(match action {
            "edit.snap" => self.snap,
            "edit.linked" => self.linked,
            "edit.markers_along" => self.markers_along,
            "edit.loop" => self.repeat,
            "edit.follow" => self.follows,
            "edit.multicam_view" => self.cameras,
            "edit.multicam_record" => self.records,
            _ => return None,
        })
    }

    /// The same for what a line of a menu or a button does, with its parameters: what turns to
    /// one of several is on while that is the one.
    pub(crate) fn is_on(&self, action: &str, params: &serde_json::Value) -> Option<bool> {
        let what = params["what"].as_str();
        match (action, what) {
            (monitor::COMPARE, None) => Some(self.compare.is_some()),
            ("monitor.channel", _) if self.cameras || self.compare.is_some() => Some(false),
            _ => {
                let own = self.show.is(action, monitor::to(params));
                own.or_else(|| self.switched(action))
            }
        }
    }

    /// `params` of something that ripples: whether the markers go along.
    pub(crate) fn along(&self, mut params: serde_json::Value) -> serde_json::Value {
        if !self.markers_along {
            params["markers"] = serde_json::Value::Bool(false);
        }
        params
    }

    /// The tracks that are targeted.
    pub fn targets(&self) -> Vec<PrimPath> {
        let view = self.active.as_ref().and_then(|p| self.views.get(p));
        let on = |t: &&TrackInfo| view.map_or_else(|| at_first(t), |v| v.targeted(t));
        let all = self.timeline().into_iter().flat_map(|t| t.tracks.iter());
        all.map(|t| &t.info)
            .filter(on)
            .map(|t| t.path.clone())
            .collect()
    }

    /// The tracks the picture and the sound of a source go to.
    pub fn patched(&self) -> [Option<PrimPath>; 2] {
        let (Some(t), Some(active)) = (self.timeline(), &self.active) else {
            return [None, None];
        };
        let view = self.views.get(active).cloned().unwrap_or_default();
        [false, true].map(|sound| {
            let track = view.patched(t, sound)?;
            let on = !view.patch[usize::from(sound)].off;
            on.then(|| t.tracks[track].info.path.clone())
        })
    }

    /// What is dragged and not written yet, for the pictures.
    pub(crate) fn held_back(&self, stage: &Stage) -> Vec<bae_anim::AttrOverride> {
        let held = self.scrub.as_ref().map(|s| s.overrides(stage));
        let mut held = held.unwrap_or_default();
        held.extend(self.bent.clone());
        held
    }

    /// The transition that is selected.
    pub fn fade(&self) -> Option<&PrimPath> {
        let alone = self.selected.is_empty() && self.points.is_none();
        self.fade.as_ref().filter(|_| alone)
    }

    /// The gap that is selected: its track, and from when to when it is.
    pub fn gap(&self) -> Option<(usize, TimeRange)> {
        let alone = self.selected.is_empty() && self.points.is_none() && self.fade.is_none();
        let (path, at) = self.gap.as_ref().filter(|_| alone)?;
        let t = self.timeline()?;
        let track = t.tracks.iter().position(|t| t.info.path == *path)?;
        Some((track, t.gap_at(track, *at)?))
    }

    /// Selects the gap of a track at a time, and nothing else.
    pub(crate) fn pick_gap(&mut self, track: PrimPath, at: Time) {
        self.pick_fade(None);
        self.gap = Some((track, at));
    }

    /// Selects a transition, or none, and nothing else.
    pub(crate) fn pick_fade(&mut self, transition: Option<PrimPath>) {
        self.gap = None;
        self.key = None;
        self.speeds.point = None;
        self.selected.clear();
        self.points = None;
        self.fade = transition;
    }

    /// The clips that can be selected: those on locked tracks cannot.
    pub fn free(&self) -> impl Iterator<Item = (usize, &query::Clip)> {
        self.timeline().into_iter().flat_map(|t| {
            let free = |(track, _): &(usize, &query::Clip)| !t.tracks[*track].info.locked;
            t.clips().filter(free)
        })
    }

    /// A clip with its group and what they are linked with, as far as that can be selected.
    /// `alone`: without the group, and the other way round with the links.
    pub fn with_all(&self, clip: &PrimPath, alone: bool) -> Vec<PrimPath> {
        let Some(t) = self.timeline() else {
            return Vec::new();
        };
        let group = match alone {
            true => t.clip(clip).into_iter().collect(),
            false => t.grouped(clip),
        };
        let links = self.linked != alone;
        let all = group.into_iter().flat_map(|own| match links {
            true => t.linked(&own.1.path),
            false => vec![own],
        });
        let all = all.filter(|(track, _)| !t.tracks[*track].info.locked);
        all.map(|(_, c)| c.path.clone()).collect()
    }

    /// Selection Follows Playhead: once the playhead is somewhere else, what is under it is
    /// selected; where there is nothing the selection stays. (While it plays it waits: that was not
    /// measured. PR-TIMELINE-252 to 264.)
    pub(crate) fn follow(&mut self) {
        if !self.follows {
            self.followed = None;
            return;
        }
        let Some(sequence) = self.active.clone().filter(|_| self.plays().is_none()) else {
            return;
        };
        let now = Some((sequence, self.playhead()));
        if self.followed == now {
            return;
        }
        self.followed = now;
        let at = self.playhead();
        let here = self.aimed(false).into_iter().flatten();
        let here = here.filter(|(_, c)| c.place.contains(at));
        let here: Vec<_> = here.map(|(_, c)| c.path.clone()).collect();
        let all: HashSet<_> = here.iter().flat_map(|c| self.with_all(c, false)).collect();
        if !all.is_empty() {
            self.pick_fade(None);
            (self.key, self.points, self.selected) = (None, None, all);
            self.speeds.point = None;
        }
    }

    /// Selects a clip with what goes along with it, or takes it out again (`more`: the
    /// others stay). `alone`: only itself, whatever it is linked with.
    pub fn select(&mut self, clip: &PrimPath, more: bool, alone: bool) {
        let group = self.with_all(clip, alone);
        self.key = None;
        self.speeds.point = None;
        self.points = None;
        let on = self.selected.contains(clip);
        match (more, on) {
            (true, true) => self.selected.retain(|c| !group.contains(c)),
            (true, false) => self.selected.extend(group),
            (false, _) => self.selected = group.into_iter().collect(),
        }
    }
}

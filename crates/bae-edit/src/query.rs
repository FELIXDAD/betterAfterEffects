//! What the composed stage says of sequences, tracks, clips and their sources.
//! Nothing here writes.

use std::collections::BTreeSet;
use std::sync::Arc;

use bae_model::schema::attr_def;
use bae_model::{FrameRate, PrimPath, PrimType, PrimView, Stage, Time, Value};

use crate::place::Place;
use crate::ramp::Course;

/// The children of a sequence that are its markers.
pub const MARKERS: &str = "markers";
/// The children of a sequence that are its text and shapes: comps.
pub const GRAPHICS: &str = "graphics";
/// The children of a clip that are its transitions.
pub const TRANSITION_IN: &str = "transition_in";
pub const TRANSITION_OUT: &str = "transition_out";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackKind {
    Video,
    Audio,
    Caption,
    Submix,
    Master,
}

impl TrackKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TrackKind::Video => "video",
            TrackKind::Audio => "audio",
            TrackKind::Caption => "caption",
            TrackKind::Submix => "submix",
            TrackKind::Master => "master",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        use TrackKind::*;
        [Video, Audio, Caption, Submix, Master]
            .into_iter()
            .find(|k| k.as_str() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SequenceInfo {
    pub path: PrimPath,
    pub name: String,
    pub frame_rate: FrameRate,
    pub size: [u32; 2],
    pub pixel_aspect: f64,
    pub start_timecode: Time,
    pub mark_in: Option<Time>,
    pub mark_out: Option<Time>,
    pub work_in: Option<Time>,
    pub work_out: Option<Time>,
    pub audio_sample_rate: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub path: PrimPath,
    pub kind: TrackKind,
    /// Among those of its kind, from 1: V1, A2.
    pub number: usize,
    /// Empty: what its place says.
    pub name: String,
    pub enabled: bool,
    pub muted: bool,
    pub solo: bool,
    pub locked: bool,
    pub sync_lock: bool,
}

/// A clip as it is on its track.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub path: PrimPath,
    /// Empty: its source's.
    pub name: String,
    pub source: Option<PrimPath>,
    pub place: Place,
    pub enabled: bool,
    pub link: Option<String>,
    pub group: Option<String>,
    /// 0: its source's ([`label`]).
    pub label: usize,
    /// Time Remapping is on: the source's time is not the clip's.
    pub remapped: bool,
    /// Which it is then.
    pub course: Option<Arc<Course>>,
    /// Its picture stands still.
    pub hold: Option<Hold>,
    /// The camera it shows of a multi-camera sequence, from 1.
    pub camera: Option<usize>,
    /// What a caption says; it has no source.
    pub caption: Option<Arc<str>>,
    pub transition_in: Option<Transition>,
    pub transition_out: Option<Transition>,
    /// Its place among the track's children: where two overlap the later one
    /// shows. The same on every computer that has the same edits.
    pub order: usize,
}

/// The one frame a clip shows all along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The first it has, wherever it is trimmed to.
    In,
    /// The last.
    Out,
    /// That of the source at a time.
    At(Time),
}

impl Clip {
    /// The time of the source that is held; `frame`: how long one of the sequence is.
    pub fn held(&self, frame: Time) -> Option<Time> {
        let place = &self.place;
        Some(match self.hold? {
            Hold::In => self.source_at(place.start()),
            Hold::Out => self.source_at(place.end() - frame),
            Hold::At(t) => t,
        })
    }

    /// The time of the source its picture is of at `t` in the sequence.
    pub fn shows(&self, t: Time, frame: Time) -> Time {
        self.held(frame).unwrap_or_else(|| self.source_at(t))
    }

    /// The same, whether it is held or not.
    pub fn source_at(&self, t: Time) -> Time {
        let own = self.place.clip_time(t);
        self.course.as_ref().map_or(own, |c| c.source_at(own))
    }

    /// One that was just put there.
    pub fn new(path: PrimPath, source: PrimPath, place: Place) -> Self {
        Clip {
            path,
            name: String::new(),
            source: Some(source),
            place,
            enabled: true,
            link: None,
            group: None,
            label: 0,
            remapped: false,
            course: None,
            hold: None,
            camera: None,
            caption: None,
            transition_in: None,
            transition_out: None,
            order: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub path: PrimPath,
    pub match_name: String,
    pub before: Time,
    pub after: Time,
    /// The clip on the other side of the cut is part of it.
    pub both: bool,
}

/// What a clip can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Footage,
    Comp,
    Sequence,
    Panel,
    /// A drawing of BAI, one of its artboards or of its layers.
    Drawing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub kind: SourceKind,
    /// `None`: as long as one likes (stills, solids, drawings).
    pub duration: Option<Time>,
    /// `None`: it has no frames of its own.
    pub frame_rate: Option<FrameRate>,
    pub picture: bool,
    pub sound: bool,
    /// Of a part of footage (a subclip): from where to where it is. Its times are those of all of
    /// the footage.
    pub part: Option<(Time, Time)>,
    /// Its clips show nothing beyond that.
    pub bound: bool,
}

impl Source {
    /// From where to where there is something to show. `None`: as long as one likes.
    pub fn reach(&self) -> Option<(Time, Time)> {
        let all = self.duration.map(|long| (Time::ZERO, long));
        self.part.filter(|_| self.bound).or(all)
    }
}

/// The label of a clip. A new one takes its source's along and keeps it (PR-PROJECT-124); one
/// that says nothing has what its source has now. 0: none.
pub fn label(stage: &Stage, clip: &Clip) -> usize {
    match (clip.label, &clip.source) {
        (0, Some(source)) => label_of(stage, source),
        (own, _) => own,
    }
}

/// The label of an item of the project. 0: none.
pub fn label_of(stage: &Stage, item: &PrimPath) -> usize {
    let view = stage.prim(item);
    let label = view.and_then(|v| v.static_value("label")?.as_f64());
    label.unwrap_or(0.0).max(0.0) as usize
}

/// `attr` of a prim, or what the schema says it is without a value.
fn of(view: &PrimView<'_>, attr: &str) -> Option<Value> {
    view.value(attr).cloned().or_else(|| {
        let def = attr_def(view.prim_type()?, attr)?;
        def.default.to_value()
    })
}

fn time(view: &PrimView<'_>, attr: &str) -> Option<Time> {
    of(view, attr)?.as_time()
}

fn flag(view: &PrimView<'_>, attr: &str) -> bool {
    of(view, attr).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn number(view: &PrimView<'_>, attr: &str) -> f64 {
    of(view, attr).and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn text(view: &PrimView<'_>, attr: &str) -> Option<String> {
    let v = of(view, attr)?;
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn rate(view: &PrimView<'_>) -> FrameRate {
    match of(view, "frame_rate") {
        Some(Value::FrameRate(r)) if r.num > 0 && r.den > 0 => r,
        _ => FrameRate::FPS_24,
    }
}

pub fn is_sequence(stage: &Stage, path: &PrimPath) -> bool {
    stage
        .prim(path)
        .is_some_and(|v| v.is_a(&PrimType::SEQUENCE))
}

/// The sequence a track, a clip or something of them belongs to.
pub fn sequence_of(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    std::iter::once(path.clone())
        .chain(path.ancestors())
        .find(|p| !p.is_root() && is_sequence(stage, p))
}

pub fn sequence(stage: &Stage, path: &PrimPath) -> Option<SequenceInfo> {
    let view = stage.prim(path)?;
    if !view.is_a(&PrimType::SEQUENCE) {
        return None;
    }
    let size = |attr| number(&view, attr).clamp(1.0, 30_000.0) as u32;
    let own = |attr| view.value(attr).and_then(Value::as_time);
    Some(SequenceInfo {
        path: path.clone(),
        name: text(&view, "name").unwrap_or_else(|| path.name().to_owned()),
        frame_rate: rate(&view),
        size: [size("width"), size("height")],
        pixel_aspect: number(&view, "pixel_aspect"),
        start_timecode: time(&view, "start_timecode").unwrap_or_default(),
        mark_in: own("mark_in"),
        mark_out: own("mark_out"),
        work_in: own("work_in"),
        work_out: own("work_out"),
        audio_sample_rate: number(&view, "audio_sample_rate") as u32,
    })
}

/// How large the picture of a source is, and how wide its pixels are. `None`: it has no size.
pub fn size(stage: &Stage, source: &PrimPath) -> Option<([u32; 2], f64)> {
    let view = stage.prim(&whole(stage, source))?;
    let [w, h] = ["width", "height"].map(|side| number(&view, side));
    let aspect = number(&view, "pixel_aspect");
    let there = w >= 1.0 && h >= 1.0;
    there.then_some((
        [w as u32, h as u32],
        if aspect > 0.0 { aspect } else { 1.0 },
    ))
}

/// By how much a picture is made larger so that all of it is in the sequence's frame, as large as
/// that goes; `cover`: so that nothing of the frame is left.
pub fn fits((size, aspect): ([u32; 2], f64), s: &SequenceInfo, cover: bool) -> f64 {
    let [wide, high] = size.map(|n| f64::from(n.max(1)));
    let across = f64::from(s.size[0]) * s.pixel_aspect / (wide * aspect);
    let down = f64::from(s.size[1]) / high;
    match cover {
        true => across.max(down),
        false => across.min(down),
    }
}

/// What `path`, no sequence itself, is like as one: as large and as long as it is, at its own
/// rate; a track for its picture and one for its sound, with a clip each that is itself.
pub(crate) fn item(
    stage: &Stage,
    path: &PrimPath,
) -> Option<(SequenceInfo, Vec<(TrackInfo, Clip)>)> {
    let source = source(stage, path)?;
    let own = stage.prim(path)?;
    let view = stage.prim(&whole(stage, path))?;
    let size = |attr, usual| match number(&view, attr) {
        n if n >= 1.0 => n.min(30_000.0) as u32,
        _ => usual,
    };
    let aspect = number(&view, "pixel_aspect");
    let frame_rate = source.frame_rate.unwrap_or(FrameRate::FPS_25);
    // (Pictures know the number of their first frame.)
    let first = view.value("timecode:start_frame").and_then(Value::as_f64);
    let long = source.duration.unwrap_or(crate::edits::STILL);
    let info = SequenceInfo {
        path: path.clone(),
        name: text(&own, "name").unwrap_or_else(|| path.name().to_owned()),
        frame_rate,
        size: [size("width", 1920), size("height", 1080)],
        pixel_aspect: if aspect > 0.0 { aspect } else { 1.0 },
        start_timecode: frame_rate.frame_to_time(first.unwrap_or(0.0) as i64),
        // (What it is a part of is there to be looked at, too.)
        mark_in: source.part.map(|p| p.0),
        mark_out: source.part.map(|p| p.1),
        work_in: None,
        work_out: None,
        audio_sample_rate: 48_000,
    };
    let there = [
        source.picture.then_some(TrackKind::Video),
        source.sound.then_some(TrackKind::Audio),
    ];
    let tracks = there.into_iter().flatten().map(|kind| {
        let track = TrackInfo {
            path: path.clone(),
            kind,
            number: 1,
            name: String::new(),
            enabled: true,
            muted: false,
            solo: false,
            locked: false,
            sync_lock: true,
        };
        let place = Place::new(Time::ZERO, Time::ZERO, long);
        (track, Clip::new(path.clone(), path.clone(), place))
    });
    Some((info, tracks.collect()))
}

/// The tracks of a sequence as its children come: video from below, then audio.
pub fn tracks(stage: &Stage, sequence: &PrimPath) -> Vec<TrackInfo> {
    let mut out: Vec<TrackInfo> = Vec::new();
    for path in stage.children(sequence) {
        let Some(view) = stage.prim(&path).filter(|v| v.is_a(&PrimType::TRACK)) else {
            continue;
        };
        let kind = text(&view, "track_kind").and_then(|k| TrackKind::parse(&k));
        let kind = kind.unwrap_or(TrackKind::Video);
        out.push(TrackInfo {
            kind,
            number: 1 + out.iter().filter(|t| t.kind == kind).count(),
            name: text(&view, "name").unwrap_or_default(),
            enabled: flag(&view, "enabled"),
            muted: flag(&view, "muted"),
            solo: flag(&view, "solo"),
            locked: flag(&view, "locked"),
            sync_lock: flag(&view, "sync_lock"),
            path,
        });
    }
    out
}

/// A clip by its path; `order`: its place among the track's children.
pub fn clip(stage: &Stage, path: &PrimPath, order: usize) -> Option<Clip> {
    let view = stage.prim(path)?;
    if !view.is_a(&PrimType::CLIP) {
        return None;
    }
    let at = |attr| time(&view, attr).unwrap_or_default();
    let speed = number(&view, "speed");
    let transition = |name: &str| {
        let path = path.child(name).ok()?;
        let view = stage.prim(&path)?;
        view.is_a(&PrimType::TRANSITION).then(|| Transition {
            match_name: text(&view, "match_name").unwrap_or_default(),
            before: time(&view, "before").unwrap_or_default().max(Time::ZERO),
            after: time(&view, "after").unwrap_or_default().max(Time::ZERO),
            both: text(&view, "sides").as_deref() != Some("own"),
            path,
        })
    };
    // (Most clips have no children at all.)
    let plain = stage.children(path).is_empty();
    Some(Clip {
        name: text(&view, "name").unwrap_or_default(),
        source: view.value("source").and_then(Value::as_prim_ref).cloned(),
        place: Place {
            anchor: at("anchor"),
            anchor_source: at("anchor_source"),
            head: at("head"),
            tail: at("tail"),
            speed: if speed > 0.0 { speed } else { 100.0 },
            reverse: flag(&view, "reverse"),
        },
        enabled: flag(&view, "enabled"),
        link: text(&view, "link"),
        group: text(&view, "group"),
        label: view
            .value("label")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as usize,
        remapped: flag(&view, "time:remap_enabled"),
        course: flag(&view, "time:remap_enabled")
            .then(|| Course::read(view.attr("time:remap")?).map(Arc::new))
            .flatten(),
        hold: match text(&view, "frame_hold").as_deref() {
            Some("in") => Some(Hold::In),
            Some("out") => Some(Hold::Out),
            Some("time") => Some(Hold::At(at("frame_hold:time"))),
            _ => None,
        },
        camera: flag(&view, crate::multicam::MULTICAM)
            .then(|| crate::multicam::camera(stage, path))
            .flatten(),
        caption: view
            .value("caption:text")
            .and_then(Value::as_str)
            .map(Arc::from),
        transition_in: (!plain).then(|| transition(TRANSITION_IN)).flatten(),
        transition_out: (!plain).then(|| transition(TRANSITION_OUT)).flatten(),
        order,
        path: path.clone(),
    })
}

/// The clips of a track by where they begin, those that begin together by
/// their order.
pub fn clips(stage: &Stage, track: &PrimPath) -> Vec<Clip> {
    let children = stage.children(track).into_iter().enumerate();
    let mut out: Vec<Clip> = children.filter_map(|(i, p)| clip(stage, &p, i)).collect();
    out.sort_by_key(|c| (c.place.start(), c.order));
    out
}

/// What `path` is as the source of a clip; `None`: it cannot be one.
pub fn source(stage: &Stage, path: &PrimPath) -> Option<Source> {
    let view = stage.prim(path)?;
    let long = |attr| time(&view, attr).filter(|d| *d > Time::ZERO);
    let is = |t: &PrimType| view.is_a(t);
    if is(&PrimType::COMP) {
        return Some(Source {
            kind: SourceKind::Comp,
            duration: long("duration"),
            frame_rate: Some(rate(&view)),
            picture: true,
            sound: true,
            part: None,
            bound: false,
        });
    }
    if is(&PrimType::SEQUENCE) {
        let clips = tracks(stage, path)
            .into_iter()
            .map(|t| (t.kind, clips(stage, &t.path)));
        let clips: Vec<_> = clips.filter(|(_, c)| !c.is_empty()).collect();
        let ends = clips
            .iter()
            .flat_map(|(_, c)| c.iter().map(|c| c.place.end()));
        let has = |kind| clips.iter().any(|(k, _)| *k == kind);
        return Some(Source {
            kind: SourceKind::Sequence,
            duration: Some(ends.max().unwrap_or_default()),
            frame_rate: Some(rate(&view)),
            picture: has(TrackKind::Video),
            sound: has(TrackKind::Audio),
            part: None,
            bound: false,
        });
    }
    // What lasts as long as it is asked to, without a sound.
    // (By their types: `bae-draw` is above what evaluates a sequence.)
    let drawn = [PrimType::DRAWING, PrimType::ARTBOARD, PrimType::ART_LAYER];
    let still = match is(&PrimType::PANEL) {
        true => Some(SourceKind::Panel),
        false => drawn.iter().any(is).then_some(SourceKind::Drawing),
    };
    if let Some(kind) = still {
        return Some(Source {
            kind,
            duration: None,
            frame_rate: None,
            picture: true,
            sound: false,
            part: None,
            bound: false,
        });
    }
    if !is(&PrimType::ASSET) {
        return None;
    }
    let whole = whole(stage, path);
    if whole != *path {
        let all = source(stage, &whole)?;
        let end = all.duration.unwrap_or(Time::MAX);
        let within =
            |attr: &str, usual: Time| time(&view, attr).unwrap_or(usual).clamp(Time::ZERO, end);
        let part = (within("subclip:in", Time::ZERO), within("subclip:out", end));
        let part = (part.0 < part.1 && part.1 < Time::MAX).then_some(part);
        return Some(Source {
            part,
            bound: part.is_some() && flag(&view, "subclip:restrict"),
            ..all
        });
    }
    // A still has no length, and then no frames either.
    let duration = long("duration");
    Some(Source {
        kind: SourceKind::Footage,
        duration,
        frame_rate: duration.map(|_| rate(&view)),
        picture: flag(&view, "has_video"),
        sound: flag(&view, "has_audio"),
        part: None,
        bound: false,
    })
}

/// A marker: of a sequence in its time, of a source in the source's.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub path: PrimPath,
    pub time: Time,
    /// Nothing: a moment.
    pub duration: Time,
    pub name: String,
    pub comment: String,
    /// The number of its colour.
    pub label: usize,
}

/// What `item` is a part of (a subclip); itself, if it is none.
pub fn whole(stage: &Stage, item: &PrimPath) -> PrimPath {
    let is_part = |p: &PrimPath| {
        let view = stage.prim(p);
        view.is_some_and(|v| v.value("kind").and_then(Value::as_str) == Some("subclip"))
    };
    if !is_part(item) {
        return item.clone();
    }
    let view = stage.prim(item);
    let whole = view.and_then(|v| v.value("subclip:of")?.as_prim_ref().cloned());
    // (A part of a part, or of itself, is none.)
    let whole = whole.filter(|w| !is_part(w));
    whole.unwrap_or_else(|| item.clone())
}

/// Whose markers `item` shows: a part of footage has those of all of it.
pub fn marked(stage: &Stage, item: &PrimPath) -> PrimPath {
    whole(stage, item)
}

/// The markers of a sequence or of a source, in the order of their times.
pub fn markers(stage: &Stage, item: &PrimPath) -> Vec<Marker> {
    let Ok(folder) = marked(stage, item).child(MARKERS) else {
        return Vec::new();
    };
    let marker = |path: PrimPath| {
        let view = stage.prim(&path)?;
        if !view.is_a(&PrimType::MARKER) {
            return None;
        }
        Some(Marker {
            time: time(&view, "time").unwrap_or_default(),
            duration: time(&view, "duration").unwrap_or_default(),
            name: text(&view, "name").unwrap_or_default(),
            comment: text(&view, "comment").unwrap_or_default(),
            label: number(&view, "label").max(0.0) as usize,
            path,
        })
    };
    let mut all: Vec<_> = stage
        .children(&folder)
        .into_iter()
        .filter_map(marker)
        .collect();
    all.sort_by(|a, b| (a.time, &a.path).cmp(&(b.time, &b.path)));
    all
}

/// Whether `source` shows `sequence`, through comps and other sequences too.
pub fn shows(stage: &Stage, source: &PrimPath, sequence: &PrimPath) -> bool {
    let mut seen = BTreeSet::new();
    let mut open = vec![source.clone()];
    while let Some(at) = open.pop() {
        if at == *sequence {
            return true;
        }
        if !seen.insert(at.clone()) {
            continue;
        }
        let Some(view) = stage.prim(&at) else {
            continue;
        };
        let holds = if view.is_a(&PrimType::SEQUENCE) {
            let tracks = tracks(stage, &at).into_iter();
            tracks.flat_map(|t| stage.children(&t.path)).collect()
        } else if view.is_a(&PrimType::COMP) {
            at.child("layers")
                .map(|l| stage.children(&l))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let sources = holds.iter().filter_map(|p| {
            let value = stage.prim(p)?.value("source")?;
            value.as_prim_ref().cloned()
        });
        open.extend(sources);
    }
    false
}

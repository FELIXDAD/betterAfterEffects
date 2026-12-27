//! The commands: what the edit workspace, scripts and agents run. Each is one
//! undo step. What they do is worked out in [`crate::Draft`] first.

use std::collections::BTreeSet;

use bae_app::{AppBuilder, AppModule};
use bae_model::{
    Command, CommandError, CommandRegistry, DynCommand, FrameRate, ModelError, PrimPath, PrimType,
    Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::attributes::{ClearAttributes, PasteAttributes};
use crate::draft::{Draft, Edge, Refused, refuse};
use crate::edits::{Fit, Guest, Move, Put, Retime, STILL, Trim, Way, part_of, three_points};
use crate::groups::{GroupClips, regroup};
use crate::paste::PasteClips;
use crate::place::nearest_frame;
use crate::query::{self, TrackKind};
use crate::timeline::Timeline;
use crate::transitions::{AddTransition, RemoveTransitions, SetTransition};
use crate::write::{clear, create, delete, move_to, set};

pub fn register_commands(r: &mut CommandRegistry) -> Result<(), CommandError> {
    // Covers in part: `pr:PR-PRJ-022`: no presets, no dialog
    r.register(CreateSequence)?;
    // Covers in part: `pr:PR-PRJ-024`: not in the folder the clip is in
    r.register(SequenceFrom)?;
    // Covers in part: `pr:PR-MON-007`: not dragged in the timeline
    r.register(MarkSequence)?;
    // Covers in part: `pr:PR-TL-002`: no dialog, empty tracks are not found and removed together
    r.register(AddTracks)?;
    r.register(RemoveTracks)?;
    // Covers in part: `pr:PR-TL-003`: the command only, no track headers yet
    // Covers in part: `pr:PR-TL-013`: the command only
    r.register(SetTrack)?;
    // Covers in part: `pr:PR-TL-008`, `pr:PR-TL-009`: the command only; what becomes of transitions on the way is not measured
    // Covers in part: `pr:PR-TL-015`: one picture and one sound track, no more channels
    r.register(PlaceClip)?;
    // Covers in part: `pr:PR-TL-028`: the command only, no dragging and no keys
    // Covers in part: `pr:PR-TL-029`: moves and makes room, does not swap
    r.register(MoveClips)?;
    // Covers in part: `pr:PR-TL-018`, `pr:PR-TL-019`, `pr:PR-TL-020`: the command only, no tool yet
    r.register(TrimClips)?;
    // Covers in part: `pr:PR-TL-023`: the command only, no tool yet
    r.register(SlipClips)?;
    // Covers in part: `pr:PR-TL-024`: the command only, no tool yet
    r.register(SlideClip)?;
    // Covers in part: `pr:PR-TL-038`: the command only; no pitch, no frame interpolation
    r.register(SetSpeed)?;
    // Covers in part: `pr:PR-TL-036`: the command only, no dialog for the name
    r.register(NestClips)?;
    // Covers in part: `pr:PR-TL-026`: the command only, no tool yet
    r.register(Razor)?;
    // Covers in part: `pr:menu/clip.video-options.add-frame-hold`, `pr:menu/clip.video-options.insert-frame-hold-segment`: PR-TIMELINE-276 to 282; which clip it is where none is selected was not measured
    r.register(HoldFrame)?;
    // Covers in part: `pr:PR-TL-011`, `pr:PR-TL-016`: the command only
    r.register(DeleteClips)?;
    r.register(CloseGap)?;
    // Covers in part: `pr:PR-TL-027`: how one is drawn was not measured
    r.register(JoinClips)?;
    // Covers in part: `pr:PR-MON-012`: not compared with Premiere yet
    r.register(RemoveRange)?;
    // Covers in part: `pr:PR-TL-034`: the command only, no Linked Selection switch
    r.register(LinkClips)?;
    // Covers in part: `pr:menu/clip.group`, `pr:menu/clip.ungroup`: a group in a group is not one of its own
    r.register(GroupClips)?;
    r.register(ResolveOverlaps)?;
    r.register(PasteClips)?;
    // Covers in part: `pr:PR-TL-033`: no masks, no Vector Motion, no types of sounds
    r.register(ClearAttributes)?;
    r.register(PasteAttributes)?;
    // Covers in part: `pr:PR-FX-016`, `pr:PR-FX-019`: the command only, nobody is asked
    r.register(AddTransition)?;
    // Covers in part: `pr:PR-FX-018`, `pr:PR-FX-020`: the command only
    r.register(SetTransition)?;
    r.register(RemoveTransitions)?;
    Ok(())
}

/// The commands for a program: in its `Registry<dyn DynCommand>`.
#[derive(Debug, Default)]
pub struct EditModule;

impl AppModule for EditModule {
    fn name(&self) -> &str {
        "bae-edit"
    }

    fn build(&self, app: &mut AppBuilder) {
        let mut own = CommandRegistry::new();
        register_commands(&mut own).expect("each has its own ID");
        let owner = app.current_owner();
        app.registry::<dyn DynCommand>().batch(|tx| {
            for info in own.infos() {
                let command = own.get(&info.id).expect("it is in the list").clone();
                let known = tx.register_arc(owner.clone(), info.id.clone(), command);
                debug_assert!(known.is_ok(), "{}", info.id);
            }
        });
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Serialize)]
pub struct Edited {
    /// The clips it made or moved, where they are now.
    pub clips: Vec<PrimPath>,
    /// How far it went, in flicks: maybe less than asked for, on whole frames.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<Time>,
}

/// Works an edit of the sequence that `of` is in out, and writes it.
pub(crate) fn edit<T>(
    tx: &mut Transaction<'_>,
    of: &PrimPath,
    f: impl FnOnce(&mut Draft<'_>) -> Result<T, Refused>,
) -> Result<T, CommandError> {
    let stage = tx.stage();
    let timeline = sequence_with(stage, of)?;
    let mut draft = Draft::new(stage, &timeline);
    let out = f(&mut draft)?;
    let plan = draft.plan();
    plan.write(tx)?;
    Ok(out)
}

/// The sequence `of` is in, laid out.
pub(crate) fn sequence_with(stage: &Stage, of: &PrimPath) -> Result<Timeline, CommandError> {
    let sequence = query::sequence_of(stage, of);
    let timeline = sequence.and_then(|s| Timeline::read(stage, &s));
    timeline.ok_or_else(|| CommandError::Failed(format!("{of} is not in a sequence")))
}

fn first(clips: &[PrimPath]) -> Result<&PrimPath, CommandError> {
    clips
        .first()
        .ok_or_else(|| CommandError::Failed("no clip".into()))
}

pub(crate) fn child(parent: &PrimPath, name: &str) -> Result<PrimPath, CommandError> {
    Ok(parent.child(name).map_err(ModelError::from)?)
}

/// `base`, `base_2` …, the first no sublayer has under `parent`.
pub(crate) fn free_name(tx: &Transaction<'_>, parent: &PrimPath, base: &str) -> String {
    let stage = tx.stage();
    let mut base: String = base
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if let Some(tag) = stage.name_tag() {
        base = format!("{base}_{tag}");
    }
    let free = |name: &str| {
        parent
            .child(name)
            .is_ok_and(|p| !stage.has_prim(&p) && !stage.sublayers().any(|s| s.has_spec(&p)))
    };
    let more = (2..).map(|n| format!("{base}_{n}"));
    std::iter::once(base.clone())
        .chain(more)
        .find(|n| free(n))
        .expect("there is no end of them")
}

// ---- sequences and tracks ----

pub struct CreateSequence;

#[derive(Deserialize, JsonSchema)]
pub struct SequenceParams {
    pub name: String,
    /// The folder it goes into; `/sequences` when left out.
    pub parent: Option<PrimPath>,
    #[serde(default = "width")]
    pub width: u32,
    #[serde(default = "height")]
    pub height: u32,
    /// Such as {"num": 25, "den": 1} or {"num": 30000, "den": 1001}.
    #[serde(default = "rate")]
    pub frame_rate: FrameRate,
    #[serde(default = "three")]
    pub video_tracks: u32,
    #[serde(default = "three")]
    pub audio_tracks: u32,
}

fn width() -> u32 {
    1920
}

fn height() -> u32 {
    1080
}

fn rate() -> FrameRate {
    FrameRate::FPS_25
}

fn three() -> u32 {
    3
}

#[derive(Debug, Serialize)]
pub struct NewSequence {
    pub sequence: PrimPath,
    pub video_tracks: Vec<PrimPath>,
    pub audio_tracks: Vec<PrimPath>,
}

impl Command for CreateSequence {
    type Params = SequenceParams;
    type Output = NewSequence;
    const ID: &'static str = "sequence.create";
    const TITLE: &'static str = "New Sequence";
    const DESCRIPTION: &'static str =
        "Create an edit sequence with empty video tracks (V1 lowest) and audio tracks.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: SequenceParams,
    ) -> Result<NewSequence, CommandError> {
        if p.frame_rate.num == 0 || p.frame_rate.den == 0 {
            return Err(CommandError::Failed("the frame rate is 0".into()));
        }
        if !(1..=30_000).contains(&p.width) || !(1..=30_000).contains(&p.height) {
            return Err(CommandError::Failed(
                "the frame is empty or too large".into(),
            ));
        }
        let parent = match p.parent {
            Some(parent) => parent,
            None => {
                let folder = child(&PrimPath::root(), "sequences")?;
                if !tx.stage().has_prim(&folder) {
                    create(tx, &folder, PrimType::FOLDER, None)?;
                }
                folder
            }
        };
        let sequence = child(&parent, &free_name(tx, &parent, &p.name))?;
        create(tx, &sequence, PrimType::SEQUENCE, None)?;
        set(tx, &sequence, "name", Value::String(p.name))?;
        set(tx, &sequence, "width", Value::Int(p.width.into()))?;
        set(tx, &sequence, "height", Value::Int(p.height.into()))?;
        set(tx, &sequence, "frame_rate", Value::FrameRate(p.frame_rate))?;
        let video_tracks = add_tracks(tx, &sequence, TrackKind::Video, p.video_tracks, None)?;
        let audio_tracks = add_tracks(tx, &sequence, TrackKind::Audio, p.audio_tracks, None)?;
        Ok(NewSequence {
            sequence,
            video_tracks,
            audio_tracks,
        })
    }
}

pub struct SequenceFrom;

#[derive(Deserialize, JsonSchema)]
pub struct FromParams {
    /// One behind the other. As large as the first picture among them and at its rate.
    pub items: Vec<Part>,
    /// The first one's when left out.
    pub name: Option<String>,
    /// The folder it goes into; `/sequences` when left out.
    pub parent: Option<PrimPath>,
}

impl Command for SequenceFrom {
    type Params = FromParams;
    type Output = NewSequence;
    const ID: &'static str = "sequence.from_items";
    const TITLE: &'static str = "New Sequence From Clip";
    const DESCRIPTION: &'static str = "Create a sequence with the settings of a source and that source in it; more of them one behind the other.";

    fn run(&self, tx: &mut Transaction<'_>, p: FromParams) -> Result<NewSequence, CommandError> {
        let nothing = || CommandError::Failed("nothing a sequence can be made of".into());
        let picture = |part: &Part| Some(query::source(tx.stage(), &part.source)?.picture);
        let first = p.items.iter().find(|part| picture(part) == Some(true));
        let first = first.or_else(|| p.items.iter().find(|part| picture(part).is_some()));
        let part = first.ok_or_else(nothing)?;
        let (like, _) = query::item(tx.stage(), &part.source).ok_or_else(nothing)?;
        let made = CreateSequence.run(
            tx,
            SequenceParams {
                name: p.name.unwrap_or(like.name),
                parent: p.parent,
                width: like.size[0],
                height: like.size[1],
                frame_rate: like.frame_rate,
                video_tracks: three(),
                audio_tracks: three(),
            },
        )?;
        if like.pixel_aspect != 1.0 {
            let aspect = Value::Float(like.pixel_aspect);
            set(tx, &made.sequence, "pixel_aspect", aspect)?;
        }
        let guest = |part: &Part| {
            let ends = (part.source_in, part.source_out);
            Guest::of(tx.stage(), &made.sequence, &part.source, ends)
        };
        let guests: Vec<Guest> = p.items.iter().filter_map(guest).collect();
        let onto = [made.video_tracks.first(), made.audio_tracks.first()];
        edit(tx, &made.sequence, |draft| {
            draft.put_in_turn(&guests, Time::ZERO, onto, Way::Overwrite, false)
        })?;
        Ok(made)
    }
}

/// `at`: how many of the kind are below them; `None`: all.
pub(crate) fn add_tracks(
    tx: &mut Transaction<'_>,
    sequence: &PrimPath,
    kind: TrackKind,
    count: u32,
    at: Option<usize>,
) -> Result<Vec<PrimPath>, CommandError> {
    let tracks = query::tracks(tx.stage(), sequence);
    // Among the sequence's children: video comes before the others.
    let same = tracks.iter().filter(|t| t.kind == kind);
    let below = at.unwrap_or(usize::MAX);
    let next = { same.clone() }.nth(below).or_else(|| {
        let last = kind == TrackKind::Video && at.is_none_or(|n| n >= same.count());
        last.then(|| tracks.iter().find(|t| t.kind != kind))
            .flatten()
    });
    let mut index = next.and_then(|t| {
        let stage = tx.stage();
        let slowly = || stage.children(sequence).iter().position(|c| *c == t.path);
        stage.child_place(&t.path).or_else(slowly)
    });
    let mut out = Vec::new();
    for _ in 0..count.min(200) {
        let track = child(sequence, &free_name(tx, sequence, kind.as_str()))?;
        create(tx, &track, PrimType::TRACK, index)?;
        set(
            tx,
            &track,
            "track_kind",
            Value::Enum(kind.as_str().to_owned()),
        )?;
        index = index.map(|i| i + 1);
        out.push(track);
    }
    Ok(out)
}

pub struct AddTracks;

#[derive(Deserialize, JsonSchema)]
pub struct AddTracksParams {
    pub sequence: PrimPath,
    #[serde(flatten)]
    pub first: Option<TracksOf>,
    /// Those of several kinds at once.
    #[serde(default)]
    pub all: Vec<TracksOf>,
}

#[derive(Deserialize, JsonSchema)]
pub struct TracksOf {
    /// video, audio, caption or submix.
    pub kind: String,
    #[serde(default = "one")]
    pub count: u32,
    /// How many of that kind stay below them; above all when left out.
    pub after: Option<usize>,
}

fn one() -> u32 {
    1
}

fn kind_of(name: &str) -> Result<TrackKind, CommandError> {
    let kind = TrackKind::parse(name).filter(|k| *k != TrackKind::Master);
    kind.ok_or_else(|| CommandError::Failed(format!("no tracks of {name}")))
}

#[derive(Debug, Serialize)]
pub struct NewTracks {
    pub tracks: Vec<PrimPath>,
}

impl Command for AddTracks {
    type Params = AddTracksParams;
    type Output = NewTracks;
    const ID: &'static str = "track.add";
    const TITLE: &'static str = "Add Tracks";
    const DESCRIPTION: &'static str = "Add empty tracks to a sequence.";

    fn run(&self, tx: &mut Transaction<'_>, p: AddTracksParams) -> Result<NewTracks, CommandError> {
        if !query::is_sequence(tx.stage(), &p.sequence) {
            return Err(CommandError::Failed(format!(
                "{} is not a sequence",
                p.sequence
            )));
        }
        let mut tracks = Vec::new();
        for of in p.first.iter().chain(&p.all) {
            let kind = kind_of(&of.kind)?;
            tracks.extend(add_tracks(tx, &p.sequence, kind, of.count, of.after)?);
        }
        if tracks.is_empty() {
            return Err(CommandError::Failed("say what kind of tracks".into()));
        }
        Ok(NewTracks { tracks })
    }
}

pub struct RemoveTracks;

#[derive(Deserialize, JsonSchema)]
pub struct TracksParams {
    pub tracks: Vec<PrimPath>,
}

impl Command for RemoveTracks {
    type Params = TracksParams;
    type Output = ();
    const ID: &'static str = "track.remove";
    const TITLE: &'static str = "Delete Tracks";
    const DESCRIPTION: &'static str = "Delete tracks of a sequence with all their clips.";

    fn run(&self, tx: &mut Transaction<'_>, p: TracksParams) -> Result<(), CommandError> {
        for track in &p.tracks {
            let is = tx
                .stage()
                .prim(track)
                .is_some_and(|v| v.is_a(&PrimType::TRACK));
            if !is {
                return Err(CommandError::Failed(format!("{track} is not a track")));
            }
            delete(tx, track)?;
        }
        Ok(())
    }
}

pub struct MarkSequence;

#[derive(Deserialize, JsonSchema)]
pub struct MarkParams {
    pub sequence: PrimPath,
    /// The in point; none when left out.
    pub from: Option<Time>,
    /// The out point: the first time that is not in it any more.
    pub to: Option<Time>,
}

impl Command for MarkSequence {
    type Params = MarkParams;
    type Output = ();
    const ID: &'static str = "sequence.mark";
    const TITLE: &'static str = "Mark In and Out";
    const DESCRIPTION: &'static str =
        "Set a sequence's in and out points, on whole frames; what is left out is taken away.";

    fn run(&self, tx: &mut Transaction<'_>, p: MarkParams) -> Result<(), CommandError> {
        let Some(sequence) = query::sequence(tx.stage(), &p.sequence) else {
            let text = format!("{} is not a sequence", p.sequence);
            return Err(CommandError::Failed(text));
        };
        let frame = |t: Time| nearest_frame(sequence.frame_rate, t.max(Time::ZERO));
        let (from, to) = (p.from.map(frame), p.to.map(frame));
        if let (Some(from), Some(to)) = (from, to)
            && to <= from
        {
            let text = "the out point is not after the in point";
            return Err(CommandError::Failed(text.into()));
        }
        for (attr, at) in [("mark_in", from), ("mark_out", to)] {
            match at {
                Some(at) => set(tx, &p.sequence, attr, Value::Time(at))?,
                None => clear(tx, &p.sequence, attr)?,
            }
        }
        Ok(())
    }
}

pub struct SetTrack;

/// What is left out stays as it is.
#[derive(Deserialize, JsonSchema)]
pub struct TrackParams {
    pub track: PrimPath,
    pub name: Option<String>,
    /// Video: whether it is seen (Toggle Track Output).
    pub enabled: Option<bool>,
    pub muted: Option<bool>,
    pub solo: Option<bool>,
    pub locked: Option<bool>,
    pub sync_lock: Option<bool>,
}

impl Command for SetTrack {
    type Params = TrackParams;
    type Output = ();
    const ID: &'static str = "track.set";
    const TITLE: &'static str = "Track Settings";
    const DESCRIPTION: &'static str =
        "Set a track's switches (output, mute, solo, lock, sync lock) or its name.";

    fn run(&self, tx: &mut Transaction<'_>, p: TrackParams) -> Result<(), CommandError> {
        let track = &p.track;
        if !tx
            .stage()
            .prim(track)
            .is_some_and(|v| v.is_a(&PrimType::TRACK))
        {
            return Err(CommandError::Failed(format!("{track} is not a track")));
        }
        if let Some(name) = p.name {
            set(tx, track, "name", Value::String(name))?;
        }
        let switches = [
            ("enabled", p.enabled),
            ("muted", p.muted),
            ("solo", p.solo),
            ("locked", p.locked),
            ("sync_lock", p.sync_lock),
        ];
        for (attr, on) in switches {
            if let Some(on) = on {
                set(tx, track, attr, Value::Bool(on))?;
            }
        }
        Ok(())
    }
}

// ---- clips ----

/// A source, or a part of it.
#[derive(Deserialize, JsonSchema)]
pub struct Part {
    pub source: PrimPath,
    pub source_in: Option<Time>,
    pub source_out: Option<Time>,
}

pub struct PlaceClip;

#[derive(Deserialize, JsonSchema)]
pub struct PlaceParams {
    /// An asset, a comp or a sequence.
    pub source: PrimPath,
    /// When it begins in the sequence.
    pub at: Time,
    /// The part of the source; all of it when left out.
    pub source_in: Option<Time>,
    pub source_out: Option<Time>,
    /// When it is to end in the sequence; as long as its part is when left out.
    pub until: Option<Time>,
    /// What gives way where `until`, `source_in` and `source_out` do not agree; without it
    /// that is refused. (Measured with overwrite only.)
    pub fit: Option<Fit>,
    /// Other sources that follow it, one behind the other.
    #[serde(default)]
    pub then: Vec<Part>,
    /// The track for its picture. Leave out for the sound alone.
    pub video: Option<PrimPath>,
    /// The track for its sound. Leave out for the picture alone.
    pub audio: Option<PrimPath>,
    /// overwrite covers what is there, insert moves it later.
    #[serde(default)]
    pub mode: Way,
    /// insert: tracks with their sync lock on move along.
    #[serde(default = "yes")]
    pub sync_lock: bool,
    /// The sequence's in and out points have been used: they go.
    #[serde(default)]
    pub clear_marks: bool,
    /// "video", "audio": that half of it goes on a new track beyond the others, instead of on
    /// `video` or `audio`.
    #[serde(default)]
    pub new_tracks: Vec<String>,
    /// The sequence, where neither of the tracks says which one it is.
    pub sequence: Option<PrimPath>,
}

impl Command for PlaceClip {
    type Params = PlaceParams;
    type Output = Edited;
    const ID: &'static str = "clip.place";
    const TITLE: &'static str = "Insert / Overwrite";
    const DESCRIPTION: &'static str = "Put a source, or a part of it, on a sequence's tracks: its picture on a video track and its sound on an audio track, linked. A comp is shown live, without rendering it first.";

    fn run(&self, tx: &mut Transaction<'_>, mut p: PlaceParams) -> Result<Edited, CommandError> {
        let failed = |e: String| Err(CommandError::Failed(e));
        for kind in &p.new_tracks {
            let there = p.video.as_ref().or(p.audio.as_ref());
            let own = there.and_then(|t| query::sequence_of(tx.stage(), t));
            let Some(sequence) = own.or_else(|| p.sequence.clone()) else {
                return failed("no sequence to put it in".into());
            };
            let kind = kind_of(kind)?;
            let new = add_tracks(tx, &sequence, kind, 1, None)?.pop();
            match kind {
                TrackKind::Audio => p.audio = new,
                _ => p.video = new,
            }
        }
        let Some(source) = query::source(tx.stage(), &p.source) else {
            return failed(format!("{} cannot be a clip", p.source));
        };
        let Some(track) = p.video.as_ref().or(p.audio.as_ref()) else {
            return failed("no track to put it on".into());
        };
        let track = track.clone();
        let Some(sequence) = query::sequence_of(tx.stage(), &track) else {
            return failed(format!("{track} is not in a sequence"));
        };
        if query::shows(tx.stage(), &p.source, &sequence) {
            return failed("the sequence would show itself".into());
        }
        let own = (p.source_in, p.source_out);
        let (at, source_in, duration, speed) = match p.until {
            None => {
                let (from, long) = part_of(&source, own.0, own.1, STILL)?;
                (p.at, from, long, 100.0)
            }
            Some(until) => {
                let there = (Some(p.at), Some(until));
                let all = three_points(own, source.duration, there, p.at, p.fit)?;
                (all.at, all.source_in, all.end - all.at, all.speed)
            }
        };
        let mut all = vec![Guest {
            source: p.source,
            source_in,
            duration,
            speed,
            picture: source.picture,
            sound: source.sound,
        }];
        for part in &p.then {
            let ends = (part.source_in, part.source_out);
            let Some(guest) = Guest::of(tx.stage(), &sequence, &part.source, ends) else {
                return failed(format!("{} cannot be a clip here", part.source));
            };
            all.push(guest);
        }
        let onto = [p.video.as_ref(), p.audio.as_ref()];
        let clips = edit(tx, &track, |draft| {
            draft.put_in_turn(&all, at, onto, p.mode, p.sync_lock)
        })?;
        if p.clear_marks {
            clear(tx, &sequence, "mark_in")?;
            clear(tx, &sequence, "mark_out")?;
        }
        Ok(Edited { clips, by: None })
    }
}

pub struct MoveClips;

#[derive(Deserialize, JsonSchema)]
pub struct MoveParams {
    pub clips: Vec<PrimPath>,
    /// How much later (or earlier, negative), in flicks.
    #[serde(default)]
    pub by: Time,
    /// How many tracks up, picture and sound each among their own.
    #[serde(default)]
    pub up: i32,
    /// Only the "video" or only the "audio" of them changes its track; both when
    /// left out.
    pub up_only: Option<String>,
    #[serde(default)]
    pub mode: Way,
    /// Leave them and move copies.
    #[serde(default)]
    pub copy: bool,
    /// What they are linked with goes along.
    #[serde(default = "yes")]
    pub linked: bool,
    /// Where there is no track to move to one is added.
    #[serde(default)]
    pub new_tracks: bool,
}

impl Command for MoveClips {
    type Params = MoveParams;
    type Output = Edited;
    const ID: &'static str = "clip.move";
    const TITLE: &'static str = "Move Clips";
    const DESCRIPTION: &'static str = "Move clips in time and to other tracks, or copies of them; what is in the way is covered or moves later.";

    fn run(&self, tx: &mut Transaction<'_>, p: MoveParams) -> Result<Edited, CommandError> {
        let of = match &p.up_only {
            Some(kind) => Some(kind_of(kind)?),
            None => None,
        };
        let goes = Move {
            clips: &p.clips,
            linked: p.linked,
            by: p.by,
            up: p.up,
            of,
            way: p.mode,
            copies: p.copy,
        };
        let first = first(&p.clips)?.clone();
        if p.new_tracks {
            let t = sequence_with(tx.stage(), &first)?;
            for kind in [TrackKind::Video, TrackKind::Audio] {
                if of.is_some_and(|of| of != kind) {
                    continue;
                }
                let own = p
                    .clips
                    .iter()
                    .filter_map(|c| Some(&t.tracks[t.clip(c)?.0].info));
                let own = own.filter(|i| i.kind == kind).map(|i| i.number as i32);
                let there = t.tracks.iter().filter(|t| t.info.kind == kind).count() as i32;
                let missing = own.max().map_or(0, |n| n + p.up - there);
                if missing > 0 {
                    add_tracks(tx, &t.sequence.path, kind, missing as u32, None)?;
                }
            }
        }
        let (clips, by) = edit(tx, &first, |draft| draft.move_clips(&goes))?;
        if p.copy {
            regroup(tx, &clips)?;
        }
        Ok(Edited {
            clips,
            by: Some(by),
        })
    }
}

pub struct TrimClips;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Where the clip begins.
    In,
    /// Where it ends.
    Out,
}

impl From<End> for Edge {
    fn from(end: End) -> Self {
        match end {
            End::In => Edge::In,
            End::Out => Edge::Out,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct TrimEnd {
    pub clip: PrimPath,
    pub edge: End,
}

#[derive(Deserialize, JsonSchema)]
pub struct TrimParams {
    pub ends: Vec<TrimEnd>,
    /// How much later the ends go (or earlier, negative), in flicks. As far as
    /// the media and the clips next to them let all of them.
    pub by: Time,
    /// regular leaves a gap, ripple moves what follows, roll moves the cut
    /// between two clips.
    #[serde(default)]
    pub mode: Trim,
    #[serde(default = "yes")]
    pub linked: bool,
    #[serde(default = "yes")]
    pub sync_lock: bool,
}

impl Command for TrimClips {
    type Params = TrimParams;
    type Output = Edited;
    const ID: &'static str = "clip.trim";
    const TITLE: &'static str = "Trim";
    const DESCRIPTION: &'static str =
        "Move where clips begin or end: a regular trim, a ripple edit or a rolling edit.";

    fn run(&self, tx: &mut Transaction<'_>, p: TrimParams) -> Result<Edited, CommandError> {
        let ends = p.ends.iter().map(|e| (e.clip.clone(), e.edge.into()));
        let ends: Vec<(PrimPath, Edge)> = ends.collect();
        let clips: Vec<PrimPath> = ends.iter().map(|(c, _)| c.clone()).collect();
        let by = edit(tx, &first(&clips)?.clone(), |draft| {
            draft.trim(&ends, p.linked, p.by, p.mode, p.sync_lock)
        })?;
        Ok(Edited {
            clips,
            by: Some(by),
        })
    }
}

pub struct SlipClips;

#[derive(Deserialize, JsonSchema)]
pub struct SlipParams {
    pub clips: Vec<PrimPath>,
    /// How much later in their sources they show, in flicks of the source.
    pub by: Time,
    #[serde(default = "yes")]
    pub linked: bool,
}

impl Command for SlipClips {
    type Params = SlipParams;
    type Output = Edited;
    const ID: &'static str = "clip.slip";
    const TITLE: &'static str = "Slip";
    const DESCRIPTION: &'static str =
        "Show another part of the source in the same place and length of the sequence.";

    fn run(&self, tx: &mut Transaction<'_>, p: SlipParams) -> Result<Edited, CommandError> {
        let by = edit(tx, &first(&p.clips)?.clone(), |draft| {
            draft.slip(&p.clips, p.linked, p.by)
        })?;
        Ok(Edited {
            clips: p.clips,
            by: Some(by),
        })
    }
}

pub struct Razor;

#[derive(Deserialize, JsonSchema)]
pub struct RazorParams {
    pub sequence: PrimPath,
    pub at: Time,
    /// The tracks to cut on; all that are not locked when left out.
    pub tracks: Option<Vec<PrimPath>>,
    #[serde(default = "yes")]
    pub linked: bool,
}

#[derive(Debug, Serialize)]
pub struct Cuts {
    pub cuts: usize,
}

impl Command for Razor {
    type Params = RazorParams;
    type Output = Cuts;
    const ID: &'static str = "clip.razor";
    const TITLE: &'static str = "Razor";
    const DESCRIPTION: &'static str = "Cut the clips at a time in two (Razor tool, Add Edit). Effects and keyframes stay as they are in both.";

    fn run(&self, tx: &mut Transaction<'_>, p: RazorParams) -> Result<Cuts, CommandError> {
        let cuts = edit(tx, &p.sequence, |draft| {
            draft.razor(p.tracks.as_deref(), p.at, p.linked)
        })?;
        Ok(Cuts { cuts })
    }
}

pub struct HoldFrame;

#[derive(Deserialize, JsonSchema)]
pub struct HoldParams {
    /// Those of them with a picture at `at`.
    pub clips: Vec<PrimPath>,
    pub at: Time,
    /// A piece so long goes in there and what follows moves on; when left out the clip is cut and
    /// its later part held.
    pub insert: Option<Time>,
    #[serde(default = "yes")]
    pub sync_lock: bool,
}

impl Command for HoldFrame {
    type Params = HoldParams;
    type Output = Edited;
    const ID: &'static str = "clip.hold_frame";
    const TITLE: &'static str = "Add Frame Hold";
    const DESCRIPTION: &'static str = "Let the picture of clips stand still from a time on, or for a while in between (Insert Frame Hold Segment). Their sounds go on. `frame_hold` of a clip says which frame it holds.";

    fn run(&self, tx: &mut Transaction<'_>, p: HoldParams) -> Result<Edited, CommandError> {
        let held = edit(tx, &first(&p.clips)?.clone(), |draft| {
            draft.hold_frame(&p.clips, p.at, p.insert, p.sync_lock)
        })?;
        for (clip, shows) in &held {
            set(tx, clip, "frame_hold", Value::Enum("time".to_owned()))?;
            set(tx, clip, "frame_hold:time", Value::Time(*shows))?;
        }
        Ok(Edited {
            clips: held.into_iter().map(|(clip, _)| clip).collect(),
            by: None,
        })
    }
}

pub struct DeleteClips;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteParams {
    pub clips: Vec<PrimPath>,
    /// What follows moves up (Ripple Delete); otherwise a gap stays (Clear).
    #[serde(default)]
    pub ripple: bool,
    #[serde(default = "yes")]
    pub linked: bool,
    #[serde(default = "yes")]
    pub sync_lock: bool,
}

impl Command for DeleteClips {
    type Params = DeleteParams;
    type Output = ();
    const ID: &'static str = "clip.delete";
    const TITLE: &'static str = "Clear / Ripple Delete";
    const DESCRIPTION: &'static str = "Delete clips and leave a gap, or close it.";

    fn run(&self, tx: &mut Transaction<'_>, p: DeleteParams) -> Result<(), CommandError> {
        edit(tx, &first(&p.clips)?.clone(), |draft| {
            draft.delete(&p.clips, p.linked, p.ripple, p.sync_lock)
        })
    }
}

pub struct CloseGap;

#[derive(Deserialize, JsonSchema)]
pub struct CloseGapParams {
    pub sequence: PrimPath,
    /// The gap of this track at `at`; when left out all gaps that every track has.
    pub track: Option<PrimPath>,
    #[serde(default)]
    pub at: Time,
    #[serde(default = "yes")]
    pub sync_lock: bool,
}

impl Command for CloseGap {
    type Params = CloseGapParams;
    type Output = ();
    const ID: &'static str = "gap.close";
    const TITLE: &'static str = "Close Gap";
    const DESCRIPTION: &'static str = "Close a gap between clips: what follows moves up, on the tracks with their sync lock on too, as far as all of them have room.";

    fn run(&self, tx: &mut Transaction<'_>, p: CloseGapParams) -> Result<(), CommandError> {
        edit(tx, &p.sequence, |draft| {
            let Some(track) = &p.track else {
                return draft.close_gaps().map(|_| ());
            };
            let mut all = draft.timeline().tracks.iter();
            match all.position(|t| t.info.path == *track) {
                Some(track) => draft.close_gap(track, p.at, p.sync_lock),
                None => refuse(format!("{track} is not a track of it")),
            }
        })
    }
}

pub struct JoinClips;

#[derive(Deserialize, JsonSchema)]
pub struct JoinParams {
    /// Ends of clips, at the cuts.
    pub ends: Vec<TrimEnd>,
}

impl Command for JoinClips {
    type Params = JoinParams;
    type Output = ();
    const ID: &'static str = "clip.join";
    const TITLE: &'static str = "Join Through Edits";
    const DESCRIPTION: &'static str = "Make one clip again of two that were only cut: the second shows the same source from where the first ends. What the first has beside its place is kept.";

    fn run(&self, tx: &mut Transaction<'_>, p: JoinParams) -> Result<(), CommandError> {
        let ends = p.ends.iter().map(|e| (e.clip.clone(), Edge::from(e.edge)));
        let ends: Vec<_> = ends.collect();
        let Some((first, _)) = ends.first() else {
            return Err(CommandError::Failed("no edit point".into()));
        };
        edit(tx, &first.clone(), |draft| draft.join(&ends)).map(|_| ())
    }
}

pub struct RemoveRange;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveRangeParams {
    pub sequence: PrimPath,
    pub from: Time,
    pub to: Time,
    pub tracks: Vec<PrimPath>,
    /// What follows moves up.
    #[serde(default)]
    pub close: bool,
    #[serde(default = "yes")]
    pub sync_lock: bool,
    /// The sequence's in and out points have been used: they go.
    #[serde(default)]
    pub clear_marks: bool,
}

impl Command for RemoveRange {
    type Params = RemoveRangeParams;
    type Output = ();
    const ID: &'static str = "sequence.remove_range";
    const TITLE: &'static str = "Lift / Extract";
    const DESCRIPTION: &'static str = "Take away what is on tracks between two times, clips that go beyond are cut there; what follows stays (lift) or moves up (extract).";

    fn run(&self, tx: &mut Transaction<'_>, p: RemoveRangeParams) -> Result<(), CommandError> {
        edit(tx, &p.sequence, |draft| {
            draft.remove_range(&p.tracks, (p.from, p.to), p.close, p.sync_lock)
        })?;
        if p.clear_marks {
            clear(tx, &p.sequence, "mark_in")?;
            clear(tx, &p.sequence, "mark_out")?;
        }
        Ok(())
    }
}

pub struct LinkClips;

#[derive(Deserialize, JsonSchema)]
pub struct LinkParams {
    pub clips: Vec<PrimPath>,
    /// false: unlink them and what they are linked with.
    #[serde(default = "yes")]
    pub on: bool,
}

impl Command for LinkClips {
    type Params = LinkParams;
    type Output = ();
    const ID: &'static str = "clip.link";
    const TITLE: &'static str = "Link / Unlink";
    const DESCRIPTION: &'static str =
        "Link clips, so that they are chosen, moved and trimmed together, or unlink them.";

    fn run(&self, tx: &mut Transaction<'_>, p: LinkParams) -> Result<(), CommandError> {
        edit(tx, &first(&p.clips)?.clone(), |draft| {
            draft.set_linked(&p.clips, p.on)
        })
    }
}

pub struct ResolveOverlaps;

#[derive(Deserialize, JsonSchema)]
pub struct SequenceOnly {
    pub sequence: PrimPath,
}

#[derive(Debug, Serialize)]
pub struct Resolved {
    pub tracks: usize,
}

impl Command for ResolveOverlaps {
    type Params = SequenceOnly;
    type Output = Resolved;
    const ID: &'static str = "clip.resolve_overlaps";
    const TITLE: &'static str = "Resolve Overlapping Clips";
    const DESCRIPTION: &'static str = "Where two people put clips on one place at the same time, cut the lower ones to what is seen of them. What is shown stays the same.";

    fn run(&self, tx: &mut Transaction<'_>, p: SequenceOnly) -> Result<Resolved, CommandError> {
        let tracks = edit(tx, &p.sequence, |draft| Ok(draft.resolve_overlaps()))?;
        Ok(Resolved { tracks })
    }
}

pub struct SlideClip;

#[derive(Deserialize, JsonSchema)]
pub struct SlideParams {
    pub clip: PrimPath,
    /// How much later, in flicks.
    pub by: Time,
    #[serde(default = "yes")]
    pub linked: bool,
}

impl Command for SlideClip {
    type Params = SlideParams;
    type Output = Edited;
    const ID: &'static str = "clip.slide";
    const TITLE: &'static str = "Slide";
    const DESCRIPTION: &'static str =
        "Move a clip between its neighbors, which get longer and shorter for it (Slide tool).";

    fn run(&self, tx: &mut Transaction<'_>, p: SlideParams) -> Result<Edited, CommandError> {
        let by = edit(tx, &p.clip, |draft| draft.slide(&p.clip, p.linked, p.by))?;
        Ok(Edited {
            clips: vec![p.clip],
            by: Some(by),
        })
    }
}

pub struct SetSpeed;

#[derive(Deserialize, JsonSchema)]
pub struct SpeedParams {
    pub clips: Vec<PrimPath>,
    /// Percent. Each keeps its own when left out.
    pub speed: Option<f64>,
    /// As fast as makes each of them this long, where no speed is given.
    pub duration: Option<Time>,
    /// Each stays as it is when left out.
    pub reverse: Option<bool>,
    /// What follows moves along; otherwise a clip that gets longer ends where
    /// the next one begins.
    #[serde(default)]
    pub ripple: bool,
    #[serde(default = "yes")]
    pub linked: bool,
    #[serde(default = "yes")]
    pub sync_lock: bool,
}

impl Command for SetSpeed {
    type Params = SpeedParams;
    type Output = ();
    const ID: &'static str = "clip.set_speed";
    const TITLE: &'static str = "Speed/Duration";
    const DESCRIPTION: &'static str = "Play the same part of a clip's source faster, slower or backwards; the clip gets shorter or longer.";

    fn run(&self, tx: &mut Transaction<'_>, p: SpeedParams) -> Result<(), CommandError> {
        let how = Retime {
            speed: p.speed,
            duration: p.duration,
            reverse: p.reverse,
        };
        edit(tx, &first(&p.clips)?.clone(), |draft| {
            draft.retime(&p.clips, p.linked, how, p.ripple, p.sync_lock)
        })
    }
}

pub struct NestClips;

#[derive(Deserialize, JsonSchema)]
pub struct NestParams {
    pub clips: Vec<PrimPath>,
    pub name: String,
    #[serde(default = "yes")]
    pub linked: bool,
}

#[derive(Debug, Serialize)]
pub struct Nested {
    pub sequence: PrimPath,
    pub clips: Vec<PrimPath>,
}

impl Command for NestClips {
    type Params = NestParams;
    type Output = Nested;
    const ID: &'static str = "clip.nest";
    const TITLE: &'static str = "Nest";
    const DESCRIPTION: &'static str = "Move clips into a new sequence and show that in their place. It has the same settings, and the clips the same tracks and distances.";

    fn run(&self, tx: &mut Transaction<'_>, p: NestParams) -> Result<Nested, CommandError> {
        let some = first(&p.clips)?.clone();
        let of = query::sequence_of(tx.stage(), &some);
        let of = of.ok_or_else(|| CommandError::Failed(format!("{some} is not in a sequence")))?;
        let timeline = Timeline::read(tx.stage(), &of);
        let timeline = timeline.ok_or_else(|| CommandError::Failed("no sequence".into()))?;
        let chosen = Draft::new(tx.stage(), &timeline).chosen(&p.clips, p.linked)?;
        let clips: Vec<_> = chosen
            .iter()
            .map(|at| (at.0, timeline.clip_at(*at).clone()))
            .collect();
        let start = clips
            .iter()
            .map(|(_, c)| c.place.start())
            .min()
            .unwrap_or_default();
        let end = clips
            .iter()
            .map(|(_, c)| c.place.end())
            .max()
            .unwrap_or_default();

        // A sequence with the same settings next to it, and as many tracks as
        // the clips are on, from the lowest of them up.
        let parent = of.parent().ok_or(ModelError::RootNotEditable)?;
        let nest = child(&parent, &free_name(tx, &parent, &p.name))?;
        create(tx, &nest, PrimType::SEQUENCE, None)?;
        let own = tx.stage().prim(&of);
        let settings = [
            "frame_rate",
            "width",
            "height",
            "pixel_aspect",
            "audio_sample_rate",
            "audio:master_format",
            "audio:master_channels",
        ];
        let settings: Vec<_> = settings
            .iter()
            .filter_map(|a| Some((*a, own.as_ref()?.value(a)?.clone())))
            .collect();
        set(tx, &nest, "name", Value::String(p.name))?;
        for (attr, value) in settings {
            set(tx, &nest, attr, value)?;
        }
        let mut goes: Vec<(usize, PrimPath)> = Vec::new();
        let mut shows: Vec<(TrackKind, PrimPath)> = Vec::new();
        for kind in [TrackKind::Video, TrackKind::Audio] {
            let info = |t: &usize| &timeline.tracks[*t].info;
            let used = clips
                .iter()
                .map(|(t, _)| *t)
                .filter(|t| info(t).kind == kind);
            let used: BTreeSet<usize> = used.collect();
            let (Some(low), Some(high)) = (used.first(), used.last()) else {
                continue;
            };
            let count = info(high).number - info(low).number + 1;
            let new = add_tracks(tx, &nest, kind, count as u32, None)?;
            goes.extend(
                used.iter()
                    .map(|t| (*t, new[info(t).number - info(low).number].clone())),
            );
            shows.push((kind, info(low).path.clone()));
        }
        for (track, clip) in &clips {
            let to = goes
                .iter()
                .find(|(t, _)| t == track)
                .map(|(_, p)| p.clone());
            let to = child(&to.expect("a track for each"), clip.path.name())?;
            move_to(tx, &clip.path, &to)?;
            set(tx, &to, "anchor", Value::Time(clip.place.anchor - start))?;
        }
        let on = |kind| shows.iter().find(|(k, _)| *k == kind).map(|(_, p)| p);
        let made = edit(tx, &of, |draft| {
            let put = Put {
                source: &nest,
                at: start,
                source_in: Time::ZERO,
                duration: end - start,
                speed: 100.0,
                video: on(TrackKind::Video),
                audio: on(TrackKind::Audio),
            };
            // (What lies between them on those tracks and was not chosen is
            // covered.)
            draft.put_source(&put, Way::Overwrite, true)
        })?;
        Ok(Nested {
            sequence: nest,
            clips: made,
        })
    }
}

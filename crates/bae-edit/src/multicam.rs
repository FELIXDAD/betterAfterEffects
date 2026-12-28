//! Cameras that filmed the same thing (`docs/spec/pr/edit-model.md`, 8): a sequence with a track
//! for each of them, one over the other as they were at the same time, and clips of it that show
//! one at a time. Changing the camera cuts the clip and has its later part show another track.
//! What Premiere does was not measured.

use std::collections::BTreeSet;

use bae_model::{Command, CommandError, PrimPath, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::{
    CreateSequence, Edited, NewSequence, Razor, RazorParams, SequenceParams, edit, first,
    sequence_with, yes,
};
use crate::draft::Draft;
use crate::edits::{Guest, Put, Way};
use crate::place::Place;
use crate::query::{self, Clip, TrackKind};
use crate::replace::{ReplaceParams, ReplaceSource};
use crate::write::{delete, link, place, set};

/// Of a sequence: new clips of it show one camera. Of a clip: it does.
pub const MULTICAM: &str = "multicam";
/// Of a sequence: each camera has its own sound, and that is changed with it.
pub const SWITCHES: &str = "multicam:switches_audio";
const ANGLE: &str = "multicam:angle";
const AUDIO_ANGLE: &str = "multicam:audio_angle";

fn tracks_of(stage: &Stage, sequence: &PrimPath, kind: TrackKind) -> Vec<PrimPath> {
    let all = query::tracks(stage, sequence).into_iter();
    all.filter(|t| t.kind == kind).map(|t| t.path).collect()
}

/// The cameras of a sequence: its video tracks from below, the first is camera 1.
pub fn cameras(stage: &Stage, sequence: &PrimPath) -> Vec<PrimPath> {
    tracks_of(stage, sequence, TrackKind::Video)
}

/// The sequence a multi-camera clip is of. `None`: it is none.
fn source_of(stage: &Stage, clip: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(clip)?;
    let on = view.value(MULTICAM).and_then(Value::as_bool);
    let source = view.value("source").and_then(Value::as_prim_ref)?;
    (on == Some(true) && query::is_sequence(stage, source)).then(|| source.clone())
}

fn said(stage: &Stage, clip: &PrimPath, attr: &str) -> Option<PrimPath> {
    let view = stage.prim(clip)?;
    view.value(attr).and_then(Value::as_prim_ref).cloned()
}

/// The track whose picture a clip shows. `None`: it shows all of its source.
pub fn angle(stage: &Stage, clip: &PrimPath) -> Option<PrimPath> {
    let all = cameras(stage, &source_of(stage, clip)?);
    let own = said(stage, clip, ANGLE).filter(|a| all.contains(a));
    own.or_else(|| all.into_iter().next())
}

/// The track a clip plays the sound of. `None`: it plays all of its source.
pub fn audio_angle(stage: &Stage, clip: &PrimPath) -> Option<PrimPath> {
    let all = tracks_of(stage, &source_of(stage, clip)?, TrackKind::Audio);
    said(stage, clip, AUDIO_ANGLE).filter(|a| all.contains(a))
}

/// The number of the camera a clip shows, from 1.
pub(crate) fn camera(stage: &Stage, clip: &PrimPath) -> Option<usize> {
    let own = angle(stage, clip)?;
    let all = cameras(stage, own.parent().as_ref()?);
    Some(all.iter().position(|a| *a == own)? + 1)
}

/// What a new clip of a multi-camera sequence is like.
pub(crate) fn begin(
    tx: &mut Transaction<'_>,
    clip: &PrimPath,
    source: &PrimPath,
) -> Result<(), CommandError> {
    let flag = |attr: &str| {
        let view = tx.stage().prim(source);
        let own = view.and_then(|v| v.value(attr)?.as_bool());
        own == Some(true)
    };
    if !flag(MULTICAM) || !query::is_sequence(tx.stage(), source) {
        return Ok(());
    }
    let switches = flag(SWITCHES);
    set(tx, clip, MULTICAM, Value::Bool(true))?;
    let first = tracks_of(tx.stage(), source, TrackKind::Audio)
        .into_iter()
        .next();
    if let Some(first) = first.filter(|_| switches) {
        set(tx, clip, AUDIO_ANGLE, Value::PrimRef(first))?;
    }
    Ok(())
}

/// What is heard of the cameras.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sounds {
    /// The first one that has a sound, whichever is seen.
    #[default]
    #[serde(rename = "camera_1")]
    First,
    /// All of them together.
    All,
    /// That of the camera that is seen.
    Switch,
}

pub struct CreateMulticam;

#[derive(Deserialize, JsonSchema)]
pub struct Camera {
    pub source: PrimPath,
    /// Which part of it; all of it when left out.
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// The moment of the source that is the same one for all of them; its beginning when left
    /// out.
    pub sync: Option<Time>,
    /// What its track is called; "Camera 1" and so on when left out.
    pub name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct CreateParams {
    pub name: String,
    /// The folder it goes into; `/sequences` when left out.
    pub parent: Option<PrimPath>,
    /// Camera 1 first: the sequence is as large and as fast as that.
    pub cameras: Vec<Camera>,
    #[serde(default)]
    pub sounds: Sounds,
}

impl Command for CreateMulticam {
    type Params = CreateParams;
    type Output = NewSequence;
    const ID: &'static str = "multicam.create";
    const TITLE: &'static str = "Create Multi-Camera Source Sequence";
    const DESCRIPTION: &'static str = "A sequence with a track for each camera, laid over each other so that `sync` is the same moment in all of them. Clips of it show one camera at a time (`multicam.switch`).";

    fn run(&self, tx: &mut Transaction<'_>, p: CreateParams) -> Result<NewSequence, CommandError> {
        let fail = |why: String| CommandError::Failed(why);
        let first = p.cameras.first().ok_or_else(|| fail("no camera".into()))?;
        let like = query::item(tx.stage(), &first.source);
        let (like, _) = like.ok_or_else(|| fail(format!("{} is no footage", first.source)))?;
        let count = p.cameras.len() as u32;
        let made = CreateSequence.run(
            tx,
            SequenceParams {
                name: p.name,
                parent: p.parent,
                width: like.size[0],
                height: like.size[1],
                frame_rate: like.frame_rate,
                video_tracks: count,
                audio_tracks: count,
            },
        )?;
        let mut guests = Vec::new();
        for camera in &p.cameras {
            let ends = (camera.from, camera.to);
            let guest = Guest::of(tx.stage(), &made.sequence, &camera.source, ends);
            guests.push(guest.ok_or_else(|| fail(format!("{} is no footage", camera.source)))?);
        }
        // How long each of them has run at that moment: the one that has longest begins first.
        let sync = |i: usize, g: &Guest| p.cameras[i].sync.unwrap_or(g.source_in) - g.source_in;
        let most = guests.iter().enumerate().map(|(i, g)| sync(i, g)).max();
        let most = most.unwrap_or_default();
        edit(tx, &made.sequence, |draft| {
            for (i, g) in guests.iter().enumerate() {
                let put = Put {
                    source: &g.source,
                    at: most - sync(i, g),
                    source_in: g.source_in,
                    duration: g.duration,
                    speed: g.speed,
                    video: made.video_tracks.get(i).filter(|_| g.picture),
                    audio: made.audio_tracks.get(i).filter(|_| g.sound),
                };
                draft.put_source(&put, Way::Overwrite, false)?;
            }
            Ok(())
        })?;
        let mut heard = false;
        for (i, (camera, guest)) in p.cameras.iter().zip(&guests).enumerate() {
            let name = camera.name.clone();
            let name = name.unwrap_or_else(|| format!("Camera {}", i + 1));
            for track in [&made.video_tracks[i], &made.audio_tracks[i]] {
                set(tx, track, "name", Value::String(name.clone()))?;
            }
            if p.sounds == Sounds::First && guest.sound {
                if heard {
                    set(tx, &made.audio_tracks[i], "muted", Value::Bool(true))?;
                }
                heard = true;
            }
        }
        set(tx, &made.sequence, MULTICAM, Value::Bool(true))?;
        if p.sounds == Sounds::Switch {
            set(tx, &made.sequence, SWITCHES, Value::Bool(true))?;
        }
        Ok(made)
    }
}

pub struct SwitchCamera;

#[derive(Deserialize, JsonSchema)]
pub struct SwitchParams {
    /// Multi-camera clips; what is linked with them goes along.
    pub clips: Vec<PrimPath>,
    /// From 1.
    pub camera: usize,
    /// They are cut there, and only what comes after it shows the other camera; the whole clips
    /// when left out.
    pub at: Option<Time>,
    /// The sound changes, too, where each camera has its own.
    #[serde(default = "yes")]
    pub sound: bool,
}

/// The multi-camera clips among `clips` and what they are linked with, and whether they are
/// pictures.
fn chosen(
    stage: &Stage,
    clips: &[PrimPath],
) -> Result<(PrimPath, Vec<(PrimPath, Clip, bool)>), CommandError> {
    let t = sequence_with(stage, first(clips)?)?;
    let all = Draft::new(stage, &t).chosen(clips, true)?.into_iter();
    let all = all.map(|at| {
        let track = &t.tracks[at.0].info;
        let is_picture = track.kind == TrackKind::Video;
        (track.path.clone(), t.clip_at(at).clone(), is_picture)
    });
    let all: Vec<_> = { all }
        .filter(|(_, c, _)| source_of(stage, &c.path).is_some())
        .collect();
    match all.is_empty() {
        true => Err(CommandError::Failed(
            "There is no multi-camera clip among them".into(),
        )),
        false => Ok((t.sequence.path.clone(), all)),
    }
}

impl Command for SwitchCamera {
    type Params = SwitchParams;
    type Output = Edited;
    const ID: &'static str = "multicam.switch";
    const TITLE: &'static str = "Switch to Camera";
    const DESCRIPTION: &'static str = "Let multi-camera clips show another camera: all of them, or from a time on (`at`), where they are cut.";

    fn run(&self, tx: &mut Transaction<'_>, p: SwitchParams) -> Result<Edited, CommandError> {
        let (sequence, all) = chosen(tx.stage(), &p.clips)?;
        let stage = tx.stage();
        // Which of them shows another one then: its track, itself, and what it is to show.
        let mut others: Vec<(PrimPath, Clip, &str, PrimPath)> = Vec::new();
        for (track, clip, is_picture) in all {
            let Some(source) = source_of(stage, &clip.path) else {
                continue;
            };
            let (attr, kind, now) = match is_picture {
                true => (ANGLE, TrackKind::Video, angle(stage, &clip.path)),
                false => {
                    // (Where one sound is heard all along there is nothing to change.)
                    let own = audio_angle(stage, &clip.path).filter(|_| p.sound);
                    if own.is_none() {
                        continue;
                    }
                    (AUDIO_ANGLE, TrackKind::Audio, own)
                }
            };
            let to = tracks_of(stage, &source, kind);
            let Some(to) = p.camera.checked_sub(1).and_then(|i| to.get(i)).cloned() else {
                let why = format!("There is no camera {}", p.camera);
                return Err(CommandError::Failed(why));
            };
            let here = p.at.is_none_or(|at| clip.place.contains(at));
            if now.as_ref() != Some(&to) && here {
                others.push((track, clip, attr, to));
            }
        }
        // (All of them at once: the later parts are linked as the clips were.)
        if let Some(at) = p.at.filter(|_| !others.is_empty()) {
            let tracks = others.iter().map(|(track, ..)| track.clone());
            let cut = RazorParams {
                sequence,
                at,
                tracks: Some(tracks.collect()),
                linked: false,
            };
            Razor.run(tx, cut)?;
        }
        let alone = others.len() == 1;
        let mut changed = Vec::new();
        for (track, clip, attr, to) in others {
            let mut path = clip.path.clone();
            if let Some(at) = p.at {
                let later = query::clips(tx.stage(), &track).into_iter();
                let later = later.filter(|c| c.place.contains(at)).next_back();
                path = later.map_or(path, |c| c.path);
                // (Its sound goes on: it stays linked with that.)
                if alone && path != clip.path {
                    link(tx, &path, clip.link.as_deref())?;
                }
            }
            set(tx, &path, attr, Value::PrimRef(to))?;
            changed.push(path);
        }
        Ok(Edited {
            clips: changed,
            by: None,
        })
    }
}

pub struct Flatten;

#[derive(Deserialize, JsonSchema)]
pub struct FlattenParams {
    /// Multi-camera clips; what is linked with them goes along.
    pub clips: Vec<PrimPath>,
}

impl Command for Flatten {
    type Params = FlattenParams;
    type Output = Edited;
    const ID: &'static str = "multicam.flatten";
    const TITLE: &'static str = "Flatten";
    const DESCRIPTION: &'static str = "Let multi-camera clips be clips of the footage of the camera they show: their cuts, effects and keyframes stay. The camera cannot be changed any more afterwards.";

    fn run(&self, tx: &mut Transaction<'_>, p: FlattenParams) -> Result<Edited, CommandError> {
        let (sequence, all) = chosen(tx.stage(), &p.clips)?;
        let mut out = Vec::new();
        for (track, clip, is_picture) in all {
            let stage = tx.stage();
            let shown = match is_picture {
                true => angle(stage, &clip.path),
                // (Of all sounds together the first that is heard.)
                false => audio_angle(stage, &clip.path).or_else(|| {
                    let all = query::tracks(stage, &source_of(stage, &clip.path)?);
                    let mut heard = { all.into_iter() }
                        .filter(|t| t.kind == TrackKind::Audio && !t.muted)
                        .map(|t| t.path);
                    heard.find(|t| !query::clips(stage, t).is_empty())
                }),
            };
            let Some(shown) = shown else { continue };
            let inner = query::clips(stage, &shown);
            let (start, end) = (clip.place.start(), clip.place.end());
            // One for each that the camera's track has there.
            let ends = inner.iter().flat_map(|c| [c.place.start(), c.place.end()]);
            let cuts: BTreeSet<Time> = ends
                .map(|t| clip.place.time_of(t))
                .filter(|t| *t > start && *t < end)
                .collect();
            for at in cuts {
                let cut = RazorParams {
                    sequence: sequence.clone(),
                    at,
                    tracks: Some(vec![track.clone()]),
                    linked: false,
                };
                Razor.run(tx, cut)?;
            }
            let pieces = query::clips(tx.stage(), &track).into_iter();
            let pieces = pieces.filter(|c| c.place.start() >= start && c.place.end() <= end);
            for piece in pieces.collect::<Vec<_>>() {
                let own = &piece.place;
                let middle = own.start() + Time(own.duration().0 / 2);
                let at = own.clip_time(middle);
                let of = inner.iter().rev().find(|c| c.place.contains(at));
                let Some((of, source)) = of.and_then(|c| Some((c, c.source.clone()?))) else {
                    delete(tx, &piece.path)?;
                    continue;
                };
                let one = ReplaceParams {
                    clips: vec![piece.path.clone()],
                    source,
                    shows: of.place.clip_time(own.clip_time(own.start())),
                    at: Some(own.start()),
                    linked: false,
                };
                ReplaceSource.run(tx, one)?;
                link(tx, &piece.path, clip.link.as_deref())?;
                if of.place.speed != 100.0 || of.place.reverse {
                    let now = query::clip(tx.stage(), &piece.path, 0);
                    let Some(now) = now.map(|c| c.place) else {
                        continue;
                    };
                    let both = Place {
                        speed: now.speed * of.place.speed / 100.0,
                        reverse: now.reverse != of.place.reverse,
                        ..now
                    };
                    place(tx, &piece.path, &both, &now)?;
                }
                out.push(piece.path);
            }
        }
        Ok(Edited {
            clips: out,
            by: None,
        })
    }
}

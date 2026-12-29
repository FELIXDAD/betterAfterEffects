//! Clips of a sequence in one of their own: moved there and shown in their place (Nest), or
//! copied (Make Subsequence).

use std::collections::{BTreeMap, BTreeSet};

use bae_model::{Command, CommandError, ModelError, PrimPath, PrimType, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::{add_tracks, child, edit, first, free_name, sequence_with, yes};
use crate::draft::{Draft, Plan, Step};
use crate::edits::{Put, Way};
use crate::place::Place;
use crate::query::{self, Clip, TrackKind};
use crate::timeline::Timeline;
use crate::write::{create, move_to, set};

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
        let timeline = sequence_with(tx.stage(), first(&p.clips)?)?;
        let chosen = Draft::new(tx.stage(), &timeline).chosen(&p.clips, p.linked)?;
        let clips: Vec<_> = chosen
            .iter()
            .map(|at| (at.0, timeline.clip_at(*at).clone()))
            .collect();
        let starts = clips.iter().map(|(_, c)| c.place.start());
        let start = starts.min().unwrap_or_default();
        let ends = clips.iter().map(|(_, c)| c.place.end());
        let end = ends.max().unwrap_or_default();
        let Beside {
            sequence: nest,
            goes,
            shows,
        } = beside(tx, &timeline, &clips, p.name)?;
        for (track, clip) in &clips {
            let to = child(&goes[track], clip.path.name())?;
            move_to(tx, &clip.path, &to)?;
            set(tx, &to, "anchor", Value::Time(clip.place.anchor - start))?;
        }
        let on = |kind| shows.iter().find(|(k, _)| *k == kind).map(|(_, p)| p);
        let made = edit(tx, &timeline.sequence.path, |draft| {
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

/// A new sequence for clips of another one.
struct Beside {
    sequence: PrimPath,
    /// Which of its tracks what is on a track goes to.
    goes: BTreeMap<usize, PrimPath>,
    /// The lowest track of each kind they were on.
    shows: Vec<(TrackKind, PrimPath)>,
}

/// A sequence with the same settings next to that one, and as many tracks as the clips are on,
/// from the lowest of them up.
fn beside(
    tx: &mut Transaction<'_>,
    timeline: &Timeline,
    clips: &[(usize, Clip)],
    name: String,
) -> Result<Beside, CommandError> {
    let of = &timeline.sequence.path;
    let parent = of.parent().ok_or(ModelError::RootNotEditable)?;
    let sequence = child(&parent, &free_name(tx, &parent, &name))?;
    create(tx, &sequence, PrimType::SEQUENCE, None)?;
    let own = tx.stage().prim(of);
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
    set(tx, &sequence, "name", Value::String(name))?;
    for (attr, value) in settings {
        set(tx, &sequence, attr, value)?;
    }
    let (mut goes, mut shows) = (BTreeMap::new(), Vec::new());
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let info = |t: &usize| &timeline.tracks[*t].info;
        let used = clips.iter().map(|(t, _)| *t);
        let used: BTreeSet<usize> = used.filter(|t| info(t).kind == kind).collect();
        let (Some(low), Some(high)) = (used.first(), used.last()) else {
            continue;
        };
        let count = info(high).number - info(low).number + 1;
        let new = add_tracks(tx, &sequence, kind, count as u32, None)?;
        let to = |t: &usize| new[info(t).number - info(low).number].clone();
        goes.extend(used.iter().map(|t| (*t, to(t))));
        shows.push((kind, info(low).path.clone()));
    }
    Ok(Beside {
        sequence,
        goes,
        shows,
    })
}

pub struct Subsequence;

#[derive(Deserialize, JsonSchema)]
pub struct SubsequenceParams {
    pub clips: Vec<PrimPath>,
    pub name: String,
    /// Only what of them lies between these two times.
    pub range: Option<[Time; 2]>,
}

impl Command for Subsequence {
    type Params = SubsequenceParams;
    type Output = Nested;
    const ID: &'static str = "sequence.from_clips";
    const TITLE: &'static str = "Make Subsequence";
    const DESCRIPTION: &'static str = "A new sequence with copies of clips, or of a part of them: the same settings, tracks and distances. The clips themselves stay as they are.";

    fn run(&self, tx: &mut Transaction<'_>, p: SubsequenceParams) -> Result<Nested, CommandError> {
        let timeline = sequence_with(tx.stage(), first(&p.clips)?)?;
        let [from, to] = p.range.unwrap_or([Time::ZERO, Time::MAX]);
        let part = |clip: &Clip| {
            let (start, end) = (clip.place.start().max(from), clip.place.end().min(to));
            (start < end).then(|| clip.place.from(start).until(end))
        };
        let own = p.clips.iter().filter_map(|c| timeline.clip(c));
        let own = own.filter_map(|(track, c)| Some((track, c.clone(), part(c)?)));
        let own: Vec<(usize, Clip, Place)> = own.collect();
        let start = own.iter().map(|(_, _, place)| place.start()).min();
        let Some(start) = start.map(|s| if p.range.is_some() { from } else { s }) else {
            return Err(CommandError::Failed("There is no clip in it".into()));
        };
        let clips: Vec<_> = own.iter().map(|(t, c, _)| (*t, c.clone())).collect();
        let Beside { sequence, goes, .. } = beside(tx, &timeline, &clips, p.name)?;
        let mut steps = Vec::with_capacity(own.len());
        let mut made = Vec::with_capacity(own.len());
        for (track, clip, place) in own {
            let to = child(&goes[&track], clip.path.name())?;
            // (A transition is at an end of the clip: it goes with that.)
            let cut = [
                (place.head != clip.place.head, query::TRANSITION_IN),
                (place.tail != clip.place.tail, query::TRANSITION_OUT),
            ];
            let without = cut.into_iter().filter(|c| c.0).map(|c| c.1).collect();
            steps.push(Step::Copy {
                clip: clip.path,
                to: to.clone(),
                place: place.moved(-start),
                link: clip.link,
                without,
            });
            made.push(to);
        }
        Plan { steps }.write(tx)?;
        Ok(Nested {
            sequence,
            clips: made,
        })
    }
}

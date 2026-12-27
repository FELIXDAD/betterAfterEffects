//! Clips that are copied and pasted: all a clip has goes along, with its keyframes, effects and
//! transitions, into the same sequence or another one of the project.

use std::collections::BTreeMap;

use bae_model::{Command, CommandError, Op, PrimPath, PrimTree, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::{Edited, add_tracks, edit_with};
use crate::draft::{Draft, Refused, refuse};
use crate::edits::Way;
use crate::graphics;
use crate::groups::regroup;
use crate::place::Place;
use crate::query::{self, Clip, TRANSITION_IN, TRANSITION_OUT, TrackKind, Transition};
use crate::timeline::Timeline;
use crate::write::{tree, usual};

/// What the draft of a clip says itself: the rest is written after it.
const OF_ITS_PLACE: [&str; 8] = [
    "source",
    "anchor",
    "anchor_source",
    "head",
    "tail",
    "speed",
    "reverse",
    "link",
];

/// A clip that was copied.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Copied {
    /// The tracks it can be on: video, audio or caption.
    pub kind: String,
    /// How many tracks above the lowest one of that kind something was copied from.
    pub up: usize,
    /// How much later than the first of them it begins.
    pub after: Time,
    /// The clip with all below it.
    pub clip: PrimTree,
}

impl Copied {
    /// How long it is in a sequence.
    pub fn duration(&self) -> Time {
        place_in(&self.clip).duration()
    }
}

/// `clips` of a sequence, to be pasted.
pub fn copied(stage: &Stage, timeline: &Timeline, clips: &[PrimPath]) -> Vec<Copied> {
    let all = clips.iter().filter_map(|path| {
        let (track, clip) = timeline.clip(path)?;
        let info = &timeline.tracks[track].info;
        Some((info.kind, info.number, clip.place.start(), path))
    });
    let mut all: Vec<_> = all.collect();
    all.sort_by_key(|(_, number, start, _)| (*start, *number));
    let Some(first) = all.first().map(|(_, _, start, _)| *start) else {
        return Vec::new();
    };
    let lowest = |kind: TrackKind| {
        let own = all.iter().filter(|c| c.0 == kind);
        own.map(|c| c.1).min().unwrap_or(1)
    };
    let of = all.iter().map(|(kind, number, start, path)| {
        let mut clip = tree(stage, path);
        // (A transition over a cut goes along with both clips of it only: PR-TIMELINE-054.)
        let cut = cuts(timeline, path, clips);
        clip.children.retain(|c| !cut.contains(&c.name.as_str()));
        Copied {
            kind: kind.as_str().to_owned(),
            up: number - lowest(*kind),
            after: *start - first,
            clip,
        }
    });
    of.collect()
}

/// The transitions of a clip that are half another one's, which is not among `clips`.
fn cuts(timeline: &Timeline, clip: &PrimPath, clips: &[PrimPath]) -> Vec<&'static str> {
    let Some((track, own)) = timeline.clip(clip) else {
        return Vec::new();
    };
    let all = timeline.tracks[track].clips();
    let alone = |there: &dyn Fn(&Clip) -> bool| {
        let other = all.iter().find(|c| there(c));
        other.is_some_and(|c| !clips.contains(&c.path))
    };
    let mut out = Vec::new();
    let both = |t: &Option<Transition>| t.as_ref().is_some_and(|t| t.both);
    if both(&own.transition_in) && alone(&|c| c.place.end() == own.place.start()) {
        out.push(TRANSITION_IN);
    }
    if both(&own.transition_out) && alone(&|c| c.place.start() == own.place.end()) {
        out.push(TRANSITION_OUT);
    }
    out
}

/// Where a clip was that is no longer there.
pub(crate) fn place_in(clip: &PrimTree) -> Place {
    let value = |attr: &str| clip.spec.attrs.get(attr)?.value.as_ref();
    let time = |attr: &str| value(attr).and_then(Value::as_time);
    let usual = usual();
    let speed = value("speed").and_then(Value::as_f64);
    Place {
        anchor: time("anchor").unwrap_or(usual.anchor),
        anchor_source: time("anchor_source").unwrap_or(usual.anchor_source),
        head: time("head").unwrap_or(usual.head),
        tail: time("tail").unwrap_or(usual.tail),
        speed: speed.filter(|s| *s > 0.0).unwrap_or(usual.speed),
        reverse: value("reverse").and_then(Value::as_bool).unwrap_or(false),
    }
}

/// One that is pasted, and what it is on.
struct Guest {
    track: usize,
    source: Option<PrimPath>,
    place: Place,
    link: Option<String>,
}

impl Draft<'_> {
    /// Puts them on their tracks; the paths they have there.
    fn paste(
        &mut self,
        guests: Vec<Guest>,
        way: Way,
        sync_lock: bool,
    ) -> Result<Vec<PrimPath>, Refused> {
        for g in &guests {
            self.unlocked(g.track)?;
        }
        let starts = guests.iter().map(|g| g.place.start());
        let ends = guests.iter().map(|g| g.place.end());
        if let (Way::Insert, Some(from), Some(to)) = (way, starts.min(), ends.max()) {
            let tracks: Vec<usize> = guests.iter().map(|g| g.track).collect();
            let along = self.in_sync(&tracks, sync_lock);
            self.open(&along, from, to - from);
        }
        let mut links: BTreeMap<String, String> = BTreeMap::new();
        let mut goes: BTreeMap<usize, Vec<_>> = BTreeMap::new();
        let mut out = Vec::new();
        for g in guests {
            // (What is linked stays so, but not with what it was copied from.)
            let link = g
                .link
                .map(|l| links.entry(l).or_insert_with(|| self.link()).clone());
            let piece = self.new_clip(g.source.as_ref(), g.place, link);
            out.push(self.path(g.track, &piece));
            goes.entry(g.track).or_default().push(piece);
        }
        for (track, pieces) in goes {
            self.cover(track, pieces);
        }
        Ok(out)
    }
}

pub struct PasteClips;

#[derive(Deserialize, JsonSchema)]
pub struct PasteParams {
    pub sequence: PrimPath,
    /// Where the first of them begins.
    pub at: Time,
    pub clips: Vec<Copied>,
    /// The track for the lowest picture; the lowest one when left out.
    pub video: Option<PrimPath>,
    /// The track for the first sound; the first one when left out.
    pub audio: Option<PrimPath>,
    /// The same for captions.
    pub caption: Option<PrimPath>,
    #[serde(default)]
    pub mode: Way,
    /// insert: tracks with their sync lock on move along.
    #[serde(default = "yes")]
    pub sync_lock: bool,
    /// The markers of the sequence go along (Ripple Sequence Markers).
    #[serde(default = "yes")]
    pub markers: bool,
}

fn yes() -> bool {
    true
}

impl Command for PasteClips {
    type Params = PasteParams;
    type Output = Edited;
    const ID: &'static str = "clip.paste";
    const TITLE: &'static str = "Paste Clips";
    const DESCRIPTION: &'static str = "Put clips that were copied into a sequence, with their keyframes, effects and transitions. Tracks that are missing above are made.";

    fn run(&self, tx: &mut Transaction<'_>, p: PasteParams) -> Result<Edited, CommandError> {
        let failed = |e: String| CommandError::Failed(e);
        let mut wanted = Vec::new();
        for c in &p.clips {
            let kind = TrackKind::parse(&c.kind).filter(|k| *k != TrackKind::Master);
            let kind = kind.ok_or_else(|| failed(format!("no tracks of {}", c.kind)))?;
            let source = c
                .clip
                .spec
                .attrs
                .get("source")
                .and_then(|a| a.value.as_ref());
            let source = source.and_then(Value::as_prim_ref).cloned();
            if kind == TrackKind::Caption {
                wanted.push((kind, None));
                continue;
            }
            let known = source.filter(|s| tx.stage().has_prim(s));
            let source = known.ok_or_else(|| failed("its source is not in this project".into()))?;
            if query::shows(tx.stage(), &source, &p.sequence) {
                return Err(failed("the sequence would show itself".into()));
            }
            wanted.push((kind, Some(source)));
        }
        if wanted.is_empty() {
            return Err(failed("no clip".into()));
        }
        // From which track on, and those that are missing.
        let mut first: BTreeMap<&str, usize> = BTreeMap::new();
        let tracks = [
            (TrackKind::Video, &p.video),
            (TrackKind::Audio, &p.audio),
            (TrackKind::Caption, &p.caption),
        ];
        for (kind, own) in tracks {
            let there = query::tracks(tx.stage(), &p.sequence);
            let there: Vec<_> = there.into_iter().filter(|t| t.kind == kind).collect();
            let from = match own {
                None => 0,
                Some(own) => there.iter().position(|t| t.path == *own).ok_or_else(|| {
                    failed(format!("{own} is not a {} track of it", kind.as_str()))
                })?,
            };
            first.insert(kind.as_str(), from);
            let all = p.clips.iter().filter(|c| c.kind == kind.as_str());
            let needed = all.map(|c| from + c.up + 1).max().unwrap_or(0);
            if needed > there.len() {
                let more = (needed - there.len()) as u32;
                add_tracks(tx, &p.sequence, kind, more, None)?;
            }
        }
        let clips = edit_with(tx, &p.sequence, p.markers, |draft| {
            let at = draft.snap(p.at).max(Time::ZERO);
            let tracks = &draft.timeline().tracks;
            let mut guests = Vec::new();
            for (c, (kind, source)) in p.clips.iter().zip(wanted) {
                let number = first.get(kind.as_str()).copied().unwrap_or(0) + c.up + 1;
                let track = tracks
                    .iter()
                    .position(|t| t.info.kind == kind && t.info.number == number);
                let Some(track) = track else {
                    return refuse("there is no track to put it on");
                };
                let place = place_in(&c.clip);
                let link = c.clip.spec.attrs.get("link").and_then(|a| a.value.as_ref());
                let link = link.and_then(Value::as_str).filter(|l| !l.is_empty());
                guests.push(Guest {
                    track,
                    source,
                    place: place.moved(at + c.after - place.start()),
                    link: link.map(str::to_owned),
                });
            }
            draft.paste(guests, p.mode, p.sync_lock)
        })?;
        for (path, c) in clips.iter().zip(&p.clips) {
            for (attr, spec) in &c.clip.spec.attrs {
                if OF_ITS_PLACE.contains(&attr.as_str()) {
                    continue;
                }
                tx.apply(Op::SetAttr {
                    path: path.clone(),
                    attr: attr.to_string(),
                    spec: Some(spec.clone()),
                })?;
            }
            for child in &c.clip.children {
                tx.apply(Op::RestorePrim {
                    path: path
                        .child(&child.name)
                        .map_err(bae_model::ModelError::from)?,
                    tree: child.clone(),
                    index: None,
                })?;
            }
        }
        regroup(tx, &clips)?;
        graphics::apart(tx, &clips)?;
        Ok(Edited { clips, by: None })
    }
}

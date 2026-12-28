//! An edit worked out without writing it: a [`Draft`] is the sequence as it
//! would be, [`Draft::plan`] what has to be written for that. While something
//! is dragged the timeline shows [`Plan::on`] of it; a command writes the same
//! plan down ([`Plan::write`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use bae_model::{PrimPath, Stage, Time};

use crate::place::{Place, nearest_frame};
use crate::query::{self, Clip, Hold, TRANSITION_IN, TRANSITION_OUT, TrackKind};
use crate::timeline::{Timeline, Track};

/// Why an edit is not possible, for people to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

pub(crate) fn refuse<T>(why: impl Into<String>) -> Result<T, Refused> {
    Err(Refused(why.into()))
}

/// Something to write. Paths are those before the edit.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Only the numbers that are different are written.
    Place {
        clip: PrimPath,
        place: Place,
    },
    /// To another track, under its name.
    Track {
        clip: PrimPath,
        to: PrimPath,
    },
    Link {
        clip: PrimPath,
        link: Option<String>,
    },
    /// A transition ([`TRANSITION_IN`], [`TRANSITION_OUT`]) goes.
    Cut {
        clip: PrimPath,
        transition: &'static str,
    },
    Delete {
        clip: PrimPath,
    },
    /// Another one with all it has, but for `without`.
    Copy {
        clip: PrimPath,
        to: PrimPath,
        place: Place,
        link: Option<String>,
        without: Vec<&'static str>,
    },
    New {
        clip: PrimPath,
        /// None: a caption.
        source: Option<PrimPath>,
        place: Place,
        link: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
}

/// A clip in a draft.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    /// The one it is or was copied from: its track and place there.
    pub of: Option<(usize, usize)>,
    /// Of a new prim: its name, and the source of one that is no copy.
    new: Option<(String, Option<PrimPath>)>,
    pub place: Place,
    pub link: Option<String>,
    pub has_in: bool,
    pub has_out: bool,
}

/// A sequence as it would be.
pub struct Draft<'t> {
    stage: &'t Stage,
    timeline: &'t Timeline,
    /// By track; `None`: nothing changed there.
    tracks: Vec<Option<Vec<Piece>>>,
    names: Option<HashSet<String>>,
    links: usize,
    /// The links of later halves, by the link of the clip and where it was cut:
    /// a picture and its sound that are cut together stay together.
    halves: HashMap<(String, Time), String>,
    /// What rippled, in turn: from when on, and by how much.
    ripples: Vec<(Time, Time)>,
}

/// Which end of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    In,
    Out,
}

impl<'t> Draft<'t> {
    pub fn new(stage: &'t Stage, timeline: &'t Timeline) -> Self {
        Draft {
            stage,
            timeline,
            tracks: vec![None; timeline.tracks.len()],
            names: None,
            links: 0,
            halves: HashMap::new(),
            ripples: Vec::new(),
        }
    }

    pub fn timeline(&self) -> &'t Timeline {
        self.timeline
    }

    pub(crate) fn track(&self, path: &PrimPath) -> Result<usize, Refused> {
        let found = self
            .timeline
            .tracks
            .iter()
            .position(|t| t.info.path == *path);
        found.map_or_else(
            || refuse(format!("{path} is not a track of the sequence")),
            Ok,
        )
    }

    /// An error for a track that must not be edited.
    pub(crate) fn unlocked(&self, track: usize) -> Result<(), Refused> {
        let info = &self.timeline.tracks[track].info;
        if info.locked {
            return refuse(format!("track {} is locked", label(info.kind, info.number)));
        }
        Ok(())
    }

    /// The clips of a track, to be changed.
    pub(crate) fn pieces(&mut self, track: usize) -> &mut Vec<Piece> {
        let own = &self.timeline.tracks[track];
        self.tracks[track].get_or_insert_with(|| {
            let all = own.clips().iter().enumerate();
            all.map(|(i, c)| Piece::of(c, (track, i))).collect()
        })
    }

    /// Where a clip of the timeline is in the draft (`None`: it is gone).
    pub(crate) fn find(&mut self, clip: (usize, usize)) -> Option<(usize, usize)> {
        let is = |p: &Piece| p.of == Some(clip) && p.new.is_none();
        let own = self.pieces(clip.0).iter().position(is);
        if let Some(i) = own {
            return Some((clip.0, i));
        }
        let mut tracks = self.tracks.iter().enumerate();
        tracks.find_map(|(t, pieces)| Some((t, pieces.as_ref()?.iter().position(is)?)))
    }

    /// The clips and, when `linked`, those they are linked with, each once:
    /// their tracks and places. None of a locked track.
    pub(crate) fn chosen(
        &self,
        clips: &[PrimPath],
        linked: bool,
    ) -> Result<Vec<(usize, usize)>, Refused> {
        let mut out = Vec::new();
        let (mut seen, mut links) = (HashSet::new(), HashSet::new());
        for path in clips {
            let Some(at) = self.timeline.place_of(path) else {
                return refuse(format!("{path} is not a clip of the sequence"));
            };
            if seen.insert(at) {
                out.push(at);
                links.extend(self.timeline.clip_at(at).link.as_deref());
            }
        }
        if linked && !links.is_empty() {
            for (t, track) in self.timeline.tracks.iter().enumerate() {
                for (i, c) in track.clips().iter().enumerate() {
                    let one = c.link.as_deref().is_some_and(|l| links.contains(l));
                    if one && seen.insert((t, i)) {
                        out.push((t, i));
                    }
                }
            }
        }
        for (track, _) in &out {
            self.unlocked(*track)?;
        }
        Ok(out)
    }

    /// The tracks an edit of some tracks moves along: those with their sync
    /// lock on, and none that is locked.
    pub(crate) fn in_sync(&self, with: &[usize], sync_lock: bool) -> Vec<usize> {
        let all = self.timeline.tracks.iter().enumerate();
        let along = |(i, t): &(usize, &Track)| {
            with.contains(i) || sync_lock && t.info.sync_lock && !t.info.locked
        };
        all.filter(along).map(|(i, _)| i).collect()
    }

    pub(crate) fn snap(&self, t: Time) -> Time {
        nearest_frame(self.timeline.sequence.frame_rate, t)
    }

    /// A name no clip of the sequence has, so that it can go to any track.
    pub(crate) fn name(&mut self) -> String {
        let timeline = self.timeline;
        let names = self.names.get_or_insert_with(|| {
            let names = timeline.clips().map(|(_, c)| c.path.name().to_owned());
            names.collect()
        });
        let tag = self
            .stage
            .name_tag()
            .map(|t| format!("_{t}"))
            .unwrap_or_default();
        let mut n = names.len();
        loop {
            n += 1;
            let name = format!("clip_{n}{tag}");
            if names.insert(name.clone()) {
                return name;
            }
        }
    }

    /// A link nothing in the sequence has.
    pub(crate) fn link(&mut self) -> String {
        let used: HashSet<&str> = self
            .timeline
            .clips()
            .filter_map(|(_, c)| c.link.as_deref())
            .collect();
        let tag = self
            .stage
            .name_tag()
            .map(|t| format!("_{t}"))
            .unwrap_or_default();
        loop {
            self.links += 1;
            let link = format!("link_{}{tag}", used.len() + self.links);
            if !used.contains(link.as_str()) {
                return link;
            }
        }
    }

    /// How much earlier and later an end of a clip can go before its source has
    /// no more (`None`: as far as one likes).
    pub(crate) fn reach(&self, clip: (usize, usize), edge: Edge) -> (Option<Time>, Option<Time>) {
        let clip = self.timeline.clip_at(clip);
        let source = clip
            .source
            .as_ref()
            .and_then(|s| query::source(self.stage, s));
        let Some((first, last)) = source.and_then(|s| s.reach()) else {
            return (None, None);
        };
        // (One frame has no end, and what is remapped where its keyframes are.)
        if matches!(clip.hold, Some(Hold::At(_))) || clip.remapped && clip.course.is_none() {
            return (None, None);
        }
        let own = clip.course.as_ref().map(|c| c.reach());
        let (first, last) = own.unwrap_or((first, last));
        let place = &clip.place;
        // (Backwards the first moment it shows is a frame of the sequence before
        // the last one there is.)
        let back = match place.reverse {
            true => self.timeline.sequence.frame_rate.frame_duration(),
            false => Time::ZERO,
        };
        let [begin, end] = [first - back, last - back].map(|t| place.time_of(t));
        let (first, last) = (begin.min(end), begin.max(end));
        match edge {
            Edge::In => (Some(first - place.start()), None),
            Edge::Out => (None, Some(last - place.end())),
        }
    }

    /// Nothing of the track is left between two times; what goes on beyond
    /// them stays there.
    pub(crate) fn clear(&mut self, track: usize, from: Time, to: Time) {
        self.split(track, from);
        self.split(track, to);
        self.pieces(track)
            .retain(|p| p.place.start() >= to || p.place.end() <= from);
    }

    /// Cuts the clip that goes over `t` in two; whether there is one.
    pub(crate) fn split(&mut self, track: usize, t: Time) -> bool {
        let over = |p: &Piece| p.place.start() < t && t < p.place.end();
        let Some(i) = self.pieces(track).iter().position(over) else {
            return false;
        };
        let name = self.name();
        let link = self.pieces(track)[i].link.clone().map(|link| {
            let known = self.halves.get(&(link.clone(), t)).cloned();
            known.unwrap_or_else(|| {
                let new = self.link();
                self.halves.insert((link, t), new.clone());
                new
            })
        });
        let left = &mut self.pieces(track)[i];
        let mut right = left.clone();
        right.link = link;
        // The same clip, from there on: its keyframes need no change.
        right.place = left.place.from(t);
        right.has_in = false;
        let source = left.new.take();
        right.new = Some((name, source.as_ref().and_then(|(_, s)| s.clone())));
        left.new = source;
        left.place = left.place.until(t);
        left.has_out = false;
        self.pieces(track).insert(i + 1, right);
        true
    }

    /// Everything of a track from `t` on goes `by` later (or earlier).
    pub(crate) fn shift(&mut self, track: usize, t: Time, by: Time) {
        for p in self.pieces(track) {
            if p.place.start() >= t {
                p.place = p.place.moved(by);
            }
        }
    }

    /// The markers of the sequence are to go along from `t` on.
    pub(crate) fn rippled(&mut self, t: Time, by: Time) {
        self.ripples.push((t, by));
    }

    /// Where something at `t` is that is on no track. What was in a part that went stays
    /// (PR-TIMELINE-305 and 306).
    pub fn goes_to(&self, t: Time) -> Time {
        let on = |t: Time, (from, by): &(Time, Time)| if t >= *from { t + *by } else { t };
        self.ripples.iter().fold(t, on)
    }

    /// Makes room of `long` at `t` on the tracks.
    pub(crate) fn open(&mut self, tracks: &[usize], t: Time, long: Time) {
        self.rippled(t, long);
        for track in tracks {
            self.split(*track, t);
            self.shift(*track, t, long);
        }
    }

    /// Closes gaps, each a track and from when to when: what follows moves up
    /// on all of them by the same, as far as each has room, and so stays in
    /// step. How far that is. (What another track has from the beginning of the
    /// gap on, or from before, stays where it is.)
    pub(crate) fn close(&mut self, gaps: &[(usize, Time, Time)]) -> Time {
        let mut by = Time::MAX;
        for (track, from, to) in gaps {
            let (mut ends, mut begins) = (*from, None);
            for p in self.pieces(*track).iter() {
                if p.place.start() <= *from {
                    ends = ends.max(p.place.end());
                } else {
                    let start = p.place.start();
                    begins = Some(begins.map_or(start, |b: Time| b.min(start)));
                }
            }
            by = by.min(*to - *from);
            if let Some(begins) = begins {
                by = by.min(begins - ends);
            }
        }
        if gaps.is_empty() || by <= Time::ZERO {
            return Time::ZERO;
        }
        for (track, from, _) in gaps {
            for p in self.pieces(*track) {
                if p.place.start() > *from {
                    p.place = p.place.moved(-by);
                }
            }
        }
        self.rippled(gaps[0].2, -by);
        by
    }

    /// Puts a piece on a track that has room for it.
    pub(crate) fn put(&mut self, track: usize, piece: Piece) {
        let pieces = self.pieces(track);
        let at = pieces.partition_point(|p| p.place.start() < piece.place.start());
        pieces.insert(at, piece);
    }

    /// Puts pieces on a track over what is there. They do not lie over each
    /// other.
    pub(crate) fn cover(&mut self, track: usize, mut pieces: Vec<Piece>) {
        pieces.sort_by_key(|p| p.place.start());
        // (What follows each other is cleared at once.)
        let mut ranges: Vec<(Time, Time)> = Vec::new();
        for p in &pieces {
            let (start, end) = (p.place.start(), p.place.end());
            match ranges.last_mut() {
                Some(last) if last.1 == start => last.1 = end,
                _ => ranges.push((start, end)),
            }
        }
        for (from, to) in ranges {
            self.clear(track, from, to);
        }
        let own = self.pieces(track);
        own.append(&mut pieces);
        own.sort_by_key(|p| p.place.start());
    }

    /// Takes clips off their tracks, in this order. Each is there.
    pub(crate) fn take(&mut self, clips: &[(usize, usize)]) -> Vec<Piece> {
        let mut order: HashMap<(usize, usize), usize> =
            clips.iter().enumerate().map(|(i, c)| (*c, i)).collect();
        let mut out: Vec<Option<Piece>> = vec![None; clips.len()];
        let tracks: BTreeSet<usize> = clips.iter().map(|c| c.0).collect();
        for track in tracks {
            let own = self.pieces(track);
            let mut stay = Vec::with_capacity(own.len());
            for piece in own.drain(..) {
                let asked = piece.of.filter(|_| piece.new.is_none());
                match asked.and_then(|of| order.remove(&of)) {
                    Some(i) => out[i] = Some(piece),
                    None => stay.push(piece),
                }
            }
            *own = stay;
        }
        out.into_iter().flatten().collect()
    }

    /// A new clip of a source, or a caption, not yet on a track.
    pub(crate) fn new_clip(
        &mut self,
        source: Option<&PrimPath>,
        place: Place,
        link: Option<String>,
    ) -> Piece {
        Piece {
            of: None,
            new: Some((self.name(), source.cloned())),
            place,
            link,
            has_in: false,
            has_out: false,
        }
    }

    /// Another one of a clip, with all it has.
    pub(crate) fn copy(&mut self, clip: (usize, usize), link: Option<String>) -> Piece {
        let mut piece = Piece::of(self.timeline.clip_at(clip), clip);
        piece.new = Some((self.name(), None));
        piece.link = link;
        piece
    }

    /// The path a piece will have.
    pub(crate) fn path(&self, track: usize, piece: &Piece) -> PrimPath {
        let track = &self.timeline.tracks[track].info.path;
        let name = match (&piece.new, piece.of) {
            (Some((name, _)), _) => name,
            (None, Some(of)) => self.timeline.clip_at(of).path.name(),
            (None, None) => unreachable!("a piece is of a clip or new"),
        };
        track.child(name).expect("a clip's name")
    }

    /// What has to be written.
    pub fn plan(&self) -> Plan {
        // What comes is first: a copy is made of what its clip was.
        let (mut goes, mut stays, mut comes) = (Vec::new(), Vec::new(), Vec::new());
        let mut left: HashMap<(usize, usize), usize> = HashMap::new();
        for (track, pieces) in self.tracks.iter().enumerate() {
            for p in pieces.iter().flatten() {
                if let (Some(of), None) = (p.of, &p.new) {
                    left.insert(of, track);
                }
            }
        }
        for (track, pieces) in self.tracks.iter().enumerate() {
            let Some(pieces) = pieces else { continue };
            for (i, clip) in self.timeline.tracks[track].clips().iter().enumerate() {
                if !left.contains_key(&(track, i)) {
                    goes.push(Step::Delete {
                        clip: clip.path.clone(),
                    });
                }
            }
            let own = &self.timeline.tracks[track].info.path;
            for p in pieces {
                let was = p.of.map(|of| self.timeline.clip_at(of));
                match (&p.new, was) {
                    (Some((_, source)), None) => comes.push(Step::New {
                        clip: self.path(track, p),
                        source: source.clone(),
                        place: p.place,
                        link: p.link.clone(),
                    }),
                    (Some(_), Some(was)) => {
                        let gone = [(p.has_in, TRANSITION_IN), (p.has_out, TRANSITION_OUT)];
                        let without = gone.into_iter().filter(|(has, _)| !has).map(|(_, n)| n);
                        comes.push(Step::Copy {
                            clip: was.path.clone(),
                            to: self.path(track, p),
                            place: p.place,
                            link: p.link.clone(),
                            without: without.collect(),
                        });
                    }
                    (None, Some(was)) => {
                        let clip = || was.path.clone();
                        if p.place != was.place {
                            stays.push(Step::Place {
                                clip: clip(),
                                place: p.place,
                            });
                        }
                        if p.link != was.link {
                            stays.push(Step::Link {
                                clip: clip(),
                                link: p.link.clone(),
                            });
                        }
                        if was.transition_in.is_some() && !p.has_in {
                            stays.push(Step::Cut {
                                clip: clip(),
                                transition: TRANSITION_IN,
                            });
                        }
                        if was.transition_out.is_some() && !p.has_out {
                            stays.push(Step::Cut {
                                clip: clip(),
                                transition: TRANSITION_OUT,
                            });
                        }
                        if p.of.map(|of| of.0) != Some(track) {
                            stays.push(Step::Track {
                                clip: clip(),
                                to: own.clone(),
                            });
                        }
                    }
                    (None, None) => unreachable!("of nothing"),
                }
            }
        }
        comes.append(&mut goes);
        comes.append(&mut stays);
        Plan { steps: comes }
    }
}

impl Piece {
    fn of(clip: &Clip, at: (usize, usize)) -> Self {
        Piece {
            of: Some(at),
            new: None,
            place: clip.place,
            link: clip.link.clone(),
            has_in: clip.transition_in.is_some(),
            has_out: clip.transition_out.is_some(),
        }
    }
}

pub(crate) fn label(kind: TrackKind, number: usize) -> String {
    let letter = match kind {
        TrackKind::Video => "V",
        TrackKind::Audio => "A",
        TrackKind::Caption => "C",
        TrackKind::Submix => "S",
        TrackKind::Master => return "Mix".to_owned(),
    };
    format!("{letter}{number}")
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The timeline as it is with this written down.
    #[must_use]
    pub fn on(&self, timeline: &Timeline) -> Timeline {
        // (Emptied places stay until the end, so that the others keep theirs.)
        // With each track's: the order of the next one that comes.
        type Slots = (Vec<Option<Clip>>, usize);
        let mut tracks: BTreeMap<usize, Slots> = BTreeMap::new();
        let track = |path: Option<&PrimPath>| {
            let mut all = timeline.tracks.iter();
            all.position(|t| Some(&t.info.path) == path)
        };
        let clips = |t: usize| -> Slots {
            let clips = timeline.tracks[t].clips();
            let next = clips.iter().map(|c| c.order + 1).max().unwrap_or(0);
            (clips.iter().cloned().map(Some).collect(), next)
        };
        for step in &self.steps {
            let (path, new) = match step {
                Step::Place { clip, .. }
                | Step::Track { clip, .. }
                | Step::Link { clip, .. }
                | Step::Cut { clip, .. }
                | Step::Delete { clip } => (clip, None),
                Step::Copy {
                    clip,
                    to,
                    place,
                    link,
                    without,
                } => {
                    let Some((_, of)) = timeline.clip(clip) else {
                        continue;
                    };
                    (to, Some(of.copied(to, *place, link.clone(), without)))
                }
                Step::New {
                    clip,
                    source,
                    place,
                    link,
                } => {
                    let new = Clip::new(clip.clone(), clip.clone(), *place);
                    (
                        clip,
                        Some(Clip {
                            source: source.clone(),
                            link: link.clone(),
                            ..new
                        }),
                    )
                }
            };
            if let Some(mut new) = new {
                if let Some(t) = track(path.parent().as_ref()) {
                    let own = tracks.entry(t).or_insert_with(|| clips(t));
                    new.order = own.1;
                    own.1 += 1;
                    own.0.push(Some(new));
                }
                continue;
            }
            let Some((t, i)) = timeline.place_of(path) else {
                continue;
            };
            let (own, _) = tracks.entry(t).or_insert_with(|| clips(t));
            let Some(clip) = &mut own[i] else { continue };
            match step {
                Step::Place { place, .. } => clip.place = *place,
                Step::Link { link, .. } => clip.link.clone_from(link),
                Step::Cut { transition, .. } if *transition == TRANSITION_IN => {
                    clip.transition_in = None;
                }
                Step::Cut { .. } => clip.transition_out = None,
                Step::Delete { .. } => own[i] = None,
                Step::Track { to, .. } => {
                    let (Some(clip), Some(t)) = (own[i].take(), track(Some(to))) else {
                        continue;
                    };
                    let path = to.child(clip.path.name()).expect("a clip's name");
                    let own = tracks.entry(t).or_insert_with(|| clips(t));
                    let order = own.1;
                    own.1 += 1;
                    own.0.push(Some(Clip {
                        order,
                        ..clip.at(&path)
                    }));
                }
                Step::Copy { .. } | Step::New { .. } => unreachable!("done above"),
            }
        }
        let tracks = tracks.into_iter();
        timeline.with_tracks(
            tracks
                .map(|(t, c)| (t, c.0.into_iter().flatten().collect()))
                .collect(),
        )
    }
}

impl Clip {
    /// The same under another path.
    fn at(mut self, path: &PrimPath) -> Self {
        for t in [&mut self.transition_in, &mut self.transition_out]
            .into_iter()
            .flatten()
        {
            t.path = path.child(t.path.name()).expect("a transition's name");
        }
        self.path = path.clone();
        self
    }

    fn copied(&self, to: &PrimPath, place: Place, link: Option<String>, without: &[&str]) -> Self {
        let mut new = self.clone().at(to);
        (new.place, new.link) = (place, link);
        if without.contains(&TRANSITION_IN) {
            new.transition_in = None;
        }
        if without.contains(&TRANSITION_OUT) {
            new.transition_out = None;
        }
        new
    }
}

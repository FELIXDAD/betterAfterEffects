//! A sequence laid out for questions: what shows and what sounds at a time.
//!
//! [`Timeline::read`] goes through the whole sequence once;
//! [`Timeline::refresh`] afterwards only through what changed. In between
//! nothing is looked up on the stage: a question is a search in a sorted list.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use bae_model::{Change, PrimPath, Stage, Time, TimeRange};

use crate::query::{self, Clip, Hold, SequenceInfo, TrackInfo, TrackKind, Transition};

#[derive(Clone, Debug)]
pub struct Timeline {
    pub sequence: SequenceInfo,
    pub tracks: Vec<Track>,
    /// The stage's when it was read.
    revision: u64,
}

/// A copy has the same clips as long as none of them changes: it costs next to
/// nothing, however many there are.
#[derive(Clone, Debug)]
pub struct Track {
    pub info: TrackInfo,
    /// By where they begin.
    clips: Arc<[Clip]>,
    by_path: Arc<HashMap<PrimPath, usize>>,
    /// What shows, one after the other; gaps are not in it.
    spans: Arc<[Span]>,
}

/// The same things in the same places, whenever they were read.
impl PartialEq for Timeline {
    fn eq(&self, other: &Self) -> bool {
        let tracks = self.tracks.iter().zip(&other.tracks);
        self.sequence == other.sequence && self.tracks.len() == other.tracks.len() && { tracks }
            .all(|(a, b)| a.info == b.info && a.clips == b.clips && a.spans == b.spans)
    }
}

/// A stretch of a track with the same clip, or the same two in a transition.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    from: Time,
    to: Time,
    show: Show,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Show {
    Clip(usize),
    /// A clip's own transition: `transition_in` when it `comes`.
    Mix {
        of: usize,
        comes: bool,
        from: Time,
        to: Time,
        other: Option<usize>,
    },
}

/// A clip at a time: what a track shows then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<'t> {
    /// Its track, an index of [`Timeline::tracks`].
    pub track: usize,
    pub clip: &'t Clip,
    /// The clip's own time ([`crate::Place::clip_time`]).
    pub clip_time: Time,
    pub mix: Option<Mix<'t>>,
}

/// The transition a track is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix<'t> {
    pub transition: &'t Transition,
    /// From 0 to 1.
    pub progress: f64,
    /// Of the whole transition.
    pub duration: Time,
    /// The item is the one that comes, not the one that goes.
    pub comes: bool,
    /// The clip on the other side, and its own time.
    pub other: Option<(&'t Clip, Time)>,
}

/// A part of a track where the same is there all along, one after the other
/// ([`Track::stretches`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch<'t> {
    pub from: Time,
    pub to: Time,
    pub clip: &'t Clip,
    pub between: Option<Between<'t>>,
}

/// The transition a [`Stretch`] is in, or in a part of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Between<'t> {
    pub transition: &'t Transition,
    pub from: Time,
    pub to: Time,
    /// The stretch's clip is the one that comes, not the one that goes.
    pub comes: bool,
    pub other: Option<&'t Clip>,
}

/// What a sequence is made of at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame<'t> {
    /// From below.
    pub video: Vec<Item<'t>>,
    pub audio: Vec<Item<'t>>,
    /// Over all of the picture, from below.
    pub captions: Vec<Item<'t>>,
}

impl Timeline {
    /// A sequence; or anything else that can be a clip as a sequence of that clip alone: so
    /// it is looked at and listened to by itself.
    pub fn read(stage: &Stage, sequence: &PrimPath) -> Option<Self> {
        // (So that what changes from now on is written down.)
        let _ = stage.changes_since(stage.revision());
        if !query::is_sequence(stage, sequence) {
            return Self::of_item(stage, sequence);
        }
        let tracks = query::tracks(stage, sequence);
        Some(Timeline {
            sequence: query::sequence(stage, sequence)?,
            tracks: tracks.into_iter().map(|t| Track::read(stage, t)).collect(),
            revision: stage.revision(),
        })
    }

    fn of_item(stage: &Stage, item: &PrimPath) -> Option<Self> {
        let (sequence, tracks) = query::item(stage, item)?;
        let tracks = tracks.into_iter().map(|(info, clip)| {
            let mut track = Track {
                info,
                clips: [clip].into(),
                by_path: Arc::default(),
                spans: Arc::default(),
            };
            track.lay_out();
            track
        });
        Some(Timeline {
            sequence,
            tracks: tracks.collect(),
            revision: stage.revision(),
        })
    }

    /// As the stage is now. `false`: the sequence is gone.
    pub fn refresh(&mut self, stage: &Stage) -> bool {
        if self.revision == stage.revision() {
            return true;
        }
        let path = self.sequence.path.clone();
        if !query::is_sequence(stage, &path) {
            return self.reread(stage);
        }
        let Some(events) = stage.changes_since(self.revision) else {
            let Some(new) = Timeline::read(stage, &path) else {
                return false;
            };
            *self = new;
            return true;
        };
        // What to look at again: clips by their track, whole tracks, or all.
        let mut clips: HashMap<usize, BTreeSet<PrimPath>> = HashMap::new();
        let mut tracks = BTreeSet::new();
        let mut settings = false;
        for change in events.flat_map(|e| &e.changes) {
            let places = match change {
                Change::PrimMoved { from, to } => [Some(from), Some(to)],
                other => [Some(other.path()), None],
            };
            let goes = !matches!(change, Change::AttrChanged { .. });
            for at in places.into_iter().flatten() {
                let own = *at == path || self.tracks.iter().any(|t| t.info.path == *at);
                if own && !goes {
                    settings = true;
                    continue;
                }
                if at.is_prefix_of(&path) {
                    let Some(new) = Timeline::read(stage, &path) else {
                        return false;
                    };
                    *self = new;
                    return true;
                }
                if !path.is_prefix_of(at) {
                    continue;
                }
                let track = self
                    .tracks
                    .iter()
                    .position(|t| t.info.path.is_prefix_of(at));
                let Some(track) = track else {
                    // Another track, or the sequence's markers and graphics.
                    let beside = [query::MARKERS, query::GRAPHICS];
                    let is = |name: &&str| path.child(name).is_ok_and(|m| m.is_prefix_of(at));
                    if beside.iter().any(is) {
                        continue;
                    }
                    return self.reread(stage);
                };
                match at.child_of_holding(&self.tracks[track].info.path) {
                    // (A clip that comes or goes moves the places of the others.)
                    Some(clip) if !(goes && clip == *at) => {
                        clips.entry(track).or_default().insert(clip);
                    }
                    Some(_) => {
                        tracks.insert(track);
                    }
                    None => return self.reread(stage),
                }
            }
        }
        for track in &tracks {
            let t = &mut self.tracks[*track];
            *t = Track::read(stage, t.info.clone());
        }
        for (track, clips) in clips {
            if !tracks.contains(&track) {
                self.tracks[track].refresh(stage, &clips);
            }
        }
        if settings {
            let Some(sequence) = query::sequence(stage, &path) else {
                return false;
            };
            self.sequence = sequence;
            // (Those that are there and in what order did not change.)
            for (own, info) in self.tracks.iter_mut().zip(query::tracks(stage, &path)) {
                own.info = info;
            }
        }
        self.revision = stage.revision();
        true
    }

    fn reread(&mut self, stage: &Stage) -> bool {
        let new = Timeline::read(stage, &self.sequence.path);
        let there = new.is_some();
        if let Some(new) = new {
            *self = new;
        }
        there
    }

    /// Where its last clip ends.
    pub fn duration(&self) -> Time {
        let ends = self.clips().map(|(_, c)| c.place.end());
        ends.max().unwrap_or_default().max(Time::ZERO)
    }

    /// Where nothing is on any of the tracks that `on` takes, before the last of their clips.
    pub fn gaps(&self, on: impl Fn(&Track) -> bool) -> Vec<TimeRange> {
        let own = self.tracks.iter().filter(|t| on(t));
        let mut all: Vec<_> = own
            .flat_map(|t| &t.clips[..])
            .map(|c| (c.place.start(), c.place.end()))
            .collect();
        all.sort_unstable();
        let mut out = Vec::new();
        let mut free = Time::ZERO;
        for (start, end) in all {
            if start > free {
                out.push(TimeRange {
                    start: free,
                    end: start,
                });
            }
            free = free.max(end);
        }
        out
    }

    /// The gap a track has at `t`.
    pub fn gap_at(&self, track: usize, t: Time) -> Option<TimeRange> {
        let own = self.tracks.get(track)?;
        let all = self.gaps(|t| std::ptr::eq(t, own));
        all.into_iter().find(|g| g.start <= t && t < g.end)
    }

    /// Every clip, with its track's index.
    pub fn clips(&self) -> impl Iterator<Item = (usize, &Clip)> {
        let tracks = self.tracks.iter().enumerate();
        tracks.flat_map(|(i, t)| t.clips.iter().map(move |c| (i, c)))
    }

    pub fn clip(&self, path: &PrimPath) -> Option<(usize, &Clip)> {
        let mut tracks = self.tracks.iter().enumerate();
        tracks.find_map(|(i, t)| Some((i, &t.clips[*t.by_path.get(path)?])))
    }

    /// Where a clip is: its track and its place there.
    pub(crate) fn place_of(&self, path: &PrimPath) -> Option<(usize, usize)> {
        let mut tracks = self.tracks.iter().enumerate();
        tracks.find_map(|(i, t)| Some((i, *t.by_path.get(path)?)))
    }

    pub(crate) fn clip_at(&self, at: (usize, usize)) -> &Clip {
        &self.tracks[at.0].clips[at.1]
    }

    /// The same with one more track of a kind, the last of them all: as it would be if it was
    /// added.
    pub fn with_track(&self, kind: TrackKind) -> Self {
        let mut new = self.clone();
        let same = self.tracks.iter().filter(|t| t.info.kind == kind).count();
        let name = format!("new_{}", kind.as_str());
        let Ok(path) = self.sequence.path.child(&name) else {
            return new;
        };
        let mut track = Track {
            info: TrackInfo {
                path,
                kind,
                number: same + 1,
                name: String::new(),
                enabled: true,
                muted: false,
                solo: false,
                locked: false,
                sync_lock: true,
            },
            clips: Arc::default(),
            by_path: Arc::default(),
            spans: Arc::default(),
        };
        track.lay_out();
        new.tracks.push(track);
        new
    }

    /// The same with other clips on some of its tracks.
    pub(crate) fn with_tracks(&self, tracks: BTreeMap<usize, Vec<Clip>>) -> Self {
        let mut new = self.clone();
        for (i, clips) in tracks {
            new.tracks[i].clips = clips.into();
            new.tracks[i].arrange();
        }
        new
    }

    /// The clip and those it is linked with, by their tracks.
    pub fn linked(&self, path: &PrimPath) -> Vec<(usize, &Clip)> {
        match self.clip(path) {
            None => Vec::new(),
            Some(own) => match &own.1.link {
                None => vec![own],
                link => self.clips().filter(|(_, c)| c.link == *link).collect(),
            },
        }
    }

    /// Whether two clips that touch are one that was only cut: the second goes on with the same
    /// source where the first ends.
    pub fn goes_through(before: &Clip, after: &Clip) -> bool {
        let (a, b) = (&before.place, &after.place);
        a.end() == b.start()
            && before.source.is_some()
            && before.source == after.source
            && (a.speed, a.reverse) == (b.speed, b.reverse)
            && a.clip_time(a.end()) == b.clip_time(b.start())
            && (before.remapped, &before.course) == (after.remapped, &after.course)
            // (Of one that holds its first or its last frame each half has another.)
            && before.hold == after.hold
            && !matches!(before.hold, Some(Hold::In | Hold::Out))
    }

    /// What shows and what sounds at `t`: without what is turned off.
    pub fn frame_at(&self, t: Time) -> Frame<'_> {
        let solo = |k: &Track| k.info.kind == TrackKind::Audio && k.info.solo;
        let solo = self.tracks.iter().any(solo);
        let mut out = Frame::default();
        for (i, track) in self.tracks.iter().enumerate() {
            let info = &track.info;
            let (on, list) = match info.kind {
                TrackKind::Video => (info.enabled, &mut out.video),
                TrackKind::Audio => (!info.muted && (info.solo || !solo), &mut out.audio),
                TrackKind::Caption => (info.enabled, &mut out.captions),
                _ => continue,
            };
            if on && let Some(item) = track.at(i, t) {
                list.push(item);
            }
        }
        out
    }

    /// Every time in `range` at which it is made of something else, both ends
    /// included.
    pub fn changes_in(&self, range: TimeRange) -> Vec<Time> {
        let mut out = vec![range.start, range.end];
        for t in &self.tracks {
            let first = t.spans.partition_point(|s| s.to <= range.start);
            let spans = t.spans[first..].iter().take_while(|s| s.from < range.end);
            out.extend(spans.flat_map(|s| [s.from, s.to]));
        }
        out.retain(|t| (range.start..=range.end).contains(t));
        out.sort();
        out.dedup();
        out
    }
}

impl Track {
    fn read(stage: &Stage, info: TrackInfo) -> Self {
        let clips = query::clips(stage, &info.path);
        let mut track = Track {
            info,
            clips: clips.into(),
            by_path: Arc::default(),
            spans: Arc::default(),
        };
        track.lay_out();
        track
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// What the track shows or plays from its beginning to its end: a clip
    /// under another one is not there, nor is one that is turned off.
    pub fn stretches(&self) -> impl Iterator<Item = Stretch<'_>> {
        self.spans.iter().filter_map(|span| {
            let (of, between) = match span.show {
                Show::Clip(of) => (of, None),
                Show::Mix {
                    of,
                    comes,
                    from,
                    to,
                    other,
                } => {
                    let clip = &self.clips[of];
                    let own = match comes {
                        true => &clip.transition_in,
                        false => &clip.transition_out,
                    };
                    let between = Between {
                        transition: own.as_ref()?,
                        from,
                        to,
                        comes,
                        other: other.map(|o| &self.clips[o]),
                    };
                    (of, Some(between))
                }
            };
            Some(Stretch {
                from: span.from,
                to: span.to,
                clip: &self.clips[of],
                between,
            })
        })
    }

    /// The clip that ends where `clip` begins, and the one that begins where it
    /// ends.
    pub fn neighbors(&self, clip: &Clip) -> (Option<&Clip>, Option<&Clip>) {
        let other = |c: &&Clip| c.path != clip.path;
        let before = self.clips.iter().filter(other);
        let after = self.clips.iter().filter(other);
        (
            before.rev().find(|c| c.place.end() == clip.place.start()),
            { after }.find(|c| c.place.start() == clip.place.end()),
        )
    }

    /// Only some of its clips changed.
    fn refresh(&mut self, stage: &Stage, changed: &BTreeSet<PrimPath>) {
        for path in changed {
            let Some(i) = self.by_path.get(path) else {
                *self = Track::read(stage, self.info.clone());
                return;
            };
            match query::clip(stage, path, self.clips[*i].order) {
                Some(new) => Arc::make_mut(&mut self.clips)[*i] = new,
                None => {
                    *self = Track::read(stage, self.info.clone());
                    return;
                }
            }
        }
        self.arrange();
    }

    fn arrange(&mut self) {
        let clips = Arc::make_mut(&mut self.clips);
        clips.sort_by_key(|c| (c.place.start(), c.order));
        self.lay_out();
    }

    /// Works out `spans`: where clips overlap the later one of the track's
    /// children shows, and transitions lie over both of their clips.
    fn lay_out(&mut self) {
        let paths = self.clips.iter().enumerate();
        self.by_path = Arc::new(paths.map(|(i, c)| (c.path.clone(), i)).collect());
        let mut pieces: Vec<(Time, Time, (bool, usize), Show)> = Vec::new();
        for (i, c) in self.clips.iter().enumerate() {
            let (start, end) = (c.place.start(), c.place.end());
            pieces.push((start, end, (false, c.order), Show::Clip(i)));
        }
        let (starts, ends) = self.edges();
        let enabled = self.clips.iter().enumerate().filter(|(_, c)| c.enabled);
        for (i, c) in enabled {
            let on = |j: &usize| *j != i && self.clips[*j].enabled;
            if let Some(t) = &c.transition_in {
                let cut = c.place.start();
                let other = ends.get(&cut).copied().filter(on).filter(|_| t.both);
                // Alone it cannot begin before its clip does, and it is never
                // longer than what is there of a clip (it is shortened
                // when something is put over the rest).
                let from = other.map_or(cut, |o| (cut - t.before).max(self.clips[o].place.start()));
                let to = (cut + t.after).min(c.place.end());
                let show = Show::Mix {
                    of: i,
                    comes: true,
                    from,
                    to,
                    other,
                };
                pieces.push((from, to, (true, c.order), show));
            }
            let next = starts.get(&c.place.end());
            // (One that is of both clips takes its place.)
            let taken = next.is_some_and(|j| {
                let next = &self.clips[*j].transition_in;
                self.clips[*j].enabled && next.as_ref().is_some_and(|t| t.both)
            });
            if let Some(t) = c.transition_out.as_ref().filter(|_| !taken) {
                let to = c.place.end();
                let from = (to - t.before).max(c.place.start());
                let show = Show::Mix {
                    of: i,
                    comes: false,
                    from,
                    to,
                    other: None,
                };
                pieces.push((from, to, (true, c.order), show));
            }
        }
        pieces.retain(|p| p.0 < p.1);
        // (One that is turned off still covers what lies under it.)
        let mut spans = topmost(&mut pieces);
        spans.retain(|s| !matches!(s.show, Show::Clip(i) if !self.clips[i].enabled));
        self.spans = spans.into();
    }

    /// The clips by where they begin and by where they end.
    fn edges(&self) -> (HashMap<Time, usize>, HashMap<Time, usize>) {
        let all = || self.clips.iter().enumerate();
        (
            all().map(|(i, c)| (c.place.start(), i)).collect(),
            all().map(|(i, c)| (c.place.end(), i)).collect(),
        )
    }

    fn at(&self, track: usize, t: Time) -> Option<Item<'_>> {
        let i = self.spans.partition_point(|s| s.to <= t);
        let span = self.spans.get(i).filter(|s| s.from <= t)?;
        let own = |i: usize| (&self.clips[i], self.clips[i].place.clip_time(t));
        let (i, mix) = match span.show {
            Show::Clip(i) => (i, None),
            Show::Mix {
                of,
                comes,
                from,
                to,
                other,
            } => {
                let clip = &self.clips[of];
                let transition = if comes {
                    &clip.transition_in
                } else {
                    &clip.transition_out
                };
                let long = (to - from).0 as f64;
                let mix = Mix {
                    transition: transition.as_ref()?,
                    progress: (t - from).0 as f64 / long,
                    duration: to - from,
                    comes,
                    other: other.map(own),
                };
                (of, Some(mix))
            }
        };
        let (clip, clip_time) = own(i);
        Some(Item {
            track,
            clip,
            clip_time,
            mix,
        })
    }
}

/// The pieces that show when the one with the highest rank covers the others.
fn topmost(pieces: &mut [(Time, Time, (bool, usize), Show)]) -> Vec<Span> {
    pieces.sort_by_key(|p| p.0);
    let mut out: Vec<Span> = Vec::with_capacity(pieces.len());
    // Those there at the moment, by rank; which of them ends when is looked at
    // when it comes up.
    let mut there: BTreeSet<((bool, usize), usize)> = BTreeSet::new();
    let mut next = 0;
    let mut at = Time::MIN;
    loop {
        while let Some(p) = pieces.get(next).filter(|p| p.0 <= at) {
            there.insert((p.2, next));
            next += 1;
        }
        while let Some(top) = there.last().copied().filter(|(_, i)| pieces[*i].1 <= at) {
            there.remove(&top);
        }
        let begins = pieces.get(next).map(|p| p.0);
        let Some((_, top)) = there.last() else {
            match begins {
                Some(t) => at = t,
                None => return out,
            }
            continue;
        };
        let (_, end, _, show) = pieces[*top];
        let to = begins.map_or(end, |b| b.min(end));
        match out.last_mut() {
            Some(last) if last.to == at && last.show == show => last.to = to,
            _ => out.push(Span { from: at, to, show }),
        }
        at = to;
    }
}

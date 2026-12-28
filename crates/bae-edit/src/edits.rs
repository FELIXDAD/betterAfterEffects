//! What an editor does with clips, on a [`Draft`]. Each is what a tool shows
//! while it drags and what its command writes.

use std::collections::BTreeMap;

use bae_model::{PrimPath, Stage, Time};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::draft::{Draft, Edge, Piece, Refused, refuse};
use crate::place::Place;
use crate::query::{self, Clip, TrackKind};
use crate::timeline::Timeline;

/// What happens to what is in the way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// It is covered (Overwrite).
    #[default]
    Overwrite,
    /// It goes later (Insert): on the tracks with their sync lock on too.
    Insert,
}

/// How an end of a clip is trimmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Trim {
    /// Nothing else moves (Selection tool): up to the next clip.
    #[default]
    Regular,
    /// What follows moves along (Ripple Edit tool).
    Ripple,
    /// The clip on the other side of the cut gives or takes as much (Rolling
    /// Edit tool).
    Roll,
    /// It shows the same part of its source, slower or faster (Rate Stretch tool):
    /// PR-TOOLS-152 and 170.
    Stretch,
}

/// Where clips go.
#[derive(Clone, Copy, Debug)]
pub struct Move<'a> {
    pub clips: &'a [PrimPath],
    /// What they are linked with goes along.
    pub linked: bool,
    pub by: Time,
    /// So many tracks up: to higher numbers, picture and sound each among their
    /// own. With `of` only those of that kind, the others stay on their tracks.
    pub up: i32,
    pub of: Option<TrackKind>,
    pub way: Way,
    /// They stay, and copies go.
    pub copies: bool,
    /// They are taken out first and what follows moves up, as far as the tracks in step let it;
    /// where they go is meant as it was before that. (A drag that begins with Ctrl:
    /// PR-TIMELINE-215, 222 and 231.)
    pub extract: bool,
}

/// A source put on tracks.
#[derive(Clone, Debug)]
pub struct Put<'a> {
    pub source: &'a PrimPath,
    pub at: Time,
    /// The source's part: from here, for so long.
    pub source_in: Time,
    /// How long it is in the sequence, and how fast in percent.
    pub duration: Time,
    pub speed: f64,
    /// Its picture and its sound; either may be left out.
    pub video: Option<&'a PrimPath>,
    pub audio: Option<&'a PrimPath>,
}

/// Of what has no length of its own (a still), when nobody says.
pub(crate) const STILL: Time = Time(5 * Time::FLICKS_PER_SECOND);

/// Something that comes into a sequence: a part of a source, and what there is of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Guest {
    pub source: PrimPath,
    pub source_in: Time,
    /// How long it is in the sequence, and how fast in percent.
    pub duration: Time,
    pub speed: f64,
    pub picture: bool,
    pub sound: bool,
}

impl Guest {
    /// `item` from its in point to its out point, all of it without them. `None`: it cannot
    /// be a clip of `sequence`.
    pub fn of(
        stage: &Stage,
        sequence: &PrimPath,
        item: &PrimPath,
        (from, to): (Option<Time>, Option<Time>),
    ) -> Option<Self> {
        let source = query::source(stage, item)?;
        if query::shows(stage, item, sequence) {
            return None;
        }
        let (source_in, duration) = part_of(&source, from, to, STILL).ok()?;
        Some(Guest {
            source: item.clone(),
            source_in,
            duration,
            speed: 100.0,
            picture: source.picture,
            sound: source.sound,
        })
    }
}

impl Draft<'_> {
    /// Puts sources one behind the other from `at` on: their pictures on the first of
    /// `onto`, their sounds on the second. The paths of the new clips.
    pub fn put_in_turn(
        &mut self,
        guests: &[Guest],
        at: Time,
        [video, audio]: [Option<&PrimPath>; 2],
        way: Way,
        sync_lock: bool,
    ) -> Result<Vec<PrimPath>, Refused> {
        let mut out = Vec::new();
        let mut at = self.snap(at).max(Time::ZERO);
        for g in guests {
            let put = Put {
                source: &g.source,
                at,
                source_in: g.source_in,
                duration: g.duration,
                speed: g.speed,
                video: video.filter(|_| g.picture),
                audio: audio.filter(|_| g.sound),
            };
            out.extend(self.put_source(&put, way, sync_lock)?);
            at = self.snap(at + g.duration);
        }
        Ok(out)
    }

    /// Puts a part of a source on the tracks, its picture and its sound linked.
    /// The paths of the new clips.
    pub fn put_source(
        &mut self,
        put: &Put<'_>,
        way: Way,
        sync_lock: bool,
    ) -> Result<Vec<PrimPath>, Refused> {
        let mut tracks = Vec::new();
        for (path, kind) in [(put.video, TrackKind::Video), (put.audio, TrackKind::Audio)] {
            let Some(path) = path else { continue };
            let track = self.track(path)?;
            if self.timeline().tracks[track].info.kind != kind {
                return refuse(format!("{path} is not a track for {}", kind.as_str()));
            }
            self.unlocked(track)?;
            tracks.push(track);
        }
        if tracks.is_empty() {
            return refuse("no track to put it on");
        }
        let start = self.snap(put.at).max(Time::ZERO);
        let end = self.snap(start + put.duration);
        if end <= start {
            return refuse("nothing of the source to put there");
        }
        match way {
            Way::Overwrite => tracks.iter().for_each(|t| self.clear(*t, start, end)),
            Way::Insert => {
                let along = self.in_sync(&tracks, sync_lock);
                self.open(&along, start, end - start);
            }
        }
        let link = (tracks.len() > 1).then(|| self.link());
        let mut out = Vec::new();
        for track in tracks {
            let place = Place {
                speed: put.speed,
                ..Place::new(start, put.source_in, end - start)
            };
            let piece = self.new_clip(Some(put.source), place, link.clone());
            out.push(self.path(track, &piece));
            self.put(track, piece);
        }
        Ok(out)
    }

    /// Moves clips, or copies of them, together and not before the sequence
    /// begins. How far they went.
    pub fn move_clips(&mut self, m: &Move<'_>) -> Result<(Vec<PrimPath>, Time), Refused> {
        let (by, way) = (m.by, m.way);
        let chosen = self.chosen(m.clips, m.linked)?;
        let timeline = self.timeline();
        let place = |c: &(usize, usize)| timeline.clip_at(*c).place;
        let Some(first) = chosen.iter().map(|c| place(c).start()).min() else {
            return refuse("no clip");
        };
        let by = self.snap(first + by).max(Time::ZERO) - first;
        let last = chosen.iter().map(|c| place(c).end()).max();
        let last = last.unwrap_or(first);
        let to = |track: usize| -> Result<usize, Refused> {
            let info = &timeline.tracks[track].info;
            if m.of.is_some_and(|kind| kind != info.kind) {
                return Ok(track);
            }
            let number = info.number as i32 + m.up;
            let mut all = timeline.tracks.iter();
            let found =
                all.position(|t| t.info.kind == info.kind && t.info.number as i32 == number);
            found.map_or_else(|| refuse("there is no track to move it to"), Ok)
        };
        let tracks = chosen
            .iter()
            .map(|at| to(at.0))
            .collect::<Result<Vec<_>, _>>()?;
        for track in &tracks {
            self.unlocked(*track)?;
        }
        let mut pieces = if m.copies {
            let mut links: BTreeMap<&str, String> = BTreeMap::new();
            let mut out = Vec::new();
            for at in &chosen {
                let link = timeline.clip_at(*at).link.as_deref();
                let link = link.map(|l| links.entry(l).or_insert_with(|| self.link()).clone());
                out.push(self.copy(*at, link));
            }
            out
        } else {
            self.take(&chosen)
        };
        let mut by = by;
        if m.extract && !m.copies {
            let from: Vec<usize> = chosen.iter().map(|c| c.0).collect();
            let along = self.in_sync(&from, true).into_iter();
            let gaps: Vec<_> = along.map(|track| (track, first, last)).collect();
            let closed = self.close(&gaps);
            if closed > Time::ZERO {
                by = match first + by >= last {
                    true => by - closed,
                    false => by.min(Time::ZERO),
                };
            }
        }
        for p in &mut pieces {
            p.place = p.place.moved(by);
        }
        if way == Way::Insert {
            let start = pieces
                .iter()
                .map(|p| p.place.start())
                .min()
                .unwrap_or_default();
            let end = pieces
                .iter()
                .map(|p| p.place.end())
                .max()
                .unwrap_or_default();
            let along = self.in_sync(&tracks, true);
            self.open(&along, start, end - start);
        }
        let mut out = Vec::new();
        let mut goes: BTreeMap<usize, Vec<Piece>> = BTreeMap::new();
        for (track, piece) in tracks.into_iter().zip(pieces) {
            out.push(self.path(track, &piece));
            goes.entry(track).or_default().push(piece);
        }
        for (track, pieces) in goes {
            self.cover(track, pieces);
        }
        Ok((out, by))
    }

    /// Moves an end of clips by a time, as far as their sources and what is
    /// next to them let all of them. How far that was.
    pub fn trim(
        &mut self,
        clips: &[(PrimPath, Edge)],
        linked: bool,
        by: Time,
        how: Trim,
        sync_lock: bool,
    ) -> Result<Time, Refused> {
        let timeline = self.timeline();
        let mut ends: Vec<((usize, usize), Edge)> = Vec::new();
        for (clip, edge) in clips {
            for at in self.chosen(std::slice::from_ref(clip), false)? {
                let there = |e: &&((usize, usize), Edge)| e.0.0 == at.0;
                if ends.iter().find(there).is_some_and(|e| *e != (at, *edge)) {
                    return refuse("only one cut of a track at a time");
                }
                ends.push((at, *edge));
            }
        }
        // What they are linked with, where the track has no end of its own.
        for (clip, edge) in clips {
            for at in self.chosen(std::slice::from_ref(clip), linked)? {
                if ends.iter().all(|e| e.0.0 != at.0) {
                    ends.push((at, *edge));
                }
            }
        }
        let Some((first, edge)) = ends.first().copied() else {
            return refuse("no clip");
        };
        let end_of = |place: &Place, edge| match edge {
            Edge::In => place.start(),
            Edge::Out => place.end(),
        };
        let from = end_of(&timeline.clip_at(first).place, edge);
        let by = self.snap(from + by) - from;
        // Never less than a frame of a clip.
        let frame = timeline.sequence.frame_rate.frame_duration();
        let (mut least, mut most) = (Time::MIN, Time::MAX);
        let mut within = |a: Option<Time>, b: Option<Time>| {
            least = least.max(a.unwrap_or(Time::MIN));
            most = most.min(b.unwrap_or(Time::MAX));
        };
        for (at, edge) in &ends {
            let clip = timeline.clip_at(*at);
            let (track, room) = (&timeline.tracks[at.0], clip.place.duration() - frame);
            if how != Trim::Stretch {
                let (earlier, later) = self.reach(*at, *edge);
                within(earlier, later);
            }
            match edge {
                Edge::In => within(None, Some(room)),
                Edge::Out => within(Some(-room), None),
            }
            let others = track.clips().iter().filter(|c| c.path != clip.path);
            let (start, end) = (clip.place.start(), clip.place.end());
            let (before, after) = track.neighbors(clip);
            match (how, edge) {
                (Trim::Regular | Trim::Stretch, Edge::In) => {
                    let ends = others.map(|c| c.place.end()).filter(|e| *e <= start);
                    within(Some(ends.max().unwrap_or_default() - start), None);
                }
                (Trim::Regular | Trim::Stretch, Edge::Out) => {
                    let starts = others.map(|c| c.place.start()).filter(|s| *s >= end);
                    within(None, starts.min().map(|s| s - end));
                }
                (Trim::Ripple, _) => {}
                // The other side of the cut. (A gap gives all it has.)
                (Trim::Roll, Edge::In) => {
                    if let Some(other) = before.and_then(|c| timeline.place_of(&c.path)) {
                        let room = timeline.clip_at(other).place.duration() - frame;
                        within(Some(-room), self.reach(other, Edge::Out).1);
                    } else {
                        let ends = others.map(|c| c.place.end()).filter(|e| *e <= start);
                        within(Some(ends.max().unwrap_or_default() - start), None);
                    }
                }
                (Trim::Roll, Edge::Out) => {
                    if let Some(other) = after.and_then(|c| timeline.place_of(&c.path)) {
                        let room = timeline.clip_at(other).place.duration() - frame;
                        within(self.reach(other, Edge::In).0, Some(room));
                    } else {
                        let starts = others.map(|c| c.place.start()).filter(|s| *s >= end);
                        within(None, starts.min().map(|s| s - end));
                    }
                }
            }
        }
        let by = by.clamp(
            whole(least, frame).min(Time::ZERO),
            whole(most, frame).max(Time::ZERO),
        );
        if by == Time::ZERO {
            return Ok(by);
        }
        if how == Trim::Ripple {
            return Ok(self.ripple(&ends, by, sync_lock));
        }
        if how == Trim::Stretch {
            for (at, edge) in &ends {
                let (track, i) = self.find(*at).expect("a clip that was there");
                let place = &mut self.pieces(track)[i].place;
                *place = place.stretched(*edge == Edge::In, by);
            }
            return Ok(by);
        }
        for (at, edge) in &ends {
            let mut cuts = vec![(*at, *edge)];
            if how == Trim::Roll {
                let (before, after) = timeline.tracks[at.0].neighbors(timeline.clip_at(*at));
                let other = match edge {
                    Edge::In => before.map(|c| (c, Edge::Out)),
                    Edge::Out => after.map(|c| (c, Edge::In)),
                };
                let other = other.and_then(|(c, e)| Some((timeline.place_of(&c.path)?, e)));
                cuts.extend(other.filter(|o| !ends.contains(o)));
            }
            for (at, edge) in cuts {
                self.cut(at, edge, by);
            }
        }
        Ok(by)
    }

    /// An end of a clip, `by` later.
    fn cut(&mut self, clip: (usize, usize), edge: Edge, by: Time) {
        let (track, i) = self.find(clip).expect("a clip that was there");
        let place = &mut self.pieces(track)[i].place;
        *place = match edge {
            Edge::In => place.from(place.start() + by),
            Edge::Out => place.until(place.end() + by),
        };
    }

    /// Trims ends and moves what follows along, on the tracks in step too. A
    /// clip that loses or gets something at its start still begins where it did.
    fn ripple(&mut self, ends: &[((usize, usize), Edge)], by: Time, sync_lock: bool) -> Time {
        let timeline = self.timeline();
        // Of each track: from when on it moves. Those without an end of their
        // own go with the first one.
        let when = |(at, edge): &((usize, usize), Edge)| {
            let place = &timeline.clip_at(*at).place;
            match edge {
                Edge::In => place.start(),
                Edge::Out => place.end(),
            }
        };
        let own: BTreeMap<usize, Time> = ends.iter().map(|e| (e.0.0, when(e))).collect();
        let (first, edge) = (when(&ends[0]), ends[0].1);
        let tracks: Vec<usize> = own.keys().copied().collect();
        let along = self.in_sync(&tracks, sync_lock);
        let along: Vec<(usize, Time)> = along
            .into_iter()
            .map(|t| (t, own.get(&t).copied().unwrap_or(first)))
            .collect();
        // Longer: first room, then the clip into it.
        let longer = (edge == Edge::Out) == (by > Time::ZERO);
        let long = Time(by.0.abs());
        if longer {
            self.rippled(first, long);
            for (track, t) in &along {
                self.shift(*track, *t, long);
            }
        }
        for (at, edge) in ends {
            self.cut(*at, *edge, by);
        }
        if !longer {
            let gap = |(track, t): &(usize, Time)| match edge {
                Edge::In => (*track, *t, *t + long),
                Edge::Out => (*track, *t - long, *t),
            };
            let gaps: Vec<_> = along.iter().map(gap).collect();
            self.close(&gaps);
        }
        by
    }

    /// Shows other parts of the sources in the same places (Slip tool): `by`
    /// later in the source, as far as it goes.
    pub fn slip(&mut self, clips: &[PrimPath], linked: bool, by: Time) -> Result<Time, Refused> {
        let chosen = self.chosen(clips, linked)?;
        let (mut least, mut most) = (Time::MIN, Time::MAX);
        for at in &chosen {
            let place = &self.timeline().clip_at(*at).place;
            // How far the source goes on beyond each end, in the source's time.
            let own = |t: Time| Time((t.0 as f64 * place.speed / 100.0).round() as i64);
            let head = self.reach(*at, Edge::In).0.map(own);
            let tail = self.reach(*at, Edge::Out).1.map(own);
            let (earlier, later) = if place.reverse {
                (tail.map(|t| -t), head.map(|h| -h))
            } else {
                (head, tail)
            };
            least = least.max(earlier.unwrap_or(Time::MIN));
            most = most.min(later.unwrap_or(Time::MAX));
        }
        let by = by.clamp(least.min(Time::ZERO), most.max(Time::ZERO));
        for at in chosen {
            let (track, i) = self.find(at).expect("a clip that was there");
            let place = &mut self.pieces(track)[i].place;
            *place = place.slipped(by);
        }
        Ok(by)
    }

    /// Moves a clip between the ones next to it, which give and take as much
    /// (Slide tool): what it shows and how long it is stay as they are. As far
    /// as the neighbors' sources and lengths let all of them.
    pub fn slide(&mut self, clip: &PrimPath, linked: bool, by: Time) -> Result<Time, Refused> {
        let chosen = self.chosen(std::slice::from_ref(clip), linked)?;
        let timeline = self.timeline();
        let frame = timeline.sequence.frame_rate.frame_duration();
        let first = timeline.clip_at(chosen[0]).place.start();
        let by = self.snap(first + by) - first;
        let (mut least, mut most) = (Time::MIN, Time::MAX);
        let mut cuts = Vec::new();
        for at in &chosen {
            let track = &timeline.tracks[at.0];
            let clip = timeline.clip_at(*at);
            let (start, end) = (clip.place.start(), clip.place.end());
            let (before, after) = track.neighbors(clip);
            let others = track.clips().iter().filter(|c| c.path != clip.path);
            match before.and_then(|c| timeline.place_of(&c.path)) {
                Some(other) => {
                    let room = timeline.clip_at(other).place.duration() - frame;
                    least = least.max(-room);
                    most = most.min(self.reach(other, Edge::Out).1.unwrap_or(Time::MAX));
                    cuts.push((other, Edge::Out));
                }
                None => {
                    let ends = others
                        .clone()
                        .map(|c| c.place.end())
                        .filter(|e| *e <= start);
                    least = least.max(ends.max().unwrap_or_default() - start);
                }
            }
            match after.and_then(|c| timeline.place_of(&c.path)) {
                Some(other) => {
                    let room = timeline.clip_at(other).place.duration() - frame;
                    most = most.min(room);
                    least = least.max(self.reach(other, Edge::In).0.unwrap_or(Time::MIN));
                    cuts.push((other, Edge::In));
                }
                None => {
                    let starts = others.map(|c| c.place.start()).filter(|s| *s >= end);
                    most = most.min(starts.min().map_or(Time::MAX, |s| s - end));
                }
            }
        }
        let by = by.clamp(
            whole(least, frame).min(Time::ZERO),
            whole(most, frame).max(Time::ZERO),
        );
        if by == Time::ZERO {
            return Ok(by);
        }
        for (other, edge) in cuts {
            self.cut(other, edge, by);
        }
        for at in chosen {
            let (track, i) = self.find(at).expect("a clip that was there");
            let place = &mut self.pieces(track)[i].place;
            *place = place.moved(by);
        }
        Ok(by)
    }

    /// Another speed, or the other way round (Speed/Duration): the same part of
    /// the source, longer or shorter from the same start on. `ripple`: what
    /// follows moves along; otherwise a clip ends where the next one begins.
    pub fn retime(
        &mut self,
        clips: &[PrimPath],
        linked: bool,
        how: Retime,
        ripple: bool,
        sync_lock: bool,
    ) -> Result<(), Refused> {
        let chosen = self.chosen(clips, linked)?;
        let timeline = self.timeline();
        let rate = timeline.sequence.frame_rate;
        // What is linked gets longer together (of two on one track each for
        // itself): where it was, how it is now, and where it ended.
        let mut groups: BTreeMap<(Option<&str>, usize), Vec<Change>> = BTreeMap::new();
        for (n, at) in chosen.into_iter().enumerate() {
            let clip = timeline.clip_at(at);
            let was = &clip.place;
            // (How long it would be at 100 %.)
            let long = was.duration().0 as f64 * was.speed / 100.0;
            let speed = how.duration.map(|d| long * 100.0 / d.0 as f64);
            let speed = how.speed.or(speed).unwrap_or(was.speed);
            if !(speed.is_finite() && (0.01..=1_000_000.0).contains(&speed)) {
                return refuse("the speed has to be more than 0");
            }
            let new = was.retimed(speed, how.reverse.unwrap_or(was.reverse), rate);
            let link = clip.link.as_deref();
            let mut nth = if link.is_some() { 0 } else { n };
            while let Some(group) = groups.get(&(link, nth)) {
                if group.iter().all(|c| c.0.0 != at.0) {
                    break;
                }
                nth += 1;
            }
            let group = groups.entry((link, nth)).or_default();
            group.push((at, new, clip.place.end()));
        }
        let mut groups: Vec<_> = groups.into_values().collect();
        // (From the end on, so that the ones before stay where they are.)
        groups.sort_by_key(|g| std::cmp::Reverse(g.iter().map(|c| c.1.start()).min()));
        for group in groups {
            self.settle(&group, ripple, sync_lock);
        }
        Ok(())
    }

    /// Another place for a clip that begins where it did: one that is longer moves what follows
    /// along (`ripple`), or ends where the next one begins.
    pub(crate) fn replace_place(
        &mut self,
        clip: &PrimPath,
        new: Place,
        ripple: bool,
        sync_lock: bool,
    ) -> Result<(), Refused> {
        let chosen = self.chosen(std::slice::from_ref(clip), false)?;
        let timeline = self.timeline();
        let all = chosen.into_iter();
        let all: Vec<_> = all
            .map(|at| (at, new, timeline.clip_at(at).place.end()))
            .collect();
        self.settle(&all, ripple, sync_lock);
        Ok(())
    }

    /// Clips that get longer or shorter together: where each was, how it is now, and where it
    /// ended.
    fn settle(&mut self, group: &[Change], ripple: bool, sync_lock: bool) {
        let (first, was) = (group[0].1, group[0].2);
        let by = first.end() - was;
        let own: BTreeMap<usize, (Time, Time)> = group
            .iter()
            .map(|(at, new, was)| (at.0, (new.end(), *was)))
            .collect();
        let along = if ripple {
            let tracks: Vec<usize> = own.keys().copied().collect();
            self.in_sync(&tracks, sync_lock)
        } else {
            Vec::new()
        };
        let ends = |t: &usize| own.get(t).copied().unwrap_or((first.end(), was));
        if by > Time::ZERO {
            if !along.is_empty() {
                self.rippled(was, by);
            }
            for t in &along {
                self.shift(*t, ends(t).1, by);
            }
        }
        for (at, new, was) in group {
            let (track, i) = self.find(*at).expect("a clip that was there");
            let next = self.pieces(track).iter().map(|p| p.place.start());
            let next = next.filter(|s| s >= was).min().unwrap_or(Time::MAX);
            self.pieces(track)[i].place = new.until(new.end().min(next));
        }
        if by < Time::ZERO {
            let gaps: Vec<_> = along.iter().map(|t| (*t, ends(t).0, ends(t).1)).collect();
            self.close(&gaps);
        }
    }

    /// Cuts the clips on some tracks (`None`: all that are not locked) at a
    /// time, and what they are linked with. The later halves of clips that
    /// were linked are linked with each other. How many were cut.
    pub fn razor(
        &mut self,
        tracks: Option<&[PrimPath]>,
        at: Time,
        linked: bool,
    ) -> Result<usize, Refused> {
        let timeline = self.timeline();
        let at = self.snap(at);
        let over = |p: &Place| p.start() < at && at < p.end();
        let mut own = Vec::new();
        for (i, t) in timeline.tracks.iter().enumerate() {
            let asked = tracks.is_none_or(|all| all.contains(&t.info.path));
            if asked && !(tracks.is_none() && t.info.locked) {
                let clips = t.clips().iter().filter(|c| over(&c.place));
                own.extend(clips.map(|c| (i, c.path.clone())));
            }
        }
        // (On all tracks what is linked is cut anyway.)
        let clips: Vec<PrimPath> = own.into_iter().map(|(_, c)| c).collect();
        let chosen = self.chosen(&clips, linked && tracks.is_some())?;
        let mut count = 0;
        for clip in chosen {
            let (track, i) = self.find(clip).expect("a clip that was there");
            if !over(&self.pieces(track)[i].place) {
                continue;
            }
            self.split(track, at);
            count += 1;
        }
        Ok(count)
    }

    /// From `at` on the pictures of clips stand still: each is cut there, and its later part shows
    /// the frame there. With `insert` a piece so long goes in instead, and what follows moves on
    /// as in an insert edit, on all tracks in step. What stands still now, and the time of its
    /// source it shows. (PR-TIMELINE-276 to 282.)
    pub fn hold_frame(
        &mut self,
        clips: &[PrimPath],
        at: Time,
        insert: Option<Time>,
        sync_lock: bool,
    ) -> Result<Vec<(PrimPath, Time)>, Refused> {
        let timeline = self.timeline();
        let (at, frame) = (self.snap(at), timeline.sequence.frame_rate.frame_duration());
        let mut own = self.chosen(clips, false)?;
        own.retain(|c| {
            let picture = timeline.tracks[c.0].info.kind == TrackKind::Video;
            picture && timeline.clip_at(*c).place.contains(at)
        });
        if own.is_empty() {
            return refuse("There is no picture at the playhead to hold");
        }
        let unknown = |c: &Clip| c.remapped && c.course.is_none();
        if own.iter().any(|c| unknown(timeline.clip_at(*c))) {
            return refuse("Which frame a clip shows whose time is remapped so cannot be told");
        }
        let long = insert.map(|long| self.snap(long).max(frame));
        if let Some(long) = long {
            let tracks: Vec<usize> = own.iter().map(|c| c.0).collect();
            let along = self.in_sync(&tracks, sync_lock);
            self.open(&along, at, long);
        }
        let mut held = Vec::with_capacity(own.len());
        for clip in own {
            let shows = timeline.clip_at(clip).shows(at, frame);
            let (track, piece) = match long {
                Some(long) => {
                    let mut piece = self.copy(clip, None);
                    piece.place = piece.place.from(at).until(at + long);
                    (piece.has_in, piece.has_out) = (false, false);
                    self.put(clip.0, piece.clone());
                    (clip.0, piece)
                }
                None => {
                    let (track, i) = self.find(clip).expect("a clip that was there");
                    let cut = self.split(track, at);
                    let piece = &mut self.pieces(track)[i + usize::from(cut)];
                    if cut {
                        // (It belongs to nothing; the sound stays with the first part.)
                        piece.link = None;
                    }
                    (track, piece.clone())
                }
            };
            held.push((self.path(track, &piece), shows));
        }
        Ok(held)
    }

    /// Closes the gap of a track at `at`: what follows moves up, on the tracks with their sync
    /// lock on too, as far as all of them have room (PR-TIMELINE-025, 172 and 175).
    pub fn close_gap(&mut self, track: usize, at: Time, sync_lock: bool) -> Result<(), Refused> {
        self.unlocked(track)?;
        let Some(gap) = self.timeline().gap_at(track, at) else {
            return refuse("there is no gap");
        };
        let all = self.in_sync(&[track], sync_lock).into_iter();
        let all: Vec<_> = all.map(|t| (t, gap.start, gap.end)).collect();
        match self.close(&all) > Time::ZERO {
            true => Ok(()),
            false => refuse("the gap is not one on the other tracks that move along"),
        }
    }

    /// Closes all gaps that all tracks have (PR-TIMELINE-169); how many.
    pub fn close_gaps(&mut self) -> Result<usize, Refused> {
        let t = self.timeline();
        let (gaps, tracks) = (t.gaps(|_| true), t.tracks.len());
        if (0..tracks).any(|i| t.tracks[i].info.locked && !t.tracks[i].clips().is_empty()) {
            return refuse("a track is locked");
        }
        // From the end on, so that the ones before stay where they are.
        for gap in gaps.iter().rev() {
            let all: Vec<_> = (0..tracks).map(|i| (i, gap.start, gap.end)).collect();
            self.close(&all);
        }
        match gaps.len() {
            0 => refuse("there is no gap that all tracks have"),
            n => Ok(n),
        }
    }

    /// Makes one clip again of two that were only cut, at each of these cuts where that is so: the
    /// first of them as it is, as long as both. How many.
    pub fn join(&mut self, ends: &[(PrimPath, Edge)]) -> Result<usize, Refused> {
        let timeline = self.timeline();
        let mut cuts: Vec<((usize, usize), (usize, usize))> = Vec::new();
        for (clip, edge) in ends {
            for at in self.chosen(std::slice::from_ref(clip), false)? {
                self.unlocked(at.0)?;
                let own = timeline.clip_at(at);
                let (before, after) = timeline.tracks[at.0].neighbors(own);
                let pair = match edge {
                    Edge::In => before.map(|before| (before, own)),
                    Edge::Out => after.map(|after| (own, after)),
                };
                let Some((a, b)) = pair.filter(|(a, b)| Timeline::goes_through(a, b)) else {
                    continue;
                };
                let place = |c: &query::Clip| timeline.place_of(&c.path);
                if let Some(cut) = place(a).zip(place(b)).filter(|c| !cuts.contains(c)) {
                    cuts.push(cut);
                }
            }
        }
        // (From the last on, so that several in a row become one.)
        cuts.sort_by_key(|(a, _)| std::cmp::Reverse(*a));
        for (a, b) in &cuts {
            let (track, i) = self.find(*b).expect("a clip that was there");
            let gone = self.pieces(track).remove(i);
            let (track, i) = self.find(*a).expect("a clip that was there");
            let left = &mut self.pieces(track)[i];
            left.place = left.place.until(gone.place.end());
            left.has_out = false;
        }
        match cuts.len() {
            0 => refuse("nothing goes on through these cuts"),
            n => Ok(n),
        }
    }

    /// Takes away what is on some tracks between two times. `close`: what follows moves up, on
    /// the tracks with their sync lock on too, as far as all of them have room.
    pub fn remove_range(
        &mut self,
        tracks: &[PrimPath],
        (from, to): (Time, Time),
        close: bool,
        sync_lock: bool,
    ) -> Result<(), Refused> {
        let (from, to) = (self.snap(from), self.snap(to));
        if to <= from {
            return refuse("there is nothing between the two times");
        }
        let all = self.timeline().tracks.iter().enumerate();
        let own = all.filter(|(_, t)| tracks.contains(&t.info.path) && !t.info.locked);
        let own: Vec<usize> = own.map(|(i, _)| i).collect();
        let mut gone = 0;
        for track in &own {
            self.split(*track, from);
            self.split(*track, to);
            let inside = |p: &Piece| p.place.start() >= from && p.place.end() <= to;
            let pieces = self.pieces(*track);
            let before = pieces.len();
            pieces.retain(|p| !inside(p));
            gone += before - pieces.len();
        }
        if gone == 0 && !close {
            return refuse("there is nothing on the tracks there");
        }
        if close {
            let along = self.in_sync(&own, sync_lock).into_iter();
            let gaps: Vec<_> = along.map(|t| (t, from, to)).collect();
            if self.close(&gaps) == Time::ZERO && gone == 0 {
                return refuse("there is nothing on the tracks there");
            }
        }
        Ok(())
    }

    /// Takes clips away. `ripple`: what follows moves up, on the tracks with
    /// their sync lock on too, as far as all of them have room.
    pub fn delete(
        &mut self,
        clips: &[PrimPath],
        linked: bool,
        ripple: bool,
        sync_lock: bool,
    ) -> Result<(), Refused> {
        let chosen = self.chosen(clips, linked)?;
        let timeline = self.timeline();
        // What goes together closes together.
        let mut gaps: BTreeMap<Option<&str>, Vec<(usize, Time, Time)>> = BTreeMap::new();
        let mut alone = Vec::new();
        for at in &chosen {
            let clip = timeline.clip_at(*at);
            let gap = (at.0, clip.place.start(), clip.place.end());
            match clip.link.as_deref() {
                Some(link) => gaps.entry(Some(link)).or_default().push(gap),
                None => alone.push(vec![gap]),
            }
        }
        self.take(&chosen);
        if !ripple {
            return Ok(());
        }
        let mut gaps: Vec<_> = gaps.into_values().chain(alone).collect();
        // From the end on, so that the ones before stay where they are.
        gaps.sort_by_key(|g| std::cmp::Reverse(g.iter().map(|g| g.1).min()));
        for mut gap in gaps {
            let tracks: Vec<usize> = gap.iter().map(|g| g.0).collect();
            let (_, from, to) = gap[0];
            let others = self.in_sync(&tracks, sync_lock).into_iter();
            gap.extend(
                others
                    .filter(|t| !tracks.contains(t))
                    .map(|t| (t, from, to)),
            );
            self.close(&gap);
        }
        Ok(())
    }

    /// Where clips lie over each other the lower ones are cut to what is seen of
    /// them: as if the ones above had been put there last. How many tracks had
    /// such clips.
    pub fn resolve_overlaps(&mut self) -> usize {
        let timeline = self.timeline();
        let mut count = 0;
        for (i, track) in timeline.tracks.iter().enumerate() {
            let mut end = Time::MIN;
            let over = track.clips().iter().any(|c| {
                let over = c.place.start() < end;
                end = end.max(c.place.end());
                over
            });
            if !over || track.info.locked {
                continue;
            }
            count += 1;
            let order = |p: &Piece| timeline.clip_at(p.of.expect("of the timeline")).order;
            let mut pieces = std::mem::take(self.pieces(i));
            pieces.sort_by_key(order);
            for piece in pieces {
                self.clear(i, piece.place.start(), piece.place.end());
                self.put(i, piece);
            }
        }
        count
    }

    /// Links clips with each other and with nothing else, or takes their links
    /// away.
    pub fn set_linked(&mut self, clips: &[PrimPath], on: bool) -> Result<(), Refused> {
        // (Whom they were linked with is not linked any more either when it
        // is alone then.)
        let chosen = self.chosen(clips, false)?;
        let with = if on {
            chosen.clone()
        } else {
            self.chosen(clips, true)?
        };
        let link = on.then(|| self.link());
        for at in with {
            let (track, i) = self.find(at).expect("a clip that was there");
            self.pieces(track)[i].link = link.clone();
        }
        Ok(())
    }
}

/// The part of a source that is meant when somebody says only some of it: from
/// where, for how long. `usual`: of one without a length. Where the source is a part itself,
/// nothing said is all of that.
pub fn part_of(
    source: &query::Source,
    source_in: Option<Time>,
    source_out: Option<Time>,
    usual: Time,
) -> Result<(Time, Time), Refused> {
    let (first, last) = source.part.unzip();
    let mut from = source_in.or(first).unwrap_or_default();
    let end = source_out.or(last).or(source.duration);
    let mut to = end.unwrap_or(from + usual);
    if let Some((first, last)) = source.part.filter(|_| source.bound) {
        (from, to) = (from.max(first), to.min(last));
    }
    if to <= from {
        return refuse("the source's out point is not after its in point");
    }
    Ok((from, to - from))
}

/// Where a source goes and which part of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Points {
    pub at: Time,
    /// Where it ends in the sequence.
    pub end: Time,
    pub source_in: Time,
    pub source_out: Time,
    /// Percent.
    pub speed: f64,
}

/// What of a clip's speed is another one ([`Draft::retime`]): what is left out stays what it is
/// for each of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Retime {
    /// Percent.
    pub speed: Option<f64>,
    /// As fast as makes it this long; `speed` goes before it.
    pub duration: Option<Time>,
    pub reverse: Option<bool>,
}

/// What gives way when the in and out points of a source and those of a sequence are not
/// equally far apart (Fit Clip).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// The source plays faster or slower.
    ChangeSpeed,
    IgnoreSourceIn,
    IgnoreSourceOut,
    IgnoreSequenceIn,
    IgnoreSequenceOut,
}

/// An in and an out point.
type Ends = (Option<Time>, Option<Time>);

/// Where a clip was, how it is now, and where it ended.
type Change = ((usize, usize), Place, Time);

/// The in and out points of a source for [`three_points`], and where it ends: a part of footage
/// without any begins where it begins.
pub fn points_of(source: &query::Source, own: Ends) -> (Ends, Option<Time>) {
    let Some((first, last)) = source.part else {
        return (own, source.duration);
    };
    let from = own.0.or(own.1.is_none().then_some(first));
    ((from, own.1), Some(last))
}

/// Whether there are four points and they do not agree: somebody has to say how it is to fit.
pub fn wants_fit(source: Ends, sequence: Ends) -> bool {
    let long = |ends: Ends| Some(ends.1? - ends.0?);
    matches!((long(source), long(sequence)), (Some(a), Some(b)) if a != b)
}

/// From the in and out points there are, of a source `long` and of a sequence (three-point
/// editing): three say where the fourth is, and the playhead is the in point where the sequence
/// has none. Four that do not agree need `fit`. All of it as it was measured in Premiere
/// (PR-SOURCE-MONITOR-301 to 311); putting four of them in between other clips was not.
pub fn three_points(
    source: Ends,
    long: Option<Time>,
    sequence: Ends,
    playhead: Time,
    fit: Option<Fit>,
) -> Result<Points, Refused> {
    let (mut source, mut sequence) = (source, sequence);
    let mut speed = None;
    if wants_fit(source, sequence) {
        match fit {
            None => {
                return refuse(
                    "the source's in and out points and the sequence's are not equally far \
                     apart: say what gives way (fit)",
                );
            }
            Some(Fit::ChangeSpeed) => speed = Some(100.0),
            Some(Fit::IgnoreSourceIn) => source.0 = None,
            Some(Fit::IgnoreSourceOut) => source.1 = None,
            Some(Fit::IgnoreSequenceIn) => sequence.0 = None,
            Some(Fit::IgnoreSequenceOut) => sequence.1 = None,
        }
    }
    let (source_in, duration) = match (sequence, source) {
        ((Some(from), Some(to)), (own, end)) => {
            let duration = to - from;
            let back = end.map(|end| (end - duration).max(Time::ZERO));
            (own.or(back).unwrap_or_default(), duration)
        }
        (_, (own, end)) => {
            let from = own.unwrap_or_default();
            let to = end.or(long).unwrap_or(from + STILL);
            (from, to - from)
        }
    };
    if duration <= Time::ZERO {
        return refuse("the out point is not after the in point");
    }
    let at = match sequence {
        (Some(from), _) => from,
        (None, Some(to)) => to - duration,
        (None, None) => playhead,
    };
    let at = at.max(Time::ZERO);
    let mut source_out = source_in + duration;
    if speed.is_some()
        && let Some(out) = source.1
    {
        source_out = out;
        speed = Some((out - source_in).0 as f64 / duration.0 as f64 * 100.0);
    }
    Ok(Points {
        at,
        end: at + duration,
        source_in,
        source_out,
        speed: speed.unwrap_or(100.0),
    })
}

/// Whole frames of `t`, towards nothing.
fn whole(t: Time, frame: Time) -> Time {
    match t {
        Time::MIN | Time::MAX => t,
        t => Time(t.0 / frame.0 * frame.0),
    }
}

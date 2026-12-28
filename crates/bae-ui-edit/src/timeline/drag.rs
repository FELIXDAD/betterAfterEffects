//! What the pointer does in the timeline: worked out on a draft while it is held, so what
//! is seen is what the command writes when it is let go.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bae_edit::query::{Clip, TrackKind};
use bae_edit::{Draft, Edge, Guest, Move, Timeline, Trim, Way};
use bae_model::{PrimPath, Stage, Time};
use egui::Pos2;
use serde_json::{Value, json};

use super::lines::Bending;
use super::speeds::Bend;
use crate::monitor::Pair;

/// Something held.
#[derive(Clone, Debug)]
pub(crate) enum Drag {
    /// Clips by a clip they are with, on its track.
    Move {
        clips: Vec<PrimPath>,
        track: usize,
    },
    Trim {
        ends: Vec<(PrimPath, Edge)>,
        how: Trim,
    },
    Slip {
        clip: PrimPath,
    },
    Slide {
        clip: PrimPath,
    },
    /// An end of a transition, the one before the cut or the one behind it.
    Fade {
        transition: PrimPath,
        before: bool,
    },
    /// A rectangle. What was selected before stays with it, where that is asked for; `linked`:
    /// what the clips in it are linked with comes too. `cuts`: it takes cuts instead of clips.
    /// All that was held when it began: what is pressed later changes nothing (PR-TIMELINE-191
    /// to 193).
    Frame {
        before: HashSet<PrimPath>,
        linked: bool,
        cuts: bool,
    },
    /// The line of a clip, or a keyframe on it.
    Line(Bending),
    /// How fast a part of a clip goes, or where that changes.
    Ramp(Bend),
    /// A rectangle that is looked at closer, a click on it, or with `out` farther away.
    Zoom {
        out: bool,
    },
    /// Something from elsewhere, one behind the other.
    Guests(Vec<Guest>),
    Playhead,
    /// The time, and the tracks of a half.
    Pan {
        from: Time,
        down: f32,
        half: usize,
    },
}

/// Where it is held now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Held {
    pub by: Time,
    pub up: i32,
    /// Insert instead of overwrite, and a copy instead of the clip.
    pub insert: bool,
    pub copy: bool,
    /// It is taken out first ([`Grip::extract`]).
    pub extract: bool,
    pub linked: bool,
    /// Pictures and sounds do not change their tracks together.
    pub apart: bool,
    /// Of guests: the tracks for the picture and for the sound.
    pub onto: [Option<usize>; 2],
    /// Beyond the last track: on a new one of this kind, which is behind all others in `onto`.
    pub fresh: Option<TrackKind>,
}

/// Something held, from the press on: what it needs to know of the other clips is worked
/// out once, however often the pointer moves.
pub(crate) struct Grip {
    pub drag: Drag,
    pub start: Pos2,
    /// What it is linked with goes along.
    pub linked: bool,
    /// The key for inserting was down when it was taken: what follows it moves up.
    pub extract: bool,
    /// Where it does not move this clip is selected no more; `true`: only itself.
    pub takes_out: Option<(PrimPath, bool)>,
    /// The times of it that stick to edges, as they were, and the edges of the clips that
    /// stay: both in their order.
    own: Vec<Time>,
    edges: Vec<Time>,
    /// Who is linked with whom, for a rectangle.
    links: HashMap<String, Vec<PrimPath>>,
    /// How it was held when it was looked at last, of which version of the project, and what
    /// that comes to.
    last: Option<(Held, u64, Option<Arc<Timeline>>)>,
}

impl Grip {
    pub fn new(drag: Drag, start: Pos2, t: &Timeline) -> Self {
        let mut held: HashMap<&PrimPath, [bool; 2]> = HashMap::new();
        match &drag {
            Drag::Move { clips, .. } => held.extend(clips.iter().map(|c| (c, [true; 2]))),
            Drag::Slide { clip } => held.extend([(clip, [true; 2])]),
            Drag::Trim { ends, .. } => {
                for (clip, edge) in ends {
                    held.entry(clip).or_default()[usize::from(*edge == Edge::Out)] = true;
                }
            }
            _ => {}
        }
        let (mut own, mut edges) = (Vec::new(), Vec::new());
        if !held.is_empty() {
            for (_, c) in t.clips() {
                let ends = [c.place.start(), c.place.end()];
                match held.get(&c.path) {
                    Some(which) => {
                        let ends = ends.into_iter().zip(which);
                        own.extend(ends.filter(|(_, on)| **on).map(|(t, _)| t));
                    }
                    None => edges.extend(ends),
                }
            }
        }
        if let Drag::Guests(all) = &drag {
            // (Theirs begin at nothing: `by` says when they come.)
            let mut end = Time::ZERO;
            own.push(end);
            for guest in all {
                end += guest.duration;
                own.push(end);
            }
            edges.extend((t.clips()).flat_map(|(_, c)| [c.place.start(), c.place.end()]));
        }
        for list in [&mut own, &mut edges] {
            list.sort_unstable();
            list.dedup();
        }
        let mut links: HashMap<String, Vec<PrimPath>> = HashMap::new();
        if matches!(drag, Drag::Frame { .. }) {
            for (track, c) in t.clips() {
                if let Some(link) = &c.link
                    && !t.tracks[track].info.locked
                {
                    let all = links.entry(link.clone()).or_default();
                    all.push(c.path.clone());
                }
            }
        }
        Grip {
            drag,
            start,
            linked: false,
            extract: false,
            takes_out: None,
            own,
            edges,
            links,
            last: None,
        }
    }

    /// What it is linked with goes along, or does not.
    pub fn linked(self, linked: bool) -> Self {
        Grip { linked, ..self }
    }

    /// It is taken out before it goes anywhere.
    pub fn extract(self, extract: bool) -> Self {
        Grip { extract, ..self }
    }

    /// `by` so that something of it lies on an edge of another clip, on the playhead or at
    /// the beginning, if one comes within `near`: and where that is.
    pub fn snapped(&self, playhead: Time, by: Time, near: Time) -> (Time, Option<Time>) {
        let mut best: Option<(i64, Time, Time)> = None;
        let mut look = |edge: Time, own: Time| {
            let off = edge - (own + by);
            let far = off.0.abs();
            // (As far to the right of the edge, and a little less to the left of it:
            // PR-TIMELINE-239 and 240.)
            let sticks = (-near.0..near.0).contains(&off.0);
            if sticks && best.is_none_or(|b| far < b.0) {
                best = Some((far, by + off, edge));
            }
        };
        // Both are in their order: the nearest edge only moves on.
        let mut i = 0;
        for own in &self.own {
            i += self.edges[i..]
                .iter()
                .take_while(|e| **e < *own + by)
                .count();
            let around = i.saturating_sub(1)..(i + 1).min(self.edges.len());
            self.edges[around].iter().for_each(|e| look(*e, *own));
        }
        for edge in [playhead, Time::ZERO] {
            let i = self.own.partition_point(|own| *own + by < edge);
            let around = i.saturating_sub(1)..(i + 1).min(self.own.len());
            self.own[around].iter().for_each(|own| look(edge, *own));
        }
        best.map_or((by, None), |(_, by, edge)| (by, Some(edge)))
    }

    /// `clips` and, when `linked`, what they are linked with.
    pub fn with_links<'t>(
        &self,
        clips: impl Iterator<Item = &'t Clip>,
        linked: bool,
    ) -> HashSet<PrimPath> {
        let mut out = HashSet::new();
        let mut seen = HashSet::new();
        for clip in clips {
            match clip.link.as_deref().filter(|_| linked) {
                Some(link) if !seen.insert(link) => {}
                Some(link) => out.extend(self.links.get(link).into_iter().flatten().cloned()),
                None => {
                    out.insert(clip.path.clone());
                }
            }
        }
        out
    }

    /// How the sequence would be. Held as before it is what it was before.
    pub fn shown(&mut self, stage: &Stage, t: &Timeline, held: Held) -> Option<Arc<Timeline>> {
        let now = (held, stage.revision());
        if self.last.as_ref().is_none_or(|(h, r, _)| (*h, *r) != now) {
            let new = self.drag.draft(stage, t, held);
            self.last = Some((held, now.1, new.map(Arc::new)));
        }
        self.last.as_ref()?.2.clone()
    }

    /// How far it went, and how long that is now which it makes longer or shorter: what is shown
    /// beside the pointer.
    pub fn said(&self, t: &Timeline) -> Option<(Time, Option<Time>)> {
        let (held, _, shown) = self.last.as_ref()?;
        let shown = shown.as_deref().unwrap_or(t);
        let place = |t: &Timeline, clip: &PrimPath| Some(t.clip(clip)?.1.place);
        Some(match &self.drag {
            Drag::Move { .. } if held.copy => (held.by, None),
            Drag::Move { clips, .. } => {
                let first = clips.first()?;
                let was = place(t, first)?.start();
                (place(shown, first)?.start() - was, None)
            }
            Drag::Trim { ends, .. } => {
                let (clip, edge) = ends.first()?;
                let (was, now) = (place(t, clip)?.duration(), place(shown, clip)?.duration());
                let by = if *edge == Edge::In {
                    was - now
                } else {
                    now - was
                };
                (by, Some(now))
            }
            Drag::Slip { clip } => {
                // (To the right what was there earlier comes.)
                let (was, now) = (place(t, clip)?, place(shown, clip)?);
                let own = |p: &bae_edit::Place| p.clip_time(p.start());
                let by = (own(&was) - own(&now)).0 as f64 * 100.0 / was.speed;
                (Time(by.round() as i64), None)
            }
            Drag::Slide { clip } => (place(shown, clip)?.start() - place(t, clip)?.start(), None),
            Drag::Fade { transition, before } => {
                let own = |t: &Timeline| {
                    let (_, clip) = t.clip(&transition.parent()?)?;
                    let all = [&clip.transition_in, &clip.transition_out];
                    let own = all.into_iter().flatten().find(|f| f.path == *transition)?;
                    Some((own.before, own.after))
                };
                let (was, now) = (own(t)?, own(shown)?);
                let by = match before {
                    true => was.0 - now.0,
                    false => now.1 - was.1,
                };
                (by, Some(now.0 + now.1))
            }
            _ => return None,
        })
    }

    /// The pictures at the ends of what is trimmed, slipped or slid, as it is now.
    pub fn pair(&self, t: &Timeline) -> Option<Pair> {
        let shown = self.last.as_ref()?.2.as_deref().unwrap_or(t);
        match &self.drag {
            // (Of what is stretched the monitor shows nothing: PR-TOOLS-152.)
            Drag::Trim { ends, how } if *how != Trim::Stretch => {
                let (clip, edge) = ends.first()?;
                Pair::at(shown, clip, *edge)
            }
            Drag::Slip { clip } => Pair::slipped(shown, clip),
            Drag::Slide { clip } => Pair::slid(shown, clip),
            _ => None,
        }
    }

    /// What writes down what was shown last, and that.
    pub fn done(self, t: &Timeline) -> Option<(Arc<Timeline>, &'static str, Value)> {
        let (held, _, shown) = self.last?;
        let (id, params) = self.drag.command(t, held)?;
        Some((shown?, id, params))
    }
}

/// To the right what is there earlier comes: the film is pulled along, by frames of the
/// sequence.
fn slipped(t: &Timeline, clip: &PrimPath, by: Time) -> Option<Time> {
    let speed = t.clip(clip)?.1.place.speed / 100.0;
    let by = bae_edit::nearest_frame(t.sequence.frame_rate, by);
    Some(Time((-by.0 as f64 * speed).round() as i64))
}

/// Where the sound of a picture stays on its track up and down only those go that are like
/// the one held.
fn kind(t: &Timeline, track: usize, held: Held) -> Option<TrackKind> {
    let own = t.tracks.get(track).filter(|_| held.apart);
    own.map(|t| t.info.kind)
}

/// How much further from the cut an end of a transition is, that went `by`.
fn outwards(before: bool, by: Time) -> Time {
    if before { -by } else { by }
}

fn paths(t: &Timeline, onto: [Option<usize>; 2]) -> [Option<&PrimPath>; 2] {
    onto.map(|track| Some(&t.tracks.get(track?)?.info.path))
}

impl Drag {
    /// Whether Escape takes it back.
    pub fn edits(&self) -> bool {
        !matches!(self, Drag::Playhead | Drag::Pan { .. })
    }

    fn draft(&self, stage: &Stage, t: &Timeline, held: Held) -> Option<Timeline> {
        let comes = matches!(self, Drag::Guests(_));
        if held.by == Time::ZERO && held.up == 0 && !comes {
            return None;
        }
        if let Drag::Fade { transition, before } = self {
            let laid = bae_edit::grown(t, transition, outwards(*before, held.by))?;
            return Some(t.with_transition(&laid));
        }
        let with = held.fresh.map(|kind| t.with_track(kind));
        let t = with.as_ref().unwrap_or(t);
        let mut draft = Draft::new(stage, t);
        let (by, linked) = (held.by, held.linked);
        let way = match held.insert {
            true => Way::Insert,
            false => Way::Overwrite,
        };
        let done = match self {
            Drag::Guests(all) if all.is_empty() => return None,
            Drag::Guests(all) => {
                let onto = paths(t, held.onto);
                draft.put_in_turn(all, by, onto, way, true).map(drop)
            }
            Drag::Move { clips, track } => {
                let goes = Move {
                    clips,
                    linked,
                    by,
                    up: held.up,
                    of: kind(t, *track, held),
                    way,
                    copies: held.copy,
                    extract: held.extract,
                };
                draft.move_clips(&goes).map(drop)
            }
            Drag::Trim { ends, how } => draft.trim(ends, linked, by, *how, true).map(drop),
            Drag::Slip { clip } => {
                let by = slipped(t, clip, by)?;
                draft.slip(std::slice::from_ref(clip), linked, by).map(drop)
            }
            Drag::Slide { clip } => draft.slide(clip, linked, by).map(drop),
            Drag::Fade { .. }
            | Drag::Frame { .. }
            | Drag::Zoom { .. }
            | Drag::Line(_)
            | Drag::Ramp(_)
            | Drag::Playhead
            | Drag::Pan { .. } => return None,
        };
        done.ok()?;
        Some(draft.plan().on(t))
    }

    /// What puts it there.
    pub fn command(&self, t: &Timeline, held: Held) -> Option<(&'static str, Value)> {
        let (by, linked) = (held.by, held.linked);
        let mode = if held.insert { "insert" } else { "overwrite" };
        Some(match self {
            Drag::Guests(all) => {
                let part = |g: &Guest| {
                    let out = g.source_in + g.duration;
                    json!({"source": g.source, "source_in": g.source_in, "source_out": out})
                };
                let (first, then) = all.split_first()?;
                let then: Vec<_> = then.iter().map(part).collect();
                let [video, audio] = paths(t, held.onto);
                let new: Vec<_> = held.fresh.iter().map(|kind| kind.as_str()).collect();
                let params = json!({
                    "source": first.source, "source_in": first.source_in,
                    "source_out": first.source_in + first.duration,
                    "then": then, "at": by, "mode": mode,
                    "video": video, "audio": audio,
                    "new_tracks": new, "sequence": t.sequence.path,
                });
                ("clip.place", params)
            }
            Drag::Move { clips, track } => {
                let of = kind(t, *track, held).map(TrackKind::as_str);
                let params = json!({
                    "clips": clips, "by": by, "up": held.up, "up_only": of, "mode": mode,
                    "copy": held.copy, "linked": linked, "new_tracks": held.fresh.is_some(),
                    "extract": held.extract,
                });
                ("clip.move", params)
            }
            Drag::Trim { ends, how } => {
                let mode = match how {
                    Trim::Regular => "regular",
                    Trim::Ripple => "ripple",
                    Trim::Roll => "roll",
                    Trim::Stretch => "stretch",
                };
                let end = |e: &Edge| match e {
                    Edge::In => "in",
                    Edge::Out => "out",
                };
                let ends = ends.iter().map(|(c, e)| json!({"clip": c, "edge": end(e)}));
                let ends: Vec<_> = ends.collect();
                let params = json!({"ends": ends, "by": by, "mode": mode, "linked": linked});
                ("clip.trim", params)
            }
            Drag::Slip { clip } => {
                let by = slipped(t, clip, by)?;
                (
                    "clip.slip",
                    json!({"clips": [clip], "by": by, "linked": linked}),
                )
            }
            Drag::Slide { clip } => (
                "clip.slide",
                json!({"clip": clip, "by": by, "linked": linked}),
            ),
            Drag::Fade { transition, before } => (
                "transition.set",
                json!({"transition": transition, "grow": outwards(*before, by)}),
            ),
            Drag::Frame { .. }
            | Drag::Zoom { .. }
            | Drag::Line(_)
            | Drag::Ramp(_)
            | Drag::Playhead
            | Drag::Pan { .. } => return None,
        })
    }
}

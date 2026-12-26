//! Some clips of a sequence as a timeline of their own: what is selected in
//! Premiere when it is sent to BAE.

use bae_model::Time;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::timeline::{Sequence, Timeline, Track};

/// Where a clip is on the timeline.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct ClipPlace {
    pub kind: ClipKind,
    /// The bottom track 0.
    pub track: usize,
    /// In Premiere's ticks (254016000000 a second), as text.
    pub start: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    Video,
    Audio,
}

impl Timeline {
    /// Leaves `clips` of sequence `index` and nothing else in it. It starts
    /// where the first of them did, has the name of that one, and keeps the
    /// transitions between them. How many clips there are.
    pub fn keep(&mut self, index: usize, clips: &[ClipPlace]) -> usize {
        let Some(s) = self.sequences.get_mut(index) else {
            return 0;
        };
        // (Premiere may round to frames.)
        let near = Time(s.frame_rate.frame_duration().0 / 2);
        let wanted = |kind: ClipKind, track: usize, start: Time| {
            clips.iter().any(|c| {
                let at = c
                    .start
                    .parse()
                    .map(|t: i64| Time(t / crate::prproj::TICKS_PER_FLICK));
                let off = at.map(|at| (at - start).0.abs());
                (c.kind, c.track) == (kind, track) && off.is_ok_and(|off| off <= near.0)
            })
        };
        let keep = |tracks: &mut Vec<Track>, kind: ClipKind| {
            for (i, t) in tracks.iter_mut().enumerate() {
                t.clips.retain(|c| wanted(kind, i, c.start));
                let clips = &t.clips;
                t.transitions.retain(|x| {
                    let ends = clips.iter().any(|c| c.end >= x.start && c.end <= x.end);
                    let starts = clips.iter().any(|c| c.start >= x.start && c.start <= x.end);
                    (!x.outgoing || ends) && (!x.incoming || starts)
                });
            }
        };
        keep(&mut s.video, ClipKind::Video);
        keep(&mut s.audio, ClipKind::Audio);
        let pictures = s.video.iter().flat_map(|t| &t.clips);
        let all = pictures.clone().min_by_key(|c| c.start);
        let Some(first) = all.or_else(|| s.clips().min_by_key(|c| c.start)) else {
            return 0;
        };
        let start = s.clips().map(|c| c.start).min().unwrap_or(first.start);
        let end = s.duration();
        if let Some((name, _)) = first.name.rsplit_once('.') {
            s.name = name.to_owned();
        } else if !first.name.is_empty() {
            s.name = first.name.clone();
        }
        s.markers.retain(|m| m.time >= start && m.time < end);
        shift(s, start);
        s.clips().count()
    }
}

fn shift(s: &mut Sequence, by: Time) {
    for m in &mut s.markers {
        m.time -= by;
    }
    // (A clip's keys and markers are in the time of what it shows.)
    for t in s.video.iter_mut().chain(&mut s.audio) {
        for c in &mut t.clips {
            c.start -= by;
            c.end -= by;
        }
        for x in &mut t.transitions {
            x.start -= by;
            x.end -= by;
        }
        // (A track's fader is in the sequence's.)
        for k in &mut t.level.keys {
            k.time -= by;
        }
    }
    (s.mark_in, s.mark_out) = (None, None);
}

//! Where the ends of clips are taken hold of. Around a cut that need not be the same on both
//! sides ([`Ends`]).

use std::collections::BTreeMap;

use bae_edit::query::Clip;
use bae_edit::{Edge, Timeline, Trim};
use bae_model::{PrimPath, Time};

use super::scale::Scale;
use crate::habits::Ends;
use crate::session::{Points, Tool};

/// The pointer: at `x`, with a tool, and the key held that trims the other way.
#[derive(Clone, Copy)]
pub(super) struct Taking<'a> {
    pub x: f32,
    pub tool: Tool,
    pub other: bool,
    pub ends: &'a Ends,
}

/// The ends of `clips`, those of a track, that a press takes hold of.
pub(super) fn at(clips: &[Clip], scale: &Scale, taking: Taking<'_>) -> Option<Points> {
    let Taking {
        x,
        tool,
        other,
        ends: own,
    } = taking;
    let how = match tool {
        Tool::Selection => Trim::Regular,
        Tool::Ripple => Trim::Ripple,
        Tool::Roll => Trim::Roll,
        Tool::Stretch => Trim::Stretch,
        _ => return None,
    };
    // Of the cuts near by the nearest one.
    let near = scale.long(own.right);
    let until = clips.partition_point(|c| c.place.start() <= scale.time(x) + near);
    let around = &clips[until.saturating_sub(4)..until];
    let ends = around.iter().flat_map(|c| [c.place.start(), c.place.end()]);
    let far = |t: &Time| (x - scale.x(*t)).abs();
    let cut = ends.min_by(|a, b| far(a).total_cmp(&far(b)))?;
    let off = x - scale.x(cut);
    let before = around.iter().find(|c| c.place.end() == cut);
    let after = around.iter().find(|c| c.place.start() == cut);
    // (A clip that is only a few points wide is taken in its middle.)
    let third = |c: &Clip| (scale.x(c.place.end()) - scale.x(c.place.start())) / 3.0;
    let left = before.map_or(-own.beside, |c| own.left.max(-third(c)));
    let right = after.map_or(own.beside, |c| own.right.min(third(c)));
    if !(left..right).contains(&off) {
        return None;
    }
    let tail = before.map(|c| (c.path.clone(), Edge::Out));
    let head = after.map(|c| (c.path.clone(), Edge::In));
    let (ends, how) = match (tail, head) {
        (Some(tail), Some(head))
            if how == Trim::Roll || (other && (own.both.0..own.both.1).contains(&off)) =>
        {
            (vec![tail, head], Trim::Roll)
        }
        (Some(tail), Some(_)) if off < own.cut => (vec![tail], how),
        (Some(tail), None) => (vec![tail], how),
        (_, head) => (vec![head?], how),
    };
    let how = match how {
        // (Alone there is nothing to roll against.)
        Trim::Roll if ends.len() < 2 => Trim::Regular,
        Trim::Regular if other => Trim::Ripple,
        how => how,
    };
    Some(Points { ends, how })
}

/// The cuts of a track between two times: the end and the beginning that are there.
pub(super) fn within(clips: &[Clip], from: Time, to: Time) -> Vec<[Option<(PrimPath, Edge)>; 2]> {
    let mut cuts: BTreeMap<Time, [Option<(PrimPath, Edge)>; 2]> = BTreeMap::new();
    for clip in clips {
        let (start, end) = (clip.place.start(), clip.place.end());
        for (at, edge) in [(end, Edge::Out), (start, Edge::In)] {
            if (from..=to).contains(&at) {
                let half = usize::from(edge == Edge::In);
                cuts.entry(at).or_default()[half] = Some((clip.path.clone(), edge));
            }
        }
    }
    cuts.into_values().collect()
}

/// All of them as they are selected; they roll where each has both sides.
pub(super) fn joined(cuts: Vec<[Option<(PrimPath, Edge)>; 2]>) -> Option<Points> {
    let both = cuts.iter().all(|c| c.iter().all(Option::is_some));
    let ends: Vec<_> = cuts.into_iter().flatten().flatten().collect();
    let how = if both { Trim::Roll } else { Trim::Regular };
    (!ends.is_empty()).then_some(Points { ends, how })
}

/// With them the same ends of what those clips are linked with.
pub(super) fn with_links(t: &Timeline, points: &Points) -> Points {
    let time = |c: &Clip, edge: Edge| match edge {
        Edge::In => c.place.start(),
        Edge::Out => c.place.end(),
    };
    let mut ends: Vec<(PrimPath, Edge)> = Vec::new();
    for (clip, edge) in &points.ends {
        let Some((_, own)) = t.clip(clip) else {
            continue;
        };
        let linked = t.linked(clip).into_iter();
        let same = linked.filter(|(track, c)| {
            time(c, *edge) == time(own, *edge) && !t.tracks[*track].info.locked
        });
        for (_, c) in same {
            let end = (c.path.clone(), *edge);
            if !ends.contains(&end) {
                ends.push(end);
            }
        }
    }
    Points {
        ends,
        how: points.how,
    }
}

#[cfg(test)]
mod tests {
    use bae_edit::Place;
    use egui::{Rect, pos2};

    use super::*;

    /// As it was measured, at one and a half pixels a point: the cut at 1313.
    #[test]
    fn around_a_cut() {
        let s = Time::from_seconds;
        let clip = |name: &str, from: f64, to: f64| {
            let path = PrimPath::new(name).unwrap();
            Clip::new(
                path.clone(),
                path,
                Place::new(s(from), Time::ZERO, s(to - from)),
            )
        };
        let clips = [
            clip("/a", 0.0, 10.0),
            clip("/b", 10.0, 20.0),
            clip("/c", 25.0, 30.0),
        ];
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(2000.0, 20.0));
        let scale = Scale {
            area,
            from: Time::ZERO,
            scale: 87.533_333,
        };
        let ends = &crate::habits::PREMIERE.ends;
        let taken = |pixel: i32, tool: Tool, other: bool| {
            let x = scale.x(s(10.0)) + (pixel - 1313) as f32 / 1.5;
            let taking = Taking {
                x,
                tool,
                other,
                ends,
            };
            let points = at(&clips, &scale, taking)?;
            let name = |(c, e): &(PrimPath, Edge)| format!("{}{e:?}", c.name());
            let ends: Vec<_> = points.ends.iter().map(name).collect();
            Some(format!("{} {:?}", ends.join("+"), points.how))
        };
        let is = |pixels: std::ops::RangeInclusive<i32>, ctrl: bool, what: Option<&str>| {
            for pixel in pixels {
                assert_eq!(
                    taken(pixel, Tool::Selection, ctrl).as_deref(),
                    what,
                    "{pixel}"
                );
            }
        };
        is(1290..=1301, false, None);
        is(1302..=1315, false, Some("aOut Regular"));
        is(1316..=1333, false, Some("bIn Regular"));
        is(1334..=1345, false, None);
        is(1302..=1309, true, Some("aOut Ripple"));
        is(1310..=1321, true, Some("aOut+bIn Roll"));
        is(1322..=1333, true, Some("bIn Ripple"));
        assert_eq!(
            taken(1305, Tool::Roll, false).as_deref(),
            Some("aOut+bIn Roll")
        );
        assert_eq!(taken(1305, Tool::Slip, false), None);
        // With nothing on the other side.
        let end = scale.x(s(20.0));
        let taking = Taking {
            x: end + 2.0,
            tool: Tool::Roll,
            other: false,
            ends,
        };
        let points = at(&clips, &scale, taking).unwrap();
        assert_eq!((points.ends.len(), points.how), (1, Trim::Regular));
    }
}

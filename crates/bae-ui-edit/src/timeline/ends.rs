//! Where the ends of clips are taken hold of. Around a cut that is not the same on both sides:
//! so it is in Premiere 26.0.2 (`docs/reference/pr/interaction`), measured pixel by pixel.

use bae_edit::query::Clip;
use bae_edit::{Edge, Timeline, Trim};
use bae_model::PrimPath;

use super::scale::Scale;
use crate::session::{Points, Tool};

/// In points from a cut: from the first to the second it is the clip that ends there, from
/// there to the third the one that begins there.
const LEFT: f32 = -7.7;
const CUT: f32 = 1.7;
const RIGHT: f32 = 13.7;
/// With Ctrl held, both of them between these.
const BOTH: std::ops::Range<f32> = -2.3..5.7;
/// How far beside a clip its end is taken where nothing else is. (Not measured.)
const BESIDE: f32 = 5.0;

/// The ends of `clips`, those of a track, that a press at `x` takes hold of.
pub(super) fn at(clips: &[Clip], scale: &Scale, x: f32, tool: Tool, ctrl: bool) -> Option<Points> {
    let how = match tool {
        Tool::Selection => Trim::Regular,
        Tool::Ripple => Trim::Ripple,
        Tool::Roll => Trim::Roll,
        _ => return None,
    };
    // Of the cuts near by the nearest one.
    let near = scale.long(RIGHT);
    let until = clips.partition_point(|c| c.place.start() <= scale.time(x) + near);
    let around = &clips[until.saturating_sub(4)..until];
    let ends = around.iter().flat_map(|c| [c.place.start(), c.place.end()]);
    let far = |t: &bae_model::Time| (x - scale.x(*t)).abs();
    let cut = ends.min_by(|a, b| far(a).total_cmp(&far(b)))?;
    let off = x - scale.x(cut);
    let before = around.iter().find(|c| c.place.end() == cut);
    let after = around.iter().find(|c| c.place.start() == cut);
    // (A clip that is only a few points wide is taken in its middle.)
    let third = |c: &Clip| (scale.x(c.place.end()) - scale.x(c.place.start())) / 3.0;
    let left = before.map_or(-BESIDE, |c| LEFT.max(-third(c)));
    let right = after.map_or(BESIDE, |c| RIGHT.min(third(c)));
    if !(left..right).contains(&off) {
        return None;
    }
    let tail = before.map(|c| (c.path.clone(), Edge::Out));
    let head = after.map(|c| (c.path.clone(), Edge::In));
    let (ends, how) = match (tail, head) {
        (Some(tail), Some(head)) if how == Trim::Roll || (ctrl && BOTH.contains(&off)) => {
            (vec![tail, head], Trim::Roll)
        }
        (Some(tail), Some(_)) if off < CUT => (vec![tail], how),
        (Some(tail), None) => (vec![tail], how),
        (_, head) => (vec![head?], how),
    };
    let how = match how {
        // (Alone there is nothing to roll against.)
        Trim::Roll if ends.len() < 2 => Trim::Regular,
        Trim::Regular if ctrl => Trim::Ripple,
        how => how,
    };
    Some(Points { ends, how })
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
        let same = linked.filter(|(_, c)| time(c, *edge) == time(own, *edge));
        ends.extend(same.map(|(_, c)| (c.path.clone(), *edge)));
    }
    Points {
        ends,
        how: points.how,
    }
}

#[cfg(test)]
mod tests {
    use bae_edit::Place;
    use bae_model::Time;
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
        let taken = |pixel: i32, tool: Tool, ctrl: bool| {
            let x = scale.x(s(10.0)) + (pixel - 1313) as f32 / 1.5;
            let points = at(&clips, &scale, x, tool, ctrl)?;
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
        let points = at(&clips, &scale, end + 2.0, Tool::Roll, false).unwrap();
        assert_eq!((points.ends.len(), points.how), (1, Trim::Regular));
    }
}

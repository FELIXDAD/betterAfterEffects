//! Clipping paths of several outlines (a ring, words turned into outlines) said with masks: each
//! outline is one, and a hole takes away from what the outlines around it show.

use bae_model::BezierPath;
use bae_model::ColdSort as _;
use bae_vector::path::{reversed, to_bez_path};
use kurbo::{ParamCurve as _, ParamCurveDeriv as _, Point, Rect, Shape as _};

struct Outline {
    curve: kurbo::BezPath,
    bounds: Rect,
    area: f64,
    /// A point just inside its edge. `None`: it has no inside.
    inside: Option<Point>,
}

impl Outline {
    fn of(path: &BezierPath) -> Self {
        let mut curve = to_bez_path(path);
        if !path.closed {
            curve.close_path();
        }
        let bounds = curve.bounding_box();
        let step = bounds.width().max(bounds.height()) * 1e-4;
        let inside = curve.segments().find_map(|segment| {
            let along = segment.to_cubic().deriv().eval(0.5).to_vec2();
            if along.hypot() < 1e-9 {
                return None;
            }
            let aside = kurbo::Vec2::new(-along.y, along.x).normalize() * step;
            let middle = segment.eval(0.5);
            let mut sides = [middle + aside, middle - aside].into_iter();
            sides.find(|p| curve.winding(*p) != 0)
        });
        Self {
            area: curve.area().abs(),
            curve,
            bounds,
            inside,
        }
    }

    fn winding(&self, at: Point) -> i32 {
        if self.bounds.contains(at) {
            self.curve.winding(at)
        } else {
            0
        }
    }
}

/// `path` without crossing itself, where that matters: a mask is empty where its outline goes
/// around twice, a clipping path is not unless its rule is `even_odd`.
fn uncrossed(path: &BezierPath, even_odd: bool) -> Option<Vec<BezierPath>> {
    // What has fewer does not go around anything twice; for more it takes long.
    if !(5..=2000).contains(&path.vertices.len()) {
        return None;
    }
    let mut curve = to_bez_path(path);
    if !path.closed {
        curve.close_path();
    }
    let parts = bae_vector::operators::uncrossed(&curve, even_odd)?;
    let parts = bae_vector::path::from_bez_path(&parts);
    (!parts.is_empty()).then_some(parts)
}

/// The outlines of `clip` (non-zero rule), what is around others before them, and whether each
/// adds to what the ones before it show or takes away from it.
pub(crate) fn steps(clip: &[BezierPath]) -> Vec<(BezierPath, bool)> {
    let simple = |p: &BezierPath| uncrossed(p, false).unwrap_or_else(|| vec![p.clone()]);
    let clip: Vec<BezierPath> = clip.iter().flat_map(simple).collect();
    let clip = clip.as_slice();
    if let [one] = clip {
        return vec![(one.clone(), true)];
    }
    let outlines: Vec<_> = clip.iter().map(Outline::of).collect();
    let mut order: Vec<_> = (0..clip.len()).collect();
    order.cold_sort_by(|a, b| outlines[*b].area.total_cmp(&outlines[*a].area));
    let adds = |i: usize| {
        let at = outlines[i].inside?;
        Some(outlines.iter().map(|o| o.winding(at)).sum::<i32>() != 0)
    };
    let step = |i: usize| Some((clip[i].clone(), adds(i)?));
    order.into_iter().filter_map(step).collect()
}

/// Outlines of the even-odd rule, turned round where the non-zero rule would show another thing,
/// and taken apart where they cross themselves.
pub(crate) fn nonzero(clip: &mut Vec<BezierPath>) {
    if clip.iter().any(|p| uncrossed(p, true).is_some()) {
        let simple = |p: BezierPath| uncrossed(&p, true).unwrap_or_else(|| vec![p]);
        *clip = std::mem::take(clip).into_iter().flat_map(simple).collect();
    }
    if clip.len() < 2 {
        return;
    }
    let outlines: Vec<_> = clip.iter().map(Outline::of).collect();
    for (path, outline) in clip.iter_mut().zip(&outlines) {
        let Some(at) = outline.inside else { continue };
        let around = outlines.iter().filter(|o| o.winding(at) % 2 != 0).count();
        if (around % 2 == 1) != (outline.winding(at) > 0) {
            *path = reversed(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(at: f64, size: f64, round: bool) -> BezierPath {
        let (a, b) = (at, at + size);
        let path = BezierPath {
            vertices: vec![[a, a], [b, a], [b, b], [a, b]],
            in_tangents: vec![[0.0; 2]; 4],
            out_tangents: vec![[0.0; 2]; 4],
            closed: true,
            feather: Vec::new(),
        };
        if round { path } else { reversed(&path) }
    }

    fn told(clip: &[BezierPath]) -> Vec<(f64, bool)> {
        let size = |p: &BezierPath| to_bez_path(p).bounding_box().width();
        let steps = steps(clip).into_iter();
        steps.map(|(p, adds)| (size(&p), adds)).collect()
    }

    /// A star in one line: full by the non-zero rule, with a hole by the other. As masks, which
    /// go by the even-odd rule, both are as they were.
    #[test]
    fn a_crossed_outline_is_filled_by_its_rule() {
        let point = |i: usize| {
            let a = (i * 2) as f64 / 5.0 * std::f64::consts::TAU;
            [100.0 * a.sin(), -100.0 * a.cos()]
        };
        let star = BezierPath {
            vertices: (0..5).map(point).collect(),
            in_tangents: vec![[0.0; 2]; 5],
            out_tangents: vec![[0.0; 2]; 5],
            closed: true,
            feather: Vec::new(),
        };
        // Whether masks of these steps show the middle, an arm, a place between two arms.
        let shown = |clip: &[BezierPath]| {
            [[0.0, 0.0], [0.0, -70.0], [0.0, 70.0]].map(|[x, y]| {
                steps(clip).iter().fold(false, |on, (path, adds)| {
                    let inside = to_bez_path(path).winding(Point::new(x, y)) % 2 != 0;
                    if inside { *adds } else { on }
                })
            })
        };
        assert_eq!(shown(std::slice::from_ref(&star)), [true, true, false]);
        let mut open = star.clone();
        open.closed = false;
        assert_eq!(shown(&[open]), [true, true, false]);
        let mut hollow = vec![star];
        nonzero(&mut hollow);
        assert_eq!(shown(&hollow), [false, true, false]);
        // What does not cross itself stays the outline it is.
        let plain = square(0.0, 100.0, true);
        assert_eq!(steps(std::slice::from_ref(&plain)), [(plain, true)]);
    }

    #[test]
    fn a_hole_takes_away_and_what_is_in_it_adds() {
        // Given in any order, and mirrored.
        for round in [true, false] {
            let clip = [
                square(40.0, 20.0, round),
                square(0.0, 100.0, round),
                square(200.0, 50.0, round),
                square(20.0, 60.0, !round),
            ];
            let want = [(100.0, true), (60.0, false), (50.0, true), (20.0, true)];
            assert_eq!(told(&clip), want);
        }
        // Drawn the same way round, the inner one is no hole.
        let clip = [square(0.0, 100.0, true), square(20.0, 60.0, true)];
        assert_eq!(told(&clip), [(100.0, true), (60.0, true)]);
    }

    #[test]
    fn the_even_odd_rule_makes_holes_whichever_way_they_are_drawn() {
        for ways in 0..8 {
            let way = |i: i32| ways >> i & 1 == 1;
            let mut clip = vec![
                square(0.0, 100.0, way(0)),
                square(20.0, 60.0, way(1)),
                square(40.0, 20.0, way(2)),
            ];
            nonzero(&mut clip);
            assert_eq!(told(&clip), [(100.0, true), (60.0, false), (20.0, true)]);
        }
    }

    #[test]
    fn an_open_outline_is_closed_and_one_without_an_inside_is_left_out() {
        let mut open = square(20.0, 60.0, false);
        open.closed = false;
        let mut line = square(0.0, 10.0, true);
        line.vertices.iter_mut().for_each(|v| v[1] = 0.0);
        let clip = [square(0.0, 100.0, true), open, line];
        assert_eq!(told(&clip), [(100.0, true), (60.0, false)]);
    }
}

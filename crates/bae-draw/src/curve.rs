//! The curvature tool: a curve through points, whose handles follow from where the points are. As
//! much as it can it is a circle: where a point and those beside it lie on one, so do the pieces.

use bae_model::outline::Contour;
use bae_vector::kurbo::{Affine, Point, Vec2};

use crate::place;

/// Which contour's anchors have other handles when `changed` is new or was moved, and these, in the
/// contour's own coordinates: `(anchor, into, out)`. `to`: from there to where a circle is one.
pub fn handles(contour: &Contour, to: Affine, changed: usize) -> Vec<(usize, [f64; 2], [f64; 2])> {
    let count = contour.anchors.len();
    let back = to.inverse();
    if changed >= count || !back.is_finite() {
        return Vec::new();
    }
    let curve = Curve {
        at: contour
            .anchors
            .iter()
            .map(|a| to * place::point(a.at))
            .collect(),
        smooth: contour.anchors.iter().map(|a| a.smooth).collect(),
        closed: contour.closed && count > 2,
    };
    let origin = back * Point::ZERO;
    let own = |v: Vec2| {
        let v = back * v.to_point() - origin;
        [v.x, v.y]
    };
    let mut which = vec![changed];
    for way in [false, true] {
        let Some(next) = curve.beside(changed, way) else {
            continue;
        };
        which.push(next);
        // (The end of a piece whose other end turned goes with that.)
        which.extend(curve.beside(next, way).filter(|i| curve.way(*i).is_none()));
    }
    which.sort_unstable();
    which.dedup();
    let one = |i: usize| (i, own(curve.handle(i, false)), own(curve.handle(i, true)));
    which.into_iter().map(one).collect()
}

struct Curve {
    at: Vec<Point>,
    smooth: Vec<bool>,
    closed: bool,
}

impl Curve {
    /// The anchor after `i`, or before it.
    fn beside(&self, i: usize, after: bool) -> Option<usize> {
        let last = self.at.len() - 1;
        match (after, self.closed) {
            (true, _) if i < last => Some(i + 1),
            (false, _) if i > 0 => Some(i - 1),
            (true, true) => Some(0),
            (false, true) => Some(last),
            _ => None,
        }
    }

    /// The way the curve goes at a smooth anchor between two others, one long: along the circle
    /// through the three.
    fn way(&self, i: usize) -> Option<Vec2> {
        let before = self.beside(i, false).filter(|_| self.smooth[i])?;
        let after = self.beside(i, true)?;
        let (a, b) = (self.at[i] - self.at[before], self.at[after] - self.at[i]);
        if a.hypot2() == 0.0 || b.hypot2() == 0.0 {
            return None;
        }
        let way = a / a.hypot2() + b / b.hypot2();
        // (There and back on one line: across it.)
        Some(
            match way.hypot() > 1e-9 * (a.hypot().recip() + b.hypot().recip()) {
                true => way.normalize(),
                false => Vec2::new(-a.y, a.x).normalize(),
            },
        )
    }

    /// The handle of `i` towards the anchor after it, or before it.
    fn handle(&self, i: usize, after: bool) -> Vec2 {
        let Some(next) = self.beside(i, after) else {
            return Vec2::ZERO;
        };
        let chord = self.at[next] - self.at[i];
        let long = chord.hypot();
        if long == 0.0 {
            return Vec2::ZERO;
        }
        let along = chord / long;
        // (Away from `i`; the way of an anchor goes on.)
        let turned = |way: Vec2| if after { way } else { -way };
        let way = match (self.way(i), self.way(next)) {
            (Some(way), _) => turned(way),
            // As the other end, seen in a mirror between the two.
            (None, Some(other)) => {
                let other = -turned(other);
                other - along * (2.0 * other.dot(along))
            }
            (None, None) => return Vec2::ZERO,
        };
        // A third of the way where it is straight, on a circle what that takes.
        let half = way.dot(along).clamp(-1.0, 1.0).acos() / 2.0;
        way * (long / (3.0 * half.cos().powi(2)).max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::outline::Anchor;
    use bae_vector::kurbo::Shape as _;

    fn through(points: &[(f64, f64, bool)], closed: bool, to: Affine) -> Contour {
        let anchors = points.iter().map(|(x, y, smooth)| Anchor {
            smooth: *smooth,
            ..Anchor::corner([*x, *y])
        });
        let mut contour = Contour {
            anchors: anchors.collect(),
            closed,
        };
        for i in 0..contour.anchors.len() {
            for (n, into, out) in handles(&contour, to, i) {
                (contour.anchors[n].into, contour.anchors[n].out) = (into, out);
            }
        }
        contour
    }

    fn far_from_circle(contour: &Contour, to: Affine, middle: (f64, f64), radius: f64) -> f64 {
        use bae_vector::kurbo::ParamCurve as _;
        let path = to * place::bez_path(&bae_model::outline::Outline::new(vec![contour.clone()]));
        let all = path
            .segments()
            .flat_map(|s| (0..=8).map(move |k| s.eval(f64::from(k) / 8.0)));
        let off = all.map(|p| (p.distance(Point::from(middle)) - radius).abs());
        off.fold(0.0, f64::max)
    }

    #[test]
    fn points_of_a_circle_give_a_circle() {
        let s = 0.5_f64.sqrt() * 10.0;
        // Four around, unevenly; three of an arc, whose ends have handles, too.
        let all = [
            (10.0, 0.0, true),
            (s, s, true),
            (-10.0, 0.0, true),
            (0.0, -10.0, true),
        ];
        let one = through(&all, true, Affine::IDENTITY);
        assert!(far_from_circle(&one, Affine::IDENTITY, (0.0, 0.0), 10.0) < 0.2);
        let arc = through(&all[..3], false, Affine::IDENTITY);
        assert!(far_from_circle(&arc, Affine::IDENTITY, (0.0, 0.0), 10.0) < 0.2);
        assert!(arc.anchors[0].out != [0.0; 2] && arc.anchors[0].into == [0.0; 2]);
        // In coordinates that are stretched it is one where it is seen.
        let to = Affine::scale_non_uniform(2.0, 1.0);
        let wide = all.map(|(x, y, smooth)| (x / 2.0, y, smooth));
        assert!(far_from_circle(&through(&wide, true, to), to, (0.0, 0.0), 10.0) < 0.2);
    }

    #[test]
    fn straight_where_nothing_bends_it() {
        let two = through(
            &[(0.0, 0.0, true), (10.0, 0.0, true)],
            false,
            Affine::IDENTITY,
        );
        assert!(
            two.anchors
                .iter()
                .all(|a| a.into == [0.0; 2] && a.out == [0.0; 2])
        );
        // Between two corners, and through points in one line.
        let corner = [
            (0.0, 0.0, true),
            (10.0, 0.0, false),
            (20.0, 10.0, false),
            (30.0, 0.0, true),
        ];
        let own = through(&corner, false, Affine::IDENTITY);
        assert_eq!(
            (own.anchors[1].out, own.anchors[2].into),
            ([0.0; 2], [0.0; 2])
        );
        let line = [(0.0, 0.0, true), (10.0, 0.0, true), (30.0, 0.0, true)];
        let line = through(&line, false, Affine::IDENTITY);
        let area = place::bez_path(&bae_model::outline::Outline::new(vec![line.clone()]));
        assert!(area.bounding_box().height() < 1e-9, "{line:?}");
        // Only what is beside the changed one has other handles.
        let many = (0..9).map(|i| (f64::from(i) * 10.0, f64::from(i % 2) * 5.0, true));
        let many = through(&many.collect::<Vec<_>>(), false, Affine::IDENTITY);
        let changed: Vec<usize> = handles(&many, Affine::IDENTITY, 4)
            .iter()
            .map(|h| h.0)
            .collect();
        assert_eq!(changed, [3, 4, 5]);
        let changed: Vec<usize> = handles(&many, Affine::IDENTITY, 2)
            .iter()
            .map(|h| h.0)
            .collect();
        assert_eq!(changed, [0, 1, 2, 3]);
    }
}

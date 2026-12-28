//! The reshape tool: a path is pulled at one point, and the rest of it goes along the less the
//! further it is from there, measured along the path: the ends of an open one stay where they are.

use bae_model::outline::{Anchor, Contour, Outline};
use bae_vector::kurbo::{
    ParamCurve as _, ParamCurveArclen as _, ParamCurveNearest as _, Point, Vec2,
};

use crate::commands::split;
use crate::place;

/// How exactly lengths are measured, in points.
const EXACT: f64 = 0.01;

/// The point of a contour that is nearest to `at`: which anchor it is, one more where there was
/// none within `near`, and the contour with that. And how far it is.
pub fn hold(contour: &Contour, at: Point, near: f64) -> Option<(Contour, usize, f64)> {
    let far = |a: &Anchor| place::point(a.at).distance(at);
    let anchors = contour.anchors.iter().enumerate();
    let nearest = anchors.map(|(i, a)| (i, far(a)));
    let nearest = nearest.min_by(|a, b| a.1.total_cmp(&b.1))?;
    if nearest.1 <= near {
        return Some((contour.clone(), nearest.0, nearest.1));
    }
    let path = place::bez_path(&Outline::new(vec![contour.clone()]));
    let pieces = path.segments().enumerate();
    let on = pieces.map(|(i, piece)| (i, piece.nearest(at, EXACT)));
    let (piece, on) = on.min_by(|a, b| a.1.distance_sq.total_cmp(&b.1.distance_sq))?;
    let with = split(contour, piece, on.t)?;
    Some((with, piece + 1, on.distance_sq.sqrt()))
}

/// `contour` with the anchor `held` moved `by`.
pub fn pulled(contour: &Contour, held: usize, by: Vec2) -> Contour {
    let count = contour.anchors.len();
    let path = place::bez_path(&Outline::new(vec![contour.clone()]));
    let mut long: Vec<f64> = path.segments().map(|s| s.arclen(EXACT)).collect();
    long.resize(count, 0.0);
    // How far each is along the path from the beginning.
    let at: Vec<f64> = long
        .iter()
        .scan(0.0, |sum, long| {
            let now = *sum;
            *sum += long;
            Some(now)
        })
        .collect();
    let whole: f64 = long.iter().sum();
    let mut out = contour.clone();
    for (i, anchor) in out.anchors.iter_mut().enumerate() {
        let way = (at[i] - at[held]).abs();
        let (far, most) = match contour.closed {
            true => (way.min(whole - way), whole / 2.0),
            false if i < held => (way, at[held]),
            false => (way, at[count - 1] - at[held]),
        };
        // (The end itself, where that is what is held.)
        let part = match i == held {
            true => 1.0,
            false if most <= 0.0 => 0.0,
            false => (1.0 - far / most).clamp(0.0, 1.0),
        };
        anchor.at = [anchor.at[0] + by.x * part, anchor.at[1] + by.y * part];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_stay_and_the_rest_goes_along() {
        let anchors = [0.0, 10.0, 20.0, 30.0, 40.0].map(|x| Anchor::corner([x, 0.0]));
        let line = Contour {
            anchors: anchors.to_vec(),
            closed: false,
        };
        let (line, held, far) = hold(&line, Point::new(20.5, 0.0), 1.0).unwrap();
        assert_eq!((line.anchors.len(), held, far), (5, 2, 0.5));
        let now = pulled(&line, held, Vec2::new(0.0, 8.0));
        let down: Vec<f64> = now.anchors.iter().map(|a| a.at[1]).collect();
        assert_eq!(down, [0.0, 4.0, 8.0, 4.0, 0.0]);
        // Between two of them there is one more; at an end everything but the other one goes.
        let (more, held, _) = hold(&line, Point::new(15.0, 2.0), 1.0).unwrap();
        assert_eq!((more.anchors.len(), held), (6, 2));
        let end = pulled(&line, 0, Vec2::new(0.0, 8.0));
        assert_eq!((end.anchors[0].at[1], end.anchors[4].at[1]), (8.0, 0.0));
        // Of a closed one the other side stays.
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let closed = Contour {
            anchors: corners.map(Anchor::corner).to_vec(),
            closed: true,
        };
        let now = pulled(&closed, 0, Vec2::new(-4.0, 0.0));
        let across: Vec<f64> = now.anchors.iter().map(|a| a.at[0]).collect();
        assert_eq!(across, [-4.0, 8.0, 10.0, -2.0]);
    }
}

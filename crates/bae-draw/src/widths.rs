//! Strokes that are not equally wide all along: `stroke:profile` says at some places how far each
//! side is from the path, and between these the width goes over smoothly.

use bae_model::Value;
use bae_vector::kurbo::BezPath;
use bae_vector::{StrokeStyle, variable_stroke};

/// A place along a path: its part of the length, and how wide the left and the right side are
/// there, of half the stroke's width.
pub type Place = [f64; 3];

/// More places than this nobody makes.
pub const MOST: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Widths(Vec<Place>);

impl Widths {
    /// `None`: it is equally wide.
    pub fn of(value: Option<&Value>) -> Option<Self> {
        let Some(Value::FloatList(all)) = value else {
            return None;
        };
        let places = all.as_chunks::<3>().0.iter().copied();
        Self::new(places.collect())
    }

    pub fn new(mut places: Vec<Place>) -> Option<Self> {
        places.retain(|p| p.iter().all(|v| v.is_finite()));
        places.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for place in &mut places {
            place[0] = place[0].clamp(0.0, 1.0);
            place[1..].iter_mut().for_each(|w| *w = w.max(0.0));
        }
        places.truncate(MOST);
        let even = places.iter().all(|p| p[1] == 1.0 && p[2] == 1.0);
        (!even).then_some(Widths(places))
    }

    pub fn places(&self) -> &[Place] {
        &self.0
    }

    pub fn value(&self) -> Value {
        Value::FloatList(self.0.concat())
    }

    /// The widest it is.
    pub fn most(&self) -> f64 {
        let all = self.0.iter().flat_map(|p| [p[1], p[2]]);
        all.fold(0.0, f64::max)
    }

    /// How wide both sides are at `t`: a curve through the places that goes no farther than they.
    pub fn at(&self, t: f64) -> [f64; 2] {
        let all = &self.0;
        let next = all.partition_point(|p| p[0] <= t);
        let (Some(a), Some(b)) = (next.checked_sub(1).map(|i| all[i]), all.get(next)) else {
            // Before the first and after the last one it is as there.
            let end = if next == 0 { all.first() } else { all.last() };
            return end.map_or([1.0; 2], |p| [p[1], p[2]]);
        };
        let long = b[0] - a[0];
        if long <= 1e-12 {
            return [b[1], b[2]];
        }
        let u = (t - a[0]) / long;
        [1, 2].map(|side| {
            let (from, to) = (a[side], b[side]);
            let (m0, m1) = (self.slope(next - 1, side), self.slope(next, side));
            let (u2, u3) = (u * u, u * u * u);
            let value = (2.0 * u3 - 3.0 * u2 + 1.0) * from
                + (u3 - 2.0 * u2 + u) * long * m0
                + (3.0 * u2 - 2.0 * u3) * to
                + (u3 - u2) * long * m1;
            value.max(0.0)
        })
    }

    /// How fast a side gets wider at place `i`: not at all where it is widest or narrowest, else
    /// between what it does before and after it.
    fn slope(&self, i: usize, side: usize) -> f64 {
        let all = &self.0;
        let between = |a: usize, b: usize| {
            let long = all[b][0] - all[a][0];
            if long <= 1e-12 {
                return 0.0;
            }
            (all[b][side] - all[a][side]) / long
        };
        let before = i.checked_sub(1).map(|b| between(b, i));
        let after = (i + 1 < all.len()).then(|| between(i, i + 1));
        match (before, after) {
            (Some(a), Some(b)) if a * b <= 0.0 => 0.0,
            (Some(a), Some(b)) => 2.0 * a * b / (a + b),
            // (At an end it is steeper than on the way: it comes from the outside.)
            (Some(one), None) | (None, Some(one)) => 1.5 * one,
            (None, None) => 0.0,
        }
    }

    /// Where it is looked at: often enough for straight edges between.
    fn breaks(&self) -> Vec<f64> {
        const PARTS: usize = 16;
        let mut out = Vec::with_capacity(self.0.len() * PARTS);
        for ends in self.0.windows(2) {
            let long = ends[1][0] - ends[0][0];
            out.extend((0..PARTS).map(|i| ends[0][0] + long * i as f64 / PARTS as f64));
        }
        out.extend(self.0.last().map(|p| p[0]));
        out.retain(|t| *t > 0.0 && *t < 1.0);
        out
    }

    /// What the stroke covers, in the path's coordinates.
    pub fn outline(&self, path: &BezPath, style: &StrokeStyle, tolerance: f64) -> BezPath {
        let sides = |t: f64| self.at(t);
        variable_stroke::with_sides(path, style, &self.breaks(), &sides, tolerance)
    }

    /// The other way round, or with its sides changed over.
    #[must_use]
    pub fn flipped(&self, along: bool) -> Self {
        let one = |p: &Place| match along {
            true => [1.0 - p[0], p[1], p[2]],
            false => [p[0], p[2], p[1]],
        };
        let mut all: Vec<Place> = self.0.iter().map(one).collect();
        all.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Widths(all)
    }
}

/// Those to choose from, with what they are called.
pub const KNOWN: &[(&str, &[Place])] = &[
    (
        "Pointed Ends",
        &[[0.0, 0.0, 0.0], [0.5, 1.0, 1.0], [1.0, 0.0, 0.0]],
    ),
    ("Pointed End", &[[0.0, 1.0, 1.0], [1.0, 0.0, 0.0]]),
    ("Pointed Start", &[[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]]),
    (
        "Narrow Middle",
        &[[0.0, 1.0, 1.0], [0.5, 0.15, 0.15], [1.0, 1.0, 1.0]],
    ),
    (
        "Drop",
        &[
            [0.0, 0.0, 0.0],
            [0.75, 1.0, 1.0],
            [0.92, 0.8, 0.8],
            [1.0, 0.0, 0.0],
        ],
    ),
    (
        "One Side",
        &[[0.0, 0.0, 0.0], [0.5, 2.0, 0.0], [1.0, 0.0, 0.0]],
    ),
];

#[cfg(test)]
mod tests {
    use bae_vector::kurbo::Shape as _;

    use super::*;

    #[test]
    fn a_width_goes_smoothly_through_its_places() {
        let lens = Widths::new(KNOWN[0].1.to_vec()).unwrap();
        for (t, is) in [(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)] {
            assert_eq!(lens.at(t), [is; 2]);
        }
        let all: Vec<f64> = (0..=100).map(|i| lens.at(i as f64 / 100.0)[0]).collect();
        assert!(all[..=50].is_sorted() && all[50..].iter().rev().is_sorted());
        assert!(all.iter().all(|w| (0.0..=1.0).contains(w)));
        assert!(all[25] > 0.5, "round, not straight: {}", all[25]);
        assert_eq!(Widths::new(vec![[0.0, 1.0, 1.0], [1.0, 1.0, 1.0]]), None);
        let one = Widths::new(KNOWN[5].1.to_vec()).unwrap();
        assert_eq!(one.flipped(false).at(0.5), [0.0, 2.0]);
        let end = Widths::new(KNOWN[1].1.to_vec()).unwrap();
        assert_eq!(end.flipped(true).at(0.0), [0.0; 2]);
        assert_eq!(
            end.value(),
            Value::FloatList(vec![0.0, 1.0, 1.0, 1.0, 0.0, 0.0])
        );
    }

    #[test]
    fn an_outline_is_as_wide_as_it_says() {
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((100.0, 0.0));
        let style = StrokeStyle {
            width: 20.0,
            ..StrokeStyle::default()
        };
        let lens = Widths::new(KNOWN[0].1.to_vec()).unwrap();
        let outline = lens.outline(&path, &style, 0.05);
        let around = outline.bounding_box();
        assert!((around.height() - 20.0).abs() < 1e-6, "{around:?}");
        let area = outline.area().abs();
        assert!(area > 1000.0 && area < 2000.0, "{area}");
    }
}

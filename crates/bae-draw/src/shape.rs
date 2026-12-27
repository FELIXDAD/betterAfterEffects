//! The outline of a path: its own, or the one a live shape's numbers make.

use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{PrimView, Value};

/// How far a handle is out for a quarter of a circle, of its radius.
const ROUND: f64 = 0.552_284_749_830_793_4;

/// What a live shape is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Numbers {
    pub size: [f64; 2],
    /// Radii, from the top left one on, clockwise.
    pub corners: [f64; 4],
    /// Of a polygon, or points of a star.
    pub sides: u32,
    /// Percent.
    pub inner: f64,
    /// Degrees, of an ellipse that is a pie.
    pub pie: [f64; 2],
}

/// The outline of a live shape about its middle.
pub fn of(shape: &str, numbers: &Numbers) -> Option<Outline> {
    let corners = numbers.corners.map(|r| (r, "round".to_owned()));
    made(shape, numbers, &corners)
}

fn made(shape: &str, n: &Numbers, corners: &[(f64, String); 4]) -> Option<Outline> {
    let [w, h] = n.size.map(|v| v / 2.0);
    let contour = |closed, anchors| Some(Outline::new(vec![Contour { closed, anchors }]));
    match shape {
        "rectangle" => contour(true, rectangle([w, h], corners)),
        "ellipse" => contour(true, ellipse([w, h], n.pie[0], n.pie[1])),
        "line" => contour(false, [[-w, -h], [w, h]].map(Anchor::corner).to_vec()),
        "polygon" | "star" => {
            let inner = (shape == "star").then_some(n.inner / 100.0);
            let sides = n.sides.clamp(3, 1000) as usize;
            contour(true, spokes([w, h], sides, inner))
        }
        _ => None,
    }
}

/// The outline of an `ArtPath` in its own coordinates.
pub fn outline(path: &PrimView<'_>) -> Option<Outline> {
    let kind = path.value("shape:kind").and_then(Value::as_str);
    let kind = kind.unwrap_or("none");
    if kind == "none" {
        return match path.value("path")? {
            Value::Outline(outline) => Some((**outline).clone()),
            _ => None,
        };
    }
    let number = |attr: &str, or: f64| path.value(attr).and_then(Value::as_f64).unwrap_or(or);
    let corner = |n: u32| {
        let kind = path.value(&format!("shape:corner_kind_{n}"));
        let kind = kind.and_then(Value::as_str).unwrap_or("round").to_owned();
        (number(&format!("shape:corner_{n}"), 0.0), kind)
    };
    let corners = match kind {
        "rectangle" => [1, 2, 3, 4].map(corner),
        _ => <[(f64, String); 4]>::default(),
    };
    let numbers = Numbers {
        size: match path.value("shape:size") {
            Some(Value::Vec2(size)) => *size,
            _ => [100.0; 2],
        },
        corners: [0.0; 4],
        sides: number("shape:sides", 6.0).clamp(3.0, 1000.0) as u32,
        inner: number("shape:inner", 50.0),
        pie: ["shape:pie_start", "shape:pie_end"].map(|attr| number(attr, 0.0)),
    };
    made(kind, &numbers, &corners)
}

/// From the top left corner on, clockwise. Radii that do not fit are made smaller together.
fn rectangle([w, h]: [f64; 2], corners: &[(f64, String); 4]) -> Vec<Anchor> {
    let (w, h) = (w.abs(), h.abs());
    let radius = |i: usize| corners[i % 4].0.max(0.0);
    let side = |i: usize| {
        if i.is_multiple_of(2) {
            2.0 * w
        } else {
            2.0 * h
        }
    };
    let fits = (0..4).map(|i| {
        let both = radius(i) + radius(i + 1);
        if both > side(i) { side(i) / both } else { 1.0 }
    });
    let fits = fits.fold(1.0, f64::min);
    // The corner, the way from it back to the side before, and on along the next one.
    let places = [
        ([-w, -h], [0.0, 1.0], [1.0, 0.0]),
        ([w, -h], [-1.0, 0.0], [0.0, 1.0]),
        ([w, h], [0.0, -1.0], [-1.0, 0.0]),
        ([-w, h], [1.0, 0.0], [0.0, -1.0]),
    ];
    let mut out = Vec::new();
    for (i, (corner, back, on)) in places.into_iter().enumerate() {
        let r = radius(i) * fits;
        if r <= 0.0 {
            out.push(Anchor::corner(corner));
            continue;
        }
        let at = |way: [f64; 2]| [corner[0] + way[0] * r, corner[1] + way[1] * r];
        let (mut a, mut b) = (Anchor::corner(at(back)), Anchor::corner(at(on)));
        let by = |way: [f64; 2], k: f64| way.map(|v| v * r * k);
        match corners[i].1.as_str() {
            "chamfer" => {}
            "inverted_round" => (a.out, b.into) = (by(on, ROUND), by(back, ROUND)),
            _ => (a.out, b.into) = (by(back, -ROUND), by(on, -ROUND)),
        }
        out.extend([a, b]);
    }
    out
}

/// Clockwise from the right. `start` to `end`, degrees counterclockwise: what is there of a pie;
/// the same: all of it.
fn ellipse([w, h]: [f64; 2], start: f64, end: f64) -> Vec<Anchor> {
    let whole = (end - start).rem_euclid(360.0) == 0.0;
    let (from, by) = match whole {
        true => (0.0, 360.0),
        // (On the page y runs down: the other way round.)
        false => (-end, (end - start).rem_euclid(360.0)),
    };
    let parts = (by / 90.0).ceil().max(1.0) as usize;
    let step = (by / parts as f64).to_radians();
    let reach = 4.0 / 3.0 * (step / 4.0).tan();
    let one = |i: usize| {
        let a = from.to_radians() + step * i as f64;
        let (sin, cos) = a.sin_cos();
        let handle = [-sin * w * reach, cos * h * reach];
        Anchor {
            at: [cos * w, sin * h],
            into: handle.map(|v| -v),
            out: handle,
            smooth: true,
            ..Anchor::default()
        }
    };
    if whole {
        return (0..parts).map(one).collect();
    }
    let mut out: Vec<Anchor> = (0..=parts).map(one).collect();
    if let [first, .., last] = out.as_mut_slice() {
        (first.into, first.smooth) = ([0.0; 2], false);
        (last.out, last.smooth) = ([0.0; 2], false);
    }
    out.push(Anchor::corner([0.0; 2]));
    out
}

/// A polygon, or with `inner` a star: a corner is at the top.
fn spokes([w, h]: [f64; 2], sides: usize, inner: Option<f64>) -> Vec<Anchor> {
    let count = sides * if inner.is_some() { 2 } else { 1 };
    let one = |i: usize| {
        let a = std::f64::consts::TAU * i as f64 / count as f64;
        let r = inner.filter(|_| !i.is_multiple_of(2)).unwrap_or(1.0);
        Anchor::corner([a.sin() * w * r, -a.cos() * h * r])
    };
    (0..count).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::bez_path;
    use bae_vector::kurbo::Shape as _;

    fn area(anchors: Vec<Anchor>) -> f64 {
        let closed = true;
        bez_path(&Outline::new(vec![Contour { closed, anchors }]))
            .area()
            .abs()
    }

    #[test]
    fn shapes_are_as_large_as_they_say() {
        let corners = |r: f64, kind: &str| [0; 4].map(|_| (r, kind.to_owned()));
        let pi = std::f64::consts::PI;
        assert_eq!(rectangle([50.0, 20.0], &corners(0.0, "round")).len(), 4);
        // (A curve of four parts is that near to a circle.)
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3 * b.abs(), "{a} {b}");
        near(
            area(rectangle([50.0, 20.0], &corners(0.0, "round"))),
            4000.0,
        );
        // Four quarters of a circle are missing beside it, or cut out, or the corners cut off.
        near(
            area(rectangle([50.0, 20.0], &corners(10.0, "round"))),
            3600.0 + 100.0 * pi,
        );
        near(
            area(rectangle([50.0, 20.0], &corners(10.0, "inverted_round"))),
            4000.0 - 100.0 * pi,
        );
        near(
            area(rectangle([50.0, 20.0], &corners(10.0, "chamfer"))),
            3800.0,
        );
        // As round as it can be.
        near(
            area(rectangle([20.0, 20.0], &corners(90.0, "round"))),
            400.0 * pi,
        );
        near(area(ellipse([30.0, 20.0], 0.0, 0.0)), 600.0 * pi);
        near(area(ellipse([30.0, 20.0], 0.0, 90.0)), 150.0 * pi);
        // The quarter from 0 to 90 degrees is at the top right.
        let quarter = ellipse([30.0, 20.0], 0.0, 90.0);
        assert!(quarter.iter().all(|a| a.at[0] > -1e-9 && a.at[1] < 1e-9));
        assert_eq!(spokes([10.0, 10.0], 5, Some(0.5)).len(), 10);
        near(spokes([10.0, 10.0], 6, None)[0].at[1], -10.0);
    }
}

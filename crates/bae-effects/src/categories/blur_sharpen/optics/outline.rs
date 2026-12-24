//! The outline of Camera Lens Blur's iris, and its parts in the lines of a picture.
//!
//! As AE 26.2.1 draws it (`tests/ae/categories/blur-sharpen.md`): a corner straight down, the
//! others evenly around; Roundness on the way from the edge to the circle through the corners;
//! then wider by Aspect Ratio; then turned. Each pixel counts by the part of it inside.

use glam::DVec2;

/// The outline is larger than Blur Radius by this many pixels of the picture.
pub(super) const MARGIN: f64 = 0.54;
/// Diffraction Fringe: a rim from this part of the way out, brighter than the rest.
pub(super) const RIM: f64 = 0.91;

pub(super) struct Iris {
    /// Popup: 1 a triangle, 2 a square, up to 8, a decagon.
    pub shape: i64,
    /// 0 to 1.
    pub roundness: f64,
    pub aspect: f64,
    /// Radians, clockwise.
    pub rotation: f64,
}

impl Iris {
    /// Its corners at a radius of 1, in order. (y goes down.)
    pub fn outline(&self) -> Vec<DVec2> {
        let corners = (self.shape.clamp(1, 8) + 2) as usize;
        let count = if self.roundness > 0. {
            corners * 16
        } else {
            corners
        };
        let sector = std::f64::consts::TAU / corners as f64;
        let (sin, cos) = self.rotation.sin_cos();
        let corner = |i: usize| {
            let angle = std::f64::consts::TAU * i as f64 / count as f64;
            // How far the edge is in this direction.
            let within = ((angle / sector + 1e-9).fract() - 0.5) * sector;
            let edge = (0.5 * sector).cos() / within.cos();
            let far = edge + (1. - edge) * self.roundness.min(1.);
            let p = far * DVec2::new(angle.sin() * self.aspect, angle.cos());
            DVec2::new(cos * p.x - sin * p.y, sin * p.x + cos * p.y)
        };
        (0..count).map(corner).collect()
    }
}

/// How far it is to the outline's farthest point, in x and in y.
pub(super) fn reach(outline: &[DVec2]) -> [f64; 2] {
    let far = outline.iter().fold(DVec2::ZERO, |far, p| far.max(p.abs()));
    [far.x, far.y]
}

pub(super) fn area(outline: &[DVec2]) -> f64 {
    let last = outline.last().copied().unwrap_or_default();
    let mut twice = 0.;
    let mut a = last;
    for &b in outline {
        twice += a.perp_dot(b);
        a = b;
    }
    0.5 * twice.abs()
}

/// How far a convex outline reaches at a height: left and right.
fn ends(outline: &[DVec2], y: f64) -> Option<[f64; 2]> {
    let mut ends: Option<[f64; 2]> = None;
    let mut a = *outline.last()?;
    for &b in outline {
        if (a.y - y) * (b.y - y) <= 0. && a.y != b.y {
            let x = a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
            let [low, high] = ends.unwrap_or([x; 2]);
            ends = Some([low.min(x), high.max(x)]);
        }
        a = b;
    }
    ends
}

/// [`ends`] at `steps` even steps from as far as it reaches up to as far as it reaches down.
pub(super) fn table(outline: &[DVec2], steps: usize) -> Vec<[f64; 2]> {
    let [_, reach] = reach(outline);
    let at = |i: usize| {
        let y = (2. * i as f64 / steps as f64 - 1.) * (1. - 1e-6) * reach;
        ends(outline, y).unwrap_or_default()
    };
    (0..=steps).map(at).collect()
}

/// Part of a kernel in one line of pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub row: i32,
    pub ends: [f64; 2],
    pub weight: f64,
}

/// The lines of `outline` at the size `radius`, each as far as it goes on average.
fn rows(outline: &[DVec2], radius: f64, weight: f64, out: &mut Vec<Span>) {
    const PARTS: usize = 8;
    // The fewer the pixels, the more it matters which part of each.
    let cuts = match radius {
        ..3.6 => 4,
        ..8. => 2,
        _ => 1,
    };
    let far = |f: fn(f64, f64) -> f64| outline.iter().map(|p| p.y).fold(0., f) * radius;
    let (top, bottom) = (far(f64::min), far(f64::max));
    for row in (top - 0.5).ceil() as i32..=(bottom + 0.5).floor() as i32 {
        for cut in 0..cuts {
            let edge = |i: i32| f64::from(row) - 0.5 + f64::from(i) / f64::from(cuts);
            let (from, to) = (edge(cut).max(top), edge(cut + 1).min(bottom));
            if to <= from {
                continue;
            }
            let mut mean = [0.; 2];
            for part in 0..PARTS {
                let y = from + (to - from) * (part as f64 + 0.5) / PARTS as f64;
                let ends = ends(outline, y / radius).unwrap_or_default();
                mean = [0, 1].map(|i| mean[i] + ends[i] * radius / PARTS as f64);
            }
            out.push(Span {
                row,
                ends: mean,
                weight: weight * (to - from),
            });
        }
    }
}

/// How much brighter than the rest the rim is, before the outline's size counts
/// ([`spans`]). `fringe`: Diffraction Fringe, 0 to 500.
pub(super) fn rim(fringe: f64) -> f64 {
    fringe / (585. - fringe) * (85. / 500.) / (1. - RIM * RIM)
}

/// The kernel at `radius` pixels, all of it together 1. `whole`: the radius in the pixels of
/// the picture itself.
pub(super) fn spans(outline: &[DVec2], radius: f64, whole: f64, fringe: f64) -> Vec<Span> {
    let mut spans = Vec::new();
    rows(outline, radius, 1., &mut spans);
    if fringe > 0. {
        // More so in a small one, down to a radius of 2.5.
        let pixels = area(outline) * whole * whole;
        let rim = rim(fringe) * (0.4 + 36. / pixels.max(17.));
        spans.iter_mut().for_each(|span| span.weight *= 1. + rim);
        rows(outline, radius * RIM, -rim, &mut spans);
    }
    let all: f64 = (spans.iter())
        .map(|s| s.weight * (s.ends[1] - s.ends[0]))
        .sum();
    spans.iter_mut().for_each(|span| span.weight /= all);
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iris(shape: i64) -> Iris {
        Iris {
            shape,
            roundness: 0.,
            aspect: 1.,
            rotation: 0.,
        }
    }

    /// The triangle points down, the hexagon up and down.
    #[test]
    fn a_corner_is_straight_down() {
        let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|i| (a[i] - b[i]).abs() < 1e-9);
        let triangle = iris(1).outline();
        assert!(near(
            ends(&triangle, 0.).unwrap(),
            [-(1. / 3.0_f64.sqrt()), 1. / 3.0_f64.sqrt()]
        ));
        assert!(ends(&triangle, -0.51).is_none() && ends(&triangle, 0.99).is_some());
        let hexagon = iris(4).outline();
        assert!(near(reach(&hexagon), [0.75_f64.sqrt(), 1.]));
        assert!((area(&hexagon) - 1.5 * 3.0_f64.sqrt()).abs() < 1e-9);
        // A circle.
        let round = Iris {
            roundness: 1.,
            ..iris(2)
        };
        assert!((area(&round.outline()) - std::f64::consts::PI).abs() < 0.01);
    }

    #[test]
    fn a_kernel_is_one_in_all_and_fits_its_uniform() {
        for shape in 1..=8 {
            for radius in [0.54, 1.5, 3.3, 7.9, 8.1, 12.] {
                for fringe in [0., 100., 500.] {
                    let spans = spans(&iris(shape).outline(), radius, radius, fringe);
                    let all: f64 = (spans.iter())
                        .map(|s| s.weight * (s.ends[1] - s.ends[0]))
                        .sum();
                    assert!(
                        (all - 1.).abs() < 1e-9 && spans.len() <= 144,
                        "{}",
                        spans.len()
                    );
                }
            }
        }
    }
}

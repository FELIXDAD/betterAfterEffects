//! Effect ▸ Warp: what it does is a patch of four by four control points over what the object
//! covers, which are where Illustrator 30.4 has them (to a thousandth of a point).

use std::f64::consts::FRAC_PI_2;

use bae_vector::kurbo::{Affine, BezPath, CubicBez, ParamCurve as _, PathEl, Point, Rect, Vec2};

/// How far a curve may be from where it should be.
const NEAR: f64 = 0.02;
/// A curve is parted at most so often in halves.
const DEEP: usize = 6;

/// In the order of Illustrator's numbers, from 1 on.
pub const STYLES: [&str; 15] = [
    "Arc",
    "Arc Lower",
    "Arc Upper",
    "Arch",
    "Bulge",
    "Shell Lower",
    "Shell Upper",
    "Flag",
    "Wave",
    "Fish",
    "Rise",
    "Fisheye",
    "Inflate",
    "Squeeze",
    "Twist",
];

/// Where the control points go: rows from the top down, each from the left.
type Net = [[Vec2; 4]; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warp {
    /// 1 to 15.
    pub style: usize,
    /// -1 to 1, as the two others.
    pub bend: f64,
    pub horizontal: f64,
    pub vertical: f64,
    /// Its axis is vertical.
    pub turned: bool,
}

/// The left end of an arc over a chord, and its first handle: how far they are from where the end
/// of the chord, and a third of it, is, `up` above it. The arc bulges up and is `far` outside.
fn arc(chord: f64, half: f64, far: f64) -> [Vec2; 2] {
    if half < 1e-9 {
        return [Vec2::ZERO; 2];
    }
    let (sin, cos) = half.sin_cos();
    let long = 4.0 / 3.0 * (half / 2.0).tan() * (chord / 2.0 / sin + far);
    let end = Vec2::new(-sin * far, far - cos * far);
    [end, end + Vec2::new(long * cos - chord / 3.0, -long * sin)]
}

/// How far each control point of a net over `w` by `h` goes.
fn net(style: usize, bend: f64, w: f64, h: f64) -> Net {
    let mut net = [[Vec2::ZERO; 4]; 4];
    let down = |v: Vec2| Vec2::new(v.x, -v.y);
    // (The other side is the same, the other way round.)
    let both = |net: &mut Net, row: usize, column: usize, v: Vec2| {
        net[row][column] = v;
        net[row][3 - column] = Vec2::new(-v.x, v.y);
    };
    let half = bend.abs() * FRAC_PI_2;
    let (inner, outer) = (arc(w, half, 0.0), arc(w, half, h));
    let up = bend >= 0.0;
    let rows = [0, 1, 2, 3].map(|row| (row, row as f64 / 3.0));
    match STYLES[style.clamp(1, 15) - 1] {
        "Arc" => {
            for (row, t) in rows {
                for i in 0..2 {
                    let (top, bottom) = match up {
                        true => (outer[i], inner[i]),
                        false => (down(inner[i]), down(outer[i])),
                    };
                    both(&mut net, row, i, top.lerp(bottom, t));
                }
            }
        }
        name @ ("Arc Lower" | "Arc Upper" | "Arch" | "Bulge") => {
            let handle = if up { inner[1] } else { down(inner[1]) };
            for (row, t) in rows {
                let (x, y) = match name {
                    "Arc Lower" => (t, -t),
                    "Arc Upper" => (1.0 - t, 1.0 - t),
                    "Arch" => (1.0, 1.0),
                    _ => (1.0, 1.0 - 2.0 * t),
                };
                both(&mut net, row, 1, Vec2::new(handle.x * x, handle.y * y));
            }
        }
        name @ ("Shell Lower" | "Shell Upper") => {
            let lower = name == "Shell Lower";
            let row = |n: usize| if lower { n } else { 3 - n };
            let to = |v: Vec2| if lower { down(v) } else { v };
            if up {
                both(&mut net, row(3), 0, to(outer[0]));
                both(&mut net, row(3), 1, to(outer[1]));
                both(&mut net, row(2), 0, to(outer[0] * (2.0 / 3.0)));
            } else {
                both(&mut net, row(3), 1, to(down(inner[1])));
                both(&mut net, row(2), 0, to(down(outer[0] / 3.0)));
            }
        }
        name @ ("Flag" | "Wave" | "Fish") => {
            for (row, t) in rows {
                let far = match name {
                    "Flag" => 2.0 * bend,
                    "Wave" if row == 1 || row == 2 => 4.0 / 3.0 * bend,
                    "Wave" => 0.0,
                    _ => -2.0 * bend * (1.0 - 2.0 * t),
                };
                net[row][1].y = far * h;
                net[row][2].y = -far * h;
            }
        }
        "Rise" => {
            for row in &mut net {
                row[0].y = 2.0 * bend * h;
                row[1].y = 2.0 * bend * h;
            }
        }
        "Fisheye" => {
            let v = Vec2::new(w, h) * (bend * 2.0 / 3.0);
            both(&mut net, 1, 1, -v);
            both(&mut net, 2, 1, Vec2::new(-v.x, v.y));
        }
        name @ ("Inflate" | "Squeeze") => {
            let out = if name == "Inflate" { 1.0 } else { -1.0 };
            let v = Vec2::new(w * out, h) * (bend / 3.0);
            both(&mut net, 0, 1, Vec2::new(0.0, -v.y));
            both(&mut net, 3, 1, Vec2::new(0.0, v.y));
            for (row, y) in [(1, -v.y), (2, v.y)] {
                both(&mut net, row, 0, Vec2::new(-v.x, 0.0));
                both(&mut net, row, 1, Vec2::new(-v.x, y) / 3.0);
            }
        }
        _ => {
            // Twist.
            let (x, y) = (Vec2::new(bend * w, 0.0), Vec2::new(0.0, bend * h));
            let all = if up { [x, y, -y, -x] } else { [-y, x, -x, y] };
            [net[1][1], net[1][2], net[2][1], net[2][2]] = all;
        }
    }
    net
}

/// The control points of what is done to `area`.
fn patch(warp: &Warp, area: Rect) -> [[Point; 4]; 4] {
    let (w, h) = (area.width(), area.height());
    let net = match warp.turned {
        false => net(warp.style, warp.bend, w, h),
        true => {
            // (These it has the other way round then.)
            let name = STYLES[warp.style.clamp(1, 15) - 1];
            let other = ["Flag", "Wave", "Fish", "Rise", "Twist"].contains(&name);
            let bend = if other { -warp.bend } else { warp.bend };
            let own = net(warp.style, bend, h, w);
            let mut out = [[Vec2::ZERO; 4]; 4];
            for (j, row) in out.iter_mut().enumerate() {
                for (i, v) in row.iter_mut().enumerate() {
                    let of = own[i][3 - j];
                    *v = Vec2::new(of.y, -of.x);
                }
            }
            out
        }
    };
    let mut out = [[Point::ZERO; 4]; 4];
    for (j, row) in out.iter_mut().enumerate() {
        for (i, p) in row.iter_mut().enumerate() {
            let (u, v) = (i as f64 / 3.0, j as f64 / 3.0);
            *p = area.origin() + Vec2::new(u * w, v * h) + net[j][i];
            // Narrower at the one end, wider at the other.
            let from = area.center() - *p;
            p.x += from.x * warp.vertical * (1.0 - 2.0 * v);
            p.y += from.y * warp.horizontal * (1.0 - 2.0 * u);
        }
    }
    out
}

/// Where a point of the patch is, and which way it goes there across and down.
fn at(patch: &[[Point; 4]; 4], u: f64, v: f64) -> (Point, Vec2, Vec2) {
    let row = |j: usize| CubicBez::new(patch[j][0], patch[j][1], patch[j][2], patch[j][3]);
    let slope = |c: CubicBez, t: f64| {
        let [a, b, c] = [c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2];
        let s = 1.0 - t;
        3.0 * (a * s * s + 2.0 * s * t * b + c * t * t)
    };
    let rows = [0, 1, 2, 3].map(row);
    let on = rows.map(|c| c.eval(u));
    let down = CubicBez::new(on[0], on[1], on[2], on[3]);
    let across = rows.map(|c| slope(c, u).to_point());
    let across = CubicBez::new(across[0], across[1], across[2], across[3]);
    (down.eval(v), across.eval(v).to_vec2(), slope(down, v))
}

/// `path` of something that covers `area`.
pub fn warped(path: &BezPath, warp: &Warp, area: Rect) -> BezPath {
    if area.width() < 1e-9 || area.height() < 1e-9 {
        return path.clone();
    }
    let patch = patch(warp, area);
    bent(path, area, &|u, v| at(&patch, u, v))
}

/// Where a point is after it was bent, by how far across and down it was, 0 to 1; and which way it
/// goes there across and down.
pub type Bend<'b> = &'b dyn Fn(f64, f64) -> (Point, Vec2, Vec2);

/// `path` of something that covers `area`, bent.
pub fn bent(path: &BezPath, area: Rect, bend: Bend<'_>) -> BezPath {
    if area.width() < 1e-9 || area.height() < 1e-9 {
        return path.clone();
    }
    let scale = Vec2::new(1.0 / area.width(), 1.0 / area.height());
    let to =
        Affine::scale_non_uniform(scale.x, scale.y) * Affine::translate(-area.origin().to_vec2());
    let place = |p: Point| bend(p.x, p.y).0;
    let mut out = BezPath::new();
    let (mut last, mut first) = (Point::ZERO, Point::ZERO);
    for el in path.elements() {
        let end = match *el {
            PathEl::MoveTo(p) => {
                out.move_to(place(to * p));
                (last, first) = (p, p);
                continue;
            }
            PathEl::ClosePath => {
                if last != first {
                    curve(&mut out, bend, to * line(last, first), DEEP);
                }
                out.close_path();
                last = first;
                continue;
            }
            PathEl::LineTo(p) => (line(last, p), p),
            PathEl::QuadTo(a, p) => {
                let up = bae_vector::kurbo::QuadBez::new(last, a, p).raise();
                (up, p)
            }
            PathEl::CurveTo(a, b, p) => (CubicBez::new(last, a, b, p), p),
        };
        curve(&mut out, bend, to * end.0, DEEP);
        last = end.1;
    }
    out
}

fn line(a: Point, b: Point) -> CubicBez {
    CubicBez::new(a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b)
}

/// Adds what becomes of `c`, which is 0 to 1 across and down.
fn curve(out: &mut BezPath, bend: Bend<'_>, c: CubicBez, deep: usize) {
    let end = |at: Point, way: Vec2| {
        let (p, across, down) = bend(at.x, at.y);
        (p, across * way.x + down * way.y)
    };
    let (a, out_of) = end(c.p0, c.p1 - c.p0);
    let (b, into) = end(c.p3, c.p2 - c.p3);
    let new = CubicBez::new(a, a + out_of, b + into, b);
    let off = [0.25, 0.5, 0.75].map(|t| {
        let on = c.eval(t);
        bend(on.x, on.y).0.distance(new.eval(t))
    });
    if deep == 0 || off.iter().all(|far| *far < NEAR) {
        out.curve_to(new.p1, new.p2, new.p3);
        return;
    }
    let (left, right) = c.subdivide();
    curve(out, bend, left, deep - 1);
    curve(out, bend, right, deep - 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEASURED: &str = include_str!("../../tests/data/warp.txt");

    /// The control points of every style, bent both ways, across and down.
    #[test]
    fn the_patches_are_illustrators() {
        let mut count = 0;
        for block in MEASURED.split("\n== ").skip(1) {
            let mut lines = block.lines();
            let head = lines.next().unwrap();
            let (style, rest) = head.split_once(" | ").unwrap();
            let numbers: Vec<f64> = rest.split(' ').map(|n| n.parse().unwrap()).collect();
            let [bend, turned, w, h] = numbers[..] else {
                panic!("{head}")
            };
            let warp = Warp {
                style: STYLES.iter().position(|s| *s == style).unwrap() + 1,
                bend,
                horizontal: 0.0,
                vertical: 0.0,
                turned: turned != 0.0,
            };
            let now = patch(&warp, Rect::new(0.0, 0.0, w, h));
            let wanted = lines.filter(|l| !l.is_empty()).flat_map(|l| l.split(' '));
            let now = now.iter().flatten();
            for (wanted, now) in wanted.zip(now) {
                let (x, y) = wanted.split_once(',').unwrap();
                let wanted = Point::new(x.parse().unwrap(), y.parse().unwrap());
                assert!(wanted.distance(*now) < 0.02, "{head}: {wanted:?} {now:?}");
                count += 1;
            }
        }
        assert_eq!(count, 16 * 60);
    }

    /// Lines along the patch are one curve; others are parted until they are right.
    #[test]
    fn curves_are_near_the_patch() {
        let area = Rect::new(10.0, 20.0, 210.0, 70.0);
        let warp = Warp {
            style: 1,
            bend: 0.5,
            horizontal: 0.0,
            vertical: 0.0,
            turned: false,
        };
        let square = bae_vector::kurbo::Shape::to_path(&area, 0.1);
        let bent = warped(&square, &warp, area);
        assert_eq!(bent.segments().count(), 4);
        let ellipse = bae_vector::kurbo::Ellipse::from_rect(area);
        let round = bae_vector::kurbo::Shape::to_path(&ellipse, 0.01);
        let bent = warped(&round, &warp, area);
        assert!(bent.segments().count() > round.segments().count());
        let none = Warp { bend: 0.0, ..warp };
        let same = warped(&round, &none, area);
        for (a, b) in same.segments().zip(round.segments()) {
            assert!(a.eval(0.5).distance(b.eval(0.5)) < 1e-6);
        }
    }
}

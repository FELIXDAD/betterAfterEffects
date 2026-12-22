//! AE's Warp: every style is a bicubic Bezier patch over the layer, whose 16
//! control points move with Bend and the two distortions. Read off AE 26.2.1
//! with a picture of its own coordinates (160 set-ups, 400 by 300): within
//! 0.2 px for every style and both axes, and with one distortion (the Shells
//! with Horizontal Distortion up to 40 px off); with both at once up to 16 px.

use glam::{DVec2, Vec2Swizzles};

/// Points by column, then row.
pub(super) type Patch = [[DVec2; 4]; 4];

const STEP: f64 = 1.0 / 3.0;

/// The patch of `style` (AE's menu number) on a layer of `size`; `bend`,
/// `horizontal` and `vertical` distortion from -1 to 1.
pub(super) fn patch(
    style: i32,
    vertical_axis: bool,
    bend: f64,
    [horizontal, vertical]: [f64; 2],
    size: DVec2,
) -> Patch {
    if vertical_axis {
        let turned = upright(style, bend, [vertical, horizontal], size.yx());
        return std::array::from_fn(|c| std::array::from_fn(|r| turned[r][c].yx()));
    }
    upright(style, bend, [horizontal, vertical], size)
}

/// Rows between the top and the bottom one.
fn between(top: [DVec2; 4], bottom: [DVec2; 4]) -> Patch {
    std::array::from_fn(|c| std::array::from_fn(|r| top[c].lerp(bottom[c], r as f64 * STEP)))
}

fn upright(style: i32, bend: f64, [h, v]: [f64; 2], size: DVec2) -> Patch {
    let DVec2 {
        x: width,
        y: height,
    } = size;
    let unit = |i: usize| i as f64 * STEP;
    // From -1 at the left (top) to 1 at the right (bottom).
    let side = |i: usize| 2.0 * unit(i) - 1.0;
    // The distorted layer: how wide it is at a row and how tall at a column.
    let wide = |r: usize| 1.0 + v * side(r);
    let tall = |c: usize| 1.0 + h * side(c);
    let mut out: Patch = std::array::from_fn(|c| {
        std::array::from_fn(|r| {
            let x = 0.5 + 0.5 * side(c) * wide(r);
            let y = 0.5 + 0.5 * side(r) * tall(c) + 0.5 * h * v * side(c);
            DVec2::new(x, y) * size
        })
    });
    let up = if bend < 0.0 { 1.0 } else { -1.0 };
    // Half the angle of the arcs, and how far their inner points lie out along
    // the tangent, for a radius of 1.
    let half = bend.abs() * std::f64::consts::FRAC_PI_2;
    if half < 1e-6 {
        return out;
    }
    let (sin, cos) = half.sin_cos();
    let reach = 4.0 / 3.0 * (half / 2.0).tan();
    // The inner points of an arc over `chord`, from the left end.
    let arc = |chord: f64| DVec2::new(cos, sin) * reach * chord / (2.0 * sin);
    let mirrored = DVec2::new(-1.0, 1.0);
    let mut add = |c: usize, r: usize, by: DVec2| out[c][r] += by;
    match style {
        // Arc: rings about one centre, the inner edge as long as the layer.
        1 => {
            let ends = DVec2::new(-sin, -cos);
            let inner = ends + DVec2::new(cos, -sin) * reach;
            let ring = [ends, inner, inner * mirrored, ends * mirrored];
            let radius = width / (2.0 * sin);
            let row = |r: usize, wide: f64| {
                let points: [DVec2; 4] = std::array::from_fn(|c| {
                    let y = out[c][r].y;
                    let (edge, off) = match bend < 0.0 {
                        true => (0.0, y),
                        false => (height, height - y),
                    };
                    let from = DVec2::new(width / 2.0, edge - up * radius * cos);
                    from + ring[c] * DVec2::new(1.0, -up) * (radius + off)
                });
                std::array::from_fn(|c| {
                    let level = points[0].y + (points[3].y - points[0].y) * unit(c);
                    let from = DVec2::new(width / 2.0, level);
                    from + (points[c] - from) * wide
                })
            };
            return between(row(0, wide(0)), row(3, wide(3)));
        }
        // Edges as arcs (Fish: waves), the rows between them in between.
        2..=5 | 10 => {
            let bow = arc(width) - DVec2::new(width * STEP, 0.0);
            let rise = |sign: f64| {
                let inner = bow * DVec2::new(1.0, sign);
                [DVec2::ZERO, inner, inner * mirrored, DVec2::ZERO]
            };
            let flat = [DVec2::ZERO; 4];
            let wave = DVec2::new(0.0, 2.0 * bend * height);
            let (top, bottom) = match style {
                2 => (flat, rise(-up)),
                3 => (rise(up), flat),
                4 => (rise(up), rise(up)),
                5 => (rise(up), rise(-up)),
                _ => (
                    [DVec2::ZERO, -wave, wave, DVec2::ZERO],
                    [DVec2::ZERO, wave, -wave, DVec2::ZERO],
                ),
            };
            let (top, bottom) = (top.map(|p| p * wide(0)), bottom.map(|p| p * wide(3)));
            // What both edges do moves the layer; what they do against each
            // other follows its height.
            let part = |sign: f64| {
                std::array::from_fn(|c| {
                    let apart = (bottom[c] - top[c]) / 2.0 * tall(c);
                    (top[c] + bottom[c]) / 2.0 + apart * sign
                })
            };
            let moved = between(part(-1.0), part(1.0));
            for (c, column) in moved.iter().enumerate() {
                for (r, by) in column.iter().enumerate() {
                    add(c, r, *by);
                }
            }
        }
        // Shell Lower and Upper: one edge opens (or closes) like a shell.
        6 | 7 => {
            let lower = style == 6;
            let (edge, near, down) = if lower { (3, 2, 1.0) } else { (0, 1, -1.0) };
            let turn = DVec2::new(sin, cos - 1.0) * height;
            let opens = bend > 0.0;
            for (c, side) in [(0, -1.0), (3, 1.0)] {
                let by = turn * DVec2::new(side, down);
                if opens {
                    add(c, edge, by * DVec2::new(wide(edge), 1.0));
                    let by = by * 2.0 * STEP;
                    add(c, near, by * DVec2::new(wide(near), 1.0));
                } else {
                    let by = by * DVec2::new(STEP, -STEP);
                    add(c, near, by * DVec2::new(wide(near), 1.0));
                }
            }
            let turn = if opens { turn } else { DVec2::ZERO };
            let inner = arc(width + 2.0 * turn.x) - DVec2::new(width * STEP + turn.x, 0.0);
            for (c, side) in [(1, 1.0), (2, -1.0)] {
                let bow = inner * DVec2::new(side, -up * down) * wide(edge);
                add(c, edge, bow + DVec2::new(0.0, turn.y * down));
            }
        }
        // Flag.
        8 => {
            for r in 0..4 {
                let by = DVec2::new(0.0, 2.0 * bend * height * wide(r));
                add(1, r, by);
                add(2, r, -by);
            }
        }
        // Wave: the top and the bottom stay.
        9 => {
            for r in 1..3 {
                let by = DVec2::new(0.0, 4.0 * STEP * bend * height);
                add(1, r, by * tall(1));
                add(2, r, -by * tall(2));
            }
        }
        // Rise: the left side goes down, the right up from it.
        11 => {
            for r in 0..4 {
                let slope = bend * height * wide(r);
                for c in 0..4 {
                    let side = if c < 2 { slope } else { -slope };
                    add(c, r, DVec2::new(0.0, bend * height + side));
                }
            }
        }
        // FishEye and Twist: the four inner points, outwards or around.
        12 | 14 => {
            for (c, r) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
                let out = DVec2::new(side(c).signum(), side(r).signum()) * size;
                let by = match style {
                    12 => out * 2.0 * STEP * bend,
                    _ if (c == r) == (bend > 0.0) => DVec2::new(-out.x * bend.abs(), 0.0),
                    _ => DVec2::new(0.0, -out.y * bend.abs()),
                };
                add(c, r, by * tall(c) * wide(r));
            }
        }
        // Inflate and Squeeze: the edges bulge, the inner points a third of it.
        _ => {
            let across = if style == 13 { bend } else { -bend } * width * STEP;
            let (x, y) = (across, bend * height * STEP);
            for i in 1..3 {
                for (c, near, side) in [(0, 1, -1.0), (3, 2, 1.0)] {
                    let by = DVec2::new(side * x * tall(c), 0.0);
                    add(c, i, by);
                    add(near, i, by * STEP);
                }
                for (r, near, side) in [(0, 1, -1.0), (3, 2, 1.0)] {
                    let by = DVec2::new(0.0, side * y * wide(r));
                    add(i, r, by);
                    add(i, near, by * STEP);
                }
            }
        }
    }
    out
}

/// The point of `patch` at `u`, `v`.
pub(super) fn at(patch: &Patch, u: f64, v: f64) -> DVec2 {
    let weights = |t: f64| {
        let s = 1.0 - t;
        [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t]
    };
    let (across, down) = (weights(u), weights(v));
    let mut p = DVec2::ZERO;
    for (column, a) in patch.iter().zip(across) {
        for (point, d) in column.iter().zip(down) {
            p += *point * a * d;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The control points of AE 26.2.1's warps of a 400 by 300 layer: style,
    /// axis, bend, horizontal and vertical distortion, points by column.
    #[test]
    fn patches_are_after_effects() {
        type Row = (i32, u8, f64, f64, f64, Vec<[f64; 2]>);
        let rows: Vec<Row> = serde_json::from_str(include_str!("style_ae.json")).unwrap();
        for (style, axis, bend, h, v, points) in rows {
            let distortion = [h / 100.0, v / 100.0];
            let size = DVec2::new(400.0, 300.0);
            let ours = patch(style, axis == 2, bend / 100.0, distortion, size);
            for (i, (ours, ae)) in ours.iter().flatten().zip(&points).enumerate() {
                let off = ours.distance(DVec2::from_array(*ae));
                assert!(
                    off < 2.0,
                    "{style} {axis} {bend} {h} {v} point {i}: {ours} {ae:?}"
                );
            }
        }
    }
}

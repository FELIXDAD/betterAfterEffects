//! Layer ▸ Auto-trace (自动追踪): the outlines of an image channel as closed
//! Bezier paths (AE's Auto-trace options: channel, invert, blur, tolerance,
//! threshold, minimum area, corner roundness).
//!
//! The channel is sampled at pixel centres, optionally blurred, and its
//! threshold contour found with marching squares (sub-pixel positions); loops
//! smaller than the minimum area are dropped, the rest simplified to within
//! the tolerance (Douglas–Peucker) and rounded at their vertices
//! (Catmull–Rom tangents scaled by the corner roundness). Coordinates are image
//! pixels, y down, `(0, 0)` the top-left corner of the first pixel.

use bae_model::BezierPath;
use rustc_hash::FxHashMap;

/// The channel Auto-trace follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TraceChannel {
    #[default]
    Alpha,
    Red,
    Green,
    Blue,
    Luminance,
}

/// AE's Auto-trace options (defaults as in AE's dialog).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceOptions {
    pub channel: TraceChannel,
    pub invert: bool,
    /// Blur radius in pixels before tracing; `None` = no blur.
    pub blur: Option<f64>,
    /// Pixels the paths may deviate from the contour.
    pub tolerance: f64,
    /// 0–1: values at or above it are inside.
    pub threshold: f64,
    /// Square pixels: smaller outlines are left out.
    pub min_area: f64,
    /// 0–1: 0 = straight corners.
    pub corner_roundness: f64,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            channel: TraceChannel::Alpha,
            invert: false,
            blur: Some(1.0),
            tolerance: 1.0,
            threshold: 0.5,
            min_area: 10.0,
            corner_roundness: 0.5,
        }
    }
}

/// The traced outlines of straight RGBA8 `pixels` (`width` × `height`), largest
/// first.
pub fn trace(pixels: &[u8], width: u32, height: u32, o: &TraceOptions) -> Vec<BezierPath> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || pixels.len() < w * h * 4 {
        return Vec::new();
    }
    let mut v: Vec<f32> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .take(w * h)
        .map(|p| {
            let c = |i: usize| f32::from(p[i]) / 255.0;
            let x = match o.channel {
                TraceChannel::Alpha => c(3),
                TraceChannel::Red => c(0),
                TraceChannel::Green => c(1),
                TraceChannel::Blue => c(2),
                TraceChannel::Luminance => 0.2126 * c(0) + 0.7152 * c(1) + 0.0722 * c(2),
            };
            if o.invert { 1.0 - x } else { x }
        })
        .collect();
    if let Some(r) = o.blur.filter(|r| *r > 0.0) {
        blur(&mut v, w, h, r);
    }
    let iso = o.threshold.clamp(0.0, 1.0) as f32;
    let mut loops: Vec<(f64, Vec<[f64; 2]>)> = contours(&v, w, h, iso)
        .into_iter()
        .map(|l| (area(&l), l))
        .filter(|(a, _)| a.abs() >= o.min_area.max(0.0) && a.abs() > 0.0)
        .collect();
    loops.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    loops
        .into_iter()
        .filter_map(|(_, l)| {
            let points = simplify(&l, o.tolerance.max(0.01));
            (points.len() >= 3).then(|| bezier(&points, o.corner_roundness.clamp(0.0, 1.0)))
        })
        .collect()
}

/// Three box blurs (≈ a Gaussian of radius `r`), edges clamped.
fn blur(v: &mut [f32], w: usize, h: usize, r: f64) {
    let k = ((r / 3.0_f64.sqrt()).round() as usize).max(1);
    let mut tmp = vec![0.0f32; v.len()];
    for _ in 0..3 {
        // Rows.
        for y in 0..h {
            let row = &v[y * w..(y + 1) * w];
            for x in 0..w {
                let a = x.saturating_sub(k);
                let b = (x + k).min(w - 1);
                tmp[y * w + x] = row[a..=b].iter().sum::<f32>() / (b - a + 1) as f32;
            }
        }
        // Columns.
        for x in 0..w {
            for y in 0..h {
                let a = y.saturating_sub(k);
                let b = (y + k).min(h - 1);
                v[y * w + x] = (a..=b).map(|yy| tmp[yy * w + x]).sum::<f32>() / (b - a + 1) as f32;
            }
        }
    }
}

/// Closed threshold contours of the field `v` (marching squares on pixel
/// centres; outside the image counts as outside).
pub fn contours(v: &[f32], w: usize, h: usize, iso: f32) -> Vec<Vec<[f64; 2]>> {
    // Padded grid: one outside sample around the image.
    let (gw, gh) = (w + 2, h + 2);
    let at = |gx: usize, gy: usize| -> f32 {
        if gx == 0 || gy == 0 || gx > w || gy > h {
            f32::NEG_INFINITY
        } else {
            v[(gy - 1) * w + (gx - 1)]
        }
    };
    let inside = |gx: usize, gy: usize| at(gx, gy) >= iso;
    // Crossing point on a grid edge; horizontal edge (gx,gy)-(gx+1,gy) has id
    // 2·(gy·gw+gx), vertical (gx,gy)-(gx,gy+1) has 2·(gy·gw+gx)+1.
    let point = |id: usize| -> [f64; 2] {
        let cell = id / 2;
        let (gx, gy) = (cell % gw, cell / gw);
        let (a, b, dx, dy) = if id.is_multiple_of(2) {
            (at(gx, gy), at(gx + 1, gy), 1.0, 0.0)
        } else {
            (at(gx, gy), at(gx, gy + 1), 0.0, 1.0)
        };
        // A sample outside the image: the image's edge, half a pixel beyond
        // the last centre.
        let t = if a.is_finite() && b.is_finite() && a != b {
            f64::from((iso - a) / (b - a)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        // Grid (gx, gy) is the centre of pixel (gx-1, gy-1): x = gx - 0.5.
        [gx as f64 - 0.5 + dx * t, gy as f64 - 0.5 + dy * t]
    };
    let mut ends: FxHashMap<usize, [usize; 2]> = FxHashMap::default();
    let mut segments: Vec<[usize; 2]> = Vec::new();
    let mut add = |a: usize, b: usize, ends: &mut FxHashMap<usize, [usize; 2]>| {
        let s = segments.len();
        segments.push([a, b]);
        for e in [a, b] {
            let slot = ends.entry(e).or_insert([usize::MAX; 2]);
            if slot[0] == usize::MAX {
                slot[0] = s;
            } else {
                slot[1] = s;
            }
        }
    };
    for gy in 0..gh - 1 {
        for gx in 0..gw - 1 {
            let case = usize::from(inside(gx, gy))
                | usize::from(inside(gx + 1, gy)) << 1
                | usize::from(inside(gx + 1, gy + 1)) << 2
                | usize::from(inside(gx, gy + 1)) << 3;
            if case == 0 || case == 15 {
                continue;
            }
            let top = 2 * (gy * gw + gx);
            let bottom = 2 * ((gy + 1) * gw + gx);
            let left = 2 * (gy * gw + gx) + 1;
            let right = 2 * (gy * gw + gx + 1) + 1;
            let center_in =
                || (at(gx, gy) + at(gx + 1, gy) + at(gx + 1, gy + 1) + at(gx, gy + 1)) / 4.0 >= iso;
            match case {
                1 | 14 => add(left, top, &mut ends),
                2 | 13 => add(top, right, &mut ends),
                3 | 12 => add(left, right, &mut ends),
                4 | 11 => add(right, bottom, &mut ends),
                6 | 9 => add(top, bottom, &mut ends),
                7 | 8 => add(left, bottom, &mut ends),
                5 => {
                    if center_in() {
                        add(top, right, &mut ends);
                        add(bottom, left, &mut ends);
                    } else {
                        add(left, top, &mut ends);
                        add(right, bottom, &mut ends);
                    }
                }
                10 => {
                    if center_in() {
                        add(left, top, &mut ends);
                        add(right, bottom, &mut ends);
                    } else {
                        add(top, right, &mut ends);
                        add(bottom, left, &mut ends);
                    }
                }
                _ => {}
            }
        }
    }
    // Link the segments into loops.
    let mut used = vec![false; segments.len()];
    let mut out = Vec::new();
    for start in 0..segments.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let first = segments[start][0];
        let mut edge = segments[start][1];
        let mut ids = vec![first];
        let mut closed = false;
        while ids.len() <= segments.len() {
            if edge == first {
                closed = true;
                break;
            }
            ids.push(edge);
            let Some(next) = ends
                .get(&edge)
                .and_then(|s| s.iter().copied().find(|&i| i != usize::MAX && !used[i]))
            else {
                break;
            };
            used[next] = true;
            let [a, b] = segments[next];
            edge = if a == edge { b } else { a };
        }
        if closed && ids.len() >= 3 {
            out.push(ids.into_iter().map(point).collect());
        }
    }
    out
}

/// Signed area (shoelace).
fn area(p: &[[f64; 2]]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

/// Distance from `p` to the segment `a`–`b`.
fn distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (x * x + y * y).sqrt()
}

fn douglas_peucker(p: &[[f64; 2]], eps: f64, keep: &mut [bool], from: usize, to: usize) {
    let mut stack = vec![(from, to)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (mut far, mut index) = (0.0, a);
        for i in a + 1..b {
            let d = distance(p[i], p[a], p[b]);
            if d > far {
                far = d;
                index = i;
            }
        }
        if far > eps {
            keep[index] = true;
            stack.push((a, index));
            stack.push((index, b));
        }
    }
}

/// A closed polyline simplified to within `eps`.
fn simplify(p: &[[f64; 2]], eps: f64) -> Vec<[f64; 2]> {
    let n = p.len();
    if n < 4 {
        return p.to_vec();
    }
    // Split the loop at its first point and the point farthest from it.
    let far = (1..n)
        .max_by(|&i, &j| {
            let d = |k: usize| (p[k][0] - p[0][0]).powi(2) + (p[k][1] - p[0][1]).powi(2);
            d(i).total_cmp(&d(j))
        })
        .unwrap_or(n / 2);
    let mut ring = p.to_vec();
    ring.push(p[0]);
    let mut keep = vec![false; n + 1];
    keep[0] = true;
    keep[far] = true;
    douglas_peucker(&ring, eps, &mut keep, 0, far);
    douglas_peucker(&ring, eps, &mut keep, far, n);
    (0..n).filter(|&i| keep[i]).map(|i| p[i]).collect()
}

/// A closed Bezier path through `p`, rounded by `roundness` (0 = corners).
fn bezier(p: &[[f64; 2]], roundness: f64) -> BezierPath {
    let n = p.len();
    let mut out = BezierPath {
        vertices: p.to_vec(),
        in_tangents: vec![[0.0; 2]; n],
        out_tangents: vec![[0.0; 2]; n],
        closed: true,
        feather: Vec::new(),
    };
    if roundness > 0.0 {
        for i in 0..n {
            let (prev, next) = (p[(i + n - 1) % n], p[(i + 1) % n]);
            // Catmull–Rom at 50 %.
            let k = roundness / 3.0;
            let t = [(next[0] - prev[0]) * k, (next[1] - prev[1]) * k];
            out.out_tangents[i] = t;
            out.in_tangents[i] = [-t[0], -t[1]];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: u32, h: u32, inside: impl Fn(f64, f64) -> bool) -> Vec<u8> {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if inside(f64::from(x) + 0.5, f64::from(y) + 0.5) {
                    px[((y * w + x) * 4 + 3) as usize] = 255;
                }
            }
        }
        px
    }

    /// A ring: its outside and its hole, about where they are drawn; a speck
    /// below the minimum area is left out.
    #[test]
    fn a_ring_traces_to_two_round_paths_and_specks_are_dropped() {
        let px = image(100, 100, |x, y| {
            let r = ((x - 50.0).powi(2) + (y - 50.0).powi(2)).sqrt();
            (20.0..40.0).contains(&r) || (x < 3.0 && y < 3.0)
        });
        let paths = trace(&px, 100, 100, &TraceOptions::default());
        assert_eq!(paths.len(), 2, "outside and hole");
        let radius = |b: &BezierPath| {
            b.vertices
                .iter()
                .map(|v| ((v[0] - 50.0).powi(2) + (v[1] - 50.0).powi(2)).sqrt())
                .sum::<f64>()
                / b.vertices.len() as f64
        };
        assert!(
            (radius(&paths[0]) - 40.0).abs() < 1.5,
            "{}",
            radius(&paths[0])
        );
        assert!(
            (radius(&paths[1]) - 20.0).abs() < 1.5,
            "{}",
            radius(&paths[1])
        );
        assert!(paths[0].vertices.len() < 60, "simplified");
        assert!(
            paths
                .iter()
                .all(|p| p.closed && p.out_tangents[0] != [0.0; 2])
        );
        // Inverted: the hole and the area outside the ring.
        let inverted = trace(
            &px,
            100,
            100,
            &TraceOptions {
                invert: true,
                ..TraceOptions::default()
            },
        );
        assert!(inverted.len() >= 2);
    }
}

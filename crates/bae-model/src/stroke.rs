//! A paint stroke's path in time: when the brush passes each vertex.

use crate::value::BezierPath;

/// Steps a segment's length is measured in.
const STEPS: usize = 32;

/// Segment `i` of an open `path` (from vertex `i` to the next): its ends and
/// the control points between them.
pub fn segment(path: &BezierPath, i: usize) -> [[f64; 2]; 4] {
    let at = |list: &[[f64; 2]], i: usize| list.get(i).copied().unwrap_or_default();
    let (a, b) = (at(&path.vertices, i), at(&path.vertices, i + 1));
    let (o, t) = (at(&path.out_tangents, i), at(&path.in_tangents, i + 1));
    [a, [a[0] + o[0], a[1] + o[1]], [b[0] + t[0], b[1] + t[1]], b]
}

/// The point of a segment at `t` (0–1).
pub fn point([a, b, c, d]: [[f64; 2]; 4], t: f64) -> [f64; 2] {
    let s = 1.0 - t;
    let k = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
    [0, 1].map(|i| k[0] * a[i] + k[1] * b[i] + k[2] * c[i] + k[3] * d[i])
}

fn length(s: [[f64; 2]; 4]) -> f64 {
    let mut from = s[0];
    (1..=STEPS)
        .map(|i| {
            let to = point(s, i as f64 / STEPS as f64);
            let d = (to[0] - from[0]).hypot(to[1] - from[1]);
            from = to;
            d
        })
        .sum()
}

/// When a brush moving at an even speed passes each vertex of an open path:
/// 0 at the first, 1 at the last.
pub fn even_timing(path: &BezierPath) -> Vec<f64> {
    let n = path.vertices.len();
    let mut out = vec![0.0; n];
    for i in 1..n {
        out[i] = out[i - 1] + length(segment(path, i - 1));
    }
    let total = out.last().copied().unwrap_or(0.0);
    for (i, t) in out.iter_mut().enumerate() {
        *t = if total > 0.0 {
            *t / total
        } else {
            i as f64 / (n.max(2) - 1) as f64
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_even_brush_takes_the_time_the_length_says() {
        let path = |vertices: Vec<[f64; 2]>| BezierPath {
            in_tangents: vec![[0.0; 2]; vertices.len()],
            out_tangents: vec![[0.0; 2]; vertices.len()],
            vertices,
            ..Default::default()
        };
        let t = even_timing(&path(vec![[0.0, 0.0], [30.0, 0.0], [30.0, 10.0]]));
        assert!((t[1] - 0.75).abs() < 1e-9, "{t:?}");
        assert_eq!((t[0], t[2]), (0.0, 1.0));
        // Nowhere to go: the vertices one after the other.
        assert_eq!(even_timing(&path(vec![[5.0, 5.0]; 3])), [0.0, 0.5, 1.0]);
        // A curve is longer than its chord.
        let mut curved = path(vec![[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]]);
        curved.out_tangents[0] = [0.0, 10.0];
        curved.in_tangents[1] = [0.0, 10.0];
        assert!(even_timing(&curved)[1] > 0.6);
    }
}

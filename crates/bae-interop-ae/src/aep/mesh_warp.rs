//! Mesh Warp's Distortion Mesh (`ADBE MESH WARP-0004`).
//!
//! AE keeps it as a grid of Bezier patches: a header (columns and rows of
//! vertices, big-endian u32, then 12 bytes) and per vertex, row by row, ten
//! big-endian f32 — the vertex and the tips of its up, right, down and left
//! handles, in layer-normalized coordinates (y down). Undistorted, the handles
//! sit a third of the way to the neighbours.
//!
//! BAE's Mesh Warp takes a grid of forward displacements (columns and rows as
//! bytes, then little-endian f32 pairs). Each AE cell is a Coons patch of its
//! four Bezier edges; the patches are sampled on BAE's densest grid.

type P = [f64; 2];

/// BAE's grid, sampled from the AE mesh `data`; `None` when it is not one.
pub(super) fn grid(data: &[u8]) -> Option<Vec<u8>> {
    let be = |i: usize| -> Option<u32> {
        Some(u32::from_be_bytes(data.get(i..i + 4)?.try_into().ok()?))
    };
    let (cols, rows) = (be(0)? as usize, be(4)? as usize);
    if !(2..=32).contains(&cols) || !(2..=32).contains(&rows) || data.len() != 20 + cols * rows * 40
    {
        return None;
    }
    let f = |i: usize| {
        f64::from(f32::from_be_bytes(
            data[20 + i * 4..24 + i * 4].try_into().expect("4 bytes"),
        ))
    };
    // Vertex (r, c): point k (0 vertex, 1 up, 2 right, 3 down, 4 left).
    let point = |r: usize, c: usize, k: usize| -> P {
        let i = (r * cols + c) * 10 + k * 2;
        [f(i), f(i + 1)]
    };
    let bezier = |a: P, b: P, c: P, d: P, t: f64| -> P {
        let s = 1.0 - t;
        std::array::from_fn(|k| {
            s * s * s * a[k] + 3.0 * s * s * t * b[k] + 3.0 * s * t * t * c[k] + t * t * t * d[k]
        })
    };
    const N: usize = 32;
    let mut out = vec![N as u8, N as u8];
    for j in 0..N {
        for i in 0..N {
            let (u, v) = (i as f64 / (N - 1) as f64, j as f64 / (N - 1) as f64);
            let x = u * (cols - 1) as f64;
            let y = v * (rows - 1) as f64;
            let (c, r) = ((x as usize).min(cols - 2), (y as usize).min(rows - 2));
            let (s, t) = (x - c as f64, y - r as f64);
            let (p00, p10, p01, p11) = (
                point(r, c, 0),
                point(r, c + 1, 0),
                point(r + 1, c, 0),
                point(r + 1, c + 1, 0),
            );
            let top = bezier(p00, point(r, c, 2), point(r, c + 1, 4), p10, s);
            let bottom = bezier(p01, point(r + 1, c, 2), point(r + 1, c + 1, 4), p11, s);
            let left = bezier(p00, point(r, c, 3), point(r + 1, c, 1), p01, t);
            let right = bezier(p10, point(r, c + 1, 3), point(r + 1, c + 1, 1), p11, t);
            let at: P = std::array::from_fn(|k| {
                (1.0 - t) * top[k] + t * bottom[k] + (1.0 - s) * left[k] + s * right[k]
                    - ((1.0 - s) * (1.0 - t) * p00[k]
                        + s * (1.0 - t) * p10[k]
                        + (1.0 - s) * t * p01[k]
                        + s * t * p11[k])
            });
            for (k, rest) in [u, v].into_iter().enumerate() {
                out.extend_from_slice(&((at[k] - rest) as f32).to_le_bytes());
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An AE mesh of `cols` × `rows` vertices, undistorted, then `edit`ed.
    fn mesh(cols: usize, rows: usize, edit: impl Fn(usize, usize, &mut [f32; 10])) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&(cols as u32).to_be_bytes());
        data.extend_from_slice(&(rows as u32).to_be_bytes());
        data.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0d, 0x0d]);
        let (dx, dy) = (1.0 / (cols - 1) as f32, 1.0 / (rows - 1) as f32);
        for r in 0..rows {
            for c in 0..cols {
                let (x, y) = (c as f32 * dx, r as f32 * dy);
                let mut v = [
                    x,
                    y,
                    x,
                    y - dy / 3.0,
                    x + dx / 3.0,
                    y,
                    x,
                    y + dy / 3.0,
                    x - dx / 3.0,
                    y,
                ];
                edit(r, c, &mut v);
                for f in v {
                    data.extend_from_slice(&f.to_be_bytes());
                }
            }
        }
        data
    }

    fn node(grid: &[u8], i: usize, j: usize) -> [f32; 2] {
        let at = 2 + (j * 32 + i) * 8;
        [0, 4].map(|k| f32::from_le_bytes(grid[at + k..at + k + 4].try_into().unwrap()))
    }

    #[test]
    fn an_undistorted_mesh_moves_nothing() {
        let grid = grid(&mesh(8, 8, |_, _, _| {})).unwrap();
        assert_eq!(grid.len(), 2 + 32 * 32 * 8);
        for j in 0..32 {
            for i in 0..32 {
                let [x, y] = node(&grid, i, j);
                assert!(x.abs() < 1e-5 && y.abs() < 1e-5, "{i} {j}: {x} {y}");
            }
        }
    }

    #[test]
    fn a_moved_vertex_drags_its_neighbourhood() {
        // The middle vertex of a 3 × 3 mesh, handles and all, by (0.1, 0.05).
        let grid = grid(&mesh(3, 3, |r, c, v| {
            if (r, c) == (1, 1) {
                for k in 0..5 {
                    v[2 * k] += 0.1;
                    v[2 * k + 1] += 0.05;
                }
            }
        }))
        .unwrap();
        // Node (16, 16) sits at uv ≈ (0.516, 0.516), just past the vertex.
        let [x, y] = node(&grid, 16, 16);
        assert!((x - 0.1).abs() < 0.01 && (y - 0.05).abs() < 0.01, "{x} {y}");
        assert_eq!(node(&grid, 0, 0), [0.0, 0.0]);
    }

    #[test]
    fn other_data_is_not_a_mesh() {
        assert!(grid(&[0; 40]).is_none());
    }
}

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

use bae_model::effect::param_attr;
use bae_model::{PrimTree, Value};
use std::borrow::Cow;

type P = [f64; 2];

pub(super) const EFFECT: &str = "ADBE MESH WARP";
const ROWS: u32 = 1;
const COLUMNS: u32 = 2;
const MESH: u32 = 4;
/// The effect's mesh as AE had it, written back as long as the grid is the one
/// read from it.
pub(super) const AS_READ: &str = "ae:mesh";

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

/// How far BAE's `grid` moves the point `at` (0 to 1): bilinear between its
/// nodes, as it is drawn. `None` when it is no grid of BAE's.
fn field(grid: &[u8]) -> Option<impl Fn(P) -> P + '_> {
    let [cols, rows] = [0, 1].map(|i| usize::from(*grid.get(i).unwrap_or(&0)));
    let size = 2..=32;
    if !size.contains(&cols) || !size.contains(&rows) || grid.len() != 2 + cols * rows * 8 {
        return None;
    }
    let nodes = grid[2..].as_chunks::<4>().0;
    let node = move |c: usize, r: usize, k: usize| -> f64 {
        f64::from(f32::from_le_bytes(nodes[(r * cols + c) * 2 + k]))
    };
    Some(move |[u, v]: P| {
        let (x, y) = (u * (cols - 1) as f64, v * (rows - 1) as f64);
        let (c, r) = ((x as usize).min(cols - 2), (y as usize).min(rows - 2));
        let (s, t) = (x - c as f64, y - r as f64);
        std::array::from_fn(|k| {
            let row = |r| (1.0 - s) * node(c, r, k) + s * node(c + 1, r, k);
            (1.0 - t) * row(r) + t * row(r + 1)
        })
    })
}

/// AE's mesh of `cells` columns and rows from BAE's `grid`: its vertices are
/// where the grid moves them, and each edge goes through the points the grid
/// has a third and two thirds along it (straight ones stay straight).
fn aes_mesh(grid: &[u8], [columns, rows]: [usize; 2]) -> Option<Vec<u8>> {
    let field = field(grid)?;
    let cells = [columns, rows].map(|n| n.clamp(1, 31));
    let moved = |[c, r]: P| -> P {
        let at = [c / cells[0] as f64, r / cells[1] as f64];
        let by = field(at);
        [at[0] + by[0], at[1] + by[1]]
    };
    // The control point next to `from` of the edge to its neighbour `step` away.
    let handle = |from: P, step: P| -> P {
        let [c, r] = [from[0] + step[0], from[1] + step[1]];
        if c < 0.0 || r < 0.0 || c > cells[0] as f64 || r > cells[1] as f64 {
            return moved(from);
        }
        let along = |t: f64| moved([from[0] + step[0] * t, from[1] + step[1] * t]);
        let [a, b, c, d] = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0].map(along);
        std::array::from_fn(|k| (18.0 * b[k] - 5.0 * a[k] - 9.0 * c[k] + 2.0 * d[k]) / 6.0)
    };
    let mut out = Vec::new();
    for n in cells {
        out.extend((n as u32 + 1).to_be_bytes());
    }
    out.extend([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0d, 0x0d]);
    for r in 0..=cells[1] {
        for c in 0..=cells[0] {
            let at = [c as f64, r as f64];
            let up_right_down_left = [[0., -1.], [1., 0.], [0., 1.], [-1., 0.]];
            let points = [moved(at)].into_iter();
            for p in points.chain(up_right_down_left.map(|step| handle(at, step))) {
                out.extend(p.iter().flat_map(|v| (*v as f32).to_be_bytes()));
            }
        }
    }
    Some(out)
}

/// Mesh Warp's `effect` with its mesh as AE's, of as many rows and columns as
/// the effect says.
pub(super) fn as_ae_keeps(effect: &PrimTree) -> Cow<'_, PrimTree> {
    let key = param_attr(MESH);
    if !effect.spec.attrs.contains_key(&key) {
        return Cow::Borrowed(effect);
    }
    let count = |id: u32| {
        let a = effect.spec.attrs.get(&param_attr(id));
        let v = a.and_then(|a| a.value.as_ref()?.as_f64());
        v.unwrap_or(7.0).round() as usize
    };
    let cells = [count(COLUMNS), count(ROWS)];
    let as_read = match effect
        .spec
        .attrs
        .get(AS_READ)
        .and_then(|a| a.value.as_ref())
    {
        Some(Value::Bytes(b)) => Some(b),
        _ => None,
    };
    let as_read = as_read.and_then(|b| Some((grid(b)?, b)));
    let mut out = effect.clone();
    if let Some(a) = out.spec.attrs.get_mut(&key) {
        let keys = a.keyframes.values_mut().map(|k| &mut k.value);
        for value in a.value.iter_mut().chain(keys) {
            let Value::Bytes(b) = value else { continue };
            let aes = as_read.as_ref().filter(|(grid, _)| grid == b);
            if let Some(mesh) = aes
                .map(|(_, b)| (*b).clone())
                .or_else(|| aes_mesh(b, cells))
            {
                *value = Value::Bytes(mesh);
            }
        }
    }
    Cow::Owned(out)
}

/// Whether `data` is a mesh as AE keeps it.
pub(super) fn is_aes(data: &[u8]) -> bool {
    grid(data).is_some()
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

    /// BAE's own grid as AE's mesh: AE draws it, and it reads back, as BAE drew
    /// it.
    #[test]
    fn a_grid_of_ours_comes_back_from_aes_mesh() {
        for (cols, rows) in [(8_u8, 8_u8), (4, 6), (32, 32)] {
            let mut ours = vec![cols, rows];
            for i in 0..usize::from(cols) * usize::from(rows) {
                let wave = |k: usize| ((i * (3 + k)) as f32 * 0.7).sin() * 0.03;
                // Smooth where it is finer than AE's mesh.
                let x = (i % usize::from(cols)) as f32 / f32::from(cols - 1);
                let d = if cols == 32 {
                    [0.05 * x * (1.0 - x), 0.02 * x]
                } else {
                    [wave(0), wave(1)]
                };
                ours.extend(d.iter().flat_map(|v| v.to_le_bytes()));
            }
            let cells = if cols == 32 {
                [7, 7]
            } else {
                [cols, rows].map(|n| usize::from(n) - 1)
            };
            let aes = aes_mesh(&ours, cells).unwrap();
            assert_eq!(aes.len(), 20 + (cells[0] + 1) * (cells[1] + 1) * 40);
            assert!(is_aes(&aes));
            let back = grid(&aes).unwrap();
            let field = field(&ours).unwrap();
            for j in 0..32 {
                for i in 0..32 {
                    let wanted = field([i as f64 / 31.0, j as f64 / 31.0]);
                    for (got, wanted) in node(&back, i, j).into_iter().zip(wanted) {
                        assert!(
                            (f64::from(got) - wanted).abs() < 2e-4,
                            "{i} {j}: {got} {wanted}"
                        );
                    }
                }
            }
        }
        // A new effect's, to the byte.
        let still = [&[2_u8, 2][..], &[0; 32]].concat();
        let aes = aes_mesh(&still, [7, 7]).unwrap();
        assert_eq!(
            aes[..20],
            [
                0, 0, 0, 8, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0d, 0x0d
            ]
        );
        let first = [
            0.0,
            0.0,
            0.0,
            0.0,
            1.0 / 21.0,
            0.0,
            0.0,
            1.0 / 21.0,
            0.0,
            0.0_f32,
        ];
        assert_eq!(aes[20..60], first.map(f32::to_be_bytes).concat());
    }

    #[test]
    fn other_data_is_not_a_mesh() {
        assert!(grid(&[0; 40]).is_none());
    }
}

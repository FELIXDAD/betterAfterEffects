//! Liquify's Distortion Mesh (`ADBE LIQUIFY-0014`).
//!
//! AE keeps the nodes a stroke has touched: a header of 52 bytes (big-endian:
//! a mark, version 3, the header's size, 8 bytes it leaves as they were, how many
//! nodes; then where the last stroke ended and the rectangle they are in, which
//! it does not go by when it draws), and per node, row by row, how far from its
//! place the picture is read (two f32, layer pixels) and which node it is (two
//! u16). There is a node every 4 pixels from the layer's corner, whatever the
//! layer's size and the effect's Mesh Size (AE 26.2.1); between them it is
//! bilinear.
//!
//! BAE has a grid with every node of the layer: columns, rows, spacing, origin,
//! then the same offsets.

use bae_model::Value;

pub(super) const PARAM: &str = "ADBE LIQUIFY-0014";
const HEADER: usize = 52;
const SPACING: f64 = 4.0;
/// AE leaves out nodes that move less.
const STILL: f64 = 5e-4;

/// Whether AE's `data` moves nothing.
pub(super) fn is_still(data: &[u8]) -> bool {
    data.get(20..24) == Some(&[0; 4])
}

/// BAE's grid of a layer of `size` from AE's `data`, `None` when it is no mesh.
/// (All of it where nothing is moved too: a key has to have as many numbers as
/// the next one.)
pub(super) fn grid(data: &[u8], size: [f64; 2]) -> Option<Value> {
    let word = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let start = word(8)? as usize;
    let count = word(20)? as usize;
    let nodes = data.get(start..)?.as_chunks::<12>().0;
    if word(0)? != 0x0d0d || start < 24 || nodes.len() < count {
        return None;
    }
    // (One more than the layer needs: outside of it nothing moves.)
    let [cols, rows] = size.map(|v| (v / SPACING).ceil().clamp(1.0, 65535.0) as usize + 2);
    let mut out = vec![0.0; 5 + 2 * cols * rows];
    out[..3].copy_from_slice(&[cols as f64, rows as f64, SPACING]);
    for n in &nodes[..count] {
        let f = |i: usize| f64::from(f32::from_be_bytes([n[i], n[i + 1], n[i + 2], n[i + 3]]));
        let [x, y] = [8, 10].map(|i| usize::from(u16::from_be_bytes([n[i], n[i + 1]])));
        let by = [f(0), f(4)];
        if x < cols && y < rows && by.iter().all(|v| v.is_finite()) {
            let at = 5 + 2 * (y * cols + x);
            out[at..at + 2].copy_from_slice(&by);
        }
    }
    Some(Value::FloatList(out))
}

/// AE's data of BAE's grid `list` (empty: nothing is moved); `None` when it is
/// none.
pub(super) fn data(list: &[f64]) -> Option<Vec<u8>> {
    let list = if list.is_empty() {
        &[1.0, 1.0, SPACING, 0.0, 0.0, 0.0, 0.0]
    } else {
        list
    };
    let (head, offsets) = list.split_at_checked(5)?;
    let [cols, rows] = [head[0], head[1]].map(|v| v as usize);
    let (cell, origin) = (head[2].max(1.0), [head[3], head[4]]);
    if cols == 0 || rows == 0 || offsets.len() != cols.checked_mul(rows)?.checked_mul(2)? {
        return None;
    }
    // Where AE has a node, between BAE's.
    let moved = |at: [f64; 2]| -> [f64; 2] {
        let [x, y] = [0, 1].map(|k| (at[k] - origin[k]) / cell);
        let [last_x, last_y] = [cols, rows].map(|n| (n - 1) as f64);
        if x < 0.0 || y < 0.0 || x > last_x || y > last_y {
            return [0.0; 2];
        }
        let (c, r) = (x as usize, y as usize);
        let (s, t) = (x - c as f64, y - r as f64);
        let node = |c: usize, r: usize, k: usize| {
            offsets[2 * (r.min(rows - 1) * cols + c.min(cols - 1)) + k]
        };
        [0, 1].map(|k| {
            let row = |r| (1.0 - s) * node(c, r, k) + s * node(c + 1, r, k);
            (1.0 - t) * row(r) + t * row(r + 1)
        })
    };
    let end = |n: usize, origin: f64| {
        let last = ((origin + (n - 1) as f64 * cell) / SPACING).floor();
        last.clamp(0.0, 65534.0) as usize
    };
    let (mut nodes, mut count, mut right, mut bottom) = (Vec::new(), 0_u32, 0, 0);
    for y in 0..=end(rows, origin[1]) {
        for x in 0..=end(cols, origin[0]) {
            let by = moved([x as f64 * SPACING, y as f64 * SPACING]);
            if by[0].hypot(by[1]) < STILL {
                continue;
            }
            nodes.extend(by.iter().flat_map(|v| (*v as f32).to_be_bytes()));
            nodes.extend([x, y].iter().flat_map(|v| (*v as u16).to_be_bytes()));
            (count, right, bottom) = (count + 1, right.max(x), y);
        }
    }
    let mut out = Vec::with_capacity(HEADER + nodes.len());
    for word in [0x0d0d, 0x0003_0000, HEADER as u32, 0, 0, count, 0, 0, 0] {
        out.extend(word.to_be_bytes());
    }
    // Left, right, top, bottom.
    for v in [0, right, 0, bottom] {
        out.extend((v as f32 * SPACING as f32).to_be_bytes());
    }
    out.extend(nodes);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of BAE's (a node every 8 pixels) as AE's nodes, and back.
    #[test]
    fn a_grid_of_ours_comes_back_from_aes_nodes() {
        let (cols, rows) = (6, 5);
        let mut ours = vec![cols as f64, rows as f64, 8.0, 0.0, 0.0];
        for i in 0..cols * rows {
            // Still at the edges, as a stroke leaves them.
            let inside = i % cols > 0 && i % cols < cols - 1 && i / cols > 0 && i / cols < rows - 1;
            let by = if inside {
                [(i as f64).sin() * 9.0, (i as f64).cos() * 7.0]
            } else {
                [0.0; 2]
            };
            ours.extend(by);
        }
        let aes = data(&ours).unwrap();
        assert_eq!(aes[..12], [0, 0, 13, 13, 0, 3, 0, 0, 0, 0, 0, 52]);
        let Some(Value::FloatList(back)) = grid(&aes, [40.0, 32.0]) else {
            panic!("no mesh");
        };
        assert_eq!(back[..5], [12.0, 10.0, 4.0, 0.0, 0.0]);
        for y in 0..rows {
            for x in 0..cols {
                for k in 0..2 {
                    let (a, b) = (
                        ours[5 + 2 * (y * cols + x) + k],
                        back[5 + 2 * (2 * y * 12 + 2 * x) + k],
                    );
                    assert!((a - b).abs() < 1e-5, "{x} {y}: {a} {b}");
                }
            }
        }
        // Between two nodes, half of each.
        let (left, right) = (back[5 + 2 * (2 * 12 + 2)], back[5 + 2 * (2 * 12 + 4)]);
        assert!((back[5 + 2 * (2 * 12 + 3)] - (left + right) / 2.0).abs() < 1e-5);
    }

    #[test]
    fn a_mesh_nobody_pushed() {
        let mut new = vec![0; HEADER];
        new[2..4].copy_from_slice(&[13, 13]);
        new[5] = 3;
        new[11] = 52;
        assert!(is_still(&new));
        let Some(Value::FloatList(still)) = grid(&new, [100.0, 50.0]) else {
            panic!("no mesh");
        };
        assert_eq!(still[..5], [27.0, 15.0, 4.0, 0.0, 0.0]);
        assert_eq!(still.len(), 5 + 2 * 27 * 15);
        assert!(still[5..].iter().all(|v| *v == 0.0));
        for ours in [&[][..], &[1.0, 1.0, 8.0, 0.0, 0.0, 0.0, 0.0], &still] {
            assert_eq!(data(ours).as_ref(), Some(&new));
        }
        assert_eq!((grid(&[0; 60], [100.0; 2]), data(&[2.0; 7])), (None, None));
    }
}

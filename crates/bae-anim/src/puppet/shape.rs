//! The mesh over what of a layer is opaque: its traced outline, and the
//! triangles over it.

use std::collections::HashMap;

use bae_model::Value;
use glam::DVec2;

use super::{Mesh, outlines_of_ae};

/// Cells on the long side of a traced outline.
pub const TRACE_CELLS: f64 = 256.0;

/// Where a layer is opaque, on a grid of cells (layer pixels): its alpha
/// traced at mesh precision, grown by the mesh's Expansion.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    /// Layer-pixel corner of cell (0, 0).
    pub origin: DVec2,
    /// Cell side (layer pixels).
    pub step: f64,
    /// Cells per row.
    pub cols: usize,
    /// Rows of cells.
    pub rows: usize,
    /// Per cell, row by row: inside the shape.
    pub on: Vec<bool>,
}

impl Mask {
    /// Cells whose most opaque pixel shows (alpha above 1/32), grown by
    /// `grow` pixels.
    pub fn from_alpha(
        origin: DVec2,
        step: f64,
        cols: usize,
        rows: usize,
        alpha: &[f32],
        grow: f64,
    ) -> Mask {
        let solid: Vec<bool> = (0..cols * rows)
            .map(|i| alpha.get(i).is_some_and(|a| *a > 1.0 / 32.0))
            .collect();
        let r = (grow / step).ceil().max(0.0) as isize;
        let mut on = solid.clone();
        if r > 0 {
            for y in 0..rows as isize {
                for x in 0..cols as isize {
                    if solid[(y * cols as isize + x) as usize] {
                        continue;
                    }
                    let hit = (-r..=r).any(|dy| {
                        (-r..=r).any(|dx| {
                            let (u, v) = (x + dx, y + dy);
                            dx * dx + dy * dy <= r * r
                                && u >= 0
                                && v >= 0
                                && u < cols as isize
                                && v < rows as isize
                                && solid[(v * cols as isize + u) as usize]
                        })
                    });
                    on[(y * cols as isize + x) as usize] = hit;
                }
            }
        }
        Mask {
            origin,
            step,
            cols,
            rows,
            on,
        }
    }

    /// Whether `p` (layer pixels) is inside; outside the grid counts as out
    /// unless the expansion reaches past the layer (the nearest cell).
    pub fn at(&self, p: DVec2) -> bool {
        let c = ((p - self.origin) / self.step).floor();
        let x = (c.x as isize).clamp(0, self.cols as isize - 1) as usize;
        let y = (c.y as isize).clamp(0, self.rows as isize - 1) as usize;
        self.on.get(y * self.cols + x).copied().unwrap_or(false)
    }

    /// Area inside (square pixels).
    pub fn area(&self) -> f64 {
        self.on.iter().filter(|b| **b).count() as f64 * self.step * self.step
    }

    /// Auto-traced Shapes: cols, rows, step, origin, then the cells as run
    /// lengths, alternately out and in (starting out).
    pub fn to_value(&self) -> Value {
        let mut f = vec![
            self.cols as f64,
            self.rows as f64,
            self.step,
            self.origin.x,
            self.origin.y,
        ];
        let (mut current, mut run) = (false, 0.0);
        for &b in &self.on {
            if b == current {
                run += 1.0;
            } else {
                f.push(run);
                current = b;
                run = 1.0;
            }
        }
        f.push(run);
        Value::FloatList(f)
    }

    /// The cells of a layer (`min .. max`) inside `outlines`.
    fn from_outlines(outlines: &[Vec<DVec2>], min: DVec2, max: DVec2) -> Mask {
        let size = (max - min).max(DVec2::ONE);
        let step = (size.max_element() / TRACE_CELLS).max(1.0);
        let (cols, rows) = (
            (size.x / step).ceil() as usize,
            (size.y / step).ceil() as usize,
        );
        let mut on = vec![false; cols * rows];
        for row in 0..rows {
            let y = min.y + (row as f64 + 0.5) * step;
            for outline in outlines {
                // Where the row's middle goes in and out.
                let mut sides: Vec<f64> = (0..outline.len())
                    .filter_map(|i| {
                        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
                        ((a.y > y) != (b.y > y))
                            .then(|| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
                    })
                    .collect();
                sides.sort_by(f64::total_cmp);
                for span in sides.as_chunks::<2>().0 {
                    let [from, to] = span.map(|x| ((x - min.x) / step - 0.5).ceil().max(0.0));
                    for col in from as usize..(to as usize).min(cols) {
                        on[row * cols + col] = true;
                    }
                }
            }
        }
        Mask {
            origin: min,
            step,
            cols,
            rows,
            on,
        }
    }

    /// The mask a value from [`Mask::to_value`] holds (`None` when empty).
    pub fn from_value(v: &Value) -> Option<Mask> {
        let Value::FloatList(f) = v else {
            return None;
        };
        let (cols, rows) = (*f.first()? as usize, *f.get(1)? as usize);
        let (step, origin) = (*f.get(2)?, DVec2::new(*f.get(3)?, *f.get(4)?));
        if cols == 0 || rows == 0 || cols * rows > 1 << 20 || step <= 0.0 {
            return None;
        }
        let mut on = Vec::with_capacity(cols * rows);
        let mut inside = false;
        for run in f.get(5..)? {
            on.extend(std::iter::repeat_n(inside, *run as usize));
            inside = !inside;
        }
        on.resize(cols * rows, false);
        Some(Mask {
            origin,
            step,
            cols,
            rows,
            on,
        })
    }

    /// The mask grown by `grow` pixels.
    pub fn grown(&self, grow: f64) -> Mask {
        let alpha: Vec<f32> = self.on.iter().map(|b| f32::from(u8::from(*b))).collect();
        Mask::from_alpha(self.origin, self.step, self.cols, self.rows, &alpha, grow)
    }
}

/// How far (layer pixels) a mesh reaches past the outline, by its Expansion.
pub fn reach(expansion: f64, legacy: bool) -> f64 {
    expansion.max(0.0) * if legacy { 1.0 } else { 1.5 }
}

/// The Puppet mesh of a layer whose content spans `min .. max` (layer
/// pixels): over the stored outline (`outlines`, BAE's or AE's) when there is
/// one, else a grid over the bounds, either grown by `grow` pixels ([`reach`]).
pub fn mesh_of(outlines: Option<&Value>, [min, max]: [DVec2; 2], grow: f64, density: f64) -> Mesh {
    let mask = match outlines {
        // From AE, as it keeps them.
        Some(Value::Bytes(b)) if !b.is_empty() => {
            Some(Mask::from_outlines(&outlines_of_ae(b), min, max))
        }
        other => other.and_then(Mask::from_value),
    };
    let (min, max) = (min - grow, max + grow);
    match mask {
        Some(mask) => traced(min, max, density, &mask.grown(grow)),
        None => grid(min, max, density),
    }
}

/// A grid of about `35 × density` triangles over `min .. max`.
pub fn grid(min: DVec2, max: DVec2, density: f64) -> Mesh {
    let size = (max - min).max(DVec2::ONE);
    build(min, max, cell_for(size.x * size.y, density), |_| true)
}

/// The mesh over the shape `mask` traces (AE's auto-traced outline): about
/// `35 × density` triangles over its area, triangles kept where the shape is,
/// so separate parts get separate meshes. A layer with nothing opaque gets the
/// whole grid.
pub fn traced(min: DVec2, max: DVec2, density: f64, mask: &Mask) -> Mesh {
    let area = mask.area();
    if area <= 0.0 {
        return grid(min, max, density);
    }
    let mut mesh = build(min, max, cell_for(area, density), |t| {
        let centre = (t[0] + t[1] + t[2]) / 3.0;
        mask.at(centre) || t.iter().any(|v| mask.at(*v))
    });
    hug(&mut mesh, mask);
    mesh
}

/// Pulls the outline vertices of `mesh` that lie off `mask` onto its edge, so
/// the mesh follows the traced shape instead of the grid's staircase.
fn hug(mesh: &mut Mesh, mask: &Mask) {
    let mut uses: HashMap<(u32, u32), u8> = HashMap::new();
    let mut neighbours = vec![Vec::new(); mesh.rest.len()];
    for t in &mesh.tris {
        for k in 0..3 {
            let (u, v) = (t[k], t[(k + 1) % 3]);
            *uses.entry((u.min(v), u.max(v))).or_default() += 1;
            if !neighbours[u as usize].contains(&v) {
                neighbours[u as usize].push(v);
                neighbours[v as usize].push(u);
            }
        }
    }
    let mut outline = vec![false; mesh.rest.len()];
    for ((u, v), n) in uses {
        if n == 1 {
            outline[u as usize] = true;
            outline[v as usize] = true;
        }
    }
    let rest = mesh.rest.clone();
    for (i, on) in outline.into_iter().enumerate() {
        let p = rest[i];
        if !on || mask.at(p) {
            continue;
        }
        // Towards the middle of its neighbours inside the shape.
        let inside: Vec<DVec2> = neighbours[i]
            .iter()
            .map(|n| rest[*n as usize])
            .filter(|q| mask.at(*q))
            .collect();
        if inside.is_empty() {
            continue;
        }
        let target = inside.iter().copied().sum::<DVec2>() / inside.len() as f64;
        if !mask.at(target) {
            continue;
        }
        let (mut out, mut ins) = (p, target);
        for _ in 0..10 {
            let m = (out + ins) / 2.0;
            if mask.at(m) {
                ins = m;
            } else {
                out = m;
            }
        }
        mesh.rest[i] = ins;
    }
}

/// Grid triangles of side `cell` over `min .. max` that `keep` accepts,
/// with only the vertices they use.
fn build(min: DVec2, max: DVec2, cell: f64, keep: impl Fn([DVec2; 3]) -> bool) -> Mesh {
    let size = (max - min).max(DVec2::ONE);
    let cols = ((size.x / cell).ceil() as usize).clamp(1, 200);
    let rows = ((size.y / cell).ceil() as usize).clamp(1, 200);
    let step = size / DVec2::new(cols as f64, rows as f64);
    let grid: Vec<DVec2> = (0..=rows)
        .flat_map(|j| (0..=cols).map(move |i| (i, j)))
        .map(|(i, j)| min + DVec2::new(i as f64, j as f64) * step)
        .collect();
    let at = |i: usize, j: usize| j * (cols + 1) + i;
    let mut index = vec![u32::MAX; grid.len()];
    let mut rest = Vec::new();
    let mut tris = Vec::with_capacity(cols * rows * 2);
    for j in 0..rows {
        for i in 0..cols {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            // Alternate the diagonal so the mesh has no grain.
            let pair = if (i + j) % 2 == 0 {
                [[a, b, c], [a, c, d]]
            } else {
                [[a, b, d], [b, c, d]]
            };
            for t in pair {
                if !keep(t.map(|v| grid[v])) {
                    continue;
                }
                tris.push(t.map(|v| {
                    if index[v] == u32::MAX {
                        index[v] = rest.len() as u32;
                        rest.push(grid[v]);
                    }
                    index[v]
                }));
            }
        }
    }
    Mesh { rest, tris }
}

/// The cell side giving about `35 × density` triangles over `area`.
fn cell_for(area: f64, density: f64) -> f64 {
    let triangles = (35.0 * density.max(1.0)).min(20_000.0);
    (2.0 * area.max(1.0) / triangles).sqrt().max(2.0)
}

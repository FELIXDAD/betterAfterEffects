//! The mesh over what of a layer is opaque: its traced outline, and the
//! triangles over it.

use std::collections::HashMap;

use bae_model::Value;
use glam::DVec2;

use super::{Mesh, cross, outlines_of_ae};

/// Cells on the long side of a traced outline.
pub const TRACE_CELLS: f64 = 512.0;
/// Above so many parts (dust, a starfield) they share one mesh.
const MOST_PARTS: usize = 400;
/// Triangles for each unit of Density.
const BY_DENSITY: f64 = 35.0;
const MOST_TRIANGLES: f64 = 20_000.0;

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
    /// Cells whose most opaque pixel shows (alpha above 1/32).
    pub fn from_alpha(origin: DVec2, step: f64, cols: usize, rows: usize, alpha: &[f32]) -> Mask {
        let shows = |i: usize| alpha.get(i).is_some_and(|a| *a > 1.0 / 32.0);
        Mask {
            origin,
            step,
            cols,
            rows,
            on: (0..cols * rows).map(shows).collect(),
        }
    }

    /// Whether `p` (layer pixels) is inside, a cell's sides with it.
    pub fn at(&self, p: DVec2) -> bool {
        let c = (p - self.origin) / self.step;
        let cell = |x: f64, y: f64| {
            let within = x >= 0.0 && y >= 0.0 && x < self.cols as f64 && y < self.rows as f64;
            within && self.on[y as usize * self.cols + x as usize]
        };
        let ([x, y], [u, v]) = (c.floor().to_array(), (c.ceil() - 1.0).to_array());
        cell(x, y) || cell(u, v) || cell(x, v) || cell(u, y)
    }

    /// The corners of what is inside; `None` when nothing is.
    fn extent(&self) -> Option<[DVec2; 2]> {
        let cells = (0..self.on.len()).filter(|i| self.on[*i]);
        let cells = cells.map(|i| glam::USizeVec2::new(i % self.cols, i / self.cols));
        let first = (glam::USizeVec2::MAX, glam::USizeVec2::ZERO);
        let (lo, hi) = cells.fold(first, |(lo, hi), c| (lo.min(c), hi.max(c + 1)));
        let at = |c: glam::USizeVec2| self.origin + c.as_dvec2() * self.step;
        (lo.x < hi.x).then(|| [at(lo), at(hi)])
    }

    /// Its parts that do not touch, not even at a corner.
    fn parts(&self) -> Vec<Mask> {
        let (cols, rows) = (self.cols, self.rows);
        let mut left = self.on.clone();
        let mut out = Vec::new();
        for start in 0..left.len() {
            if !left[start] {
                continue;
            }
            left[start] = false;
            let mut cells = vec![start];
            let mut next = 0;
            while let Some(&i) = cells.get(next) {
                next += 1;
                let (x, y) = (i % cols, i / cols);
                for v in y.saturating_sub(1)..(y + 2).min(rows) {
                    for u in x.saturating_sub(1)..(x + 2).min(cols) {
                        if std::mem::take(&mut left[v * cols + u]) {
                            cells.push(v * cols + u);
                        }
                    }
                }
            }
            let (mut lo, mut hi) = ([cols, rows], [0, 0]);
            for i in &cells {
                for (k, c) in [i % cols, i / cols].into_iter().enumerate() {
                    (lo[k], hi[k]) = (lo[k].min(c), hi[k].max(c + 1));
                }
            }
            let (wide, high) = (hi[0] - lo[0], hi[1] - lo[1]);
            let mut on = vec![false; wide * high];
            for i in cells {
                on[(i / cols - lo[1]) * wide + i % cols - lo[0]] = true;
            }
            out.push(Mask {
                origin: self.origin + DVec2::new(lo[0] as f64, lo[1] as f64) * self.step,
                step: self.step,
                cols: wide,
                rows: high,
                on,
            });
        }
        out
    }

    /// The cells whose middle is in the triangle `t`.
    fn cells_in(&self, t: [DVec2; 3]) -> impl Iterator<Item = usize> {
        let [a, b, c] = t;
        let most = DVec2::new(self.cols as f64, self.rows as f64);
        let cell = |p: DVec2| ((p - self.origin) / self.step).clamp(DVec2::ZERO, most);
        let (lo, hi) = (cell(a.min(b).min(c)), cell(a.max(b).max(c)));
        let (cols, step, origin) = (self.cols, self.step, self.origin);
        let across = lo.x as usize..hi.x.ceil() as usize;
        let down = lo.y as usize..hi.y.ceil() as usize;
        let cells = down.flat_map(move |y| across.clone().map(move |x| (x, y)));
        cells.filter_map(move |(x, y)| {
            let p = origin + (DVec2::new(x as f64, y as f64) + 0.5) * step;
            let sides = [cross(a, b, p), cross(b, c, p), cross(c, a, p)];
            let within = sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0);
            within.then_some(y * cols + x)
        })
    }

    /// Whether `mesh` leaves out more of what is inside than the slivers
    /// between its edges and a curve.
    fn sticks_out(&self, mesh: &Mesh) -> bool {
        let mut left = self.on.clone();
        for t in &mesh.tris {
            for i in self.cells_in(t.map(|v| mesh.rest[v as usize])) {
                left[i] = false;
            }
        }
        let count = |cells: &[bool]| cells.iter().filter(|c| **c).count();
        count(&left) * 20 > count(&self.on) + 40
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

    /// The cells inside `outline`, of a layer that spans `min .. max`.
    fn from_outline(outline: &[DVec2], [min, max]: [DVec2; 2]) -> Mask {
        let size = (max - min).max(DVec2::ONE);
        let step = (size.max_element() / TRACE_CELLS).max(1.0);
        let (cols, rows) = (
            (size.x / step).ceil() as usize,
            (size.y / step).ceil() as usize,
        );
        let mut on = vec![false; cols * rows];
        for row in 0..rows {
            let y = min.y + (row as f64 + 0.5) * step;
            // Where the row's middle goes in and out.
            let mut sides: Vec<f64> = (0..outline.len())
                .filter_map(|i| {
                    let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
                    ((a.y > y) != (b.y > y)).then(|| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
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

    /// The mask grown by `grow` pixels, to whole cells, with the room it takes.
    pub fn grown(&self, grow: f64) -> Mask {
        let by = (grow / self.step).ceil();
        if by.is_nan() || by <= 0.0 {
            return self.clone();
        }
        let room = by as usize + 1;
        let (cols, rows) = (self.cols + 2 * room, self.rows + 2 * room);
        // The squares of how far the closest cell inside is: in each cell's
        // row, then over all rows.
        let mut away = vec![(cols * cols + rows * rows) as f64; cols * rows];
        for i in (0..self.on.len()).filter(|i| self.on[*i]) {
            away[(i / self.cols + room) * cols + i % self.cols + room] = 0.0;
        }
        away.chunks_exact_mut(cols).for_each(nearest);
        let mut column = vec![0.0; rows];
        for x in 0..cols {
            for (y, c) in column.iter_mut().enumerate() {
                *c = away[y * cols + x];
            }
            nearest(&mut column);
            for (y, c) in column.iter().enumerate() {
                away[y * cols + x] = *c;
            }
        }
        Mask {
            origin: self.origin - room as f64 * self.step,
            step: self.step,
            cols,
            rows,
            on: away.into_iter().map(|d| d <= by * by).collect(),
        }
    }
}

/// Replaces each `f[i]` by the least `f[j] + (i - j)^2` (Felzenszwalb and
/// Huttenlocher 2012: the lower envelope of the parabolas).
fn nearest(f: &mut [f64]) {
    let own = f.to_vec();
    // The parabolas that are lowest somewhere, and from where on.
    let mut low: Vec<(usize, f64)> = Vec::with_capacity(f.len());
    for (q, v) in own.iter().enumerate() {
        let mut from = f64::NEG_INFINITY;
        while let Some(&(p, since)) = low.last() {
            let (a, b) = (p as f64, q as f64);
            from = (v + b * b - own[p] - a * a) / (2.0 * (b - a));
            if from > since {
                break;
            }
            low.pop();
            from = f64::NEG_INFINITY;
        }
        low.push((q, from));
    }
    let mut k = 0;
    for (i, f) in f.iter_mut().enumerate() {
        while low.get(k + 1).is_some_and(|(_, from)| *from < i as f64) {
            k += 1;
        }
        let (p, _) = low[k];
        *f = own[p] + (i.abs_diff(p) * i.abs_diff(p)) as f64;
    }
}

/// How far (layer pixels) a mesh reaches past the outline, by its Expansion.
pub fn reach(expansion: f64, legacy: bool) -> f64 {
    expansion.max(0.0) * if legacy { 1.0 } else { 1.5 }
}

/// The Puppet mesh of a layer whose content spans `bounds` (layer pixels):
/// over each part of the stored outline (`outlines`, BAE's or AE's) when there
/// is one, else a grid over the bounds, either grown by `grow` pixels
/// ([`reach`]).
pub fn mesh_of(outlines: Option<&Value>, bounds: [DVec2; 2], grow: f64, density: f64) -> Mesh {
    let mut parts = match outlines {
        // From AE, as it keeps them.
        Some(Value::Bytes(b)) => outlines_of_ae(b)
            .iter()
            .map(|o| Mask::from_outline(o, bounds))
            .filter(|m| m.area() > 0.0)
            .collect(),
        Some(v) => match Mask::from_value(v) {
            Some(mask) => match mask.parts() {
                parts if parts.len() > MOST_PARTS => vec![mask],
                parts => parts,
            },
            None => vec![],
        },
        None => vec![],
    };
    if parts.is_empty() {
        return grid(bounds[0] - grow, bounds[1] + grow, density);
    }
    // Each has its triangles, as in AE, as long as there are not too many.
    let density = density.min(MOST_TRIANGLES / BY_DENSITY / parts.len() as f64);
    let mut out = Mesh::default();
    for part in &mut parts {
        let mesh = traced(density, &part.grown(grow));
        let from = out.rest.len() as u32;
        out.rest.extend(mesh.rest);
        let tris = mesh.tris.iter().map(|t| t.map(|v| v + from));
        out.tris.extend(tris);
    }
    out
}

/// A grid of about `35 × density` triangles over `min .. max`.
pub fn grid(min: DVec2, max: DVec2, density: f64) -> Mesh {
    let size = (max - min).max(DVec2::ONE);
    build(min, max, cell_for(size.x * size.y, density), |_| true)
}

/// The mesh over the shape `mask` traces: about `35 × density` triangles over
/// its area, triangles kept where the shape is.
pub fn traced(density: f64, mask: &Mask) -> Mesh {
    let Some([min, max]) = mask.extent() else {
        return Mesh::default();
    };
    let cell = cell_for(mask.area(), density);
    let mut mesh = build(min, max, cell, |t| met(mask, t));
    hug(&mut mesh, mask);
    // What is thinner than the triangles slips between them.
    if mask.sticks_out(&mesh) {
        mesh = build(min, max, cell, |t| {
            met(mask, t) || mask.cells_in(t).any(|i| mask.on[i])
        });
    }
    mesh
}

/// Whether the centre or a corner of the triangle `t` is inside.
fn met(mask: &Mask, t: [DVec2; 3]) -> bool {
    mask.at((t[0] + t[1] + t[2]) / 3.0) || t.iter().any(|v| mask.at(*v))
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
    let rest = mesh.rest.clone();
    let mut outline = vec![false; mesh.rest.len()];
    for ((u, v), n) in uses {
        if n == 1 {
            outline[u as usize] = true;
            outline[v as usize] = true;
        }
    }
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
    let triangles = BY_DENSITY * density.clamp(0.1, MOST_TRIANGLES / BY_DENSITY);
    (2.0 * area.max(1.0) / triangles).sqrt().max(2.0)
}

#[cfg(test)]
mod tests {
    use super::super::point_at;
    use super::*;

    /// `text`'s `#` cells, one pixel each.
    fn mask(text: &[&str]) -> Mask {
        Mask {
            origin: DVec2::ZERO,
            step: 1.0,
            cols: text[0].len(),
            rows: text.len(),
            on: text
                .iter()
                .flat_map(|r| r.bytes())
                .map(|b| b == b'#')
                .collect(),
        }
    }

    #[test]
    fn growing_reaches_all_cells_within() {
        let small = mask(&["#......", ".......", "......#", "...#..."]);
        for by in [1i32, 2, 3, 5] {
            let grown = small.grown(f64::from(by));
            for i in 0..grown.on.len() {
                let p = grown.origin + DVec2::new((i % grown.cols) as f64, (i / grown.cols) as f64);
                let close = [[0.0, 0.0], [6.0, 2.0], [3.0, 3.0]]
                    .iter()
                    .any(|c| DVec2::from(*c).distance_squared(p) <= f64::from(by * by));
                assert_eq!(grown.on[i], close, "{p} grown by {by}");
            }
        }
    }

    /// Two letters close to each other: a mesh for each, both as fine, so that
    /// a pin on one leaves the other alone.
    #[test]
    fn parts_get_meshes_of_their_own() {
        let row = "##########..##########";
        let letters = mask(&[row; 20]);
        assert_eq!(letters.parts().len(), 2);
        let bounds = [DVec2::ZERO, DVec2::new(22.0, 20.0)];
        let mesh = mesh_of(Some(&letters.to_value()), bounds, 1.5, 1.0);
        let parts = mesh.pieces(&[]);
        assert_eq!(parts.len(), 2);
        for (part, _) in &parts {
            assert!((30..60).contains(&part.tris.len()), "{}", part.tris.len());
        }
        // The later pin's part comes last, on top of the other.
        let at = |x: f64| (mesh.nearest(DVec2::new(x, 10.0))).unwrap();
        let parts = mesh.pieces(&[(0, at(17.0)), (1, at(5.0))]);
        assert!(parts[0].0.rest[0].x > 10.0 && parts[1].0.rest[0].x < 10.0);
    }

    #[test]
    fn traced_meshes_follow_the_outline() {
        // A disc of radius 30 in an 80 × 80 layer, cells of 1 px: the grid's
        // corners outside it are pulled onto its edge.
        let n = 80;
        let alpha: Vec<f32> = (0..n * n)
            .map(|i| {
                let d = DVec2::new((i % n) as f64 + 0.5, (i / n) as f64 + 0.5) - 40.0;
                if d.length() <= 30.0 { 1.0 } else { 0.0 }
            })
            .collect();
        let mask = Mask::from_alpha(DVec2::ZERO, 1.0, n, n, &alpha);
        let mesh = traced(10.0, &mask);
        assert!(
            mesh.rest.iter().all(|p| mask.at(*p)),
            "every vertex on the shape"
        );
        let far = mesh
            .rest
            .iter()
            .map(|p| (*p - 40.0).length())
            .fold(0.0, f64::max);
        assert!(far > 28.0 && far <= 31.0, "out to the edge: {far}");
    }

    #[test]
    fn traced_outlines_split_the_mesh_and_round_trip() {
        // Two 20 × 20 blobs 40 px apart in an 80 × 20 layer, cells of 2 px.
        let (cols, rows) = (40, 10);
        let alpha: Vec<f32> = (0..cols * rows)
            .map(|i| {
                if i % cols < 10 || i % cols >= 30 {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let mask = Mask::from_alpha(DVec2::ZERO, 2.0, cols, rows, &alpha);
        assert_eq!(Mask::from_value(&mask.to_value()), Some(mask.clone()));
        let mesh = mesh_of(
            Some(&mask.to_value()),
            [DVec2::ZERO, DVec2::new(80.0, 20.0)],
            0.0,
            10.0,
        );
        assert!(
            mesh.rest.iter().all(|p| p.x <= 24.0 || p.x >= 56.0),
            "no vertices in the gap"
        );
        // Expansion grows it: the gap narrows.
        let grown = mesh_of(
            Some(&mask.to_value()),
            [DVec2::ZERO, DVec2::new(80.0, 20.0)],
            9.0,
            10.0,
        );
        assert!(grown.rest.iter().any(|p| p.x > 21.0 && p.x < 30.0));
    }

    /// A line thinner than the mesh's triangles: all of it is on the mesh.
    #[test]
    fn thin_shapes_are_covered() {
        let (columns, rows) = (200usize, 100usize);
        let line: Vec<bool> = (0..columns * rows)
            .map(|i| (i % columns).abs_diff(2 * (i / columns)) < 2)
            .collect();
        let mask = Mask {
            origin: DVec2::ZERO,
            step: 1.0,
            cols: columns,
            rows,
            on: line.clone(),
        };
        for density in [0.1, 1.0, 4.0] {
            let mesh = traced(density, &mask);
            let order: Vec<u32> = (0..mesh.tris.len() as u32).collect();
            let missed = (0..line.len()).filter(|i| line[*i]).filter(|i| {
                let p = DVec2::new((i % columns) as f64, (i / columns) as f64) + 0.5;
                point_at(&mesh, &mesh.rest, &order, p).is_none()
            });
            let missed = missed.count();
            assert!(
                missed == 0,
                "density {density}: {missed} pixels off the mesh"
            );
        }
    }

    /// Outlines as AE keeps them, two triangles in a 100 × 60 layer: the mesh
    /// is made over them, in two parts.
    #[test]
    fn outlines_from_ae_shape_the_mesh() {
        let mut data = 2u32.to_be_bytes().to_vec();
        for left in [0.0f32, 60.0] {
            data.extend([2, 0]);
            data.extend([0; 16]);
            data.extend(9u32.to_be_bytes());
            let corners = [[left, 0.0], [left + 30.0, 0.0], [left, 60.0]];
            for p in corners.iter().flat_map(|p| [p, p, p]).flatten() {
                data.extend(p.to_be_bytes());
            }
        }
        let bounds = [DVec2::ZERO, DVec2::new(100.0, 60.0)];
        let mesh = mesh_of(Some(&Value::Bytes(data)), bounds, 0.0, 10.0);
        let in_one = |p: &DVec2, left: f64| {
            p.x > left - 2.0 && p.x < left + 32.0 && (p.x - left) / 30.0 + p.y / 60.0 < 1.1
        };
        assert!(mesh.rest.len() > 100, "{}", mesh.rest.len());
        assert!(
            mesh.rest.iter().all(|p| in_one(p, 0.0) || in_one(p, 60.0)),
            "off the outlines"
        );
        assert!(mesh.tris.iter().all(|t| {
            let first = mesh.rest[t[0] as usize].x < 45.0;
            t.iter().all(|v| (mesh.rest[*v as usize].x < 45.0) == first)
        }));
    }
}

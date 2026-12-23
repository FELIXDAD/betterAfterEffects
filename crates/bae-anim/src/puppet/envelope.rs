//! Solving over a mesh: matrices whose entries lie near the diagonal, because
//! what depends on each other lies close together on the mesh.

use glam::DVec2;

use super::Mesh;

/// The mesh's vertices along its long side, and each one's place there: in
/// this order little has to be kept and solved.
pub(super) fn along(mesh: &Mesh) -> (Vec<usize>, Vec<usize>) {
    let (lo, hi) = mesh
        .rest
        .iter()
        .fold((DVec2::INFINITY, DVec2::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(*p), hi.max(*p))
        });
    let wide = hi.x - lo.x >= hi.y - lo.y;
    let mut order: Vec<usize> = (0..mesh.rest.len()).collect();
    let key = |v: usize| if wide { mesh.rest[v].x } else { mesh.rest[v].y };
    order.sort_by(|a, b| key(*a).total_cmp(&key(*b)));
    let mut row = vec![0; order.len()];
    for (i, v) in order.iter().enumerate() {
        row[*v] = i;
    }
    (order, row)
}

/// The lower half of a symmetric matrix, each row kept from its first entry
/// on (what lies before stays zero when it is taken apart, too).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Envelope {
    first: Vec<usize>,
    start: Vec<usize>,
    values: Vec<f64>,
}

impl Envelope {
    pub fn new(first: Vec<usize>) -> Self {
        let mut start = vec![0];
        for (i, f) in first.iter().enumerate() {
            start.push(start[i] + i + 1 - f);
        }
        Self {
            values: vec![0.0; start[first.len()]],
            first,
            start,
        }
    }

    pub fn len(&self) -> usize {
        self.first.len()
    }

    pub fn at(&mut self, row: usize, column: usize) -> &mut f64 {
        &mut self.values[self.start[row] + column - self.first[row]]
    }

    fn row(&self, i: usize) -> &[f64] {
        &self.values[self.start[i]..self.start[i + 1]]
    }

    pub fn diagonal(&self, i: usize) -> f64 {
        self.values[self.start[i + 1] - 1]
    }

    pub fn times(&self, x: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; x.len()];
        for i in 0..x.len() {
            for (v, j) in self.row(i).iter().zip(self.first[i]..) {
                out[i] += v * x[j];
                if j != i {
                    out[j] += v * x[i];
                }
            }
        }
        out
    }

    /// The field `x` with the least `xT A x` where nothing is `held`.
    pub fn solve_with(&self, held: &[Option<f64>]) -> Vec<f64> {
        let taken: Vec<bool> = held.iter().map(Option::is_some).collect();
        let known: Vec<f64> = held.iter().map(|h| h.unwrap_or(0.0)).collect();
        let mut b: Vec<f64> = self.times(&known).iter().map(|v| -v).collect();
        for (b, h) in b.iter_mut().zip(held) {
            *b = h.unwrap_or(*b);
        }
        self.apart(&taken).solve(&mut b);
        b
    }

    /// The matrix taken apart (Cholesky), for solving where nothing is
    /// `held`; what is stays as given.
    pub fn apart(&self, held: &[bool]) -> Apart {
        let mut l = self.clone();
        for i in 0..self.len() {
            for j in self.first[i]..=i {
                if held[i] || held[j] {
                    *l.at(i, j) = if i == j { 1.0 } else { 0.0 };
                }
                let from = l.first[i].max(l.first[j]);
                let (a, c) = (
                    &l.row(i)[from - l.first[i]..j - l.first[i]],
                    &l.row(j)[from - l.first[j]..j - l.first[j]],
                );
                let done: f64 = a.iter().zip(c).map(|(a, c)| a * c).sum();
                let value = l.row(i)[j - l.first[i]] - done;
                *l.at(i, j) = if i == j {
                    value.max(1e-14 * self.diagonal(i)).sqrt()
                } else {
                    value / l.diagonal(j)
                };
            }
        }
        Apart(l)
    }
}

/// See [`Envelope::apart`].
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Apart(Envelope);

impl Apart {
    /// Solves for the right side `b`, in place.
    pub fn solve(&self, b: &mut [f64]) {
        let l = &self.0;
        for i in 0..b.len() {
            let row = l.row(i).iter().zip(l.first[i]..i);
            let done: f64 = row.map(|(v, j)| v * b[j]).sum();
            b[i] = (b[i] - done) / l.diagonal(i);
        }
        for i in (0..b.len()).rev() {
            b[i] /= l.diagonal(i);
            let x = b[i];
            for (v, j) in l.row(i).iter().zip(l.first[i]..i) {
                b[j] -= v * x;
            }
        }
    }
}

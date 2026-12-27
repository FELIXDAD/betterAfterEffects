//! Filled outlines cut into triangles. The contours may cross, overlap, touch and run back over
//! themselves (variable fonts, handwriting, many Chinese fonts): the fill rule decides what is
//! inside, as where they are drawn flat. Everything is decided on whole numbers (a grid finer
//! than a thousandth of a pixel), so nothing depends on how a number was rounded, and what comes
//! out is checked: the triangles' area is the area inside the contours, or it is filled in rows.

/// A corner of a polygon.
pub type P = [f64; 2];

/// Which winding numbers are inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    NonZero,
    Positive,
}

impl Rule {
    fn inside(self, winding: i32) -> bool {
        match self {
            Rule::NonZero => winding != 0,
            Rule::Positive => winding > 0,
        }
    }
}

/// What a set of contours fills.
#[derive(Clone, Debug, Default)]
pub struct Area {
    pub points: Vec<P>,
    /// Of `points`, all of positive area (y down: clockwise as seen).
    pub triangles: Vec<[u32; 3]>,
    /// Its edge, without what overlapped: of positive area around it, of negative around holes.
    pub contours: Vec<Vec<u32>>,
    /// The triangles' area was not the contours', and it was filled in rows instead.
    pub in_rows: bool,
}

/// What closed `contours` fill by `rule`.
pub fn fill(contours: &[impl AsRef<[P]>], rule: Rule) -> Area {
    let mut out = Area::default();
    let mut work = Work::default();
    for group in groups(contours) {
        let of = || group.iter().map(|&i| contours[i].as_ref());
        if !work.fill(of(), &Grid::of(of()), rule, &mut out) {
            in_rows(of(), rule, &mut out);
        }
    }
    out
}

/// `around` and `holes` as one outline, which leads to each hole and back. The ways enclose
/// nothing, whatever they cross: [`triangulate`] fills the same.
pub fn bridge(around: &[P], holes: &[Vec<P>]) -> Vec<P> {
    let mut out = around.to_vec();
    for hole in holes {
        out.extend(hole.iter().chain(hole.first()).chain(around.last()));
    }
    out
}

/// The area inside `contour`, negative when it runs counter-clockwise as seen (y down).
pub fn signed_area(contour: &[P]) -> f64 {
    let next = contour.iter().cycle().skip(1);
    let twice = (contour.iter().zip(next)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]);
    twice.sum::<f64>() / 2.0
}

/// The triangles of a polygon, as corners of it.
pub fn triangulate(polygon: &[P]) -> Vec<[usize; 3]> {
    let mut work = Work::default();
    let grid = Grid::of([polygon].into_iter());
    if polygon.len() < 3
        || !work.fill(
            [polygon].into_iter(),
            &grid,
            Rule::NonZero,
            &mut Area::default(),
        )
    {
        return Vec::new();
    }
    let mut corners: Vec<(G, usize)> = polygon.iter().map(|&p| grid.on(p)).zip(0..).collect();
    corners.sort_unstable();
    let corner = |i: u32| {
        let at = work.points[i as usize];
        let n = corners.partition_point(|c| c.0 < at);
        (corners.get(n).filter(|c| c.0 == at)).map(|c| c.1)
    };
    (work.triangles.iter())
        .filter_map(|&[a, b, c]| Some([corner(a)?, corner(b)?, corner(c)?]))
        .collect()
}

/// Contours whose boxes meet, together: what does not is filled by itself.
pub fn groups(contours: &[impl AsRef<[P]>]) -> Vec<Vec<usize>> {
    let bounds = |c: &[P]| {
        c.iter()
            .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
                [
                    b[0].min(p[0]),
                    b[1].min(p[1]),
                    b[2].max(p[0]),
                    b[3].max(p[1]),
                ]
            })
    };
    let boxes: Vec<[f64; 4]> = contours.iter().map(|c| bounds(c.as_ref())).collect();
    let mut order: Vec<usize> = (0..contours.len())
        .filter(|&i| {
            let c = contours[i].as_ref();
            c.len() > 2 && c.iter().flatten().all(|v| v.is_finite())
        })
        .collect();
    order.sort_by(|&a, &b| boxes[a][0].total_cmp(&boxes[b][0]));
    let mut of: Vec<usize> = (0..contours.len()).collect();
    fn root(of: &mut [usize], mut i: usize) -> usize {
        while of[i] != i {
            of[i] = of[of[i]];
            i = of[i];
        }
        i
    }
    let mut open: Vec<usize> = Vec::new();
    for &i in &order {
        open.retain(|&j| boxes[j][2] >= boxes[i][0]);
        for &j in &open {
            if boxes[j][1] <= boxes[i][3] && boxes[j][3] >= boxes[i][1] {
                let (a, b) = (root(&mut of, i), root(&mut of, j));
                of[a] = b;
            }
        }
        open.push(i);
    }
    let mut at = vec![usize::MAX; contours.len()];
    let mut out: Vec<Vec<usize>> = Vec::new();
    for &i in &order {
        let r = root(&mut of, i);
        if at[r] == usize::MAX {
            at[r] = out.len();
            out.push(Vec::new());
        }
        out[at[r]].push(i);
    }
    out
}

/// A point of the grid, down and across: in the order in which the sweep meets them.
type G = [i64; 2];

/// Twice the area of o, a, b (positive: clockwise as seen).
fn cross(o: G, a: G, b: G) -> i64 {
    (a[1] - o[1]) * (b[0] - o[0]) - (a[0] - o[0]) * (b[1] - o[1])
}

struct Grid {
    from: P,
    /// Steps in a pixel, a power of two: whole pixels stay what they are.
    steps: f64,
}

impl Grid {
    /// At most 2^26 steps across: twice an area is a whole number of 64 bits.
    fn of<'a>(contours: impl Iterator<Item = &'a [P]>) -> Self {
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in contours.flatten() {
            for i in 0..2 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let from = low.map(f64::floor);
        let most = (high[0] - from[0]).max(high[1] - from[1]).max(1.0);
        let steps = (26.0 - most.log2().ceil() - 1.0).clamp(-900.0, 16.0).exp2();
        Self { from, steps }
    }

    fn on(&self, p: P) -> G {
        let at = |i: usize| ((p[i] - self.from[i]) * self.steps).round() as i64;
        [at(1), at(0)]
    }

    fn off(&self, g: G) -> P {
        let at = |i: usize| self.from[i] + g[1 - i] as f64 / self.steps;
        [at(0), at(1)]
    }
}

/// An edge from its upper end to its lower one, and how often it is run down (up: negative).
type Edge = (G, G, i32);

fn edge(a: G, b: G, times: i32) -> Edge {
    if a < b { (a, b, times) } else { (b, a, -times) }
}

/// An edge the sweep is passing, and what lies to its right up to the next one.
#[derive(Clone, Copy)]
struct Open {
    top: u32,
    bottom: u32,
    winding: i32,
    /// The pieces being filled there: one, or two below a corner in which two met.
    pieces: [u32; 2],
}

const NONE: u32 = u32::MAX;

/// A piece of the area that every row meets once: what of it has no triangles yet, all but the
/// first on the same side.
#[derive(Default)]
struct Piece {
    left: bool,
    chain: Vec<u32>,
}

#[derive(Default)]
struct Work {
    edges: Vec<Edge>,
    points: Vec<G>,
    /// By points, in order.
    sides: Vec<(u32, u32, i32)>,
    open: Vec<Open>,
    pieces: Vec<Piece>,
    free: Vec<u32>,
    triangles: Vec<[u32; 3]>,
    /// The edge of the area, in its direction.
    around: Vec<(u32, u32)>,
    /// Twice the triangles' area.
    area: i64,
}

impl Work {
    fn fill<'a>(
        &mut self,
        contours: impl Iterator<Item = &'a [P]>,
        grid: &Grid,
        rule: Rule,
        out: &mut Area,
    ) -> bool {
        self.edges.clear();
        for c in contours {
            let mut last = grid.on(c[c.len() - 1]);
            for &p in c {
                let p = grid.on(p);
                if p != last {
                    self.edges.push(edge(last, p, 1));
                }
                last = p;
            }
        }
        if !self.cut() {
            return false;
        }
        // Edges inside the area are left out, then it is swept again.
        if !self.sweep(rule) && !self.sweep(rule) {
            return false;
        }
        let base = out.points.len() as u32;
        let twice: i64 = (self.around.iter())
            .map(|&(a, b)| {
                let (a, b) = (self.points[a as usize], self.points[b as usize]);
                a[1] * b[0] - b[1] * a[0]
            })
            .sum();
        if twice != self.area {
            return false;
        }
        out.points.extend(self.points.iter().map(|&g| grid.off(g)));
        out.triangles
            .extend(self.triangles.iter().map(|t| t.map(|i| base + i)));
        self.contours(base, &mut out.contours);
        true
    }

    /// Cuts the edges where they meet, until they meet at their ends only.
    fn cut(&mut self) -> bool {
        let edges = &mut self.edges;
        let mut cuts: Vec<(usize, G)> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        for _ in 0..24 {
            edges.sort_unstable();
            edges.dedup_by(|next, kept| {
                let same = next.0 == kept.0 && next.1 == kept.1;
                if same {
                    kept.2 += next.2;
                }
                same
            });
            edges.retain(|e| e.2 != 0);
            cuts.clear();
            open.clear();
            for i in 0..edges.len() {
                let e = edges[i];
                let (left, right) = (e.0[1].min(e.1[1]), e.0[1].max(e.1[1]));
                open.retain(|&j| edges[j].1[0] >= e.0[0]);
                for &j in &open {
                    let f = edges[j];
                    if f.0[1].min(f.1[1]) <= right && f.0[1].max(f.1[1]) >= left {
                        meet(i, e, j, f, &mut cuts);
                    }
                }
                open.push(i);
            }
            if cuts.is_empty() {
                return true;
            }
            cuts.sort_unstable_by_key(|&(i, p)| {
                let (a, b, _) = edges[i];
                (
                    i,
                    (0..2).map(|k| (p[k] - a[k]) * (b[k] - a[k])).sum::<i64>(),
                )
            });
            for part in cuts.chunk_by(|a, b| a.0 == b.0) {
                let (mut from, to, times) = edges[part[0].0];
                for &(_, p) in part.iter().filter(|c| c.1 != to) {
                    if p != from {
                        edges.push(edge(from, p, times));
                    }
                    from = p;
                }
                edges[part[0].0] = edge(from, to, times);
            }
        }
        false
    }

    /// Goes down the edges and fills between them. `false` when there were edges with the same
    /// on both sides: they are gone now.
    fn sweep(&mut self, rule: Rule) -> bool {
        self.points.clear();
        self.points
            .extend(self.edges.iter().flat_map(|e| [e.0, e.1]));
        self.points.sort_unstable();
        self.points.dedup();
        let points = &self.points;
        let number = |g: &G| points.binary_search(g).expect("an edge's end") as u32;
        self.sides.clear();
        self.sides
            .extend(self.edges.iter().map(|e| (number(&e.0), number(&e.1), e.2)));
        self.open.clear();
        self.pieces.clear();
        self.free.clear();
        self.triangles.clear();
        self.around.clear();
        self.area = 0;
        let mut kept: Vec<usize> = Vec::new();
        let mut next = 0;
        for v in 0..self.points.len() as u32 {
            let at = self.points[v as usize];
            // The edges that end here, and those that start here from left to right.
            let place = |i: u32| self.points[i as usize];
            let low = (self.open)
                .partition_point(|e| e.bottom != v && cross(place(e.top), place(e.bottom), at) < 0);
            let ends = self.open[low..]
                .iter()
                .take_while(|e| e.bottom == v)
                .count();
            let first = next;
            while next < self.sides.len() && self.sides[next].0 == v {
                next += 1;
            }
            let points = &self.points;
            self.sides[first..next].sort_unstable_by(|a, b| {
                cross(at, points[a.1 as usize], points[b.1 as usize]).cmp(&0)
            });
            let starts = next - first;
            let before = low.checked_sub(1);
            let winding = before.map_or(0, |i| self.open[i].winding);
            let mut beside = [[NONE; 2]; 2];
            if ends == 0 {
                if let Some(i) = before
                    && rule.inside(winding)
                {
                    beside = self.part(self.open[i].pieces, v);
                }
            } else {
                if let Some(i) = before {
                    let [a, b] = self.open[i].pieces;
                    self.corner(a, v, false);
                    self.end(b, v);
                    beside[0] = [a, NONE];
                }
                for i in low..low + ends - 1 {
                    let [a, b] = self.open[i].pieces;
                    self.end(a, v);
                    self.end(b, v);
                }
                let [a, b] = self.open[low + ends - 1].pieces;
                let last = if b == NONE { a } else { b };
                if b != NONE {
                    self.end(a, v);
                }
                self.corner(last, v, true);
                beside[1] = [last, NONE];
            }
            if starts == 0 {
                // Two pieces become one: each goes on until the next corner between them.
                self.open.drain(low..low + ends);
                if let Some(i) = before {
                    self.open[i].pieces = [beside[0][0], beside[1][0]];
                }
                continue;
            }
            if let Some(i) = before {
                self.open[i].pieces = beside[0];
            }
            let mut w = winding;
            let mut new: Vec<Open> = Vec::with_capacity(starts);
            for k in first..next {
                let (top, bottom, times) = self.sides[k];
                let (was, is) = (rule.inside(w), rule.inside(w - times));
                w -= times;
                if was != is {
                    kept.push(k);
                    self.around
                        .push(if is { (bottom, top) } else { (top, bottom) });
                }
                let pieces = if k + 1 == next {
                    beside[1]
                } else if is {
                    [self.begin(v), NONE]
                } else {
                    [NONE; 2]
                };
                new.push(Open {
                    top,
                    bottom,
                    winding: w,
                    pieces,
                });
            }
            self.open.splice(low..low + ends, new);
        }
        if kept.len() == self.sides.len() {
            return true;
        }
        self.edges.clear();
        let around = self.around.iter();
        self.edges.extend(
            around.map(|&(a, b)| edge(self.points[a as usize], self.points[b as usize], 1)),
        );
        false
    }

    fn begin(&mut self, v: u32) -> u32 {
        let n = self.free.pop().unwrap_or_else(|| {
            self.pieces.push(Piece::default());
            self.pieces.len() as u32 - 1
        });
        let piece = &mut self.pieces[n as usize];
        piece.left = true;
        piece.chain.clear();
        piece.chain.push(v);
        n
    }

    /// A corner inside a piece parts it, from the last corner down to this one.
    fn part(&mut self, [a, b]: [u32; 2], v: u32) -> [[u32; 2]; 2] {
        if b != NONE {
            self.corner(a, v, false);
            self.corner(b, v, true);
            return [[a, NONE], [b, NONE]];
        }
        let piece = &self.pieces[a as usize];
        let (left, last) = (piece.left, piece.chain[piece.chain.len() - 1]);
        let new = self.begin(last);
        self.corner(new, v, !left);
        self.corner(a, v, left);
        if left {
            [[new, NONE], [a, NONE]]
        } else {
            [[a, NONE], [new, NONE]]
        }
    }

    /// The next corner of a piece, on its left or right.
    fn corner(&mut self, n: u32, v: u32, left: bool) {
        if n == NONE {
            return;
        }
        let Piece { left: side, chain } = &mut self.pieces[n as usize];
        let (points, all) = (&self.points, &mut self.triangles);
        let twice =
            |a: u32, b: u32| cross(points[a as usize], points[b as usize], points[v as usize]);
        let last = chain[chain.len() - 1];
        if chain.len() > 1 && *side != left {
            for pair in chain.windows(2) {
                self.area += triangle(all, pair[0], pair[1], v, twice(pair[0], pair[1]));
            }
            chain.clear();
            chain.push(last);
        } else {
            while let [.., a, b] = chain[..]
                && (twice(a, b) < 0) == left
                && twice(a, b) != 0
            {
                self.area += triangle(all, a, b, v, twice(a, b));
                chain.pop();
            }
        }
        *side = left;
        chain.push(v);
    }

    /// The last corner of a piece.
    fn end(&mut self, n: u32, v: u32) {
        if n == NONE {
            return;
        }
        let other = !self.pieces[n as usize].left;
        self.corner(n, v, other);
        self.free.push(n);
    }

    /// The area's edge as contours that touch at corners at most.
    fn contours(&mut self, base: u32, out: &mut Vec<Vec<u32>>) {
        self.around.sort_unstable();
        let mut used = vec![false; self.around.len()];
        for i in 0..self.around.len() {
            let mut contour = Vec::new();
            let mut at = i;
            while !used[at] {
                used[at] = true;
                let (from, to) = self.around[at];
                contour.push(base + from);
                let low = self.around.partition_point(|e| e.0 < to);
                let leave = self.around[low..].iter().take_while(|e| e.0 == to).count();
                at = low;
                if leave > 1 {
                    // The one that bounds the same part of the area.
                    let (o, back) = (self.points[to as usize], self.points[from as usize]);
                    let turn = |k: usize| {
                        let p = self.points[self.around[k].1 as usize];
                        let angle = |g: G| ((g[0] - o[0]) as f64).atan2((g[1] - o[1]) as f64);
                        (angle(back) - angle(p)).rem_euclid(std::f64::consts::TAU)
                    };
                    let free = (low..low + leave).filter(|&k| !used[k]);
                    let Some(best) = free.min_by(|&a, &b| turn(a).total_cmp(&turn(b))) else {
                        break;
                    };
                    at = best;
                }
            }
            if contour.len() > 2 {
                out.push(contour);
            }
        }
    }
}

/// Adds a triangle of twice the area `twice`, its corners in the right order.
fn triangle(all: &mut Vec<[u32; 3]>, a: u32, b: u32, c: u32, twice: i64) -> i64 {
    if twice > 0 {
        all.push([a, b, c]);
    } else if twice < 0 {
        all.push([a, c, b]);
    }
    twice.abs()
}

/// Where two edges meet other than at their ends, both are to be cut.
fn meet(i: usize, e: Edge, j: usize, f: Edge, cuts: &mut Vec<(usize, G)>) {
    let (c, d) = (cross(e.0, e.1, f.0), cross(e.0, e.1, f.1));
    if c != 0 && d != 0 && (c > 0) == (d > 0) {
        return;
    }
    let (a, b) = (cross(f.0, f.1, e.0), cross(f.0, f.1, e.1));
    if a != 0 && b != 0 && (a > 0) == (b > 0) {
        return;
    }
    for (side, p) in [(c, f.0), (d, f.1)] {
        if side == 0 && e.0 < p && p < e.1 {
            cuts.push((i, p));
        }
    }
    for (side, p) in [(a, e.0), (b, e.1)] {
        if side == 0 && f.0 < p && p < f.1 {
            cuts.push((j, p));
        }
    }
    if a != 0 && b != 0 && c != 0 && d != 0 {
        let t = a as f64 / (a as f64 - b as f64);
        let p = [0, 1].map(|k| e.0[k] + ((e.1[k] - e.0[k]) as f64 * t).round() as i64);
        for (n, g) in [(i, e), (j, f)] {
            if p != g.0 && p != g.1 {
                cuts.push((n, p));
            }
        }
    }
}

/// The area in rows of half a pixel at most, each filled by the rule by itself: never a hole,
/// whatever the contours are.
fn in_rows<'a>(contours: impl Iterator<Item = &'a [P]>, rule: Rule, out: &mut Area) {
    let mut edges: Vec<(P, P, i32)> = Vec::new();
    for c in contours {
        let n = out.points.len() as u32;
        out.points.extend(c);
        out.contours.push((n..n + c.len() as u32).collect());
        for (i, &b) in c.iter().enumerate() {
            let a = c[(i + c.len() - 1) % c.len()];
            match a[1].total_cmp(&b[1]) {
                std::cmp::Ordering::Less => edges.push((a, b, 1)),
                std::cmp::Ordering::Greater => edges.push((b, a, -1)),
                _ => {}
            }
        }
    }
    let mut rows: Vec<f64> = edges.iter().flat_map(|e| [e.0[1], e.1[1]]).collect();
    rows.sort_by(f64::total_cmp);
    rows.dedup();
    let between: Vec<f64> = (rows.windows(2))
        .flat_map(|w| {
            let n = ((w[1] - w[0]) * 2.0).ceil().clamp(1.0, 1e5);
            (0..n as u32).map(move |k| w[0] + (w[1] - w[0]) * f64::from(k) / n)
        })
        .chain(rows.last().copied())
        .collect();
    out.in_rows = true;
    for w in between.windows(2) {
        let (y0, y1) = (w[0], w[1]);
        let x = |e: &(P, P, i32), y: f64| {
            e.0[0] + (e.1[0] - e.0[0]) * ((y - e.0[1]) / (e.1[1] - e.0[1])).clamp(0.0, 1.0)
        };
        let mut here: Vec<&(P, P, i32)> = (edges.iter())
            .filter(|e| e.0[1] <= y0 && e.1[1] >= y1)
            .collect();
        let middle = (y0 + y1) / 2.0;
        here.sort_by(|a, b| x(a, middle).total_cmp(&x(b, middle)));
        let mut winding = 0;
        let mut from = None;
        for e in here {
            let was = rule.inside(winding);
            winding -= e.2;
            match (was, rule.inside(winding)) {
                (false, true) => from = Some(e),
                (true, false) => {
                    let Some(l) = from.take() else { continue };
                    let n = out.points.len() as u32;
                    out.points.extend([
                        [x(l, y0), y0],
                        [x(e, y0).max(x(l, y0)), y0],
                        [x(e, y1).max(x(l, y1)), y1],
                        [x(l, y1), y1],
                    ]);
                    out.triangles.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disc of `n` corners, clockwise as seen or not.
    fn disc([x, y]: P, r: f64, n: usize, clockwise: bool) -> Vec<P> {
        let turn = std::f64::consts::TAU / n as f64 * if clockwise { 1. } else { -1. };
        (0..n)
            .map(|i| turn * i as f64)
            .map(|a| [x + r * a.cos(), y + r * a.sin()])
            .collect()
    }

    fn rect(x: f64, y: f64, w: f64, h: f64, clockwise: bool) -> Vec<P> {
        let mut c = vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        if !clockwise {
            c.reverse();
        }
        c
    }

    fn sizes(a: &Area) -> [f64; 2] {
        let at = |i: &u32| a.points[*i as usize];
        let of = |c: &[u32]| signed_area(&c.iter().map(at).collect::<Vec<_>>());
        [
            a.triangles.iter().map(|t| of(t)).sum(),
            a.contours.iter().map(|c| of(c)).sum(),
        ]
    }

    /// 置: boxes in a frame. Every hole's way to the outside used to start at the same corner,
    /// the face came out as a fan across the holes.
    #[test]
    fn holes_side_by_side_stay_open() {
        let mut c = vec![
            rect(0., 0., 100., 30., true),
            rect(10., 40., 80., 100., true),
        ];
        c.extend([8., 40., 72.].map(|x| rect(x, 8., 20., 14., false)));
        c.extend([50., 68., 86., 104., 122.].map(|y| rect(20., y, 60., 9., false)));
        let a = fill(&c, Rule::NonZero);
        assert_eq!(sizes(&a), [100. * 30. - 3. * 280. + 8000. - 5. * 540.; 2]);
        assert_eq!((a.contours.len(), a.in_rows), (10, false));
        // The same as one outline that leads to its holes and back.
        let around = bridge(&c[1], &c[5..]);
        let t = triangulate(&around);
        let twice = |t: &[usize; 3]| signed_area(&t.map(|i| around[i]));
        assert_eq!(t.iter().map(twice).sum::<f64>(), 8000. - 5. * 540.);
    }

    /// Strokes drawn over each other, as in variable fonts: 口 of four strokes, 十, and a stroke
    /// that begins inside another.
    #[test]
    fn strokes_over_each_other_are_one() {
        let frame = [
            rect(0., 0., 60., 10., true),
            rect(0., 50., 60., 10., true),
            rect(0., 0., 10., 60., true),
            rect(50., 0., 10., 60., true),
        ];
        let a = fill(&frame, Rule::NonZero);
        assert_eq!(sizes(&a), [3600. - 1600.; 2]);
        assert_eq!(a.contours.len(), 2);
        let cross = [rect(25., 0., 10., 60., true), rect(0., 25., 60., 10., true)];
        let a = fill(&cross, Rule::NonZero);
        assert_eq!((sizes(&a), a.contours.len()), ([1100.; 2], 1));
        // The other way round it is a hole that takes away, by one rule, and not by the other.
        let away = [cross[0].clone(), rect(0., 25., 60., 10., false)];
        assert_eq!(sizes(&fill(&away, Rule::Positive)), [500.; 2]);
    }

    /// Tangles of any kind: what the winding number says at a point is what the triangles
    /// cover, once.
    #[test]
    fn any_tangle_is_filled_by_the_rule() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut any = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1_u64 << 53) as f64
        };
        for round in 0..600 {
            let contours: Vec<Vec<P>> = (0..1 + round % 4)
                .map(|_| match round % 3 {
                    0 => (0..12).map(|_| [any() * 100., any() * 100.]).collect(),
                    1 => (0..20)
                        .map(|_| [(any() * 8.).floor() * 12., (any() * 8.).floor() * 12.])
                        .collect(),
                    _ => disc([any() * 100., any() * 100.], any() * 60., 24, any() > 0.3),
                })
                .collect();
            for rule in [Rule::NonZero, Rule::Positive] {
                let a = fill(&contours, rule);
                let [triangles, around] = sizes(&a);
                assert!(a.in_rows || (triangles - around).abs() < 1e-6);
                let mut rows = Area::default();
                in_rows(contours.iter().map(Vec::as_slice), rule, &mut rows);
                for _ in 0..12 {
                    let p = [any() * 100., any() * 100.];
                    let (winding, far) = winding(&contours, p);
                    if far < 0.05 {
                        continue;
                    }
                    let inside = usize::from(rule.inside(winding));
                    assert_eq!(covered(&a, p), inside, "{contours:?} {rule:?} at {p:?}");
                    if far > 1. {
                        assert_eq!(covered(&rows, p), inside, "in rows, at {p:?}");
                    }
                }
            }
        }
    }

    /// How often the contours go around `p`, and how far it is from them.
    fn winding(contours: &[Vec<P>], p: P) -> (i32, f64) {
        let (mut n, mut far) = (0, f64::MAX);
        for c in contours {
            for (a, b) in c.iter().zip(c.iter().cycle().skip(1)) {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let along = (p[0] - a[0]) * dx + (p[1] - a[1]) * dy;
                let t = (along / (dx * dx + dy * dy).max(1e-12)).clamp(0., 1.);
                far = far.min((a[0] + dx * t - p[0]).hypot(a[1] + dy * t - p[1]));
                if (a[1] > p[1]) != (b[1] > p[1]) && p[0] > a[0] + (p[1] - a[1]) / dy * dx {
                    n += if dy > 0. { -1 } else { 1 };
                }
            }
        }
        (n, far)
    }

    fn covered(a: &Area, p: P) -> usize {
        let holds = |t: &&[u32; 3]| {
            let [a, b, c] = t.map(|i| a.points[i as usize]);
            [(a, b), (b, c), (c, a)]
                .iter()
                .all(|&(a, b)| signed_area(&[a, b, p]) >= 0.)
        };
        a.triangles.iter().filter(holds).count()
    }
}

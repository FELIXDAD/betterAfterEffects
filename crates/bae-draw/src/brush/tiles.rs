//! Pattern brushes: tiles along a path, others at its corners and ends. As measured in what
//! Illustrator wrote into files: between two corners there are as many tiles as come nearest to
//! their own length, without counting those at the ends; then all of them, those at the ends too,
//! are made shorter or longer until they fill it. Their height is always their own. The tile of a
//! corner lies on it in its own size and takes half of that from both sides.

use bae_model::{PrimPath, PrimView, Value};
use bae_vector::kurbo::{Affine, BezPath, PathSeg, Shape as _, Vec2};
use bae_vector::scene::DrawItem;

use super::{Leg, Line, Piece, Tint, add, colored, contours, tint_of};

/// Turns by less than this (radians) are none.
const CORNER: f64 = 0.26;
/// More tiles than this are not laid between two corners.
const MOST: f64 = 10_000.0;

#[derive(Clone, Debug, PartialEq)]
struct Tile {
    /// Along the tile from 0 to 1; below its middle in points, at a stroke width of 1.
    pieces: Vec<Piece>,
    /// At a stroke width of 1.
    long: f64,
    high: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tiles {
    side: Option<Tile>,
    /// Where a path turns to its right, and to its left.
    right: Option<Tile>,
    left: Option<Tile>,
    end: Option<Tile>,
    start: Option<Tile>,
    tint: Tint,
    key: [f32; 3],
}

/// Where a contour turns.
#[derive(Clone, Copy)]
struct Corner {
    /// Before this piece of it.
    piece: usize,
    /// The way there and the way on, one long.
    from: Vec2,
    to: Vec2,
}

impl Tiles {
    /// `items`: draws some of `artwork`. `None`: there is no tile that nothing is wrong with.
    pub(super) fn read(
        view: &PrimView<'_>,
        artwork: &[PrimPath],
        items: &impl Fn(&[PrimPath]) -> Vec<DrawItem>,
    ) -> Option<Self> {
        let scale = view.value("scale").and_then(Value::as_f64).unwrap_or(100.0) / 100.0;
        let tile = |which: &str| {
            let is = |path: &&PrimPath| {
                let own = view.stage().prim(path);
                let own = own.and_then(|v| v.value("brush:tile")?.as_str().map(str::to_owned));
                own.as_deref() == Some(which)
            };
            let path = artwork.iter().find(is)?;
            let [w, h] = match view.stage().prim(path)?.value("brush:size") {
                Some(Value::Vec2(size)) if size.iter().all(|v| *v > 0.0) => *size,
                _ => return None,
            };
            let to = Affine::scale_non_uniform(1.0 / w, scale) * Affine::translate((0.0, -h / 2.0));
            let mut pieces = Vec::new();
            add(items(std::slice::from_ref(path)), to, 1.0, &mut pieces);
            Some(Tile {
                pieces,
                long: w * scale,
                high: h * scale,
            })
        };
        let (tint, key) = tint_of(view);
        let all = Tiles {
            side: tile("side"),
            right: tile("right_corner"),
            left: tile("left_corner"),
            end: tile("end"),
            start: tile("start"),
            tint,
            key,
        };
        all.all().next().is_some().then_some(all)
    }

    fn all(&self) -> impl Iterator<Item = &Tile> {
        let all = [&self.side, &self.right, &self.left, &self.end, &self.start];
        all.into_iter().flatten()
    }

    /// How long and high a page is that one of its tiles is shown on.
    pub fn page(&self) -> [f64; 2] {
        let tile = self.side.as_ref().or_else(|| self.all().next());
        tile.map_or([1.0; 2], |tile| [tile.long, tile.high])
    }

    /// How far beside a path of width 1 something of it can be.
    pub(super) fn reach(&self) -> f64 {
        let far = |tile: &Tile| {
            let below = tile.pieces.iter().map(|p| {
                let area = p.path.bounding_box();
                area.y0.abs().max(area.y1.abs())
            });
            // (One at a corner lies there in all directions.)
            below.fold(tile.high.hypot(tile.long) / 2.0, f64::max)
        };
        self.all().map(far).fold(0.0, f64::max)
    }

    /// The tile where it goes from one way to another.
    fn at(&self, corner: &Corner) -> Option<&Tile> {
        match corner.from.cross(corner.to) > 0.0 {
            true => self.right.as_ref(),
            false => self.left.as_ref(),
        }
    }

    /// Where the contour turns and there is a tile for that.
    fn corners(&self, legs: &[Leg], closed: bool) -> Vec<Corner> {
        let count = legs.len();
        let first = if closed { 0 } else { 1 };
        let one = |i: usize| {
            let before = &legs[(i + count - 1) % count];
            let (from, to) = (before.direction(1.0), legs[i].direction(0.0));
            let corner = Corner { piece: i, from, to };
            let turns = from.cross(to).atan2(from.dot(to)).abs() > CORNER;
            (turns && self.at(&corner).is_some()).then_some(corner)
        };
        (first..count).filter_map(one).collect()
    }

    /// What covers the stroke of `path`, the lowest first, each with its color.
    pub(super) fn along(
        &self,
        path: &BezPath,
        width: f64,
        color: [f32; 4],
    ) -> Vec<(BezPath, [f32; 4])> {
        let mut out: Vec<(BezPath, [f32; 4])> = Vec::new();
        let mut put = |piece: &Piece, mut path: BezPath| {
            // One way round: where two pieces lie on each other there is no hole.
            if path.area() < 0.0 {
                path = path.reverse_subpaths();
            }
            let color = colored((self.tint, self.key), piece.color, color);
            match out.last_mut() {
                Some((all, last)) if *last == color => all.extend(path),
                _ => out.push((path, color)),
            }
        };
        for (contour, closed) in contours(path) {
            let legs: Vec<Leg> = contour.iter().map(|s| Leg::new(*s, 0.0)).collect();
            let (contour, legs): (Vec<PathSeg>, Vec<Leg>) = contour
                .into_iter()
                .zip(legs)
                .filter(|(_, leg)| leg.long > 1e-9)
                .unzip();
            if legs.is_empty() {
                continue;
            }
            let corners = self.corners(&legs, closed);
            for run in runs(&corners, legs.len(), closed) {
                let of = |i: usize| contour[i % contour.len()];
                let segments: Vec<PathSeg> = (run.from..run.to).map(of).collect();
                self.run(&segments, &run, width, &mut put);
            }
            for corner in &corners {
                let Some(tile) = self.at(corner) else {
                    continue;
                };
                // Its left side is where the path comes in, another one where it goes out.
                let out_of = match corner.from.cross(corner.to) > 0.0 {
                    true => corner.to,
                    false => -corner.to,
                };
                let at = legs[corner.piece].curve.p0;
                let to = Affine::new([
                    corner.from.x * tile.long * width,
                    corner.from.y * tile.long * width,
                    out_of.x * width,
                    out_of.y * width,
                    at.x,
                    at.y,
                ]);
                let to = to * Affine::translate((-0.5, 0.0));
                let pieces = tile.pieces.iter();
                pieces.for_each(|piece| put(piece, to * piece.path.clone()));
            }
        }
        out
    }

    /// The tiles between two corners or ends.
    fn run(
        &self,
        segments: &[PathSeg],
        run: &Run<'_>,
        width: f64,
        put: &mut impl FnMut(&Piece, BezPath),
    ) {
        let high = self.side.as_ref().map_or(0.0, |side| side.high);
        let Some(line) = Line::new(segments, high / 2.0 * width) else {
            return;
        };
        let half = |corner: Option<&Corner>| {
            let tile = corner.and_then(|corner| self.at(corner));
            tile.map_or(0.0, |tile| tile.long / 2.0 * width)
        };
        let before = half(run.before);
        let room = line.long - before - half(run.after);
        if room <= 0.0 {
            return;
        }
        let start = self.start.as_ref().filter(|_| run.starts);
        let end = self.end.as_ref().filter(|_| run.ends);
        let side = self.side.as_ref();
        let count = side.map_or(0.0, |side| {
            (room / (side.long * width)).round().clamp(1.0, MOST)
        });
        let ends = [start, end].into_iter().flatten().map(|t| t.long);
        let own = side.map_or(0.0, |side| side.long) * count + ends.sum::<f64>();
        if own <= 0.0 {
            return;
        }
        // As much of its own length as each has.
        let part = room / own;
        let sides = side
            .into_iter()
            .flat_map(|s| (0..count as usize).map(move |_| s));
        let mut at = before;
        for tile in start.into_iter().chain(sides).chain(end) {
            let long = tile.long * part;
            let to = Affine::translate((at, 0.0)) * Affine::scale_non_uniform(long, width);
            for piece in &tile.pieces {
                put(piece, line.bent(&(to * piece.path.clone())));
            }
            at += long;
        }
    }
}

/// Pieces of a contour between two corners or ends.
struct Run<'c> {
    /// The first piece, and the one after the last: those of a closed one go on from its beginning.
    from: usize,
    to: usize,
    before: Option<&'c Corner>,
    after: Option<&'c Corner>,
    /// There is a tile of its own at the beginning, and at the end.
    starts: bool,
    ends: bool,
}

fn runs(corners: &[Corner], count: usize, closed: bool) -> Vec<Run<'_>> {
    let (Some(first), Some(last)) = (corners.first(), corners.last()) else {
        return vec![Run {
            from: 0,
            to: count,
            before: None,
            after: None,
            starts: !closed,
            ends: !closed,
        }];
    };
    let between = corners.windows(2).map(|two| Run {
        from: two[0].piece,
        to: two[1].piece,
        before: Some(&two[0]),
        after: Some(&two[1]),
        starts: false,
        ends: false,
    });
    let mut out: Vec<Run<'_>> = Vec::with_capacity(corners.len() + 1);
    if closed {
        out.extend(between);
        out.push(Run {
            from: last.piece,
            to: first.piece + count,
            before: Some(last),
            after: Some(first),
            starts: false,
            ends: false,
        });
        return out;
    }
    out.push(Run {
        from: 0,
        to: first.piece,
        before: None,
        after: Some(first),
        starts: true,
        ends: false,
    });
    out.extend(between);
    out.push(Run {
        from: last.piece,
        to: count,
        before: Some(last),
        after: None,
        starts: false,
        ends: true,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_vector::kurbo::{self, Rect};

    const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    /// A tile all of whose box is one color, `mark` of red, green and blue.
    fn tile(long: f64, high: f64, mark: f32) -> Option<Tile> {
        Some(Tile {
            pieces: vec![Piece {
                path: Rect::new(0.0, -high / 2.0, 1.0, high / 2.0).to_path(0.1),
                color: [mark, mark, mark, 1.0],
            }],
            long,
            high,
        })
    }

    fn boxes(tiles: &Tiles, path: &BezPath, width: f64) -> Vec<(f32, Rect)> {
        let all = tiles.along(path, width, BLACK).into_iter();
        let one = |(path, color): (BezPath, [f32; 4])| {
            let parts = contours(&path).into_iter();
            parts
                .map(|(segments, _)| {
                    let area = segments.iter().map(|s| s.bounding_box());
                    (color[0], area.reduce(|a, b| a.union(b)).unwrap())
                })
                .collect::<Vec<_>>()
        };
        all.flat_map(one).collect()
    }

    fn line(points: &[(f64, f64)], closed: bool) -> BezPath {
        let mut path = BezPath::new();
        path.move_to(points[0]);
        points[1..].iter().for_each(|p| path.line_to(*p));
        if closed {
            path.close_path();
        }
        path
    }

    /// The numbers of a line in one of Illustrator's own templates: 11 sides of 1.7925, an end of
    /// 8.8916, a start of 2.3853, on 20.5098 points.
    #[test]
    fn tiles_fill_a_line_as_in_illustrator() {
        let tiles = Tiles {
            side: tile(1.7925, 1.792, 0.1),
            right: None,
            left: None,
            end: tile(8.8916, 10.025, 0.2),
            start: tile(2.3853, 1.789, 0.3),
            tint: Tint::None,
            key: [0.0; 3],
        };
        let all = boxes(&tiles, &line(&[(0.0, 0.0), (20.5098, 0.0)], false), 1.0);
        let count = |mark: f32| all.iter().filter(|(m, _)| *m == mark).count();
        assert_eq!([count(0.1), count(0.2), count(0.3)], [11, 1, 1]);
        let side = all.iter().find(|(m, _)| *m == 0.1).unwrap().1;
        assert!((side.width() - 1.186).abs() < 1e-3, "{side:?}");
        assert!((side.height() - 1.792).abs() < 1e-6);
        let end = all.iter().find(|(m, _)| *m == 0.2).unwrap().1;
        assert!((end.x1 - 20.5098).abs() < 1e-6 && (end.width() - 5.883).abs() < 2e-3);
    }

    /// Another of these: corners of 3.6 at half the width, sides of 5.314.
    #[test]
    fn corners_have_a_tile_of_their_own() {
        let tiles = Tiles {
            side: tile(5.314, 3.601, 0.1),
            right: tile(3.6, 3.601, 0.4),
            left: tile(3.6, 3.601, 0.5),
            end: tile(8.892, 10.025, 0.2),
            start: tile(5.314, 3.601, 0.3),
            tint: Tint::None,
            key: [0.0; 3],
        };
        let points = [
            (0.0, 0.0),
            (10.495, 0.0),
            (10.495, 36.728),
            (20.989, 36.728),
        ];
        let all = boxes(&tiles, &line(&points, false), 0.5);
        let of = |mark: f32| all.iter().filter(move |(m, _)| *m == mark);
        // Down and then to the right: a turn to the right of the path, and one to its left.
        assert_eq!(
            [0.1, 0.2, 0.3, 0.4, 0.5].map(|m| of(m).count()),
            [21, 1, 1, 1, 1]
        );
        let corner = of(0.4).next().unwrap().1;
        assert!((corner.center().x - 10.495).abs() < 1e-6 && (corner.width() - 1.8).abs() < 1e-3);
        let first = of(0.3).next().unwrap().1;
        assert!((first.width() - 1.919).abs() < 1e-3, "{first:?}");
        // They are above all the others.
        assert!(all.iter().rev().take(2).all(|(m, _)| *m >= 0.4));
    }

    #[test]
    fn a_closed_path_has_no_ends() {
        let tiles = Tiles {
            side: tile(10.0, 4.0, 0.1),
            right: tile(4.0, 4.0, 0.4),
            left: tile(4.0, 4.0, 0.5),
            end: tile(6.0, 4.0, 0.2),
            start: tile(6.0, 4.0, 0.3),
            tint: Tint::None,
            key: [0.0; 3],
        };
        let square = [(0.0, 0.0), (44.0, 0.0), (44.0, 44.0), (0.0, 44.0)];
        let all = boxes(&tiles, &line(&square, true), 1.0);
        let count = |mark: f32| all.iter().filter(|(m, _)| *m == mark).count();
        assert_eq!([0.1, 0.2, 0.3, 0.4, 0.5].map(count), [16, 0, 0, 4, 0]);
        // Round without a corner: as many as come nearest.
        let circle = kurbo::Circle::new((0.0, 0.0), 16.0).to_path(1e-3);
        let all = boxes(&tiles, &circle, 1.0);
        assert_eq!(all.len(), 10);
    }
}

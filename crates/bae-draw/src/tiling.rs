//! How the pieces of a pattern lie side by side.

use bae_model::{PrimView, Value};
use bae_vector::kurbo::{Affine, Rect, Vec2};

/// `tile_type` of a pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tile {
    #[default]
    Grid,
    /// Each row begins a part of a piece later than the one above it.
    BrickRow,
    /// Each column does.
    BrickColumn,
    /// Pieces are hexagons that stand in columns, or lie in rows.
    HexColumn,
    HexRow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tiling {
    pub tile: Tile,
    pub size: [f64; 2],
    /// Of a brick: of its width, or height, 0 to 1.
    pub offset: f64,
}

/// The offsets that Illustrator offers, as `top/bottom`.
const PARTS: [(u32, u32); 9] = [
    (1, 2),
    (1, 3),
    (2, 3),
    (1, 4),
    (3, 4),
    (1, 5),
    (2, 5),
    (3, 5),
    (4, 5),
];

impl Tiling {
    /// `None`: its piece has no size.
    pub fn of(pattern: &PrimView<'_>) -> Option<Self> {
        let size = match pattern.value("tile_size") {
            Some(Value::Vec2(size)) if size.iter().all(|v| *v > 0.0) => *size,
            _ => return None,
        };
        let tile = match pattern.value("tile_type").and_then(Value::as_str) {
            Some("brick_row") => Tile::BrickRow,
            Some("brick_column") => Tile::BrickColumn,
            Some("hex_column") => Tile::HexColumn,
            Some("hex_row") => Tile::HexRow,
            _ => Tile::Grid,
        };
        let offset = pattern.value("brick_offset").and_then(Value::as_f64);
        Some(Tiling {
            tile,
            size,
            offset: offset.unwrap_or(0.5).clamp(0.0, 1.0),
        })
    }

    /// From one piece to the next one in its row, and in its column.
    pub fn steps(&self) -> [Vec2; 2] {
        let [w, h] = self.size;
        match self.tile {
            Tile::Grid => [Vec2::new(w, 0.0), Vec2::new(0.0, h)],
            Tile::BrickRow => [Vec2::new(w, 0.0), Vec2::new(self.offset * w, h)],
            Tile::BrickColumn => [Vec2::new(w, self.offset * h), Vec2::new(0.0, h)],
            Tile::HexColumn => [Vec2::new(0.75 * w, h / 2.0), Vec2::new(0.0, h)],
            Tile::HexRow => [Vec2::new(w, 0.0), Vec2::new(w / 2.0, 0.75 * h)],
        }
    }

    /// Where the pieces are that touch `area`, row by row. At most `most`; `None`: there are more.
    pub fn places(&self, area: Rect, most: usize) -> Option<Vec<Vec2>> {
        let [a, b] = self.steps();
        let to = Affine::new([a.x, a.y, b.x, b.y, 0.0, 0.0]);
        if to.determinant().abs() < 1e-12 {
            return None;
        }
        // (A piece begins at most its own size before what it touches.)
        let [w, h] = self.size;
        let around = Rect::new(area.x0 - w, area.y0 - h, area.x1, area.y1);
        let all = to.inverse().transform_rect_bbox(around);
        let count = (all.width() + 2.0) * (all.height() + 2.0);
        if !count.is_finite() || count > 40.0 * most as f64 {
            return None;
        }
        let range = |from: f64, to: f64| from.floor() as i64..=to.ceil() as i64;
        let mut out = Vec::new();
        for j in range(all.y0, all.y1) {
            for i in range(all.x0, all.x1) {
                let at = a * i as f64 + b * j as f64;
                // (One that only begins where the area ends is not seen.)
                let seen = at.x < area.x1 - 1e-9
                    && at.x + w > area.x0 + 1e-9
                    && at.y < area.y1 - 1e-9
                    && at.y + h > area.y0 + 1e-9;
                if seen {
                    out.push(at);
                }
            }
        }
        (out.len() <= most).then_some(out)
    }

    /// Where `columns` by `rows` of them are around the first, which is one of them.
    pub fn around(&self, [columns, rows]: [i64; 2]) -> Vec<Vec2> {
        let [a, b] = self.steps();
        let half = |n: i64| -(n / 2)..=(n - 1) / 2;
        let [w, h] = self.size;
        let mut out = Vec::new();
        for j in half(rows.clamp(1, 21)) {
            for i in half(columns.clamp(1, 21)) {
                // (Rows and columns stay under each other: a whole piece back where it leans.)
                let mut at = a * i as f64 + b * j as f64;
                match self.tile {
                    Tile::BrickRow | Tile::HexRow => at.x -= (b.x * j as f64 / w).trunc() * w,
                    Tile::BrickColumn | Tile::HexColumn => {
                        at.y -= (a.y * i as f64 / h).trunc() * h;
                    }
                    Tile::Grid => {}
                }
                out.push(at);
            }
        }
        out
    }

    /// The same as a plain grid of larger pieces, for who knows no other: how large one is, and
    /// where the pieces are in it.
    pub fn plain(&self) -> ([f64; 2], Vec<Vec2>) {
        let [w, h] = self.size;
        let size = match self.tile {
            Tile::Grid => return (self.size, vec![Vec2::ZERO]),
            Tile::BrickRow | Tile::BrickColumn => {
                let near =
                    |(p, q): &(u32, u32)| (f64::from(*p) / f64::from(*q) - self.offset).abs();
                let part = PARTS.iter().min_by(|a, b| near(a).total_cmp(&near(b)));
                let turns = part.map_or(1.0, |(_, q)| f64::from(*q));
                match self.tile {
                    Tile::BrickRow => [w, h * turns],
                    _ => [w * turns, h],
                }
            }
            Tile::HexColumn => [1.5 * w, h],
            Tile::HexRow => [w, 1.5 * h],
        };
        let all = Rect::new(0.0, 0.0, size[0], size[1]);
        (size, self.places(all, 1000).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(tile: Tile, offset: f64) -> Tiling {
        Tiling {
            tile,
            size: [10.0, 4.0],
            offset,
        }
    }

    fn at(all: Vec<Vec2>) -> Vec<[f64; 2]> {
        let mut all: Vec<[f64; 2]> = all.iter().map(|v| [v.x + 0.0, v.y + 0.0]).collect();
        all.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
        all
    }

    #[test]
    fn pieces_cover_what_they_are_to() {
        let area = Rect::new(0.0, 0.0, 20.0, 8.0);
        let is = of(Tile::Grid, 0.5).places(area, 100).unwrap();
        assert_eq!(at(is), [[0.0, 0.0], [10.0, 0.0], [0.0, 4.0], [10.0, 4.0]]);
        let is = of(Tile::BrickRow, 0.5).places(area, 100).unwrap();
        assert_eq!(
            at(is),
            [
                [0.0, 0.0],
                [10.0, 0.0],
                [-5.0, 4.0],
                [5.0, 4.0],
                [15.0, 4.0]
            ]
        );
        assert_eq!(of(Tile::Grid, 0.5).places(area, 3), None);
    }

    /// A pattern of bricks is one of larger pieces in a plain grid.
    #[test]
    fn every_tiling_is_a_grid_of_larger_pieces() {
        let area = Rect::new(-31.0, -13.0, 47.0, 29.0);
        for (tile, offset, size) in [
            (Tile::Grid, 0.5, [10.0, 4.0]),
            (Tile::BrickRow, 1.0 / 3.0, [10.0, 12.0]),
            (Tile::BrickColumn, 0.4, [50.0, 4.0]),
            (Tile::HexColumn, 0.5, [15.0, 4.0]),
            (Tile::HexRow, 0.5, [10.0, 6.0]),
        ] {
            let own = of(tile, offset);
            let (large, inside) = own.plain();
            assert_eq!(large, size, "{tile:?}");
            let round = |v: f64| (v * 1000.0).round() as i64;
            let key = |v: &Vec2| [round(v.x), round(v.y)];
            let mut wanted: Vec<_> = own.places(area, 1000).unwrap().iter().map(key).collect();
            let grid = Tiling {
                tile: Tile::Grid,
                size: large,
                offset: 0.0,
            };
            let seen = |v: &Vec2| {
                v.x < area.x1 && v.x + 10.0 > area.x0 && v.y < area.y1 && v.y + 4.0 > area.y0
            };
            let mut is = Vec::new();
            for big in grid.places(area.inflate(50.0, 12.0), 1000).unwrap() {
                is.extend(
                    inside
                        .iter()
                        .map(|v| *v + big)
                        .filter(seen)
                        .map(|v| key(&v)),
                );
            }
            for all in [&mut wanted, &mut is] {
                all.sort_unstable();
                all.dedup();
            }
            assert_eq!(is, wanted, "{tile:?}");
        }
    }

    #[test]
    fn copies_lie_around_the_first() {
        let is = of(Tile::Grid, 0.5).around([3, 3]);
        assert_eq!(is.len(), 9);
        assert!(is.contains(&Vec2::ZERO) && is.contains(&Vec2::new(-10.0, -4.0)));
        let is = of(Tile::BrickRow, 0.5).around([1, 5]);
        assert!(is.iter().all(|v| v.x.abs() < 10.0), "{is:?}");
    }
}

//! Object ▸ Repeat: artwork over and over, around a point, side by side, or in a mirror.

use bae_model::{PrimView, Value};
use bae_vector::kurbo::{Affine, Point, Rect, Vec2};

/// The most pieces of a grid.
const MOST: usize = 10_000;

/// Every second row or column is the other way round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flip {
    #[default]
    None,
    /// What is left is right.
    Across,
    /// What is above is below.
    Down,
}

impl Flip {
    fn of(token: Option<&str>) -> Self {
        match token {
            Some("horizontal") => Flip::Across,
            Some("vertical") => Flip::Down,
            _ => Flip::None,
        }
    }
}

/// How the pieces of a grid lie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cells {
    #[default]
    Even,
    /// Every second row begins half a piece later.
    Rows,
    /// Every second column does.
    Columns,
}

/// Places are in the coordinates of what is in the group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Repeat {
    /// Around `middle`.
    Radial {
        count: usize,
        middle: Point,
        /// The first is on top of the others.
        reverse: bool,
    },
    /// As many as there is room for in `area`; what is beyond it is cut off.
    Grid {
        area: Rect,
        /// Between two of them.
        spacing: [f64; 2],
        cells: Cells,
        /// Of every second row and column.
        flips: [Flip; 2],
    },
    /// And once more on the other side of a line.
    Mirror {
        through: Point,
        /// Degrees; 90: it stands.
        angle: f64,
    },
}

impl Repeat {
    /// `None`: it is not one, or it was in an .ai file and is there only as it looks.
    pub fn of(group: &PrimView<'_>) -> Option<Self> {
        let named = |attr: &str| group.value(attr).and_then(Value::as_str);
        if named("live:kind") != Some("repeat") {
            return None;
        }
        let two = |attr: &str, or: [f64; 2]| match group.value(attr) {
            Some(Value::Vec2(v)) => *v,
            _ => or,
        };
        let number = |attr: &str, or: f64| group.value(attr).and_then(Value::as_f64).unwrap_or(or);
        let [x, y] = two("repeat:at", [0.0; 2]);
        let at = Point::new(x, y);
        Some(match named("repeat:kind")? {
            "radial" => Repeat::Radial {
                count: number("repeat:instances", 8.0).clamp(1.0, 100.0) as usize,
                middle: at,
                reverse: group.value("repeat:reverse") == Some(&Value::Bool(true)),
            },
            "grid" => {
                let [w, h] = two("repeat:size", [0.0; 2]).map(|v| v.max(0.0));
                Repeat::Grid {
                    area: Rect::from_origin_size(at, (w, h)),
                    spacing: two("repeat:spacing", [10.0; 2]),
                    cells: match named("repeat:grid") {
                        Some("brick_row") => Cells::Rows,
                        Some("brick_column") => Cells::Columns,
                        _ => Cells::Even,
                    },
                    flips: ["repeat:flip_row", "repeat:flip_column"].map(|a| Flip::of(named(a))),
                }
            }
            "mirror" => Repeat::Mirror {
                through: at,
                angle: number("repeat:axis", 90.0),
            },
            _ => return None,
        })
    }

    /// What brings the artwork, which is as large as `art`, to each place where it is seen, in the
    /// order in which it is drawn. One of them leaves it where it is.
    pub fn places(&self, art: Rect) -> Vec<Affine> {
        match *self {
            Repeat::Radial {
                count,
                middle,
                reverse,
            } => {
                let step = std::f64::consts::TAU / count.max(1) as f64;
                let one = |i: usize| match i {
                    0 => Affine::IDENTITY,
                    _ => Affine::rotate_about(step * i as f64, middle),
                };
                match reverse {
                    false => (0..count).map(one).collect(),
                    true => (0..count).rev().map(one).collect(),
                }
            }
            Repeat::Mirror { through, angle } => {
                // (Angles go up.)
                let turn = Affine::rotate_about(-angle.to_radians(), through);
                let over = Affine::translate(through.to_vec2())
                    * Affine::FLIP_Y
                    * Affine::translate(-through.to_vec2());
                vec![Affine::IDENTITY, turn * over * turn.inverse()]
            }
            Repeat::Grid {
                area,
                spacing,
                cells,
                flips,
            } => {
                let step = [art.width() + spacing[0], art.height() + spacing[1]];
                let (across, down) = (area.x1 - area.x0, area.y1 - area.y0);
                if step.iter().any(|s| *s < 1e-3) || across * down <= 0.0 {
                    return vec![Affine::IDENTITY];
                }
                // Which of them can be seen: one more on each side for those that begin later.
                let range = |from: f64, to: f64, own: f64, step: f64| {
                    let first = ((from - own) / step).floor() as i64 - 1;
                    first..((to - own) / step).ceil() as i64 + 1
                };
                let rows = range(area.y0, area.y1, art.y0, step[1]);
                let columns = range(area.x0, area.x1, art.x0, step[0]);
                let mut out = Vec::new();
                for row in rows {
                    for column in columns.clone() {
                        let odd = [row, column].map(|i| i.rem_euclid(2) == 1);
                        let mut by = Vec2::new(column as f64 * step[0], row as f64 * step[1]);
                        match cells {
                            Cells::Rows if odd[0] => by.x += step[0] / 2.0,
                            Cells::Columns if odd[1] => by.y += step[1] / 2.0,
                            _ => {}
                        }
                        let is = art + by;
                        let seen = is.x0 < area.x1 - 1e-9
                            && is.x1 > area.x0 + 1e-9
                            && is.y0 < area.y1 - 1e-9
                            && is.y1 > area.y0 + 1e-9;
                        if !seen {
                            continue;
                        }
                        let mut flip = [1.0; 2];
                        for (is_odd, how) in odd.into_iter().zip(flips) {
                            match how {
                                Flip::Across if is_odd => flip[0] = -flip[0],
                                Flip::Down if is_odd => flip[1] = -flip[1],
                                _ => {}
                            }
                        }
                        out.push(if by == Vec2::ZERO {
                            Affine::IDENTITY
                        } else if flip == [1.0; 2] {
                            Affine::translate(by)
                        } else {
                            Affine::translate(is.center().to_vec2())
                                * Affine::scale_non_uniform(flip[0], flip[1])
                                * Affine::translate(-art.center().to_vec2())
                        });
                        if out.len() >= MOST {
                            return out;
                        }
                    }
                }
                out
            }
        }
    }

    /// What it is cut to: a grid whose pieces do not all go into it.
    pub fn clip(&self, art: Rect) -> Option<Rect> {
        let Repeat::Grid { area, .. } = self else {
            return None;
        };
        let within = |to: &Affine| {
            let is = to.transform_rect_bbox(art);
            is.x0 > area.x0 - 1e-6
                && is.x1 < area.x1 + 1e-6
                && is.y0 > area.y0 - 1e-6
                && is.y1 < area.y1 + 1e-6
        };
        (!self.places(art).iter().all(within)).then_some(*area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ART: Rect = Rect::new(0.0, 0.0, 20.0, 10.0);

    fn lefts(repeat: &Repeat) -> Vec<[f64; 2]> {
        let places = repeat.places(ART).into_iter();
        let is = places.map(|to| to.transform_rect_bbox(ART));
        is.map(|r| [r.x0, r.y0].map(|v| (v * 1000.0).round() / 1000.0 + 0.0))
            .collect()
    }

    #[test]
    fn a_grid_has_as_many_as_there_is_room_for() {
        let grid = |cells, w: f64| Repeat::Grid {
            area: Rect::new(0.0, 0.0, w, 25.0),
            spacing: [10.0, 5.0],
            cells,
            flips: [Flip::None; 2],
        };
        let even = grid(Cells::Even, 80.0);
        let two = [
            [0.0, 0.0],
            [30.0, 0.0],
            [60.0, 0.0],
            [0.0, 15.0],
            [30.0, 15.0],
            [60.0, 15.0],
        ];
        assert_eq!(lefts(&even), two);
        assert_eq!(even.clip(ART), None);
        // Half of the last ones.
        let less = grid(Cells::Even, 70.0);
        assert_eq!(lefts(&less), two);
        assert_eq!(less.clip(ART), Some(Rect::new(0.0, 0.0, 70.0, 25.0)));
        // (The second row begins before the area, too.)
        let bricks = lefts(&grid(Cells::Rows, 50.0));
        assert_eq!(
            bricks,
            [
                [0.0, 0.0],
                [30.0, 0.0],
                [-15.0, 15.0],
                [15.0, 15.0],
                [45.0, 15.0]
            ]
        );
    }

    #[test]
    fn every_second_one_is_the_other_way_round() {
        let grid = Repeat::Grid {
            area: Rect::new(0.0, 0.0, 50.0, 10.0),
            spacing: [10.0, 5.0],
            cells: Cells::Even,
            flips: [Flip::None, Flip::Across],
        };
        let places = grid.places(ART);
        assert_eq!(places[0], Affine::IDENTITY);
        // (Its left edge is where the right one would be.)
        assert_eq!(places[1] * Point::ZERO, Point::new(50.0, 0.0));
    }

    #[test]
    fn around_a_point_and_in_a_mirror() {
        let around = |reverse| Repeat::Radial {
            count: 4,
            middle: Point::new(10.0, 35.0),
            reverse,
        };
        let places = around(false).places(ART);
        assert_eq!(places.len(), 4);
        let end = places[2] * ART.center();
        assert!((end - Point::new(10.0, 65.0)).hypot() < 1e-9, "{end:?}");
        assert_eq!(around(true).places(ART).last(), Some(&Affine::IDENTITY));
        let stands = Repeat::Mirror {
            through: Point::new(30.0, 0.0),
            angle: 90.0,
        };
        let other = stands.places(ART)[1] * Point::ZERO;
        assert!((other - Point::new(60.0, 0.0)).hypot() < 1e-9, "{other:?}");
        let lies = Repeat::Mirror {
            through: Point::new(30.0, 20.0),
            angle: 0.0,
        };
        let other = lies.places(ART)[1] * Point::ZERO;
        assert!((other - Point::new(0.0, 40.0)).hypot() < 1e-9, "{other:?}");
    }
}

//! Text in a shape that is no box: each line is as wide as the shape lets it be, on both sides of
//! what sticks into it.
//!
//! As measured in Illustrator 30.4 (Arial, 9 to 20 points, in ellipses, triangles, stars and one
//! with a notch, with the usual First Baseline): the first baseline is where it is in the box
//! around the shape, the others a leading further down each; a line has the room there is from
//! 0.9 times the height of its capitals above the baseline down to that. Where not even a word
//! fits nothing is, and the text goes on below.

use bae_vector::operators::Offset;
use kurbo::{BezPath, PathEl, Point, Rect, Shape as _};

/// Of the height of the capitals, how far above the baseline there has to be room.
pub(super) const UP: f64 = 0.9;

/// The inside of a shape.
pub(crate) struct Room {
    /// Straight, from top to bottom; `true`: it was the other way round.
    sides: Vec<([Point; 2], bool)>,
    pub rect: Rect,
}

impl Room {
    /// `inset`: how far text stays from the outline. `None`: there is no room, or it is a box.
    pub fn new(shape: &BezPath, inset: f64) -> Option<Self> {
        let smaller = |by: f64| {
            let offset = Offset {
                amount: -by,
                join: kurbo::Join::Miter,
                miter_limit: 4.0,
                copies: 1.0,
                copy_offset: 1.0,
            };
            offset.apply(shape)
        };
        let shape = match inset > 0.0 {
            true => smaller(inset),
            false => shape.clone(),
        };
        let rect = shape.bounding_box();
        let whole = rect.area();
        if !rect.is_finite() || whole <= 0.0 || shape.area().abs() > whole * (1.0 - 1e-6) {
            return None;
        }
        let mut sides = Vec::new();
        let (mut first, mut last) = (Point::ZERO, Point::ZERO);
        let mut side = |a: Point, b: Point| match a.y.total_cmp(&b.y) {
            std::cmp::Ordering::Less => sides.push(([a, b], false)),
            std::cmp::Ordering::Greater => sides.push(([b, a], true)),
            std::cmp::Ordering::Equal => {}
        };
        kurbo::flatten(&shape, 0.02, |el| match el {
            PathEl::MoveTo(p) => {
                side(last, first);
                (first, last) = (p, p);
            }
            PathEl::LineTo(p) => {
                side(last, p);
                last = p;
            }
            PathEl::ClosePath => {
                side(last, first);
                last = first;
            }
            _ => {}
        });
        side(last, first);
        Some(Room { sides, rect })
    }

    /// Where there is room all the way from `top` to `bottom`, from left to right.
    pub fn spans(&self, top: f64, bottom: f64) -> Vec<(f64, f64)> {
        let bottom = bottom.max(top + 1e-6);
        // (Between two of these no side ends.)
        let ends = self.sides.iter().flat_map(|([a, b], _)| [a.y, b.y]);
        let mut heights: Vec<f64> = ends.filter(|y| *y > top && *y < bottom).collect();
        heights.extend([top, bottom]);
        heights.sort_unstable_by(f64::total_cmp);
        heights.dedup();
        let mut free: Option<Vec<(f64, f64)>> = None;
        for pair in heights.windows(2) {
            let (above, below) = (pair[0], pair[1]);
            let at = |[a, b]: &[Point; 2], y: f64| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
            let mut across: Vec<([f64; 2], i32)> = self
                .sides
                .iter()
                .filter(|([a, b], _)| a.y <= above && b.y >= below)
                .map(|(side, up)| {
                    let way = if *up { -1 } else { 1 };
                    ([at(side, above), at(side, below)], way)
                })
                .collect();
            across.sort_by(|([a, b], _), ([c, d], _)| (a + b).total_cmp(&(c + d)));
            let (mut inside, mut from) = (0, 0.0);
            let mut here = Vec::new();
            for ([a, b], way) in across {
                let was = inside;
                inside += way;
                if was == 0 {
                    from = a.max(b);
                } else if inside == 0 && a.min(b) > from {
                    here.push((from, a.min(b)));
                }
            }
            free = Some(match free {
                None => here,
                Some(free) => free
                    .iter()
                    .flat_map(|(a, b)| here.iter().map(move |(c, d)| (a.max(*c), b.min(*d))))
                    .filter(|(a, b)| b > a)
                    .collect(),
            });
        }
        free.unwrap_or_default()
    }
}

/// What no line can end in.
pub(super) struct Word {
    pub advance: f64,
    /// Without the spaces after it.
    pub ink: f64,
    /// Of each of its characters.
    pub letters: Vec<f64>,
    /// A line has to end there.
    pub ends: bool,
    /// Of the line it is in, if there is nothing larger.
    pub leading: f64,
    /// How far below the top of the box the first baseline is.
    pub first: f64,
    /// How far above the baseline there has to be room.
    pub up: f64,
}

/// A line of it, or a part of one that has something beside it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub baseline: f64,
    pub from: f64,
    pub to: f64,
    pub chars: usize,
}

/// What goes with a paragraph.
pub(super) struct Around {
    /// The last baseline before it.
    pub after: Option<f64>,
    /// Between that and its own first line, beside the leading.
    pub gap: f64,
    /// What stays free at the left and the right.
    pub indents: [f64; 2],
    /// More of it at the left of the first line.
    pub first: f64,
}

/// Where the lines of a paragraph go, and whether some of it has no room.
pub(super) fn fill(mut words: Vec<Word>, room: &Room, around: &Around) -> (Vec<Row>, bool) {
    let mut rows: Vec<Row> = Vec::new();
    let (mut from, mut before) = (0, around.after);
    let bottom = room.rect.y1 + 1e-6;
    let baseline = |word: &Word, before: Option<f64>| match before {
        Some(before) => before + word.leading,
        None => room.rect.y0 + word.first,
    };
    let [left, right] = around.indents;
    let wide = |(a, b): (f64, f64)| b - a - left - right;
    while from < words.len() {
        let gap = if from == 0 { around.gap } else { 0.0 };
        let at = baseline(&words[from], before) + gap;
        if at > bottom {
            return (rows, true);
        }
        let spans = room.spans(at - words[from].up, at);
        let started = from;
        for span in spans {
            let indent = if from == 0 { around.first } else { 0.0 };
            let there = wide(span) - indent;
            let (mut long, mut to) = (0.0, from);
            while to < words.len() && long + words[to].ink <= there + 1e-3 {
                long += words[to].advance;
                to += 1;
                if words[to - 1].ends {
                    break;
                }
            }
            if to == from {
                continue;
            }
            let chars = words[from..to].iter().map(|w| w.letters.len()).sum();
            rows.push(Row {
                baseline: at,
                from: span.0,
                to: span.1,
                chars,
            });
            from = to;
            if from == words.len() || words[from - 1].ends {
                break;
            }
        }
        if from == started {
            // A word that is longer than all that comes is broken where it is.
            let lines = (1..).map(|i| at + words[from].leading.max(0.1) * f64::from(i));
            let mut later = lines.take_while(|at| *at <= bottom);
            let up = words[from].up;
            let fits = |at: f64| {
                let spans = room.spans(at - up, at);
                spans.into_iter().any(|s| wide(s) >= words[from].ink)
            };
            let widest = room.spans(at - up, at).into_iter();
            let widest = widest.max_by(|a, b| wide(*a).total_cmp(&wide(*b)));
            if let Some(span) = widest.filter(|_| !later.any(fits)) {
                let mut sum = 0.0;
                let count = words[from].letters.iter().position(|letter| {
                    sum += letter;
                    sum > wide(span)
                });
                if let Some(count) = count.filter(|count| *count > 0) {
                    let rest = words[from].letters.split_off(count);
                    let gone: f64 = words[from].letters.iter().sum();
                    words[from].letters = rest;
                    words[from].ink -= gone;
                    words[from].advance -= gone;
                    rows.push(Row {
                        baseline: at,
                        from: span.0,
                        to: span.1,
                        chars: count,
                    });
                }
            }
        }
        before = Some(at);
    }
    (rows, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polygon(points: &[[f64; 2]]) -> BezPath {
        let mut path = BezPath::new();
        path.move_to((points[0][0], points[0][1]));
        points[1..].iter().for_each(|p| path.line_to((p[0], p[1])));
        path.close_path();
        path
    }

    fn near(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
        let one = |(a, b): (&(f64, f64), &(f64, f64))| (a.0 - b.0).hypot(a.1 - b.1) < 0.05;
        a.len() == b.len() && a.iter().zip(b).all(one)
    }

    #[test]
    fn there_is_room_where_the_shape_is_all_the_way() {
        let triangle = polygon(&[[100.0, 220.0], [300.0, 220.0], [200.0, 100.0]]);
        let room = Room::new(&triangle, 0.0).unwrap();
        assert!(near(&room.spans(116.96, 124.7), &[(185.87, 214.13)]));
        // (The other way round it is the same.)
        let turned = polygon(&[[200.0, 100.0], [300.0, 220.0], [100.0, 220.0]]);
        let other = Room::new(&turned, 0.0).unwrap();
        assert_eq!(room.spans(150.0, 160.0), other.spans(150.0, 160.0));
        assert!(Room::new(&Rect::new(0.0, 0.0, 9.0, 5.0).to_path(0.1), 0.0).is_none());
        // Something sticks into it from above.
        let notch = polygon(&[
            [100.0, 100.0],
            [180.0, 100.0],
            [180.0, 160.0],
            [220.0, 160.0],
            [220.0, 100.0],
            [300.0, 100.0],
            [300.0, 220.0],
            [100.0, 220.0],
        ]);
        let room = Room::new(&notch, 0.0).unwrap();
        let two = [(100.0, 180.0), (220.0, 300.0)];
        assert!(near(&room.spans(102.0, 110.0), &two));
        assert!(near(&room.spans(155.0, 165.0), &two));
        assert!(near(&room.spans(161.0, 169.0), &[(100.0, 300.0)]));
        let less = Room::new(&notch, 10.0).unwrap();
        assert!(near(
            &less.spans(120.0, 130.0),
            &[(110.0, 170.0), (230.0, 290.0)]
        ));
        assert!(near(&[(less.rect.y0, less.rect.y1)], &[(110.0, 210.0)]));
    }

    #[test]
    fn words_wait_until_there_is_room() {
        let word = |ink: f64| Word {
            advance: ink + 3.0,
            ink,
            letters: vec![ink / 4.0; 4],
            ends: false,
            leading: 14.4,
            first: 10.3,
            up: 7.74,
        };
        let triangle = polygon(&[[100.0, 220.0], [300.0, 220.0], [200.0, 100.0]]);
        let room = Room::new(&triangle, 0.0).unwrap();
        let around = Around {
            after: None,
            gap: 0.0,
            indents: [0.0; 2],
            first: 0.0,
        };
        let (rows, over) = fill([20.0, 30.0, 25.0, 25.0].map(word).into(), &room, &around);
        let is: Vec<_> = rows
            .iter()
            .map(|r| ((r.baseline * 10.0) as i64, r.chars))
            .collect();
        assert_eq!((is, over), (vec![(1247, 4), (1391, 4), (1535, 8)], false));
        // One that is too long for all of it is broken; what is left has no room.
        let (rows, over) = fill(vec![word(20.0), word(900.0)], &room, &around);
        assert!(over && rows.len() == 1, "{rows:?}");
        let long = Word {
            letters: vec![9.0; 40],
            ..word(360.0)
        };
        let (rows, over) = fill(vec![long], &room, &around);
        assert!(!over && rows.len() > 2, "{rows:?}");
        assert_eq!(rows.iter().map(|r| r.chars).sum::<usize>(), 40);
    }
}

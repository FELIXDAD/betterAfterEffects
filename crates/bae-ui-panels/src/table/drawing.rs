//! Pictures for buttons that the tables draw themselves: what a craft needs and nobody else has
//! costs the others nothing.

use std::sync::Arc;

use bae_ui::{Icon, icons};
use egui::{Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2};

/// The square a drawing is in.
const SIDE: f32 = 36.0;
/// How wide its lines are.
const LINE: f32 = 2.2;
/// How much of the square an icon has that something is drawn on.
const BASE: f32 = 0.78;
/// How large letters are in the square.
const LETTERS: f32 = 0.72;
/// Straight pieces of a curve.
const PIECES: usize = 10;

/// The picture of a button.
#[derive(Clone, Debug)]
pub enum Picture {
    Icon(Icon),
    Drawn(Arc<Drawing>),
}

/// Lines, outlines that are filled, the picture they are drawn on, and letters.
#[derive(Debug, Default)]
pub struct Drawing {
    lines: Vec<Contour>,
    filled: Vec<Contour>,
    on: Option<Picture>,
    text: &'static str,
}

#[derive(Debug, Default)]
struct Contour {
    points: Vec<Pos2>,
    closed: bool,
}

impl Picture {
    pub fn paint(&self, painter: &Painter, rect: Rect, ink: Color32) {
        match self {
            Picture::Icon(icon) => icons::paint(painter, rect, *icon, ink),
            Picture::Drawn(drawing) => drawing.paint(painter, rect, ink),
        }
    }
}

impl Drawing {
    /// `lines` and `filled` as SVG writes a path, with `M`, `L`, `C` and `Z` alone.
    pub(super) fn read(
        lines: &str,
        filled: &str,
        on: Option<Picture>,
        text: &'static str,
    ) -> Result<Self, String> {
        let filled = contours(filled)?;
        if !filled.iter().all(Contour::bulges) {
            return Err("an outline that is filled may have no dent".into());
        }
        Ok(Drawing {
            lines: contours(lines)?,
            filled,
            on,
            text,
        })
    }

    fn paint(&self, painter: &Painter, rect: Rect, ink: Color32) {
        let side = rect.width().min(rect.height());
        let from = rect.center() - Vec2::splat(side / 2.0);
        if let Some(picture) = &self.on {
            let base = Rect::from_min_size(from, Vec2::splat(side * BASE));
            picture.paint(painter, base, ink);
        }
        if !self.text.is_empty() {
            let font = egui::FontId::proportional(side * LETTERS);
            painter.text(rect.center(), Align2::CENTER_CENTER, self.text, font, ink);
        }
        let scale = side / SIDE;
        let place = |c: &Contour| -> Vec<Pos2> {
            let points = c.points.iter();
            points.map(|p| from + p.to_vec2() * scale).collect()
        };
        for contour in &self.filled {
            painter.add(Shape::convex_polygon(place(contour), ink, Stroke::NONE));
        }
        let line = Stroke::new(LINE * scale, ink);
        for contour in &self.lines {
            painter.add(match contour.closed {
                true => Shape::closed_line(place(contour), line),
                false => Shape::line(place(contour), line),
            });
        }
    }
}

impl Contour {
    /// It turns one way only: that is how the interface can fill it.
    fn bulges(&self) -> bool {
        let p = &self.points;
        let n = p.len();
        let turns = (0..n).map(|i| {
            let [a, b, c] = [p[i], p[(i + 1) % n], p[(i + 2) % n]];
            let (u, v) = (b - a, c - b);
            u.x * v.y - u.y * v.x
        });
        // (Points are rounded to a tenth.)
        let turns: Vec<f32> = turns.filter(|t| t.abs() > 0.5).collect();
        n > 2 && (turns.iter().all(|t| *t > 0.0) || turns.iter().all(|t| *t < 0.0))
    }
}

fn contours(text: &str) -> Result<Vec<Contour>, String> {
    let mut out: Vec<Contour> = Vec::new();
    let starts = text.char_indices().filter(|(_, c)| c.is_ascii_alphabetic());
    let mut starts: Vec<usize> = starts.map(|(i, _)| i).collect();
    starts.push(text.len());
    for pair in starts.windows(2) {
        let (kind, numbers) = text[pair[0]..pair[1]].split_at(1);
        let numbers = numbers.split_whitespace().map(str::parse);
        let numbers: Result<Vec<f32>, _> = numbers.collect();
        let numbers = numbers.map_err(|e| format!("`{}`: {e}", &text[pair[0]..pair[1]]))?;
        let points = numbers.as_chunks::<2>().0.iter();
        let points: Vec<Pos2> = points.map(|[x, y]| pos2(*x, *y)).collect();
        if let ("M", [at]) = (kind, points.as_slice()) {
            out.push(Contour {
                points: vec![*at],
                closed: false,
            });
            continue;
        }
        match (kind, points.as_slice(), out.last_mut()) {
            ("L", [to], Some(now)) => now.points.push(*to),
            ("C", [b, c, d], Some(now)) => {
                let a = now.points[now.points.len() - 1];
                now.points.extend((1..=PIECES).map(|i| {
                    let t = i as f32 / PIECES as f32;
                    let u = 1.0 - t;
                    let [a, b, c, d] = [a, *b, *c, *d].map(Pos2::to_vec2);
                    let ends = a * (u * u * u) + d * (t * t * t);
                    (ends + b * (3.0 * u * u * t) + c * (3.0 * u * t * t)).to_pos2()
                }));
            }
            ("Z", [], Some(now)) => {
                now.closed = true;
                // (It ends where it began: that is one point.)
                if now.points.len() > 1 && now.points.first() == now.points.last() {
                    now.points.pop();
                }
            }
            _ => {
                return Err(format!(
                    "`{}` is no part of an outline",
                    &text[pair[0]..pair[1]]
                ));
            }
        }
    }
    Ok(out)
}

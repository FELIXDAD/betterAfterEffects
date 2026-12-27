//! What is dragged lines up with what is there: the edges and middles of others and single points
//! hold it when it comes near, and lines show with what it does. (Illustrator's and Photoshop's
//! smart guides.)
//!
//! [`Targets`] are gathered once, when something begins to be dragged; each frame asks them.

use bae_vector::kurbo::{Point, Rect, Vec2};
use egui::{Align2, Color32, Painter, Pos2, Stroke, TextStyle, pos2, vec2};

use super::Screen;

/// An edge or a middle: where, and from where to where on the other axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    at: f64,
    from: f64,
    to: f64,
}

/// A point that holds the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Anchor,
    Center,
}

/// What things line up with.
#[derive(Clone, Debug, Default)]
pub struct Targets {
    /// By how far to the right they are, and by how far down.
    marks: [Vec<Mark>; 2],
    points: Vec<(Point, Kind)>,
}

/// Where something is held.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    /// How far it goes from where the pointer has it.
    pub by: Vec2,
    /// From one to the other, in the document.
    pub lines: Vec<[Point; 2]>,
    pub point: Option<(Point, Kind)>,
}

/// Two places closer than this are one.
const SAME: f64 = 1e-6;

impl Targets {
    /// The edges and the middle of something.
    pub fn add(&mut self, area: Rect) {
        let middle = area.center();
        for at in [area.x0, middle.x, area.x1] {
            self.marks[0].push(Mark {
                at,
                from: area.y0,
                to: area.y1,
            });
        }
        for at in [area.y0, middle.y, area.y1] {
            self.marks[1].push(Mark {
                at,
                from: area.x0,
                to: area.x1,
            });
        }
        self.points.push((middle, Kind::Center));
    }

    /// A line across all of the document, or down.
    pub fn add_line(&mut self, across: bool, at: f64) {
        self.marks[usize::from(across)].push(Mark {
            at,
            from: f64::NEG_INFINITY,
            to: f64::INFINITY,
        });
    }

    pub fn add_point(&mut self, at: Point) {
        self.points.push((at, Kind::Anchor));
    }

    /// Before it is asked.
    pub fn sort(&mut self) {
        for marks in &mut self.marks {
            marks.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
        self.points.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    }

    /// How far the nearest mark is from one of `places` on this axis.
    fn nearest(&self, axis: usize, places: &[f64], reach: f64) -> Option<f64> {
        let marks = &self.marks[axis];
        let each = places.iter().flat_map(|at| {
            let next = marks.partition_point(|m| m.at < *at);
            let beside = [next.checked_sub(1), Some(next)];
            let beside = beside.into_iter().flatten().filter_map(|i| marks.get(i));
            beside.map(move |m| m.at - at)
        });
        let near = each.filter(|by| by.abs() <= reach);
        near.min_by(|a, b| a.abs().total_cmp(&b.abs()))
    }

    /// Something that would be at `area`. `free`: whether it can go across and down. `first`: what
    /// holds it before all of these, however near they are.
    pub fn hold(&self, area: Rect, reach: f64, free: [bool; 2], first: Option<&Self>) -> Held {
        let middle = area.center();
        let places = [[area.x0, middle.x, area.x1], [area.y0, middle.y, area.y1]];
        let by = [0, 1].map(|axis| {
            let near = |all: &Self| all.nearest(axis, &places[axis], reach);
            let by = free[axis].then(|| first.and_then(near).or_else(|| near(self)));
            by.flatten()
        });
        let moved = Vec2::new(by[0].unwrap_or(0.0), by[1].unwrap_or(0.0));
        let area = area + moved;
        let mut lines = Vec::new();
        for axis in 0..2 {
            // (Also what it lines up with where it cannot go or did not have to.)
            let own = [[area.y0, area.y1], [area.x0, area.x1]][axis];
            let mut seen: Vec<f64> = Vec::new();
            for at in places[axis].map(|at| at + [moved.x, moved.y][axis]) {
                if seen.iter().any(|s| (s - at).abs() < SAME) {
                    continue;
                }
                seen.push(at);
                let line = first.and_then(|first| first.line(axis, at, own));
                lines.extend(line.or_else(|| self.line(axis, at, own)));
            }
        }
        Held {
            by: moved,
            lines,
            point: None,
        }
    }

    /// From what covers `own` on the other axis to the nearest that is at `at` on this one.
    fn line(&self, axis: usize, at: f64, own: [f64; 2]) -> Option<[Point; 2]> {
        let marks = &self.marks[axis];
        let first = marks.partition_point(|m| m.at < at - SAME);
        let same = marks[first..].iter().take_while(|m| m.at <= at + SAME);
        let gap = |m: &Mark| (m.from - own[1]).max(own[0] - m.to).max(0.0);
        // (A guide is seen as it is.)
        let same = same.filter(|m| m.from.is_finite());
        let near = same.min_by(|a, b| gap(a).total_cmp(&gap(b)))?;
        let ends = [near.from.min(own[0]), near.to.max(own[1])];
        Some(ends.map(|end| match axis {
            0 => Point::new(at, end),
            _ => Point::new(end, at),
        }))
    }

    /// The pointer or a single anchor at `at`: a point holds it, else edges and middles do.
    pub fn hold_point(&self, at: Point, reach: f64, free: [bool; 2]) -> Held {
        if free == [true; 2] {
            let first = self.points.partition_point(|(p, _)| p.x < at.x - reach);
            let near = self.points[first..].iter();
            let near = near.take_while(|(p, _)| p.x <= at.x + reach);
            let far = |p: &Point| (*p - at).hypot();
            let near = near.filter(|(p, _)| far(p) <= reach);
            if let Some((p, kind)) = near.min_by(|a, b| far(&a.0).total_cmp(&far(&b.0))) {
                return Held {
                    by: *p - at,
                    lines: Vec::new(),
                    point: Some((*p, *kind)),
                };
            }
        }
        self.hold(Rect::from_points(at, at), reach, free, None)
    }
}

/// Illustrator's first color for them.
pub const COLOR: Color32 = Color32::from_rgb(255, 79, 255);

/// The lines, what the point is that holds the pointer (`name`), and, below the pointer at `at`,
/// what is `told` in lines: how far it went.
pub fn paint(
    p: &Painter,
    screen: Screen,
    held: &Held,
    name: impl Fn(Kind) -> String,
    at: Pos2,
    told: &str,
) {
    let line = Stroke::new(1.0, COLOR);
    for ends in &held.lines {
        p.line_segment(ends.map(|e| screen.place_of(e)), line);
    }
    let font = p.ctx().style_of(p.ctx().theme()).text_styles[&TextStyle::Small].clone();
    if let Some((point, kind)) = held.point {
        let at = screen.place_of(point);
        let (a, b) = (vec2(3.0, 3.0), vec2(3.0, -3.0));
        p.line_segment([at - a, at + a], line);
        p.line_segment([at - b, at + b], line);
        let beside = at + vec2(8.0, -4.0);
        p.text(beside, Align2::LEFT_BOTTOM, name(kind), font.clone(), COLOR);
    }
    if told.is_empty() {
        return;
    }
    let text = p.layout_no_wrap(told.to_owned(), font, Color32::WHITE);
    let room = vec2(5.0, 3.0);
    let corner = pos2(at.x + 14.0, at.y + 18.0);
    let mut area = egui::Rect::from_min_size(corner, text.size() + room * 2.0);
    // (Not out of the canvas.)
    let whole = p.clip_rect();
    let out = (area.max - whole.max).max(egui::Vec2::ZERO);
    area = area.translate(-out);
    p.rect_filled(area, 2.0, Color32::from_black_alpha(190));
    p.galley(area.min + room, text, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets() -> Targets {
        let mut all = Targets::default();
        all.add(Rect::new(480.0, 140.0, 580.0, 280.0));
        all.add(Rect::new(710.0, 140.0, 870.0, 240.0));
        all.add_point(Point::new(480.0, 140.0));
        all.sort();
        all
    }

    #[test]
    fn an_edge_holds_an_edge() {
        let all = targets();
        // (AI-SELECT-034: 38 down is 40 down, its lower edge is that of another.)
        let area = Rect::new(272.0, 178.0, 432.0, 278.0);
        let held = all.hold(area, 4.0, [true; 2], None);
        assert_eq!(held.by, Vec2::new(0.0, 2.0));
        assert_eq!(
            held.lines,
            [[Point::new(272.0, 280.0), Point::new(580.0, 280.0)]]
        );
        // Too far away; not that way.
        assert_eq!(all.hold(area, 1.0, [true; 2], None), Held::default());
        assert_eq!(all.hold(area, 4.0, [true, false], None).by, Vec2::ZERO);
        // The middle, too, and an edge on a middle (AI-GROUP-021).
        let area = Rect::new(451.0, 300.0, 611.0, 400.0);
        let by = all.hold(area, 4.0, [true; 2], None).by;
        assert_eq!(by, Vec2::new(-1.0, 0.0));
        let area = Rect::new(528.0, 421.0, 618.0, 521.0);
        let by = all.hold(area, 4.0, [true; 2], None).by;
        assert_eq!(by, Vec2::new(2.0, 0.0));
        // A copy is held by what it is of, though something else is nearer (AI-GROUP-023).
        let mut own = Targets::default();
        own.add(Rect::new(480.0, 390.0, 570.0, 490.0));
        own.sort();
        let by = all.hold(area, 4.0, [true; 2], Some(&own)).by;
        assert_eq!(by, Vec2::new(-3.0, 0.0));
    }

    #[test]
    fn a_point_holds_the_pointer() {
        let all = targets();
        let held = all.hold_point(Point::new(482.0, 141.0), 4.0, [true; 2]);
        assert_eq!(held.by, Vec2::new(-2.0, -1.0));
        assert_eq!(held.point, Some((Point::new(480.0, 140.0), Kind::Anchor)));
        // A guide.
        let mut all = targets();
        all.add_line(true, 300.0);
        all.sort();
        let held = all.hold_point(Point::new(20.0, 302.0), 4.0, [true; 2]);
        assert_eq!((held.by, held.lines.len()), (Vec2::new(0.0, -2.0), 0));
        // Only down: the edge.
        let held = all.hold_point(Point::new(600.0, 238.5), 4.0, [true; 2]);
        assert_eq!(held.by, Vec2::new(0.0, 1.5));
        assert_eq!(held.lines.len(), 1);
    }
}

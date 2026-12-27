//! What is drawn on buttons: the icons there are, and what is only an editor's.

use bae_ui::icons;
use bae_ui::theme;
use egui::{Align2, Color32, Painter, Rect, Stroke, pos2, vec2};

use crate::habits::{Face, Mark};

/// What a button shows, in the middle of `cell`.
pub(crate) fn draw(p: &Painter, cell: Rect, face: Face, color: Color32) {
    let square = Rect::from_center_size(cell.center(), vec2(16.0, 16.0));
    let c = square.center();
    let line = Stroke::new(1.3, color);
    match face {
        Face::Icon(icon) => icons::paint(p, square, icon, color),
        Face::Text(text) => {
            p.text(c, Align2::CENTER_CENTER, text, theme::font(12.0), color);
        }
        Face::Brace { left, mark } => {
            let text = if left { "{" } else { "}" };
            // The arrow comes to the brace from inside of it.
            let side = if left { 1.0 } else { -1.0 };
            let off = if mark == Mark::Arrow { 4.0 * side } else { 0.0 };
            let at = c - vec2(off, 1.0);
            p.text(at, Align2::CENTER_CENTER, text, theme::font(17.0), color);
            match mark {
                Mark::Arrow => {
                    p.line_segment([c, pos2(c.x + 7.0 * side, c.y)], line);
                    for up in [-3.0, 3.0] {
                        p.line_segment([c, pos2(c.x + 3.0 * side, c.y + up)], line);
                    }
                }
                Mark::Off => {
                    let ends = [square.left_bottom(), square.right_top()];
                    p.line_segment(ends, line);
                }
                Mark::None => {}
            }
        }
        Face::Halves => {
            let whole = Rect::from_center_size(c, vec2(15.0, 11.0));
            let full = whole.with_max_x(c.x);
            p.rect_filled(full, 1.0, color);
            p.rect_stroke(whole, 1.0, line, egui::StrokeKind::Inside);
        }
        Face::Sync => {
            // Two tracks that hold on to each other.
            for up in [-3.5, 3.5] {
                let track = Rect::from_center_size(pos2(c.x - 1.5, c.y + up), vec2(9.0, 3.5));
                p.rect_stroke(track, 1.0, line, egui::StrokeKind::Inside);
            }
            let x = c.x + 5.0;
            p.vline(x, c.y - 3.5..=c.y + 3.5, line);
            for y in [c.y - 3.5, c.y + 3.5] {
                p.hline(x - 2.0..=x, y, line);
            }
        }
        Face::Microphone => {
            let head = Rect::from_center_size(pos2(c.x, c.y - 2.5), vec2(4.5, 8.0));
            p.rect_stroke(head, 2.2, line, egui::StrokeKind::Inside);
            let round = [
                (-4.0, -1.0),
                (-3.0, 2.2),
                (0.0, 3.6),
                (3.0, 2.2),
                (4.0, -1.0),
            ];
            let round = round.map(|(x, y)| pos2(c.x + x, c.y + y));
            p.line(round.to_vec(), line);
            p.vline(c.x, c.y + 3.6..=c.y + 6.0, line);
        }
        Face::Film { out, closes } => {
            // Two pieces of film: apart where a gap stays.
            let apart = if closes { 1.0 } else { 4.0 };
            for side in [-1.0, 1.0] {
                let (from, to) = (c.x + side * apart, c.x + side * 9.5);
                let y = c.y + 1.0..=c.y + 6.0;
                let piece = Rect::from_x_y_ranges(from.min(to)..=from.max(to), y);
                p.rect_stroke(piece, 0.0, line, egui::StrokeKind::Inside);
            }
            let (tip, tail) = if out { (-6.0, 0.0) } else { (0.0, -6.0) };
            p.line_segment([pos2(c.x, c.y + tail), pos2(c.x, c.y + tip)], line);
            let back = if out { 3.0 } else { -3.0 };
            for side in [-3.0, 3.0] {
                let end = pos2(c.x + side, c.y + tip + back);
                p.line_segment([pos2(c.x, c.y + tip), end], line);
            }
        }
    }
}

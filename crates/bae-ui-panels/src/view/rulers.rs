//! The rulers at the top and on the left of a canvas, in the units of the document.

use bae_ui::theme::color;
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, Ui, pos2, vec2};

/// Points of the screen.
pub const WIDTH: f32 = 16.0;
/// Between two numbers at least.
const APART: f64 = 50.0;

/// Points in one of a unit, and into how many parts its marks go.
fn unit(name: &str) -> (f64, [f64; 3]) {
    const TEN: [f64; 3] = [1.0, 2.0, 5.0];
    match name {
        "pc" => (12.0, TEN),
        "in" => (72.0, [1.0, 2.0, 4.0]),
        "ft" => (864.0, TEN),
        "yd" => (2592.0, TEN),
        "mm" => (72.0 / 25.4, TEN),
        "cm" => (720.0 / 25.4, TEN),
        "m" => (72_000.0 / 25.4, TEN),
        "q" => (72.0 / 101.6, TEN),
        _ => (1.0, TEN),
    }
}

/// How far apart numbers are, in units, where one is `long` points of the screen.
fn step(long: f64, steps: [f64; 3]) -> f64 {
    let mut ten = 10f64.powf((APART / long).log10().floor());
    loop {
        for step in steps {
            if step * ten * long >= APART {
                return step * ten;
            }
        }
        ten *= 10.0;
    }
}

/// Points in one of a unit, as the rulers count.
pub fn points_in(units: &str) -> f64 {
    unit(units).0
}

/// `at`: where a point is on the screen, from where the rulers begin.
pub fn paint(ui: &Ui, area: Rect, units: &str, zoom: f64, at: impl Fn(f64, f64) -> Pos2) {
    let (points, steps) = unit(units);
    let every = step(points * zoom, steps);
    let zero = at(0.0, 0.0);
    let line = Stroke::new(1.0, color::TEXT_DIM);
    let font = FontId::proportional(9.0);
    let whole = Rect::from_min_max(area.min - vec2(WIDTH, WIDTH), area.max);
    let p = ui.painter().with_clip_rect(whole);
    for across in [true, false] {
        let bar = match across {
            true => Rect::from_min_max(whole.min, pos2(whole.max.x, area.min.y)),
            false => Rect::from_min_max(whole.min, pos2(area.min.x, whole.max.y)),
        };
        p.rect_filled(bar, 0.0, color::PANEL);
        let p = p.with_clip_rect(match across {
            true => Rect::from_min_max(pos2(area.min.x, whole.min.y), bar.max),
            false => Rect::from_min_max(pos2(whole.min.x, area.min.y), bar.max),
        });
        let (from, to, zero) = match across {
            true => (area.min.x, area.max.x, zero.x),
            false => (area.min.y, area.max.y, zero.y),
        };
        let tick = every * points * zoom / 10.0;
        let first = (f64::from(from - zero) / tick).floor() as i64;
        let last = (f64::from(to - zero) / tick).ceil() as i64;
        for n in first..=last {
            let on = zero + (n as f64 * tick) as f32;
            let long = match n.rem_euclid(10) {
                0 => WIDTH,
                5 => 6.0,
                _ => 3.0,
            };
            let (a, b) = match across {
                true => (pos2(on, bar.max.y - long), pos2(on, bar.max.y)),
                false => (pos2(bar.max.x - long, on), pos2(bar.max.x, on)),
            };
            p.line_segment([a, b], line);
            if long == WIDTH {
                let number = number((n / 10) as f64 * every);
                write(&p, across, bar, on, &number, &font, color::TEXT);
            }
        }
        let edge = match across {
            true => [pos2(bar.min.x, bar.max.y), bar.max],
            false => [pos2(bar.max.x, bar.min.y), bar.max],
        };
        p.line_segment(edge, Stroke::new(1.0, color::FIELD_BORDER));
    }
    let corner = Rect::from_min_size(whole.min, vec2(WIDTH, WIDTH));
    p.rect_filled(corner, 0.0, color::PANEL);
}

fn number(v: f64) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

/// Beside its line; on the left, one digit below the other as in Illustrator.
fn write(
    p: &egui::Painter,
    across: bool,
    bar: Rect,
    on: f32,
    text: &str,
    font: &FontId,
    color: Color32,
) {
    if across {
        p.text(
            pos2(on + 2.0, bar.min.y),
            Align2::LEFT_TOP,
            text,
            font.clone(),
            color,
        );
        return;
    }
    let mut y = on + 1.0;
    for digit in text.chars() {
        p.text(
            pos2(bar.min.x + 2.0, y),
            Align2::LEFT_TOP,
            digit,
            font.clone(),
            color,
        );
        y += 8.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_far_enough_apart_at_any_zoom() {
        for (points, steps) in ["pt", "mm", "in", "pc"].map(unit) {
            for zoom in [0.03, 0.2, 0.6667, 1.0, 3.0, 64.0, 640.0] {
                let long = points * zoom;
                let every = step(long, steps);
                assert!(
                    every * long >= APART && every * long < APART * 5.1,
                    "{zoom}: {every}"
                );
            }
        }
        assert_eq!(step(1.0, unit("pt").1), 50.0);
        assert_eq!([0.1, 100.0, -0.0].map(number), ["0.1", "100", "0"]);
    }
}

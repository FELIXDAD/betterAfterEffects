//! A bar that says which part of something is seen: its ends zoom, its middle moves it. Under
//! the ruler of a monitor, below and beside the tracks of a timeline. And how a ruler of time is
//! divided.

use bae_ui::theme::color as colors;
use egui::{CursorIcon, Id, Rect, Sense, Stroke, Ui, pos2};

/// The part that is seen, from 0 to 1.
pub type Seen = (f32, f32);

/// What is held, where it was taken hold of, and what was seen then.
#[derive(Clone, Copy)]
struct Held {
    grab: Grab,
    at: f32,
    seen: Seen,
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    From,
    To,
    Whole,
}

/// Along the longer side of `row`. What is to be seen now, when that changed; never less than
/// `least` of it. A double-click shows all of it.
pub fn rail(ui: &Ui, id: Id, row: Rect, seen: Seen, least: f32) -> Option<Seen> {
    let down = row.height() > row.width();
    let axis = usize::from(down);
    let (start, long) = (row.min[axis], row.size()[axis].max(1.0));
    let half = row.size()[1 - axis] / 2.0;
    let r = ui.interact(row.expand(1.0), id, Sense::click_and_drag());
    // (As they are drawn: there is always room for both ends.)
    let [a, b] = [seen.0, seen.1].map(|part| start + long * part);
    let a = a.min(start + long - 4.0 * half);
    let ends = [a, b.max(a + 4.0 * half)];
    let mut new = None;
    match r
        .interact_pointer_pos()
        .filter(|_| r.is_pointer_button_down_on())
    {
        Some(at) => {
            let at = at[axis];
            let held = ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(id, || {
                    let far = ends.map(|end| (at - end).abs());
                    let grab = match far {
                        [a, b] if a.min(b) > 1.9 * half => Grab::Whole,
                        [a, b] if a <= b => Grab::From,
                        _ => Grab::To,
                    };
                    Held { grab, at, seen }
                })
            });
            let by = (at - held.at) / long;
            let (from, to) = held.seen;
            let next = match held.grab {
                Grab::From => ((from + by).clamp(0.0, (to - least).max(0.0)), to),
                Grab::To => (from, (to + by).clamp((from + least).min(1.0), 1.0)),
                Grab::Whole => {
                    let by = by.clamp(-from, 1.0 - to);
                    (from + by, to + by)
                }
            };
            new = (next != seen).then_some(next);
        }
        None => ui.data_mut(|d| d.remove::<Held>(id)),
    }
    if bae_ui::clicks::double_clicked(&r) {
        new = Some((0.0, 1.0));
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(match down {
            true => CursorIcon::ResizeVertical,
            false => CursorIcon::ResizeHorizontal,
        });
    }
    let p = ui.painter();
    let across = row.center()[1 - axis];
    let [a, b] = ends;
    let place = |along: f32, beside: f32| match down {
        true => pos2(across + beside, along),
        false => pos2(along, across + beside),
    };
    let body = Rect::from_two_pos(place(a, -3.0), place(b, 3.0));
    p.rect_filled(body, 3.0, colors::BUTTON_ON);
    for along in [a + half, b - half] {
        let at = place(along, 0.0);
        p.circle_filled(at, half - 0.5, colors::PANEL);
        p.circle_stroke(at, half - 1.5, Stroke::new(1.5, colors::TEXT_DIM));
    }
    new
}

/// A step of the ruler, in frames, that is at least `least` points wide, and how many
/// smaller ones are in it.
pub fn step(frame: f64, second: i64, least: f64) -> (i64, i64) {
    let nice = [1, 2, 5, 10].map(|n| (n, 1));
    let of_seconds = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600].map(|n| (n * second, 5));
    let all = nice
        .into_iter()
        .filter(|(n, _)| *n < second)
        .chain(of_seconds);
    let mut all = all.filter(|(n, _)| *n as f64 * frame >= least);
    all.next().unwrap_or((7200 * second, 4))
}

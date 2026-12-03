//! Double-clicks counted the way the system counts them.
//!
//! egui calls a click a triple-click whenever it comes within twice the
//! double-click time of the click before last, and
//! [`egui::Response::double_clicked`] wants a count of exactly two. So
//! "click to select, then double-click to open" within about a second
//! (Windows' 500 ms twice) opened nothing. Windows and macOS count
//! differently: a click within the double-click time and distance of the
//! *previous* click adds one, anything else starts again at one (Windows
//! also starts again after a double-click, as `WM_LBUTTONDBLCLK` does).
//!
//! Use [`double_clicked`] instead of `Response::double_clicked` everywhere;
//! the shell sets the system's interval and distance with [`configure`].

// The one place egui's own count is read: as a fallback and in the tests.
#![allow(clippy::disallowed_methods)]

use egui::{Context, Event, PointerButton, Pos2, RawInput, Response, Vec2};

/// Clicks of one button.
#[derive(Clone, Copy, Debug)]
struct Last {
    time: f64,
    pos: Pos2,
    count: u32,
    /// Keyboard focus on the first press in this sequence.
    focus: Option<egui::Id>,
}

#[derive(Clone, Copy, Debug)]
struct Press {
    time: f64,
    pos: Pos2,
    moved_too_far: bool,
    focus: Option<egui::Id>,
}

/// The egui plugin that counts clicks from the raw input of each pass.
#[derive(Default)]
struct Counter {
    /// Double-click distance in physical pixels (None: egui's click distance).
    distance_px: Option<f32>,
    press: [Option<Press>; 5],
    last: [Option<Last>; 5],
    /// Clicks released in the current pass: (button, count).
    this_pass: Vec<(PointerButton, u32)>,
}

fn index(button: PointerButton) -> usize {
    match button {
        PointerButton::Primary => 0,
        PointerButton::Secondary => 1,
        PointerButton::Middle => 2,
        PointerButton::Extra1 => 3,
        PointerButton::Extra2 => 4,
    }
}

impl Counter {
    fn input(&mut self, ctx: &Context, input: &RawInput) {
        // The pass time as egui computes it (its clock, so seeds agree).
        let time = input
            .time
            .unwrap_or_else(|| ctx.input(|i| i.time) + f64::from(input.predicted_dt));
        self.this_pass.clear();
        let (interval, click_dist, click_duration) = ctx.options(|o| {
            (
                o.input_options.max_double_click_delay,
                o.input_options.max_click_dist,
                o.input_options.max_click_duration,
            )
        });
        let distance = self
            .distance_px
            .map_or(click_dist, |px| px / ctx.pixels_per_point().max(0.1));
        for event in &input.events {
            match *event {
                Event::PointerMoved(pos) => {
                    for press in self.press.iter_mut().flatten() {
                        press.moved_too_far |= press.pos.distance(pos) > click_dist;
                    }
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } => {
                    self.press[index(button)] = Some(Press {
                        time,
                        pos,
                        moved_too_far: false,
                        focus: ctx.memory(|m| m.focused()),
                    });
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    ..
                } => {
                    let Some(press) = self.press[index(button)].take() else {
                        tracing::debug!(target: "bae::clicks", "{button:?} up at {pos:?}: no press");
                        continue;
                    };
                    if press.moved_too_far
                        || press.pos.distance(pos) > click_dist
                        || time - press.time >= click_duration
                    {
                        tracing::debug!(
                            target: "bae::clicks",
                            "{button:?} up at {pos:?}: no click (moved {}, {:.2} pt, held {:.0} ms)",
                            press.moved_too_far,
                            press.pos.distance(pos),
                            (time - press.time) * 1e3
                        );
                        continue;
                    }
                    let last = &mut self.last[index(button)];
                    let count = match *last {
                        Some(l)
                            if time - l.time < interval
                                && within(l.pos - pos, distance)
                                && !(cfg!(windows) && l.count >= 2) =>
                        {
                            l.count + 1
                        }
                        _ => 1,
                    };
                    tracing::debug!(
                        target: "bae::clicks",
                        "{button:?} click {count} at {pos:?}, {:?} ms after the last, {:?} away \
                         (limits {:.0} ms, {distance:.2} pt)",
                        last.map(|l| ((time - l.time) * 1e3).round()),
                        last.map(|l| l.pos - pos),
                        interval * 1e3
                    );
                    let focus = if count == 1 {
                        press.focus
                    } else {
                        last.and_then(|l| l.focus)
                    };
                    *last = Some(Last {
                        time,
                        pos,
                        count,
                        focus,
                    });
                    self.this_pass.push((button, count));
                }
                Event::PointerGone => self.press = [None; 5],
                _ => {}
            }
        }
    }
}

/// Windows' double-click rectangle is a box, not a circle.
fn within(d: Vec2, distance: f32) -> bool {
    d.x.abs() <= distance && d.y.abs() <= distance
}

impl egui::Plugin for Counter {
    fn debug_name(&self) -> &'static str {
        "bae.clicks"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.input(ctx, input);
    }
}

/// Counts clicks in `ctx` from now on (`theme::apply` starts it);
/// `distance_px` is the system's double-click distance in physical pixels
/// (half of Windows' `SM_CXDOUBLECLK`), `None` for egui's click distance.
/// The interval is `InputOptions::max_double_click_delay`.
pub fn configure(ctx: &Context, distance_px: Option<f32>) {
    ctx.add_plugin(Counter::default());
    ctx.with_plugin::<Counter, _>(|c| c.distance_px = distance_px);
}

/// Was `button` double-clicked (anywhere) in this pass?
pub fn button_double_clicked(ctx: &Context, button: PointerButton) -> bool {
    let counted = ctx.with_plugin::<Counter, _>(|c| {
        c.this_pass
            .iter()
            .rev()
            .find(|(b, _)| *b == button)
            .map(|&(_, n)| n)
    });
    match counted {
        Some(count) => count == Some(2),
        None => {
            // A context nobody configured (a test harness): start counting
            // with this pass's click, and take egui's answer for it.
            let focus = ctx.memory(|m| m.focused());
            let (seed, double) = ctx.input(|i| {
                let double = i.pointer.button_double_clicked(button);
                let seed = i
                    .pointer
                    .button_clicked(button)
                    .then(|| i.pointer.interact_pos())
                    .flatten()
                    .map(|pos| Last {
                        time: i.time,
                        pos,
                        count: if double { 2 } else { 1 },
                        focus,
                    });
                (seed, double)
            });
            ctx.add_plugin(Counter::default());
            ctx.with_plugin::<Counter, _>(|c| c.last[index(button)] = seed);
            double
        }
    }
}

/// The keyboard focus before the first press and the position of the second
/// release. A widget may already have lost focus or disappeared on click one.
pub fn primary_double_click(ctx: &Context) -> Option<(Option<egui::Id>, Pos2)> {
    if !button_double_clicked(ctx, PointerButton::Primary) {
        return None;
    }
    let last = ctx.with_plugin::<Counter, _>(|c| c.last[index(PointerButton::Primary)])??;
    Some((last.focus, last.pos))
}

/// Was `response` double-clicked with the primary button in this pass?
pub fn double_clicked(response: &Response) -> bool {
    double_clicked_by(response, PointerButton::Primary)
}

/// Was `response` double-clicked with `button` in this pass?
pub fn double_clicked_by(response: &Response, button: PointerButton) -> bool {
    response.clicked_by(button) && button_double_clicked(&response.ctx, button)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn click(ctx: &Context, time: f64, pos: Pos2) -> (bool, bool) {
        let mut input = RawInput {
            time: Some(time),
            ..RawInput::default()
        };
        for pressed in [true, false] {
            input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        ctx.begin_pass(input);
        let ours = button_double_clicked(ctx, PointerButton::Primary);
        let egui_double = ctx.input(|i| i.pointer.button_double_clicked(PointerButton::Primary));
        ctx.end_pass().drop_without_applying_deltas();
        (ours, egui_double)
    }

    #[test]
    fn select_then_double_click_is_a_double_click() {
        let ctx = Context::default();
        ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.5);
        configure(&ctx, None);
        let at = pos2(40.0, 40.0);
        // Click to select, then double-click 0.6 s later (each click 0.25 s apart).
        assert!(!click(&ctx, 1.0, at).0);
        assert!(!click(&ctx, 1.6, at).0);
        let (ours, egui_double) = click(&ctx, 1.85, at);
        assert!(ours);
        assert!(!egui_double, "egui calls this a triple-click");
        // Slow: 0.45 s apart (inside Windows' 500 ms).
        assert!(!click(&ctx, 5.0, at).0);
        assert!(click(&ctx, 5.45, at).0);
        // Too slow or too far: no double-click.
        assert!(!click(&ctx, 9.0, at).0);
        assert!(!click(&ctx, 9.6, at).0);
        assert!(!click(&ctx, 12.0, at).0);
        assert!(!click(&ctx, 12.2, pos2(80.0, 40.0)).0);
    }

    #[test]
    fn an_unconfigured_context_starts_counting_at_its_first_click() {
        let ctx = Context::default();
        ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.5);
        let at = pos2(40.0, 40.0);
        assert!(!click(&ctx, 1.0, at).0);
        assert!(click(&ctx, 1.3, at).0);
        assert!(!click(&ctx, 3.0, at).0);
        assert!(!click(&ctx, 3.6, at).0);
        assert!(click(&ctx, 3.85, at).0);
    }

    #[test]
    fn distance_follows_the_system() {
        let ctx = Context::default();
        ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.5);
        // Windows' default rectangle: 4 px, so 2 px either way.
        configure(&ctx, Some(2.0));
        assert!(!click(&ctx, 1.0, pos2(40.0, 40.0)).0);
        assert!(!click(&ctx, 1.2, pos2(43.0, 40.0)).0);
        assert!(click(&ctx, 1.4, pos2(44.0, 41.0)).0);
    }
}

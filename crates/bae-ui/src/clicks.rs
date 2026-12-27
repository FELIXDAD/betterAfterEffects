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
//!
//! # A click that fits in one pass
//!
//! What happens during a UI pass arrives together in the next one. When a
//! pass takes longer than a click (a heavy comp playing, a large project
//! arriving from the others, a tap on a trackpad or tablet), a press and its
//! release arrive in the same pass: egui then never says the button is down,
//! and the pointer is where it went afterwards. Whatever starts at the press
//! (the Timeline's switches, the Type tool, every drag) missed such a click
//! entirely, while plain buttons went on working. With [`split_passes`] a
//! pass gets one button event at most, with the pointer where it happened;
//! what follows it comes in the next pass, asked for at once.
//!
//! The same goes for a quick stroke: the press in one pass, all of the way and
//! the release in the next is neither a click nor a drag to egui, and the
//! stroke was gone. Its release waits for a pass of its own, so that there is
//! one with the button down and the pointer away from where it was pressed.
//! That pass has the way in its events: [`passed`].

// The one place egui's own count is read: as a fallback and in the tests.
#![allow(clippy::disallowed_methods)]

use egui::{
    Context, Event, PointerButton, Pos2, RawInput, Response, Vec2, ViewportId, ViewportIdMap,
};

/// Clicks of one button.
#[derive(Clone, Copy, Debug)]
struct Last {
    time: f64,
    pos: Pos2,
    count: u32,
    /// Clicks in a row on every platform (Windows' `count` starts again
    /// after a double-click).
    run: u32,
}

#[derive(Clone, Copy, Debug)]
struct Press {
    time: f64,
    pos: Pos2,
    moved_too_far: bool,
}

/// The egui plugin that counts clicks from the raw input of each pass.
#[derive(Default)]
struct Counter {
    /// Double-click distance in physical pixels (None: egui's click distance).
    distance_px: Option<f32>,
    /// One button event per pass ([`split_passes`]).
    split: bool,
    /// The click duration limit set aside for a pass ([`Counter::pace`]).
    click_duration: Option<f64>,
    /// Each window's own (a floating window's pass runs inside the main one).
    views: ViewportIdMap<Buttons>,
}

/// The mouse buttons in one viewport.
#[derive(Default)]
struct Buttons {
    press: [Option<Press>; 5],
    last: [Option<Last>; 5],
    /// Clicks released in the current pass: (button, count, run).
    this_pass: Vec<(PointerButton, u32, u32)>,
    /// Events kept for the next pass ([`split_passes`]), and when they came.
    held: Vec<Event>,
    held_since: f64,
    /// The button pressed in the pass before.
    just_pressed: Option<PointerButton>,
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

impl Buttons {
    /// Whether `events` end with the release of a button that left the place it
    /// was pressed at only in them: no pass has seen it dragged.
    fn ends_unseen_drag(&self, events: &[Event], click_dist: f32) -> bool {
        let Some((
            Event::PointerButton {
                button,
                pressed: false,
                ..
            },
            way,
        )) = events.split_last()
        else {
            return false;
        };
        let press = self.press[index(*button)].filter(|p| !p.moved_too_far);
        press.is_some_and(|press| {
            way.iter()
                .any(|e| matches!(e, Event::PointerMoved(p) if press.pos.distance(*p) > click_dist))
        })
    }
}

impl Counter {
    /// Keeps `input`, of a pass at `now`, to one button event
    /// ([`split_passes`]). Returns when that one came: two clicks waiting for
    /// slow passes are as close together as they were made.
    fn pace(&mut self, ctx: &Context, input: &mut RawInput, now: f64) -> f64 {
        let viewport = input.viewport_id;
        let click_dist = ctx.options(|o| o.input_options.max_click_dist);
        let view = self.views.entry(viewport).or_default();
        let mut events = std::mem::take(&mut view.held);
        let waited = events.len();
        events.append(&mut input.events);
        let at = events
            .iter()
            .position(|e| matches!(e, Event::PointerButton { .. }));
        let came = |at: usize, since: f64| if at < waited { since } else { now };
        let whole_way = at.filter(|&at| view.ends_unseen_drag(&events[..=at], click_dist));
        let time = match whole_way {
            Some(_) => now,
            None => at.map_or(now, |at| came(at, view.held_since)),
        };
        if let Some(next) = whole_way.or(at.map(|at| at + 1))
            && next < events.len()
        {
            view.held_since = came(next, view.held_since);
            view.held = events.split_off(next);
            ctx.request_repaint_of(viewport);
        }
        let before = view.just_pressed.take();
        let released = match events.last() {
            Some(&Event::PointerButton {
                button, pressed, ..
            }) => {
                view.just_pressed = pressed.then_some(button);
                (!pressed).then_some(button)
            }
            _ => None,
        };
        input.events = events;
        // Released in the pass right after its press: nobody held it, however
        // long that pass took. egui measures from pass to pass and would call
        // it a drag.
        if let Some(limit) = self.click_duration.take() {
            ctx.options_mut(|o| o.input_options.max_click_duration = limit);
        }
        if released.is_some() && released == before {
            self.click_duration = Some(ctx.options_mut(|o| {
                std::mem::replace(&mut o.input_options.max_click_duration, f64::INFINITY)
            }));
        }
        time
    }

    /// Counts the clicks of a pass whose button events came at `time`.
    fn input(&mut self, ctx: &Context, input: &RawInput, time: f64) {
        let view = self.views.entry(input.viewport_id).or_default();
        view.this_pass.clear();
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
                    for press in view.press.iter_mut().flatten() {
                        press.moved_too_far |= press.pos.distance(pos) > click_dist;
                    }
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } => {
                    view.press[index(button)] = Some(Press {
                        time,
                        pos,
                        moved_too_far: false,
                    });
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    ..
                } => {
                    let Some(press) = view.press[index(button)].take() else {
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
                    let last = &mut view.last[index(button)];
                    let near =
                        last.filter(|l| time - l.time < interval && within(l.pos - pos, distance));
                    let count = match near {
                        Some(l) if !(cfg!(windows) && l.count >= 2) => l.count + 1,
                        _ => 1,
                    };
                    let run = near.map_or(1, |l| l.run + 1);
                    tracing::debug!(
                        target: "bae::clicks",
                        "{button:?} click {count} at {pos:?}, {:?} ms after the last, {:?} away \
                         (limits {:.0} ms, {distance:.2} pt)",
                        last.map(|l| ((time - l.time) * 1e3).round()),
                        last.map(|l| l.pos - pos),
                        interval * 1e3
                    );
                    *last = Some(Last {
                        time,
                        pos,
                        count,
                        run,
                    });
                    view.this_pass.push((button, count, run));
                }
                Event::PointerGone => view.press = [None; 5],
                _ => {}
            }
        }
    }

    /// The count and run of the click of `button` released in the current
    /// pass of `viewport`.
    fn released(&self, viewport: ViewportId, button: PointerButton) -> Option<(u32, u32)> {
        let clicks = &self.views.get(&viewport)?.this_pass;
        let click = clicks.iter().rev().find(|(b, ..)| *b == button)?;
        Some((click.1, click.2))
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
        // The pass time as egui computes it (its clock, so seeds agree).
        let now = input
            .time
            .unwrap_or_else(|| ctx.input(|i| i.time) + f64::from(input.predicted_dt));
        let time = if self.split {
            self.pace(ctx, input, now)
        } else {
            now
        };
        self.input(ctx, input, time);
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

/// From now on every pass of `ctx` gets one button event at most (see the
/// module documentation). The window's shell turns it on; a test that sends a
/// whole click in one pass and looks at that pass leaves it off.
pub fn split_passes(ctx: &Context) {
    ctx.add_plugin(Counter::default());
    ctx.with_plugin::<Counter, _>(|c| c.split = true);
}

/// Where the pointer went in this pass with `button` down, in order: a slow
/// pass has a good part of a stroke in it, and egui says only where it ends.
/// Empty where it did not move.
pub fn passed(ctx: &Context, button: PointerButton) -> Vec<Pos2> {
    ctx.input(|i| {
        let change = |e: &Event| match *e {
            Event::PointerButton {
                button: b,
                pressed,
                pos,
                ..
            } if b == button => Some((pressed, pos)),
            _ => None,
        };
        let first = i.events.iter().find_map(change);
        let mut down = first.map_or(i.pointer.button_down(button), |(pressed, _)| !pressed);
        let mut way = Vec::new();
        for event in &i.events {
            if let Some((pressed, pos)) = change(event) {
                if pressed {
                    way.clear();
                }
                down = pressed;
                way.push(pos);
            } else if let Event::PointerMoved(pos) = event
                && down
            {
                way.push(*pos);
            }
        }
        way
    })
}

/// Was `button` double-clicked (anywhere) in this pass?
pub fn button_double_clicked(ctx: &Context, button: PointerButton) -> bool {
    let viewport = ctx.viewport_id();
    let counted =
        ctx.with_plugin::<Counter, _>(|c| c.released(viewport, button).map(|(count, _)| count));
    match counted {
        Some(count) => count == Some(2),
        None => {
            // A context nobody configured (a test harness): start counting
            // with this pass's click, and take egui's answer for it.
            let (seed, double) = ctx.input(|i| {
                let double = i.pointer.button_double_clicked(button);
                let seed = i
                    .pointer
                    .button_clicked(button)
                    .then(|| i.pointer.interact_pos())
                    .flatten()
                    .map(|pos| {
                        let count = if double { 2 } else { 1 };
                        Last {
                            time: i.time,
                            pos,
                            count,
                            run: count,
                        }
                    });
                (seed, double)
            });
            ctx.add_plugin(Counter::default());
            ctx.with_plugin::<Counter, _>(|c| {
                c.views.entry(viewport).or_default().last[index(button)] = seed;
            });
            double
        }
    }
}

/// How many clicks in a row (each within the double-click time and distance
/// of the one before) the click of `button` released in this pass ends, on
/// every platform; `None` without such a click. Text selects a word, line,
/// paragraph or all by it.
pub fn click_run(ctx: &Context, button: PointerButton) -> Option<u32> {
    let viewport = ctx.viewport_id();
    let run = ctx.with_plugin::<Counter, _>(|c| c.released(viewport, button).map(|(_, run)| run));
    if run.is_none() {
        ctx.add_plugin(Counter::default());
    }
    run.flatten()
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

    /// A whole click, or two, in the events of one pass: the button is down
    /// for a pass, the pointer is where the click was, the click counts, and
    /// what came after it is not lost.
    #[test]
    fn a_click_in_one_pass_is_seen_pressed_then_released() {
        let ctx = Context::default();
        configure(&ctx, None);
        split_passes(&ctx);
        let at = pos2(40.0, 40.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut events = vec![
            Event::PointerMoved(at),
            button(true),
            button(false),
            button(true),
            button(false),
            Event::PointerMoved(pos2(300.0, 200.0)),
            Event::Text("a".into()),
        ];
        let mut time = 1.0;
        let (mut seen, mut doubles) = (Vec::new(), Vec::new());
        for _ in 0..6 {
            let input = RawInput {
                time: Some(time),
                events: std::mem::take(&mut events),
                ..RawInput::default()
            };
            // Slow: longer than egui's longest click.
            time += 1.0;
            ctx.begin_pass(input);
            seen.push(ctx.input(|i| {
                (
                    i.pointer.primary_down(),
                    i.pointer.primary_clicked(),
                    i.pointer.interact_pos(),
                    i.events.iter().any(|e| matches!(e, Event::Text(_))),
                )
            }));
            doubles.push(button_double_clicked(&ctx, PointerButton::Primary));
            ctx.end_pass().drop_without_applying_deltas();
        }
        let away = Some(pos2(300.0, 200.0));
        assert_eq!(
            seen,
            [
                (true, false, Some(at), false),
                (false, true, Some(at), false),
                (true, false, Some(at), false),
                (false, true, Some(at), false),
                (false, false, away, true),
                (false, false, away, false),
            ]
        );
        // Made together, however slowly they were taken in.
        assert_eq!(doubles, [false, false, false, true, false, false]);
        // Held on purpose, passes going by: not a click, as before.
        let mut clicked = false;
        for events in [vec![button(true)], vec![], vec![button(false)]] {
            let input = RawInput {
                time: Some(time),
                events,
                ..RawInput::default()
            };
            time += 1.0;
            ctx.begin_pass(input);
            clicked |= ctx.input(|i| i.pointer.primary_clicked());
            ctx.end_pass().drop_without_applying_deltas();
        }
        assert!(!clicked);
    }

    /// A quick stroke that falls into one slow pass, or its way and its end
    /// that do: there is a pass with the button down away from the press, with
    /// every place it passed, and the release comes after.
    #[test]
    fn a_stroke_in_one_pass_is_a_drag_with_all_of_its_way() {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let [a, b, c] = [pos2(40.0, 40.0), pos2(80.0, 45.0), pos2(90.0, 90.0)];
        let to = Event::PointerMoved;
        for passes in [
            vec![vec![to(a), button(a, true), to(b), to(c), button(c, false)]],
            vec![
                vec![to(a), button(a, true)],
                vec![to(b), to(c), button(c, false)],
            ],
        ] {
            let ctx = Context::default();
            configure(&ctx, None);
            split_passes(&ctx);
            let mut passes = passes.into_iter();
            let mut time = 1.0;
            let mut seen = Vec::new();
            for _ in 0..4 {
                let input = RawInput {
                    time: Some(time),
                    events: passes.next().unwrap_or_default(),
                    ..RawInput::default()
                };
                time += 0.5;
                ctx.begin_pass(input);
                seen.push((
                    ctx.input(|i| i.pointer.primary_down()),
                    ctx.input(|i| i.pointer.primary_clicked()),
                    passed(&ctx, PointerButton::Primary),
                ));
                ctx.end_pass().drop_without_applying_deltas();
            }
            assert_eq!(
                seen,
                [
                    (true, false, vec![a]),
                    (true, false, vec![b, c]),
                    (false, false, vec![c]),
                    (false, false, vec![]),
                ]
            );
        }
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

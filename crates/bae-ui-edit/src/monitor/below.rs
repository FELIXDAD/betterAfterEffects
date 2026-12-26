//! What is below the picture of a monitor: the time, how large and how fine it is, a ruler with
//! a bar that zooms it, and the buttons. Where it all is was measured
//! (`docs/reference/pr/interaction`), in points from the edges.

use bae_edit::Timeline;
use bae_model::Time;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color as colors};
use bae_ui::widgets::list_dropdown;
use bae_ui::{Invocation, tr};
use egui::{Align2, Color32, CursorIcon, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::habits::{Button, Face, Mark};
use crate::session::{Deck, EditSession};
use crate::timecode::timecode;

pub(super) const HEIGHT: f32 = 134.0;
/// The middle of each row, up from the lower edge.
const INFO: f32 = 107.0;
const RULER: f32 = 78.0;
const BAR: f32 = 50.0;
const BUTTONS: f32 = 26.0;
/// What the ruler leaves free on the left and on the right.
const LEFT: f32 = 22.0;
const RIGHT: f32 = 14.0;

/// Of the picture, in percent; 0: as large as fits.
const ZOOMS: [u32; 9] = [0, 10, 25, 50, 75, 100, 150, 200, 400];
/// Every how many pixels one is drawn, and what that is called.
const STEPS: [(u32, &str); 5] = [
    (1, "Full"),
    (2, "1/2"),
    (4, "1/4"),
    (8, "1/8"),
    (16, "1/16"),
];

pub(super) struct Below {
    zoom: usize,
    step: usize,
    /// The part of the time that the ruler shows, from 0 to 1, and which end of it is held.
    seen: (f32, f32),
    held: Option<Grab>,
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    From,
    To,
    Whole,
}

impl Default for Below {
    fn default() -> Self {
        Below {
            zoom: 0,
            step: 0,
            seen: (0.0, 1.0),
            held: None,
        }
    }
}

/// How far apart the buttons are, and how much a space is.
const PITCH: f32 = 32.0;
const SPACE: f32 = 17.0;

/// Those in the middle stay when there is no room for all of them.
const MIDDLE: f32 = 70.0;

impl Below {
    pub fn zoom(&self) -> u32 {
        ZOOMS[self.zoom]
    }

    pub fn step(&self) -> u32 {
        STEPS[self.step].0
    }

    /// The button that was pressed.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        session: &mut EditSession,
        t: Option<&Timeline>,
        area: Rect,
        late: u32,
    ) -> Option<Invocation> {
        let row = |up: f32, high: f32| {
            let y = area.bottom() - up;
            Rect::from_x_y_ranges(area.x_range(), y - high / 2.0..=y + high / 2.0)
        };
        self.info(ui, session, t, row(INFO, 24.0), late);
        let along = |r: Rect| {
            r.with_min_x(area.left() + LEFT)
                .with_max_x(area.right() - RIGHT)
        };
        if let Some(t) = t {
            self.ruler(ui, session, t, along(row(RULER, 18.0)));
            self.bar(ui, along(row(BAR, 13.0)));
        }
        row_of_buttons(ui, session, along(row(BUTTONS, 26.0)))
    }

    /// The time, how large and how fine the picture is, how long the marked part is.
    fn info(
        &mut self,
        ui: &mut Ui,
        session: &EditSession,
        t: Option<&Timeline>,
        row: Rect,
        late: u32,
    ) {
        let y = row.center().y;
        let font = egui::FontId::proportional(13.0);
        let (mut now, mut long) = (String::new(), String::new());
        if let Some(t) = t {
            let rate = t.sequence.frame_rate;
            now = timecode(rate, session.playhead() + t.sequence.start_timecode);
            let marked = session.marked().map(|m| m.end - m.start);
            long = timecode(rate, marked.unwrap_or_default());
        }
        let p = ui.painter().with_clip_rect(row);
        let left = pos2(row.left() + 30.0, y);
        p.text(left, Align2::LEFT_CENTER, now, font.clone(), colors::ACCENT);

        let zoom =
            Rect::from_x_y_ranges(row.left() + 129.0..=row.left() + 224.0, y - 12.0..=y + 12.0);
        let from = (row.right() - 239.0).max(zoom.right() + 10.0);
        let step = Rect::from_x_y_ranges(from..=from + 86.0, zoom.y_range());
        let names = ZOOMS.map(|z| match z {
            0 => tr("Fit").to_owned(),
            z => format!("{z}%"),
        });
        let mut dropdown = |place: Rect, name: &str, items: &[Option<String>], at: usize, label| {
            let at_place = egui::UiBuilder::new().max_rect(place);
            let shown = items[at].clone().unwrap_or_default();
            ui.scope_builder(at_place, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(row));
                let id = ui.id().with(name);
                list_dropdown(ui, id, &shown, Some(at), items, place.width(), tr(label))
            })
            .inner
            .unwrap_or(at)
        };
        self.zoom = dropdown(
            zoom,
            "zoom",
            &names.map(Some),
            self.zoom,
            "Select Zoom Level",
        );
        let names = STEPS.map(|(_, name)| Some(tr(name).to_owned()));
        self.step = dropdown(step, "step", &names, self.step, "Playback Resolution");

        // Only where they do not lie over the others.
        let end = row.right() - 35.0;
        if end - 80.0 > step.right() + 24.0 {
            let p = ui.painter();
            let wrench = Rect::from_center_size(pos2(row.right() - 131.0, y), vec2(16.0, 16.0));
            icons::paint(p, wrench, Icon::Settings, colors::TEXT_DISABLED);
            let r = ui.interact(wrench, ui.id().with("settings"), Sense::hover());
            r.on_hover_text(format!("{}: {}", tr("Settings"), tr("Not made yet")));
            let right = pos2(end, y);
            p.text(right, Align2::RIGHT_CENTER, long, font, colors::TEXT_DIM);
            // Pictures came too late and were left out.
            if late > 0 {
                let at = pos2(step.left() - 14.0, y);
                let light = Rect::from_center_size(at, vec2(12.0, 12.0));
                p.circle_filled(at, 4.0, Color32::from_rgb(0xe8, 0xb0, 0x30));
                ui.interact(light, ui.id().with("late"), Sense::hover())
                    .on_hover_text(format!("{}: {late}", tr("Dropped Frames")));
            }
        }
        let room = zoom.right() + 10.0..step.left() - 34.0;
        let middle = row.center().x;
        if session.deck == Deck::Source && t.is_some() && room.contains(&(middle - 30.0)) {
            for (off, video) in [(-22.0, true), (10.0, false)] {
                let at = Rect::from_center_size(pos2(middle + off, y), vec2(18.0, 18.0));
                part(ui, session, at, video);
            }
        }
    }

    /// The time: the marked part, and the playhead, which follows the pointer.
    fn ruler(&self, ui: &Ui, session: &mut EditSession, t: &Timeline, row: Rect) {
        let long = t.duration().as_seconds().max(1e-9);
        let (from, to) = self.seen;
        let wide = (to - from).max(1e-6);
        let x = |time: Time| {
            let part = (time.as_seconds() / long) as f32;
            row.left() + row.width() * (part - from) / wide
        };
        let r = ui.interact(row, ui.id().with("ruler"), Sense::click_and_drag());
        if let Some(at) = r
            .interact_pointer_pos()
            .filter(|_| r.is_pointer_button_down_on())
        {
            let part = from + wide * ((at.x - row.left()) / row.width()).clamp(0.0, 1.0);
            let last = t.duration() - t.sequence.frame_rate.frame_duration();
            session.go_to(Time::from_seconds(f64::from(part) * long).min(last));
        }
        let p = ui.painter_at(row.expand2(vec2(7.0, 0.0)));
        if session.marks() != (None, None)
            && let Some(m) = session.marked()
        {
            let marked = Rect::from_x_y_ranges(x(m.start)..=x(m.end), row.y_range());
            p.rect_filled(marked.shrink2(vec2(0.0, 3.0)), 0.0, colors::BUTTON_ON);
        }
        // About every ten points a line, every tenth of them long.
        let rate = t.sequence.frame_rate;
        let frame = rate.frame_duration().as_seconds() / long * f64::from(row.width() / wide);
        let steps = [
            1_i64, 2, 5, 10, 25, 50, 125, 250, 500, 1500, 3000, 7500, 15_000, 45_000,
        ];
        let every = steps.into_iter().find(|n| *n as f64 * frame >= 8.0);
        let every = every.unwrap_or(90_000);
        let first = (f64::from(from) * long * rate.as_f64()) as i64 / every;
        let line = Stroke::new(1.0, colors::TEXT_DISABLED);
        for n in first.. {
            let at = x(rate.frame_to_time(n * every));
            if at > row.right() || n - first > 4000 {
                break;
            }
            let high = if n % 10 == 0 { 7.0 } else { 3.0 };
            if at >= row.left() {
                p.vline(at, row.bottom() - high..=row.bottom(), line);
            }
        }
        let at = x(session.playhead());
        if (row.left() - 1.0..=row.right() + 1.0).contains(&at) {
            let head = vec![
                pos2(at - 5.5, row.top() + 2.0),
                pos2(at + 5.5, row.top() + 2.0),
                pos2(at + 5.5, row.bottom() - 7.0),
                pos2(at, row.bottom() - 2.0),
                pos2(at - 5.5, row.bottom() - 7.0),
            ];
            let head = egui::Shape::convex_polygon(head, colors::PLAYHEAD, Stroke::NONE);
            p.add(head);
        }
    }

    /// Under the ruler: which part of the time that shows. Its ends zoom, its middle moves it.
    fn bar(&mut self, ui: &Ui, row: Rect) {
        let r = ui.interact(
            row.expand(1.0),
            ui.id().with("bar"),
            Sense::click_and_drag(),
        );
        let (from, to) = self.seen;
        let ends = [from, to].map(|part| row.left() + row.width() * part);
        if let Some(at) = r.interact_pointer_pos()
            && r.is_pointer_button_down_on()
        {
            let grab = *self.held.get_or_insert_with(|| {
                let far = ends.map(|end| (at.x - end).abs());
                match far {
                    [a, b] if a.min(b) > row.height() => Grab::Whole,
                    [a, b] if a <= b => Grab::From,
                    _ => Grab::To,
                }
            });
            let by = ui.input(|i| i.pointer.delta().x) / row.width().max(1.0);
            let least = 0.02;
            self.seen = match grab {
                Grab::From => ((from + by).clamp(0.0, to - least), to),
                Grab::To => (from, (to + by).clamp(from + least, 1.0)),
                Grab::Whole => {
                    let by = by.clamp(-from, 1.0 - to);
                    (from + by, to + by)
                }
            };
        } else {
            self.held = None;
        }
        if bae_ui::clicks::double_clicked(&r) {
            self.seen = (0.0, 1.0);
        }
        if r.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let p = ui.painter();
        let y = row.center().y;
        let [a, b] = [self.seen.0, self.seen.1].map(|part| row.left() + row.width() * part);
        let high = row.height() / 2.0;
        let body = Rect::from_x_y_ranges(a..=b.max(a + 2.0 * high), y - 3.0..=y + 3.0);
        p.rect_filled(body, 3.0, colors::BUTTON_ON);
        for x in [body.left() + high, body.right() - high] {
            p.circle_filled(pos2(x, y), high - 0.5, colors::PANEL);
            p.circle_stroke(pos2(x, y), high - 1.5, Stroke::new(1.5, colors::TEXT_DIM));
        }
    }
}

/// Only the picture or only the sound of what the source monitor shows, to be dragged.
#[derive(Clone, Debug)]
pub(crate) struct PartDrag {
    pub item: bae_model::PrimPath,
    pub video: bool,
}

fn part(ui: &Ui, session: &EditSession, at: Rect, video: bool) {
    let Some(item) = session.active.clone() else {
        return;
    };
    let title = match video {
        true => "Drag Video Only",
        false => "Drag Audio Only",
    };
    let r = ui.interact(at, ui.id().with(title), Sense::drag());
    let color = match r.hovered() {
        true => colors::TEXT_STRONG,
        false => colors::ICON,
    };
    let p = ui.painter();
    let c = at.center();
    if video {
        icons::paint(p, at.shrink(1.0), Icon::FilmStrip, color);
    } else {
        for (i, high) in [2.0, 6.0, 9.0, 4.0, 7.0, 2.0].into_iter().enumerate() {
            let x = c.x - 6.5 + 2.6 * i as f32;
            let y = c.y - high / 2.0..=c.y + high / 2.0;
            p.vline(x, y, Stroke::new(1.4, color));
        }
    }
    bae_ui::drag::source(
        &r,
        || bae_ui::drag::Ghost::of(&r, 1),
        || PartDrag { item, video },
    );
    r.on_hover_text(tr(title));
}

/// The buttons there are and how far each is from the middle, where the one that plays is.
fn placed(session: &EditSession) -> Vec<(f32, &'static Button)> {
    let habits = session.habits;
    let row = match session.deck {
        Deck::Program => habits.under.0,
        Deck::Source => habits.under.1,
    };
    let (mut at, mut middle) = (0.0, None);
    let mut out = Vec::new();
    for id in row {
        let Some(button) = habits.buttons.iter().find(|b| b.id == *id) else {
            at += SPACE;
            continue;
        };
        if button.face == Face::Icon(Icon::Play) {
            middle = Some(at);
        }
        out.push((at, button));
        at += PITCH;
    }
    let middle = middle.unwrap_or((at - PITCH) / 2.0);
    out.into_iter().map(|(at, b)| (at - middle, b)).collect()
}

fn invocation(button: &Button) -> Option<Invocation> {
    let (id, params) = button.does?;
    Some(Invocation::with_params(id, crate::habits::params(params)))
}

/// What it says when the pointer rests on it.
fn hint(button: &Button) -> String {
    match button.does {
        Some(_) => tr(button.title).to_owned(),
        None => format!("{}: {}", tr(button.title), tr("Not made yet")),
    }
}

/// The button that was pressed.
fn row_of_buttons(ui: &mut Ui, session: &EditSession, row: Rect) -> Option<Invocation> {
    let middle = row.center();
    let all = placed(session);
    let widest = all.iter().map(|(at, _)| at.abs()).fold(0.0, f32::max);
    // (The last ones on the right are always there.)
    let narrow = widest + 60.0 > row.width() / 2.0;
    let mut pressed = None;
    let (shown, hidden): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|(at, _)| !narrow || at.abs() < MIDDLE);
    for (at, b) in shown {
        let cell = Rect::from_center_size(pos2(middle.x + at, middle.y), vec2(30.0, 26.0));
        let r = ui.interact(cell, ui.id().with(b.id), Sense::click());
        let on = b.id == "loop" && session.repeat;
        let made = b.does.is_some();
        r.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                made && ui.is_enabled(),
                tr(b.title),
            )
        });
        let p = ui.painter();
        if (r.hovered() && made) || on {
            let back = if on { colors::BUTTON_ON } else { colors::HOVER };
            p.rect_filled(cell, 3.0, back);
        }
        let color = if made {
            colors::ICON
        } else {
            colors::TEXT_DISABLED
        };
        let face = match b.face {
            Face::Icon(Icon::Play) if session.plays().is_some() => Face::Icon(Icon::Stop),
            face => face,
        };
        draw(p, cell, face, color);
        if r.on_hover_text(hint(b)).clicked() {
            pressed = invocation(b);
        }
    }
    let cell = |from_right: f32| {
        let at = pos2(row.right() + RIGHT - from_right, middle.y);
        Rect::from_center_size(at, vec2(18.0, 20.0))
    };
    if narrow {
        let place = egui::UiBuilder::new().max_rect(cell(52.0));
        ui.scope_builder(place, |ui| {
            let menu = bae_ui::widgets::menu_button(ui, "»", |ui| {
                for (_, b) in hidden {
                    let line = ui.add_enabled(b.does.is_some(), egui::Button::new(tr(b.title)));
                    if line.clicked() {
                        pressed = invocation(b);
                        ui.close();
                    }
                }
            });
            menu.response.on_hover_text(tr("More"));
        });
    }
    let plus = cell(31.0);
    draw(
        ui.painter(),
        plus,
        Face::Icon(Icon::Add),
        colors::TEXT_DISABLED,
    );
    ui.interact(plus, ui.id().with("editor"), Sense::hover())
        .on_hover_text(format!("{}: {}", tr("Button Editor"), tr("Not made yet")));
    pressed
}

fn draw(p: &Painter, cell: Rect, face: Face, color: Color32) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habits::{Monitors, PREMIERE};

    /// As it was measured: where each is, from the one that plays; and every one in the rows is
    /// a button of that monitor, with a name in Chinese.
    #[test]
    fn where_the_buttons_are() {
        let program = EditSession::default();
        let measured = [
            -208.0, -176.7, -143.4, -112.7, -63.4, -31.4, 0.0, 30.7, 63.3, 111.3, 143.3, 175.3,
            207.3, 240.0,
        ];
        let at: Vec<f32> = placed(&program).iter().map(|(at, _)| *at).collect();
        assert_eq!(at.len(), measured.len());
        for (at, measured) in at.iter().zip(measured) {
            assert!((at - measured).abs() < 2.0, "{at} is not {measured}");
        }
        let (_, source) = crate::session::SharedEdit::both();
        let source = source.lock();
        for (session, other) in [(&program, Monitors::Source), (&source, Monitors::Program)] {
            assert!(placed(session).iter().all(|(_, b)| b.of != other));
        }
        bae_ui::i18n::register(PREMIERE.zh);
        for b in PREMIERE.buttons {
            assert!(bae_ui::i18n::has_translation(b.title), "{}", b.title);
        }
    }
}

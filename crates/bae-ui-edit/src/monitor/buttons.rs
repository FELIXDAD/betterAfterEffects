//! The buttons below a monitor and the Button Editor, in which one says which of them there
//! are. What there is to choose from is data ([`crate::habits`]); where it all is was measured
//! (`docs/reference/pr/interaction`).

use bae_ui::dialog::{self, Outcome};
use bae_ui::drag::{self, Ghost};
use bae_ui::icons::Icon;
use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, tr};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::face;
use crate::habits::{Button, Face, Habits};
use crate::session::{Deck, EditSession};

/// How far apart the buttons are, and how much a space is.
const PITCH: f32 = 32.0;
const SPACE: f32 = 17.0;
/// This much of the panel at both of its sides is free of them: the two buttons for more of them
/// are there. What goes beyond is behind the arrows (PR-PROGRAM-MONITOR-104 and 301 to 307).
const SIDES: f32 = 66.0;

/// Of the editor: the first of its buttons from its upper left corner, how far apart they are,
/// and what is below the last row.
const FIRST: Pos2 = pos2(32.67, 51.33);
const APART: egui::Vec2 = vec2(52.0, 36.0);
const REST: f32 = 62.0;

/// The buttons below one monitor, by their ids; an empty one is a space.
pub(super) struct Buttons {
    row: Vec<&'static str>,
    /// While the editor is open: what they were before.
    before: Option<Vec<&'static str>>,
}

/// A button on its way into the row, or in it to another place.
#[derive(Clone, Copy, Debug)]
struct ButtonDrag {
    id: &'static str,
    /// Its place in the row it is from.
    from: Option<usize>,
    deck: Deck,
}

/// Where each is, from the middle, where the one that plays is.
fn placed(habits: &Habits, row: &[&'static str]) -> Vec<(f32, Option<&'static Button>)> {
    let (mut at, mut middle) = (0.0, None);
    let mut out = Vec::new();
    for id in row {
        let button = habits.buttons.iter().find(|b| b.id == *id);
        if button.is_some_and(|b| b.face == Face::Icon(Icon::Play)) {
            middle = Some(at);
        }
        // (A space moves on what follows, it is itself in between.)
        let own = if button.is_some() {
            at
        } else {
            at - (PITCH - SPACE) / 2.0
        };
        out.push((own, button));
        at += if button.is_some() { PITCH } else { SPACE };
    }
    let middle = middle.unwrap_or((at - PITCH) / 2.0);
    out.into_iter().map(|(at, b)| (at - middle, b)).collect()
}

/// Whether there is room for one so far from the middle.
fn fits(at: f32, room: f32) -> bool {
    at.abs() + PITCH / 2.0 <= room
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

/// The row there is at first.
fn usual(session: &EditSession) -> &'static [&'static str] {
    let (program, source) = session.habits.under;
    match session.deck {
        Deck::Program => program,
        Deck::Source => source,
    }
}

impl Buttons {
    /// `saved`: what [`Buttons::save`] gave.
    pub fn new(session: &EditSession, saved: Option<&serde_json::Value>) -> Self {
        let known = |id: &serde_json::Value| {
            let id = id.as_str()?;
            let all = session.habits.buttons.iter().map(|b| b.id);
            all.chain([""]).find(|own| *own == id)
        };
        let saved = saved.and_then(serde_json::Value::as_array);
        let row = saved.map(|all| all.iter().filter_map(known).collect());
        Buttons {
            row: row.unwrap_or_else(|| usual(session).to_vec()),
            before: None,
        }
    }

    pub fn save(&self) -> serde_json::Value {
        // (An open editor may still be cancelled.)
        serde_json::json!(self.before.as_ref().unwrap_or(&self.row))
    }

    /// The button that was pressed. `right`: between the end of the row and the panel's edge.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        session: &EditSession,
        row: Rect,
        right: f32,
    ) -> Option<Invocation> {
        let room = row.width() / 2.0 + right - SIDES;
        if self.before.is_some() {
            self.change(ui, session, row, room);
            _ = self.more(ui, session, (row, right), room);
            self.editor(ui, session, row);
            return None;
        }
        let middle = row.center();
        let all = placed(session.habits, &self.row);
        let mut pressed = None;
        let all = all.into_iter().filter_map(|(at, b)| Some((at, b?)));
        let shown = all.filter(|(at, _)| fits(*at, room));
        for (i, (at, b)) in shown.enumerate() {
            let cell = Rect::from_center_size(pos2(middle.x + at, middle.y), vec2(30.0, 26.0));
            let r = ui.interact(cell, ui.id().with((b.id, i)), Sense::click());
            let on = b.does.is_some_and(|(id, params)| {
                session.is_on(id, &crate::habits::params(params)) == Some(true)
            });
            let made = b.does.is_some();
            r.widget_info(|| {
                let made = made && ui.is_enabled();
                egui::WidgetInfo::labeled(egui::WidgetType::Button, made, tr(b.title))
            });
            let p = ui.painter();
            if (r.hovered() && made) || on {
                let back = if on { colors::BUTTON_ON } else { colors::HOVER };
                p.rect_filled(cell, 3.0, back);
            }
            let color = match made {
                true => colors::ICON,
                false => colors::TEXT_DISABLED,
            };
            let shape = match b.face {
                Face::Icon(Icon::Play) if session.plays().is_some() => Face::Icon(Icon::Stop),
                shape => shape,
            };
            face::draw(p, cell, shape, color);
            if r.on_hover_text(hint(b)).clicked() {
                pressed = invocation(b);
            }
        }
        let cell = |from_right: f32| {
            let at = pos2(row.right() + right - from_right, middle.y);
            Rect::from_center_size(at, vec2(18.0, 20.0))
        };
        pressed = self.more(ui, session, (row, right), room).or(pressed);
        let plus = ui.interact(cell(31.0), ui.id().with("editor"), Sense::click());
        let title = tr("Button Editor");
        plus.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
        let color = match plus.hovered() {
            true => colors::TEXT_STRONG,
            false => colors::ICON,
        };
        face::draw(ui.painter(), plus.rect, Face::Icon(Icon::Add), color);
        if plus.on_hover_text(title).clicked() {
            self.before = Some(self.row.clone());
        }
        pressed
    }

    /// Those there is no room for, from the left to the right, behind two arrows.
    fn more(
        &self,
        ui: &mut Ui,
        session: &EditSession,
        (row, right): (Rect, f32),
        room: f32,
    ) -> Option<Invocation> {
        let all = placed(session.habits, &self.row).into_iter();
        let hidden = all.filter_map(|(at, b)| b.filter(|_| !fits(at, room)));
        let hidden: Vec<&Button> = hidden.collect();
        if hidden.is_empty() {
            return None;
        }
        let mut pressed = None;
        let at = pos2(row.right() + right - 52.0, row.center().y);
        let place = egui::UiBuilder::new().max_rect(Rect::from_center_size(at, vec2(18.0, 20.0)));
        ui.scope_builder(place, |ui| {
            let menu = bae_ui::widgets::menu_button(ui, "»", |ui| {
                for b in hidden {
                    let line = ui.add_enabled(b.does.is_some(), egui::Button::new(tr(b.title)));
                    if line.clicked() {
                        pressed = invocation(b);
                        ui.close();
                    }
                }
            });
            menu.response.on_hover_text(tr("More"));
        });
        pressed
    }

    /// The row while it is changed: its buttons are taken out of it or to another place, others
    /// come in.
    fn change(&mut self, ui: &Ui, session: &EditSession, row: Rect, room: f32) {
        let p = ui.painter();
        p.rect_stroke(
            row,
            2.0,
            Stroke::new(1.5, colors::ACCENT),
            StrokeKind::Inside,
        );
        let middle = row.center();
        let all = placed(session.habits, &self.row);
        for (i, (at, b)) in all.iter().enumerate() {
            if !fits(*at, room) {
                continue;
            }
            let wide = if b.is_some() { 30.0 } else { SPACE - 2.0 };
            let cell = Rect::from_center_size(pos2(middle.x + at, middle.y), vec2(wide, 24.0));
            let r = ui.interact(cell, ui.id().with(("change", i)), Sense::drag());
            if r.hovered() || b.is_none() {
                p.rect_filled(cell, 3.0, colors::HOVER);
            }
            if let Some(b) = b {
                face::draw(p, cell, b.face, colors::ICON);
            }
            let id = self.row[i];
            let drag = ButtonDrag {
                id,
                from: Some(i),
                deck: session.deck,
            };
            drag::source(&r, || Ghost::of(&r, 1), || drag);
        }
        let own = |d: &std::sync::Arc<ButtonDrag>| d.deck == session.deck;
        let Some(held) = egui::DragAndDrop::payload::<ButtonDrag>(ui.ctx()).filter(own) else {
            return;
        };
        let up = ui.input(|i| i.pointer.any_released());
        let over = ui.input(|i| i.pointer.interact_pos());
        let over = over.filter(|at| row.expand2(vec2(0.0, 6.0)).contains(*at));
        if let Some(at) = over {
            drag::accept(ui.ctx());
            let to = all.iter().filter(|(x, _)| middle.x + x < at.x).count();
            let x = match all.get(to) {
                Some((x, _)) => middle.x + x - PITCH / 2.0,
                None => middle.x + all.last().map_or(0.0, |(x, _)| x + PITCH / 2.0),
            };
            p.vline(x, row.y_range(), Stroke::new(2.0, colors::ACCENT));
            if up {
                self.put(*held, to);
            }
        } else if up && let Some(from) = held.from {
            self.row.remove(from);
        }
        if up {
            egui::DragAndDrop::clear_payload(ui.ctx());
        }
    }

    /// Puts a button before the one that is at `to` now.
    fn put(&mut self, held: ButtonDrag, to: usize) {
        self.row.insert(to.min(self.row.len()), held.id);
        if let Some(from) = held.from {
            self.row.remove(if from >= to { from + 1 } else { from });
        }
    }

    fn editor(&mut self, ui: &Ui, session: &EditSession, row: Rect) {
        let (columns, rows) = match session.deck {
            Deck::Program => session.habits.editor.0,
            Deck::Source => session.habits.editor.1,
        };
        let size = vec2(
            2.0 * FIRST.x + APART.x * (columns - 1) as f32 + 0.66,
            FIRST.y + APART.y * (rows - 1) as f32 + REST,
        );
        // Over the monitor, its lower edge at the row; inside of the window in any case.
        let window = ui.ctx().content_rect().shrink(4.0);
        let corner = pos2(row.right() - size.x, row.top() - 8.0 - size.y);
        let corner = corner.max(window.min).min(window.max - size);
        let area = egui::Area::new(ui.id().with("button editor"))
            .order(egui::Order::Foreground)
            .fixed_pos(corner);
        let done = area.show(ui.ctx(), |ui| self.inside(ui, session, corner, size));
        match done.inner {
            Outcome::Ok => self.before = None,
            Outcome::Cancel => {
                if let Some(before) = self.before.take() {
                    self.row = before;
                }
            }
            Outcome::None => {}
        }
    }

    fn inside(
        &mut self,
        ui: &mut Ui,
        session: &EditSession,
        corner: Pos2,
        size: egui::Vec2,
    ) -> Outcome {
        let whole = Rect::from_min_size(corner, size);
        ui.allocate_rect(whole, Sense::click_and_drag());
        let p = ui.painter().clone();
        p.rect_filled(whole, 6.0, colors::PANEL);
        let edge = Stroke::new(1.0, colors::DIVIDER);
        p.rect_stroke(whole, 6.0, edge, StrokeKind::Inside);
        let title = corner + vec2(20.0, 20.0);
        let (font, ink) = (theme::font(14.0), colors::TEXT_STRONG);
        p.text(title, Align2::LEFT_CENTER, tr("Button Editor"), font, ink);

        let (columns, rows) = match session.deck {
            Deck::Program => session.habits.editor.0,
            Deck::Source => session.habits.editor.1,
        };
        let at = |column: usize, row: usize| {
            let off = vec2(column as f32 * APART.x, row as f32 * APART.y);
            corner + FIRST.to_vec2() + off
        };
        let of = |b: &&'static Button| b.of.has(session.deck);
        let all = session.habits.buttons.iter().filter(of);
        let all = all
            .enumerate()
            .map(|(i, b)| (at(i % columns, i / columns), Some(b)));
        for (at, b) in all.chain([(at(columns - 1, rows - 1), None)]) {
            let cell = Rect::from_center_size(at, vec2(36.0, 28.0));
            let id = b.map_or("", |b| b.id);
            let r = ui.interact(cell, ui.id().with(("choice", id)), Sense::drag());
            let label = b.map_or_else(|| tr("Space").to_owned(), hint);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
            if r.hovered() {
                p.rect_filled(cell, 3.0, colors::HOVER);
            }
            match b {
                Some(b) => face::draw(&p, cell, b.face, colors::ICON),
                None => {
                    let gap = Rect::from_center_size(at, vec2(14.0, 16.0));
                    let line = Stroke::new(1.0, colors::ICON);
                    p.rect_stroke(gap, 0.0, line, StrokeKind::Inside);
                }
            }
            let drag = ButtonDrag {
                id,
                from: None,
                deck: session.deck,
            };
            drag::source(&r, || Ghost::of(&r, 1), || drag);
            r.on_hover_text(label);
        }

        let line = at(0, rows - 1).y + 20.0;
        let across = Rect::from_x_y_ranges(whole.x_range(), line..=line + 1.33);
        p.rect_filled(across, 0.0, Color32::from_rgb(0x11, 0x11, 0x11));
        let below = whole.with_min_y(line).shrink2(vec2(20.0, 0.0));
        let low = Rect::from_center_size(below.center(), vec2(below.width(), dialog::CONTROL_H));
        let left = egui::UiBuilder::new().max_rect(low.with_max_x(low.center().x));
        ui.scope_builder(left, |ui| {
            if dialog::pill(ui, tr("Reset Layout"), false, true).clicked() {
                self.row = usual(session).to_vec();
            }
        });
        let right = egui::UiBuilder::new().max_rect(low.with_min_x(low.center().x));
        let done = ui.scope_builder(right, |ui| {
            dialog::button_row(ui, true, tr("OK"), tr("Cancel"))
        });
        done.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habits::PREMIERE;
    use crate::session::SharedEdit;

    /// As it was measured: where each is, from the one that plays; and every one in the rows is
    /// a button of that monitor, with a name in Chinese.
    #[test]
    fn where_the_buttons_are() {
        let program = EditSession::default();
        let measured = [
            -208.0, -176.7, -143.4, -112.7, -63.4, -31.4, 0.0, 30.7, 63.3, 111.3, 143.3, 175.3,
            207.3, 240.0,
        ];
        let (_, source) = SharedEdit::both();
        let source = source.lock();
        let at = |s: &EditSession| {
            let all = placed(s.habits, usual(s)).into_iter();
            all.filter_map(|(at, b)| Some((at, b?))).collect::<Vec<_>>()
        };
        assert_eq!(at(&program).len(), measured.len());
        for ((at, _), measured) in at(&program).iter().zip(measured) {
            assert!((at - measured).abs() < 2.0, "{at} is not {measured}");
        }
        for session in [&program, &source] {
            assert!(at(session).iter().all(|(_, b)| b.of.has(session.deck)));
        }
        bae_ui::i18n::register(PREMIERE.zh);
        for b in PREMIERE.buttons {
            assert!(bae_ui::i18n::has_translation(b.title), "{}", b.title);
        }
        // As many as were counted in both editors.
        let count = |deck| PREMIERE.buttons.iter().filter(|b| b.of.has(deck)).count();
        assert_eq!((count(Deck::Program), count(Deck::Source)), (35, 25));
    }

    #[test]
    fn a_row_of_ones_own() {
        let session = EditSession::default();
        let mut b = Buttons::new(
            &session,
            Some(&serde_json::json!(["play", "", "no such", "loop"])),
        );
        assert_eq!(b.row, ["play", "", "loop"]);
        let held = |id, from| ButtonDrag {
            id,
            from,
            deck: Deck::Program,
        };
        b.put(held("mark_in", None), 0);
        assert_eq!(b.row, ["mark_in", "play", "", "loop"]);
        b.put(held("mark_in", Some(0)), 3);
        assert_eq!(b.row, ["play", "", "mark_in", "loop"]);
        b.put(held("loop", Some(3)), 1);
        assert_eq!(b.row, ["play", "loop", "", "mark_in"]);
        assert_eq!(b.save(), serde_json::json!(["play", "loop", "", "mark_in"]));
        // What is not agreed to yet is not kept.
        b.before = Some(vec!["play"]);
        assert_eq!(b.save(), serde_json::json!(["play"]));
        assert_eq!(Buttons::new(&session, None).row, usual(&session));
    }
}

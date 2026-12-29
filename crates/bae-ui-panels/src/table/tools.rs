//! Tools: a button for each slot, and behind it the other tools of the slot. One that nobody
//! made yet is grey; its options can be looked at all the same.

use std::time::Duration;

use bae_ui::a11y::Accessible as _;
use bae_ui::i18n::tr;
use bae_ui::theme::{self, color};
use bae_ui::{Binding, Chord, clicks};
use egui::{Align2, Color32, Id, Rect, Response, Sense, Stroke, Ui, Vec2, WidgetType, pos2, vec2};
use serde_json::json;

use super::draw::Draw;
use super::{Is, Kind, Part, Value, Window};

const CELL: Vec2 = vec2(30.0, 24.0);
const GLYPH: f32 = 18.0;
/// Pressed for so many seconds a slot shows all of its tools.
const HOLD: f64 = 0.35;

/// The keys that choose the tools of `window`: `action` with `{"id": …}`.
pub fn tool_keys(window: &Window, action: &str) -> Vec<Binding> {
    let mut out = Vec::new();
    window.each(&mut |part| {
        if let (Kind::Tool, Some(key)) = (part.kind, part.runs.key) {
            // (The key with + on it says = without Shift, and + only with it.)
            let more: &[&str] = match key {
                "+" => &["=", "Shift+="],
                _ => &[],
            };
            for key in std::iter::once(&key).chain(more) {
                out.push(Binding::new(key, action).params(json!({"id": part.id})));
            }
        }
    });
    out
}

/// How a slot is.
#[derive(Clone, Copy, Default)]
struct Slot {
    /// Which of its tools is seen.
    at: usize,
    /// The press that is going on has opened its list.
    held: bool,
}

impl Draw<'_, '_> {
    /// As many beside each other as there is room for.
    pub(super) fn slots(&mut self, ui: &mut Ui, slots: &[Part]) {
        // (Around the plate of a tool there is more room where the table says how much.)
        let (cell, around) = match self.window.cell {
            0.0 => (CELL, 1.0),
            side => (Vec2::splat(side), side * 0.115),
        };
        let room = ui.available_width();
        let across = ((room / cell.x) as usize).clamp(1, slots.len());
        let down = slots.len().div_ceil(across);
        let size = vec2(across as f32 * cell.x, down as f32 * cell.y);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        let middle = match across {
            1 if self.window.cell > 0.0 => ((room - cell.x) / 2.0).max(0.0),
            _ => 0.0,
        };
        let all = all.translate(vec2(middle, 0.0));
        for (i, slot) in slots.iter().enumerate() {
            let at = vec2((i % across) as f32, (i / across) as f32) * cell;
            let rect = Rect::from_min_size(all.min + at, cell).shrink(around);
            if !slot.parts.is_empty() {
                self.slot(ui, rect, &slot.parts);
            }
        }
    }

    fn slot(&mut self, ui: &Ui, rect: Rect, tools: &[Part]) {
        let id = ui.id().with(("slot", tools[0].id));
        let is: Vec<Is> = tools.iter().map(|t| self.side.is(self.cx, t)).collect();
        // (The first is seen at first; of those that are made, if there are any.)
        let mut slot: Slot = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| Slot {
            at: is.iter().position(|is| *is != Is::NotDone).unwrap_or(0),
            held: false,
        });
        let on = is.iter().position(|is| *is == Is::Now(Value::On(true)));
        slot.at = on.unwrap_or(slot.at).min(tools.len() - 1);
        let tool = &tools[slot.at];
        let done = is[slot.at] != Is::NotDone;
        let response = ui.interact(rect, id, Sense::click()).labeled_toggle(
            WidgetType::RadioButton,
            tool.name.get(),
            on.is_some(),
        );
        paint(ui, rect, tool, on.is_some(), done, response.hovered());
        let several = tools.len() > 1;
        if several {
            let c = if on.is_some() {
                Color32::WHITE
            } else {
                color::ICON_DIM
            };
            let [x, y] = [rect.right() - 1.5, rect.bottom() - 1.5];
            let corner = vec![pos2(x, y - 4.0), pos2(x, y), pos2(x - 4.0, y)];
            let corner = egui::Shape::convex_polygon(corner, c, Stroke::NONE);
            ui.painter().add(corner);
        }
        let mut tip = tool.name.get().to_owned();
        if let Some(key) = key(tool) {
            tip = format!("{tip} ({key})");
        }
        if !done {
            tip = format!("{tip}\n{}", tr("Not done yet"));
        }
        let response = response.on_hover_text(tip);

        let list = id.with("list");
        let opens = several && asks_for_list(ui, &response);
        let open = egui::Popup::is_id_open(ui.ctx(), list);
        if opens && !open {
            slot.held = response.is_pointer_button_down_on();
            egui::Popup::open_id(ui.ctx(), list);
        }
        let mut chosen = None;
        if response.clicked() && !opens {
            if open {
                // (Letting go of the press that opened it leaves it open.)
                if !std::mem::take(&mut slot.held) {
                    egui::Popup::close_id(ui.ctx(), list);
                }
            } else if several && ui.input(|i| i.modifiers.alt) {
                chosen = Some((slot.at + 1) % tools.len());
            } else {
                chosen = Some(slot.at);
            }
        }
        if clicks::double_clicked(&response) {
            self.opens(tool);
        }
        if several && egui::Popup::is_id_open(ui.ctx(), list) {
            chosen = tool_list(ui, &response, list, tools, &is, slot.at).or(chosen);
        }
        if let Some(i) = chosen {
            slot.at = i;
            if is[i] != Is::NotDone {
                self.side.press(self.cx, &tools[i]);
            }
        }
        ui.data_mut(|d| d.insert_temp(id, slot));
    }

    /// What a tool clicked twice shows, or a line of a menu.
    pub(super) fn opens(&mut self, tool: &Part) {
        let runs = tool.runs;
        match (runs.opens, runs.action) {
            (Some(id), _) => match id.strip_prefix("panel:") {
                Some(panel) => self.cx.open_panel(panel),
                None => self.cx.invoke(id),
            },
            (None, Some(action)) => self.cx.invoke(action),
            (None, None) => {}
        }
    }
}

fn key(tool: &Part) -> Option<String> {
    let chord = Chord::parse(tool.runs.key?).ok()?;
    Some(chord.display())
}

/// A press that lasts, the other button, the corner.
fn asks_for_list(ui: &Ui, response: &Response) -> bool {
    let down = response.is_pointer_button_down_on();
    let since = ui.input(|i| Some(i.time - i.pointer.press_start_time()?));
    let held = down && since.is_some_and(|t| t >= HOLD);
    if down && !held {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(HOLD));
    }
    let corner = Rect::from_min_max(response.rect.max - vec2(7.0, 7.0), response.rect.max);
    let at = response.interact_pointer_pos();
    held || response.secondary_clicked()
        || response.clicked() && at.is_some_and(|p| corner.contains(p))
}

fn paint(ui: &Ui, rect: Rect, tool: &Part, on: bool, done: bool, hovered: bool) {
    let p = ui.painter();
    let back = match (on, hovered) {
        (true, _) => color::TOOL_SELECTED,
        (false, true) => color::HOVER,
        _ => Color32::TRANSPARENT,
    };
    p.rect_filled(rect, 3.0, back);
    let ink = match (on, done) {
        (true, _) => color::ON_ACCENT,
        (false, true) => color::ICON,
        (false, false) => color::ICON_DIM,
    };
    glyph(
        ui,
        Rect::from_center_size(rect.center(), Vec2::splat(GLYPH)),
        tool,
        ink,
    );
}

/// Its picture, or how its name begins.
fn glyph(ui: &Ui, rect: Rect, tool: &Part, ink: Color32) {
    match &tool.icon {
        Some(picture) => picture.paint(ui.painter(), rect, ink),
        None => {
            let begins: String = tool.name.get().chars().take(1).collect();
            let middle = Align2::CENTER_CENTER;
            ui.painter()
                .text(rect.center(), middle, begins, theme::body(), ink);
        }
    }
}

/// All tools of a slot; which of them is chosen.
fn tool_list(
    ui: &Ui,
    slot: &Response,
    id: Id,
    tools: &[Part],
    is: &[Is],
    at: usize,
) -> Option<usize> {
    let names = tools.iter().map(|t| {
        let key = key(t).unwrap_or_default();
        [t.name.get().to_owned(), key].map(|text| {
            let text = ui
                .painter()
                .layout_no_wrap(text, theme::body(), color::TEXT);
            text.size().x
        })
    });
    let wide = names.fold([0.0f32; 2], |[a, b], [name, key]| [a.max(name), b.max(key)]);
    let mut chosen = None;
    let shown = egui::Popup::from_response(slot)
        .id(id)
        .kind(egui::PopupKind::Menu)
        .align(egui::RectAlign::RIGHT_START)
        .open_memory(None)
        // Closed below: the release that ends a long press must not close what it opened.
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .gap(2.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let size = vec2(36.0 + wide[0] + 24.0 + wide[1] + 8.0, 22.0);
            for (i, tool) in tools.iter().enumerate() {
                let row = row(ui, size, tool, i == at, is[i] != Is::NotDone);
                // A click, or the end of a press that began on the slot.
                let released = ui.input(|i| i.pointer.primary_released());
                if row.clicked() || row.contains_pointer() && released {
                    chosen = Some(i);
                }
            }
        });
    let list = shown.map(|r| r.response.rect);
    let (click, escape) = ui.input(|i| {
        let at = i.pointer.any_click().then(|| i.pointer.interact_pos());
        (at.flatten(), i.key_pressed(egui::Key::Escape))
    });
    let outside =
        click.is_some_and(|p| !slot.rect.contains(p) && !list.is_some_and(|list| list.contains(p)));
    if chosen.is_some() || outside || escape {
        egui::Popup::close_id(ui.ctx(), id);
    }
    chosen
}

fn row(ui: &mut Ui, size: Vec2, tool: &Part, now: bool, done: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let name = tool.name.get();
    let response = response.labeled_toggle(WidgetType::RadioButton, name, now);
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(rect, 2.0, color::ACCENT_DIM);
    }
    if now {
        let mark = Rect::from_min_size(rect.min + vec2(3.0, 9.0), Vec2::splat(4.0));
        p.rect_filled(mark, 1.0, color::TEXT_STRONG);
    }
    let [ink, text] = match done {
        true => [color::ICON, color::TEXT_STRONG],
        false => [color::ICON_DIM, color::TEXT_DIM],
    };
    let picture = Rect::from_min_size(rect.min + vec2(12.0, 3.0), Vec2::splat(16.0));
    glyph(ui, picture, tool, ink);
    let p = ui.painter();
    let at = rect.left_center() + vec2(36.0, 0.0);
    p.text(at, Align2::LEFT_CENTER, name, theme::body(), text);
    if let Some(key) = key(tool) {
        let at = rect.right_center() - vec2(8.0, 0.0);
        p.text(
            at,
            Align2::RIGHT_CENTER,
            key,
            theme::body(),
            color::TEXT_DIM,
        );
    }
    response
}

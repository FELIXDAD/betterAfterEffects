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
        let suite = bae_ui::suite::enabled(ui.ctx());
        let (cell, around) = match (self.window.id, self.window.cell) {
            ("ai.tools", _) if suite => {
                let height = bae_ui::suite::input::profile(1)
                    .measured("tool_height")
                    .unwrap_or(f64::from(CELL.y));
                (vec2(CELL.x, height as f32), 1.)
            }
            ("ps.tools", _) if suite => {
                let profile = bae_ui::suite::input::profile(3);
                let width = profile.measured("tool_width").unwrap_or(f64::from(CELL.x));
                let height = profile.measured("tool_height").unwrap_or(f64::from(CELL.y));
                (vec2(width as f32, height as f32), 1.)
            }
            (_, 0.0) => (CELL, 1.0),
            (_, side) => (Vec2::splat(side), side * 0.115),
        };
        // Keep the full set in the window table so every keyboard shortcut
        // and flyout still works when the short toolbox is showing.
        let artboard = suite && self.window.id == "ai.tools";
        let expanded = Id::new("ai.tools.advanced");
        let advanced = artboard && ui.data(|d| d.get_temp::<bool>(expanded).unwrap_or_default());
        let compact: Vec<_> = if artboard && !advanced {
            [
                "selection",
                "direct_selection",
                "pen",
                "curvature",
                "rectangle",
                "paintbrush",
                "type",
                "rotate",
                "eraser",
                "shape_builder",
                "gradient",
                "dimension",
                "eyedropper",
                "shaper",
                "blend",
                "artboard",
                "objects_on_path",
                "zoom",
            ]
            .into_iter()
            .filter_map(|id| {
                slots
                    .iter()
                    .find(|s| s.parts.first().is_some_and(|p| p.id == id))
            })
            .collect()
        } else {
            Vec::new()
        };
        let count = if compact.is_empty() {
            slots.len()
        } else {
            compact.len()
        };
        if artboard && !advanced {
            ui.add_space(24.);
        }
        let room = ui.available_width();
        let across = ((room / cell.x) as usize).clamp(1, count);
        let down = count.div_ceil(across);
        let size = vec2(across as f32 * cell.x, down as f32 * cell.y);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        let middle = match across {
            1 if self.window.cell > 0.0 || suite => ((room - cell.x) / 2.0).max(0.0),
            _ => 0.0,
        };
        let all = all.translate(vec2(middle, 0.0));
        // Only the opt-in window inspector installs this entry. Report the
        // glyph itself, excluding flyout triangles and selection borders.
        if suite && ui.is_visible() && ui.is_enabled() {
            ui.data_mut(|d| {
                let key = Id::new("tour.slots");
                if let Some(mut boxes) = d.get_temp::<Vec<[f32; 4]>>(key) {
                    for i in 0..count {
                        let at = vec2((i % across) as f32, (i / across) as f32) * cell;
                        let center = all.min + at + cell * 0.5;
                        let area = Rect::from_center_size(center, Vec2::splat(GLYPH));
                        boxes.push([area.left(), area.top(), area.right(), area.bottom()]);
                    }
                    d.insert_temp(key, boxes);
                }
            });
        }
        for i in 0..count {
            let slot = compact.get(i).copied().unwrap_or(&slots[i]);
            let at = vec2((i % across) as f32, (i / across) as f32) * cell;
            let rect = Rect::from_min_size(all.min + at, cell).shrink(around);
            if !slot.parts.is_empty() {
                self.slot(ui, rect, &slot.parts);
            }
        }
    }

    pub(super) fn more_tools(ui: &mut Ui) {
        let room = ui.available_width();
        let expanded = Id::new("ai.tools.advanced");
        let advanced = ui.data(|d| d.get_temp::<bool>(expanded).unwrap_or_default());
        let switch = tr(if advanced {
            "Basic toolbar"
        } else {
            "Advanced toolbar"
        });
        let button = egui::Button::new(if advanced { "«" } else { "•••" }).frame(false);
        if ui
            .add_sized([room, 24.], button)
            .on_hover_text(switch)
            .clicked()
        {
            ui.data_mut(|d| d.insert_temp(expanded, !advanced));
        }
    }

    fn slot(&mut self, ui: &Ui, rect: Rect, tools: &[Part]) {
        let id = ui.id().with(("slot", tools[0].id));
        let mut slot: Slot = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let is: Vec<Is> = tools.iter().map(|t| self.side.is(self.cx, t)).collect();
        let on = is.iter().position(|is| *is == Is::Now(Value::On(true)));
        slot.at = on.unwrap_or(slot.at).min(tools.len() - 1);
        let tool = &tools[slot.at];
        let done = is[slot.at] != Is::NotDone;
        let response = ui.interact(rect, id, Sense::click()).labeled_toggle(
            WidgetType::RadioButton,
            tool.name.get(),
            on.is_some(),
        );
        let selected = match self.window.id {
            "ai.tools" | "ps.tools" if bae_ui::suite::enabled(ui.ctx()) => Color32::from_gray(31),
            "edit_tools" if bae_ui::suite::enabled(ui.ctx()) => Color32::from_rgb(6, 108, 231),
            _ => color::TOOL_SELECTED,
        };
        paint(
            ui,
            rect,
            tool,
            on.is_some(),
            done,
            response.hovered(),
            selected,
        );
        let several =
            tools.len() > 1 || (tool.id == "edit_toolbar" && bae_ui::suite::enabled(ui.ctx()));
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
        let art = self.window.id == "ai.tools" && bae_ui::suite::enabled(ui.ctx());
        let photo = self.window.id == "ps.tools" && bae_ui::suite::enabled(ui.ctx());
        let profile = bae_ui::suite::input::profile(if photo { 3 } else { 1 });
        let right = !(photo || art) || profile.gesture("tool_group", "secondary_click");
        let opens = several && asks_for_list(ui, &response, right);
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
        if clicks::double_clicked(&response)
            && (!art || profile.gesture("tool_options", "double_click"))
        {
            self.opens(tool);
        }
        if several && egui::Popup::is_id_open(ui.ctx(), list) {
            let size = (photo || art)
                .then(|| {
                    Some(vec2(
                        profile.measured(&format!("flyout_{}", tools[0].id))? as f32,
                        if photo {
                            profile.measured(&format!("flyout_height_{}", tools[0].id))? as f32
                                / tools.len() as f32
                        } else {
                            profile.measured("flyout_row")? as f32
                        },
                    ))
                })
                .flatten();
            chosen = tool_list(ui, &response, list, tools, &is, slot.at, size).or(chosen);
        }
        if let Some(i) = chosen {
            slot.at = i;
            if is[i] != Is::NotDone {
                self.side.press(self.cx, &tools[i]);
            } else if bae_ui::suite::enabled(ui.ctx()) {
                self.cx.notice(tr("Not implemented yet."));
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
fn asks_for_list(ui: &Ui, response: &Response, right: bool) -> bool {
    let down = response.is_pointer_button_down_on();
    let since = ui.input(|i| Some(i.time - i.pointer.press_start_time()?));
    let held = down && since.is_some_and(|t| t >= HOLD);
    if down && !held {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(HOLD));
    }
    let corner = Rect::from_min_max(response.rect.max - vec2(7.0, 7.0), response.rect.max);
    let at = response.interact_pointer_pos();
    held || (right && response.secondary_clicked())
        || response.clicked() && at.is_some_and(|p| corner.contains(p))
}

fn paint(ui: &Ui, rect: Rect, tool: &Part, on: bool, done: bool, hovered: bool, selected: Color32) {
    let p = ui.painter();
    let back = match (on, hovered) {
        (true, _) => selected,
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
    measured: Option<Vec2>,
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
    let popup = egui::Popup::from_response(slot)
        .id(id)
        .kind(egui::PopupKind::Menu)
        .align(egui::RectAlign::RIGHT_START)
        .open_memory(None)
        // Closed below: the release that ends a long press must not close what it opened.
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .gap(2.0);
    let popup = if measured.is_some() {
        let mut frame = egui::Frame::popup(ui.style()).inner_margin(0);
        if bae_ui::suite::workspace(ui.ctx()).as_deref() == Some("photo") {
            frame.fill = Color32::from_gray(50);
            frame.stroke = egui::Stroke::new(1., Color32::from_gray(38));
            frame.corner_radius = 0.into();
        }
        popup.frame(frame)
    } else {
        popup
    };
    let shown = popup.show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let size = measured.unwrap_or_else(|| vec2(36.0 + wide[0] + 24.0 + wide[1] + 8.0, 22.0));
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

//! The headers of Effect Controls, and what is under each.

use std::sync::Arc;

use bae_aex::effect::dialog::{self, DialogAction};
use bae_model::{EffectDef, PrimPath, Time};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, PanelContext, drag, tr, widgets};
use egui::{Color32, Rect, Response, Sense, Ui, UiBuilder, pos2, vec2};
use serde_json::json;

use super::rows::{
    RESET_W, ROW_H, STEP, ae_row, line, params, recursive_click, reset_button, short_of_memory,
    value_x,
};
use super::{Controls, ControlsSide, ControlsState, Do, GUTTER, Look, Shown, is_fixed};
use crate::effects::{
    EffectDrag, below_project_depth, effect_name, gpu_accelerated, instance_name, layer_of,
};
use crate::fields::rename_field;
use crate::presets::PresetIndex;
use crate::values;

/// AE's warning triangle (an 8-bpc effect in a deeper project).
const DEPTH_WARNING: Color32 = Color32::from_rgb(0xe8, 0xc4, 0x1c);

/// Where the title of a [`super::Part`] starts, after its twirl.
const PART_X: f32 = 26.0;

/// Draws what `shown` has. `false`: there is nothing.
pub fn show(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    state: &mut ControlsState,
    shown: &Shown,
) -> bool {
    let all = || shown.parts.iter().flat_map(|part| &part.all);
    if all().next().is_none() {
        return false;
    }
    if cx.focused && state.rename.is_none() && bae_ui::panel_key_pressed(ui, egui::Key::Enter) {
        let selected = all().find(|c| !c.is_fixed() && side.is_selected(c));
        if let Some(c) = selected {
            state.rename = Some((c.prim.clone(), instance_name(cx.stage, &c.prim)));
        }
    }
    let look = side.look();
    // The craft's part is right of a panel that ends before it.
    let mut place = ui.available_rect_before_wrap();
    place.max.x -= look.beside;
    // Left of what is in the rows is empty (under them: the effects' arrows are there), as is
    // all below them.
    let margin = place.with_max_x(place.left() + 18.0);
    let margin = ui.interact(margin, ui.id().with("margin"), Sense::click());
    let margin = margin.labeled(egui::WidgetType::Other, tr("Effect Controls"));
    empty_place(ui, side, &margin);
    state.edge = place.right();
    state.starts_closed = look.starts_closed;
    if look.beside > 0.0 {
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            parts(ui, cx, side, state, &look, shown);
        });
    } else {
        parts(ui, cx, side, state, &look, shown);
    }
    true
}

fn parts(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    state: &mut ControlsState,
    look: &Look,
    shown: &Shown,
) {
    for part in &shown.parts {
        if let (Some(title), Some(key)) = (&part.title, part.key()) {
            let mut open = !state.collapsed.contains(&key);
            ae_row(ui, look, |ui, left| {
                values::goto(ui, left + PART_X - 12.0);
                if widgets::disclosure(ui, &mut open).clicked() {
                    state.set_key_open(key, open);
                }
                values::goto(ui, left + PART_X);
                ui.label(egui::RichText::new(title).color(color::TEXT_STRONG));
            });
            if !open {
                continue;
            }
        }
        for c in &part.all {
            one(ui, cx, side, state, look, c, shown.now, 0);
        }
    }
    end(ui, cx, side, &shown.owner);
}

/// Draws the controls of `c`, which is in `inside` others.
#[allow(clippy::too_many_arguments)]
fn one(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    state: &mut ControlsState,
    look: &Look,
    c: &Controls,
    now: Time,
    inside: usize,
) {
    let effect = &c.prim;
    let match_name = &c.match_name;
    let warning = below_project_depth(cx.stage, match_name)
        .then(|| tr("This effect works in 8 bits per channel").to_owned())
        .or_else(|| {
            let def = c.def.as_deref()?;
            short_of_memory(side, cx.stage, effect, def, now)
        });
    let line = header(ui, cx, side, state, look, c, now, warning, inside);
    side.header(ui, cx, c, super::rows::beside(&line, state.edge, look));
    if state.collapsed.contains(&c.key()) {
        return;
    }
    if state.show_presets && !c.is_fixed() {
        widgets::menu_button(ui, tr("Animation Presets"), |ui| {
            let indexed = cx
                .resources
                .get::<Arc<PresetIndex>>()
                .map(|index| {
                    index.refresh(false);
                    index.entries()
                })
                .unwrap_or_default();
            if let Some((command, can)) = side.saves_preset(cx.stage) {
                let save = format!("{}...", tr("Save Selection as Animation Preset"));
                if ui.add_enabled(can, egui::Button::new(save)).clicked() {
                    cx.invoke(command);
                    ui.close();
                }
                ui.separator();
            }
            let mut available = false;
            for preset in indexed.iter() {
                if preset.effect.as_ref() != Some(match_name) {
                    continue;
                }
                available = true;
                if ui.button(&preset.name).clicked() {
                    side.put_preset(cx, effect, now, &preset.source());
                    ui.close();
                }
            }
            if !available {
                ui.add_enabled(false, egui::Button::new(tr("None")));
            }
        });
    }
    match &c.def {
        Some(def) => params(ui, cx, side, state, look, c, def, now, inside),
        None => {
            // Missing effect (plugin not installed): values stay untouched.
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let text = match bae_model::effect::left_out(match_name) {
                    Some(name) => tr("BAE does not support {name}").replace("{name}", name),
                    None => tr("Missing effect").to_owned(),
                };
                ui.colored_label(color::TEXT_DISABLED, text);
            });
            if bae_model::effect::left_out(match_name).is_none() {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    let hint = tr("Why: see Preferences > Plug-in & Script Folders");
                    let text = egui::RichText::new(hint).color(color::TEXT_DISABLED);
                    ui.add(egui::Label::new(text).truncate());
                });
            }
        }
    }
    for c in &c.inside {
        one(ui, cx, side, state, look, c, now, inside + 1);
    }
}

/// Below the last effect: effects of `layer` dragged there go to the bottom.
fn end(ui: &mut Ui, cx: &mut PanelContext<'_>, side: &mut dyn ControlsSide, layer: &PrimPath) {
    let rest = ui.available_rect_before_wrap();
    let end = ui.allocate_rect(
        Rect::from_min_size(rest.min, vec2(rest.width(), rest.height().max(ROW_H))),
        Sense::click(),
    );
    let end = end.labeled(egui::WidgetType::Other, tr("Effect Controls"));
    empty_place(ui, side, &end);
    if let Some(dragged) = end.dnd_hover_payload::<EffectDrag>()
        && let Some(moved) = dragged.moved_within(layer)
    {
        drag::accept(ui.ctx());
        ui.painter().hline(
            end.rect.x_range(),
            end.rect.top(),
            egui::Stroke::new(2.0, color::ACCENT),
        );
        if end.dnd_release_payload::<EffectDrag>().is_some() {
            let (on, before) = (layer, None);
            side.act(cx, Do::Move { on, moved, before });
        }
    }
}

/// A click on an empty place deselects the effects, and the layer stays selected
/// (AE 26; with Shift or Cmd/Ctrl nothing changes).
fn empty_place(ui: &Ui, side: &mut dyn ControlsSide, place: &Response) {
    if place.clicked() && !ui.input(|i| i.modifiers.shift || i.modifiers.command) {
        side.click_empty();
    }
}

#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    state: &mut ControlsState,
    look: &Look,
    c: &Controls,
    now: Time,
    warning: Option<String>,
    inside: usize,
) -> Response {
    let stage = cx.stage;
    let (effect, def, match_name) = (&c.prim, c.def.as_deref(), &c.match_name);
    let (enabled, fixed) = (c.enabled, c.is_fixed());
    let name = c.name(stage);
    let selected = side.is_selected(c);
    let key = c.key();
    // AE 26: a lighter band, no rule; selected effects are lighter still
    // (their points show in the viewer).
    let edge = ui.max_rect().left();
    let left = edge + STEP * inside as f32;
    let right = ui.max_rect().right() - GUTTER;
    let top = ui.cursor().top();
    let height = look.row + look.line;
    // The icons are in the middle, also of higher ones.
    let icons = top + (height - ROW_H - 1.0) / 2.0;
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(edge, top), pos2(right, top + height)),
        0.0,
        if selected {
            color::ROW_SELECTED
        } else {
            color::ROW
        },
    );
    line(ui, height, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().interact_size.y = height;
        ui.set_min_height(height);
        values::goto(ui, left + 3.0);
        let mut open = !state.collapsed.contains(&key);
        if widgets::disclosure(ui, &mut open).clicked() {
            if let Some(def) = def.filter(|_| recursive_click(ui)) {
                state.twirl_params(effect, def, &def.params, open);
            }
            state.set_key_open(key.clone(), open);
        }
        // The fx box is the effect's on/off switch (AE: 14 pt, one point
        // below the band's top, with a dark ring).
        let fx = Rect::from_min_size(pos2(left + 18.0, icons + 1.0), vec2(14.0, 14.0));
        let resp = ui.interact(fx, ui.id().with(("fx", key.as_str())), Sense::click());
        ui.advance_cursor_after_rect(fx);
        let resp = resp.labeled_toggle(
            egui::WidgetType::Checkbox,
            &bae_ui::a11y::context(&[&name, tr("Effect")]),
            enabled,
        );
        ui.painter().rect(
            fx,
            2.0,
            color::FIELD,
            egui::Stroke::new(1.0, color::PANEL),
            egui::StrokeKind::Inside,
        );
        if enabled {
            let ink = if resp.hovered() {
                color::TEXT_STRONG
            } else {
                color::ICON
            };
            bae_ui::icons::paint(ui.painter(), fx.shrink(1.0), bae_ui::icons::Icon::Fx, ink);
        }
        if resp.clicked() {
            let (of, on) = (c, !enabled);
            side.act(cx, Do::Enable { of, on });
        }
        // AE's GPU badge: 12 x 11 pt, two points below the fx box's top;
        // the name moves past it. In its place, AE's yellow warning
        // triangle when the effect works in fewer bits than the project
        // (BAE: also when GPU memory has no room for what it needs).
        if let Some(warning) = warning {
            let badge = Rect::from_min_size(pos2(left + 37.0, icons + 2.0), vec2(13.0, 12.0));
            let p = ui.painter();
            p.add(egui::Shape::convex_polygon(
                vec![
                    pos2(badge.center().x, badge.top()),
                    badge.right_bottom(),
                    badge.left_bottom(),
                ],
                DEPTH_WARNING,
                egui::Stroke::NONE,
            ));
            let x = badge.center().x;
            p.line_segment(
                [pos2(x, badge.top() + 4.0), pos2(x, badge.bottom() - 4.5)],
                egui::Stroke::new(1.5, Color32::BLACK),
            );
            p.circle_filled(pos2(x, badge.bottom() - 2.3), 0.9, Color32::BLACK);
            ui.interact(
                badge,
                ui.id().with(("depth", effect.as_str())),
                Sense::hover(),
            )
            .labeled(egui::WidgetType::Label, &warning)
            .on_hover_text(warning);
            values::goto(ui, left + 56.0);
        } else if gpu_accelerated(match_name, def) {
            let badge = Rect::from_min_size(pos2(left + 37.0, icons + 3.0), vec2(12.0, 11.0));
            ui.painter().rect_filled(badge, 2.0, color::ICON);
            let band = if selected {
                color::ROW_SELECTED
            } else {
                color::ROW
            };
            bae_ui::icons::paint(
                ui.painter(),
                badge.shrink(1.0),
                bae_ui::icons::Icon::GpuAccelerated,
                band,
            );
            values::goto(ui, left + 56.0);
        } else {
            values::goto(ui, left + 36.0);
        }
        let name_w = (edge + value_x(ui, look) - 6.0 - ui.cursor().left()).max(40.0);
        if let Some((_, buffer)) = state.rename.as_mut().filter(|(path, _)| path == effect) {
            let (rect, _) = ui.allocate_exact_size(vec2(name_w.min(140.0), ROW_H), Sense::hover());
            if let Some(result) =
                rename_field(ui, rect, buffer, ui.id().with(("effect-name", effect)))
            {
                if let Some(new_name) = result.filter(|s| !s.trim().is_empty() && s != &name) {
                    let (of, name) = (c, new_name.as_str());
                    side.act(cx, Do::Rename { of, name });
                }
                state.rename = None;
            }
        } else {
            let title = ui
                .allocate_ui_with_layout(
                    vec2(name_w, height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(c.shown_name(stage)).color(color::TEXT),
                            )
                            .truncate()
                            .selectable(false)
                            .sense(Sense::click_and_drag()),
                        )
                    },
                )
                .inner;
            if title.clicked() {
                // AE: the effects are now the selection (Delete removes
                // them, not their layer).
                let mods = ui.input(|i| i.modifiers);
                side.click(cx, c, mods);
            }
            if !fixed {
                // Drag effect headers (the selected ones when this is one of
                // them) onto another header to put them before it (AE: a line
                // above it); onto another layer to copy them there.
                let taken = side.dragged(stage, effect);
                let count = match &taken {
                    EffectDrag::Existing(e) => e.len(),
                    _ => 1,
                };
                drag::source(&title, || drag::Ghost::of(&title, count), || taken);
                if let Some(layer) = layer_of(effect)
                    && let Some(dragged) = title.dnd_hover_payload::<EffectDrag>()
                    && let Some(moved) = dragged.moved_within(&layer)
                    && !moved.contains(effect)
                {
                    drag::accept(ui.ctx());
                    ui.painter()
                        .hline(left..=right, top, egui::Stroke::new(2.0, color::ACCENT));
                    if title.dnd_release_payload::<EffectDrag>().is_some() {
                        let (on, before) = (&layer, Some(effect));
                        side.act(cx, Do::Move { on, moved, before });
                    }
                }
            }
            title.context_menu(|ui| effect_menu(ui, cx, side, c, now));
        }
        // About... is in the effect's context menu.
        if def.is_some() {
            let reset = if look.reset_buttons {
                // In line with the ones of the rows.
                let place = Rect::from_x_y_ranges(right - RESET_W..=right, top..=top + height);
                let id = ui.id().with(("reset", key.as_str()));
                reset_button(ui, place, id, &name)
            } else {
                values::goto(ui, edge + value_x(ui, look));
                widgets::link(ui, tr("Reset"))
            };
            if reset.clicked() {
                side.act(cx, Do::Reset { of: c, now });
            }
            if look.reset_buttons {
                values::goto(ui, edge + value_x(ui, look));
            }
            if let Some(plugin) = def.and_then(dialog::registered)
                && let Some(label) = plugin.options()
            {
                if !look.reset_buttons {
                    ui.add_space(10.0);
                }
                if widgets::link(
                    ui,
                    if label.is_empty() {
                        tr("Options...")
                    } else {
                        label
                    },
                )
                .clicked()
                {
                    invoke_dialog(cx, effect, now, DialogAction::Options);
                }
            }
        }
    })
    .response
}

pub(super) fn invoke_dialog(
    cx: &mut PanelContext<'_>,
    effect: &PrimPath,
    time: Time,
    action: DialogAction,
) {
    cx.invoke_with(
        dialog::ACTION,
        json!(dialog::Request {
            effect: effect.clone(),
            time,
            action,
            step: None,
        }),
    );
}

/// Context actions shared by the effect header and the flowchart effect icon.
pub(super) fn effect_menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    of: &Controls,
    now: Time,
) {
    let (effect, def, match_name) = (&of.prim, of.def.as_deref(), of.match_name.as_str());
    use bae_ui::native_menu::{Outcome, instead_of_popup};
    if def.is_some_and(is_fixed) {
        if ui.button(tr("Reset")).clicked() {
            side.act(cx, Do::Reset { of, now });
            ui.close();
        }
        return;
    }
    let source = effect_source(def);
    // A small floating panel window it does not fit in: a system menu.
    let lines = || effect_menu_lines(match_name, def);
    let at = menu_at(ui);
    let mut chosen = match instead_of_popup(ui, ui.id(), at, lines) {
        Outcome::Draw => None,
        Outcome::Waiting => return,
        Outcome::Dismissed => {
            ui.close();
            return;
        }
        Outcome::Chosen(c) => {
            ui.close();
            c.tag
        }
    };
    if chosen.is_none() {
        if ui.button(tr("Reset")).clicked() {
            chosen = Some("reset".into());
        }
        if def.and_then(dialog::registered).is_some() {
            if ui.button(tr("About...")).clicked() {
                chosen = Some("about".into());
            }
        } else {
            widgets::menu_button(ui, tr("About..."), |ui| {
                ui.label(egui::RichText::new(effect_name(match_name, def)).strong());
                ui.label(match_name);
                ui.label(&source);
            });
        }
        if ui.button(tr("Duplicate")).clicked() {
            chosen = Some("duplicate".into());
        }
        if ui.button(tr("Remove Effect")).clicked() {
            chosen = Some("remove".into());
        }
        if chosen.is_some() {
            ui.close();
        }
    }
    match chosen.as_deref() {
        Some("reset") => side.act(cx, Do::Reset { of, now }),
        Some("about") => invoke_dialog(cx, effect, now, DialogAction::About),
        Some("duplicate") => side.act(cx, Do::Duplicate { of }),
        Some("remove") => side.act(cx, Do::Remove { of }),
        _ => {}
    }
}

/// Where an effect comes from, as its About… says.
fn effect_source(def: Option<&EffectDef>) -> String {
    match def.and_then(|d| d.plugin.as_ref()) {
        Some(p) => format!("{} {}", p.id, p.version),
        None => tr("BAE built-in effect").to_owned(),
    }
}

/// [`effect_menu`] as system menu lines.
pub(super) fn effect_menu_lines(
    match_name: &str,
    def: Option<&EffectDef>,
) -> Vec<bae_ui::native_menu::Item> {
    use bae_ui::native_menu::Item;
    vec![
        Item::tagged(tr("Reset"), true, "reset"),
        if def.and_then(dialog::registered).is_some() {
            Item::tagged(tr("About..."), true, "about")
        } else {
            Item::Submenu {
                label: tr("About...").to_owned(),
                enabled: true,
                items: vec![
                    Item::info(effect_name(match_name, def)),
                    Item::info(match_name),
                    Item::info(effect_source(def)),
                ],
            }
        },
        Item::tagged(tr("Duplicate"), true, "duplicate"),
        Item::tagged(tr("Remove Effect"), true, "remove"),
    ]
}

/// Where a right-click menu shown as a system menu opens: at the pointer.
fn menu_at(ui: &Ui) -> egui::Pos2 {
    ui.ctx()
        .input(|i| i.pointer.interact_pos())
        .unwrap_or(ui.min_rect().min)
}

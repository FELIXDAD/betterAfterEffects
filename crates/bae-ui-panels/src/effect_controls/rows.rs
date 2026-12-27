//! The parameters of an effect, row by row.

use bae_aex::effect::dialog::{self, DialogAction};
use bae_model::effect::{ParamKind, STATE_ATTR, param_attr};
use bae_model::{AttrSpec, EffectDef, EffectParamDef, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_ui::icons::Icon;
use bae_ui::theme::color;
use bae_ui::widgets::{self, KeyNav};
use bae_ui::{Accessible as _, PanelContext, tr};
use egui::{Color32, Rect, Response, Sense, Ui, UiBuilder, pos2, vec2};
use serde_json::json;

use super::value::{
    display_scale, expanded_control, layer_picker, popup_well, slider_area, value_control,
    value_right,
};
use super::{At, Controls, ControlsSide, ControlsState, Do, Look, OwnRow, attr_of};
use crate::effects::{chinese, instance_controls, layer_of, param_label, slider_range};
use crate::values::{self, Edit};

/// Whether `param`'s row has a twirl, and then whether it starts open:
/// sliders and angles show their slider or dial when twirled and start as
/// their definition says (AE's `COLLAPSE_TWIRLY`; the built-in effects carry
/// AE 26.2's states), Lumetri's custom areas start open unless collapsed and
/// the other custom controls start open.
pub(super) fn row_twirl(def: &EffectDef, param: &EffectParamDef) -> Option<bool> {
    if def.match_name == "ADBE Lumetri" && super::lumetri::has_area(param.id) {
        Some(!param.flags.collapsed)
    } else if is_curves(def, param)
        || is_levels_histogram(def, param)
        || is_hue_range(def, param)
        || is_output_cycle(def, param)
        || is_own(def, param)
    {
        Some(true)
    } else if matches!(param.kind, ParamKind::Slider { .. } | ParamKind::Angle) {
        Some(!param.flags.collapsed)
    } else {
        None
    }
}

/// A control the plug-in draws itself ([`super::plugin_ui`]), or could: its
/// size says whether it does.
fn is_own(def: &EffectDef, param: &EffectParamDef) -> bool {
    def.plugin.is_some() && param.flags.custom_ui
}

/// An AE plug-in's effect, not one of BAE's own.
fn is_ae_plugin(def: &EffectDef) -> bool {
    let plugin = def.plugin.as_ref();
    plugin.is_some_and(|p| p.id == bae_aex::catalog::OWNER)
}

/// Colorama's Output Cycle row, which twirls AE's colour wheel open.
fn is_output_cycle(def: &EffectDef, param: &EffectParamDef) -> bool {
    def.match_name == "APC Colorama" && param.id == 12
}

/// Whether AE greys `param` because another parameter switches it off (see
/// `greyed`).
pub(super) fn greyed_by(
    def: &EffectDef,
    param: &EffectParamDef,
    read: &mut dyn FnMut(u32) -> Option<Value>,
) -> bool {
    super::greyed::greyed(&def.match_name, param.id, read)
}

/// Whether AE 26.2 leaves `param` out of Effect Controls for now: Roto
/// Brush shows Quality only for Version 2.0, and never its Strokes (a Timeline
/// group).
pub(super) fn hidden_by(
    def: &EffectDef,
    param: &EffectParamDef,
    read: &mut dyn FnMut(u32) -> Option<Value>,
) -> bool {
    match (def.match_name.as_str(), param.id) {
        (bae_vision::ROTO, 2) => read(1).and_then(|v| v.as_f64()) != Some(2.0),
        (bae_vision::ROTO, 44) => true,
        _ => false,
    }
}

/// `id`'s value as Effect Controls shows it: a drag's, the stage's, or the
/// default.
fn shown_value(
    side: &mut dyn ControlsSide,
    stage: &Stage,
    effect: &PrimPath,
    def: &EffectDef,
    id: u32,
    now: Time,
) -> Option<Value> {
    let attr = attr_of(def, id);
    side.preview(effect, &attr)
        .or_else(|| side.value(stage, effect, &attr, now))
        .or_else(|| {
            let param = def.param(id)?;
            match layer_of(effect) {
                Some(layer) => bae_motion::effect::instance_default(stage, &layer, param),
                None => param.default.clone(),
            }
        })
}

/// The warning for an effect the graphics driver takes no shader of, or that drew with
/// fewer pictures or fewer particles than its settings ask for: only while they still ask for
/// more (frames in the cache do not render again when the settings go back).
pub fn short_of_memory(
    side: &mut dyn ControlsSide,
    stage: &Stage,
    effect: &PrimPath,
    def: &EffectDef,
    now: Time,
) -> Option<String> {
    if bae_render::effect::without_pipeline(effect) {
        return Some(
            tr("This graphics driver cannot draw this effect: the layer is shown without it")
                .into(),
        );
    }
    let used = bae_render::effect::pictures_used(effect);
    let drawn = bae_render::effect::most_drawn(effect);
    if used.is_none() && drawn.is_none() {
        return None;
    }
    let side = std::cell::RefCell::new(side);
    let value = |id| {
        let v = shown_value(&mut **side.borrow_mut(), stage, effect, def, id, now);
        v.and_then(|v| v.as_f64())
    };
    if let Some(drawn) = drawn
        && bae_effects::things_asked(&def.match_name, value)? > drawn as f64
    {
        let text = tr("More than the {used} it draws at once: the others are left out");
        return Some(text.replace("{used}", &thousands(drawn)));
    }
    let used = used?;
    (bae_effects::frames_asked(&def.match_name, value)? > used).then(|| {
        tr("GPU memory has no room for the pictures these settings ask for: only {used} are used")
            .replace("{used}", &used.to_string())
    })
}

/// `2,000,000`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `id`'s value the instance holds now (live while it is dragged), without
/// the definition's default.
fn instance_value(
    side: &mut dyn ControlsSide,
    stage: &Stage,
    effect: &PrimPath,
    id: u32,
    now: Time,
) -> Option<Value> {
    side.preview(effect, &param_attr(id))
        .or_else(|| side.value(stage, effect, &param_attr(id), now))
}

/// Whether `effect`'s parameter `id` has keyframes.
fn data_keyed(stage: &Stage, effect: &PrimPath, id: u32) -> bool {
    query::attr_spec(stage, effect, &param_attr(id)).is_some_and(|s| s.is_animated())
}

/// A shown parameter of a [`bae_effects::stored_channels`] effect whose data
/// is keyframed BAE numbers (AE: the controls then show and edit the data):
/// the data's parameter and value, the slot shown, the shown values (from
/// the data, at `now`) and `id`'s place in them.
pub type Stored = (u32, Option<Value>, usize, Vec<f64>, usize);

pub fn stored_shown(
    side: &mut dyn ControlsSide,
    stage: &Stage,
    effect: &PrimPath,
    def: &EffectDef,
    id: u32,
    now: Time,
) -> Option<Stored> {
    let (selector, data_id, shown_ids) = bae_effects::stored_channels(&def.match_name)?;
    if !shown_ids.contains(&id) {
        return None;
    }
    if !data_keyed(stage, effect, data_id) {
        return None;
    }
    let data = instance_value(side, stage, effect, data_id, now);
    let slot = shown_value(side, stage, effect, def, selector, now)
        .and_then(|v| v.as_f64())
        .map_or(0, |v| (v.max(1.0) as usize) - 1);
    let values = bae_effects::stored_shown(&def.match_name, data.as_ref(), slot)?;
    Some((
        data_id,
        data,
        slot,
        values,
        (id - shown_ids.start()) as usize,
    ))
}

/// `edit` of a shown parameter (`stored`, from [`stored_shown`]) as an edit
/// of the effect's data (AE's controls edit the data: once it animates, at
/// the current time).
pub fn stored_edit(def: &EffectDef, stored: Stored, edit: &Edit) -> Option<(String, Edit)> {
    let (data_id, data, slot, mut values, k) = stored;
    let mut with = |v: &Value| {
        values[k] = v.as_f64()?;
        bae_effects::with_stored(&def.match_name, data.as_ref(), slot, &values)
    };
    let edit = match edit {
        Edit::Live(v) => Edit::Live(with(v)?),
        Edit::Commit(v) => Edit::Commit(with(v)?),
        _ => return None,
    };
    Some((param_attr(data_id), edit))
}

/// What an edit of a parameter is where sliders show a group's in Details
/// ([`bae_effects::GroupSliders`]).
#[derive(Debug, PartialEq)]
pub enum GroupEdit {
    /// An edit of this parameter.
    Of(u32),
    /// These values, in one step.
    All(Vec<(u32, Value)>),
}

/// As in AE: the sliders on top edit the selected group in Details, and what
/// they hold themselves goes there first, so that choosing another group or
/// setting one of them to 0 loses nothing. `value`: a parameter's; `varies`:
/// whether it has keyframes or an expression. A group's stay as they are; with
/// some on a slider itself (AE has none there) so does everything: `None`, the
/// edit as it is.
pub fn group_edit(
    match_name: &str,
    id: u32,
    edit: &Edit,
    value: &mut dyn FnMut(u32) -> f64,
    varies: &dyn Fn(u32) -> bool,
) -> Option<GroupEdit> {
    use bae_effects::GroupSliders;
    let sliders = GroupSliders::of(match_name)?;
    if GroupSliders::SLIDERS.into_iter().any(varies) {
        return None;
    }
    let details = sliders.details(value(GroupSliders::MENU));
    let held = GroupSliders::SLIDERS.map(&mut *value);
    let slider = GroupSliders::SLIDERS.iter().position(|s| *s == id);
    let place = slider.or_else(|| details.iter().position(|d| *d == id));
    if held == [0.0; 4] {
        return slider.map(|k| GroupEdit::Of(details[k]));
    }
    let Edit::Commit(to) = edit else {
        return None;
    };
    if place.is_none() && id != GroupSliders::MENU {
        return None;
    }
    let mut all: Vec<_> = (details.into_iter().zip(held).enumerate())
        .filter(|(k, (id, _))| place != Some(*k) && !varies(*id))
        .map(|(_, (id, v))| (id, Value::Float(v)))
        .collect();
    all.extend(GroupSliders::SLIDERS.map(|id| (id, Value::Float(0.0))));
    all.push((place.map_or(id, |k| details[k]), to.clone()));
    Some(GroupEdit::All(all))
}

/// [`group_edit`] of parameter `id` as it is at `now`.
fn group_edit_at(
    side: &mut dyn ControlsSide,
    stage: &Stage,
    effect: &PrimPath,
    def: &EffectDef,
    id: u32,
    edit: &Edit,
    now: Time,
) -> Option<GroupEdit> {
    let mut value = |id| {
        let v = side.value(stage, effect, &param_attr(id), now);
        let v = v.or_else(|| def.param(id)?.default.clone());
        v.and_then(|v| v.as_f64()).unwrap_or(0.0)
    };
    let varies = |id| {
        let spec = query::attr_spec(stage, effect, &param_attr(id));
        spec.is_some_and(|s| s.is_animated() || s.expression.is_some())
    };
    group_edit(&def.match_name, id, edit, &mut value, &varies)
}

/// The parameter whose value the row of parameter `id` shows, edits and has its
/// menu and marks for: its own, or the selected group's in Details.
pub fn row_param(
    side: &mut dyn ControlsSide,
    stage: &Stage,
    effect: &PrimPath,
    def: &EffectDef,
    id: u32,
    now: Time,
) -> u32 {
    match group_edit_at(side, stage, effect, def, id, &Edit::None, now) {
        Some(GroupEdit::Of(detail)) => detail,
        _ => id,
    }
}

/// Hue/Saturation's Hue, Saturation and Lightness rows are named after the
/// range Channel Control shows (AE: Master Hue, Red Hue … Magenta Hue).
fn hue_saturation_label(def: &EffectDef, param: &EffectParamDef, channel: usize) -> Option<String> {
    if def.match_name != "ADBE HUE SATURATION" || !matches!(param.id, 4..=6) {
        return None;
    }
    const EN: [&str; 7] = [
        "Master", "Red", "Yellow", "Green", "Cyan", "Blue", "Magenta",
    ];
    const ZH: [&str; 7] = ["主", "红色", "黄色", "绿色", "青色", "蓝色", "洋红"];
    let what = (param.id - 4) as usize;
    let c = channel.min(6);
    Some(if chinese() {
        format!("{}{}", ZH[c], ["色相", "饱和度", "亮度"][what])
    } else {
        format!("{} {}", EN[c], ["Hue", "Saturation", "Lightness"][what])
    })
}

/// Hue/Saturation's Channel Range bars (a custom control AE starts open).
fn is_hue_range(def: &EffectDef, param: &EffectParamDef) -> bool {
    def.match_name == "ADBE HUE SATURATION" && param.id == 3
}

/// The Histogram row of Levels and of Levels (Individual Controls), which
/// twirls AE's histogram control open.
fn is_levels_histogram(def: &EffectDef, param: &EffectParamDef) -> bool {
    matches!(
        def.match_name.as_str(),
        "ADBE Easy Levels2" | "ADBE Pro Levels2"
    ) && param.id == 2
}

/// The parameters with `channel`'s (0 RGB … 4 Alpha) input black, input
/// white, gamma, output black and output white: Levels shows the chosen
/// channel's in 3–7; Levels (Individual Controls) has a group per channel.
pub(super) fn levels_ids(def: &EffectDef, channel: usize) -> [u32; 5] {
    if def.match_name == "ADBE Pro Levels2" {
        let base = 4 + 7 * channel.min(4) as u32;
        [base, base + 1, base + 2, base + 3, base + 4]
    } else {
        [3, 4, 5, 6, 7]
    }
}

/// Curves' Curves row, which twirls AE's curves control open.
fn is_curves(def: &EffectDef, param: &EffectParamDef) -> bool {
    def.match_name == "ADBE CurvesCustom" && param.id == 1
}

/// The group starting at `params[start]` with everything inside it, up to
/// its end.
pub(super) fn group_tree(params: &[EffectParamDef], start: usize) -> &[EffectParamDef] {
    let mut depth = 0usize;
    for (i, p) in params.iter().enumerate().skip(start + 1) {
        match p.kind {
            ParamKind::GroupStart => depth += 1,
            ParamKind::GroupEnd if depth == 0 => return &params[start..i],
            ParamKind::GroupEnd => depth -= 1,
            _ => {}
        }
    }
    &params[start..]
}

/// AE: Cmd-clicking a twirl opens or closes everything under it as well.
pub(super) fn recursive_click(ui: &Ui) -> bool {
    ui.input(|i| i.modifiers.command)
}

// AE 26's Effect Controls, measured at 100 % (from the panel's left edge).
/// The height of After Effects' rows, and of the controls in a row; a 1 pt dark rule
/// follows each parameter row (17 pt pitch).
pub const ROW_H: f32 = 16.0;

/// The value column's offset from the panel's left edge: AE 26.2 starts it at
/// half the panel's width plus 15 pt (175 at the default width; measured from
/// 260 pt to a maximized panel).
pub fn value_x(ui: &Ui, look: &Look) -> f32 {
    (look.value_x)(ui.max_rect().width())
}

/// Parameter names at the top level.
pub(super) const NAME_X: f32 = 50.0;

/// Rows stop short of the scroll bar's column.
pub const GUTTER: f32 = 17.0;

/// Indent per nested parameter group.
pub const STEP: f32 = 17.0;

/// A twirled-open slider: its range's row and the slider (AE: 17 + 24 pt).
pub(super) const SLIDER_AREA_H: f32 = 41.0;

/// The text of a row another parameter greys (AE 26.2.1).
pub const GREYED_TEXT: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);

/// The craft's part of the line `line` ([`Look::beside`]), after `edge`.
pub(super) fn beside(line: &Response, edge: f32, look: &Look) -> Rect {
    Rect::from_x_y_ranges(edge..=edge + look.beside, line.rect.y_range())
}

/// A line across the panel, `height` tall, laid out left to right. What does not fit in it goes
/// past the edge; the lines below stay as wide as the panel is, and so their columns where they
/// are (AE: the same for every effect).
pub(super) fn line<R>(
    ui: &mut Ui,
    height: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let size = vec2(ui.available_width(), height);
    let room = Rect::from_min_size(ui.cursor().min, size);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut own = ui.new_child(UiBuilder::new().max_rect(room));
    let inner = own.allocate_ui_with_layout(size, layout, add);
    let bottom = room.bottom().max(own.min_rect().bottom());
    ui.advance_cursor_after_rect(room.with_max_y(bottom));
    inner
}

/// One row, [`Look::row`] tall, laid out left to right with no spacing from
/// the panel's left edge (`left`), then the dark rule under it.
pub fn ae_row<R>(
    ui: &mut Ui,
    look: &Look,
    add: impl FnOnce(&mut Ui, f32) -> R,
) -> egui::InnerResponse<R> {
    let left = ui.max_rect().left();
    let right = ui.max_rect().right() - GUTTER;
    let inner = line(ui, look.row, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().interact_size.y = look.row;
        ui.set_min_height(look.row);
        add(ui, left)
    });
    if look.line > 0.0 {
        let top = ui.cursor().top();
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(left, top), pos2(right, top + look.line)),
            0.0,
            color::SEPARATOR,
        );
        ui.add_space(look.line);
    }
    inner
}

#[allow(clippy::too_many_arguments)]
pub(super) fn params(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    state: &mut ControlsState,
    look: &Look,
    of: &Controls,
    def: &EffectDef,
    now: Time,
    inside: usize,
) {
    let effect = &of.prim;
    side.above(ui, cx, of);
    if def.match_name == "ADBE Deflicker" && ui.button(tr("Set Frame")).clicked() {
        let local = side.key_time(cx.stage, effect, now);
        cx.invoke_with(
            "attr.set_at",
            json!({"path":effect,"attr":param_attr(9001),"time":local,"value":Value::Time(local)}),
        );
    }
    let plugin = dialog::registered(def);
    let revision = cx.stage.revision();
    if plugin.is_some()
        && state
            .asked
            .get(effect)
            .is_none_or(|(at, pass)| *at > revision || pass.is_lost(ui.ctx()))
        && dialog::controls_unasked(cx.stage, effect)
    {
        let pass = super::plugin_ui::Pass::now(ui.ctx());
        state.asked.insert(effect.clone(), (revision, pass));
        super::header::invoke_dialog(cx, effect, now, DialogAction::Update);
    }
    let controls = instance_controls(cx.stage, effect);
    let mut depth = inside + 1;
    // Depth at which a closed group hides its contents.
    let mut hidden_from: Option<usize> = None;
    for (index, param) in def.params.iter().enumerate() {
        let changed;
        let control = controls.as_ref().and_then(|map| map.get(&param.id));
        let param = if let Some(u) = control {
            let mut p = param.clone();
            p.name.clone_from(&u.name);
            p.flags.disabled = u.disabled;
            p.flags.hidden = u.hidden;
            if let (ParamKind::Popup { options }, Some(items)) = (&mut p.kind, &u.choices) {
                options.clone_from(items);
            }
            changed = p;
            &changed
        } else {
            param
        };
        match param.kind {
            ParamKind::GroupEnd => {
                depth = depth.saturating_sub(1).max(inside + 1);
                if hidden_from.is_some_and(|d| d > depth) {
                    hidden_from = None;
                }
                continue;
            }
            ParamKind::GroupStart => {
                if hidden_from.is_none() && param.flags.hidden {
                    hidden_from = Some(depth + 1);
                }
                if hidden_from.is_none() {
                    let mut open = state.group_open(effect, param);
                    ae_row(ui, look, |ui, left| {
                        values::goto(ui, left + 18.0 + STEP * depth.saturating_sub(1) as f32);
                        if widgets::disclosure(ui, &mut open).clicked() {
                            if recursive_click(ui) {
                                state.twirl_group(effect, def, index, open);
                            } else {
                                state.twirl_params(effect, def, std::slice::from_ref(param), open);
                            }
                        }
                        // AE: a group's name follows its twirl (greyed with
                        // what switches it off).
                        values::goto(ui, left + 27.0 + STEP * depth.saturating_sub(1) as f32);
                        let greyed = greyed_by(def, param, &mut |id| {
                            shown_value(side, cx.stage, effect, def, id, now)
                        });
                        let name = param_label(&def.match_name, param);
                        if greyed || param.flags.disabled {
                            ui.colored_label(GREYED_TEXT, name);
                        } else {
                            ui.label(name);
                        }
                    });
                    if !open {
                        hidden_from = Some(depth + 1);
                    }
                }
                depth += 1;
                continue;
            }
            _ => {}
        }
        let row = OwnRow {
            of,
            def,
            param,
            depth,
            now,
        };
        // (A tracker's say more than their parameters do: also of hidden ones.)
        let inside_open = hidden_from.is_none_or(|d| depth < d);
        if inside_open && side.own_row(ui, cx, row, look) {
            continue;
        }
        if param.flags.hidden || hidden_from.is_some_and(|d| depth >= d) {
            continue;
        }
        if hidden_by(def, param, &mut |id| {
            shown_value(side, cx.stage, effect, def, id, now)
        }) {
            continue;
        }
        if def.match_name == "ADBE Param EQ" && param.kind == ParamKind::Display {
            ui.label(param_label(&def.match_name, param));
            let rate = side.sample_rate();
            super::eq_response::show(ui, rate, |id| {
                side.value(cx.stage, effect, &param_attr(id), now)
                    .or_else(|| def.param(id)?.default.clone())
                    .and_then(|v| {
                        v.as_f64()
                            .or_else(|| v.as_bool().map(|b| f64::from(u8::from(b))))
                    })
                    .unwrap_or_default()
            });
            continue;
        }
        let own = plugin.as_ref().and_then(|fx| fx.own_control(param.id));
        let button = if matches!(param.kind, ParamKind::Button) {
            plugin
                .as_ref()
                .and_then(|fx| fx.button(param.id))
                .map(|caption| {
                    control
                        .and_then(|u| u.caption.as_deref())
                        .unwrap_or(caption)
                })
        } else {
            None
        };
        // (A row in a `Ui` of its own has other ids: only where it has to be gray.)
        if side.is_off(cx.stage, effect, def, param.id) {
            ui.add_enabled_ui(false, |ui| {
                param_row(ui, cx, side, state, look, row, button, own);
            });
        } else {
            param_row(ui, cx, side, state, look, row, button, own);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn param_row(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    state: &mut ControlsState,
    look: &Look,
    row: OwnRow<'_>,
    button: Option<&str>,
    own: Option<[f32; 2]>,
) {
    let OwnRow {
        of,
        def,
        param,
        depth,
        now,
    } = row;
    let effect = &of.prim;
    let stage = cx.stage;
    let attr = attr_of(def, row_param(side, stage, effect, def, param.id, now));
    let hue_channel = (def.match_name == "ADBE HUE SATURATION").then(|| {
        side.preview(effect, &param_attr(2))
            .or_else(|| side.value(cx.stage, effect, &param_attr(2), now))
            .and_then(|v| v.as_f64())
            .map_or(0, |c| (c as usize).clamp(1, 7) - 1)
    });
    let greyed = greyed_by(def, param, &mut |id| {
        shown_value(side, cx.stage, effect, def, id, now)
    });
    let disabled = param.flags.disabled || greyed;
    let unnamed = super::greyed::unnamed(&def.match_name, param.id, &mut |id| {
        shown_value(side, cx.stage, effect, def, id, now)
    });
    let label = hue_channel
        .and_then(|c| hue_saturation_label(def, param, c))
        .or_else(|| {
            super::greyed::label(&def.match_name, param.id, &mut |id| {
                shown_value(side, cx.stage, effect, def, id, now)
            })
        })
        .unwrap_or_else(|| param_label(&def.match_name, param));
    let spec = query::attr_spec(stage, effect, &attr)
        .cloned()
        .unwrap_or_default();
    let value = side
        .preview(effect, &attr)
        .or_else(|| {
            stored_shown(side, stage, effect, def, param.id, now)
                .map(|(.., values, k)| Value::Float(values[k]))
        })
        .or_else(|| side.value(stage, effect, &attr, now))
        .or_else(|| {
            let Some(layer) = layer_of(effect) else {
                return param.default.clone();
            };
            // Never set, a layer parameter that starts on the effect's own
            // layer is that layer (AE names it in the menu).
            if matches!(param.kind, ParamKind::Layer)
                && param.flags.default_ref == bae_model::effect::OWN_LAYER
            {
                return Some(Value::PrimRef(layer));
            }
            bae_motion::effect::instance_default(stage, &layer, param)
        });
    // The stopwatch of a stored-channels effect's data: turning it on keys
    // BAE's numbers holding what the controls show (so the keys interpolate
    // and the picture stays); turning it off leaves the controls showing the
    // data's current values (they give the shown slot again).
    let stopwatch_sync: Vec<(u32, Value)> = bae_effects::stored_channels(&def.match_name)
        .filter(|(_, data_id, _)| *data_id == param.id)
        .map(|(selector, data_id, shown_ids)| {
            let data = instance_value(side, stage, effect, data_id, now);
            let slot = shown_value(side, stage, effect, def, selector, now)
                .and_then(|v| v.as_f64())
                .map_or(0, |v| (v.max(1.0) as usize) - 1);
            if data_keyed(stage, effect, data_id) {
                let values = bae_effects::stored_shown(&def.match_name, data.as_ref(), slot)
                    .unwrap_or_default();
                return shown_ids
                    .zip(values.into_iter().map(Value::Float))
                    .collect();
            }
            let shown: Vec<f64> = shown_ids
                .map(|id| {
                    shown_value(side, stage, effect, def, id, now)
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0)
                })
                .collect();
            bae_effects::with_stored(&def.match_name, data.as_ref(), slot, &shown)
                .map(|numbers| vec![(data_id, numbers)])
                .unwrap_or_default()
        })
        .unwrap_or_default();
    // A layer's source menu (Source, Masks, Effects & Masks): its id, the
    // chosen option and the options.
    // AE plug-ins do not know of it: their definitions lack it, AE shows it all the same.
    let source_menu = matches!(param.kind, ParamKind::Layer)
        .then(|| {
            let id = bae_effects::layer_stage_id(param.id);
            let (options, first) = match def.param(id).map(|p| (&p.kind, &p.default)) {
                Some((ParamKind::Popup { options }, first)) => (options.clone(), first.clone()),
                None if is_ae_plugin(def) => {
                    let all = ["Source", "Masks", "Effects & Masks"];
                    (all.map(str::to_owned).to_vec(), None)
                }
                _ => return None,
            };
            let set = side.value(stage, effect, &param_attr(id), now);
            let current = match set.or(first) {
                Some(Value::Int(n)) => n,
                _ => 1,
            };
            Some((id, current, options))
        })
        .flatten();
    let mut stage_choice = None;
    let lumetri = def.match_name == "ADBE Lumetri";
    // Lumetri's custom controls open under their row (AE twirls them too).
    let hue_range = is_hue_range(def, param);
    let levels = is_levels_histogram(def, param);
    let curves = is_curves(def, param);
    let output_cycle = is_output_cycle(def, param);
    let area = (lumetri && super::lumetri::has_area(param.id))
        || hue_range
        || levels
        || curves
        || output_cycle
        || own.is_some();
    // One without a size is a usual row.
    let twirl = row_twirl(def, param).filter(|_| own.is_some() || !is_own(def, param));
    let open_now = twirl.is_some() && state.row_open(effect, def, param);
    if let Some([_, height]) = own
        && label.trim().is_empty()
    {
        // (A logo, a row of buttons.)
        own_control(ui, cx, side, state, row, &label, height, disabled);
        return;
    }
    let at = At {
        prim: effect,
        attr: &attr,
        now,
    };
    let mut edit = Edit::None;
    let expression = spec.expression.as_ref().is_some_and(|e| e.enabled);
    let line = ae_row(ui, look, |ui, left| {
        let x = left + STEP * depth.saturating_sub(1) as f32;
        if twirl.is_some() {
            values::goto(ui, x + 18.0);
            let mut open = open_now;
            if widgets::disclosure(ui, &mut open).clicked() {
                state.twirl_params(effect, def, std::slice::from_ref(param), open);
            }
        }
        // AE's layer and mask popups have no stopwatch.
        let animatable = param.kind.value_type().is_some()
            && !param.flags.cannot_animate
            && !matches!(param.kind, ParamKind::Layer | ParamKind::Path);
        if animatable {
            values::goto(ui, x + 32.5);
            let mut on = spec.is_animated();
            if widgets::stopwatch_for(ui, &mut on, &label).clicked() {
                let t = side.key_time(stage, effect, now);
                let sync: Vec<_> = stopwatch_sync
                    .iter()
                    .map(|(id, value)| json!({"path": effect, "attr": param_attr(*id), "time": t, "value": value}))
                    .collect();
                if !spec.is_animated() && !sync.is_empty() {
                    cx.invoke_with("attr.set_many", json!({"edits": sync}));
                }
                let on = !spec.is_animated();
                side.act(cx, Do::Animate { at, on });
                if spec.is_animated() && !sync.is_empty() {
                    cx.invoke_with("attr.set_many", json!({"edits": sync}));
                }
            }
        }
        // AE: a checkbox's name is beside the box, its name column is empty;
        // a name without a stopwatch starts where the stopwatch would be.
        values::goto(ui, x + if animatable { NAME_X } else { 27.0 });
        if !matches!(param.kind, ParamKind::Checkbox) {
            let w = (left + value_x(ui, look) - 4.0 - ui.cursor().left()).max(0.0);
            let (r, name) = ui.allocate_exact_size(vec2(w, look.row), Sense::click());
            let ink = if disabled { GREYED_TEXT } else { color::TEXT };
            let text = if unnamed { "" } else { label.as_str() };
            side.name(ui, cx, at, r, (text, ink), &name);
        } else {
            // A checkbox's name is beside its box: its marks stay at the end
            // of the (empty) name column, in line with the others, and so
            // does its row for the pointers on it.
            let w = (left + value_x(ui, look) - 4.0 - ui.cursor().left()).max(0.0);
            let row = Rect::from_min_size(ui.cursor().min, vec2(w, look.row));
            side.no_name(ui, cx, at, row);
        }
        // (Before the buttons take their part of the row.)
        let vx = left + value_x(ui, look);
        if animatable && (look.key_buttons || look.reset_buttons) {
            row_buttons(ui, cx, side, look, at, &label, &spec, value.as_ref(), param);
        }
        values::goto(ui, vx);
        if area {
            return;
        }
        if lumetri && let Some(caption) = super::lumetri::button_caption(param.id) {
            let width =
                (ui.max_rect().right() - GUTTER - 5.0 - ui.cursor().left()).clamp(60.0, 200.0);
            // AE's gray pill buttons. Auto Tone is not in BAE yet.
            let button = egui::Button::new(tr(caption))
                .min_size(vec2(width, ROW_H - 2.0))
                .fill(egui::Color32::from_gray(88))
                .corner_radius(ROW_H / 2.0);
            if ui.add_enabled(param.id != 18, button).clicked() {
                let time = side.key_time(stage, effect, now);
                let edits: Vec<_> = super::lumetri::reset_targets(param.id)
                    .iter()
                    .filter_map(|&id| Some(json!({"path": effect, "attr": param_attr(id), "time": time, "value": def.param(id)?.default.clone()?})))
                    .collect();
                cx.invoke_with("attr.set_many", json!({"edits": edits}));
            }
            return;
        }
        if def.match_name == "ADBE PS Arbitrary Map"
            && matches!(param.kind, ParamKind::ArbitraryData)
        {
            // AE's link beside the effect's name: a map or a curve file.
            if ui.button(tr("Options...")).clicked() {
                let time = side.key_time(stage, effect, now);
                cx.invoke_with(
                    "motion.effect.curves_open",
                    json!({"path": effect, "attr": param_attr(param.id), "time": time, "maps": true}),
                );
            }
            return;
        }
        if def.match_name.starts_with("ADBE OCIO ") {
            if param.id == 1 && matches!(param.kind, ParamKind::Button) {
                let is_cdl = def.match_name == "ADBE OCIO CDL Transform";
                let data_id = if is_cdl { 6 } else { 5 };
                let stored = side.value(stage, effect, &param_attr(data_id), now);
                let filename = stored.as_ref().and_then(|v| match v {
                    Value::Bytes(data) => data
                        .split(|b| *b == 0)
                        .next()
                        .and_then(|s| std::str::from_utf8(s).ok()),
                    _ => None,
                });
                if ui.button(filename.unwrap_or(tr("Open..."))).clicked() {
                    cx.invoke_with(
                        "motion.effect.open_color_file",
                        json!({"path":effect,"time":side.key_time(stage,effect,now),"cdl":is_cdl}),
                    );
                }
                return;
            }
            if param.name == "Reset Control" {
                if ui.button(tr("Reset")).clicked() {
                    side.act(cx, Do::Reset { of, now });
                }
                return;
            }
            if param.name == "Information" {
                // The configuration it goes by.
                let own = bae_render::project_working_space(cx.stage).ocio;
                let name = own.or_else(|| std::env::var("OCIO").ok());
                let name = name.filter(|n| !n.is_empty());
                let file = |n: &str| n.rsplit(['/', '\\']).next().unwrap_or(n).to_owned();
                let text = match &name {
                    Some(name) => format!("{} {}", tr("OCIO Configuration:"), file(name)),
                    None => tr("No OCIO configuration").to_owned(),
                };
                let line = ui.add(egui::Label::new(text).truncate());
                if let Some(name) = name {
                    line.on_hover_text(name);
                }
                return;
            }
        }
        if param.flags.disabled
            && matches!(param.kind, ParamKind::Layer | ParamKind::Path)
            && def.plugin.is_none()
        {
            // Layer / mask inputs the renderer does not feed yet.
            ui.colored_label(color::TEXT_DISABLED, tr("Not available in BAE yet"));
        } else {
            ui.add_enabled_ui(!disabled, |ui| {
                if let Some(own) = side.own_value(ui, cx, row, value.as_ref()) {
                    edit = own;
                    return;
                }
                if def.match_name == "ADBE MESH WARP" && param.id == 4 {
                    let mut number = |id: u32| {
                        side.value(stage, effect, &param_attr(id), now)
                            .or_else(|| def.param(id).and_then(|p| p.default.clone()))
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.)
                    };
                    edit = super::warp_grid::edit(
                        ui,
                        value.as_ref(),
                        [number(2) as usize, number(1) as usize],
                    );
                    return;
                }
                if let Some((_, current, options)) = &source_menu {
                    // AE 26: the layer menu and its source menu side by side.
                    let half =
                        ((value_right(ui) - ui.cursor().left()) / 2.0 - 2.0).clamp(50.0, 120.0);
                    let id = ui.id().with(("fx-param", effect.as_str(), param.id));
                    edit = layer_picker(ui, cx, side, effect, id, value.as_ref(), half);
                    let options: Vec<String> = options.iter().map(|o| tr(o).to_owned()).collect();
                    let text = options
                        .get(*current as usize - 1)
                        .cloned()
                        .unwrap_or_default();
                    stage_choice = popup_well(
                        ui,
                        id.with("stage"),
                        &label,
                        &text,
                        &options,
                        *current,
                        half,
                    );
                    return;
                }
                edit = value_control(
                    ui,
                    cx,
                    side,
                    row,
                    value.as_ref(),
                    &label,
                    expression,
                    button,
                );
            });
        }
    });
    if def.match_name == "ADBE Lumetri"
        && let Edit::Commit(Value::Color([r, g, b, a])) = &edit
        && let Some(curve) = bae_effects::LumetriCurve::from_param(param.id)
    {
        let curve_attr = param_attr(curve.id());
        let old = side.value(stage, effect, &curve_attr, now);
        let time = side.key_time(stage, effect, now);
        let points = curve.pick([*r, *g, *b], old.as_ref());
        cx.invoke_with(
            "attr.set_many",
            json!({"edits":[
                {"path":effect,"attr":attr,"time":time,"value":Value::Color([*r,*g,*b,*a])},
                {"path":effect,"attr":curve_attr,"time":time,"value":points}
            ]}),
        );
        side.let_go();
        return;
    }
    if let (Some((id, ..)), Some(n)) = (&source_menu, stage_choice) {
        side.edit(
            cx,
            effect,
            &param_attr(*id),
            now,
            Edit::Commit(Value::Int(n)),
        );
    }
    let rest = beside(&line.response, state.edge, look);
    side.row(ui, cx, at, &line.response, rest);
    if let Some([_, height]) = own {
        if open_now {
            own_control(ui, cx, side, state, row, &label, height, disabled);
        }
        return;
    }
    if output_cycle && open_now {
        let mut read = |id: u32| {
            side.preview(effect, &param_attr(id))
                .or_else(|| side.value(stage, effect, &param_attr(id), now))
                .or_else(|| def.param(id).and_then(|p| p.default.clone()))
        };
        let preset = read(10).and_then(|v| v.as_f64()).unwrap_or(1.0) as i64;
        let blend = !matches!(read(14), Some(Value::Bool(false)));
        let stops = bae_effects::colorama_output_cycle(preset, value.as_ref());
        let id = ui.id().with(("fx-output-cycle", effect.as_str()));
        if let Some(edit) = super::colorama::area(ui, id, &stops, blend) {
            // An edited wheel is the effect's own palette ([none]).
            if preset != 1 && matches!(edit, Edit::Commit(_)) {
                side.edit(
                    cx,
                    effect,
                    &param_attr(10),
                    now,
                    Edit::Commit(Value::Int(1)),
                );
            }
            side.edit(cx, effect, &attr, now, edit);
        }
        return;
    }
    if hue_range && open_now {
        let data = instance_value(side, stage, effect, 3, now);
        let mut read = |id: u32| {
            side.preview(effect, &param_attr(id))
                .or_else(|| side.value(stage, effect, &param_attr(id), now))
                .or_else(|| def.param(id).and_then(|p| p.default.clone()))
        };
        let channel = hue_channel.unwrap_or(0);
        let mut ranges =
            bae_effects::HueSaturationRange::from_value(data.as_ref()).unwrap_or_default();
        // Colorize on: the output bar is the one colour it makes.
        let colorize = match read(7) {
            Some(Value::Bool(true)) => {
                Some([8, 9, 10].map(|id| read(id).and_then(|v| v.as_f64()).unwrap_or(0.0)))
            }
            _ => None,
        };
        // Hue, Saturation and Lightness give the shown range's values, unless
        // the data is keyframed (it holds them then).
        if !data_keyed(stage, effect, 3) {
            ranges.values[channel] =
                [4, 5, 6].map(|id| read(id).and_then(|v| v.as_f64()).unwrap_or(0.0));
        }
        let id = ui.id().with(("fx-hue-range", effect.as_str()));
        if let Some(edit) = super::hue_range::area(ui, id, channel, &ranges, colorize) {
            side.edit(cx, effect, &attr, now, edit);
        }
        return;
    }
    if levels && open_now {
        let stored = stored_shown(side, stage, effect, def, 3, now).map(|s| s.3);
        let mut read = |id: u32| {
            side.preview(effect, &param_attr(id))
                .or_else(|| side.value(stage, effect, &param_attr(id), now))
                .or_else(|| def.param(id).and_then(|p| p.default.clone()))
                .and_then(|v| v.as_f64())
        };
        let channel = (read(1).unwrap_or(1.0) as usize).clamp(1, 5) - 1;
        let ids = levels_ids(def, channel);
        let values = match &stored {
            Some(v) => std::array::from_fn(|i| v.get(i).copied().unwrap_or(0.0)),
            None => ids.map(|id| read(id).unwrap_or(0.0)),
        };
        let histogram = side.histogram(ui, stage, effect, None);
        if histogram.is_none() {
            // The viewer takes it on its next frame.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        let id = ui.id().with(("fx-levels", effect.as_str()));
        if let Some((which, edit)) =
            super::levels::area(ui, id, histogram.as_deref(), channel, values)
        {
            let stored = stored_shown(side, stage, effect, def, ids[which], now);
            match stored.and_then(|stored| stored_edit(def, stored, &edit)) {
                Some((data, edit)) => side.edit(cx, effect, &data, now, edit),
                None => side.edit(cx, effect, &param_attr(ids[which]), now, edit),
            }
        }
        return;
    }
    if curves && open_now {
        let channel = side
            .preview(effect, &param_attr(2))
            .or_else(|| side.value(stage, effect, &param_attr(2), now))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        let id = ui.id().with(("fx-curves", effect.as_str()));
        let channel = (channel as usize).clamp(1, 5) - 1;
        let out = super::curves::area(ui, id, value.as_ref(), channel);
        for (target, edit) in out.edits {
            side.edit(cx, effect, &param_attr(target), now, edit);
        }
        // Auto: the viewer takes the effect's input histogram, then the
        // curve is set from it.
        let pending = id.with("auto");
        if out.auto {
            side.forget_histogram();
            ui.data_mut(|d| d.insert_temp(pending, channel));
        }
        if let Some(auto) = ui.data(|d| d.get_temp::<usize>(pending)) {
            let histogram = side.histogram(ui, stage, effect, Some(now));
            match histogram {
                Some(h) => {
                    ui.data_mut(|d| d.remove::<usize>(pending));
                    let settings = bae_effects::CurveSettings::from_value(value.as_ref());
                    let next = settings.auto(auto, &h.bins);
                    side.edit(cx, effect, &attr, now, Edit::Commit(next.to_value()));
                }
                None => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(30)),
            }
        }
        let time = side.key_time(stage, effect, now);
        match out.file {
            Some(super::curves::FileAction::Open) => cx.invoke_with(
                "motion.effect.curves_open",
                json!({"path": effect, "attr": attr, "time": time}),
            ),
            Some(super::curves::FileAction::Save) => {
                cx.invoke_with("motion.effect.curves_save", json!({"value": value}))
            }
            None => {}
        }
        return;
    }
    if area && open_now {
        let mut values = std::collections::HashMap::new();
        for id in [39, 42, 70, 106, 108, 110, 112]
            .into_iter()
            .chain(1001..=1017)
        {
            let attr = param_attr(id);
            let v = (side.preview(effect, &attr))
                .or_else(|| side.value(stage, effect, &attr, now))
                .or_else(|| def.param(id).and_then(|p| p.default.clone()));
            if let Some(v) = v {
                values.insert(id, v);
            }
        }
        let id = ui.id().with(("fx-area", effect.as_str(), param.id));
        for (target, edit) in super::lumetri::area(ui, id, param.id, &|id| values.get(&id).cloned())
        {
            side.edit(cx, effect, &param_attr(target), now, edit);
        }
        return;
    }
    // AE dims a greyed row's twirled-open slider or dial too, and it cannot
    // be dragged.
    if open_now {
        ui.add_enabled_ui(!disabled, |ui| {
            if let Some(range) = slider_range(stage, effect, param) {
                let indent = STEP * depth.saturating_sub(1) as f32;
                let shown = display_scale(stage, def, param);
                if let Some(e) =
                    slider_area(ui, shown, param, &label, range, value.as_ref(), indent)
                {
                    edit = e;
                }
            } else {
                ae_row(ui, look, |ui, left| {
                    let vx = left + value_x(ui, look);
                    values::goto(ui, vx);
                    if let Some(e) = expanded_control(ui, param, value.as_ref()) {
                        edit = e;
                    }
                });
            }
        });
    }
    if def.match_name == "ADBE Lumetri"
        && let Edit::Commit(Value::Color(sample)) = &edit
    {
        let changes = match param.id {
            70..=72 => Some(bae_effects::lumetri_key_edits(param.id, *sample, |id| {
                side.value(stage, effect, &param_attr(id), now)
            })),
            94 => bae_effects::lumetri_white_balance_settings(*sample).map(|[temp, tint]| {
                vec![
                    (94, Value::Color(*sample)),
                    (7, Value::Float(temp)),
                    (8, Value::Float(tint)),
                ]
            }),
            _ => None,
        };
        if let Some(changes) = changes {
            side.let_go();
            if !changes.is_empty() {
                let time = side.key_time(stage, effect, now);
                let edits: Vec<_> = changes.into_iter().map(|(id, value)|
                    json!({"path": effect, "attr": param_attr(id), "time": time, "value": value})).collect();
                cx.invoke_with("attr.set_many", json!({"edits": edits}));
            }
            return;
        }
    }
    // Hue/Saturation's Channel Control and Levels' Channel show the chosen
    // range's or channel's values (AE keeps every one's in the effect data).
    if let Some((selector, data_id, shown_ids)) = bae_effects::stored_channels(&def.match_name)
        && param.id == selector
        && let Edit::Commit(Value::Int(to)) = &edit
    {
        let data = side.value(stage, effect, &param_attr(data_id), now);
        let mut get = |id: u32| {
            side.value(stage, effect, &param_attr(id), now)
                .or_else(|| def.param(id).and_then(|p| p.default.clone()))
        };
        let from = get(selector).and_then(|v| v.as_f64()).unwrap_or(1.0);
        let shown: Vec<f64> = shown_ids
            .clone()
            .map(|id| get(id).and_then(|v| v.as_f64()).unwrap_or(0.0))
            .collect();
        if let Some((data, values)) = bae_effects::switch_stored_channel(
            &def.match_name,
            data.as_ref(),
            data_keyed(stage, effect, data_id),
            from.max(1.0) as usize,
            &shown,
            (*to).max(1) as usize,
        ) {
            let time = side.key_time(stage, effect, now);
            let mut edits = vec![(selector, Value::Int(*to))];
            edits.extend(data.map(|d| (data_id, d)));
            edits.extend(shown_ids.zip(values.into_iter().map(Value::Float)));
            let edits: Vec<_> = edits
                .into_iter()
                .map(|(id, value)| json!({"path": effect, "attr": param_attr(id), "time": time, "value": value}))
                .collect();
            cx.invoke_with("attr.set_many", json!({"edits": edits}));
            return;
        }
    }
    if let Some(GroupEdit::All(values)) =
        group_edit_at(side, stage, effect, def, param.id, &edit, now)
    {
        side.let_go();
        let time = side.key_time(stage, effect, now);
        let edits: Vec<_> = values
            .into_iter()
            .map(|(id, value)| json!({"path": effect, "attr": param_attr(id), "time": time, "value": value}))
            .collect();
        cx.invoke_with("attr.set_many", json!({"edits": edits}));
        return;
    }
    if let Some((data, edit)) = stored_shown(side, stage, effect, def, param.id, now)
        .and_then(|stored| stored_edit(def, stored, &edit))
    {
        side.edit(cx, effect, &data, now, edit);
        return;
    }
    side.edit(cx, effect, &attr, now, edit);
}

/// The buttons at the right end of a row: to the keyframes before and after and one for now,
/// and its reset. What follows in the row ends before them.
#[allow(clippy::too_many_arguments)]
fn row_buttons(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    look: &Look,
    at: At<'_>,
    label: &str,
    spec: &AttrSpec,
    value: Option<&Value>,
    param: &EffectParamDef,
) {
    let (nav, reset) = (
        if look.key_buttons { 40.0 } else { 0.0 },
        if look.reset_buttons { RESET_W } else { 0.0 },
    );
    let row = ui.max_rect();
    let right = row.right() - GUTTER;
    let place = Rect::from_x_y_ranges(
        right - nav - reset..=right,
        row.top()..=row.top() + look.row,
    );
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let build = UiBuilder::new()
        // (Two rows can be of one attribute: Scale and Scale Width.)
        .id_salt(("row-buttons", at.prim.as_str(), at.attr, param.id))
        .max_rect(place)
        .layout(layout);
    let buttons = &mut ui.new_child(build);
    buttons.spacing_mut().item_spacing.x = 0.0;
    if look.key_buttons && spec.is_animated() {
        let now = side.key_time(cx.stage, at.prim, at.now);
        let times = || spec.keyframes.keys().copied();
        let on = times().any(|t| t == now);
        let (before, after) = (times().any(|t| t < now), times().any(|t| t > now));
        match widgets::keyframe_nav_for(buttons, before, on, after, label) {
            Some(KeyNav::Prev) => side.act(cx, Do::ToKey { at, forward: false }),
            Some(KeyNav::Next) => side.act(cx, Do::ToKey { at, forward: true }),
            Some(KeyNav::Toggle) => {
                let to = value.filter(|_| !on);
                side.act(cx, Do::Key { at, to });
            }
            None => {}
        }
    }
    if let Some(to) = param.default.as_ref().filter(|_| look.reset_buttons) {
        let rect = Rect::from_min_max(pos2(right - reset, place.top()), place.right_bottom());
        let button = reset_button(buttons, rect, buttons.id().with("reset"), label);
        if button.clicked() {
            side.act(cx, Do::ResetValue { at, to });
        }
    }
    // (It is counted from the cursor, which is past the name.)
    ui.set_max_width(row.right() - nav - reset - ui.cursor().left());
}

/// How wide the button is that resets a row or an effect.
pub(super) const RESET_W: f32 = 16.0;

/// It, for what is called `name`.
pub(super) fn reset_button(ui: &Ui, rect: Rect, id: egui::Id, name: &str) -> Response {
    let button = ui.interact(rect, id, Sense::click());
    let button = button.labeled(
        egui::WidgetType::Button,
        &bae_ui::a11y::context(&[name, tr("Reset")]),
    );
    let ink = match button.hovered() {
        true => color::TEXT_STRONG,
        false => color::ICON,
    };
    let square = Rect::from_center_size(rect.center(), vec2(12.0, 12.0));
    bae_ui::icons::paint(ui.painter(), square, Icon::ResetValue, ink);
    button
}

#[allow(clippy::too_many_arguments)]
fn own_control(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    state: &mut ControlsState,
    row: OwnRow<'_>,
    label: &str,
    height: f32,
    disabled: bool,
) {
    let OwnRow {
        of,
        def,
        param,
        now,
        ..
    } = row;
    let effect = &of.prim;
    let stage = cx.stage;
    let playing = side.is_playing();
    let value = |p: &EffectParamDef| side.value(stage, effect, &param_attr(p.id), now);
    // It may draw what it keeps besides them.
    let kept = stage.prim(effect).map(|p| p.value(STATE_ATTR).cloned());
    let control = super::plugin_ui::Control {
        effect,
        param: param.id,
        label,
        height,
        enabled: !disabled,
        playing,
        now,
        values: def.params.iter().map(value).chain(kept).collect(),
    };
    if state.own.len() > 100 {
        state.own.clear();
    }
    let own = state.own.entry((effect.clone(), param.id)).or_default();
    super::plugin_ui::show(ui, cx, own, control);
}

//! The value of a parameter: what it is drawn as and changed with.

use bae_aex::effect::dialog::DialogAction;
use bae_model::effect::{ParamKind, param_attr};
use bae_model::{EffectDef, EffectParamDef, PrimPath, Stage, Value};
use bae_motion::query;
use bae_ui::theme::{self, color};
use bae_ui::widgets::{self, HotNumber};
use bae_ui::{Accessible as _, PanelContext, tr};
use egui::{Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use super::rows::{GREYED_TEXT, GUTTER, NAME_X, ROW_H, SLIDER_AREA_H};
use super::{ControlsSide, OwnRow};
use crate::effects::{chinese, layer_masks, popup_items};
use crate::values::{self, EXPRESSION_VALUE, Edit};

/// How a slider shows its value when that differs from the stored one: the
/// factor, the decimals and the offset (shown = (stored − offset) × factor).
/// AE 26.2 shows the Levels effects' input and output levels in the
/// project's units: 0–255 (one decimal) at 8 bpc, 0–32768 (one decimal) at
/// 16 bpc, 0–1 (four decimals) at 32 bpc; the effects keep 0–1. A fixed
/// slider with the percent flag shows its share of the valid range (Fill's
/// Opacity 0–1 as 0–100 %, Glow's Threshold 0–255 as 0–100 %).
pub(super) fn display_scale(
    stage: &Stage,
    def: &EffectDef,
    param: &EffectParamDef,
) -> Option<(f64, usize, f64)> {
    // CC Power Pin's Perspective is a fraction AE shows as a percentage.
    if def.match_name == "CC Power Pin" && param.id == 6 {
        return Some((100.0, 1, 0.0));
    }
    if let ParamKind::Slider {
        valid_min,
        valid_max,
        precision,
        display,
        ..
    } = &param.kind
        && display == "fraction"
        && valid_max > valid_min
    {
        return Some((
            100.0 / (valid_max - valid_min),
            usize::from(*precision),
            *valid_min,
        ));
    }
    let level = match def.match_name.as_str() {
        "ADBE Easy Levels2" => matches!(param.id, 3 | 4 | 6 | 7),
        "ADBE Pro Levels2" => {
            (4..=36).contains(&param.id) && matches!((param.id - 4) % 7, 0 | 1 | 3 | 4)
        }
        _ => false,
    };
    level.then(|| match bae_motion::project_settings::bit_depth(stage) {
        8 => (255.0, 1, 0.0),
        16 => (32768.0, 1, 0.0),
        _ => (1.0, 4, 0.0),
    })
}

/// AE 26's effect popup: a dark well from the value column toward the panel's
/// right, the choice clipped, a chevron; the list opens under it. Returns the
/// 1-based option picked. AE's "(-" options are separators (still counted).
fn popup_field(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    text: &str,
    options: &[String],
    current: i64,
    most: f32,
) -> Option<i64> {
    let width = (value_right(ui) - ui.cursor().left()).clamp(60.0, most);
    popup_well(ui, id, label, text, options, current, width)
}

/// Right edge of the value column's controls.
pub(super) fn value_right(ui: &Ui) -> f32 {
    ui.max_rect().right() - GUTTER - 5.0
}

/// [`popup_field`] `width` points wide.
pub(super) fn popup_well(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    text: &str,
    options: &[String],
    current: i64,
    width: f32,
) -> Option<i64> {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    let resp = resp.labeled_value(egui::WidgetType::ComboBox, label, text);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let ink = widgets::field_frame(p, rect, resp.hovered(), ui.is_enabled());
        // AE cuts the choice off at the chevron (no ellipsis).
        p.with_clip_rect(
            rect.with_max_x(rect.right() - 22.0)
                .intersect(ui.clip_rect()),
        )
        .text(
            pos2(rect.left() + 7.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            theme::body(),
            ink,
        );
        bae_ui::icons::paint(
            p,
            Rect::from_center_size(pos2(rect.right() - 11.0, rect.center().y), vec2(14.0, 14.0)),
            bae_ui::icons::Icon::ChevronDown,
            ink,
        );
    }
    let mut chosen = None;
    let popup = id.with("popup");
    let below = rect.left_bottom();
    egui::Popup::menu(&resp).id(popup).width(width).show(|ui| {
        // Too long for a small floating window: a system menu.
        let lines = || {
            let lines: Vec<Option<&str>> = options
                .iter()
                .map(|o| (!o.starts_with("(-")).then_some(o.as_str()))
                .collect();
            let selected = usize::try_from(current - 1).ok();
            bae_ui::native_menu::list(&lines, selected, |_| true)
        };
        match bae_ui::native_menu::instead_of_popup(ui, popup, below, lines) {
            bae_ui::native_menu::Outcome::Draw => {}
            outcome => {
                chosen = widgets::list_choice(ui, outcome).map(|i| i as i64 + 1);
                return;
            }
        }
        for (i, o) in options.iter().enumerate() {
            let n = i as i64 + 1;
            if o.starts_with("(-") {
                ui.separator();
                continue;
            }
            if ui.selectable_label(n == current, o).clicked() {
                chosen = Some(n);
            }
        }
    });
    chosen
}

/// The value column of one parameter (red when an expression drives it).
#[allow(clippy::too_many_arguments)]
pub(super) fn value_control(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    side: &mut dyn ControlsSide,
    row: OwnRow<'_>,
    value: Option<&Value>,
    label: &str,
    expression: bool,
    button: Option<&str>,
) -> Edit {
    let OwnRow {
        of,
        def,
        param,
        now,
        ..
    } = row;
    let effect = &of.prim;
    let id = ui.id().with(("fx-param", effect.as_str(), param.id));
    // Lumetri's selectors: a swatch and an eyedropper (white balance, the
    // HSL key colors and the curve hue pickers).
    if def.match_name == "ADBE Lumetri"
        && (matches!(param.id, 70..=72 | 94)
            || bae_effects::LumetriCurve::from_param(param.id).is_some())
    {
        return super::lumetri_curve::picker(ui, id, value, label);
    }
    match &param.kind {
        ParamKind::Slider {
            valid_min,
            valid_max,
            slider_min,
            slider_max,
            precision,
            integer,
            display,
        } => {
            let (scale, shown, offset) = display_scale(cx.stage, def, param).unwrap_or((
                1.0,
                if *integer { 0 } else { usize::from(*precision) },
                0.0,
            ));
            let model = (value.and_then(Value::as_f64).unwrap_or(0.0) - offset) * scale;
            let suffix = match display.as_str() {
                "percent" | "fraction" => "%",
                "degrees" => "°",
                _ => "",
            };
            let to_value = |v: f64| {
                if *integer {
                    Value::Int(v.round() as i64)
                } else {
                    Value::Float(v / scale + offset)
                }
            };
            match hot_number(
                ui,
                id,
                model,
                shown,
                (*valid_min - offset) * scale..=(*valid_max - offset) * scale,
                drag_step(((*slider_max - *slider_min) * scale).abs()),
                suffix,
                label,
                expression,
            ) {
                Num::None => Edit::None,
                Num::Live(v) => Edit::Live(to_value(v)),
                Num::Commit(v) => Edit::Commit(to_value(v)),
            }
        }
        // AE angles: revolutions + degrees (0x+30.0°), like Rotation.
        ParamKind::Angle => {
            let v = value.cloned().unwrap_or(Value::Float(0.0));
            values::value_editor(ui, id, "rotation", &v, 1, label, expression, None)
        }
        ParamKind::Checkbox => {
            let on = value.and_then(Value::as_bool).unwrap_or(false);
            let mut now_on = on;
            // AE: the box 1 pt into the value column, its text 4 pt after it
            // (the name, or AE's own box label where that differs).
            let text = bae_effects::box_label(&def.match_name, param.id)
                .map_or(label, |(en, zh)| if chinese() { zh } else { en });
            ui.add_space(1.0);
            if widgets::checkbox_spaced(ui, &mut now_on, text, 4.0).changed() {
                Edit::Commit(Value::Bool(now_on))
            } else {
                Edit::None
            }
        }
        ParamKind::Popup { .. } => {
            let options = popup_items(cx.stage, effect, def, param);
            let lut = (def.match_name == "ADBE Lumetri")
                .then(|| bae_effects::LumetriLut::from_menu(param.id))
                .flatten();
            let (mut raw, mut filename) = (popup_index(value), None);
            if let Some(slot) = lut
                && let Some(prim) = cx.stage.prim(effect)
            {
                let [first, second, file] = slot.parameters().map(param_attr);
                let asset = prim.value(&file);
                raw = slot.choice(prim.value(&first), prim.value(&second), asset);
                filename = bae_effects::LumetriLut::filename(asset).map(str::to_owned);
            }
            let current = if def.match_name.starts_with("ADBE OCIO ") && raw > options.len() as i64
            {
                1
            } else {
                raw.clamp(1, options.len().max(1) as i64)
            };
            let shown = options
                .get(current as usize - 1)
                .cloned()
                .unwrap_or_default();
            let text = if current == 2 {
                filename.as_deref().unwrap_or(&shown)
            } else {
                &shown
            };
            let chosen = popup_field(ui, id, label, text, &options, current, side.look().well);
            if let Some(slot) = lut {
                let needs_file = current > 4 || current == 2 && filename.is_none();
                if needs_file {
                    ui.label(tr("Load your own LUT"));
                }
                if chosen == Some(3) || needs_file && ui.button(tr("Browse...")).clicked() {
                    side.lut(cx, effect, slot, None);
                } else if let Some(n) = chosen
                    && n != current
                {
                    side.lut(cx, effect, slot, Some(n));
                }
                return Edit::None;
            }
            match chosen {
                Some(n) if n != current => Edit::Commit(Value::Int(n)),
                _ => Edit::None,
            }
        }
        ParamKind::Color | ParamKind::Point | ParamKind::Point3d => {
            let fallback = match param.kind {
                ParamKind::Color => Value::Color([1.0, 1.0, 1.0, 1.0]),
                ParamKind::Point => Value::Vec2([0.0, 0.0]),
                _ => Value::Vec3([0.0, 0.0, 0.0]),
            };
            let v = value.cloned().unwrap_or(fallback);
            let dims = if matches!(param.kind, ParamKind::Point3d) {
                3
            } else {
                2
            };
            if matches!(param.kind, ParamKind::Point | ParamKind::Point3d) {
                point_button(ui, side, effect, param.id, label);
            }
            values::value_editor(ui, id, "param", &v, dims, label, expression, None)
        }
        ParamKind::Layer => {
            let most = side.look().well;
            let width = (value_right(ui) - ui.cursor().left()).clamp(60.0, most);
            layer_picker(ui, cx, side, effect, id, value, width)
        }
        ParamKind::Path => mask_picker(ui, cx, effect, id, value),
        ParamKind::Button => {
            let enabled = button.is_some() && param.flags.supervise && !param.flags.disabled;
            let caption = button.filter(|c| !c.is_empty()).unwrap_or(label);
            if ui
                .add_enabled(enabled, egui::Button::new(caption))
                .clicked()
            {
                super::header::invoke_dialog(cx, effect, now, DialogAction::Button(param.id));
            }
            Edit::None
        }
        ParamKind::Text => text_field(
            ui,
            id,
            match value {
                Some(Value::String(s)) => s,
                _ => "",
            },
        ),
        ParamKind::ArbitraryData | ParamKind::CurvePoints => {
            ui.colored_label(color::TEXT_DISABLED, "—");
            Edit::None
        }
        ParamKind::GroupStart | ParamKind::GroupEnd | ParamKind::Display => Edit::None,
    }
}

/// A Point parameter's crosshair button (AE): on, the next click in the
/// Composition panel places the point; clicked again, it is off.
fn point_button(ui: &mut Ui, side: &mut dyn ControlsSide, effect: &PrimPath, id: u32, label: &str) {
    let Some(on) = side.is_placing(effect, id) else {
        return;
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, ROW_H), Sense::click());
    let resp = resp.labeled_toggle(egui::WidgetType::Button, label, on);
    let ink = if on || resp.hovered() {
        color::ACCENT
    } else {
        color::TEXT
    };
    bae_ui::icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(13.0, 13.0)),
        bae_ui::icons::Icon::EffectPoint,
        ink,
    );
    if resp.clicked() {
        side.place(effect, id, !on);
    }
    ui.add_space(9.0);
}

/// An effect's text parameter: previewed while typing, one command on Enter
/// or when focus leaves (one undo step, no relayout per key); Shift+Enter
/// breaks the line.
pub(super) fn text_field(ui: &mut Ui, id: egui::Id, model: &str) -> Edit {
    let key = id.with("typing");
    let mut text = ui
        .data(|d| d.get_temp::<String>(key))
        .unwrap_or_else(|| model.to_owned());
    let resp = ui.add(
        egui::TextEdit::multiline(&mut text)
            .id(id)
            .desired_rows(1)
            .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
    );
    let enter = |e: &egui::Event| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none());
    if resp.has_focus() && ui.input(|i| i.events.iter().any(enter)) {
        ui.memory_mut(|m| m.surrender_focus(id));
    }
    if resp.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(key));
        if text != model {
            return Edit::Commit(Value::String(text));
        }
    } else if resp.changed() {
        ui.data_mut(|d| d.insert_temp(key, text.clone()));
        return Edit::Live(Value::String(text));
    }
    Edit::None
}

/// The twirled-open row: a slider over AE's slider range, or an angle dial.
/// A twirled-open slider as AE 26 draws it: the range's ends on a row under
/// the parameter (at the name column and the right edge), the slider across
/// the panel below them.
pub(super) fn slider_area(
    ui: &mut Ui,
    shown: Option<(f64, usize, f64)>,
    param: &EffectParamDef,
    label: &str,
    [min, max]: [f64; 2],
    value: Option<&Value>,
    indent: f32,
) -> Option<Edit> {
    let ParamKind::Slider {
        precision, integer, ..
    } = &param.kind
    else {
        return None;
    };
    let (scale, decimals, offset) = shown.unwrap_or((1.0, usize::from(*precision), 0.0));
    let left = ui.max_rect().left() + NAME_X + indent;
    let right = ui.max_rect().right() - GUTTER - 8.0;
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), SLIDER_AREA_H), Sense::hover());
    let labels_y = rect.top() + ROW_H / 2.0;
    let p = ui.painter();
    for (x, align, end) in [
        (left, egui::Align2::LEFT_CENTER, min),
        (right, egui::Align2::RIGHT_CENTER, max),
    ] {
        p.text(
            pos2(x, labels_y),
            align,
            format!("{:.decimals$}", (end - offset) * scale),
            theme::body(),
            if ui.is_enabled() {
                color::TEXT
            } else {
                GREYED_TEXT
            },
        );
    }
    let track = Rect::from_min_max(pos2(left, rect.top() + ROW_H), pos2(right, rect.bottom()));
    let mut v = value.and_then(Value::as_f64).unwrap_or(0.0);
    let resp = widgets::ae_slider(ui, track, &mut v, min..=max, label);
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(rect.left(), rect.bottom()),
            pos2(rect.right() - GUTTER, rect.bottom() + 1.0),
        ),
        0.0,
        color::SEPARATOR,
    );
    ui.add_space(1.0);
    let to_value = |v: f64| {
        if *integer {
            Value::Int(v.round() as i64)
        } else {
            Value::Float(v)
        }
    };
    if resp.drag_stopped_by(egui::PointerButton::Primary)
        || (resp.changed() && !resp.dragged_by(egui::PointerButton::Primary))
    {
        Some(Edit::Commit(to_value(v)))
    } else if resp.dragged_by(egui::PointerButton::Primary) {
        Some(Edit::Live(to_value(v)))
    } else {
        None
    }
}

pub(super) fn expanded_control(
    ui: &mut Ui,
    param: &EffectParamDef,
    value: Option<&Value>,
) -> Option<Edit> {
    match &param.kind {
        ParamKind::Angle => {
            let v = value.and_then(Value::as_f64).unwrap_or(0.0);
            bae_ui::read_only::lockable(ui, |ui| angle_dial(ui, v))
        }
        _ => None,
    }
}

/// AE's angle dial: 0° up, clockwise; dragging keeps the revolutions.
fn angle_dial(ui: &mut Ui, v: f64) -> Option<Edit> {
    let size = 44.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    let c = rect.center();
    let radius = size / 2.0 - 3.0;
    let p = ui.painter();
    p.circle_stroke(c, radius, egui::Stroke::new(1.5, color::TEXT));
    let a = (v.to_radians() - std::f64::consts::FRAC_PI_2) as f32;
    p.line_segment(
        [c, c + vec2(a.cos(), a.sin()) * radius],
        egui::Stroke::new(2.0, color::ACCENT),
    );
    let pointer = resp.interact_pointer_pos()?;
    let d = pointer - c;
    let deg = (f64::from(d.y).atan2(f64::from(d.x)).to_degrees() + 90.0).rem_euclid(360.0);
    let revs = (v / 360.0).floor();
    let value = Value::Float(revs * 360.0 + deg);
    if resp.drag_stopped_by(egui::PointerButton::Primary) || resp.clicked() {
        Some(Edit::Commit(value))
    } else if resp.dragged_by(egui::PointerButton::Primary) {
        Some(Edit::Live(value))
    } else {
        None
    }
}

fn popup_index(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Int(i)) => *i,
        Some(Value::Float(f)) => f.round() as i64,
        _ => 1,
    }
}

/// A Layer parameter: "None" or a layer of the same comp (AE).
pub(super) fn layer_picker(
    ui: &mut Ui,
    cx: &PanelContext<'_>,
    side: &dyn ControlsSide,
    effect: &PrimPath,
    id: egui::Id,
    value: Option<&Value>,
    width: f32,
) -> Edit {
    let items = side.layers(cx.stage, effect);
    prim_picker(ui, cx, id, value, &items, width)
}

/// A Path parameter: "None" or a mask of the effect's layer (AE).
fn mask_picker(
    ui: &mut Ui,
    cx: &PanelContext<'_>,
    effect: &PrimPath,
    id: egui::Id,
    value: Option<&Value>,
) -> Edit {
    let items: Vec<_> = layer_masks(cx.stage, effect)
        .into_iter()
        .map(|m| {
            let name = query::display_name_of(cx.stage, &m);
            (m, name)
        })
        .collect();
    let width = (value_right(ui) - ui.cursor().left()).clamp(60.0, 200.0);
    prim_picker(ui, cx, id, value, &items, width)
}

/// "None" or one of `items` (prim, menu text) in AE's popup well, `width`
/// points wide. A reference to a prim that no longer exists shows as "None";
/// choosing "None" writes an empty string.
fn prim_picker(
    ui: &mut Ui,
    cx: &PanelContext<'_>,
    id: egui::Id,
    value: Option<&Value>,
    items: &[(PrimPath, String)],
    width: f32,
) -> Edit {
    let current = match value {
        Some(Value::PrimRef(p)) if cx.stage.prim(p).is_some() => Some(p),
        _ => None,
    };
    let shown = current.map_or_else(
        || tr("None").to_owned(),
        |p| query::display_name_of(cx.stage, p),
    );
    let options: Vec<String> = std::iter::once(tr("None").to_owned())
        .chain(items.iter().map(|(_, text)| text.clone()))
        .collect();
    let index = current
        .and_then(|c| items.iter().position(|(p, _)| p == c))
        .map_or(1, |i| i as i64 + 2);
    match popup_well(ui, id, &shown, &shown, &options, index, width) {
        Some(1) => Edit::Commit(Value::String(String::new())),
        Some(n) => Edit::Commit(Value::PrimRef(items[n as usize - 2].0.clone())),
        None => Edit::None,
    }
}

pub(super) enum Num {
    None,
    Live(f64),
    Commit(f64),
}

/// How much a parameter changes per pixel dragged, as AE: a hundredth of the
/// order of magnitude of its slider range, not of its valid range (AE 26.2
/// measured: slider 0–2 → 0.01, 3–20 and 0–50 → 0.1, 0–960 → 1). Shift and
/// Command multiply it by 10 and 0.1 ([`HotNumber`]). Dragging is not held
/// to the slider range; the valid range clamps it.
pub(super) fn drag_step(slider_span: f64) -> f64 {
    if !(slider_span.is_finite() && slider_span > 0.0) {
        return 0.01;
    }
    // The small bias keeps exact powers of ten (log10(1000) = 2.999…) on
    // their own decade.
    10f64.powi((slider_span.log10() + 1e-9).floor() as i32 - 2)
}

/// A hot number clamped to the valid range, changing by `step` per pixel
/// dragged ([`drag_step`]); one command per drag.
#[allow(clippy::too_many_arguments)]
pub(super) fn hot_number(
    ui: &mut Ui,
    id: egui::Id,
    model: f64,
    decimals: usize,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    suffix: &str,
    name: &str,
    expression: bool,
) -> Num {
    let key = id.with("scrub");
    let mut v = ui.data(|d| d.get_temp::<f64>(key)).unwrap_or(model);
    let speed = step;
    let resp = ui
        .push_id(id, |ui| {
            ui.add(
                HotNumber::new(&mut v)
                    .tint(if expression {
                        EXPRESSION_VALUE
                    } else {
                        color::ACCENT
                    })
                    .decimals(decimals)
                    .speed(speed)
                    .range(range)
                    .suffix(suffix)
                    .label(name),
            )
        })
        .inner;
    if resp.drag_stopped_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.remove::<f64>(key));
        return Num::Commit(v);
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(key, v));
        return Num::Live(v);
    }
    if resp.changed() {
        return Num::Commit(v);
    }
    Num::None
}

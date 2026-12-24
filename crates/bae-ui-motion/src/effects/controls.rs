//! The Effect Controls panel (F3) content: every effect of the selected layer
//! with AE's header (twirl, fx switch, name, Reset, About) and its parameters
//! drawn from the effect definition — sliders with AE's slider range and
//! precision, angles (revolutions + degrees), checkboxes, colours, popups,
//! points, layer pickers, parameter groups. Edits run the same commands as the
//! timeline (`attr.set_at`, `attr.set_animated`; one undo step per drag).

use std::collections::HashSet;

use bae_aex::effect::dialog::{self, DialogAction};
use bae_model::effect::{ParamKind, STATE_ATTR, param_attr};
use bae_model::{EffectDef, EffectParamDef, PrimPath, Time, Value};
use bae_motion::query;
use bae_ui::theme::{self, color};
use bae_ui::widgets::{self, HotNumber};
use bae_ui::{Accessible as _, PanelContext, tr};
use egui::{Color32, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

use crate::common::{self, Edit, EvalCache};
use crate::session::SharedSession;

/// Panel-local view state (twirled effects and parameters).
#[derive(Default)]
pub(crate) struct ControlsState {
    rename: Option<(PrimPath, String)>,
    /// Collapsed effects (AE shows new effects expanded).
    collapsed: HashSet<String>,
    pub(crate) show_presets: bool,
    /// Parameters whose slider / dial row is shown.
    open_params: HashSet<String>,
    /// Parameter groups twirled away from their default (open, or closed for
    /// AE's start-collapsed groups).
    toggled_groups: HashSet<String>,
    /// AE plug-ins asked which controls to show (an effect from an After
    /// Effects project, or of a BAE before it asked), at which revision:
    /// another project starts again.
    asked: std::collections::HashMap<PrimPath, (u64, super::plugin_ui::Pass)>,
    /// The controls plug-ins draw themselves, by effect and parameter.
    own: std::collections::HashMap<(PrimPath, u32), super::plugin_ui::Own>,
}

impl ControlsState {
    /// Twirls an effect open or closed (AE: Right / Left in Effect Controls).
    pub(crate) fn set_open(&mut self, effect: &PrimPath, open: bool) {
        if open {
            self.collapsed.remove(effect.as_str());
        } else {
            self.collapsed.insert(effect.as_str().to_owned());
        }
    }

    pub(crate) fn is_open(&self, effect: &PrimPath) -> bool {
        !self.collapsed.contains(effect.as_str())
    }

    /// Opens or closes `effect` with all its groups and twirled rows (AE:
    /// Cmd+` on the selected effects, Cmd-clicking the effect's twirl).
    pub(crate) fn twirl_all(&mut self, effect: &PrimPath, def: &EffectDef, open: bool) {
        self.set_open(effect, open);
        self.twirl_params(effect, def, &def.params, open);
    }

    /// Opens or closes the group at `def.params[index]` with everything in
    /// it (AE: Cmd-clicking the group's twirl).
    pub(crate) fn twirl_group(
        &mut self,
        effect: &PrimPath,
        def: &EffectDef,
        index: usize,
        open: bool,
    ) {
        self.twirl_params(effect, def, group_tree(&def.params, index), open);
    }

    /// Whether the group `group` shows its contents (AE's START_COLLAPSED
    /// groups open only when twirled).
    pub(crate) fn group_open(&self, effect: &PrimPath, group: &EffectParamDef) -> bool {
        group.flags.collapsed == self.toggled_groups.contains(&param_key(effect, group))
    }

    /// Whether `param`'s row is twirled open (its slider, dial or area shown).
    pub(crate) fn row_open(
        &self,
        effect: &PrimPath,
        def: &EffectDef,
        param: &EffectParamDef,
    ) -> bool {
        row_twirl(def, param)
            .is_some_and(|default| default != self.open_params.contains(&param_key(effect, param)))
    }

    /// Opens or closes every group and twirled row in `params`.
    fn twirl_params(
        &mut self,
        effect: &PrimPath,
        def: &EffectDef,
        params: &[EffectParamDef],
        open: bool,
    ) {
        for p in params {
            // Both sets hold what is twirled away from its default.
            let (toggled, default) = if matches!(p.kind, ParamKind::GroupStart) {
                (&mut self.toggled_groups, !p.flags.collapsed)
            } else if let Some(default) = row_twirl(def, p) {
                (&mut self.open_params, default)
            } else {
                continue;
            };
            let key = param_key(effect, p);
            if open == default {
                toggled.remove(&key);
            } else {
                toggled.insert(key);
            }
        }
    }
}

fn param_key(effect: &PrimPath, param: &EffectParamDef) -> String {
    format!("{effect}#{}", param.id)
}

/// Whether `param`'s row has a twirl, and then whether it starts open:
/// sliders and angles show their slider or dial when twirled and start as
/// their definition says (AE's `COLLAPSE_TWIRLY`; the built-in effects carry
/// AE 26.2's states), Lumetri's custom areas start open unless collapsed and
/// the other custom controls start open.
fn row_twirl(def: &EffectDef, param: &EffectParamDef) -> Option<bool> {
    if def.match_name == "ADBE Lumetri" && super::lumetri_ui::has_area(param.id) {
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

/// Colorama's Output Cycle row, which twirls AE's colour wheel open.
fn is_output_cycle(def: &EffectDef, param: &EffectParamDef) -> bool {
    def.match_name == "APC Colorama" && param.id == 12
}

/// Whether AE greys `param` because another parameter switches it off (see
/// `greyed`).
fn greyed_by(
    def: &EffectDef,
    param: &EffectParamDef,
    read: &mut dyn FnMut(u32) -> Option<Value>,
) -> bool {
    super::greyed::greyed(&def.match_name, param.id, read)
}

/// Whether AE 26.2 leaves `param` out of Effect Controls for now: Roto
/// Brush shows Quality only for Version 2.0, and never its Strokes (a Timeline
/// group).
fn hidden_by(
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
    session: &SharedSession,
    eval: &mut EvalCache,
    stage: &bae_model::Stage,
    effect: &PrimPath,
    def: &EffectDef,
    id: u32,
    now: Time,
) -> Option<Value> {
    preview(session, effect, &param_attr(id))
        .or_else(|| common::current_value(eval.get(stage), stage, effect, &param_attr(id), now))
        .or_else(|| {
            let layer = bae_motion::effect::layer_of_effect(effect)?;
            bae_motion::effect::instance_default(stage, &layer, def.param(id)?)
        })
}

/// The warning for an effect the graphics driver takes no shader of, or that drew with
/// fewer pictures or fewer particles than its settings ask for: only while they still ask for
/// more (frames in the cache do not render again when the settings go back).
pub(super) fn short_of_memory(
    session: &SharedSession,
    eval: &mut EvalCache,
    stage: &bae_model::Stage,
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
    let eval = std::cell::RefCell::new(eval);
    let value = |id| {
        let eval = &mut eval.borrow_mut();
        let v = shown_value(session, eval, stage, effect, def, id, now);
        v.and_then(|v| v.as_f64())
    };
    if let Some(drawn) = drawn
        && bae_effects::things_asked(&def.match_name, &value)? > drawn as f64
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

/// The value `attr` of `effect` is being dragged to. The session is free again
/// when this returns: in one expression with what follows it stays locked for
/// all of it, and whatever locks it there waits for ever.
fn preview(session: &SharedSession, effect: &PrimPath, attr: &str) -> Option<Value> {
    session.lock().preview_value(effect, attr).cloned()
}

/// `id`'s value the instance holds now (live while it is dragged), without
/// the definition's default.
fn instance_value(
    session: &SharedSession,
    eval: &mut EvalCache,
    stage: &bae_model::Stage,
    effect: &PrimPath,
    id: u32,
    now: Time,
) -> Option<Value> {
    preview(session, effect, &param_attr(id))
        .or_else(|| common::current_value(eval.get(stage), stage, effect, &param_attr(id), now))
}

/// Whether `effect`'s parameter `id` has keyframes.
fn data_keyed(stage: &bae_model::Stage, effect: &PrimPath, id: u32) -> bool {
    query::attr_spec(stage, effect, &param_attr(id)).is_some_and(|s| s.is_animated())
}

/// A shown parameter of a [`bae_effects::stored_channels`] effect whose data
/// is keyframed BAE numbers (AE: the controls then show and edit the data):
/// the data's parameter and value, the slot shown, the shown values (from
/// the data, at `now`) and `id`'s place in them.
pub(crate) type Stored = (u32, Option<Value>, usize, Vec<f64>, usize);

pub(crate) fn stored_shown(
    session: &SharedSession,
    eval: &mut EvalCache,
    stage: &bae_model::Stage,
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
    let data = instance_value(session, eval, stage, effect, data_id, now);
    let slot = shown_value(session, eval, stage, effect, def, selector, now)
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
pub(crate) fn stored_edit(def: &EffectDef, stored: Stored, edit: &Edit) -> Option<(String, Edit)> {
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
pub(crate) enum GroupEdit {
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
pub(crate) fn group_edit(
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
    eval: &mut EvalCache,
    stage: &bae_model::Stage,
    effect: &PrimPath,
    def: &EffectDef,
    id: u32,
    edit: &Edit,
    now: Time,
) -> Option<GroupEdit> {
    let mut value = |id| {
        let v = common::current_value(eval.get(stage), stage, effect, &param_attr(id), now);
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
pub(crate) fn row_param(
    eval: &mut EvalCache,
    stage: &bae_model::Stage,
    effect: &PrimPath,
    def: &EffectDef,
    id: u32,
    now: Time,
) -> u32 {
    match group_edit_at(eval, stage, effect, def, id, &Edit::None, now) {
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
    Some(if super::chinese() {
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
fn levels_ids(def: &EffectDef, channel: usize) -> [u32; 5] {
    if def.match_name == "ADBE Pro Levels2" {
        let base = 4 + 7 * channel.min(4) as u32;
        [base, base + 1, base + 2, base + 3, base + 4]
    } else {
        [3, 4, 5, 6, 7]
    }
}

/// How a slider shows its value when that differs from the stored one: the
/// factor, the decimals and the offset (shown = (stored − offset) × factor).
/// AE 26.2 shows the Levels effects' input and output levels in the
/// project's units: 0–255 (one decimal) at 8 bpc, 0–32768 (one decimal) at
/// 16 bpc, 0–1 (four decimals) at 32 bpc; the effects keep 0–1. A fixed
/// slider with the percent flag shows its share of the valid range (Fill's
/// Opacity 0–1 as 0–100 %, Glow's Threshold 0–255 as 0–100 %).
fn display_scale(
    stage: &bae_model::Stage,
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

/// Curves' Curves row, which twirls AE's curves control open.
fn is_curves(def: &EffectDef, param: &EffectParamDef) -> bool {
    def.match_name == "ADBE CurvesCustom" && param.id == 1
}

/// The group starting at `params[start]` with everything inside it, up to
/// its end.
fn group_tree(params: &[EffectParamDef], start: usize) -> &[EffectParamDef] {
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
fn recursive_click(ui: &Ui) -> bool {
    ui.input(|i| i.modifiers.command)
}

// AE 26's Effect Controls, measured at 100 % (from the panel's left edge).
/// Row height; a 1 pt dark rule follows each parameter row (17 pt pitch).
const ROW_H: f32 = 16.0;
/// The value column's offset from the panel's left edge: AE 26.2 starts it at
/// half the panel's width plus 15 pt (175 at the default width; measured from
/// 260 pt to a maximized panel).
fn value_x(ui: &Ui) -> f32 {
    (ui.max_rect().width() / 2.0 + 15.0).round()
}
/// Parameter names at the top level.
const NAME_X: f32 = 50.0;
/// Rows stop short of the scroll bar's column.
pub(super) const GUTTER: f32 = 17.0;
/// Indent per nested parameter group.
const STEP: f32 = 17.0;
/// AE's warning triangle (an 8-bpc effect in a deeper project).
const DEPTH_WARNING: Color32 = Color32::from_rgb(0xe8, 0xc4, 0x1c);
/// A twirled-open slider: its range's row and the slider (AE: 17 + 24 pt).
const SLIDER_AREA_H: f32 = 41.0;
/// The text of a row another parameter greys (AE 26.2.1).
const GREYED_TEXT: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);

/// The rows of the 3D Camera Tracker's analysis: what it does, and AE's
/// Analyze, Cancel and Create Camera buttons.
fn camera_rows(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    effect: &PrimPath,
    param: u32,
    depth: usize,
    now: Time,
) -> bool {
    use crate::tracker::camera::{ANALYZE, CANCEL, CREATE_CAMERA, RESULT, press, rows};
    if !matches!(param, ANALYZE | CANCEL | CREATE_CAMERA | RESULT) {
        return false;
    }
    for row in rows(cx, effect, param) {
        ae_row(ui, |ui, left| {
            goto(ui, left + 27.0 + STEP * depth.saturating_sub(1) as f32);
            let end = left + value_x(ui) - 4.0;
            let Some((caption, enabled)) = row.button else {
                ui.label(row.text);
                return;
            };
            let size = vec2((end - ui.cursor().left()).max(0.0), ROW_H);
            let text = egui::RichText::new(&row.text).color(GREYED_TEXT);
            let label = egui::Label::new(text).truncate().halign(egui::Align::Min);
            ui.allocate_ui(size, |ui| ui.add(label));
            goto(ui, left + value_x(ui));
            let width = (ui.max_rect().right() - GUTTER - 5.0 - ui.cursor().left()).max(60.0);
            let button = egui::Button::new(tr(caption))
                .min_size(vec2(width, ROW_H - 2.0))
                .fill(Color32::from_gray(if enabled { 88 } else { 50 }))
                .corner_radius(ROW_H / 2.0);
            if ui.add_enabled(enabled, button).clicked() {
                press(ui.ctx(), cx, effect, param, now);
            }
        });
    }
    true
}

/// One AE row: [`ROW_H`] tall, laid out left to right with no spacing from
/// the panel's left edge (`left`), then the dark rule under it.
fn ae_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui, f32) -> R) -> egui::InnerResponse<R> {
    let left = ui.max_rect().left();
    let right = ui.max_rect().right() - GUTTER;
    let size = vec2(ui.available_width(), ROW_H);
    let inner = ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.spacing_mut().interact_size.y = ROW_H;
            ui.set_min_height(ROW_H);
            add(ui, left)
        },
    );
    let top = ui.cursor().top();
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(left, top), pos2(right, top + 1.0)),
        0.0,
        color::SEPARATOR,
    );
    ui.add_space(1.0);
    inner
}

use crate::common::goto;

/// Draws the effects of `layer` at comp time `now`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    eval: &mut EvalCache,
    state: &mut ControlsState,
    layer: &PrimPath,
    now: Time,
) -> bool {
    let effects = bae_motion::effect::effects_of(cx.stage, layer);
    if effects.is_empty() {
        return false;
    }
    let registries = super::registries(cx.resources);
    if cx.focused && state.rename.is_none() && bae_ui::panel_key_pressed(ui, egui::Key::Enter) {
        let s = session.lock();
        if let Some(effect) = effects.iter().find(|p| s.selected_effects.contains(p)) {
            state.rename = Some((effect.clone(), super::instance_name(cx.stage, effect)));
        }
    }
    for effect in &effects {
        let match_name = cx
            .stage
            .prim(effect)
            .and_then(|v| query::static_value(&v, "match_name"))
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let def = registries.as_ref().and_then(|r| r.def(&match_name));
        let warning = super::below_project_depth(cx.stage, &match_name)
            .then(|| tr("This effect works in 8 bits per channel").to_owned())
            .or_else(|| {
                let def = def.as_deref()?;
                short_of_memory(session, eval, cx.stage, effect, def, now)
            });
        let shown = def.as_deref();
        header(ui, cx, state, effect, shown, &match_name, now, warning);
        if match_name == bae_motion::camera_track::MATCH_NAME {
            crate::tracker::camera::update(ui, cx, effect);
        }
        if state.collapsed.contains(effect.as_str()) {
            continue;
        }
        if state.show_presets {
            widgets::menu_button(ui, tr("Animation Presets"), |ui| {
                let indexed = cx
                    .resources
                    .get::<std::sync::Arc<crate::presets::PresetIndex>>()
                    .map(|index| {
                        index.refresh(false);
                        index.entries()
                    })
                    .unwrap_or_default();
                let mut available = false;
                for preset in indexed.iter() {
                    if preset.effect.as_ref() != Some(&match_name) {
                        continue;
                    }
                    available = true;
                    if ui.button(&preset.name).clicked() {
                        let time = query::to_key_time(cx.stage, effect, now);
                        let parts = preset.parts();
                        let values = parts.effects.iter().flat_map(|e| &e.values);
                        let edits: Vec<_> = values.map(|(attr,value)| {
                            json!({"path":effect,"time":time,"attr":attr,"value":value})
                        }).collect();
                        if !edits.is_empty() {
                            cx.invoke_with("attr.set_many", json!({"edits":edits}));
                        }
                        ui.close();
                    }
                }
                if !available {
                    ui.add_enabled(false, egui::Button::new(tr("None")));
                }
            });
        }
        match def {
            Some(def) => params(ui, cx, session, eval, state, effect, &def, now),
            None => {
                // Missing effect (plugin not installed): values stay untouched.
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    let text = match bae_model::effect::left_out(&match_name) {
                        Some(name) => tr("BAE does not support {name}").replace("{name}", name),
                        None => tr("Missing effect").to_owned(),
                    };
                    ui.colored_label(color::TEXT_DISABLED, text);
                });
            }
        }
    }
    // Below the last effect: dragged effects of this layer go to the bottom.
    let rest = ui.available_rect_before_wrap();
    let end = ui.allocate_rect(
        Rect::from_min_size(rest.min, vec2(rest.width(), rest.height().max(ROW_H))),
        Sense::hover(),
    );
    if let Some(dragged) = end.dnd_hover_payload::<super::EffectDrag>()
        && let Some(moved) = dragged.moved_within(layer)
    {
        crate::drag_feedback::accept(ui.ctx());
        ui.painter().hline(
            end.rect.x_range(),
            end.rect.top(),
            egui::Stroke::new(2.0, color::ACCENT),
        );
        if end.dnd_release_payload::<super::EffectDrag>().is_some() {
            let index = super::reorder_index(cx.stage, layer, moved, None);
            cx.invoke_with("effect.reorder", json!({"effects": moved, "index": index}));
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    state: &mut ControlsState,
    effect: &PrimPath,
    def: Option<&EffectDef>,
    match_name: &str,
    now: Time,
    warning: Option<String>,
) {
    let stage = cx.stage;
    let enabled = stage
        .prim(effect)
        .and_then(|v| query::static_value(&v, "enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let name = super::instance_name(stage, effect);
    let session = common::session(cx.resources);
    let selected = session.lock().selected_effects.contains(effect);
    // AE 26: a lighter band, no rule; selected effects are lighter still
    // (their points show in the viewer).
    let left = ui.max_rect().left();
    let right = ui.max_rect().right() - GUTTER;
    let top = ui.cursor().top();
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(left, top), pos2(right, top + ROW_H + 1.0)),
        0.0,
        if selected {
            color::ROW_SELECTED
        } else {
            color::ROW
        },
    );
    let size = vec2(ui.available_width(), ROW_H + 1.0);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.spacing_mut().interact_size.y = ROW_H + 1.0;
            ui.set_min_height(ROW_H + 1.0);
            goto(ui, left + 3.0);
            let mut open = !state.collapsed.contains(effect.as_str());
            if widgets::disclosure(ui, &mut open).clicked() {
                match def {
                    Some(def) if recursive_click(ui) => state.twirl_all(effect, def, open),
                    _ => state.set_open(effect, open),
                }
            }
            // The fx box is the effect's on/off switch (AE: 14 pt, one point
            // below the band's top, with a dark ring).
            let fx = Rect::from_min_size(pos2(left + 18.0, top + 1.0), vec2(14.0, 14.0));
            let resp = ui.interact(fx, ui.id().with(("fx", effect.as_str())), Sense::click());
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
                cx.invoke_with(
                    "effect.set_enabled",
                    json!({"effects": [effect], "enabled": !enabled}),
                );
            }
            // AE's GPU badge: 12 x 11 pt, two points below the fx box's top;
            // the name moves past it. In its place, AE's yellow warning
            // triangle when the effect works in fewer bits than the project
            // (BAE: also when GPU memory has no room for what it needs).
            if let Some(warning) = warning {
                let badge = Rect::from_min_size(pos2(left + 37.0, top + 2.0), vec2(13.0, 12.0));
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
                goto(ui, left + 56.0);
            } else if super::gpu_accelerated(match_name, def) {
                let badge = Rect::from_min_size(pos2(left + 37.0, top + 3.0), vec2(12.0, 11.0));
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
                goto(ui, left + 56.0);
            } else {
                goto(ui, left + 36.0);
            }
            let name_w = (left + value_x(ui) - 6.0 - ui.cursor().left()).max(40.0);
            if let Some((_, buffer)) = state.rename.as_mut().filter(|(path, _)| path == effect) {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(name_w.min(140.0), ROW_H), Sense::hover());
                if let Some(result) =
                    common::rename_field(ui, rect, buffer, ui.id().with(("effect-name", effect)))
                {
                    if let Some(new_name) = result.filter(|s| !s.trim().is_empty() && s != &name) {
                        cx.invoke_with(
                            "attr.set",
                            json!({"path":effect,"attr":"name","value":Value::String(new_name)}),
                        );
                    }
                    state.rename = None;
                }
            } else {
                let title = ui
                    .allocate_ui_with_layout(
                        vec2(name_w, ROW_H + 1.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(super::shown_name(stage, effect))
                                        .color(color::TEXT),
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
                    session.lock().click_effect(cx.stage, effect, mods);
                }
                // Drag effect headers (the selected ones when this is one of
                // them) onto another header to put them before it (AE: a line
                // above it); onto another layer to copy them there.
                let drag = super::EffectDrag::existing(stage, &session, effect);
                let count = match &drag {
                    super::EffectDrag::Existing(e) => e.len(),
                    _ => 1,
                };
                crate::drag_feedback::source(
                    &title,
                    || crate::drag_feedback::Ghost::of(&title, count),
                    || drag,
                );
                if let Some(layer) = bae_motion::effect::layer_of_effect(effect)
                    && let Some(dragged) = title.dnd_hover_payload::<super::EffectDrag>()
                    && let Some(moved) = dragged.moved_within(&layer)
                    && !moved.contains(effect)
                {
                    crate::drag_feedback::accept(ui.ctx());
                    ui.painter()
                        .hline(left..=right, top, egui::Stroke::new(2.0, color::ACCENT));
                    if title.dnd_release_payload::<super::EffectDrag>().is_some() {
                        let index = super::reorder_index(stage, &layer, moved, Some(effect));
                        cx.invoke_with("effect.reorder", json!({"effects": moved, "index": index}));
                    }
                }
                title.context_menu(|ui| effect_menu(ui, cx, effect, def, match_name, now));
            }
            // About... is in the effect's context menu.
            if def.is_some() {
                let vx = left + value_x(ui);
                goto(ui, vx);
                if widgets::link(ui, tr("Reset")).clicked() {
                    reset(cx, effect, now);
                }
                if let Some(plugin) = def.and_then(dialog::registered)
                    && let Some(label) = plugin.options()
                {
                    ui.add_space(10.0);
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
        },
    );
}

fn invoke_dialog(cx: &mut PanelContext<'_>, effect: &PrimPath, time: Time, action: DialogAction) {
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

fn reset(cx: &mut PanelContext<'_>, effect: &PrimPath, now: Time) {
    let key = query::to_key_time(cx.stage, effect, now);
    cx.invoke_with("effect.reset", json!({"effects": [effect], "time": key}));
}

#[allow(clippy::too_many_arguments)]
fn params(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    eval: &mut EvalCache,
    state: &mut ControlsState,
    effect: &PrimPath,
    def: &EffectDef,
    now: Time,
) {
    if def.match_name == bae_model::effect::stabilizer::MATCH_NAME {
        crate::tracker::stabilizer::controls(ui, cx, effect);
    }
    if def.match_name == "ADBE Deflicker" && ui.button(tr("Set Frame")).clicked() {
        let local = query::to_key_time(cx.stage, effect, now);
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
        invoke_dialog(cx, effect, now, DialogAction::Update);
    }
    let controls = super::instance_controls(cx.stage, effect);
    let mut depth = 1usize;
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
                depth = depth.saturating_sub(1).max(1);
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
                    ae_row(ui, |ui, left| {
                        goto(ui, left + 18.0 + STEP * depth.saturating_sub(1) as f32);
                        if widgets::disclosure(ui, &mut open).clicked() {
                            if recursive_click(ui) {
                                state.twirl_group(effect, def, index, open);
                            } else {
                                state.twirl_params(effect, def, std::slice::from_ref(param), open);
                            }
                        }
                        // AE: a group's name follows its twirl (greyed with
                        // what switches it off).
                        goto(ui, left + 27.0 + STEP * depth.saturating_sub(1) as f32);
                        let greyed = greyed_by(def, param, &mut |id| {
                            shown_value(session, eval, cx.stage, effect, def, id, now)
                        });
                        let name = super::param_label(&def.match_name, param);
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
        if def.match_name == bae_motion::camera_track::MATCH_NAME
            && hidden_from.is_none_or(|d| depth < d)
            && camera_rows(ui, cx, effect, param.id, depth, now)
        {
            continue;
        }
        if param.flags.hidden || hidden_from.is_some_and(|d| depth >= d) {
            continue;
        }
        if hidden_by(def, param, &mut |id| {
            shown_value(session, eval, cx.stage, effect, def, id, now)
        }) {
            continue;
        }
        if def.match_name == bae_effects::effects::liquify::MATCH_NAME
            && param.id == bae_effects::effects::liquify::TOOL
        {
            let selected = session.lock().liquify_tool;
            let labels = if super::chinese() {
                &[
                    "变形",
                    "湍流",
                    "顺时针旋转",
                    "逆时针旋转",
                    "褶皱",
                    "膨胀",
                    "移动像素",
                    "反射",
                    "仿制",
                    "重建",
                ]
            } else {
                bae_effects::effects::liquify::TOOLS
            };
            ui.horizontal_wrapped(|ui| {
                for (index, name) in labels.iter().enumerate() {
                    if ui.selectable_label(index == selected, *name).clicked()
                        && let Some(layer) = super::layer_of(effect)
                    {
                        let mut s = session.lock();
                        crate::tools::shared(cx.resources)
                            .lock()
                            .set(crate::tools::Tool::Selection);
                        s.liquify_tool = index;
                        s.layer_panel = Some(layer);
                        s.open_liquify = Some(effect.clone());
                        cx.open_panel("layer");
                    }
                }
            });
            continue;
        }
        if def.match_name == "ADBE Param EQ" && param.kind == ParamKind::Display {
            ui.label(super::param_label(&def.match_name, param));
            let rate = session
                .lock()
                .output
                .as_ref()
                .map_or(48_000, |output| output.sample_rate());
            super::eq_response::show(ui, rate, |id| {
                common::current_value(eval.get(cx.stage), cx.stage, effect, &param_attr(id), now)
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
        if def.match_name == bae_motion::camera_track::MATCH_NAME && param.id == 414 {
            let specified = bae_motion::camera_track::Settings::read(cx.stage, effect).shot == 4;
            ui.add_enabled_ui(specified, |ui| {
                param_row(
                    ui, cx, session, eval, state, effect, def, param, depth, now, button, own,
                );
            });
        } else {
            param_row(
                ui, cx, session, eval, state, effect, def, param, depth, now, button, own,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn param_row(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    eval: &mut EvalCache,
    state: &mut ControlsState,
    effect: &PrimPath,
    def: &EffectDef,
    param: &EffectParamDef,
    depth: usize,
    now: Time,
    button: Option<&str>,
    own: Option<[f32; 2]>,
) {
    let stage = cx.stage;
    let attr = param_attr(row_param(eval, stage, effect, def, param.id, now));
    let hue_channel = (def.match_name == "ADBE HUE SATURATION").then(|| {
        preview(session, effect, &param_attr(2))
            .or_else(|| {
                common::current_value(eval.get(cx.stage), cx.stage, effect, &param_attr(2), now)
            })
            .and_then(|v| v.as_f64())
            .map_or(0, |c| (c as usize).clamp(1, 7) - 1)
    });
    let greyed = greyed_by(def, param, &mut |id| {
        shown_value(session, eval, cx.stage, effect, def, id, now)
    });
    let disabled = param.flags.disabled || greyed;
    let unnamed = super::greyed::unnamed(&def.match_name, param.id, &mut |id| {
        shown_value(session, eval, cx.stage, effect, def, id, now)
    });
    let label = hue_channel
        .and_then(|c| hue_saturation_label(def, param, c))
        .or_else(|| {
            super::greyed::label(&def.match_name, param.id, &mut |id| {
                shown_value(session, eval, cx.stage, effect, def, id, now)
            })
        })
        .unwrap_or_else(|| super::param_label(&def.match_name, param));
    let spec = query::attr_spec(stage, effect, &attr)
        .cloned()
        .unwrap_or_default();
    let value = preview(session, effect, &attr)
        .or_else(|| {
            stored_shown(session, eval, stage, effect, def, param.id, now)
                .map(|(.., values, k)| Value::Float(values[k]))
        })
        .or_else(|| common::current_value(eval.get(cx.stage), stage, effect, &attr, now))
        .or_else(|| {
            let layer = super::layer_of(effect)?;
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
            let data = instance_value(session, eval, stage, effect, data_id, now);
            let slot = shown_value(session, eval, stage, effect, def, selector, now)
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
                    shown_value(session, eval, stage, effect, def, id, now)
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
    let source_menu = matches!(param.kind, ParamKind::Layer)
        .then(|| def.param(bae_effects::layer_stage_id(param.id)))
        .flatten()
        .and_then(|p| match &p.kind {
            ParamKind::Popup { options } => {
                let attr = param_attr(p.id);
                let current = common::current_value(eval.get(stage), stage, effect, &attr, now)
                    .or_else(|| p.default.clone())
                    .and_then(|v| match v {
                        Value::Int(n) => Some(n),
                        _ => None,
                    })
                    .unwrap_or(1);
                Some((p.id, current, options.clone()))
            }
            _ => None,
        });
    let mut stage_choice = None;
    let lumetri = def.match_name == "ADBE Lumetri";
    // Lumetri's custom controls open under their row (AE twirls them too).
    let hue_range = is_hue_range(def, param);
    let levels = is_levels_histogram(def, param);
    let curves = is_curves(def, param);
    let output_cycle = is_output_cycle(def, param);
    let area = (lumetri && super::lumetri_ui::has_area(param.id))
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
        own_control(
            ui, cx, session, eval, state, effect, def, param, &label, height, disabled, now,
        );
        return;
    }
    let mut edit = Edit::None;
    let expression = spec.expression.as_ref().is_some_and(|e| e.enabled);
    let row = ae_row(ui, |ui, left| {
        let x = left + STEP * depth.saturating_sub(1) as f32;
        if twirl.is_some() {
            goto(ui, x + 18.0);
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
            goto(ui, x + 32.5);
            let mut on = spec.is_animated();
            if widgets::stopwatch_for(ui, &mut on, &label).clicked() {
                let t = query::to_key_time(stage, effect, now);
                let sync: Vec<_> = stopwatch_sync
                    .iter()
                    .map(|(id, value)| json!({"path": effect, "attr": param_attr(*id), "time": t, "value": value}))
                    .collect();
                if !spec.is_animated() && !sync.is_empty() {
                    cx.invoke_with("attr.set_many", json!({"edits": sync}));
                }
                cx.invoke_with(
                    "attr.set_animated",
                    json!({"path": effect, "attr": attr, "animated": !spec.is_animated(), "time": t}),
                );
                if spec.is_animated() && !sync.is_empty() {
                    cx.invoke_with("attr.set_many", json!({"edits": sync}));
                }
            }
        }
        // AE: a checkbox's name is beside the box, its name column is empty;
        // a name without a stopwatch starts where the stopwatch would be.
        goto(ui, x + if animatable { NAME_X } else { 27.0 });
        if !matches!(param.kind, ParamKind::Checkbox) {
            let w = (left + value_x(ui) - 4.0 - ui.cursor().left()).max(0.0);
            let (r, name) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
            // AE: double-clicking a property name reveals it in the Timeline.
            if bae_ui::clicks::double_clicked(&name) {
                crate::essential_graphics::reveal(cx, session, effect, &attr);
            }
            name.context_menu(|ui| {
                crate::timeline::menus::property_menu(
                    ui,
                    cx,
                    session,
                    effect,
                    &attr,
                    now,
                    crate::timeline::menus::MenuPlace::EffectControls,
                );
            });
            // A stronger sublayer decides the value: a marker at the end of
            // the name column.
            crate::origin::name_with_marker(
                ui,
                r,
                if unnamed { "" } else { &label },
                if disabled { GREYED_TEXT } else { color::TEXT },
                cx,
                effect,
                &attr,
            );
        } else {
            // A checkbox's name is beside its box: its marks stay at the end
            // of the (empty) name column, in line with the others, and so
            // does its row for the pointers on it.
            let w = (left + value_x(ui) - 4.0 - ui.cursor().left()).max(0.0);
            let row = Rect::from_min_size(ui.cursor().min, vec2(w, ROW_H));
            crate::presence::property_row(ui, cx, effect, &attr, row);
            let marks = crate::origin::Marks::of(cx, effect, &attr);
            if !marks.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());
                marks.paint_at_end(ui, r, effect, &attr);
            }
        }
        let vx = left + value_x(ui);
        goto(ui, vx);
        if area {
            return;
        }
        if lumetri && let Some(caption) = super::lumetri_ui::button_caption(param.id) {
            let width =
                (ui.max_rect().right() - GUTTER - 5.0 - ui.cursor().left()).clamp(60.0, 200.0);
            // AE's gray pill buttons. Auto Tone is not in BAE yet.
            let button = egui::Button::new(tr(caption))
                .min_size(vec2(width, ROW_H - 2.0))
                .fill(egui::Color32::from_gray(88))
                .corner_radius(ROW_H / 2.0);
            if ui.add_enabled(param.id != 18, button).clicked() {
                let time = query::to_key_time(stage, effect, now);
                let edits: Vec<_> = super::lumetri_ui::reset_targets(param.id)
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
                let time = query::to_key_time(stage, effect, now);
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
                let stored = common::current_value(
                    eval.get(cx.stage),
                    stage,
                    effect,
                    &param_attr(data_id),
                    now,
                );
                let filename = stored.as_ref().and_then(|v| match v {
                    Value::Bytes(data) => data
                        .split(|b| *b == 0)
                        .next()
                        .and_then(|s| std::str::from_utf8(s).ok()),
                    _ => None,
                });
                if ui.button(filename.unwrap_or(tr("Open..."))).clicked() {
                    cx.invoke_with("motion.effect.open_color_file",json!({"path":effect,"time":query::to_key_time(stage,effect,now),"cdl":is_cdl}));
                }
                return;
            }
            if param.name == "Reset Control" {
                if ui.button(tr("Reset")).clicked() {
                    reset(cx, effect, now);
                }
                return;
            }
            if param.name == "Information" {
                ui.label(if super::chinese() {
                    "OCIO 配置"
                } else {
                    "OCIO config"
                })
                .on_hover_text(std::env::var("OCIO").unwrap_or_else(|_| "BAE".to_owned()));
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
                if let Some(channel_edit) = super::exr::control(
                    ui,
                    session,
                    effect,
                    &def.match_name,
                    param.id,
                    value.as_ref(),
                    now,
                ) {
                    edit = channel_edit;
                    return;
                }
                if def.match_name == "ADBE MESH WARP" && param.id == 4 {
                    let mut number = |id: u32| {
                        common::current_value(
                            eval.get(cx.stage),
                            stage,
                            effect,
                            &param_attr(id),
                            now,
                        )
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
                    edit = layer_picker(ui, cx, effect, id, value.as_ref(), half);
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
                    effect,
                    def,
                    param,
                    value.as_ref(),
                    &label,
                    expression,
                    now,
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
        let old = common::current_value(eval.get(stage), stage, effect, &curve_attr, now);
        let time = query::to_key_time(stage, effect, now);
        let points = curve.pick([*r, *g, *b], old.as_ref());
        cx.invoke_with(
            "attr.set_many",
            json!({"edits":[
                {"path":effect,"attr":attr,"time":time,"value":Value::Color([*r,*g,*b,*a])},
                {"path":effect,"attr":curve_attr,"time":time,"value":points}
            ]}),
        );
        session.lock().scrub = None;
        return;
    }
    if let (Some((id, ..)), Some(n)) = (&source_menu, stage_choice) {
        common::apply_edit(
            cx,
            session,
            effect,
            &param_attr(*id),
            now,
            Edit::Commit(Value::Int(n)),
        );
    }
    // An expression pick whip dragged from the Timeline.
    if let Some(whip) = row.response.dnd_release_payload::<crate::expr::Whip>() {
        crate::expr::link(cx, eval.get(cx.stage), &whip, effect, Some(&attr), now);
    }
    if let Some([_, height]) = own {
        if open_now {
            own_control(
                ui, cx, session, eval, state, effect, def, param, &label, height, disabled, now,
            );
        }
        return;
    }
    if output_cycle && open_now {
        let mut read = |id: u32| {
            preview(session, effect, &param_attr(id))
                .or_else(|| {
                    common::current_value(eval.get(stage), stage, effect, &param_attr(id), now)
                })
                .or_else(|| def.param(id).and_then(|p| p.default.clone()))
        };
        let preset = read(10).and_then(|v| v.as_f64()).unwrap_or(1.0) as i64;
        let blend = !matches!(read(14), Some(Value::Bool(false)));
        let stops = bae_effects::colorama_output_cycle(preset, value.as_ref());
        let id = ui.id().with(("fx-output-cycle", effect.as_str()));
        if let Some(edit) = super::colorama_ui::area(ui, id, &stops, blend) {
            // An edited wheel is the effect's own palette ([none]).
            if preset != 1 && matches!(edit, Edit::Commit(_)) {
                common::apply_edit(
                    cx,
                    session,
                    effect,
                    &param_attr(10),
                    now,
                    Edit::Commit(Value::Int(1)),
                );
            }
            common::apply_edit(cx, session, effect, &attr, now, edit);
        }
        return;
    }
    if hue_range && open_now {
        let data = instance_value(session, eval, stage, effect, 3, now);
        let mut read = |id: u32| {
            preview(session, effect, &param_attr(id))
                .or_else(|| {
                    common::current_value(eval.get(stage), stage, effect, &param_attr(id), now)
                })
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
        if let Some(edit) = super::hue_range_ui::area(ui, id, channel, &ranges, colorize) {
            common::apply_edit(cx, session, effect, &attr, now, edit);
        }
        return;
    }
    if levels && open_now {
        let stored = stored_shown(session, eval, stage, effect, def, 3, now).map(|s| s.3);
        let mut read = |id: u32| {
            preview(session, effect, &param_attr(id))
                .or_else(|| {
                    common::current_value(eval.get(stage), stage, effect, &param_attr(id), now)
                })
                .or_else(|| def.param(id).and_then(|p| p.default.clone()))
                .and_then(|v| v.as_f64())
        };
        let channel = (read(1).unwrap_or(1.0) as usize).clamp(1, 5) - 1;
        let ids = levels_ids(def, channel);
        let values = match &stored {
            Some(v) => std::array::from_fn(|i| v.get(i).copied().unwrap_or(0.0)),
            None => ids.map(|id| read(id).unwrap_or(0.0)),
        };
        let frame = ui.ctx().cumulative_frame_nr();
        let histogram = {
            let mut s = session.lock();
            s.histogram_wanted = Some((effect.clone(), frame));
            s.histogram.clone().filter(|h| h.effect == *effect)
        };
        if histogram.is_none() {
            // The viewer takes it on its next frame.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        let id = ui.id().with(("fx-levels", effect.as_str()));
        if let Some((which, edit)) =
            super::levels_ui::area(ui, id, histogram.as_deref(), channel, values)
        {
            let stored = stored_shown(session, eval, stage, effect, def, ids[which], now);
            match stored.and_then(|stored| stored_edit(def, stored, &edit)) {
                Some((data, edit)) => common::apply_edit(cx, session, effect, &data, now, edit),
                None => common::apply_edit(cx, session, effect, &param_attr(ids[which]), now, edit),
            }
        }
        return;
    }
    if curves && open_now {
        let channel = preview(session, effect, &param_attr(2))
            .or_else(|| common::current_value(eval.get(stage), stage, effect, &param_attr(2), now))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        let id = ui.id().with(("fx-curves", effect.as_str()));
        let channel = (channel as usize).clamp(1, 5) - 1;
        let out = super::curves_ui::area(ui, id, value.as_ref(), channel);
        for (target, edit) in out.edits {
            common::apply_edit(cx, session, effect, &param_attr(target), now, edit);
        }
        // Auto: the viewer takes the effect's input histogram, then the
        // curve is set from it.
        let pending = id.with("auto");
        if out.auto {
            let mut s = session.lock();
            s.histogram = None;
            s.histogram_stamp = None;
            ui.data_mut(|d| d.insert_temp(pending, channel));
        }
        if let Some(auto) = ui.data(|d| d.get_temp::<usize>(pending)) {
            let frame = ui.ctx().cumulative_frame_nr();
            let histogram = {
                let mut s = session.lock();
                s.histogram_wanted = Some((effect.clone(), frame));
                // (One asked for before can still come.)
                let of = (effect.clone(), now, stage.revision());
                let newest = s.histogram_stamp.as_ref() == Some(&of);
                let taken = s.histogram.clone().filter(|_| newest);
                taken.filter(|h| h.effect == *effect)
            };
            match histogram {
                Some(h) => {
                    ui.data_mut(|d| d.remove::<usize>(pending));
                    let settings = bae_effects::CurveSettings::from_value(value.as_ref());
                    let next = settings.auto(auto, &h.bins);
                    common::apply_edit(
                        cx,
                        session,
                        effect,
                        &attr,
                        now,
                        Edit::Commit(next.to_value()),
                    );
                }
                None => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(30)),
            }
        }
        let time = query::to_key_time(stage, effect, now);
        match out.file {
            Some(super::curves_ui::FileAction::Open) => cx.invoke_with(
                "motion.effect.curves_open",
                json!({"path": effect, "attr": attr, "time": time}),
            ),
            Some(super::curves_ui::FileAction::Save) => {
                cx.invoke_with("motion.effect.curves_save", json!({"value": value}))
            }
            None => {}
        }
        return;
    }
    if area && open_now {
        let scrub = session.lock().scrub.clone();
        let mut values = std::collections::HashMap::new();
        for id in [39, 42, 70, 106, 108, 110, 112]
            .into_iter()
            .chain(1001..=1017)
        {
            let attr = param_attr(id);
            let v = scrub
                .as_ref()
                .and_then(|s| s.value_for(effect, &attr))
                .cloned()
                .or_else(|| common::current_value(eval.get(stage), stage, effect, &attr, now))
                .or_else(|| def.param(id).and_then(|p| p.default.clone()));
            if let Some(v) = v {
                values.insert(id, v);
            }
        }
        let id = ui.id().with(("fx-area", effect.as_str(), param.id));
        for (target, edit) in
            super::lumetri_ui::area(ui, id, param.id, &|id| values.get(&id).cloned())
        {
            common::apply_edit(cx, session, effect, &param_attr(target), now, edit);
        }
        return;
    }
    // AE dims a greyed row's twirled-open slider or dial too, and it cannot
    // be dragged.
    if open_now {
        ui.add_enabled_ui(!disabled, |ui| {
            if let Some(range) = super::slider_range(stage, effect, param) {
                let indent = STEP * depth.saturating_sub(1) as f32;
                let shown = display_scale(stage, def, param);
                if let Some(e) =
                    slider_area(ui, shown, param, &label, range, value.as_ref(), indent)
                {
                    edit = e;
                }
            } else {
                ae_row(ui, |ui, left| {
                    let vx = left + value_x(ui);
                    goto(ui, vx);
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
                common::current_value(eval.get(stage), stage, effect, &param_attr(id), now)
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
            session.lock().scrub = None;
            if !changes.is_empty() {
                let time = query::to_key_time(stage, effect, now);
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
        let data = common::current_value(eval.get(stage), stage, effect, &param_attr(data_id), now);
        let mut get = |id: u32| {
            common::current_value(eval.get(stage), stage, effect, &param_attr(id), now)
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
            let time = query::to_key_time(stage, effect, now);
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
        group_edit_at(eval, stage, effect, def, param.id, &edit, now)
    {
        session.lock().scrub = None;
        let time = query::to_key_time(stage, effect, now);
        let edits: Vec<_> = values
            .into_iter()
            .map(|(id, value)| json!({"path": effect, "attr": param_attr(id), "time": time, "value": value}))
            .collect();
        cx.invoke_with("attr.set_many", json!({"edits": edits}));
        return;
    }
    if let Some((data, edit)) = stored_shown(session, eval, stage, effect, def, param.id, now)
        .and_then(|stored| stored_edit(def, stored, &edit))
    {
        common::apply_edit(cx, session, effect, &data, now, edit);
        return;
    }
    common::apply_edit(cx, session, effect, &attr, now, edit);
}

#[allow(clippy::too_many_arguments)]
fn own_control(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    eval: &mut EvalCache,
    state: &mut ControlsState,
    effect: &PrimPath,
    def: &EffectDef,
    param: &EffectParamDef,
    label: &str,
    height: f32,
    disabled: bool,
    now: Time,
) {
    let stage = cx.stage;
    let value = |p: &EffectParamDef| {
        common::current_value(eval.get(stage), stage, effect, &param_attr(p.id), now)
    };
    // It may draw what it keeps besides them.
    let kept = stage.prim(effect).map(|p| p.value(STATE_ATTR).cloned());
    let control = super::plugin_ui::Control {
        effect,
        param: param.id,
        label,
        height,
        enabled: !disabled,
        playing: session.lock().is_playing(),
        now,
        values: def.params.iter().map(value).chain(kept).collect(),
    };
    if state.own.len() > 100 {
        state.own.clear();
    }
    let own = state.own.entry((effect.clone(), param.id)).or_default();
    super::plugin_ui::show(ui, cx, own, control);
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
) -> Option<i64> {
    let width = (value_right(ui) - ui.cursor().left()).clamp(60.0, 200.0);
    popup_well(ui, id, label, text, options, current, width)
}

/// Right edge of the value column's controls.
fn value_right(ui: &Ui) -> f32 {
    ui.max_rect().right() - GUTTER - 5.0
}

/// [`popup_field`] `width` points wide.
fn popup_well(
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
            bae_ui::native_menu::list(&lines, selected)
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
fn value_control(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    effect: &PrimPath,
    def: &EffectDef,
    param: &EffectParamDef,
    value: Option<&Value>,
    label: &str,
    expression: bool,
    now: Time,
    button: Option<&str>,
) -> Edit {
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
            common::value_editor(ui, id, "rotation", &v, 1, label, expression, None)
        }
        ParamKind::Checkbox => {
            let on = value.and_then(Value::as_bool).unwrap_or(false);
            let mut now_on = on;
            // AE: the box 1 pt into the value column, its text 4 pt after it
            // (the name, or AE's own box label where that differs).
            let text = bae_effects::box_label(&def.match_name, param.id)
                .map_or(label, |(en, zh)| if super::chinese() { zh } else { en });
            ui.add_space(1.0);
            if widgets::checkbox_spaced(ui, &mut now_on, text, 4.0).changed() {
                Edit::Commit(Value::Bool(now_on))
            } else {
                Edit::None
            }
        }
        ParamKind::Popup { .. } => {
            let options = super::popup_items(cx.stage, effect, def, param);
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
            let chosen = popup_field(ui, id, label, text, &options, current);
            if let Some(slot) = lut {
                let needs_file = current > 4 || current == 2 && filename.is_none();
                if needs_file {
                    ui.label(tr("Load your own LUT"));
                }
                if chosen == Some(3) || needs_file && ui.button(tr("Browse...")).clicked() {
                    cx.invoke_with(super::lut::BROWSE, json!({"path": effect, "menu":param.id}));
                } else if let Some(n) = chosen
                    && n != current
                {
                    super::lut::commit(cx, effect, slot, n, None);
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
                point_button(ui, cx, effect, param.id, label);
            }
            common::value_editor(ui, id, "param", &v, dims, label, expression, None)
        }
        ParamKind::Layer => {
            let width = (value_right(ui) - ui.cursor().left()).clamp(60.0, 200.0);
            layer_picker(ui, cx, effect, id, value, width)
        }
        ParamKind::Path => mask_picker(ui, cx, effect, id, value),
        ParamKind::Button => {
            let enabled = button.is_some() && param.flags.supervise && !param.flags.disabled;
            let caption = button.filter(|c| !c.is_empty()).unwrap_or(label);
            if ui
                .add_enabled(enabled, egui::Button::new(caption))
                .clicked()
            {
                invoke_dialog(cx, effect, now, DialogAction::Button(param.id));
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
fn point_button(ui: &mut Ui, cx: &PanelContext<'_>, effect: &PrimPath, id: u32, label: &str) {
    let session = common::session(cx.resources);
    let on = session
        .lock()
        .point_pick
        .as_ref()
        .is_some_and(|(e, i)| e == effect && *i == id);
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
        session.lock().point_pick = (!on).then(|| (effect.clone(), id));
    }
    ui.add_space(9.0);
}

/// An effect's text parameter: previewed while typing, one command on Enter
/// or when focus leaves (one undo step, no relayout per key); Shift+Enter
/// breaks the line.
fn text_field(ui: &mut Ui, id: egui::Id, model: &str) -> Edit {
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
fn slider_area(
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

fn expanded_control(ui: &mut Ui, param: &EffectParamDef, value: Option<&Value>) -> Option<Edit> {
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
fn layer_picker(
    ui: &mut Ui,
    cx: &PanelContext<'_>,
    effect: &PrimPath,
    id: egui::Id,
    value: Option<&Value>,
    width: f32,
) -> Edit {
    let layers = super::layer_of(effect)
        .and_then(|l| query::owning_comp(cx.stage, &l))
        .map(|comp| query::comp_layers(cx.stage, &comp))
        .unwrap_or_default();
    let name = |p: &PrimPath| query::display_name_of(cx.stage, p);
    let items: Vec<_> = layers
        .iter()
        .enumerate()
        .map(|(i, l)| (l.clone(), format!("{}. {}", i + 1, name(l))))
        .collect();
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
    let items: Vec<_> = super::layer_masks(cx.stage, effect)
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

enum Num {
    None,
    Live(f64),
    Commit(f64),
}

/// How much a parameter changes per pixel dragged, as AE: a hundredth of the
/// order of magnitude of its slider range, not of its valid range (AE 26.2
/// measured: slider 0–2 → 0.01, 3–20 and 0–50 → 0.1, 0–960 → 1). Shift and
/// Command multiply it by 10 and 0.1 ([`HotNumber`]). Dragging is not held
/// to the slider range; the valid range clamps it.
fn drag_step(slider_span: f64) -> f64 {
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
fn hot_number(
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
                        common::EXPRESSION_VALUE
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

/// Context actions shared by the effect header and the flowchart effect icon.
fn effect_menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    effect: &PrimPath,
    def: Option<&EffectDef>,
    match_name: &str,
    now: Time,
) {
    use bae_ui::native_menu::{Outcome, instead_of_popup};
    let source = effect_source(def);
    // A small floating panel window it does not fit in: a system menu.
    let lines = || effect_menu_lines(match_name, def);
    let at = crate::timeline::menus::menu_at(ui);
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
                ui.label(egui::RichText::new(super::effect_name(match_name, def)).strong());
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
        Some("reset") => reset(cx, effect, now),
        Some("about") => invoke_dialog(cx, effect, now, DialogAction::About),
        Some("duplicate") => cx.invoke_with("effect.duplicate", json!({"effects": [effect]})),
        Some("remove") => cx.invoke_with("effect.remove", json!({"effects": [effect]})),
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
fn effect_menu_lines(match_name: &str, def: Option<&EffectDef>) -> Vec<bae_ui::native_menu::Item> {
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
                    Item::info(super::effect_name(match_name, def)),
                    Item::info(match_name),
                    Item::info(effect_source(def)),
                ],
            }
        },
        Item::tagged(tr("Duplicate"), true, "duplicate"),
        Item::tagged(tr("Remove Effect"), true, "remove"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput, Rect};

    #[test]
    fn supervised_button_click_dispatches_once_with_disk_id_and_time() {
        let stage = bae_model::Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let resources = bae_app::Resources::new();
        let id = bae_ui::PanelId::new("effect_controls");
        let effect = PrimPath::new("/comp/layers/solid/effects/fx").unwrap();
        let def = bae_effects::get("ADBE Grid").unwrap().def().clone();
        let mut param = def.param(4).unwrap().clone();
        param.id = 239;
        param.kind = ParamKind::Button;
        let time = Time::from_seconds(3.5);
        for (supervise, disabled, caption, clicks) in [
            (true, false, Some("Edit"), 1),
            (true, true, Some("Edit"), 0),
            (false, false, Some("Edit"), 0),
            (true, false, None, 0),
        ] {
            param.flags.supervise = supervise;
            param.flags.disabled = disabled;
            let ctx = egui::Context::default();
            let mut requests = bae_ui::PanelRequests::default();
            let pos = pos2(8., 8.);
            for events in [
                vec![],
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
            ] {
                let mut output = ctx.run_ui(
                    RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(500., 200.))),
                        ..Default::default()
                    },
                    |ui| {
                        let mut cx = PanelContext::new(
                            &id,
                            "Effect Controls",
                            &stage,
                            &author,
                            &resources,
                            &mut requests,
                        );
                        value_control(
                            ui, &mut cx, &effect, &def, &param, None, "Edit", false, time, caption,
                        );
                    },
                );
                output.textures_delta.clear();
            }
            assert_eq!(requests.invocations.len(), clicks);
            if let Some(inv) = requests.invocations.first() {
                assert_eq!(inv.id, dialog::ACTION);
                let request: dialog::Request = serde_json::from_value(inv.params.clone()).unwrap();
                assert_eq!(request.effect, effect);
                assert_eq!(request.action, DialogAction::Button(239));
                assert_eq!(request.time, time);
            }
        }
    }

    /// An effect name's right-click menu lists its system menu lines by hand:
    /// they are the drawn ones (titles, order, greying).
    #[test]
    fn effect_menu_system_lines_are_the_drawn_ones() {
        let stage = bae_model::Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let resources = bae_app::Resources::new();
        let id = bae_ui::PanelId::new("effect_controls");
        let mut requests = bae_ui::PanelRequests::default();
        let mut cx = PanelContext::new(
            &id,
            "Effect Controls",
            &stage,
            &author,
            &resources,
            &mut requests,
        );
        let effect = PrimPath::new("/comp/layers/solid/effects/fx").unwrap();
        for match_name in ["ADBE Fractal Noise", "ADBE Gaussian Blur 2"] {
            let def = bae_effects::get(match_name).map(|e| e.def().clone());
            let ctx = bae_ui::testing::ctx_with_fonts();
            let drawn = bae_ui::testing::drawn_menu_lines(&ctx, |ui| {
                effect_menu(ui, &mut cx, &effect, def.as_ref(), match_name, Time::ZERO);
            });
            let lines =
                bae_ui::native_menu::top_lines(&effect_menu_lines(match_name, def.as_ref()));
            assert_eq!(lines.len(), 4);
            assert_eq!(lines, drawn, "{match_name}");
        }
    }

    /// AE 26.2's Roto Brush shows Quality only for Version 2.0 (4.0 by
    /// default) and never its Strokes.
    #[test]
    fn roto_brush_hides_quality_but_for_version_2() {
        let roto = bae_effects::get(bae_vision::ROTO).unwrap().def().clone();
        let quality = roto.param(2).unwrap();
        for (version, hidden) in [
            (None, true),
            (Some(1), true),
            (Some(2), false),
            (Some(4), true),
        ] {
            let mut read = |id: u32| {
                (id == 1)
                    .then(|| version.map(Value::Int))
                    .flatten()
                    .or_else(|| roto.param(id).and_then(|p| p.default.clone()))
            };
            assert_eq!(hidden_by(&roto, quality, &mut read), hidden, "{version:?}");
        }
        assert!(hidden_by(&roto, roto.param(44).unwrap(), &mut |_| None));
        assert_eq!(roto.param(1).unwrap().default, Some(Value::Int(4)));
    }

    /// AE 26.2's Exposure greys the groups Channels does not use.
    #[test]
    fn exposure_channels_grey_the_unused_groups() {
        let exposure = bae_effects::get("ADBE Exposure2").unwrap().def().clone();
        for (channels, greyed) in [(1, 7..=21), (2, 2..=6)] {
            for p in exposure.params.iter().filter(|p| (2..=21).contains(&p.id)) {
                let mut read = |id: u32| (id == 1).then_some(Value::Int(channels));
                assert_eq!(
                    greyed_by(&exposure, p, &mut read),
                    greyed.contains(&p.id),
                    "{channels} {}",
                    p.id
                );
            }
        }
    }

    /// AE 26.2 greys Hue/Saturation's Colorize rows while Colorize is off,
    /// and Channel Control and the range values while it is on.
    #[test]
    fn colorize_greys_the_rows_it_switches_off() {
        let hue = bae_effects::get("ADBE HUE SATURATION")
            .unwrap()
            .def()
            .clone();
        for (colorize, greyed) in [(false, &[8, 9, 10][..]), (true, &[2, 4, 5, 6][..])] {
            for p in &hue.params {
                let mut read = |id: u32| (id == 7).then_some(Value::Bool(colorize));
                assert_eq!(
                    greyed_by(&hue, p, &mut read),
                    greyed.contains(&p.id),
                    "{colorize} {}",
                    p.id
                );
            }
        }
    }

    /// AE 26.2 shows a fixed slider with the percent flag as its share of the
    /// valid range: Change to Color's Hue tolerance 0.1 of 0–2 as 5.0 %,
    /// Glow's A & B Midpoint 0.5 of 0.01–0.99 as 50 %.
    #[test]
    fn fixed_percent_sliders_show_their_share_of_the_range() {
        let stage = bae_model::Stage::new();
        for (name, id, stored, shown) in [
            ("ADBE Change To Color", 5, 0.1, "5.0"),
            ("ADBE Glo2", 11, 0.5, "50"),
            ("ADBE Fill", 5, 1.0, "100.0"),
        ] {
            let def = bae_effects::get(name).unwrap().registered_def();
            let param = def.param(id).unwrap();
            let (scale, decimals, offset) = display_scale(&stage, &def, param).unwrap();
            assert_eq!(
                format!("{:.decimals$}", (stored - offset) * scale),
                shown,
                "{name}"
            );
        }
    }

    /// AE 26.2 shows Levels' levels in the project's units.
    #[test]
    fn levels_levels_show_in_the_projects_units() {
        let levels = bae_effects::get("ADBE Easy Levels2").unwrap().def().clone();
        let mut stage = bae_model::Stage::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        for (depth, shown) in [
            ("8", (255.0, 1, 0.0)),
            ("16", (32768.0, 1, 0.0)),
            ("32", (1.0, 4, 0.0)),
        ] {
            reg.execute(
                &mut stage,
                &author,
                "project.set_settings",
                json!({ "bit_depth": depth }),
            )
            .unwrap();
            for id in [3, 4, 6, 7] {
                let param = levels.param(id).unwrap();
                assert_eq!(
                    display_scale(&stage, &levels, param),
                    Some(shown),
                    "{depth} {id}"
                );
            }
            // Gamma is shown as it is.
            assert_eq!(
                display_scale(&stage, &levels, levels.param(5).unwrap()),
                None
            );
            // Levels (Individual Controls): every channel's group.
            let pro = bae_effects::get("ADBE Pro Levels2").unwrap().def().clone();
            for channel in 0..5 {
                let [black, white, gamma, out_black, out_white] = levels_ids(&pro, channel);
                for id in [black, white, out_black, out_white] {
                    assert_eq!(
                        display_scale(&stage, &pro, pro.param(id).unwrap()),
                        Some(shown)
                    );
                }
                assert_eq!(display_scale(&stage, &pro, pro.param(gamma).unwrap()), None);
            }
        }
    }

    /// AE 26.2's value column at panel widths it was measured at.
    #[test]
    fn the_value_column_is_half_the_panel_plus_15() {
        for (width, x) in [(320.0, 175.0), (520.0, 275.0), (1918.0, 974.0)] {
            let ctx = egui::Context::default();
            let mut got = 0.0;
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(2000., 200.))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                ui.allocate_ui(vec2(width, ROW_H), |ui| got = value_x(ui));
            });
            output.textures_delta.clear();
            assert_eq!(got, x, "{width}");
        }
    }

    /// AE 26.2 dims a greyed row's twirled-open slider, and dragging it does
    /// nothing.
    #[test]
    fn a_greyed_rows_open_slider_ignores_drags() {
        let grid = bae_effects::get("ADBE Grid").unwrap().def().clone();
        let width = grid.param(4).unwrap().clone();
        for enabled in [true, false] {
            let ctx = egui::Context::default();
            let top = std::cell::Cell::new(0.0);
            let edits = std::cell::Cell::new(0);
            let frame = |events: Vec<Event>| {
                let raw = RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 200.))),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        top.set(ui.cursor().top());
                        let value = Value::Float(32.0);
                        if slider_area(ui, None, &width, "Width", [0.0, 100.0], Some(&value), 0.0)
                            .is_some()
                        {
                            edits.set(edits.get() + 1);
                        }
                    });
                });
                output.textures_delta.clear();
            };
            frame(vec![]);
            let y = top.get() + ROW_H + (SLIDER_AREA_H - ROW_H) / 2.0;
            let button = |x: f32, pressed| Event::PointerButton {
                pos: egui::pos2(x, y),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(vec![
                Event::PointerMoved(egui::pos2(200.0, y)),
                button(200.0, true),
            ]);
            frame(vec![Event::PointerMoved(egui::pos2(400.0, y))]);
            frame(vec![button(400.0, false)]);
            assert_eq!(edits.get() > 0, enabled, "enabled {enabled}");
        }
    }

    /// The steps AE 26.2 takes per pixel dragged (slider ranges of Warp
    /// Amount, S_WarpChroma's Steps, Gaussian Blur's Blurriness, Glow Width).
    #[test]
    fn drag_steps_follow_the_slider_range_as_in_ae() {
        for (span, step) in [
            (2.0, 0.01),
            (17.0, 0.1),
            (50.0, 0.1),
            (960.0, 1.0),
            (100.0, 1.0),
            (1000.0, 10.0),
            (0.0, 0.01),
        ] {
            assert!(
                (drag_step(span) - step).abs() < 1e-12,
                "{span}: {}",
                drag_step(span)
            );
        }
    }

    /// Dragging a parameter whose valid range is far wider than its slider
    /// (Warp Amount: valid 0–32767, slider 0–2) moves by the slider's step:
    /// 20 px from 0.5 is 0.7, as in AE (it was 20.5); Shift is 10 times,
    /// Command a tenth. The values are exact, without float noise.
    #[test]
    fn dragging_moves_by_the_slider_step() {
        for (modifiers, want) in [
            (Modifiers::NONE, 0.7),
            (Modifiers::SHIFT, 2.5),
            (Modifiers::COMMAND, 0.52),
        ] {
            let ctx = egui::Context::default();
            let id = egui::Id::new("drag step test");
            let rect = std::cell::Cell::new(Rect::NOTHING);
            let frame = |events: Vec<Event>| {
                let raw = RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 100.))),
                    ..Default::default()
                };
                let mut num = Num::None;
                let mut output = ctx.run_ui(raw, |ui| {
                    num = hot_number(
                        ui,
                        id,
                        0.5,
                        3,
                        0.0..=32767.0,
                        drag_step(2.0),
                        "",
                        "Warp Amount",
                        false,
                    );
                    rect.set(ui.min_rect());
                });
                output.textures_delta.clear();
                num
            };
            frame(vec![]);
            let at = rect.get().left_center() + vec2(4.0, 0.0);
            let button = |x: f32, pressed| Event::PointerButton {
                pos: egui::pos2(x, at.y),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            frame(vec![
                Event::ModifiersChanged(modifiers),
                Event::PointerMoved(at),
                button(at.x, true),
            ]);
            for dx in 1..=20 {
                frame(vec![Event::PointerMoved(egui::pos2(
                    at.x + dx as f32,
                    at.y,
                ))]);
            }
            let end = frame(vec![button(at.x + 20.0, false)]);
            let Num::Commit(v) = end else {
                panic!("no commit with {modifiers:?}");
            };
            assert_eq!(v, want, "{modifiers:?}");
        }
    }

    #[test]
    fn effect_text_previews_while_typing_and_commits_once_on_enter() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("fx text test");
        let frame = |events: Vec<Event>| {
            let raw = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 200.))),
                ..Default::default()
            };
            let mut edit = Edit::None;
            let mut output = ctx.run_ui(raw, |ui| edit = text_field(ui, id, "Text"));
            output.textures_delta.clear();
            edit
        };
        let enter = |modifiers| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(vec![]);
        // Typing (Shift+Enter breaks the line) only previews...
        let typed = vec![Event::Text("ab".into()), enter(Modifiers::SHIFT)];
        assert!(matches!(frame(typed), Edit::Live(_)), "preview, no command");
        assert!(matches!(frame(vec![]), Edit::None));
        // ...Enter commits it all at once.
        let Edit::Commit(Value::String(text)) = frame(vec![enter(Modifiers::NONE)]) else {
            panic!("no commit on Enter");
        };
        assert_eq!(text, "ab\nText");
        assert!(matches!(frame(vec![]), Edit::None), "committed once");
    }
}

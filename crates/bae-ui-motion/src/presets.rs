//! Animation presets on layers (AE: Animation ▸ Save / Apply Animation Preset, the
//! Effects & Presets panel's * Animation Presets). What a preset is, its files and their
//! folders are in [`bae_ui_panels::presets`]; one is saved as AE's `.ffx` ([`save`]). Applying
//! one adds its effects and contents to the selected layers and sets its properties and styles
//! in one undo step (`effect.apply_preset`).

use std::path::Path;
use std::sync::Arc;

use bae_model::{PrimPath, Time};
use bae_motion::query;
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use serde_json::json;

use crate::session::SharedSession;
use crate::why;

pub(crate) mod save;
pub use save::{WritePreset, register_preset_writer};

pub(crate) use bae_ui_panels::presets::*;
pub use bae_ui_panels::presets::{
    PresetSource, RecentPresets, register_preset_index, register_recent_presets,
};

/// Says what there is to say of the preset: that it is none, what of it is left out.
fn alert(cx: &PanelContext<'_>, parts: &Parts) {
    if !parts.notes.is_empty() {
        crate::dialogs::alert(cx, tr("Apply Animation Preset"), parts.notes.join("\n\n"));
    }
}

/// `effect.apply_preset`'s parameters for `parts` at comp time `time`.
fn params(parts: &Parts, layers: &[PrimPath], time: Time) -> serde_json::Value {
    let mut params = serde_json::to_value(&*parts.content).unwrap_or_default();
    params["layers"] = json!(layers);
    params["time"] = json!(time);
    params
}

/// Animation ▸ Save Animation Preset...: a file for what is selected.
pub(crate) fn save(cx: &PanelContext<'_>, session: &SharedSession) {
    let dropped = session.lock().preset_to_save.take();
    match dropped.or_else(|| save::to_save(cx.stage, session)) {
        Some(what) => save::save(cx, &what),
        None => why::say(cx, crate::actions::ids::SAVE_PRESET, why::NO_PROPERTIES),
    }
}

/// Browse Presets…: AE opens the presets in Bridge to browse and apply them;
/// here the Effects & Presets panel opens on * Animation Presets.
pub(crate) fn browse(cx: &mut PanelContext<'_>, session: &SharedSession) {
    session.lock().browse_presets = true;
    cx.open_panel("effects");
}

/// Animation ▸ Recent Animation Presets' item `index` (0, the newest, is
/// Cmd+Opt+Shift+F: Apply Recently Used Animation Preset) on `layers`.
pub(crate) fn apply_recent(cx: &mut PanelContext<'_>, layers: &[PrimPath], index: usize) {
    let Some(source) = cx
        .resources
        .get::<Arc<RecentPresets>>()
        .and_then(|r| r.get(index))
    else {
        return;
    };
    apply_to_selection(cx, layers, &source, &source.parts());
}

/// Applies the preset at `path` to the selected layers.
pub(crate) fn apply_file(cx: &mut PanelContext<'_>, session: &SharedSession, path: &Path) {
    let layers = session.lock().selected_layers.clone();
    let source = PresetSource::File(path.to_owned());
    apply_to_selection(cx, &layers, &source, &source.parts());
}

/// Applies a preset to the selected layers (AE: those that can take it), or to
/// a new layer when none is.
pub(crate) fn apply_to_selection(
    cx: &mut PanelContext<'_>,
    selected: &[PrimPath],
    source: &PresetSource,
    parts: &Parts,
) {
    if selected.is_empty() {
        return apply_to_new_layer(cx, source, parts);
    }
    // Lights and cameras take no effects, but settings of their own.
    if !parts.only_effects() {
        return apply_to_layers(cx, selected, source, parts);
    }
    let mut effects = parts.content.effects.iter();
    let audio = !parts.content.effects.is_empty()
        && effects.all(|e| crate::effects::is_audio(cx, &e.match_name));
    let (layers, refused) = crate::effects::applicable(cx, selected, audio);
    if layers.is_empty() && refused {
        crate::effects::refuse_lights_and_cameras(cx);
    } else {
        apply_to_layers(cx, &layers, source, parts);
    }
}

pub(crate) fn apply_to_layers(
    cx: &mut PanelContext<'_>,
    layers: &[PrimPath],
    source: &PresetSource,
    parts: &Parts,
) {
    if layers.is_empty() {
        return;
    }
    alert(cx, parts);
    if parts.content.is_empty() {
        return;
    }
    if let Some(recent) = cx.resources.get::<Arc<RecentPresets>>() {
        recent.note(source);
    }
    // AE selects the layers it goes on (a drop's target too).
    let time = {
        let session = crate::common::session(cx.resources);
        let mut s = session.lock();
        s.selected_layers = layers.to_vec();
        s.active_time()
    };
    cx.invoke_with("effect.apply_preset", params(parts, layers, time));
    crate::effects::open_controls(cx, &layers[0]);
}

/// Gives `effect` the values, keys and expressions of a preset for effects of
/// its kind (the menu above it in Effect Controls).
pub(crate) fn apply_onto(cx: &mut PanelContext<'_>, effect: &PrimPath, source: &PresetSource) {
    let parts = &source.parts();
    alert(cx, parts);
    if parts.content.is_empty() {
        return;
    }
    let time = crate::common::session(cx.resources).lock().active_time();
    let mut params = params(parts, &[], time);
    params["onto"] = json!(effect);
    cx.invoke_with("effect.apply_preset", params);
}

/// A preset double-clicked with no layer selected (AE): a new layer in the
/// active comp (text for a preset with text properties, else a comp-size
/// solid), named after the preset, takes it in the same undo step and
/// becomes the selected layer.
pub(crate) fn apply_to_new_layer(cx: &mut PanelContext<'_>, source: &PresetSource, parts: &Parts) {
    let session = crate::common::session(cx.resources);
    let Some(info) = crate::common::active_comp(cx.stage, &session) else {
        return;
    };
    alert(cx, parts);
    if parts.content.is_empty() {
        return;
    }
    if let Some(recent) = cx.resources.get::<Arc<RecentPresets>>() {
        recent.note(source);
    }
    let time = {
        let mut s = session.lock();
        s.expect(crate::session::Pending::NewLayers {
            comp: info.path.clone(),
            before: query::comp_layers(cx.stage, &info.path),
        });
        s.active_time()
    };
    let mut params = params(parts, &[], time);
    params["new_layer"] = json!({"comp": info.path, "name": source.name()});
    cx.invoke_with("effect.apply_preset", params);
    cx.invoke_with(
        bae_ui::action::ids::OPEN_PANEL,
        json!({"id": "effect_controls"}),
    );
}

/// Animation ▸ Apply Animation Preset...: the open panel, then the preset.
pub(crate) fn apply(cx: &mut PanelContext<'_>, session: &SharedSession) {
    let request = OpenRequest {
        title: tr("Apply Animation Preset").to_owned(),
        filters: vec![(
            tr("Animation Preset").to_owned(),
            vec![EXTENSION.to_owned(), AE_EXTENSION.to_owned()],
        )],
        multiple: false,
        folders: false,
    };
    if let Some(path) = SharedFilePicker::open(cx.resources, &request).first() {
        apply_file(cx, session, path);
    }
}

/// Registers the Chinese strings (`MotionUiModule::build`).
pub(crate) fn register(_app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    bae_ui::i18n::register(save::ZH);
    bae_ui_panels::presets::register_text();
}

/// Chinese for presets (AE 26).
const ZH: &[(&str, &str)] = &[
    ("Save Animation Preset As:", "动画预设另存为:"),
    ("Animation Preset", "动画预设"),
    ("Save Animation Preset", "保存动画预设"),
    ("Apply Animation Preset", "应用动画预设"),
    ("The preset could not be saved.", "无法保存预设。"),
    (
        "Save Selection as Animation Preset",
        "将所选效果另存为动画预设",
    ),
    ("Show Effects", "显示效果"),
    ("Show Animation Presets", "显示动画预设"),
    ("Refresh List", "刷新列表"),
];

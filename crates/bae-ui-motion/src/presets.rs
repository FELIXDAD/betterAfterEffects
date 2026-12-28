//! Animation presets on layers (AE: Animation ▸ Save / Apply Animation Preset, the
//! Effects & Presets panel's * Animation Presets). What a preset is, its files and their
//! folders are in [`bae_ui_panels::presets`]. Applying one adds its effects and contents to
//! the selected layers and sets its properties and styles in one undo step
//! (`effect.apply_preset`).

use std::path::Path;
use std::sync::Arc;

use bae_model::{PrimPath, Stage, Time};
use bae_motion::query;
use bae_ui::files::{OpenRequest, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use serde_json::json;

use crate::session::SharedSession;
use crate::why;

pub(crate) use bae_ui_panels::presets::*;
pub use bae_ui_panels::presets::{
    PresetSource, RecentPresets, register_preset_index, register_recent_presets,
};

/// The effects to save: the selected ones of the one selected layer (AE
/// 26.2 greys Save Animation Preset for a layer with nothing selected in it
/// and for a selection across layers).
pub(crate) fn effects_to_save(session: &SharedSession) -> Vec<PrimPath> {
    let s = session.lock();
    let [layer] = s.selected_layers.as_slice() else {
        return Vec::new();
    };
    s.selected_effects
        .iter()
        .filter(|e| bae_motion::effect::layer_of_effect(e).as_ref() == Some(layer))
        .cloned()
        .collect()
}

/// The preset of `effects`, its first keyframe at the current time (AE 26.2).
pub(crate) fn preset_of(stage: &Stage, effects: &[PrimPath], t: Time) -> Preset {
    of_effects(stage, effects, t, None)
}

/// Animation ▸ Save Animation Preset...: the save panel in the presets folder,
/// then the file.
pub(crate) fn save(cx: &PanelContext<'_>, session: &SharedSession) {
    let effects = effects_to_save(session);
    if effects.is_empty() {
        why::say(cx, crate::actions::ids::SAVE_PRESET, why::NO_EFFECTS);
        return;
    }
    let t = session.lock().active_time();
    let preset = preset_of(cx.stage, &effects, t);
    let dir = folder(cx.resources);
    if let Some(d) = &dir {
        let _ = std::fs::create_dir_all(d);
    }
    let name = effects
        .first()
        .map(|e| query::display_name_of(cx.stage, e))
        .unwrap_or_default();
    let request = SaveRequest {
        title: tr("Save Animation Preset As:").to_owned(),
        filters: vec![(
            tr("Animation Preset").to_owned(),
            vec![EXTENSION.to_owned()],
        )],
        directory: dir,
        file_name: format!("{name}.{EXTENSION}"),
    };
    let Some(path) = SharedFilePicker::save(cx.resources, &request) else {
        return;
    };
    if bae_ui_panels::presets::save(cx.resources, &path, &preset).is_err() {
        crate::dialogs::alert(
            cx,
            tr("Save Animation Preset"),
            tr("The preset could not be saved.").to_owned(),
        );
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
    apply_to_layers(cx, layers, &source, &source.parts());
}

/// Applies the preset at `path` to the selected layers.
pub(crate) fn apply_file(cx: &mut PanelContext<'_>, session: &SharedSession, path: &Path) {
    let layers = session.lock().selected_layers.clone();
    if layers.is_empty() {
        return;
    }
    let source = PresetSource::File(path.to_owned());
    apply_to_layers(cx, &layers, &source, &source.parts());
}

/// Says what there is to say of the preset: that it is none, what of it is left out.
fn alert(cx: &PanelContext<'_>, parts: &Parts) {
    if !parts.notes.is_empty() {
        crate::dialogs::alert(cx, tr("Apply Animation Preset"), parts.notes.join("\n\n"));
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
    if parts.is_empty() {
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
    cx.invoke_with(
        "effect.apply_preset",
        json!({
            "layers": layers,
            "effects": parts.effects,
            "properties": parts.properties,
            "styles": parts.styles,
            "contents": parts.contents,
            "time": time,
        }),
    );
    crate::effects::open_controls(cx, &layers[0]);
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
    if parts.is_empty() {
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
    cx.invoke_with(
        "effect.apply_preset",
        json!({
            "layers": [],
            "effects": parts.effects,
            "properties": parts.properties,
            "styles": parts.styles,
            "contents": parts.contents,
            "time": time,
            "new_layer": {"comp": info.path, "name": source.name()},
        }),
    );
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
    bae_ui_panels::presets::register_text();
}

/// Chinese for presets (AE 26).
const ZH: &[(&str, &str)] = &[
    ("Save Animation Preset As:", "动画预设另存为:"),
    ("Animation Preset", "动画预设"),
    ("Save Animation Preset", "保存动画预设"),
    ("Apply Animation Preset", "应用动画预设"),
    ("The preset could not be saved.", "无法保存预设。"),
    ("Show Effects", "显示效果"),
    ("Show Animation Presets", "显示动画预设"),
    ("Refresh List", "刷新列表"),
];

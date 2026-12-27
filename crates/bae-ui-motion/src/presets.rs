//! Animation presets on layers (AE: Animation ▸ Save / Apply Animation Preset, the
//! Effects & Presets panel's * Animation Presets). What a preset is, its files and their
//! folders are in [`bae_ui_panels::presets`]. Applying one adds its effects and contents to
//! the selected layers and sets its properties and styles in one undo step
//! (`effect.apply_preset`).

use std::path::Path;
use std::sync::Arc;

use bae_model::{Keyframe, PrimPath, Stage, Time};
use bae_motion::effect::PresetEffect;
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

/// The preset of `effects`: each parameter's keyframes, else its value at
/// comp time `t`. AE applies a preset's earliest keyframe at the current
/// time and the others at their distance from it (AE 26.2), so the keys are
/// stored from the earliest one.
pub(crate) fn preset_of(stage: &Stage, effects: &[PrimPath], t: Time) -> Preset {
    let params = |e: &PrimPath| -> Vec<String> {
        stage.prim(e).map_or_else(Vec::new, |v| {
            v.attr_names()
                .into_iter()
                .filter(|a| a.starts_with("param:"))
                .map(str::to_owned)
                .collect()
        })
    };
    // Keyframes in comp time.
    let keys_of = |e: &PrimPath, a: &str| -> Vec<(Time, Keyframe)> {
        query::attr_spec(stage, e, a).map_or_else(Vec::new, |s| {
            s.keyframes
                .iter()
                .map(|(kt, k)| (query::to_comp_time(stage, e, *kt), k.clone()))
                .collect()
        })
    };
    let first = effects
        .iter()
        .flat_map(|e| params(e).into_iter().flat_map(move |a| keys_of(e, &a)))
        .map(|(t, _)| t)
        .min();
    let effects = effects
        .iter()
        .filter_map(|e| {
            let view = stage.prim(e)?;
            let match_name = query::static_value(&view, "match_name")
                .and_then(|v| v.as_str().map(str::to_owned))?;
            let mut preset = PresetEffect {
                match_name,
                disabled: query::static_value(&view, "enabled").and_then(|v| v.as_bool())
                    == Some(false),
                ..Default::default()
            };
            for a in params(e) {
                let keys = keys_of(e, &a);
                if let (Some(first), false) = (first, keys.is_empty()) {
                    let keys = keys.into_iter().map(|(t, k)| (t - first, k)).collect();
                    preset.keys.insert(a, keys);
                } else if let Some(v) =
                    query::sample_attr(stage, e, &a, query::to_key_time(stage, e, t))
                        .or_else(|| query::static_value(&view, &a))
                {
                    preset.values.insert(a, v);
                }
            }
            let state = bae_model::effect::STATE_ATTR;
            if let Some(v) = view.value(state) {
                preset.values.insert(state.to_owned(), v.clone());
            }
            Some(preset)
        })
        .collect();
    Preset {
        format: "bae-animation-preset".into(),
        version: 1,
        effects,
        properties: Vec::new(),
        styles: Vec::new(),
        contents: Vec::new(),
        skipped: Vec::new(),
        unused: Vec::new(),
    }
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
    if serde_json::to_vec_pretty(&preset)
        .map_err(std::io::Error::other)
        .and_then(|data| std::fs::write(&path, data))
        .is_err()
    {
        crate::dialogs::alert(
            cx,
            tr("Save Animation Preset"),
            tr("The preset could not be saved.").to_owned(),
        );
    } else if let Some(index) = cx.resources.get::<Arc<PresetIndex>>() {
        index.refresh(true);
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

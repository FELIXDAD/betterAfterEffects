//! Animation presets (AE: Animation ▸ Save / Apply Animation Preset, the
//! Effects & Presets panel's * Animation Presets): a preset holds effects with
//! their parameter values, saved as a `.baepreset` file (JSON) in the user
//! presets folder. Applying one adds its effects to the selected layers in one
//! undo step (`effect.apply_preset`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_model::{Keyframe, PrimPath, Stage, Time};
use bae_motion::effect::PresetEffect;
use bae_motion::query;
use bae_ui::files::{OpenRequest, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::session::SharedSession;
pub(crate) mod builtins;

/// Extension of BAE's preset files.
pub const EXTENSION: &str = "baepreset";

/// A preset file.
#[derive(Debug, Serialize, Deserialize)]
pub struct Preset {
    /// `bae-animation-preset`.
    pub format: String,
    pub version: u32,
    pub effects: Vec<PresetEffect>,
}

/// The user presets folder (AE: User Presets), created on first use.
pub(crate) fn folder(resources: &bae_app::Resources) -> Option<PathBuf> {
    let dirs = resources.get::<bae_platform::AppDirs>()?;
    Some(dirs.data.join("Presets"))
}

/// The presets in `folder`, by name (file name without the extension).
pub(crate) fn list(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(folder)
        .map(|dir| {
            dir.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == EXTENSION))
                .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|a| a.0.to_lowercase());
    out
}

#[derive(Clone)]
pub(crate) struct IndexedPreset {
    pub name: String,
    pub path: PathBuf,
    pub effects: Arc<[PresetEffect]>,
    stamp: Option<(std::time::SystemTime, u64)>,
}

type PresetList = Arc<[IndexedPreset]>;

#[derive(Default)]
struct IndexState {
    entries: PresetList,
    scanned: Option<Instant>,
    busy: bool,
    refresh_again: bool,
}

/// The startup worker and all panels share one directory snapshot.
pub(crate) struct PresetIndex {
    folder: PathBuf,
    state: Mutex<IndexState>,
}

impl PresetIndex {
    pub(crate) fn entries(&self) -> PresetList {
        self.state.lock().unwrap().entries.clone()
    }

    fn begin(&self, force: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.busy {
            state.refresh_again |= force;
            return false;
        }
        if !force
            && state
                .scanned
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return false;
        }
        state.busy = true;
        true
    }

    fn scan(&self) {
        loop {
            let previous = self.entries();
            let entries = list(&self.folder)
                .into_iter()
                .filter_map(|(name, path)| {
                    let stamp = std::fs::metadata(&path)
                        .ok()
                        .and_then(|m| Some((m.modified().ok()?, m.len())));
                    if stamp.is_some()
                        && let Some(entry) =
                            previous.iter().find(|e| e.path == path && e.stamp == stamp)
                    {
                        return Some(entry.clone());
                    }
                    let preset = read(&path)?;
                    Some(IndexedPreset {
                        name,
                        path,
                        effects: preset.effects.into(),
                        stamp,
                    })
                })
                .collect();
            let mut state = self.state.lock().unwrap();
            state.entries = entries;
            state.scanned = Some(Instant::now());
            if !std::mem::take(&mut state.refresh_again) {
                state.busy = false;
                break;
            }
        }
        bae_gpu::warm_up::request_redraw();
    }

    pub(crate) fn refresh(self: &Arc<Self>, force: bool) {
        if self.begin(force) {
            let index = self.clone();
            if std::thread::Builder::new()
                .name("bae-preset-index".into())
                .spawn(move || index.scan())
                .is_err()
            {
                self.state.lock().unwrap().busy = false;
            }
        }
    }
}

impl bae_gpu::WarmUp for PresetIndex {
    fn name(&self) -> &str {
        "animation preset directory"
    }
    fn run(&self, _: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        if self.begin(false) {
            self.scan();
        }
        Ok(())
    }
}

/// Registers the directory selected by the shell before the first GUI frame.
pub fn register_preset_index(app: &mut bae_app::App, directory: PathBuf) {
    let index = Arc::new(PresetIndex {
        folder: directory,
        state: Mutex::default(),
    });
    app.registry::<dyn bae_gpu::WarmUp>()
        .register_arc(
            bae_app::Owner::module("bae-ui-motion"),
            "bae.motion/preset-index",
            index.clone(),
        )
        .expect("unique preset warm-up");
    app.insert_resource(index);
}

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
            Some(preset)
        })
        .collect();
    Preset {
        format: "bae-animation-preset".into(),
        version: 1,
        effects,
    }
}

/// Animation ▸ Save Animation Preset...: the save panel in the presets folder,
/// then the file.
pub(crate) fn save(cx: &PanelContext<'_>, session: &SharedSession) {
    let effects = effects_to_save(session);
    if effects.is_empty() {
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

/// Reads a preset file.
pub(crate) fn read(path: &Path) -> Option<Preset> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Where an applied preset came from: its file, or BAE's built-in preset of
/// that name. Animation ▸ Recent Animation Presets applies it again (a file is
/// read again, as AE does).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetSource {
    File(PathBuf),
    Builtin(String),
}

impl PresetSource {
    /// Its menu name: the file's name without the extension (AE), a built-in
    /// preset's name in the UI language.
    pub fn name(&self) -> String {
        match self {
            Self::File(path) => path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            Self::Builtin(name) => tr(name).to_owned(),
        }
    }

    fn effects(&self) -> Option<Vec<PresetEffect>> {
        match self {
            Self::File(path) => read(path).map(|p| p.effects),
            Self::Builtin(name) => builtins::LIBRARY
                .iter()
                .find(|r| r.name == name)
                .map(|r| vec![r.build()]),
        }
    }
}

/// How many presets Animation ▸ Recent Animation Presets lists (AE 26.2:
/// "Number of Favorite Menu Entries" = 20).
const RECENT_KEPT: usize = 20;

/// The presets applied last, newest first, kept across sessions as AE keeps
/// them in its preferences.
pub struct RecentPresets {
    file: PathBuf,
    list: Mutex<Vec<PresetSource>>,
    generation: AtomicU64,
}

impl RecentPresets {
    fn note(&self, source: &PresetSource) {
        let mut list = self.list.lock().unwrap();
        list.retain(|s| s != source);
        list.insert(0, source.clone());
        list.truncate(RECENT_KEPT);
        let written = self
            .file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&self.file, serde_json::to_vec(&*list)?));
        if let Err(error) = written {
            tracing::debug!("recent presets: {error}");
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn get(&self, index: usize) -> Option<PresetSource> {
        self.list.lock().unwrap().get(index).cloned()
    }

    /// Bumped by every change (the menu bar refreshes the submenu then).
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// The submenu's items, newest first.
    pub fn names(&self) -> Vec<String> {
        self.list
            .lock()
            .unwrap()
            .iter()
            .map(PresetSource::name)
            .collect()
    }
}

impl RecentPresets {
    /// The list saved in `file` (leaving out files that are gone).
    pub(crate) fn load(file: PathBuf) -> Self {
        let list: Vec<PresetSource> = std::fs::read(&file)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let list = list
            .into_iter()
            .filter(|s| !matches!(s, PresetSource::File(path) if !path.exists()))
            .collect();
        Self {
            file,
            list: Mutex::new(list),
            generation: AtomicU64::new(0),
        }
    }
}

/// Loads the recent presets saved in `file` (shell start-up).
pub fn register_recent_presets(app: &mut bae_app::App, file: PathBuf) {
    app.insert_resource(Arc::new(RecentPresets::load(file)));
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
    match source.effects() {
        Some(effects) => apply_to_layers(cx, layers, &source, &effects),
        None => crate::dialogs::alert(
            cx,
            tr("Apply Animation Preset"),
            tr("The file is not an animation preset.").to_owned(),
        ),
    }
}

/// Applies the preset at `path` to the selected layers.
pub(crate) fn apply_file(cx: &mut PanelContext<'_>, session: &SharedSession, path: &Path) {
    let layers = session.lock().selected_layers.clone();
    if layers.is_empty() {
        return;
    }
    match read(path) {
        Some(p) => apply_to_layers(
            cx,
            &layers,
            &PresetSource::File(path.to_owned()),
            &p.effects,
        ),
        None => crate::dialogs::alert(
            cx,
            tr("Apply Animation Preset"),
            tr("The file is not an animation preset.").to_owned(),
        ),
    }
}

pub(crate) fn apply_to_layers(
    cx: &mut PanelContext<'_>,
    layers: &[PrimPath],
    source: &PresetSource,
    effects: &[PresetEffect],
) {
    if layers.is_empty() {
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
        json!({"layers":layers,"effects":effects,"time":time}),
    );
    crate::effects::open_controls(cx, &layers[0]);
}

/// A preset double-clicked with no layer selected (AE): a new comp-size
/// solid in the active comp, named after the preset, takes it in the same
/// undo step and becomes the selected layer.
pub(crate) fn apply_to_new_layer(
    cx: &mut PanelContext<'_>,
    source: &PresetSource,
    effects: &[PresetEffect],
) {
    let session = crate::common::session(cx.resources);
    let Some(info) = crate::common::active_comp(cx.stage, &session) else {
        return;
    };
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
        json!({"layers": [], "effects": effects, "time": time,
               "new_layer": {"comp": info.path, "name": source.name()}}),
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
            vec![EXTENSION.to_owned()],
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
    bae_ui::i18n::register(builtins::ZH);
}

/// Chinese for presets (AE 26).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Save Animation Preset As:", "动画预设另存为:"),
    ("Animation Preset", "动画预设"),
    ("Save Animation Preset", "保存动画预设"),
    ("Apply Animation Preset", "应用动画预设"),
    ("The preset could not be saved.", "无法保存预设。"),
    (
        "The file is not an animation preset.",
        "该文件不是动画预设。",
    ),
    ("* Animation Presets", "* 动画预设"),
    ("Show Effects", "显示效果"),
    ("Show Animation Presets", "显示动画预设"),
    ("Refresh List", "刷新列表"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_round_trip_through_files() {
        let preset = Preset {
            format: "bae-animation-preset".into(),
            version: 1,
            effects: vec![PresetEffect {
                match_name: "ADBE Gaussian Blur 2".into(),
                values: [("param:1".to_owned(), bae_model::Value::Float(25.0))]
                    .into_iter()
                    .collect(),
                ..Default::default()
            }],
        };
        let dir = std::env::temp_dir().join(format!("bae-presets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("Blur.{EXTENSION}"));
        std::fs::write(&path, serde_json::to_string(&preset).unwrap()).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let listed = list(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].0, "Blur");
        let back = read(&path).unwrap();
        assert_eq!(back.effects[0].match_name, "ADBE Gaussian Blur 2");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod recent_tests {
    use super::*;

    /// AE 26.2: newest first, a preset applied again moves to the top, 20 kept.
    #[test]
    fn recent_presets_are_newest_first_once_each_twenty_at_most() {
        let dir = tempfile::tempdir().unwrap();
        let recent = RecentPresets::load(dir.path().join("recent.json"));
        let builtin = |n: usize| PresetSource::Builtin(format!("Preset {n}"));
        for n in 0..25 {
            recent.note(&builtin(n));
        }
        recent.note(&builtin(10));
        let names = recent.names();
        assert_eq!(names.len(), RECENT_KEPT);
        assert_eq!(names[..3], ["Preset 10", "Preset 24", "Preset 23"]);
        assert_eq!(names.iter().filter(|n| *n == "Preset 10").count(), 1);
    }
}

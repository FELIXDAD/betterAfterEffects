//! The Effects & Presets panel: AE's effect categories and the animation presets in
//! the tree the workspaces share ([`bae_ui_panels::catalog`]). Double-click an effect
//! to apply it to the selected layers, or drag it onto a layer in the timeline or the
//! composition viewer. Effects BAE does not implement are greyed.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use bae_model::ColdSort as _;
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use bae_ui_panels::catalog::{Asked, Catalog, CatalogSide, Entry, Folder, Keys, On, Tree};
use bae_ui_panels::effects::What;
use egui::Ui;
use serde::{Deserialize, Serialize};

use crate::actions;
use crate::common;
use crate::presets::{AePresets, IndexedPreset, PresetIndex, PresetSource, builtins};

/// The Effects & Presets panel.
#[derive(Default)]
pub struct EffectsPanel {
    catalog: Catalog,
    side: MotionEffects,
}

/// What the panel lists on layers, and how.
#[derive(Default)]
struct MotionEffects {
    options: Options,
    /// The tree last made, and what of.
    made: Option<(Source, Arc<Tree>)>,
}

/// What the tree is made of; the same makes the same tree.
#[derive(Clone)]
struct Source {
    options: Options,
    /// The project's.
    depth: u8,
    language: bae_ui::i18n::Lang,
    /// Of the effects' definitions: effects loaded or unloaded later show at once.
    effects: u64,
    presets: Arc<[IndexedPreset]>,
    /// Those that come with every After Effects installed here.
    ae: Arc<[AePresets]>,
}

impl Source {
    fn same(&self, other: &Self) -> bool {
        // (No presets at all are an empty list, a new one every time.)
        let list = |a: &Arc<[IndexedPreset]>, b: &Arc<[IndexedPreset]>| {
            Arc::ptr_eq(a, b) || a.is_empty() && b.is_empty()
        };
        let ae = Arc::ptr_eq(&self.ae, &other.ae) || self.ae.is_empty() && other.ae.is_empty();
        self.options == other.options
            && self.depth == other.depth
            && self.language == other.language
            && self.effects == other.effects
            && list(&self.presets, &other.presets)
            && ae
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Grouping {
    #[default]
    Categories,
    Folders,
    Alphabetical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Options {
    show_effects: bool,
    show_presets: bool,
    all_depths: bool,
    gpu_only: bool,
    grouping: Grouping,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            show_effects: true,
            show_presets: true,
            all_depths: true,
            gpu_only: false,
            grouping: Grouping::Categories,
        }
    }
}

const FOLDERS: &str = if cfg!(windows) {
    "Explorer Folders"
} else {
    "Finder Folders"
};
const REVEAL: &str = if cfg!(windows) {
    "Reveal in Explorer"
} else {
    "Reveal in Finder"
};

/// The Animation menu omits the ellipsis in Chinese. The panel menu includes it in both languages.
pub(super) fn save_preset_title() -> String {
    format!("{}...", tr("Save Animation Preset"))
}

impl Options {
    fn accepts(&self, capabilities: u8, depth: u8) -> bool {
        self.show_effects
            && (!self.gpu_only || capabilities & 8 != 0)
            && (depth == 1 || self.all_depths || capabilities & depth != 0)
    }
}

/// The project's color depth as an effect capability bit.
fn project_depth(stage: &bae_model::Stage) -> u8 {
    match bae_motion::project_settings::bit_depth(stage) {
        8 => 1,
        32 => 4,
        _ => 2,
    }
}

impl EffectsPanel {
    pub(super) fn restore(state: Option<&serde_json::Value>) -> Self {
        let options = state
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        Self {
            side: MotionEffects {
                options,
                made: None,
            },
            ..Self::default()
        }
    }
}

/// Where what is selected is on disk.
fn location<'a>(
    picked: Option<On<'a>>,
    installed: Option<&'a super::manager::Installed>,
) -> Option<&'a std::path::Path> {
    let Some(On::Entry(entry)) = picked else {
        return None;
    };
    match &entry.what {
        What::Preset(PresetSource::File(path)) => Some(path),
        What::Effect(name) => installed?.location(name),
        _ => None,
    }
}

/// Folder of the presets (AE lists it first).
const PRESETS: &str = "* Animation Presets";

/// The texts something is found by.
fn found_by<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let texts: Vec<_> = texts.into_iter().map(str::to_lowercase).collect();
    texts.join("\n")
}

fn folder(id: impl Into<String>, title: impl Into<String>) -> Folder {
    Folder {
        id: id.into(),
        title: title.into(),
        ..Folder::default()
    }
}

/// The presets that come with BAE in `recipes`, whose folders all start with `prefix`.
fn builtin_folders(tree: &mut Tree, recipes: &'static [builtins::Recipe], prefix: &str) {
    let segment = |r: &builtins::Recipe| r.folder[prefix.len()..].split('/').next().unwrap_or("");
    for group in recipes.chunk_by(|a, b| segment(a) == segment(b)) {
        let name = segment(&group[0]);
        let path = format!("{prefix}{name}");
        tree.folder(folder(format!("presets/{path}"), tr(name)), |tree| {
            if group[0].folder != path {
                builtin_folders(tree, group, &format!("{path}/"));
                return;
            }
            for r in group {
                let names = r.folder.split('/').chain([r.name]);
                tree.entry(Entry::new(
                    What::Preset(PresetSource::Builtin(r.name.into())),
                    tr(r.name),
                    found_by(names.flat_map(|n| [n, tr(n)])),
                ));
            }
        });
    }
}

/// The preset files in folder `below` ("" at the top) of `entries`, which are in folder
/// order, its folders first. `key` names the list among the panel's open folders.
fn preset_files(tree: &mut Tree, key: &str, entries: &[IndexedPreset], below: &str) {
    let here = entries.iter().take_while(|e| e.folder == below).count();
    let (files, deeper) = entries.split_at(here);
    let start = if below.is_empty() { 0 } else { below.len() + 1 };
    let name = |e: &IndexedPreset| -> String {
        let rest = e.folder.get(start..).unwrap_or_default();
        rest.split('/').next().unwrap_or_default().to_owned()
    };
    for group in deeper.chunk_by(|a, b| name(a) == name(b)) {
        let title = name(&group[0]);
        let path = format!("{}{title}", &group[0].folder[..start]);
        tree.folder(folder(format!("{key}/{path}"), title), |tree| {
            preset_files(tree, key, group, &path);
        });
    }
    for e in files {
        let find = found_by([e.name.as_str(), e.folder.as_str()]);
        tree.entry(Entry::new(What::Preset(e.source()), &e.name, find));
    }
}

impl MotionEffects {
    fn presets(tree: &mut Tree, of: &Source) {
        let stays = |folder| Folder {
            stays: true,
            ..folder
        };
        tree.folder(stays(folder(PRESETS, tr(PRESETS))), |tree| {
            // The presets that come with the After Effects installed here, in its folders.
            for ae in of.ae.iter().filter(|ae| !ae.entries.is_empty()) {
                let id = format!("presets/ae/{}", ae.app);
                tree.folder(folder(&id, &ae.app), |tree| {
                    preset_files(tree, &id, &ae.entries, "");
                });
            }
            builtin_folders(tree, builtins::LIBRARY, "");
            tree.folder(stays(folder("presets/user", tr("User Presets"))), |tree| {
                preset_files(tree, "presets/user", &of.presets, "");
            });
        });
    }

    fn effects(tree: &mut Tree, of: &Source, cx: &PanelContext<'_>) {
        let registries = super::registries(cx.resources);
        let implemented = |m: &str| registries.as_ref().is_some_and(|r| r.def(m).is_some());
        // AE's effects, plus registered effects AE does not have (plugins)
        // under their own category.
        let manager = cx.resources.get::<super::manager::Installed>();
        let mut rows: Vec<Row> = super::directory()
            .iter()
            .filter(|e| !manager.is_some_and(|m| m.disabled(e.match_name)))
            .map(|e| Row {
                match_name: e.match_name.to_owned(),
                name: tr(e.name).to_owned(),
                category: e.category.to_owned(),
                folder: "Built-in Effects".into(),
                capabilities: e.capabilities,
                extra: format!("{} {}", e.name, e.name_zh),
            })
            .collect();
        if let Some(r) = &registries {
            rows.extend(registry_rows(&r.defs));
        }
        rows.retain(|r| of.options.accepts(r.capabilities, of.depth));
        // Categories sorted by their shown names (AE sorts by localized name).
        let grouping = of.options.grouping;
        let mut by_category: BTreeMap<String, (String, Vec<Row>)> = BTreeMap::new();
        for row in rows {
            let group = match grouping {
                Grouping::Categories => &row.category,
                Grouping::Folders => &row.folder,
                Grouping::Alphabetical => "",
            };
            by_category
                .entry(tr(group).to_owned())
                .or_insert_with(|| (group.to_owned(), Vec::new()))
                .1
                .push(row);
        }
        for (title, (id, mut effects)) in by_category {
            effects.cold_sort_by(|a, b| a.name.cmp(&b.name));
            let list = |tree: &mut Tree| {
                for e in effects {
                    let find = found_by([&*e.name, &e.extra, &e.match_name]);
                    let can = implemented(&e.match_name);
                    tree.entry(Entry {
                        why_not: (!can).then_some("Not available in BAE yet"),
                        ..Entry::new(What::Effect(e.match_name), e.name, find)
                    });
                }
            };
            if grouping == Grouping::Alphabetical {
                list(tree);
                continue;
            }
            let plain = Folder {
                plain: true,
                ..folder(id, title)
            };
            tree.folder(plain, list);
        }
    }
}

/// The rows of the registered effects the AE directory does not list:
/// plugins' (with or without a category) and BAE's own. Pseudo effects come
/// with the projects that use them (AE lists only its own and the user's
/// PresetEffects.xml), and AE's preset controls only with presets: no list
/// shows either, nor plug-in effects whose makers took them out of use.
fn registry_rows(defs: &bae_app::Registry<bae_model::EffectDef>) -> Vec<Row> {
    let catalogued: HashSet<_> = super::directory().iter().map(|e| e.match_name).collect();
    defs.snapshot()
        .iter()
        .map(|entry| entry.item())
        .filter(|def| {
            !catalogued.contains(def.match_name.as_str())
                && def.category != bae_model::effect::UNLISTED
                && !bae_model::effect::is_pseudo(&def.match_name)
                && !bae_effects::is_preset_control(&def.match_name)
        })
        .map(|def| Row {
            match_name: def.match_name.clone(),
            name: tr(&def.name).to_owned(),
            category: super::listed_category(&def.category).to_owned(),
            folder: def
                .plugin
                .as_ref()
                .map_or_else(|| "Built-in Effects".into(), |p| p.id.clone()),
            capabilities: 7 | if def.gpu { 8 } else { 0 },
            extra: def.name.clone(),
        })
        .collect()
}

/// One effect row: an AE effect or a registered effect AE does not have.
struct Row {
    match_name: String,
    /// Shown name.
    name: String,
    /// Category (English key).
    category: String,
    folder: String,
    capabilities: u8,
    /// The other language's name (search matches both).
    extra: String,
}

impl CatalogSide for MotionEffects {
    fn tree(&mut self, cx: &PanelContext<'_>) -> Arc<Tree> {
        let index = cx.resources.get::<Arc<PresetIndex>>();
        if let Some(index) = index.filter(|_| self.options.show_presets) {
            index.refresh(false);
        }
        let of = Source {
            options: self.options.clone(),
            depth: project_depth(cx.stage),
            language: bae_ui::i18n::lang(),
            effects: super::registries(cx.resources).map_or(0, |r| r.defs.generation()),
            presets: index.map(|i| i.entries()).unwrap_or_default(),
            ae: index.map(|i| i.ae()).unwrap_or_default(),
        };
        if let Some((made, tree)) = &self.made
            && made.same(&of)
        {
            return tree.clone();
        }
        let mut tree = Tree::default();
        // * Animation Presets first, as in AE.
        if of.options.show_presets {
            Self::presets(&mut tree, &of);
        }
        Self::effects(&mut tree, &of, cx);
        let tree = Arc::new(tree);
        self.made = Some((of, tree.clone()));
        tree
    }

    /// Onto the active composition's selected layers (one undo step); without one, nothing
    /// happens (AE).
    fn use_it(&mut self, cx: &mut PanelContext<'_>, entry: &Entry) {
        let selected = super::selected_layers(cx);
        let (source, parts) = match &entry.what {
            What::Effect(name) => {
                super::apply(cx, &selected, name);
                return;
            }
            What::Preset(source) => (source, source.parts()),
            What::Transition(_) => return,
        };
        crate::presets::apply_to_selection(cx, &selected, source, &parts);
    }

    /// Properties, items and effects dragged onto the list are saved in a preset (AE: not on
    /// the search field).
    fn over(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, area: egui::Rect) {
        if ui.rect_contains_pointer(area)
            && let Some(parts) = crate::presets::save::dragged(ui.ctx())
        {
            crate::drag_feedback::accept(ui.ctx());
            if crate::drag_feedback::released(ui.ctx()) {
                egui::DragAndDrop::clear_payload(ui.ctx());
                let session = common::session(cx.resources);
                let what = crate::presets::save::dropped(cx.stage, &session, &parts);
                session.lock().preset_to_save = what;
                cx.invoke(actions::ids::SAVE_PRESET);
            }
        }
    }

    fn asked(&mut self, cx: &PanelContext<'_>) -> Asked {
        // Browse Presets…: the presets folder open, on top, unfiltered.
        let browse = std::mem::take(&mut common::session(cx.resources).lock().browse_presets);
        self.options.show_presets |= browse;
        Asked {
            browse: browse.then(|| PRESETS.to_owned()),
        }
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, picked: Option<On<'_>>) {
        let session = common::session(cx.resources);
        let can_save = crate::presets::save::can_save(cx.stage, &session);
        if ui
            .add_enabled(can_save, egui::Button::new(save_preset_title()))
            .clicked()
        {
            ui.close();
            cx.invoke(actions::ids::SAVE_PRESET);
        }
        if ui.button(tr("Browse Presets...")).clicked() {
            ui.close();
            crate::presets::browse(cx, &session);
        }
        ui.separator();
        for (value, label) in [
            (Grouping::Categories, "Categories"),
            (Grouping::Folders, FOLDERS),
            (Grouping::Alphabetical, "Alphabetical"),
        ] {
            if ui
                .radio_value(&mut self.options.grouping, value, tr(label))
                .clicked()
            {
                ui.close();
            }
        }
        ui.separator();
        let at_eight_bpc = project_depth(cx.stage) == 1;
        let mut all_depths = at_eight_bpc || self.options.all_depths;
        if ui
            .add_enabled(
                !at_eight_bpc,
                egui::Checkbox::new(&mut all_depths, tr("Show Effects for All Color Depths")),
            )
            .changed()
        {
            self.options.all_depths = all_depths;
        }
        ui.checkbox(
            &mut self.options.gpu_only,
            tr("Show GPU Capable Effects Only"),
        );
        ui.checkbox(&mut self.options.show_effects, tr("Show Effects"));
        ui.checkbox(&mut self.options.show_presets, tr("Show Animation Presets"));
        ui.separator();
        let path = location(picked, cx.resources.get::<super::manager::Installed>());
        if ui
            .add_enabled(path.is_some(), egui::Button::new(tr(REVEAL)))
            .clicked()
            && let Some(path) = path
        {
            bae_platform::reveal(path);
            ui.close();
        }
        if ui.button(tr("Refresh List")).clicked() {
            if let Some(index) = cx.resources.get::<Arc<PresetIndex>>() {
                index.refresh(true);
            }
            ui.close();
        }
        ui.separator();
        if ui.button(tr("Manage Effects...")).clicked() {
            super::open_manager(cx);
            ui.close();
        }
    }

    fn action(
        &mut self,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
        keys: &mut Keys,
        _: Option<On<'_>>,
    ) -> bool {
        // The arrow keys move the selection here, not the selected layers (AE).
        if action.id == crate::tools::ids::NUDGE {
            let step = |k: &str| {
                let by = action.params.get(k).and_then(|v| v.as_f64());
                by.map_or(0, |v| v.signum() as i32)
            };
            keys.step += step("dy");
            keys.fold += step("dx");
            return true;
        }
        let session = common::session(cx.resources);
        actions::handle(action, cx, &session)
    }
}

impl Panel for EffectsPanel {
    fn tab(&self, _cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Effects & Presets"))
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        self.catalog.on_action(&mut self.side, action, cx)
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(serde_json::to_value(&self.side.options).unwrap())
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.catalog.menu(&mut self.side, ui, cx);
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.catalog.ui(&mut self.side, ui, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Registered effects AE's directory does not have are listed, a
    /// plug-in's with no category too (under the plug-in's folder); AE's
    /// preset controls are not: they come with presets.
    #[test]
    fn uncategorized_plugin_effects_are_listed_but_not_preset_controls() {
        use bae_render::effect::registry_id;
        let mut app = bae_app::AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let defs = app.build().registry::<bae_model::EffectDef>();
        let owner = bae_app::Owner::plugin("vendor");
        for (m, plugin, category) in [
            ("Vendor Glow", true, ""),
            ("Vendor Edge", false, ""),
            ("Vendor Old", true, bae_model::effect::UNLISTED),
        ] {
            let def = bae_model::EffectDef {
                match_name: m.into(),
                name: m.into(),
                category: category.into(),
                plugin: plugin.then(|| bae_model::PluginRef {
                    id: "vendor".into(),
                    version: "1".into(),
                }),
                params: Vec::new(),
                thread_safe: true,
                gpu: false,
            };
            defs.register(owner.clone(), registry_id(m).into_owned(), def)
                .unwrap();
        }
        let rows = registry_rows(&defs);
        let listed = |m: &str| rows.iter().find(|r| r.match_name == m);
        assert_eq!(
            listed("Vendor Glow").map(|r| r.folder.as_str()),
            Some("vendor")
        );
        // The group they are in has a title.
        assert_eq!(
            listed("Vendor Glow").map(|r| r.category.as_str()),
            Some("Uncategorized")
        );
        assert!(listed("Vendor Edge").is_some());
        assert!(listed("Vendor Old").is_none());
        for m in [
            "ADBE CM Throw",
            "ADBE Sample Image",
            "ADBE Separate XYZ Position",
        ] {
            assert!(defs.contains(&registry_id(m)), "{m} is registered");
            assert!(listed(m).is_none(), "{m} is listed");
        }
    }

    #[test]
    fn depth_and_gpu_filters_combine_and_persist() {
        let options = Options {
            gpu_only: true,
            all_depths: false,
            ..Default::default()
        };
        let flags = |name| {
            super::super::directory()
                .iter()
                .find(|e| e.match_name == name)
                .unwrap()
                .capabilities
        };
        assert!(options.accepts(flags("ADBE Gaussian Blur 2"), 4));
        assert!(!options.accepts(flags("ADBE Gaussian Blur"), 4));
        assert!(!options.accepts(8 | 1, 4));
        let state = serde_json::to_value(options).unwrap();
        let restored = EffectsPanel::restore(Some(&state));
        assert_eq!(restored.save_state(), Some(state));
    }
}

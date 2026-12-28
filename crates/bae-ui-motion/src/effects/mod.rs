//! Effects in the motion workspace: the AE effect directory behind the Effect
//! menu and the Effects & Presets panel, applying effects (menu, double-click,
//! drag and drop onto layers), and the Effect Controls panel content.
//!
//! Every AE effect is listed in AE's categories; effects BAE does not
//! implement (no definition in the app's `Registry<EffectDef>`) are greyed,
//! like AE shows unavailable items. Applying runs `effect.apply` (bae-motion).

pub(crate) mod browser;
pub(crate) mod controls;
mod exr;
pub(crate) mod lut;
mod pinyin;
pub(crate) mod pseudo;
pub(crate) mod renumber;

pub(crate) use bae_ui_panels::effect_controls::plugin_ui;
pub use bae_ui_panels::effects::{
    APPLY, AeEffect, EffectRegistries, param_label_of, same_in_chinese,
};
#[cfg(test)]
pub(crate) use bae_ui_panels::effects::{
    BoxText, ae_params, below_project_depth, box_text, effect_name, global, gpu_accelerated,
    layer_masks, option_labels,
};
pub(crate) use bae_ui_panels::effects::{
    EffectDrag, chinese, definition, instance_controls, instance_name, is_layer_stage, is_missing,
    layer_choices, layer_of, layer_stage, param_label, param_of, param_position, popup_of,
    registries, reorder_index, shown_name, slider_range, stage_number,
};
pub(crate) use bae_ui_panels::effects::{listed_category, manager};
pub use bae_ui_panels::presets::LAST as LAST_PRESET;
pub(crate) use plugin_ui::color_picker as plugin_color_picker;

#[cfg(test)]
use bae_model::EffectDef;
use bae_model::{PrimPath, Stage};
use bae_render::effect::registry_id;
use bae_ui::i18n;
use bae_ui::menu::{MenuItemSpec, MenuPos};
use bae_ui::{ActionHandler, Invocation, PanelContext};
use serde_json::json;

use crate::common;
use crate::session::SharedSession;
use crate::why;

/// Action: Effect ▸ Last Effect (apply the last applied effect again).
pub const LAST_EFFECT: &str = "motion.effect.last_effect";
/// Action: Effect ▸ Remove All (every effect of the selected layers).
pub const REMOVE_ALL: &str = "motion.effect.remove_all";

/// Every AE 26 effect of the Effect menu (299 in 22 categories; from the
/// command catalog).
pub fn directory() -> &'static [AeEffect] {
    bae_ui_panels::effects::set_directory(crate::catalog::ae_effects);
    bae_ui_panels::effects::directory()
}

/// Shows what a plug-in wrote for the Info panel, for where the pointer is.
pub(crate) fn inform(session: &SharedSession, info: bae_aex::effect::drawn::Info) {
    let mut s = session.lock();
    if info.color.is_some() {
        s.info.color = info.color;
    }
    s.info.note = Some((s.selected_layers.clone(), info.lines.join("\n")));
}

/// The Chinese names of AE's effects, for the menu and the panels
/// (`bae_ui::i18n`; categories come with the menu table). Existing UI terms
/// are not overridden.
pub(crate) fn register_i18n() {
    i18n::register(bae_ui_panels::values::ZH);
    let pairs: Vec<(&'static str, &'static str)> = directory()
        .iter()
        .filter(|e| !i18n::has_translation(e.name))
        .map(|e| (e.name, e.name_zh))
        .collect();
    i18n::register(&pairs);
    i18n::register(&[(
        "Click to add a point. Drag to adjust. Shift-drag vertically. Ctrl/Cmd-click to remove.",
        "单击添加控制点，拖动调整。按住 Shift 垂直拖动，按住 Ctrl 或 Command 单击移除。",
    )]);
}

/// Brings to the front the Effect Controls that shows `layer`: one locked to
/// it, else one following the selection; when every one is locked to another
/// layer, a new one beside them (AE: Effect Controls is a viewer, and a locked
/// viewer opens another for a new layer).
pub(crate) fn open_controls(cx: &mut PanelContext<'_>, layer: &PrimPath) {
    let views = common::session(cx.resources).lock().controls_views.clone();
    let id = views
        .iter()
        .find(|(_, locked)| locked.as_ref() == Some(layer))
        .or_else(|| views.iter().find(|(_, locked)| locked.is_none()))
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| {
            if views.is_empty() {
                "effect_controls".to_owned()
            } else {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_micros();
                format!("effect_controls:layer-{stamp}")
            }
        });
    cx.invoke_with(bae_ui::action::ids::OPEN_PANEL, json!({ "id": id }));
}

/// Drops `drag` on `layers` (one undo step); effects dragged off a layer are copied onto the
/// others, selected there.
pub(crate) fn drop_on(cx: &mut PanelContext<'_>, layers: &[PrimPath], drag: &EffectDrag) {
    match drag {
        EffectDrag::Effect(m) => apply(cx, layers, m),
        EffectDrag::Preset(source, parts) => {
            crate::presets::apply_to_selection(cx, layers, source, parts)
        }
        // Between two clips, never on a layer.
        EffectDrag::Transition(_) => {}
        EffectDrag::Existing(effects) => {
            let own: Vec<PrimPath> = effects
                .iter()
                .filter_map(bae_motion::effect::layer_of_effect)
                .collect();
            let others: Vec<PrimPath> = layers
                .iter()
                .filter(|l| !own.contains(l))
                .cloned()
                .collect();
            let (targets, refused) = applicable(cx, &others, false);
            if targets.is_empty() {
                if refused {
                    refuse_lights_and_cameras(cx);
                }
                return;
            }
            let trees: Vec<_> = bae_motion::copy_content(cx.stage, effects)
                .into_iter()
                .map(|c| c.tree)
                .collect();
            let before = targets
                .iter()
                .flat_map(|l| bae_motion::effect::effects_of(cx.stage, l))
                .collect();
            common::session(cx.resources)
                .lock()
                .expect(crate::session::Pending::NewEffects {
                    layers: targets.clone(),
                    before,
                });
            cx.invoke_with(
                "effect.paste",
                json!({"layers": targets, "effects": trees, "selected": []}),
            );
        }
    }
}

/// What dragging `effect` takes ([`EffectDrag::of`]).
pub(crate) fn dragged(stage: &Stage, session: &SharedSession, effect: &PrimPath) -> EffectDrag {
    EffectDrag::of(stage, &session.lock().selected_effects, effect)
}

/// The layers of `layers` that can take an effect (AE: not lights or
/// cameras; audio layers only audio effects), and whether a light or camera
/// was left out.
pub(crate) fn applicable(
    cx: &PanelContext<'_>,
    layers: &[PrimPath],
    audio: bool,
) -> (Vec<PrimPath>, bool) {
    let mut refused = false;
    let layers = layers
        .iter()
        .filter(
            |l| match bae_motion::query::layer_kind(cx.stage, l).as_deref() {
                Some("camera" | "light") => {
                    refused = true;
                    false
                }
                Some("audio") => audio,
                _ => true,
            },
        )
        .cloned()
        .collect();
    (layers, refused)
}

/// Whether `match_name` is an audio effect (the only kind audio layers take).
pub(crate) fn is_audio(cx: &PanelContext<'_>, match_name: &str) -> bool {
    registries(cx.resources)
        .and_then(|r| r.def(match_name))
        .is_some_and(|d| d.category == "Audio")
}

/// AE's message when an effect only met lights and cameras.
pub(crate) fn refuse_lights_and_cameras(cx: &PanelContext<'_>) {
    crate::dialogs::alert(
        cx,
        bae_ui::tr("Effect"),
        bae_ui::tr("Effects cannot be applied to lights or cameras.").to_owned(),
    );
}

/// Applies `match_name` to the `layers` that can take it (one undo step) and
/// remembers it for Effect ▸ Last Effect.
pub(crate) fn apply(cx: &mut PanelContext<'_>, layers: &[PrimPath], match_name: &str) {
    let none = layers.is_empty();
    let (layers, refused) = applicable(cx, layers, is_audio(cx, match_name));
    if layers.is_empty() {
        if refused {
            refuse_lights_and_cameras(cx);
        } else {
            let why = if none { why::NO_LAYER } else { why::ONLY_SOUND };
            why::say(cx, APPLY, why);
        }
        return;
    }
    let layers = layers.as_slice();
    // AE selects the layers the effect goes on (a drop's target too) and the
    // applied effect (its point controls show in the viewer).
    let before = layers
        .iter()
        .flat_map(|l| bae_motion::effect::effects_of(cx.stage, l))
        .collect();
    {
        let session = common::session(cx.resources);
        let mut s = session.lock();
        s.selected_layers = layers.to_vec();
        s.expect(crate::session::Pending::NewEffects {
            layers: layers.to_vec(),
            before,
        });
    }
    cx.invoke_with(
        "effect.apply",
        json!({"layers": layers, "match_name": match_name}),
    );
    // AE brings Effect Controls to the front with the new effect.
    if let Some(layer) = layers.first() {
        open_controls(cx, layer);
    }
    common::session(cx.resources).lock().last_effect = Some(match_name.to_owned());
}

/// The selected layers of the active composition.
pub(crate) fn selected_layers(cx: &PanelContext<'_>) -> Vec<PrimPath> {
    let session = common::session(cx.resources);
    if common::active_comp(cx.stage, &session).is_none() {
        return Vec::new();
    }
    let s = session.lock();
    s.selected_layers
        .iter()
        .filter(|l| cx.stage.has_prim(l))
        .cloned()
        .collect()
}

/// Titles of the actions (Keyboard Shortcuts, command palette).
pub(crate) const ACTIONS: &[(&str, &str)] = &[
    (APPLY, "Apply Effect"),
    (LAST_EFFECT, "Last Effect"),
    (LAST_PRESET, "Apply Recently Used Animation Preset"),
    (REMOVE_ALL, "Remove All"),
];

/// Handles the Effect menu's actions.
pub(crate) struct EffectActions;

impl ActionHandler for EffectActions {
    fn actions(&self) -> Vec<String> {
        vec![
            APPLY.into(),
            LAST_EFFECT.into(),
            LAST_PRESET.into(),
            REMOVE_ALL.into(),
            lut::BROWSE.into(),
        ]
    }

    fn workspace(&self) -> Option<&str> {
        Some(crate::menus::WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let layers = selected_layers(cx);
        if !why::can_begin(cx, &common::session(cx.resources), inv) {
            return true;
        }
        match inv.id.as_str() {
            lut::BROWSE => {
                lut::browse(inv, cx);
                true
            }
            APPLY => {
                if let Some(m) = inv.params.get("match_name").and_then(|v| v.as_str()) {
                    apply(cx, &layers, m);
                }
                true
            }
            LAST_EFFECT => {
                let last = common::session(cx.resources).lock().last_effect.clone();
                if let Some(m) = last {
                    apply(cx, &layers, &m);
                }
                true
            }
            LAST_PRESET => {
                let index = inv
                    .params
                    .get("index")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                crate::presets::apply_recent(cx, &layers, index as usize);
                true
            }
            REMOVE_ALL => {
                if !layers.is_empty() {
                    cx.invoke_with("effect.remove_all", json!({"layers": layers}));
                }
                true
            }
            _ => false,
        }
    }
}

/// Whether the selection can take an effect (an active comp with selected
/// layers).
fn has_layers(cx: &bae_ui::menu::MenuContext<'_>) -> bool {
    let session = common::session(cx.resources);
    common::active_comp(cx.stage, &session).is_some() && !session.lock().selected_layers.is_empty()
}

/// Enabled check of Effect ▸ Last Effect.
pub(crate) fn last_effect_enabled(cx: &bae_ui::menu::MenuContext<'_>) -> bool {
    common::session(cx.resources).lock().last_effect.is_some() && has_layers(cx)
}

/// Enabled check of Effect ▸ Remove All: selected layers with effects.
pub(crate) fn remove_all_enabled(cx: &bae_ui::menu::MenuContext<'_>) -> bool {
    has_layers(cx)
        && common::session(cx.resources)
            .lock()
            .selected_layers
            .iter()
            .any(|l| !bae_motion::effect::effects_of(cx.stage, l).is_empty())
}

/// The effect entries of one category submenu of the Effect menu (`path` =
/// `["Effect", <category>]`, `levels` = the submenu's position): every AE
/// effect of the category, sorted by its localized name like AE, greyed
/// unless BAE implements it and layers are selected.
/// How an effect's menu title sorts: as itself in English; in Chinese
/// lowercased with each character as its pinyin, so Chinese names fall among
/// the Latin ones as in AE 26 (场深度 before Cryptomatte, #730).
pub(crate) fn menu_sort_key(title: &str) -> String {
    if bae_ui::i18n::lang() != bae_ui::i18n::Lang::Zh {
        return title.to_owned();
    }
    zh_sort_key(title)
}

/// Effect ▸ Immersive Video in Chinese, top to bottom as AE 26 lists it (read
/// on zh AE 26 for Windows, #731): neither pinyin nor the English order, so it
/// is fixed here. English AE sorts the group alphabetically like every other.
const ZH_IMMERSIVE_VIDEO: [&str; 12] = [
    "VR 球面到平面",
    "VR 分形杂色",
    "VR 锐化",
    "VR 模糊",
    "VR 转换器",
    "VR 降噪",
    "VR 数字故障",
    "VR 色差",
    "VR 平面到球面",
    "VR 发光",
    "VR 旋转球面",
    "VR 颜色渐变",
];

/// [`menu_sort_key`] in Chinese.
fn zh_sort_key(title: &str) -> String {
    if let Some(i) = ZH_IMMERSIVE_VIDEO.iter().position(|n| *n == title) {
        return format!("vr\u{1}{i:02}");
    }
    let mut out = String::with_capacity(title.len() * 2);
    for c in title.chars() {
        match pinyin::PINYIN.binary_search_by_key(&c, |(k, _)| *k) {
            Ok(i) => out.push_str(pinyin::PINYIN[i].1),
            Err(_) => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Where the Effect menu's category submenus are: the menu's path, the
/// positions of its levels, the position of a category submenu.
type EffectMenu = (Vec<&'static str>, Vec<MenuPos>, MenuPos);
static EFFECT_MENU: std::sync::OnceLock<EffectMenu> = std::sync::OnceLock::new();

/// Effect ▸ Manage Effects...
pub(crate) fn open_manager(cx: &PanelContext<'_>) {
    if let Some(manager) = manager::EffectManager::new(cx.resources) {
        let dialogs = crate::dialogs::shared(cx.resources);
        dialogs.lock().open = Some(crate::dialogs::Dialog::EffectManager(Box::new(manager)));
    }
}

/// Records where the Effect menu is (the menu builder does).
pub(crate) fn remember_menu(path: &[&'static str], levels: &[MenuPos], category: MenuPos) {
    let _ = EFFECT_MENU.set((path.to_vec(), levels.to_vec(), category));
}

/// Menu ids of plug-in effects.
const PLUGIN_ITEM: &str = "motion.effect.plugin.";

/// The plug-ins' effects (BAE plug-ins, AE plug-ins) that the Effect menu has beside
/// those of AE's directory.
fn of_plugins(
    defs: &bae_app::Registry<bae_model::EffectDef>,
) -> Vec<std::sync::Arc<bae_model::EffectDef>> {
    let known: std::collections::HashSet<&str> = directory().iter().map(|e| e.match_name).collect();
    defs.snapshot()
        .iter()
        .map(|entry| entry.item().clone())
        .filter(|def| def.plugin.is_some() && !known.contains(def.match_name.as_str()))
        .filter(|def| def.category != bae_model::effect::UNLISTED)
        .collect()
}

/// An effect in the menu that opens on a layer.
struct InMenu {
    title: String,
    match_name: String,
    /// Not greyed: BAE has it.
    there: bool,
}

/// The categories of the Effect menu, sorted by their localized names as in the menu bar.
fn menu_categories(plugins: &[std::sync::Arc<bae_model::EffectDef>]) -> Vec<String> {
    let mut all: Vec<String> = crate::catalog::effect_categories()
        .iter()
        .map(|c| (*c).to_owned())
        .collect();
    let mut known: std::collections::HashSet<&str> = all.iter().map(String::as_str).collect();
    let more: Vec<String> = plugins
        .iter()
        .map(|def| listed_category(&def.category))
        .filter(|c| known.insert(c))
        .map(str::to_owned)
        .collect();
    all.extend(more);
    all.sort_by_cached_key(|c| bae_ui::tr(c).to_owned());
    all
}

/// The effects of a category as in the menu bar: After Effects' own, then the plug-ins'.
fn menu_effects(
    category: &str,
    plugins: &[std::sync::Arc<bae_model::EffectDef>],
    defs: Option<&bae_app::Registry<bae_model::EffectDef>>,
) -> [Vec<InMenu>; 2] {
    let has = |name: &str| defs.is_some_and(|d| d.contains(&registry_id(name)));
    let own = directory().iter().filter(|e| e.category == category);
    let own = own.map(|e| InMenu {
        title: bae_ui::tr(e.name).to_owned(),
        match_name: e.match_name.to_owned(),
        there: has(e.match_name),
    });
    let more = plugins
        .iter()
        .filter(|def| listed_category(&def.category) == category);
    let more = more.map(|def| InMenu {
        title: bae_ui::tr(&def.name).to_owned(),
        match_name: def.match_name.clone(),
        there: true,
    });
    let mut both = [own.collect::<Vec<_>>(), more.collect()];
    for part in &mut both {
        part.sort_by_cached_key(|e| menu_sort_key(&e.title));
    }
    both
}

/// What the Effect menu has below Remove All, in the menu that opens on a layer: a
/// submenu for each category. Choosing an effect puts it on the selected layers.
pub(crate) fn layer_menu(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let defs = registries(cx.resources).map(|r| r.defs);
    let plugins = defs.as_deref().map(of_plugins).unwrap_or_default();
    let may = !bae_ui::read_only::ProjectReadOnly::of(cx.resources);
    for category in menu_categories(&plugins) {
        common::long_submenu(ui, bae_ui::tr(&category), &mut |ui| {
            let [own, more] = menu_effects(&category, &plugins, defs.as_deref());
            let line = !own.is_empty() && !more.is_empty();
            for (i, effect) in own.iter().chain(&more).enumerate() {
                if line && i == own.len() {
                    ui.separator();
                }
                let button = egui::Button::new(effect.title.as_str());
                if ui.add_enabled(may && effect.there, button).clicked() {
                    cx.invoke_with(APPLY, json!({"match_name": effect.match_name}));
                    ui.close();
                }
            }
        });
    }
}

/// [`layer_menu`] as lines of a system menu.
pub(crate) fn native_layer_menu(
    cx: &PanelContext<'_>,
    enabled: bool,
) -> Vec<bae_ui::native_menu::Item> {
    use bae_ui::native_menu::Item;
    let defs = registries(cx.resources).map(|r| r.defs);
    let plugins = defs.as_deref().map(of_plugins).unwrap_or_default();
    let may = enabled && !bae_ui::read_only::ProjectReadOnly::of(cx.resources);
    menu_categories(&plugins)
        .iter()
        .map(|category| {
            let [own, more] = menu_effects(category, &plugins, defs.as_deref());
            let line = !own.is_empty() && !more.is_empty();
            let item = |effect: InMenu| {
                let params = json!({"match_name": effect.match_name});
                let run = bae_ui::action::Invocation::with_params(APPLY, params);
                Item::command(&effect.title, may && effect.there, run)
            };
            let mut items: Vec<Item> = own.into_iter().map(item).collect();
            items.extend(line.then_some(Item::Separator));
            items.extend(more.into_iter().map(item));
            Item::Submenu {
                label: bae_ui::tr(category).to_owned(),
                enabled: enabled && !items.is_empty(),
                items,
            }
        })
        .collect()
}

/// Plug-in effects (BAE plug-ins, AE plug-ins) not in AE's directory, in the
/// Effect menu under their category, as AE lists installed plug-ins.
pub(crate) fn publish_plugin_menu(
    defs: &bae_app::Registry<bae_model::EffectDef>,
    menu: &bae_app::Registry<MenuItemSpec>,
    owner: &bae_app::Owner,
    workspace: &str,
) {
    let Some((path, levels, category)) = EFFECT_MENU.get() else {
        return;
    };
    let items: Vec<(String, MenuItemSpec)> = of_plugins(defs)
        .into_iter()
        .map(|def| {
            let mut at = levels.clone();
            at.push(*category);
            at.push(MenuPos::new(1, 0).collated(menu_sort_key));
            let mut submenu: Vec<&str> = path.clone();
            submenu.push(listed_category(&def.category));
            let match_name = def.match_name.clone();
            let check = match_name.clone();
            let spec = MenuItemSpec::new(&submenu, def.name.clone(), APPLY)
                .workspace(workspace)
                .params(json!({"match_name": match_name}))
                .at(at)
                .enabled_when(move |cx| {
                    registries(cx.resources).is_some_and(|r| r.def(&check).is_some())
                        && has_layers(cx)
                });
            let spec = crate::menus::within_reach(spec).beside_its_namesakes();
            (format!("{PLUGIN_ITEM}{}", registry_id(&match_name)), spec)
        })
        .collect();
    let stale: Vec<std::sync::Arc<str>> = menu
        .snapshot()
        .iter()
        .map(|e| e.id().clone())
        .filter(|id| id.starts_with(PLUGIN_ITEM) && !items.iter().any(|(i, _)| **i == **id))
        .collect();
    menu.batch(|tx| {
        for id in stale {
            tx.unregister(&id);
        }
        for (id, spec) in items {
            let _ = tx.replace(owner.clone(), id, std::sync::Arc::new(spec));
        }
    });
}

pub(crate) fn menu_items(
    path: &[&'static str],
    levels: &[MenuPos],
    category: &str,
    workspace: &str,
) -> Vec<(&'static str, MenuItemSpec)> {
    directory()
        .iter()
        .filter(|e| e.category == category)
        .enumerate()
        .map(|(i, e)| {
            let mut at = levels.to_vec();
            at.push(MenuPos::new(0, i as i32 + 1).collated(menu_sort_key));
            let match_name = e.match_name;
            let spec = MenuItemSpec::new(path, e.name, APPLY)
                .workspace(workspace)
                .params(json!({"match_name": match_name}))
                .at(at)
                .enabled_when(move |cx| {
                    registries(cx.resources).is_some_and(|r| r.def(match_name).is_some())
                        && has_layers(cx)
                })
                .edits_project();
            (e.name, spec)
        })
        .collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod directory_tests {

    use super::*;

    /// A plug-in effect AE does not list joins the Effect menu under its
    /// category, and leaves it when it is unloaded; AE's own effects and
    /// BAE's built-ins do not get a second entry, one out of use gets none.
    /// Two of one name in one category are both there, as in AE.
    #[test]
    fn plugin_effects_join_the_effect_menu_under_their_category() {
        let _ = crate::menus::items();
        let defs = bae_app::Registry::<EffectDef>::default();
        let menu = bae_app::Registry::<MenuItemSpec>::default();
        let owner = bae_app::Owner::plugin("vendor");
        let def = |match_name: &str, category: &str, plugin: bool| EffectDef {
            match_name: match_name.into(),
            name: match_name.trim_end_matches(" for Premiere").into(),
            category: category.into(),
            plugin: plugin.then(|| bae_model::PluginRef {
                id: "vendor".into(),
                version: "1".into(),
            }),
            params: Vec::new(),
            thread_safe: true,
            gpu: false,
        };
        for (m, c, p) in [
            ("Vendor Glow", "Vendor", true),
            ("Vendor Glow for Premiere", "Vendor", true),
            ("Vendor Old", bae_model::effect::UNLISTED, true),
            ("CC Ball Action", "Simulation", true),
            ("Builtin Glow", "Stylize", false),
        ] {
            let id = registry_id(m).into_owned();
            let _ = defs.register(owner.clone(), id, def(m, c, p));
        }
        publish_plugin_menu(&defs, &menu, &owner, "motion");
        let ids: Vec<String> = menu.snapshot().iter().map(|e| e.id().to_string()).collect();
        let id = |name| format!("motion.effect.plugin.{}", registry_id(name));
        let (id, twin) = (id("Vendor Glow"), id("Vendor Glow for Premiere"));
        assert_eq!(ids, [id.clone(), twin]);
        let tree = bae_ui::menu::build_menus_localized(&menu.snapshot(), "motion", &str::to_owned);
        assert!(tree.conflicts.is_empty(), "{:?}", tree.conflicts);
        let spec = menu.get(&id).unwrap();
        assert_eq!(spec.path.last().map(String::as_str), Some("Vendor"));
        assert_eq!(spec.title, "Vendor Glow");
        defs.unregister(&registry_id("Vendor Glow"));
        defs.unregister(&registry_id("Vendor Glow for Premiere"));
        publish_plugin_menu(&defs, &menu, &owner, "motion");
        assert_eq!(menu.snapshot().iter().count(), 0);
    }

    /// #730: Effect ▸ 3D Channel in Chinese sorts as AE 26 (pinyin among the
    /// Latin names).
    #[test]
    fn chinese_effect_menu_sorts_by_pinyin() {
        let mut names = [
            "Cryptomatte",
            "雾 3D",
            "IDentifier",
            "场深度",
            "3D 通道提取",
            "深度遮罩",
            "ID 遮罩",
            "EXtractoR",
        ];
        names.sort_by_key(|n| zh_sort_key(n));
        assert_eq!(
            names,
            [
                "3D 通道提取",
                "场深度",
                "Cryptomatte",
                "EXtractoR",
                "ID 遮罩",
                "IDentifier",
                "深度遮罩",
                "雾 3D",
            ]
        );
    }

    /// #731: Effect ▸ Immersive Video in Chinese keeps AE 26's own order.
    #[test]
    fn chinese_immersive_video_keeps_aes_order() {
        let mut names: Vec<&str> = directory()
            .iter()
            .filter(|e| e.category == "Immersive Video")
            .map(|e| e.name_zh)
            .collect();
        names.sort_by_key(|n| zh_sort_key(n));
        assert_eq!(names, ZH_IMMERSIVE_VIDEO);
    }

    #[test]
    fn gpu_badge_follows_ae_effect_list() {
        assert!(gpu_accelerated("ADBE Gaussian Blur 2", None));
        assert!(!gpu_accelerated("ADBE Gaussian Blur", None));
        assert!(!gpu_accelerated("ADBE Echo", None));
        // Plugin effects: their definition says.
        let mut def = bae_model::EffectDef {
            match_name: "com.example.glow".into(),
            name: "Glow".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        };
        assert!(gpu_accelerated("com.example.glow", Some(&def)));
        def.gpu = false;
        assert!(!gpu_accelerated("com.example.glow", Some(&def)));
    }

    #[test]
    fn directory_matches_ae_menu() {
        let list = directory();
        assert_eq!(list.len(), 299);
        let categories: std::collections::BTreeSet<&str> =
            list.iter().map(|e| e.category).collect();
        let mut want = crate::catalog::effect_categories().to_vec();
        want.sort_unstable();
        assert_eq!(categories.into_iter().collect::<Vec<_>>(), want);
        for m in ["ADBE Gaussian Blur 2", "ADBE Tint", "ADBE Exposure2"] {
            assert!(list.iter().any(|e| e.match_name == m), "{m}");
        }
        assert!(list.iter().all(|e| !e.name_zh.is_empty()));
    }
}

mod zh;
pub(crate) use zh::ZH;

/// Registers this module's Chinese strings and panel (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    // (Before anything asks for a name.)
    bae_ui_panels::effects::set_directory(crate::catalog::ae_effects);
    bae_ui::i18n::register(ZH);
    crate::register_panel(
        app,
        "effects",
        bae_ui::PanelKind::new("Effects & Presets", |spawn| {
            Box::new(browser::EffectsPanel::restore(spawn.state))
        }),
    );
}

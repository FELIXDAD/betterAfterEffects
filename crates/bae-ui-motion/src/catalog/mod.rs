//! What the menu bar and the keymap make of AE's commands ([`bae_catalog`]).

pub use bae_catalog::*;

pub mod mnemonics;

/// Menu titles that read the same in Chinese (AE keeps them in English).
pub const SAME_IN_CHINESE: &[&str] = &[
    // AE's bundled script panels (file names; Windows only).
    "Create Nulls From Paths.jsx",
    "VR Comp Editor.jsx",
    // Their panel tabs: the script names without the extension.
    "Create Nulls From Paths",
    "VR Comp Editor",
    "Adobe Dynamic Link",
    "Maxon Cinema 4D Exporter...",
    "Shift+F10",
    "Shift+F11",
    "Shift+F12",
    "A",
    "B",
    "C",
    "RGB",
    "ProEXR...",
    "RotoBezier",
    "VR",
    "HDTV (Rec. 709)",
    "SDTV NTSC",
    "SDTV PAL",
    "Boris FX Mocha",
    "Cinema 4D",
    "Vanishing Point (.vpe)...",
    "Track in Boris FX Mocha",
    "Paste Mocha Mask",
];

/// Whether running `action` from the top-level menu `menu` changes the open
/// project: such items are greyed while it may only be read
/// ([`bae_ui::MenuItemSpec::edits_project`]). Edit, Composition, Layer,
/// Effect and Animation change it except for what only reads ([`READS`]:
/// copying, selecting, previewing, rendering, revealing, preferences);
/// File and View only for what [`EDITS`] lists (importing, footage, project
/// settings, guides, cameras).
pub fn edits_project(menu: &str, action: &str) -> bool {
    match menu {
        "Edit" | "Composition" | "Layer" | "Effect" | "Animation" => !READS.contains(&action),
        _ => EDITS.contains(&action),
    }
}

/// What only reads the project in the menus that change it.
const READS: &[&str] = &[
    // Edit
    "edit.copy",
    "motion.edit.copy_with_property_links",
    "motion.edit.copy_with_relative_property_links",
    "motion.edit.copy_expression_only",
    "motion.select_all",
    "motion.deselect_all",
    "motion.edit.select_label_group",
    "motion.edit.select_keyframe_label_group",
    "motion.edit.edit_label_colors",
    "motion.edit.purge",
    "motion.edit.edit_original",
    "motion.edit.edit_in_adobe_audition",
    "motion.edit.templates_render_settings",
    "motion.edit.templates_output_module",
    "app.settings",
    "app.keyboard_shortcuts",
    // Composition: previews, renders, exports, flowcharts
    "motion.add_to_render_queue",
    "motion.comp.add_to_adobe_media_encoder_queue",
    "motion.comp.add_output_module",
    "motion.play",
    "motion.comp.cache_frames_when_idle",
    "motion.comp.preview_audio",
    "motion.comp.save_frame_as_file",
    "motion.comp.save_frame_as_photoshop_layers",
    "motion.comp.save_frame_as_proexr",
    "motion.comp.save_current_preview",
    "motion.comp.open_in_essential_graphics",
    "motion.comp.composition_flowchart",
    "motion.comp.composition_mini_flowchart",
    // Layer: opening and revealing
    "motion.layer.open_layer",
    "motion.layer.open_layer_source",
    "motion.file.reveal_in_explorer",
    "motion.layer.reveal_layer_source_in_project",
    "motion.layer.reveal_layer_in_project_flowchart",
    "motion.layer.reveal_composition_in_project",
    "motion.layer.reveal_expression_errors",
    "motion.view.reset_3d_view",
    // Effect ▸ Effect Controls
    "window.panel",
    // Animation: presets are files of their own; revealing
    "motion.anim.browse_presets",
    "motion.anim.save_animation_preset",
    "motion.reveal",
];

/// What changes the project in File and View.
const EDITS: &[&str] = &[
    "motion.file.new_folder",
    "motion.file.adobe_photoshop_file",
    "motion.file.maxon_cinema_4d_file",
    "motion.file.import_file",
    "motion.file.import_multiple_files",
    "motion.file.from_libraries",
    "motion.file.import_adobe_premiere_project",
    "motion.file.vanishing_point_vpe",
    "motion.file.import_placeholder",
    "motion.file.import_solid",
    "motion.file.import_recent_footage",
    "motion.file.import_premiere_sequence",
    "motion.file.add_footage_to_comp",
    "motion.file.new_comp_from_selection",
    "motion.file.consolidate_all_footage",
    "motion.file.remove_unused_footage",
    "motion.file.reduce_project",
    "motion.file.create_proxy_still",
    "motion.file.create_proxy_movie",
    "motion.file.set_proxy_file",
    "motion.file.set_proxy_none",
    "motion.file.interpret_footage_main",
    "motion.file.interpret_footage_proxy",
    "motion.file.apply_interpretation",
    "motion.file.replace_footage_file",
    "motion.file.replace_footage_with_layered_comp",
    "motion.file.replace_footage_placeholder",
    "motion.file.replace_footage_solid",
    "motion.file.project_settings",
    "motion.view.create_camera_from_3d_view",
    "motion.view.clear_guides",
    "motion.view.import_guides",
    "motion.layer.camera_settings",
];

#[cfg(test)]
mod tests;

/// Action ids some catalog entry runs already (status done or partial). Their
/// other variants (`motion.reveal {"what":"modified"}` next to the working
/// `{"what":"animated"}`) are not live just because the action has a handler:
/// they wait for the catalog. Panel items are told apart by their panel instead
/// (`bae_ui::menu::handler_key`).
pub fn working_actions() -> &'static std::collections::HashSet<&'static str> {
    static SET: std::sync::OnceLock<std::collections::HashSet<&'static str>> =
        std::sync::OnceLock::new();
    SET.get_or_init(|| {
        let mut set = std::collections::HashSet::new();
        for k in keys() {
            if k.status.works() {
                set.insert(k.action);
            }
        }
        let mut path = Vec::new();
        let tops = menus().iter().copied().chain([("BAE", mac_app_menu())]);
        for (top, nodes) in tops {
            path.push(top);
            walk(nodes, &mut path, &mut |_, it| {
                if it.status.works() {
                    set.insert(it.action);
                }
            });
            path.pop();
        }
        set.remove(bae_ui::action::ids::OPEN_PANEL);
        set
    })
}

/// Whether a catalog entry whose command is not done yet can light up because a
/// module handles it (`handled`: `bae_ui::menu::handled_actions`): its action is
/// new, not a further variant of a working one ([`working_actions`]).
pub fn live_by_handler(
    action: &str,
    params: &str,
    handled: &std::collections::HashSet<String>,
) -> bool {
    if working_actions().contains(action) {
        return false;
    }
    let params: serde_json::Value = if params.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(params).unwrap_or_default()
    };
    handled.contains(&bae_ui::menu::handler_key(action, &params))
}

/// Panel actions (`viewer.*`, `timeline.*`) only run in their own panel: AE
/// also lists them in other contexts (zoom in the Effect Controls, Layer and
/// Footage panels, `=` application-wide), but there the key would only be
/// swallowed. Their bindings stay in the panel they act on.
pub fn in_own_panel(k: &Key) -> bool {
    let own = match k.action.split('.').next() {
        Some("viewer") => "composition",
        Some("timeline") => "timeline",
        _ => return true,
    };
    k.scope() == Some(own)
}

/// AE's default shortcuts as keymap bindings for the platform BAE runs on: one
/// binding per chord of every command `live` accepts, scoped to the panel kind of
/// AE's context. Commands text fields handle ([`NATIVE`]), commands another
/// module binds ([`BOUND_ELSEWHERE`]), commands AE shadows ([`SHADOWED`]) and
/// chords BAE cannot tell apart yet (numpad keys) are left out.
pub fn ae_bindings(keys: &[Key], live: &dyn Fn(&Key) -> bool) -> Vec<bae_ui::Binding> {
    let mac = cfg!(target_os = "macos");
    let mut out: Vec<bae_ui::Binding> = Vec::new();
    for k in keys {
        if k.flags & (NATIVE | BOUND_ELSEWHERE | SHADOWED) != 0 || !live(k) || !in_own_panel(k) {
            continue;
        }
        let params: serde_json::Value = if k.params.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(k.params).expect("catalog params are JSON")
        };
        for chord in k.chords(mac) {
            if bae_ui::Chord::parse(&chord).is_err() {
                continue;
            }
            let mut b = bae_ui::Binding::new(&chord, k.action).params(params.clone());
            if let Some(scope) = k.scope() {
                b = b.when(scope);
            }
            if !out.iter().any(|o| {
                o.chord == b.chord
                    && o.when == b.when
                    && o.action == b.action
                    && o.params == b.params
            }) {
                out.push(b);
            }
        }
    }
    out
}

/// AE's Windows mnemonic of the item with AE command id `ae` (Alt+letter).
pub fn item_mnemonic(ae: u32) -> Option<char> {
    let i = mnemonics::ITEMS
        .binary_search_by_key(&ae, |(id, _)| *id)
        .ok()?;
    Some(mnemonics::ITEMS[i].1)
}

/// AE's Windows mnemonic of the menu or submenu titled `en` (looked up by its
/// Chinese title, whatever the UI language).
pub fn menu_mnemonic(en: &str) -> Option<char> {
    let zh = bae_ui::i18n::translation(en)
        .or_else(|| menu_zh().iter().find(|(e, _)| *e == en).map(|(_, z)| *z))
        .unwrap_or(en);
    let zh = zh.trim_end_matches("...").trim_end_matches('…');
    mnemonics::MENUS
        .iter()
        .find(|(t, _)| *t == zh)
        .map(|(_, c)| *c)
}

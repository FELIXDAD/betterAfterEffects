//! Preferences (macOS: Settings): opening, OK / Cancel, and the settings that
//! change behavior (Levels of Undo, label colors, appearance).

use bae_prefs::keys;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::*;

fn open_general(h: &mut Ui) {
    key(h, Modifiers::COMMAND | Modifiers::ALT, Key::Semicolon);
    settle(h);
    assert!(
        h.state().workspace.modal_open(h.state().app.resources()),
        "Cmd+Alt+; opened nothing"
    );
}

#[test]
fn shortcut_opens_startup_repair_ok_applies_levels_of_undo() {
    let mut h = gui();
    open_general(&mut h);
    assert_eq!(
        h.state_mut().workspace.settings_dialog().page(),
        "startup_repair"
    );
    // Shortcuts wait while the dialog is open (N would otherwise do nothing
    // harmful, but Cmd+N would create a comp).
    let (m, k) = cmd(Key::N);
    key(&mut h, m, k);
    assert!(
        h.state().active_comp().is_none(),
        "Cmd+N ran behind the dialog"
    );
    h.state_mut()
        .workspace
        .settings_dialog()
        .set(keys::LEVELS_OF_UNDO, 2);
    h.get_by_label("OK").click();
    settle(&mut h);
    assert!(!h.state().workspace.modal_open(h.state().app.resources()));
    assert_eq!(h.state().prefs.current().levels_of_undo(), 2);
    assert_eq!(h.state().doc.stage().undo_limit(), 2);
    // Three steps, two levels: only two undo.
    comp_with(&mut h, &["motion.layer.new.null", "motion.layer.new.null"]);
    let author = h.state().doc.author().clone();
    let mut undos = 0;
    while h.state().doc.stage().can_undo(&author) {
        h.state_mut().dispatch(Invocation::new(ids::UNDO));
        undos += 1;
    }
    assert_eq!(undos, 2);
}

/// Startup & Repair ends with BAE's File Association group: opening
/// Preferences asks the shell for the default app of After Effects projects,
/// the buttons wait greyed for the answer, then show it (#866).
#[test]
fn file_association_waits_for_the_default_app() {
    use crate::file_association::{AepDefault, SET_BAE};
    let mut h = gui();
    assert!(!h.state_mut().workspace.take_aep_query());
    open_general(&mut h);
    assert!(
        h.state_mut().workspace.take_aep_query(),
        "the shell reads it"
    );
    assert!(!h.state_mut().workspace.take_aep_query(), "once");
    h.get_by_label("File Association");
    let greyed = |h: &Ui, label: &str| h.get_by_label(label).accesskit_node().is_disabled();
    assert!(greyed(&h, "Set to BAE") && greyed(&h, "Restore to After Effects"));
    h.state_mut().workspace.set_aep_default(&AepDefault {
        app: "Adobe After Effects 2026".into(),
        is_ae: true,
        ae_installed: true,
        can_set_bae: true,
        ..Default::default()
    });
    settle(&mut h);
    h.get_by_label("Adobe After Effects 2026");
    assert!(!greyed(&h, "Set to BAE") && greyed(&h, "Restore to After Effects"));
    h.get_by_label("Set to BAE").click();
    settle(&mut h);
    assert_eq!(h.state_mut().workspace.take_settings_requests(), [SET_BAE]);
}

/// Plug-in & Script Folders: the shell is asked for the folders when the page is shown; Remove
/// and Open Folder are for the row chosen, and only a folder of the user's can be removed.
#[test]
fn folders_are_listed_and_buttons_are_for_the_row_chosen() {
    use crate::folders::{ADD, Folder, LIST, OPEN, REMOVE};
    use bae_aex::Whose;
    let mut h = gui();
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::settings::ACTION,
        serde_json::json!({"page": "folders"}),
    ));
    settle(&mut h);
    let requests = |h: &mut Ui| h.state_mut().workspace.take_settings_requests();
    assert_eq!(requests(&mut h), [LIST], "once, when the page is shown");
    let folder = |path: &str, whose, found| Folder {
        path: path.into(),
        scripts: false,
        found,
        whose,
    };
    let folders = [
        folder("/own", Whose::Bae, None),
        folder("/ae", Whose::AfterEffects, Some(12)),
        folder("/mine", Whose::Added, Some(3)),
    ];
    h.state_mut().workspace.set_folders(&folders, &[]);
    settle(&mut h);
    // (There is nothing below the folders while every plug-in is used.)
    assert!(h.query_by_label(crate::folders::UNUSED).is_none());
    let unused = |why: &str| bae_aex::catalog::Unused {
        path: "/ae/Glow.aex".into(),
        why: format!("{}{why}", bae_aex::catalog::NOT_HERE),
    };
    let unused = [unused("beside.dll"), unused("once is enough")];
    h.state_mut().workspace.set_folders(&folders, &unused);
    settle(&mut h);
    h.get_by_label(crate::folders::UNUSED);
    h.get_by_label("Glow.aex");
    h.get_by_label_contains("needs are missing: beside.dll");
    assert!(h.query_by_label_contains("once is enough").is_none());
    let greyed = |h: &Ui, label: &str| h.get_by_label(label).accesskit_node().is_disabled();
    assert!(greyed(&h, "Remove") && greyed(&h, "Open Folder"));
    h.get_by_label_contains("/ae, ").click();
    settle(&mut h);
    assert!(greyed(&h, "Remove") && !greyed(&h, "Open Folder"));
    h.get_by_label("Open Folder").click();
    settle(&mut h);
    h.get_by_label_contains("/mine, ").click();
    settle(&mut h);
    h.get_by_label("Remove").click();
    settle(&mut h);
    h.get_by_label("Add Folder...").click();
    settle(&mut h);
    assert_eq!(requests(&mut h), [OPEN, REMOVE, ADD]);
    let chosen = h.state().workspace.chosen_folder();
    assert_eq!(chosen.as_deref(), Some(std::path::Path::new("/mine")));
    // What the shell changes is kept with OK.
    (h.state_mut().workspace).set_setting(keys::ADDED_FOLDERS, "/mine\n/new".to_owned());
    h.get_by_label("OK").click();
    settle(&mut h);
    let kept = crate::folders::added(&h.state().prefs.current());
    assert_eq!(kept, ["/mine", "/new"].map(std::path::PathBuf::from));
}

/// Scripts in a folder the user added come into the menus when they are read, and nothing waits
/// for that: the folder may be on a server that is away.
#[test]
fn the_start_does_not_wait_for_folders_that_were_added() {
    let h = gui();
    let has = |title: &str| h.state().menu_items().iter().any(|i| i.title == title);
    let menus = h
        .state()
        .app
        .resource::<bae_ui_motion::scripts::ScriptMenus>();
    let menus = menus.unwrap().clone();
    let folder = tempfile::tempdir().unwrap();
    let read = |name: &str| {
        std::fs::write(folder.path().join(name), "1").unwrap();
        vec![(bae_aex::Whose::Added, folder.path().to_owned())]
    };
    let first = read("there already.jsx");
    assert_eq!(menus.search(move || first), 1);
    let (answer, answered) = std::sync::mpsc::channel();
    // (It would hang here if it waited.)
    let reading = crate::folders::search_later(menus, move || answered.recv().unwrap()).unwrap();
    assert!(has("there already.jsx") && !has("late.jsx"));
    answer.send(read("late.jsx")).unwrap();
    reading.join().unwrap();
    assert!(has("there already.jsx") && has("late.jsx"));
}

#[test]
fn cancel_keeps_the_stored_values() {
    let mut h = gui();
    let generation = h.state().prefs.generation();
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::settings::ACTION,
        serde_json::json!({"page": "project"}),
    ));
    settle(&mut h);
    assert_eq!(h.state_mut().workspace.settings_dialog().page(), "project");
    h.get_by_label("Save Every:").click();
    settle(&mut h);
    h.get_by_label("Cancel").click();
    settle(&mut h);
    assert!(!h.state().workspace.modal_open(h.state().app.resources()));
    assert_eq!(h.state().prefs.generation(), generation);
    assert_eq!(h.state().prefs.current().auto_save_minutes(), Some(5));
}

/// Label colors and the color theme reach the theme (process-wide state: runs in
/// a child process).
#[test]
fn label_colors_and_color_theme_apply() {
    if !in_child(
        "acceptance::settings::label_colors_and_color_theme_apply",
        &[],
    ) {
        return;
    }
    let mut h = gui();
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::settings::ACTION,
        serde_json::json!({"page": "labels"}),
    ));
    settle(&mut h);
    let dialog = h.state_mut().workspace.settings_dialog();
    dialog.set("labels.label_color_1", "#00ff00");
    dialog.set("labels.label_name_1", "Hot");
    dialog.set(keys::COLOR_THEME, "light");
    h.get_by_label("OK").click();
    settle(&mut h);
    assert_eq!(
        bae_ui::theme::label_color(1),
        egui::Color32::from_rgb(0, 255, 0)
    );
    assert_eq!(bae_ui::theme::label_name(1), "Hot");
    assert_eq!(
        bae_ui::theme::appearance(),
        bae_ui::theme::Appearance::Light
    );
}

/// Issue #206: in Chinese, Preferences ▸ Project shows the new project solids
/// folder as "纯色", the name the folder gets when a solid is made.
#[test]
fn solids_folder_default_matches_the_folder_bae_makes_in_chinese() {
    if !in_child(
        "acceptance::settings::solids_folder_default_matches_the_folder_bae_makes_in_chinese",
        &[("BAE_LANG", "zh")],
    ) {
        return;
    }
    crate::i18n::init_from_env();
    let mut h = gui();
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::settings::ACTION,
        serde_json::json!({"page": "project"}),
    ));
    settle(&mut h);
    assert!(
        find_text(&h, "新建项目纯色文件夹").is_some(),
        "Project page"
    );
    assert!(
        find_text(&h, "纯色").is_some(),
        "the default shows in Chinese"
    );
    assert!(find_text(&h, "Solids").is_none(), "English default shown");
    // Cancel: the stored value stays the default.
    h.get_by_label("取消").click();
    settle(&mut h);
    // A solid makes the solids folder with the same name.
    new_comp(&mut h);
    new_solid(&mut h);
    let stage = h.state().stage();
    let solids = bae_model::PrimPath::new(bae_motion::query::SOLIDS_FOLDER).unwrap();
    assert_eq!(bae_motion::query::display_name_of(stage, &solids), "纯色");
}

/// Appearance > Language switches the UI at once, no restart: the panels and
/// menus show the chosen language while the window is still open, OK keeps it,
/// Cancel goes back.
#[test]
fn language_switches_without_restart() {
    if !in_child(
        "acceptance::settings::language_switches_without_restart",
        &[("BAE_LANG", "en")],
    ) {
        return;
    }
    crate::i18n::init_from_env();
    let mut h = gui();
    let open = |h: &mut Ui| {
        h.state_mut().dispatch(Invocation::with_params(
            bae_ui::settings::ACTION,
            serde_json::json!({"page": "appearance"}),
        ));
        settle(h);
    };
    open(&mut h);
    assert!(
        find_text(&h, "Language / 语言").is_some(),
        "first on Appearance"
    );
    h.state_mut()
        .workspace
        .settings_dialog()
        .set(keys::LANGUAGE, "zh-CN");
    settle(&mut h);
    assert_eq!(bae_ui::i18n::lang(), bae_ui::Lang::Zh);
    let texts = painted_texts(&h);
    for zh in ["项目", "效果控件", "语言 / Language"] {
        assert!(texts.iter().any(|t| t.contains(zh)), "{zh} not shown");
    }
    // The menu bar is built from these titles.
    let menus = h.state().workspace.contributed_menus(&h.state().app);
    assert!(
        menus.menus.iter().any(|(t, _)| bae_ui::tr(t) == "文件"),
        "File menu not in Chinese"
    );
    h.get_by_label("确定").click();
    settle(&mut h);
    assert_eq!(h.state().prefs.current().str(keys::LANGUAGE), "zh-CN");
    assert_eq!(bae_ui::i18n::lang(), bae_ui::Lang::Zh);
    // English, then Cancel: back to Chinese.
    open(&mut h);
    h.state_mut()
        .workspace
        .settings_dialog()
        .set(keys::LANGUAGE, "en");
    settle(&mut h);
    assert!(find_text(&h, "Project").is_some(), "English while choosing");
    h.get_by_label("Cancel").click();
    settle(&mut h);
    assert_eq!(bae_ui::i18n::lang(), bae_ui::Lang::Zh);
}

#[test]
fn transparency_settings_change_the_checkerboard_cells() {
    let mut h = gui();
    new_comp(&mut h);
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::settings::ACTION,
        serde_json::json!({"page":"grids_guides"}),
    ));
    settle(&mut h);
    let dialog = h.state_mut().workspace.settings_dialog();
    dialog.set("grids_guides.transparency_grid_size", "large");
    dialog.set(keys::TRANSPARENCY_PRESET, "blue");
    let second = dialog.draft().color(keys::TRANSPARENCY_SECOND);
    dialog.set(keys::TRANSPARENCY_FIRST, "#125698");
    assert_eq!(dialog.draft().str(keys::TRANSPARENCY_PRESET), "custom");
    assert_eq!(dialog.draft().color(keys::TRANSPARENCY_SECOND), second);
    h.get_by_label("OK").click();
    settle(&mut h);
    h.get_by_label("Toggle Transparency Grid").click();
    settle(&mut h);
    // One rectangle tiled with a 2×2 texture of the two colours; large
    // cells are 16 px, so it repeats every 32 px.
    let (colors, texture) = h
        .ctx
        .data(|d| {
            d.get_temp::<([egui::Color32; 2], egui::TextureHandle)>(egui::Id::new(
                "bae.checkerboard",
            ))
        })
        .expect("checkerboard texture");
    assert_eq!(
        colors,
        [
            egui::Color32::from_rgb(0x12, 0x56, 0x98),
            egui::Color32::from_rgb(second[0], second[1], second[2])
        ]
    );
    let tiled = h.output().shapes.iter().any(|shape| {
        let egui::Shape::Mesh(mesh) = &shape.shape else {
            return false;
        };
        let span = |f: &dyn Fn(&egui::epaint::Vertex) -> f32| {
            let (lo, hi) = mesh
                .vertices
                .iter()
                .map(f)
                .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
            hi - lo
        };
        mesh.texture_id == texture.id()
            && (span(&|v| v.uv.x) * 32.0 - span(&|v| v.pos.x)).abs() < 0.5
    });
    assert!(tiled);
}

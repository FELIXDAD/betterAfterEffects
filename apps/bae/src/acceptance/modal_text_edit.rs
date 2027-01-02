//! #1159: on macOS the native Edit menu takes Cut, Copy, Paste, Select All,
//! Undo and Redo (their keys too) before the window. They reach a focused
//! text field also in a modal dialog: a hub's token pasted into the hub
//! dialog, a name into Save Version…. Without a focused text field they
//! and every other command wait for the dialog; Quit as before.
//! Also check the selection on entry and replacement via IME.

use bae_ui::action::ids;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::*;

/// The contributed Edit menu item that runs `invocation`.
fn item_for(h: &Ui, invocation: &str) -> String {
    h.state()
        .menu_items()
        .into_iter()
        .find(|i| i.invocation.id == invocation)
        .map(|i| i.id)
        .unwrap_or_else(|| panic!("no menu item for {invocation}"))
}

/// The text of the field labelled `label`.
fn field(h: &Ui, label: &str) -> String {
    h.query_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| n.accesskit_node().label().is_some_and(|l| l == label))
        .and_then(|n| n.accesskit_node().value().map(|v| v.to_string()))
        .unwrap_or_default()
}

fn edit(h: &mut Ui, invocation: &str, clipboard: &str) -> bool {
    let item = item_for(h, invocation);
    let ran = native_menu(h, &item, clipboard);
    settle(h);
    ran
}

/// About two seconds of frames: egui's text undo keeps a step once the
/// text has stood still for a moment.
fn pause(h: &mut Ui) {
    for _ in 0..120 {
        frame(h);
    }
}

fn hub_dialog(h: &mut Ui) {
    assert!({
        // Not in the menus any more (a project folder is edited together
        // by whoever opens it); the dialog stays for later.
        h.state_mut().dispatch(bae_ui::Invocation::new(
            bae_ui_collab::ids::SHARE_HUB_DIALOG,
        ));
        true
    });
    settle(h);
    let modal = h.state().workspace.modal_open(h.state().app.resources());
    assert!(modal, "the hub dialog is not modal");
}

#[test]
fn edit_menu_text_commands_reach_a_field_in_a_modal_dialog() {
    let mut h = gui();
    hub_dialog(&mut h);
    assert!(
        h.ctx.text_edit_focused(),
        "the address field has the keyboard"
    );

    assert!(
        edit(&mut h, "edit.paste", "192.168.1.20:7341"),
        "Paste held"
    );
    assert_eq!(field(&h, "Address:"), "192.168.1.20:7341");
    pause(&mut h);
    assert!(edit(&mut h, "motion.select_all", ""));
    assert!(edit(&mut h, "edit.cut", ""));
    assert_eq!(field(&h, "Address:"), "", "Select All and Cut");
    pause(&mut h);
    assert!(edit(&mut h, ids::UNDO, ""));
    assert_eq!(field(&h, "Address:"), "192.168.1.20:7341", "Undo");
    assert!(edit(&mut h, ids::REDO, ""));
    assert_eq!(field(&h, "Address:"), "", "Redo");
    assert!(edit(&mut h, "edit.paste", "10.0.0.5:7341"));
    assert!(edit(&mut h, "edit.copy", ""));

    // Any other command still waits for the dialog; Quit does not.
    assert!(!native_menu(&mut h, "shell.file.save_version", ""));
    assert!(
        find_text(&h, "Share Project to Hub").is_some(),
        "the dialog closed"
    );
    assert!(find_text(&h, "Save Version").is_none());
    let g = h.state_mut();
    assert!(crate::shell::menu::native_menu_runs(
        ids::QUIT,
        true,
        || {
            g.workspace
                .accepts_native_menu(g.app.resources(), &Invocation::new(ids::QUIT))
        }
    ));
}

#[test]
fn without_a_focused_field_the_edit_menu_waits_for_the_dialog() {
    let mut h = gui();
    // A comp with a layer: Select All is enabled, so only the dialog holds it.
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let select_all = item_for(&h, "motion.select_all");
    h.state().session().lock().selected_layers.clear();
    settle(&mut h);
    assert!(h.state().menu_item(&select_all).enabled);
    hub_dialog(&mut h);
    // A click on the dialog's title: no text field has the keyboard.
    let title = find_text(&h, "Share Project to Hub").expect("the dialog's title");
    click_at(&mut h, title.center());
    settle(&mut h);
    assert!(!h.ctx.text_edit_focused());
    for command in ["edit.paste", "edit.cut", "edit.copy", "motion.select_all"] {
        assert!(!edit(&mut h, command, "pasted"), "{command} ran");
    }
    assert_eq!(field(&h, "Address:"), "");
    assert!(h.state().selected_layers().is_empty(), "Select All ran");
    assert!(!native_menu(&mut h, "shell.file.save_version", ""));
    assert!(find_text(&h, "Share Project to Hub").is_some());
}

#[test]
fn entering_composition_values_replaces_the_whole_field() {
    fn selection(h: &Ui) -> std::ops::Range<usize> {
        let id = h.ctx.memory(|m| m.focused()).expect("focused field");
        let state = egui::TextEdit::load_state(&h.ctx, id).unwrap();
        let [a, b] = state.cursor.char_range().unwrap().sorted_cursors();
        usize::from(a.index)..usize::from(b.index)
    }
    let mut h = gui();
    key(&mut h, Modifiers::COMMAND, Key::N);
    for (label, length) in [("Frame Rate", 2), ("Start Timecode", 10), ("Duration", 10)] {
        let at = dialog_control(&h, label).center();
        super::pause(&mut h);
        click_at(&mut h, at);
        assert_eq!(selection(&h), 0..length, "{label}");
        super::pause(&mut h);
        click_at(&mut h, at);
        assert!(selection(&h).is_empty(), "{label}");
    }
    let name = dialog_control(&h, "Composition Name").center();
    super::pause(&mut h);
    click_at(&mut h, name);
    ime_compose(&mut h, &["x", "xin"], "新");
    let fps = dialog_control(&h, "Frame Rate").center();
    super::pause(&mut h);
    click_at(&mut h, fps);
    type_text(&mut h, "24");
    key(&mut h, Modifiers::NONE, Key::Tab);
    let ok = dialog_control(&h, "OK");
    click_at(&mut h, ok.center());
    let comp = h.state().active_comp().unwrap();
    let info = bae_motion::query::comp_info(h.state().stage(), &comp).unwrap();
    assert_eq!(info.name, "新");
    assert_eq!(info.frame_rate.as_f64(), 24.);
}

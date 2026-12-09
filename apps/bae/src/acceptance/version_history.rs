//! File ▸ Save Version… and Window ▸ Version History through the UI: the
//! dialog names the version, the panel lists it with its author and time,
//! shows what changed since it by layer, View shows it read-only and
//! Restore (after its question) puts the project back in one undo step.
//! File ▸ Branches: a new branch, the merge dialog's preview, the merge and
//! its undo.

use egui::{Key, Modifiers};

use super::*;

fn named(h: &Ui) -> Vec<bae_sync::Checkpoint> {
    h.state()
        .doc
        .versions()
        .lock()
        .history
        .named_checkpoints(&bae_sync::Line::Main)
}

#[test]
fn save_version_view_and_restore_through_the_ui() {
    let mut h = gui();
    new_comp(&mut h);
    assert!(h.state_mut().menu("shell.file.save_version"));
    settle(&mut h);
    assert!(
        find_text(&h, "Save Version").is_some(),
        "no Save Version dialog"
    );
    // The default name is selected: typing replaces it.
    type_text(&mut h, "Before notes");
    // Enter ends the typing, the next one is OK.
    key(&mut h, Modifiers::NONE, Key::Enter);
    key(&mut h, Modifiers::NONE, Key::Enter);
    let versions = named(&h);
    assert_eq!(versions.len(), 1, "no version saved");
    assert_eq!(versions[0].name, "Before notes");
    assert_eq!(&versions[0].author, h.state().doc.author());

    new_solid(&mut h);
    let solid = h.state().layer_names()[0].clone();
    assert!(h.state_mut().menu("shell.window.version_history"));
    settle(&mut h);
    to_front(&mut h, "version_history");
    let row = find_text(&h, "Before notes").expect("the version in the panel");
    assert!(find_text(&h, "Current Version").is_some());
    let author =
        bae_ui::history::author_label(Some(h.state().doc.author()), h.state().doc.author()).0;
    assert!(find_text(&h, &author).is_some(), "no author column");
    click_at(&mut h, row.center());
    settle(&mut h);
    assert!(
        find_text(&h, "Changes since this version:").is_some(),
        "no changes listed"
    );
    assert!(
        find_text(&h, &solid).is_some(),
        "the new solid's layer is not listed"
    );

    // View: the version, read-only; a double-click on Current Version returns.
    double_click_at(&mut h, row.center());
    settle(&mut h);
    assert!(h.state().doc.title().contains("Before notes"));
    assert!(h.state().layer_names().is_empty());
    let current = find_text(&h, "Current Version").expect("current version row");
    double_click_at(&mut h, current.center());
    settle(&mut h);
    assert_eq!(h.state().layer_names(), std::slice::from_ref(&solid));

    // Restore asks first; one undo brings the solid back.
    let row = find_text(&h, "Before notes").expect("the version in the panel");
    click_at(&mut h, row.center());
    settle(&mut h);
    let restore = find_text(&h, "Restore...").expect("Restore button");
    click_at(&mut h, restore.center());
    settle(&mut h);
    assert_eq!(
        h.state().layer_names(),
        std::slice::from_ref(&solid),
        "restored without asking"
    );
    key(&mut h, Modifiers::NONE, Key::Enter);
    settle(&mut h);
    assert!(h.state().layer_names().is_empty());
    assert_eq!(
        h.state().doc.undo_state().0.as_deref(),
        Some("Restore “Before notes”")
    );
    let (m, k) = cmd(Key::Z);
    key(&mut h, m, k);
    assert_eq!(h.state().layer_names(), [solid]);
}

/// After a reconnect the window says what merged (here: another person's
/// change of the comp's name) and OK (Enter) closes it.
#[test]
fn the_offline_merge_summary_shows_and_closes() {
    let mut h = gui();
    new_comp(&mut h);
    let comp = h.state().active_comp().expect("a comp");
    let summary = bae_sync::MergeSummary {
        merged: vec![bae_sync::PrimDiff {
            sublayer: bae_model::SublayerId::new("root").unwrap(),
            path: comp,
            change: bae_sync::PrimChange::Modified,
            attrs: vec!["name".into()],
            fields: Vec::new(),
            authors: vec![bae_model::AuthorId::new("user:bob").unwrap()],
            last_changed: 0,
        }],
        ..Default::default()
    };
    bae_ui_collab::show_merge_summary(h.state().app.resources(), summary);
    settle(&mut h);
    assert!(find_text(&h, "Changes While You Were Offline").is_some());
    assert!(find_text(&h, "Changes by others").is_some());
    assert!(
        find_texts(&h, |t| t.contains("bob")).len() == 1,
        "who changed it"
    );
    key(&mut h, Modifiers::NONE, Key::Enter);
    settle(&mut h);
    assert!(find_text(&h, "Changes While You Were Offline").is_none());
}

fn rename(h: &mut Ui, path: &bae_model::PrimPath, name: &str) {
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set",
        serde_json::json!({"path": path.as_str(), "attr": "name",
            "value": {"type": "string", "value": name}}),
    ));
    settle(h);
}

fn name_of(h: &Ui, path: &bae_model::PrimPath) -> String {
    bae_motion::query::display_name_of(h.state().doc.stage(), path)
}

/// New Branch… names a branch the project switches to; Merge… previews
/// merging it into the main line (the comp's name, which both changed,
/// keeps the branch's), Enter merges, and Edit ▸ Undo takes it back.
#[test]
fn a_branch_is_made_merged_and_undone_through_the_ui() {
    let mut h = gui();
    new_comp(&mut h);
    let comp = h.state().active_comp().expect("a comp");
    let original = name_of(&h, &comp);
    assert!(h.state_mut().menu("shell.file.branches.new"));
    settle(&mut h);
    assert!(
        find_text(&h, "New Branch").is_some(),
        "no New Branch dialog"
    );
    type_text(&mut h, "Client A");
    key(&mut h, Modifiers::NONE, Key::Enter);
    key(&mut h, Modifiers::NONE, Key::Enter);
    let line = h.state().doc.line();
    assert_ne!(line, bae_sync::Line::Main, "not on the branch");
    assert!(h.state().doc.title().contains("Client A"));
    rename(&mut h, &comp, "Branch cut");

    h.state_mut().dispatch(Invocation::with_params(
        bae_ui_collab::ids::SWITCH,
        serde_json::json!({ "line": "" }),
    ));
    settle(&mut h);
    assert_eq!(
        name_of(&h, &comp),
        original,
        "the branch's edit on the main line"
    );
    rename(&mut h, &comp, "Main cut");

    assert!(h.state_mut().menu("shell.file.branches.merge"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while find_texts(&h, |t| t.contains("where both changed")).is_empty() {
        assert!(std::time::Instant::now() < deadline, "no merge preview");
        std::thread::sleep(std::time::Duration::from_millis(20));
        frame(&mut h);
    }
    assert!(
        !find_texts(&h, |t| t.contains("“Client A”’s value is used")).is_empty(),
        "the conflict is not listed"
    );
    key(&mut h, Modifiers::NONE, Key::Enter);
    settle(&mut h);
    assert_eq!(h.state().doc.line(), bae_sync::Line::Main);
    assert_eq!(name_of(&h, &comp), "Branch cut");
    assert_eq!(
        h.state().doc.undo_state().0.as_deref(),
        Some("Merge “Client A”")
    );
    let (m, k) = cmd(Key::Z);
    key(&mut h, m, k);
    assert_eq!(name_of(&h, &comp), "Main cut");
}

/// File ▸ Collaborate ▸ Share Project to Hub… asks for the hub's address,
/// the project and a token; Escape closes it.
#[test]
fn the_hub_dialog_asks_for_address_project_and_token() {
    let mut h = gui();
    assert!(h.state_mut().menu("shell.file.collaborate.share_hub"));
    settle(&mut h);
    for label in ["Share Project to Hub", "Address:", "Project:", "Token:"] {
        assert!(find_text(&h, label).is_some(), "no {label}");
    }
    key(&mut h, Modifiers::NONE, Key::Escape);
    settle(&mut h);
    assert!(find_text(&h, "Share Project to Hub").is_none());
}

/// In the merge dialog one conflict can keep the other side: the preview
/// is worked out again, and the merge keeps the main line's name there.
#[test]
fn one_conflict_keeps_the_other_side_in_the_merge_dialog() {
    let mut h = gui();
    new_comp(&mut h);
    let comp = h.state().active_comp().expect("a comp");
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui_collab::ids::CREATE_BRANCH,
        serde_json::json!({ "name": "Client A", "note": "" }),
    ));
    settle(&mut h);
    rename(&mut h, &comp, "Branch cut");
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui_collab::ids::SWITCH,
        serde_json::json!({ "line": "" }),
    ));
    settle(&mut h);
    rename(&mut h, &comp, "Main cut");
    assert!(h.state_mut().menu("shell.file.branches.merge"));
    let wait = |h: &mut Ui, text: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while find_texts(h, |t| t.contains(text)).is_empty() {
            assert!(std::time::Instant::now() < deadline, "no {text}");
            std::thread::sleep(std::time::Duration::from_millis(20));
            frame(h);
        }
    };
    wait(&mut h, "“Client A”’s value is used");
    // The conflict's own choice: the last "Main Line" in the dialog.
    let main = find_texts(&h, |t| t == "Main Line");
    click_at(&mut h, main.last().expect("the conflict's choice").center());
    wait(&mut h, "“Main Line”’s value is used");
    key(&mut h, Modifiers::NONE, Key::Enter);
    settle(&mut h);
    assert_eq!(name_of(&h, &comp), "Main cut");
}

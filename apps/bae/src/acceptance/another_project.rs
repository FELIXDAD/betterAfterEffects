//! What the window sets up once, when it opens, and what the user chose for themselves
//! is there in every project opened in it afterwards, however that comes about.
//! (`Session::for_another_project` decides field by field; its test compares them all.)

use super::*;
use bae_ui_motion::artwork::Source;

/// Another program's clipboard with nothing on it.
struct Nothing;

impl Source for Nothing {
    fn sequence(&self) -> Option<u64> {
        Some(1)
    }

    fn glance(&self) -> (Option<u64>, bool) {
        (Some(1), false)
    }

    fn native(&self) -> Option<Vec<u8>> {
        None
    }

    fn pdf(&self) -> Option<Vec<u8>> {
        None
    }

    fn text(&self) -> Option<String> {
        None
    }
}

#[test]
fn every_way_to_another_project_keeps_what_was_set_up_at_the_start() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("One.bae");
    let mut g = Gui::new();
    g.workspace.start_without_project();
    let clipboard: Arc<dyn Source> = Arc::new(Nothing);
    {
        let session = g.session();
        let mut s = session.lock();
        s.artwork.source = Some(clipboard.clone());
        s.preview.favor_active_camera = false;
        s.text_defaults = Some(bae_model::TextDocument::new("", "Arial", 40.0));
    }
    g.doc.set_undo_limit(7);
    g.doc.versions().lock().apply_prefs(false, 3, true);
    let mut h = gui_with(g);
    let check = |h: &Ui, after: &str| {
        let session = h.state().session();
        let s = session.lock();
        let source = s.artwork.source.as_ref();
        assert!(
            source.is_some_and(|s| Arc::ptr_eq(s, &clipboard)),
            "Paste does not see other programs after {after}"
        );
        assert!(
            !s.preview.favor_active_camera,
            "the Preview panel, after {after}"
        );
        assert!(
            s.text_defaults.is_some(),
            "the Character panel, after {after}"
        );
        let doc = &h.state().doc;
        assert_eq!(doc.stage().undo_limit(), 7, "Levels of Undo, after {after}");
        let versions = doc.versions().lock();
        let auto = &versions.auto;
        let minutes = auto.interval.as_secs() / 60;
        assert_eq!(
            (auto.enabled, minutes),
            (false, 3),
            "automatic versions, after {after}"
        );
    };
    let run = |h: &mut Ui, id: &str, params: serde_json::Value| {
        h.state_mut().dispatch(Invocation::with_params(id, params));
        settle(h);
    };
    check(&h, "the start");
    run(&mut h, ids::NEW_PROJECT, serde_json::json!({}));
    check(&h, "New Project on the Home screen");
    new_comp(&mut h);
    h.state_mut().dialogs.save.push_back(Some(file.clone()));
    run(&mut h, ids::SAVE_AS, serde_json::json!({}));
    assert_eq!(h.state().doc.location(), Some(file.as_path()));
    run(&mut h, ids::CLOSE_PROJECT, serde_json::json!({}));
    check(&h, "Close Project");
    run(
        &mut h,
        ids::OPEN_PROJECT,
        serde_json::json!({ "path": file }),
    );
    assert!(h.state().active_comp().is_some());
    check(&h, "Open Project");
    h.state_mut().doc.create_branch("Other", "", None).unwrap();
    settle(&mut h);
    check(&h, "a branch");
    h.state_mut()
        .doc
        .switch_line(&bae_sync::Line::Main)
        .unwrap();
    settle(&mut h);
    check(&h, "the main line");
}

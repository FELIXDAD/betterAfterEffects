//! A command that has nothing to work on says so, once, and changes nothing.

use super::*;

const PLAY: &str = "motion.play";

/// Runs the command `id` as its key does with the Timeline in front, and returns what is said.
fn said(h: &mut Ui, id: &str, params: serde_json::Value) -> String {
    said_in(h, "timeline", id, params)
}

fn said_in(h: &mut Ui, panel: &str, id: &str, params: serde_json::Value) -> String {
    h.state_mut().workspace.focus_panel(panel);
    settle(h);
    h.state_mut().status.say(String::new());
    let inv = Invocation::with_params(id, params);
    h.state_mut().invoke(inv);
    settle(h);
    settle(h);
    h.state().status.notice.clone()
}

fn plain(h: &mut Ui, id: &str) -> String {
    said(h, id, serde_json::Value::Null)
}

fn select(h: &Ui, layers: &[PrimPath]) {
    let session = h.state().session();
    let mut s = session.lock();
    s.selected_layers = layers.to_vec();
    s.selected_groups.clear();
    s.selected_props.clear();
    s.selected_keys.clear();
}

#[test]
fn what_is_missing_is_said() {
    let mut h = gui();
    settle(&mut h);
    let no_comp = "Open a composition first.";
    for id in [PLAY, "motion.work_area_start", "motion.duplicate"] {
        assert_eq!(plain(&mut h, id), no_comp, "{id}");
    }
    let footage = "Select footage in the Project panel first.";
    assert_eq!(plain(&mut h, "motion.file.reload_footage"), footage);

    comp_with(&mut h, &["motion.layer.new.solid"]);
    let solid = h.state().layers();
    select(&h, &[]);
    let revision = h.state().stage().revision();
    for (id, why) in [
        ("motion.duplicate", "Select a layer first."),
        ("motion.layer.pre_compose", "Select a layer first."),
        ("motion.effect.last_effect", "Select a layer first."),
        ("motion.ease", "Select keyframes first."),
        ("motion.reverse_keys", "Select two or more keyframes first."),
        (
            "motion.anim.set_keyframe",
            "Select a property in the Timeline first.",
        ),
        (
            "motion.anim.sequence_layers",
            "Select two or more layers first.",
        ),
    ] {
        assert_eq!(plain(&mut h, id), why, "{id}");
    }
    assert_eq!(h.state().stage().revision(), revision);

    // What it needs is there: nothing is said, and it is done.
    select(&h, &solid);
    assert_eq!(plain(&mut h, "motion.duplicate"), "");
    assert_eq!(h.state().layers().len(), 2);
}

/// A layer that is locked is not selected any more, as in AE.
#[test]
fn a_locked_layer_has_to_be_unlocked_and_selected() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let layers = h.state().layers();
    select(&h, &layers);
    let lock = serde_json::json!({ "switch": "locked" });
    assert_eq!(said(&mut h, "motion.layer.switch", lock), "");
    for id in ["motion.duplicate", "motion.split"] {
        assert_eq!(plain(&mut h, id), "Select a layer first.", "{id}");
    }
    let nothing = "Nothing is selected that can be copied.";
    assert_eq!(plain(&mut h, "edit.copy"), nothing);
    assert_eq!(h.state().layers().len(), 1);
    assert_eq!(plain(&mut h, "motion.layer.unlock_all_layers"), "");
    select(&h, &layers);
    assert_eq!(plain(&mut h, "motion.duplicate"), "");
    assert_eq!(h.state().layers().len(), 2);
}

#[test]
fn a_paste_that_does_not_fit_says_so_and_copying_nothing_keeps_what_was_copied() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid", "shape:rect"]);
    let session = h.state().session();
    let [shape, solid]: [PrimPath; 2] = h.state().layers().try_into().unwrap();
    // The shape layer's first group.
    let stage = h.state().stage();
    let contents = stage.children(&shape.child("contents").unwrap());
    let group = contents.first().expect("the shape has a group");
    let group = bae_ui_motion::session::group_id(group).unwrap();
    select(&h, std::slice::from_ref(&shape));
    session.lock().selected_groups.push(group);
    assert_eq!(plain(&mut h, "edit.copy"), "");

    // Nothing selected: Copy says it, and the shape is still what was copied.
    select(&h, &[]);
    let nothing = "Nothing is selected that can be copied.";
    assert_eq!(plain(&mut h, "edit.copy"), nothing);
    assert_eq!(plain(&mut h, "edit.cut"), nothing);

    let revision = h.state().stage().revision();
    assert_eq!(plain(&mut h, "edit.paste"), "Select a layer first.");
    // A solid has no contents.
    select(&h, &[solid]);
    let why = "What was copied cannot be pasted here.";
    assert_eq!(plain(&mut h, "edit.paste"), why);
    assert_eq!(h.state().stage().revision(), revision);
    select(&h, &[shape]);
    assert_eq!(plain(&mut h, "edit.paste"), "");
    assert!(h.state().stage().revision() > revision);
}

#[test]
fn a_command_nothing_takes_is_said_and_esc_is_not() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let unknown = plain(&mut h, "motion.no_such_command");
    assert_eq!(unknown, "BAE cannot do “motion.no_such_command” yet.");
    // Esc without a preview, the arrow keys and Delete without a layer.
    select(&h, &[]);
    for id in ["motion.comp.cancel_all_previews", "motion.delete"] {
        assert_eq!(plain(&mut h, id), "", "{id}");
    }
    let step = serde_json::json!({ "dx": 1.0, "dy": 0.0 });
    assert_eq!(said(&mut h, "motion.layer.nudge_position", step), "");
}

/// A key that is held repeats its command: one notice, which stays while the key does.
#[test]
fn the_same_thing_is_said_once() {
    let mut status = crate::ui::StatusInfo::default();
    assert!(status.say("Select a layer first.".into()));
    let first = status.notice_at;
    assert!(!status.say("Select a layer first.".into()));
    assert!(status.notice_at > first);
    assert!(status.say("Select keyframes first.".into()));
    // Read and gone: the next press says it again.
    let gone = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(7));
    status.notice_at = gone;
    assert!(status.say("Select keyframes first.".into()));
}

/// With the Project panel in front it is its items that are missing, not layers.
#[test]
fn the_project_panel_speaks_of_its_items() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let layers = h.state().layers();
    select(&h, &layers);
    let comp = h.state().active_comp().unwrap();
    let in_project = |h: &mut Ui, id: &str| said_in(h, "project", id, serde_json::Value::Null);
    let items = |h: &Ui, items: &[&PrimPath]| {
        let items = items.iter().map(|i| (*i).clone()).collect();
        h.state().session().lock().selected_items = items;
    };
    items(&h, &[]);
    let revision = h.state().stage().revision();
    for id in [
        "motion.duplicate",
        "edit.copy",
        "edit.cut",
        "motion.edit.label",
    ] {
        let why = "Select items in the Project panel first.";
        assert_eq!(in_project(&mut h, id), why, "{id}");
    }
    let nothing = "There is nothing on the clipboard that can be pasted here.";
    assert_eq!(in_project(&mut h, "edit.paste"), nothing);
    for id in ["motion.split", "motion.ease", "motion.layer.freeze_frame"] {
        let why = "This works on layers. Click the Timeline first.";
        assert_eq!(in_project(&mut h, id), why, "{id}");
    }
    for id in ["motion.select_all", "motion.deselect_all", "motion.delete"] {
        assert_eq!(in_project(&mut h, id), "", "{id}");
    }
    assert_eq!(h.state().stage().revision(), revision);
    // With an item it is done, and nothing is said.
    for id in ["motion.duplicate", "edit.copy", "motion.edit.label"] {
        items(&h, &[&comp]);
        assert_eq!(in_project(&mut h, id), "", "{id}");
    }
    assert!(h.state().stage().revision() > revision);
    assert_eq!(h.state().layers(), layers);
}

/// What is selected is not of the kind a command works on.
#[test]
fn what_does_not_suit_the_selection_is_said() {
    let mut h = gui();
    comp_with(
        &mut h,
        &[
            "motion.layer.new.solid",
            "shape:rect",
            "motion.layer.new.text",
        ],
    );
    let [text, shape, solid]: [PrimPath; 3] = h.state().layers().try_into().unwrap();
    let revision = h.state().stage().revision();
    let no_time =
        "This layer has no time to remap. Only video, audio, image sequences and pre-comps have.";
    let on_solid = [
        ("motion.layer.enable_time_remapping", no_time),
        ("motion.layer.freeze_frame", no_time),
        (
            "motion.layer.frame_blending",
            "Frame blending works on video, image sequences and pre-comps only.",
        ),
        (
            "motion.layer.text_orientation",
            "Select a text layer first.",
        ),
        ("motion.anim.animate_text", "Select a text layer first."),
        (
            "motion.comp.crop_comp_to_region_of_interest",
            "Draw a region of interest first.",
        ),
        (
            "motion.layer.set_focus_distance_to_layer",
            "Select one camera and one other layer first.",
        ),
        ("motion.layer.create_orbit_null", "Select a camera first."),
        (
            "motion.layer.camera_settings",
            "The composition has no camera.",
        ),
        (
            "motion.layer.remove_mask",
            "The selected layers have no masks.",
        ),
        ("motion.anim.track_mask", "Select a mask first."),
        (
            "motion.layer.delete_all_markers",
            "The selected layers have no markers.",
        ),
        (
            "motion.layer.enable_expressions",
            "The selection has no expression.",
        ),
        (
            "motion.layer.reveal_expression_errors",
            "No expression has an error.",
        ),
        (
            "motion.file.replace_footage_file",
            "Select footage in the Project panel first.",
        ),
    ];
    for (id, why) in on_solid {
        select(&h, std::slice::from_ref(&solid));
        assert_eq!(plain(&mut h, id), why, "{id}");
    }
    select(&h, std::slice::from_ref(&text));
    let no_animator = plain(&mut h, "motion.anim.add_text_selector");
    assert_eq!(no_animator, "The text has no animator yet.");
    select(&h, &[shape]);
    let no_shapes = plain(&mut h, "motion.layer.group_shapes");
    assert_eq!(no_shapes, "Select shapes in the layer's contents first.");
    assert_eq!(h.state().stage().revision(), revision);
}

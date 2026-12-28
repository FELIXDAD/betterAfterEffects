//! Timeline: select, rename (Enter, type, Enter / click away /
//! Esc), Chinese through an IME composition, spaces, emoji, long names;
//! stopwatch and Option+Shift+P keyframes, J/K; Space with the focus in a text
//! field, on a button and on nothing; undo / redo of all of it.

use bae_model::Time;
use egui::{Key, Modifiers, Pos2, pos2};
use egui_kittest::kittest::Queryable as _;

use super::*;

const POSITION: &str = "transform:position";

/// The timeline's name column header ("Source Name" or "Layer Name").
fn header(h: &Ui) -> Rect {
    find_texts(h, |t| t == "Source Name" || t == "Layer Name")
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("no timeline header in {:?}", painted_texts(h)))
}

/// Where the timeline paints `name` (a layer row or a property row), below the
/// column header and in the outline (left of the graph).
fn timeline_text(h: &Ui, name: &str) -> Option<Rect> {
    let head = header(h);
    find_texts(h, |t| t == name)
        .into_iter()
        .find(|r| r.top() > head.bottom() && r.left() < head.left() + 400.0)
}

fn layer_row(h: &Ui, name: &str) -> Pos2 {
    timeline_text(h, name)
        .unwrap_or_else(|| panic!("no timeline row {name:?} in {:?}", painted_texts(h)))
        .center()
}

/// Comp with one solid, the solid selected; returns the harness.
fn comp_with_solid() -> Ui {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    assert_eq!(h.state().layer_names(), ["Dark Gray Solid 1"]);
    h
}

/// The rename field, if one is open (the only single-line text input in the
/// timeline outline).
fn rename_field_value(h: &Ui) -> Option<String> {
    let head = header(h);
    h.root()
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| {
            let r = n.rect();
            r.top() > head.bottom() && r.left() < head.left() + 400.0
        })
        .and_then(|n| n.value())
}

/// AE's rename: select the layer, press Enter (Return).
fn start_rename(h: &mut Ui, name: &str) {
    let at = layer_row(h, name);
    click_at(h, at);
    key(h, Modifiers::NONE, Key::Enter);
    assert_eq!(
        rename_field_value(h).as_deref(),
        Some(name),
        "Enter did not open the rename field"
    );
}

/// Select-all then type, so the test does not depend on the initial selection.
fn replace_text(h: &mut Ui, text: &str) {
    press(h, Modifiers::COMMAND, Key::A);
    send(h, Event::Text(text.to_owned()));
    settle(h);
}

fn undo(h: &mut Ui) {
    key(h, Modifiers::COMMAND, Key::Z);
}

fn redo(h: &mut Ui) {
    key(h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
}

#[test]
fn rename_commits_on_enter_and_click_away_and_esc_cancels() {
    let mut h = comp_with_solid();
    let layer = h.state().layers()[0].clone();

    // Double-click, type, Enter.
    start_rename(&mut h, "Dark Gray Solid 1");
    replace_text(&mut h, "Hero");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layer), "Hero");
    assert!(
        rename_field_value(&h).is_none(),
        "field still open after Enter"
    );

    // Double-click, type, click elsewhere (an empty part of the timeline graph).
    start_rename(&mut h, "Hero");
    replace_text(&mut h, "Hero 2");
    let head = header(&h);
    click_at(&mut h, pos2(head.left() + 900.0, head.bottom() + 80.0));
    assert_eq!(
        h.state().name(&layer),
        "Hero 2",
        "click away did not commit"
    );

    // Double-click, type, Esc: unchanged.
    start_rename(&mut h, "Hero 2");
    replace_text(&mut h, "Discarded");
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().name(&layer), "Hero 2", "Esc did not cancel");
    assert!(rename_field_value(&h).is_none());

    // Each committed rename is one undo step.
    undo(&mut h);
    assert_eq!(h.state().name(&layer), "Hero");
    undo(&mut h);
    assert_eq!(h.state().name(&layer), "Dark Gray Solid 1");
    redo(&mut h);
    redo(&mut h);
    assert_eq!(h.state().name(&layer), "Hero 2");
}

#[test]
fn rename_field_starts_with_the_whole_name_selected() {
    // AE selects the whole name when the field opens: typing replaces it.
    let mut h = comp_with_solid();
    let layer = h.state().layers()[0].clone();
    start_rename(&mut h, "Dark Gray Solid 1");
    type_text(&mut h, "Hero");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layer), "Hero");
}

#[test]
fn enter_on_a_selected_timeline_layer_starts_rename() {
    // AE: select a layer in the timeline, press Enter (Return) to rename it.
    let mut h = comp_with_solid();
    let at = layer_row(&h, "Dark Gray Solid 1");
    click_at(&mut h, at);
    assert_eq!(h.state().selected_layers(), h.state().layers());
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(
        rename_field_value(&h).as_deref(),
        Some("Dark Gray Solid 1"),
        "Enter on the selected layer did not open the rename field"
    );
}

#[test]
fn rename_with_ime_spaces_emoji_and_long_names() {
    let mut h = comp_with_solid();
    let layer = h.state().layers()[0].clone();

    // Chinese through a Pinyin composition: marked text, then the commit.
    start_rename(&mut h, "Dark Gray Solid 1");
    press(&mut h, Modifiers::COMMAND, Key::A);
    settle(&mut h);
    ime_compose(&mut h, &["b", "bei", "bei j", "bei jing"], "背景");
    // The field shows the committed text, not the marked text.
    assert_eq!(rename_field_value(&h).as_deref(), Some("背景"));
    // A second composition appended after the first.
    ime_compose(&mut h, &["c", "ce", "ceng"], "层");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layer), "背景层");

    // Spaces inside, leading and trailing.
    for name in ["  spaced  name  ", "Comp 背景 ✨ 🎬👩‍👩‍👧", "a"] {
        let current = h.state().name(&layer);
        start_rename(&mut h, &current);
        replace_text(&mut h, name);
        key(&mut h, Modifiers::NONE, Key::Enter);
        assert_eq!(h.state().name(&layer), name, "rename to {name:?}");
    }

    // A whitespace-only name is refused (the layer keeps its name).
    start_rename(&mut h, "a");
    replace_text(&mut h, "   ");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layer), "a");

    // A very long name (2 000 characters, mixed scripts).
    let long: String = "长名字 Long name ".repeat(125);
    start_rename(&mut h, "a");
    replace_text(&mut h, &long);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layer), long);
    // The row still paints (clipped) and the app keeps running.
    settle(&mut h);
    assert!(
        !find_texts(&h, |t| t.starts_with("长名字")).is_empty(),
        "long name not painted"
    );

    // All five renames undo back to the original name.
    for _ in 0..5 {
        undo(&mut h);
    }
    assert_eq!(h.state().name(&layer), "Dark Gray Solid 1");
}

#[test]
fn space_in_a_text_field_types_and_does_not_play() {
    let mut h = comp_with_solid();
    start_rename(&mut h, "Dark Gray Solid 1");
    replace_text(&mut h, "A");
    press(&mut h, Modifiers::NONE, Key::Space);
    send(&mut h, Event::Text(" ".into()));
    send(&mut h, Event::Text("B".into()));
    settle(&mut h);
    assert!(
        !h.state().is_playing(),
        "Space in the rename field started playback"
    );
    assert_eq!(rename_field_value(&h).as_deref(), Some("A B"));
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().layer_names(), ["A B"]);
}

#[test]
fn space_with_nothing_focused_plays_and_stops() {
    let mut h = comp_with_solid();
    assert!(!h.ctx.egui_wants_keyboard_input());
    press(&mut h, Modifiers::NONE, Key::Space);
    frame(&mut h);
    assert!(h.state().is_playing(), "Space did not start playback");
    // Playback advances the time while frames run: wait for it (a slow frame
    // on a busy machine must not fail this), with a limit for a stuck clock.
    let started = std::time::Instant::now();
    while h.state().now() == Time::ZERO {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "time did not advance in 10 s of playback"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        frame(&mut h);
    }
    assert!(h.state().is_playing(), "playback stopped by itself");
    press(&mut h, Modifiers::NONE, Key::Space);
    frame(&mut h);
    assert!(
        !h.state().is_playing(),
        "second Space did not stop playback"
    );
    // One play action per press (not handled twice).
    let plays = h
        .state()
        .dispatched
        .iter()
        .filter(|i| i.id == "motion.play")
        .count();
    assert_eq!(plays, 2);
}

#[test]
fn space_on_a_focused_button_presses_it_and_does_not_play() {
    let mut h = comp_with_solid();
    // The Render Queue's + (Add Output Module) gets keyboard focus, then Space.
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    assert_eq!(h.state().render_queue().lock().items().len(), 1);
    queue_control(&h, 1, "Add Output Module")
        .expect("Add Output Module")
        .focus();
    settle(&mut h);
    press(&mut h, Modifiers::NONE, Key::Space);
    settle(&mut h);
    assert!(
        !h.state().is_playing(),
        "Space on a focused button started playback"
    );
    assert_eq!(
        h.state().render_queue().lock().items()[0].outputs.len(),
        2,
        "Space did not press the focused button"
    );
}

/// Reveal Position (P) and click its stopwatch; returns the layer.
fn position_stopwatch(h: &mut Ui) -> PrimPath {
    let layer = h.state().layers()[0].clone();
    key(h, Modifiers::NONE, Key::P);
    let label = timeline_text(h, "Position")
        .unwrap_or_else(|| panic!("P did not reveal Position: {:?}", painted_texts(h)));
    // The stopwatch is drawn just left of the property name.
    click_at(h, pos2(label.left() - 12.0, label.center().y));
    layer
}

fn key_times(h: &Ui, layer: &PrimPath) -> Vec<Time> {
    bae_motion::query::attr_spec(h.state().stage(), layer, POSITION)
        .map(|a| a.keyframes.keys().copied().collect())
        .unwrap_or_default()
}

fn frames(h: &mut Ui, n: usize) {
    for _ in 0..n {
        press(h, Modifiers::NONE, Key::PageDown);
    }
    settle(h);
}

#[test]
fn stopwatch_option_shift_p_and_j_k() {
    let mut h = comp_with_solid();
    let layer = position_stopwatch(&mut h);
    assert_eq!(
        key_times(&h, &layer),
        [Time::ZERO],
        "stopwatch made no keyframe at 0"
    );

    // 15 frames on, Option+Shift+P adds a keyframe at the current time.
    frames(&mut h, 15);
    let t15 = h.state().now();
    assert!(t15 > Time::ZERO);
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::P);
    assert_eq!(key_times(&h, &layer), [Time::ZERO, t15]);
    // And at 45 frames.
    frames(&mut h, 30);
    let t45 = h.state().now();
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::P);
    assert_eq!(key_times(&h, &layer), [Time::ZERO, t15, t45]);
    // Option+Shift+P on an existing keyframe removes it (AE toggles).
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::P);
    assert_eq!(key_times(&h, &layer), [Time::ZERO, t15]);
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::P);

    // J / K jump between the keyframes of the selected layer.
    key(&mut h, Modifiers::NONE, Key::Home);
    assert_eq!(h.state().now(), Time::ZERO);
    key(&mut h, Modifiers::NONE, Key::K);
    assert_eq!(h.state().now(), t15);
    key(&mut h, Modifiers::NONE, Key::K);
    assert_eq!(h.state().now(), t45);
    key(&mut h, Modifiers::NONE, Key::J);
    assert_eq!(h.state().now(), t15);
    key(&mut h, Modifiers::NONE, Key::J);
    assert_eq!(h.state().now(), Time::ZERO);
    // J at the first keyframe stays.
    key(&mut h, Modifiers::NONE, Key::J);
    assert_eq!(h.state().now(), Time::ZERO);

    // Undo the keyframe edits one by one, then redo them.
    let full = key_times(&h, &layer);
    undo(&mut h); // re-add at 45
    undo(&mut h); // remove at 45
    assert_eq!(key_times(&h, &layer), [Time::ZERO, t15, t45]);
    undo(&mut h); // add at 45
    undo(&mut h); // add at 15
    undo(&mut h); // stopwatch
    assert!(key_times(&h, &layer).is_empty(), "undo left keyframes");
    for _ in 0..5 {
        redo(&mut h);
    }
    assert_eq!(key_times(&h, &layer), full);
}

#[test]
fn stopwatch_off_removes_all_keyframes_and_undo_restores_them() {
    let mut h = comp_with_solid();
    let layer = position_stopwatch(&mut h);
    frames(&mut h, 10);
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::P);
    assert_eq!(key_times(&h, &layer).len(), 2);
    // Clicking the stopwatch again turns animation off (AE: keyframes deleted).
    let label = timeline_text(&h, "Position").unwrap();
    click_at(&mut h, pos2(label.left() - 12.0, label.center().y));
    assert!(key_times(&h, &layer).is_empty());
    undo(&mut h);
    assert_eq!(key_times(&h, &layer).len(), 2);
}

#[test]
fn selection_by_click_and_shift_click() {
    let mut h = gui();
    comp_with(
        &mut h,
        &[
            "motion.layer.new.solid",
            "motion.layer.new.null",
            "motion.layer.new.text",
        ],
    );
    let names = h.state().layer_names();
    assert_eq!(names.len(), 3, "{names:?}");
    let first = layer_row(&h, &names[0]);
    click_at(&mut h, first);
    assert_eq!(h.state().selected_layers(), [h.state().layers()[0].clone()]);
    let third = layer_row(&h, &names[2]);
    click_at_mods(&mut h, third, Modifiers::SHIFT);
    assert_eq!(h.state().selected_layers().len(), 3, "Shift+click range");
    // Cmd+click removes one layer from the selection, and adds it back.
    let second = layer_row(&h, &names[1]);
    click_at_mods(&mut h, second, Modifiers::COMMAND);
    assert_eq!(
        h.state().selected_layers().len(),
        2,
        "Cmd+click toggles off"
    );
    click_at_mods(&mut h, second, Modifiers::COMMAND);
    assert_eq!(h.state().selected_layers().len(), 3, "Cmd+click toggles on");
    // Cmd+Shift+A deselects all.
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::A);
    assert!(h.state().selected_layers().is_empty());
    // Cmd+A selects all.
    key(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(h.state().selected_layers().len(), 3);
}

#[test]
fn project_panel_enter_renames_the_selected_item() {
    let mut h = comp_with_solid();
    let comp = h.state().active_comp().unwrap();
    let row = find_text(&h, "Comp 1").expect("comp row in the Project panel");
    click_at(&mut h, row.center());
    key(&mut h, Modifiers::NONE, Key::Enter);
    replace_text(&mut h, "片头 Intro");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&comp), "片头 Intro");
}

/// The numpad Enter is not Return (AE: Enter / Return): on a selected layer it
/// opens the Layer panel (Open Layer Source) instead of renaming it.
#[test]
fn numpad_enter_opens_the_layer_instead_of_renaming() {
    let mut h = comp_with_solid();
    let layer = h.state().layers()[0].clone();
    let at = layer_row(&h, "Dark Gray Solid 1");
    click_at(&mut h, at);
    // AE: selecting a layer does not open it, and the Default workspace has
    // no Layer panel until one is opened.
    let opened = |h: &Ui| h.state().session().lock().opened_layer().cloned();
    assert_eq!(opened(&h), None);
    assert!(!layer_panel_open(&h), "the Layer panel is in the layout");
    for pressed in [true, false] {
        send(
            &mut h,
            Event::Key {
                key: Key::Enter,
                physical_key: Some(bae_ui::keymap::PAD_ENTER),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        );
    }
    settle(&mut h);
    assert!(rename_field_value(&h).is_none(), "numpad Enter renamed");
    assert_eq!(opened(&h), Some(layer));
    assert!(layer_panel_open(&h), "the Layer panel opened");
    assert!(
        find_text(&h, "Layer Dark Gray Solid 1").is_some(),
        "{:?}",
        painted_texts(&h)
    );
}

// ---- Retest of #106 / #107 (dev 763eaad): edge cases from a user's side ----

/// Click a layer row, then Enter: the rename field opens with the whole name
/// selected; a Pinyin composition replaces it.
#[test]
fn enter_rename_then_ime_replaces_the_selected_name() {
    let mut h = comp_with_solid();
    let layer = h.state().layers()[0].clone();
    let at = layer_row(&h, "Dark Gray Solid 1");
    click_at(&mut h, at);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(rename_field_value(&h).as_deref(), Some("Dark Gray Solid 1"));
    ime_compose(&mut h, &["bei", "bei jing"], "背景");
    assert_eq!(
        rename_field_value(&h).as_deref(),
        Some("背景"),
        "IME did not replace the selection"
    );
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layer), "背景");
    assert!(rename_field_value(&h).is_none());
    // The Enter that committed did not open the field again.
    settle(&mut h);
    assert!(
        rename_field_value(&h).is_none(),
        "Enter re-opened the rename field"
    );
    // Enter again renames again (selection kept), Esc cancels.
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(rename_field_value(&h).as_deref(), Some("背景"));
    type_text(&mut h, "x");
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().name(&layer), "背景");
}

#[test]
fn enter_renames_the_topmost_selected_layer() {
    let mut h = gui();
    comp_with(
        &mut h,
        &[
            "motion.layer.new.solid",
            "motion.layer.new.null",
            "motion.layer.new.solid",
        ],
    );
    let layers = h.state().layers();
    // Select the bottom and the top layer (Cmd+click), in that order.
    let bottom = layer_row(&h, &h.state().name(&layers[2]));
    let top = layer_row(&h, &h.state().name(&layers[0]));
    click_at(&mut h, bottom);
    click_at_mods(&mut h, top, Modifiers::COMMAND);
    assert_eq!(h.state().selected_layers().len(), 2);
    key(&mut h, Modifiers::NONE, Key::Enter);
    let top_name = h.state().name(&layers[0]);
    assert_eq!(
        rename_field_value(&h),
        Some(top_name),
        "Enter did not rename the topmost selected layer"
    );
    replace_text(&mut h, "顶层");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layers[0]), "顶层");
    assert_ne!(h.state().name(&layers[2]), "顶层");
}

#[test]
fn enter_on_a_focused_button_does_not_start_a_rename() {
    let mut h = comp_with_solid();
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    assert_eq!(h.state().render_queue().lock().items().len(), 1);
    h.state().session().lock().selected_layers = h.state().layers();
    queue_control(&h, 1, "Add Output Module")
        .expect("Add Output Module")
        .focus();
    settle(&mut h);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(
        h.state().render_queue().lock().items()[0].outputs.len(),
        2,
        "Enter did not press the button"
    );
    to_front(&mut h, "timeline");
    assert!(
        rename_field_value(&h).is_none(),
        "Enter on a button also started a rename"
    );
}

/// AE: a double-click on a layer name opens the Layer panel, not the rename
/// field (#459).
#[test]
fn double_click_on_a_layer_name_opens_the_layer_panel() {
    let mut h = comp_with_solid();
    let layer = h.state().layers()[0].clone();
    let at = layer_row(&h, "Dark Gray Solid 1");
    // AE's Default workspace has no Layer panel until a layer is opened.
    assert!(!layer_panel_open(&h), "the Layer panel is in the layout");
    double_click_at(&mut h, at);
    assert_eq!(rename_field_value(&h), None, "no rename field");
    assert!(layer_panel_open(&h), "the Layer panel opened");
    assert_eq!(
        h.state().session().lock().opened_layer().cloned(),
        Some(layer)
    );
    assert!(
        find_text(&h, "Layer Dark Gray Solid 1").is_some(),
        "{:?}",
        painted_texts(&h)
    );
}

fn layer_panel_open(h: &Ui) -> bool {
    h.state()
        .workspace
        .open_panels()
        .iter()
        .any(|p| p.kind() == "layer")
}

/// Five layers; returns their timeline row positions top to bottom.
fn five_layers(h: &mut Ui) -> Vec<Pos2> {
    comp_with(
        h,
        &[
            "motion.layer.new.solid",
            "motion.layer.new.null",
            "motion.layer.new.solid",
            "motion.layer.new.null",
            "motion.layer.new.solid",
        ],
    );
    let names = h.state().layer_names();
    names.iter().map(|n| layer_row(h, n)).collect()
}

#[test]
fn shift_click_range_grows_shrinks_and_goes_upward() {
    let mut h = gui();
    let rows = five_layers(&mut h);
    let layers = h.state().layers();
    let sel = |h: &Ui| {
        let mut s: Vec<usize> = h
            .state()
            .selected_layers()
            .iter()
            .map(|l| layers.iter().position(|x| x == l).unwrap())
            .collect();
        s.sort();
        s
    };
    click_at(&mut h, rows[1]);
    click_at_mods(&mut h, rows[3], Modifiers::SHIFT);
    assert_eq!(sel(&h), [1, 2, 3], "range down");
    // A second Shift+click re-ranges from the same anchor (shrinks).
    click_at_mods(&mut h, rows[2], Modifiers::SHIFT);
    assert_eq!(sel(&h), [1, 2], "range shrinks from the anchor");
    // Upward from the anchor.
    click_at_mods(&mut h, rows[0], Modifiers::SHIFT);
    assert_eq!(sel(&h), [0, 1], "range up");
    // A plain click moves the anchor.
    click_at(&mut h, rows[4]);
    click_at_mods(&mut h, rows[2], Modifiers::SHIFT);
    assert_eq!(sel(&h), [2, 3, 4], "new anchor");
    // Shift+click with nothing selected selects just that layer.
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::A);
    click_at_mods(&mut h, rows[3], Modifiers::SHIFT);
    assert_eq!(sel(&h), [3], "Shift+click with no anchor");
}

/// Locks `layer` as the timeline's lock switch does (`attr.set locked`).
fn lock(h: &mut Ui, layer: &PrimPath) {
    h.state_mut().invoke(Invocation::with_params(
        "attr.set",
        serde_json::json!({"path": layer, "attr": "locked", "value": {"type": "bool", "value": true}}),
    ));
    settle(h);
}

#[test]
fn locked_layers_are_skipped_by_clicks_ranges_select_all_and_delete() {
    // docs/spec/ae/project-comp-layers.md: a locked layer cannot be selected by
    // Timeline clicks, Select All skips locked layers, locked layers cannot be
    // deleted.
    let mut h = gui();
    let rows = five_layers(&mut h);
    let layers = h.state().layers();
    lock(&mut h, &layers[2]);
    let locked = layers[2].clone();
    let mut wrong = Vec::new();
    click_at(&mut h, rows[2]);
    if h.state().selected_layers().contains(&locked) {
        wrong.push("a click selects the locked layer");
    }
    click_at(&mut h, rows[1]);
    click_at_mods(&mut h, rows[3], Modifiers::SHIFT);
    if h.state().selected_layers().contains(&locked) {
        wrong.push("a Shift+click range includes the locked layer");
    }
    key(&mut h, Modifiers::COMMAND, Key::A);
    if h.state().selected_layers().contains(&locked) {
        wrong.push("Select All (Cmd+A) includes the locked layer");
    }
    // Rename through Enter.
    h.state().session().lock().selected_layers = vec![locked.clone()];
    key(&mut h, Modifiers::NONE, Key::Enter);
    if rename_field_value(&h).is_some() {
        wrong.push("Enter opens a rename field on the locked layer");
        key(&mut h, Modifiers::NONE, Key::Escape);
    }
    // Delete with the timeline focused.
    let head = header(&h);
    click_at(&mut h, pos2(head.left() + 800.0, head.bottom() + 150.0));
    h.state().session().lock().selected_layers = vec![locked.clone()];
    key(&mut h, Modifiers::NONE, Key::Delete);
    if h.state().stage().prim(&locked).is_none() {
        wrong.push("Delete removes the locked layer");
        key(&mut h, Modifiers::COMMAND, Key::Z);
    }
    // Arrange / duplicate act on it.
    h.state().session().lock().selected_layers = vec![locked.clone()];
    key(
        &mut h,
        Modifiers::COMMAND | Modifiers::SHIFT,
        Key::CloseBracket,
    );
    if h.state().layers()[0] == locked {
        wrong.push("Bring to Front moves the locked layer");
    }
    assert!(wrong.is_empty(), "locked layer: {wrong:?}");
}

/// F4 swaps the Switches and Modes columns and Shift+F4 shows or hides Parent
/// & Link, whichever panel is in front (#459): keys through the app's keymap.
#[test]
fn f4_and_shift_f4_toggle_timeline_columns_from_any_panel() {
    let mut h = comp_with_solid();
    let has = |h: &Ui, t: &str| find_text(h, t).is_some();
    assert!(!has(&h, "Mode"), "AE starts with Switches");
    assert!(has(&h, "Parent & Link"));
    key(&mut h, Modifiers::NONE, Key::F4);
    settle(&mut h);
    assert!(has(&h, "Mode"), "F4 shows Modes");
    key(&mut h, Modifiers::SHIFT, Key::F4);
    settle(&mut h);
    assert!(!has(&h, "Parent & Link"), "Shift+F4 hides Parent & Link");
    // With the Composition viewer in front.
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::action::ids::OPEN_PANEL,
        serde_json::json!({ "id": "composition" }),
    ));
    settle(&mut h);
    key(&mut h, Modifiers::NONE, Key::F4);
    key(&mut h, Modifiers::SHIFT, Key::F4);
    settle(&mut h);
    assert!(!has(&h, "Mode"), "F4 from the viewer");
    assert!(has(&h, "Parent & Link"), "Shift+F4 from the viewer");
}

/// Home / End / PageUp / PageDown / Shift+PageDown with a timeline layer just
/// clicked (the timeline focused) move the current time, as in AE (#468) —
/// also when Windows reports them with the numpad's scan codes (NumLock off,
/// or sent by automation): numpad 7 / 1 / 9 / 3, which are also the timeline's
/// Go to Comp Marker keys.
#[test]
fn transport_keys_move_the_playhead_after_clicking_a_layer() {
    let mut h = comp_with_solid();
    // As the report: click the time ruler first, then a layer.
    let head = header(&h);
    let tick = find_texts(&h, |t| t == "02s" || t == "02:00f")
        .into_iter()
        .find(|r| r.left() > head.right())
        .unwrap_or_else(|| panic!("no ruler label in {:?}", painted_texts(&h)));
    click_at(&mut h, tick.center());
    settle(&mut h);
    let start = h.state().now();
    assert!(start > Time::ZERO, "the ruler click set the time");
    let row = layer_row(&h, "Dark Gray Solid 1");
    click_at(&mut h, row);
    settle(&mut h);
    for numpad in [false, true] {
        let step = |h: &mut Ui, mods: Modifiers, k: Key| {
            let physical = match (numpad, k) {
                (true, Key::Home) => Key::Num7,
                (true, Key::End) => Key::Num1,
                (true, Key::PageUp) => Key::Num9,
                (true, Key::PageDown) => Key::Num3,
                _ => k,
            };
            let e = |pressed| Event::Key {
                key: k,
                physical_key: Some(physical),
                pressed,
                repeat: false,
                modifiers: mods,
            };
            for ev in [
                Event::ModifiersChanged(mods),
                e(true),
                e(false),
                Event::ModifiersChanged(Modifiers::NONE),
            ] {
                send(h, ev);
            }
            settle(h);
            h.state().now()
        };
        assert_eq!(
            step(&mut h, Modifiers::NONE, Key::Home),
            Time::ZERO,
            "Home ({numpad})"
        );
        let one = step(&mut h, Modifiers::NONE, Key::PageDown);
        assert!(
            one > Time::ZERO,
            "PageDown did not step from {start:?} ({numpad})"
        );
        let eleven = step(&mut h, Modifiers::SHIFT, Key::PageDown);
        assert_eq!(
            eleven.0,
            one.0 * 11,
            "Shift+PageDown steps 10 frames ({numpad})"
        );
        let ten = step(&mut h, Modifiers::NONE, Key::PageUp);
        assert_eq!(ten.0, one.0 * 10, "PageUp steps back ({numpad})");
        let end = step(&mut h, Modifiers::NONE, Key::End);
        assert!(end > ten, "End goes to the last frame ({numpad})");
    }
    let comp = h.state().active_comp().expect("comp");
    assert!(
        bae_motion::markers::markers_of(h.state().stage(), &comp).is_empty(),
        "Shift+PageDown set no comp marker"
    );
}

fn right_click(h: &mut Ui, at: Pos2) {
    pause(h);
    send(h, Event::PointerMoved(at));
    for pressed in [true, false] {
        send(
            h,
            Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        );
    }
    settle(h);
}

/// Right-click in the timeline: under the layers AE's New menu, on the layer
/// number and label columns the layer menu (#466).
#[test]
fn timeline_right_click_menus() {
    let mut h = comp_with_solid();
    let row = layer_row(&h, "Dark Gray Solid 1");
    right_click(&mut h, pos2(row.x, row.y + 80.0));
    let texts = painted_texts(&h);
    assert!(
        texts.iter().any(|t| t == "New"),
        "New menu under the layers: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "Pre-compose..."),
        "no layer menu: {texts:?}"
    );
    send(
        &mut h,
        Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
    );
    settle(&mut h);
    let number = find_texts(&h, |t| t == "1")
        .into_iter()
        .find(|r| (r.center().y - row.y).abs() < 6.0)
        .expect("layer number");
    right_click(&mut h, number.center());
    let texts = painted_texts(&h);
    assert!(
        texts.iter().any(|t| t == "Pre-compose..."),
        "layer menu on #: {texts:?}"
    );
}

/// #2516: the Effect submenu of a layer's right-click menu has the effects of the menu bar,
/// and puts the one that is chosen on the layer under the pointer, selected before or not.
#[test]
fn an_effect_from_the_right_click_menu_of_a_layer() {
    let mut h = gui_with(Gui::with_app(crate::app_builder().build()));
    new_comp(&mut h);
    new_solid(&mut h);
    new_solid(&mut h);
    let layers = h.state().layers();
    assert_eq!(h.state().selected_layers(), [layers[0].clone()]);
    let below = h.state().layer_names()[1].clone();
    let entry = |h: &Ui, title: &str| {
        let all = h.query_all_by_role_and_label(egui::accesskit::Role::Button, title);
        all.last().unwrap_or_else(|| panic!("no {title}")).rect()
    };
    let row = layer_row(&h, &below);
    right_click(&mut h, row);
    for submenu in ["Effect", "Blur & Sharpen"] {
        // (By its text, the last that is painted: the button's name has the arrow in it.)
        let all = find_texts(&h, |t| t == submenu);
        let at = all.last().unwrap_or_else(|| panic!("no {submenu}"));
        click_at(&mut h, at.center());
        settle(&mut h);
    }
    let shown = painted_texts(&h);
    let of_the_bar: Vec<_> = (h.state().menu_items().into_iter())
        .filter(|i| i.path == ["Effect", "Blur & Sharpen"])
        .collect();
    assert!(of_the_bar.len() > 10, "{}", of_the_bar.len());
    for item in &of_the_bar {
        assert!(shown.contains(&item.title), "{} is not there", item.title);
        let mine = h.query_all_by_role_and_label(egui::accesskit::Role::Button, &item.title);
        let mine = mine.last().unwrap();
        use egui_kittest::kittest::NodeT as _;
        assert_eq!(
            !mine.accesskit_node().is_disabled(),
            item.enabled,
            "{}",
            item.title
        );
    }
    let blur = entry(&h, "Gaussian Blur").center();
    click_at(&mut h, blur);
    settle(&mut h);
    let effects = |h: &Ui, layer| bae_motion::effect::effects_of(h.state().stage(), layer).len();
    assert_eq!((effects(&h, &layers[0]), effects(&h, &layers[1])), (0, 1));
    assert_eq!(h.state().selected_layers(), [layers[1].clone()]);
    assert!(
        !painted_texts(&h).contains(&"Blur & Sharpen".to_owned()),
        "it is still open"
    );
}

/// The switches of a layer that are on have a mark in its right-click menu, as in the menu bar.
#[test]
fn the_right_click_menu_of_a_layer_marks_the_switches_that_are_on() {
    let mut h = gui_with(Gui::with_app(crate::app_builder().build()));
    new_comp(&mut h);
    new_solid(&mut h);
    let name = h.state().layer_names()[0].clone();
    let marked = |h: &mut Ui, title: &str| {
        use egui_kittest::kittest::NodeT as _;
        let row = layer_row(h, &name);
        right_click(h, row);
        let in_switches = ["Motion Blur", "Shy"].contains(&title);
        if in_switches {
            let all = find_texts(h, |t| t == "Switches");
            click_at(h, all.last().unwrap().center());
            settle(h);
        }
        let (on, at) = {
            let all = h.query_all_by_role_and_label(egui::accesskit::Role::Button, title);
            let line = all.last().unwrap_or_else(|| panic!("no {title}"));
            let state = line.accesskit_node().toggled();
            let on = state == Some(egui::accesskit::Toggled::True);
            (on, line.rect().center())
        };
        // The line is chosen: the switch is the other way from now on.
        click_at(h, at);
        settle(h);
        on
    };
    for title in ["Guide Layer", "3D Layer", "Motion Blur"] {
        let seen = [(); 3].map(|()| marked(&mut h, title));
        assert_eq!(seen, [false, true, false], "{title}");
    }
}

/// #750: in a small window (down to 640×360 points, a 1000×700 window at
/// 150 % on Windows) the timeline's layer rows can be seen: directly, or by
/// scrolling a panel too short for its header.
#[test]
fn small_windows_show_and_scroll_the_timeline_rows() {
    for size in [
        egui::vec2(1280.0, 800.0),
        egui::vec2(1000.0, 700.0),
        egui::vec2(853.0, 500.0),
        egui::vec2(640.0, 360.0),
    ] {
        let mut h = gui_sized(Gui::new(), size);
        comp_with(&mut h, &["motion.layer.new.null"; 6]);
        settle(&mut h);
        let tab = h
            .query_all_by_label("Timeline Comp 1")
            .next()
            .expect("timeline tab")
            .rect();
        let names = h.state().layer_names();
        let in_timeline = |h: &Ui| {
            names
                .iter()
                .filter(|n| {
                    find_texts(h, |t| t == n.as_str())
                        .iter()
                        .any(|r| r.top() > tab.bottom())
                })
                .count()
        };
        // Wheel down over the panel (a short one scrolls as a whole).
        let over = tab.center() + egui::vec2(0.0, 30.0);
        send(&mut h, Event::PointerMoved(over));
        for _ in 0..6 {
            send(
                &mut h,
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -40.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                },
            );
            settle(&mut h);
        }
        let shown = in_timeline(&h);
        eprintln!("{size:?}: {shown} of {} rows", names.len());
        assert!(
            shown > 0,
            "{size:?}: no layer row in {:?}",
            painted_texts(&h)
        );
    }
}

/// A number typed over in the Timeline is one step to undo, however the keys fall into
/// frames (a slow machine takes all of them in one).
#[test]
fn a_typed_number_is_one_undo_step() {
    let mut h = comp_with_solid();
    let layer = h.state().layers()[0].clone();
    key(&mut h, Modifiers::NONE, Key::T);
    let opacity = |h: &Ui| {
        let spec = bae_motion::query::attr_spec(h.state().stage(), &layer, "transform:opacity");
        spec.and_then(|a| a.value.clone())
    };
    let before = opacity(&h);
    let open = |h: &mut Ui| {
        let number = h.get_by(|n| {
            n.role() == egui::accesskit::Role::SpinButton
                && n.label().is_some_and(|l| l.ends_with("· Opacity"))
        });
        let at = number.rect().center();
        click_at(h, at);
    };
    for together in [0, 1, 2, 3] {
        open(&mut h);
        let mut events: Vec<Event> = key_events(Modifiers::COMMAND, Key::A).into();
        for c in ["3", "7"] {
            events.push(Event::Text(c.into()));
        }
        events.extend(key_events(Modifiers::NONE, Key::Enter));
        match together {
            0 => events.into_iter().for_each(|e| send(&mut h, e)),
            1 => send_batch(&mut h, events),
            2 => {
                let rest = events.split_off(4);
                send_batch(&mut h, events);
                send_batch(&mut h, rest);
            }
            _ => {
                let rest = events.split_off(events.len() - 3);
                send_batch(&mut h, events);
                send_batch(&mut h, rest);
            }
        }
        settle(&mut h);
        assert_eq!(
            opacity(&h),
            Some(bae_model::Value::Float(37.0)),
            "{together}"
        );
        key(&mut h, Modifiers::COMMAND, Key::Z);
        assert_eq!(opacity(&h), before, "{together}");
    }
    // Given up, nothing is written.
    open(&mut h);
    type_text(&mut h, "5");
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(opacity(&h), before, "given up");
}

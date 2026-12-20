//! Accessibility "press" and "focus" act as a click does (VoiceOver,
//! Narrator, automation): a field takes the keyboard, text being edited in
//! the viewer stops taking keys, and the panel pressed in becomes the active
//! one.
use super::*;
use bae_model::Value;
use bae_motion::query;
use egui::accesskit::Action;
use egui_kittest::kittest::Queryable as _;

fn canvas(h: &Ui) -> Rect {
    h.root()
        .query_all_by_label("Composition")
        .map(|n| n.rect())
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("composition viewer")
}

fn document(h: &Ui, layer: &PrimPath) -> bae_model::TextDocument {
    let Some(Value::TextDocument(doc)) = query::sample_attr(
        h.state().stage(),
        layer,
        "text:source",
        bae_model::Time::ZERO,
    ) else {
        panic!("expected Source Text")
    };
    *doc
}

/// Whether the viewer's text being edited has the keyboard.
fn text_has_keyboard(h: &Ui) -> bool {
    h.ctx
        .memory(|m| m.focused() == Some(egui::Id::new("bae.viewer.type_tool")))
}

/// Text "Hello" being edited in the viewer with "lo" selected. With
/// `cmd_click`, a Cmd-click on the text first: the Type tool moves the layer
/// and editing goes on (the press that left the keyboard held, #1180).
fn editing_hello(cmd_click: bool) -> (Ui, PrimPath) {
    let mut h = gui();
    comp_with(&mut h, &[]);
    to_front(&mut h, "character");
    key(&mut h, Modifiers::COMMAND, Key::T);
    let at = canvas(&h).center();
    click_at(&mut h, at);
    type_text(&mut h, "Hello");
    key(&mut h, Modifiers::COMMAND, Key::Enter);
    let layer = h.state().layers()[0].clone();
    assert_eq!(document(&h, &layer).text, "Hello");
    // Edit it again: a click on the text, then "lo" selected from the end.
    let on_text = at + egui::vec2(10.0, -10.0);
    click_at(&mut h, on_text);
    if cmd_click {
        pause(&mut h);
        click_at_mods(&mut h, on_text, Modifiers::COMMAND);
    }
    key(&mut h, Modifiers::NONE, Key::End);
    for _ in 0..2 {
        press(&mut h, Modifiers::SHIFT, Key::ArrowLeft);
    }
    settle(&mut h);
    assert!(text_has_keyboard(&h), "editing");
    (h, layer)
}

/// An accessibility action on the `nth` widget labelled `label`, then a few
/// frames.
fn act(h: &mut Ui, label: &str, nth: usize, action: Action) {
    let node = h
        .root()
        .query_all_by_label(label)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {label:?} #{nth}"));
    match action {
        Action::Focus => node.focus(),
        _ => node.click_accesskit(),
    }
    settle(h);
}

/// The issue's steps: a press (or focus) on a font size field, "144",
/// Return. The size goes to the characters selected in the viewer; the text
/// keeps what it had. The Properties panel's field and the Character panel's.
#[test]
fn a_press_or_focus_on_a_font_size_field_takes_the_keyboard() {
    let label = bae_ui::tr("Set the font size");
    for cmd_click in [false, true] {
        for action in [Action::Click, Action::Focus] {
            let (h, _) = editing_hello(cmd_click);
            let fields = h.root().query_all_by_label(label).count();
            assert!(fields >= 2, "the Properties and the Character panel's");
            drop(h);
            for i in 0..fields {
                let what = format!("field {i}, {action:?}, Cmd-click first {cmd_click}");
                let (mut h, layer) = editing_hello(cmd_click);
                let before = document(&h, &layer).style.font_size;
                act(&mut h, label, i, action);
                assert!(
                    !text_has_keyboard(&h),
                    "{what}: the text let the keyboard go"
                );
                type_text(&mut h, "144");
                key(&mut h, Modifiers::NONE, Key::Enter);
                settle(&mut h);
                let doc = document(&h, &layer);
                assert_eq!(doc.text, "Hello", "{what}: the text took no keys");
                assert_eq!(
                    doc.style_at(3).font_size,
                    144.0,
                    "{what}: “lo” got the size"
                );
                assert_eq!(
                    doc.style_at(0).font_size,
                    before,
                    "{what}: “Hel” kept its size"
                );
            }
        }
    }
}

/// A press on a search field gives it the keyboard.
#[test]
fn a_press_on_a_search_field_takes_the_keyboard() {
    let (mut h, layer) = editing_hello(true);
    let search = bae_ui::tr("Search");
    act(&mut h, search, 0, Action::Click);
    type_text(&mut h, "Hel");
    let value = h.root().query_all_by_label(search).next().unwrap().value();
    assert_eq!(value.as_deref(), Some("Hel"));
    assert!(!text_has_keyboard(&h));
    assert_eq!(document(&h, &layer).text, "Hello");
}

/// A press on a dropdown ends the text editing, as a click on it does.
#[test]
fn a_press_on_a_dropdown_ends_text_editing() {
    let (mut h, layer) = editing_hello(true);
    act(&mut h, bae_ui::tr("Set the font family"), 0, Action::Click);
    assert!(!text_has_keyboard(&h));
    key(&mut h, Modifiers::NONE, Key::Escape);
    type_text(&mut h, "x");
    assert_eq!(document(&h, &layer).text, "Hello");
}

/// A press on a layer in the Timeline makes the Timeline the active panel, as
/// a click does: Return renames the layer in its inline field, which has the
/// keyboard.
#[test]
fn a_press_on_a_timeline_layer_lets_return_rename_it() {
    let (mut h, layer) = editing_hello(true);
    let row = bae_ui::a11y::layer(Some(1), "Hello");
    act(&mut h, &row, 0, Action::Click);
    assert!(!text_has_keyboard(&h));
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.ctx.text_edit_focused(), "the name field has the keyboard");
    type_text(&mut h, "Title");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().name(&layer), "Title");
    assert_eq!(document(&h, &layer).text, "Hello");
}

/// Focus on the Timeline's current time opens it for typing.
#[test]
fn focus_on_the_current_time_opens_it_for_typing() {
    let (mut h, layer) = editing_hello(true);
    act(&mut h, bae_ui::tr("Current Time"), 0, Action::Focus);
    assert!(h.ctx.text_edit_focused(), "the time field has the keyboard");
    type_text(&mut h, "12");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_ne!(h.state().now(), bae_model::Time::ZERO);
    assert_eq!(document(&h, &layer).text, "Hello");
}

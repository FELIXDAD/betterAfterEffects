//! Preview shortcuts and contextual properties through the application's workbench.

use super::*;
use egui_kittest::kittest::Queryable as _;

#[test]
fn preview_shortcuts_use_their_profiles_and_restore_the_workspace() {
    let mut h = gui();
    new_comp(&mut h);
    h.state_mut().dispatch(Invocation::with_params(
        "motion.view.view_layout",
        serde_json::json!({ "views": 4 }),
    ));
    to_front(&mut h, "preview");
    h.state_mut().dispatch(Invocation::new(ids::MAXIMIZE_FRAME));
    settle(&mut h);
    let toggle = h.get_by_label("Full Screen").rect();
    click_at(&mut h, toggle.center());
    key(&mut h, Modifiers::NONE, Key::Space);
    let session = h.state().session();
    assert!(session.lock().fullscreen_preview());
    let picture = h
        .get_by_role_and_label(egui::accesskit::Role::Image, "Composition")
        .rect();
    assert!((picture.width() - SIZE[0]).abs() <= 1.0, "{picture:?}");
    assert!((picture.height() - SIZE[1]).abs() <= 1.0, "{picture:?}");
    assert!(find_text(&h, "Full Screen").is_none());
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!session.lock().is_playing());
    assert!(h.query_by_label("Full Screen").is_some());
    let pad = bae_ui::keymap::NUMPAD
        .iter()
        .find(|(name, ..)| *name == "Pad0")
        .unwrap()
        .1;
    key(&mut h, Modifiers::SHIFT, pad);
    {
        let s = session.lock();
        assert!(s.is_playing());
        assert!(s.preview_options().cache_before);
        assert_eq!(s.preview_options().skip, 1);
        assert!(!s.fullscreen_preview());
    }
    key(&mut h, Modifiers::SHIFT, pad);
    assert!(!session.lock().is_playing());
    key(&mut h, Modifiers::NONE, pad);
    assert_eq!(session.lock().preview_options().skip, 0);
    assert!(session.lock().is_playing());
}

/// The Preview panel's frame rate takes any rate a composition can have,
/// 1 to 999 fps, without asking above 240 fps (Composition Settings asks);
/// the presets menu's first item goes back to Auto (the composition's rate).
#[test]
fn preview_frame_rate_is_typed_up_to_999_fps() {
    use egui::accesskit::Role;
    let mut h = gui();
    new_comp(&mut h);
    to_front(&mut h, "preview");
    h.state_mut().dispatch(Invocation::new(ids::MAXIMIZE_FRAME));
    settle(&mut h);
    let fps = |h: &Ui| h.state().session().lock().preview_options().fps;
    let type_rate = |h: &mut Ui, text: &str| {
        let field = h
            .get_by_role_and_label(Role::TextInput, "Frame Rate")
            .rect();
        click_at(h, field.center());
        key(h, Modifiers::COMMAND, Key::A);
        type_text(h, text);
        key(h, Modifiers::NONE, Key::Enter);
    };
    assert_eq!(fps(&h), None);
    type_rate(&mut h, "500");
    assert_eq!(fps(&h), Some(500.0));
    assert!(!dialog_open(&h), "500 fps asked a question");
    type_rate(&mut h, "999");
    assert_eq!(fps(&h), Some(999.0));
    type_rate(&mut h, "1000");
    assert_eq!(fps(&h), Some(999.0), "1000 fps was taken");
    type_rate(&mut h, "0");
    assert_eq!(fps(&h), Some(999.0), "0 fps was taken");
    let presets = h.get_by_label("Frame Rate Presets").rect();
    click_at(&mut h, presets.center());
    let auto = h.get_by_label("(30.00)").rect();
    click_at(&mut h, auto.center());
    assert_eq!(fps(&h), None);
}

/// AE 26: a shape layer's groups in Layer Contents; picking one shows its
/// Shape Properties (no "Quick Actions").
#[test]
fn shape_properties_follow_the_group_picked_in_layer_contents() {
    let mut h = gui();
    comp_with(&mut h, &["shape:rect"]);
    to_front(&mut h, "properties");
    assert!(find_text(&h, "Quick Actions").is_none());
    assert!(find_text(&h, "Layer Contents").is_some());
    assert!(find_texts(&h, |t| t.contains("Roundness")).is_empty());
    let row = h.get_by_label("Rectangle 1").rect();
    click_at(&mut h, row.center());
    assert!(find_text(&h, "Shape Properties").is_some());
    assert!(!find_texts(&h, |t| t.contains("Roundness")).is_empty());
    assert_eq!(h.state().session().lock().selected_groups.len(), 1);
}

#[test]
fn properties_font_size_previews_before_committing_the_drag() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.text"]);
    let session = h.state().session();
    let layer = session.lock().selected_layers[0].clone();
    h.state_mut().dispatch(Invocation::with_params(
        "text.set_text",
        serde_json::json!({"layer":layer,"text":"Title","time":0}),
    ));
    to_front(&mut h, "properties");
    h.state_mut().dispatch(Invocation::new(ids::MAXIMIZE_FRAME));
    settle(&mut h);
    let at = h
        .query_by(|n| {
            n.role() == egui::accesskit::Role::SpinButton
                && n.label().as_deref() == Some("Set the font size")
        })
        .unwrap()
        .rect()
        .center();
    let stored = |h: &Ui| {
        let view = h.state().stage().prim(&layer).unwrap();
        let Some(bae_model::Value::TextDocument(doc)) =
            bae_motion::query::static_value(&view, "text:source")
        else {
            panic!("missing text document");
        };
        doc.style_at(0).font_size
    };
    let before = stored(&h);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    let end = at + egui::vec2(28.0, 0.0);
    send(&mut h, Event::PointerMoved(at));
    send(&mut h, button(at, true));
    send(&mut h, Event::PointerMoved(end));
    settle(&mut h);
    let live = {
        let s = session.lock();
        let Some(bae_model::Value::TextDocument(doc)) = s
            .scrub
            .as_ref()
            .and_then(|v| v.value_for(&layer, "text:source"))
        else {
            panic!("the viewer did not receive the live edit");
        };
        doc.style_at(0).font_size
    };
    assert!(live > before);
    assert_eq!(stored(&h), before);
    send(&mut h, button(end, false));
    settle(&mut h);
    assert_eq!(stored(&h), live);
}

/// #745: Space plays and stops without moving the focus off the Timeline, so
/// its own keys ([ ] Delete, markers) keep working (AE).
#[test]
fn space_playback_keeps_the_timeline_focused() {
    let mut h = gui();
    new_comp(&mut h);
    to_front(&mut h, "timeline");
    settle(&mut h);
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("timeline")
    );
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(h.state().session().lock().is_playing());
    key(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("timeline")
    );
}

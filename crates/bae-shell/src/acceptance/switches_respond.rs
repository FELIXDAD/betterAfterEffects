//! Layer switches and text editing always answer (user feedback 7): a click
//! on a switch switches it, a click with the Type tool or a double-click on a
//! text layer edits its text, or the status bar says why not. While playing,
//! right after playing, while a project opens, while the project is shared
//! and with a UI pass so slow that a whole click arrives in one.

use bae_ui_motion::tools::{SharedTools, Tool};
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use super::*;

fn run(h: &mut Ui, id: &str, params: serde_json::Value) {
    h.state_mut().dispatch(Invocation::with_params(id, params));
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// How a click reaches the app.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// Every event in a UI pass of its own (an idle app).
    Spread,
    /// The pass before took longer than the click: all of it in one pass.
    OnePass,
    /// The same, and the pointer went on to somewhere else meanwhile.
    MovedOn,
}

const EVERY_WAY: [How; 3] = [How::Spread, How::OnePass, How::MovedOn];

fn click(h: &mut Ui, pos: Pos2, how: How) {
    pause(h);
    match how {
        How::Spread => click_at(h, pos),
        How::OnePass | How::MovedOn => {
            let mut events = vec![
                Event::PointerMoved(pos),
                button(pos, true),
                button(pos, false),
            ];
            if how == How::MovedOn {
                events.push(Event::PointerMoved(pos + egui::vec2(140.0, 60.0)));
            }
            send_batch(h, events);
            settle(h);
        }
    }
}

/// A comp with a solid "A" and a text layer "Title" in its middle.
fn scene(h: &mut Ui) -> (PrimPath, PrimPath) {
    run(
        h,
        "comp.create",
        json!({"name": "Main", "width": 1920, "height": 1080}),
    );
    settle(h);
    let main = bae_motion::query::comps(h.state().stage())[0].clone();
    h.state().session().lock().open_comp(&main);
    run(
        h,
        "layer.create",
        json!({"comp": main, "kind": "solid", "name": "A", "size": [200, 200],
               "position": [300.0, 300.0]}),
    );
    run(
        h,
        "layer.create",
        json!({"comp": main, "kind": "text", "name": "Title", "text": "HELLO", "font_size": 200.0,
               "position": [700.0, 600.0]}),
    );
    settle(h);
    let by = |name: &str| {
        let layers = h.state().layers();
        layers
            .iter()
            .find(|l| h.state().name(l) == name)
            .cloned()
            .unwrap()
    };
    (by("A"), by("Title"))
}

fn switch(h: &Ui, layer: &str, name: &str) -> Pos2 {
    let label = format!(" “{layer}” · {name}");
    h.query_by(|n| n.label().is_some_and(|l| l.ends_with(&label)))
        .unwrap_or_else(|| panic!("no switch “{label}”"))
        .rect()
        .center()
}

fn on(h: &Ui, layer: &PrimPath, attr: &str) -> bool {
    h.state()
        .stage()
        .prim(layer)
        .and_then(|v| bae_motion::query::static_value(&v, attr))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// The Timeline's switches of layer "A", each by its name and attribute. (With
/// the eye off there is no Solo.)
const SWITCHES: [(&str, &str); 4] = [
    ("Solo", "solo"),
    ("Video", "enabled"),
    ("Lock", "locked"),
    ("Shy", "shy"),
];

/// Clicks every switch twice: on, off.
fn every_switch_answers(h: &mut Ui, layer: &PrimPath, how: How, when: &str) {
    for (name, attr) in SWITCHES {
        for _ in 0..2 {
            let before = on(h, layer, attr);
            let at = switch(h, "A", name);
            click(h, at, how);
            assert_eq!(
                on(h, layer, attr),
                !before,
                "{when}, {how:?}: a click on “{name}” did nothing"
            );
        }
    }
}

/// Where comp pixel `(x, y)` is in the fitted viewer.
fn screen(h: &Ui, x: f32, y: f32) -> Pos2 {
    let area = h
        .root()
        .query_all_by_label("Composition")
        .map(|n| n.rect())
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("composition viewer");
    let fit = ((area.width() - 8.0) / 1920.0)
        .min((area.height() - 8.0) / 1080.0)
        .min(1.0 / h.ctx.pixels_per_point());
    area.center() + egui::vec2(x - 960.0, y - 540.0) * fit
}

fn tool(h: &mut Ui, tool: Tool) {
    let tools = h.state().app.resource::<SharedTools>().cloned();
    tools.expect("tools resource").lock().set(tool);
    settle(h);
}

fn source_text(h: &Ui, layer: &PrimPath) -> String {
    let value = bae_motion::query::sample_attr(
        h.state().stage(),
        layer,
        bae_motion::text::SOURCE,
        bae_model::Time::ZERO,
    );
    match value {
        Some(bae_model::Value::TextDocument(d)) => d.text.clone(),
        other => panic!("no text: {other:?}"),
    }
}

/// The Type tool's click on the text edits it: what is typed lands in it.
fn text_edits(h: &mut Ui, text: &PrimPath, how: How, when: &str) {
    let before = source_text(h, text);
    let layers = h.state().layers().len();
    tool(h, Tool::TypeHorizontal);
    let at = screen(h, 760.0, 560.0);
    click(h, at, how);
    type_text(h, "x");
    key(h, Modifiers::COMMAND, Key::Enter);
    tool(h, Tool::Selection);
    assert_eq!(
        h.state().layers().len(),
        layers,
        "{when}, {how:?}: the click made a new text layer"
    );
    assert_ne!(
        source_text(h, text),
        before,
        "{when}, {how:?}: the Type tool's click did not edit the text"
    );
}

/// A UI pass longer than a click (a heavy comp playing, a large project
/// arriving from the others) gets its press and its release together.
#[test]
fn a_switch_answers_a_click_within_one_slow_pass() {
    let mut h = gui();
    let (solid, _) = scene(&mut h);
    for how in EVERY_WAY {
        every_switch_answers(&mut h, &solid, how, "idle");
    }
}

#[test]
fn the_type_tool_answers_a_click_within_one_slow_pass() {
    let mut h = gui();
    let (_, text) = scene(&mut h);
    for how in EVERY_WAY {
        text_edits(&mut h, &text, how, "idle");
    }
}

/// Windows: a CEP panel's page keeps the keyboard after a click in it, so
/// the window has none when a switch is clicked. (The shell then takes it
/// back, `CepViews::give_back_keyboard`; the click counts either way.)
#[test]
fn switches_answer_in_a_window_without_the_keyboard() {
    let mut h = gui();
    let (solid, _) = scene(&mut h);
    send(&mut h, Event::WindowFocused(false));
    h.input_mut().focused = false;
    for how in EVERY_WAY {
        every_switch_answers(&mut h, &solid, how, "without the keyboard");
        assert!(!h.ctx.input(|i| i.focused));
    }
    // Leaving the window in the middle of a stroke still cancels it.
    let at = switch(&h, "A", "Lock");
    send(&mut h, Event::PointerMoved(at));
    send(&mut h, button(at, true));
    send(&mut h, Event::WindowFocused(false));
    send(&mut h, button(at, false));
    settle(&mut h);
    assert!(!on(&h, &solid, "locked"));
}

fn play(h: &mut Ui) {
    if !h.state().is_playing() {
        press(h, Modifiers::NONE, Key::Space);
        // Until it runs: the first frames are on screen.
        for _ in 0..20 {
            frame(h);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    assert!(h.state().is_playing(), "Space did not play");
}

/// With the GPU viewer, which has no tools of its own while it plays.
#[test]
fn switches_and_text_answer_while_playing_and_right_after() {
    let mut gui = Gui::new();
    if !gui.with_gpu() {
        eprintln!("no GPU: skipped");
        return;
    }
    let mut h = gui_with(gui);
    let (solid, text) = scene(&mut h);
    for how in EVERY_WAY {
        for (name, attr) in SWITCHES {
            for _ in 0..2 {
                play(&mut h);
                let before = on(&h, &solid, attr);
                let at = switch(&h, "A", name);
                click(&mut h, at, how);
                assert_eq!(
                    on(&h, &solid, attr),
                    !before,
                    "playing, {how:?}: a click on “{name}” did nothing"
                );
                assert!(h.state().is_playing(), "a switch does not stop playing");
            }
        }
        play(&mut h);
        text_edits(&mut h, &text, how, "playing");
        assert!(!h.state().is_playing(), "a click in the viewer stops");
        // Space and the click together: stopped, then switched.
        play(&mut h);
        let before = on(&h, &solid, "locked");
        let at = switch(&h, "A", "Lock");
        let mut events = key_events(Modifiers::NONE, Key::Space).to_vec();
        events.extend([Event::PointerMoved(at), button(at, true), button(at, false)]);
        send_batch(&mut h, events);
        settle(&mut h);
        assert!(!h.state().is_playing());
        assert_eq!(on(&h, &solid, "locked"), !before, "right after playing");
        let at = switch(&h, "A", "Lock");
        click(&mut h, at, how);
    }
    // The Timeline's double-click on the text layer, playing.
    play(&mut h);
    let row = find_text(&h, "Title").expect("the text layer's row");
    double_click_at(&mut h, row.center());
    type_text(&mut h, "BYE");
    key(&mut h, Modifiers::COMMAND, Key::Enter);
    assert_eq!(source_text(&h, &text), "BYE", "all of it was selected");
}

/// A project that just opened: its first frames are still being made.
#[test]
fn switches_and_text_answer_in_a_project_that_just_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Opened.bae");
    {
        let mut h = gui();
        scene(&mut h);
        h.state_mut().doc.save_as(&path).unwrap();
    }
    for how in EVERY_WAY {
        let mut gui = Gui::new();
        gui.with_gpu();
        let mut h = gui_with(gui);
        h.state_mut().dispatch(Invocation::with_params(
            ids::OPEN_PROJECT,
            json!({ "path": path }),
        ));
        frame(&mut h);
        let main = bae_motion::query::comps(h.state().stage())[0].clone();
        h.state().session().lock().open_comp(&main);
        frame(&mut h);
        frame(&mut h);
        let layer = |name: &str| {
            let layers = h.state().layers();
            let found = layers.iter().find(|l| h.state().name(l) == name);
            found.cloned().unwrap()
        };
        let (solid, text) = (layer("A"), layer("Title"));
        let at = switch(&h, "A", "Video");
        match how {
            How::Spread => click_at(&mut h, at),
            _ => send_batch(
                &mut h,
                vec![Event::PointerMoved(at), button(at, true), button(at, false)],
            ),
        }
        settle(&mut h);
        assert!(!on(&h, &solid, "enabled"), "just opened, {how:?}");
        text_edits(&mut h, &text, how, "just opened");
    }
}

/// Shared through a folder, someone else editing the same layers all the
/// while: every click still switches, and stays that way for both.
#[test]
fn switches_answer_while_the_project_is_shared() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let mut h = gui();
    let (solid, text) = scene(&mut h);
    let client = |name: &str| bae_sync::ClientId::new(name).unwrap();
    let mut other = Document::new(None);
    other.add_module_commands(&h.state().app);
    {
        let doc = &mut h.state_mut().doc;
        doc.save_as(&path).unwrap();
        doc.share(client("alice"), wake.clone()).unwrap();
    }
    other.open(&path).unwrap();
    other.share(client("bob"), wake).unwrap();
    let online = |doc: &Document| {
        let link = doc.sharing().and_then(|s| s.connection());
        link.is_some_and(|c| c.is_online())
    };
    let is_on = |doc: &Document, attr: &str| {
        let view = doc.stage().prim(&solid);
        view.and_then(|v| bae_motion::query::static_value(&v, attr))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    let until = |h: &mut Ui,
                 other: &mut Document,
                 what: &str,
                 done: &dyn Fn(&Document, &Document) -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !done(&h.state().doc, other) {
            assert!(std::time::Instant::now() < end, "never: {what}");
            h.state_mut().doc.pump_sync();
            other.pump_sync();
            frame(h);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    until(&mut h, &mut other, "both online", &|a, b| {
        online(a) && online(b)
    });
    for (round, how) in EVERY_WAY.into_iter().enumerate() {
        for (name, attr) in SWITCHES {
            // The other one moves the layer meanwhile.
            let moved = Invocation::with_params(
                "attr.set",
                json!({"path": text, "attr": "transform:opacity",
                       "value": {"type": "float", "value": 40.0 + round as f64}}),
            );
            other.run(&moved);
            other.pump_sync();
            let before = on(&h, &solid, attr);
            let at = switch(&h, "A", name);
            click(&mut h, at, how);
            h.state_mut().doc.pump_sync();
            assert_eq!(on(&h, &solid, attr), !before, "shared, {how:?}: “{name}”");
            until(&mut h, &mut other, "the other sees the switch", &|a, b| {
                is_on(a, attr) != before && is_on(b, attr) != before
            });
        }
        // Back to unlocked, for the text.
        for attr in ["locked", "enabled", "solo", "shy"] {
            let value = json!({"type": "bool", "value": attr == "enabled"});
            run(
                &mut h,
                "layer.set_attr",
                json!({"layers": [solid], "attr": attr, "value": value}),
            );
        }
        text_edits(&mut h, &text, how, "shared");
    }
    h.state_mut().doc.stop_sharing();
    other.stop_sharing();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    h.state_mut().doc.wait_own_link(end);
    other.wait_own_link(end);
}

fn notice(h: &Ui) -> &str {
    &h.state().status.notice
}

/// What cannot change says why: a locked layer, a project that may only be
/// read, a value a colleague's stronger layer holds (every time, not only
/// the first).
#[test]
fn a_click_that_changes_nothing_says_why() {
    let mut h = gui();
    let (solid, text) = scene(&mut h);
    let locked = "Layer “A” is locked. Unlock it first.";
    let set = |h: &mut Ui, layer: &PrimPath, attr: &str, value: bool| {
        run(
            h,
            "layer.set_attr",
            json!({"layers": [layer], "attr": attr, "value": {"type": "bool", "value": value}}),
        );
        settle(h);
    };
    set(&mut h, &solid, "locked", true);
    for how in EVERY_WAY {
        h.state_mut().status.notice.clear();
        let at = switch(&h, "A", "3D Layer");
        click(&mut h, at, how);
        assert!(!on(&h, &solid, "three_d"));
        assert_eq!(notice(&h), locked, "{how:?}");
    }
    // Text: double-clicked in the Timeline.
    set(&mut h, &text, "locked", true);
    let row = find_text(&h, "Title").expect("the text layer's row");
    double_click_at(&mut h, row.center());
    assert_eq!(notice(&h), "Layer “Title” is locked. Unlock it first.");
    assert!(!h.ctx.egui_wants_keyboard_input());
    set(&mut h, &text, "locked", false);
    set(&mut h, &solid, "locked", false);

    // Hidden under a stronger layer that is not an agent's.
    run(
        &mut h,
        "sublayer.create",
        json!({"id": "anim/bob", "index": 0}),
    );
    run(
        &mut h,
        "sublayer.set_edit_target",
        json!({"id": "anim/bob"}),
    );
    set(&mut h, &solid, "shy", true);
    run(&mut h, "sublayer.set_edit_target", json!({"id": "root"}));
    settle(&mut h);
    for _ in 0..3 {
        h.state_mut().status.notice.clear();
        let at = switch(&h, "A", "Shy");
        click(&mut h, at, How::Spread);
        assert!(on(&h, &solid, "shy"), "the stronger layer's value shows");
        assert!(notice(&h).contains("anim/bob"), "{:?}", notice(&h));
    }

    // A shared project this user may only read.
    let read_only = h.state().app.resource::<bae_ui::ProjectReadOnly>().cloned();
    read_only.expect("the shell's resource").set(true);
    settle(&mut h);
    for how in EVERY_WAY {
        for name in ["Video", "Lock", "Motion Blur"] {
            h.state_mut().status.notice.clear();
            let at = switch(&h, "A", name);
            click(&mut h, at, how);
            assert_eq!(notice(&h), bae_ui::read_only::READ_ONLY, "{name}, {how:?}");
        }
        h.state_mut().status.notice.clear();
        tool(&mut h, Tool::TypeHorizontal);
        let at = screen(&h, 760.0, 560.0);
        click(&mut h, at, how);
        tool(&mut h, Tool::Selection);
        assert_eq!(
            notice(&h),
            bae_ui::read_only::READ_ONLY,
            "the Type tool, {how:?}"
        );
    }
    assert!(on(&h, &solid, "enabled") && !on(&h, &solid, "locked"));
}

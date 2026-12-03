//! Clicks in the Composition viewer docked in the Default workspace (not
//! maximized), at the display scales of Retina and Windows (125 %, 150 %):
//! a click selects the layer under the pointer, a click on nothing deselects,
//! a double-click on a pre-comp opens it whether or not it was selected.
//! Also with the pointer moving a little between press and release, and with
//! press and release arriving in the same frame (a busy frame).

use bae_motion::query;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use super::*;

/// The comp: 3840 × 2160, fitted in the viewer.
const W: f64 = 3840.0;
const H: f64 = 2160.0;

struct Scene {
    pre: PrimPath,
    precomp: PrimPath,
    solid: PrimPath,
}

fn run(h: &mut Ui, id: &str, params: serde_json::Value) {
    h.state_mut().dispatch(Invocation::with_params(id, params));
}

/// A 4K comp with a pre-comp layer in the middle, a solid at the top left
/// and `more` small solids along the right edge (a long Timeline).
fn scene(h: &mut Ui, more: usize) -> Scene {
    run(
        h,
        "comp.create",
        json!({"name": "Pre", "width": 1920, "height": 1080}),
    );
    run(
        h,
        "comp.create",
        json!({"name": "Main", "width": 3840, "height": 2160}),
    );
    settle(h);
    let comps = query::comps(h.state().stage());
    let find = |h: &Ui, name: &str| {
        comps
            .iter()
            .find(|c| query::display_name_of(h.state().stage(), c) == name)
            .cloned()
            .unwrap()
    };
    let (pre, main) = (find(h, "Pre"), find(h, "Main"));
    h.state().session().lock().open_comp(&main);
    settle(h);
    for i in 0..more {
        run(
            h,
            "layer.create",
            json!({"comp": main, "kind": "solid", "name": format!("M{i}"), "size": [100, 100],
                   "position": [3700.0, 100.0 + i as f64 * 20.0]}),
        );
    }
    run(
        h,
        "layer.create",
        json!({"comp": main, "kind": "pre_comp", "source": pre, "position": [1920.0, 1080.0]}),
    );
    run(
        h,
        "layer.create",
        json!({"comp": main, "kind": "solid", "name": "A", "size": [400, 400],
               "position": [400.0, 400.0]}),
    );
    settle(h);
    let layers = h.state().layers();
    let by = |name: &str| {
        layers
            .iter()
            .find(|l| h.state().name(l) == name)
            .cloned()
            .unwrap()
    };
    let scene = Scene {
        precomp: by("Pre"),
        solid: by("A"),
        pre,
    };
    h.state().session().lock().selected_layers.clear();
    settle(h);
    scene
}

/// Where comp pixel `(x, y)` is on screen: the comp is fitted in the
/// viewer's picture area, 4 pt in, centred (at most 100 %).
fn screen(h: &Ui, x: f64, y: f64) -> Pos2 {
    let area = h
        .root()
        .query_all_by_label("Composition")
        .map(|n| n.rect())
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("composition viewer");
    let ppp = h.ctx.pixels_per_point();
    let fit = ((area.width() - 8.0) / W as f32)
        .min((area.height() - 8.0) / H as f32)
        .min(1.0 / ppp);
    area.center() + egui::vec2((x - W / 2.0) as f32, (y - H / 2.0) as f32) * fit
}

#[derive(Clone, Copy, Debug)]
enum How {
    Plain,
    /// The pointer moves 1.8 pt between press and release.
    Jitter,
    /// Press and release in the same frame.
    Batched,
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn click(h: &mut Ui, pos: Pos2, how: How) {
    pause(h);
    match how {
        How::Plain => click_at(h, pos),
        How::Jitter => {
            send(h, Event::PointerMoved(pos));
            send(h, button(pos, true));
            send(h, Event::PointerMoved(pos + egui::vec2(0.7, 0.3)));
            let to = pos + egui::vec2(1.5, 1.0);
            send(h, Event::PointerMoved(to));
            send(h, button(to, false));
            settle(h);
        }
        How::Batched => {
            send(h, Event::PointerMoved(pos));
            send_batch(h, vec![button(pos, true), button(pos, false)]);
            settle(h);
        }
    }
}

fn check(size: egui::Vec2, ppp: f32, how: How, more: usize) {
    let mut h = gui_scaled(Gui::new(), size, ppp);
    let s = scene(&mut h, more);
    let case = format!("{size:?} at {ppp}x, {how:?}, {more} more layers");
    // From another panel: the click also brings the focus to the viewer.
    let project = find_text(&h, "Project").expect("the Project tab");
    click(&mut h, project.center(), how);
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("project")
    );
    let at = screen(&h, 400.0, 400.0);
    click(&mut h, at, how);
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("composition"),
        "{case}"
    );
    assert_eq!(
        h.state().selected_layers(),
        std::slice::from_ref(&s.solid),
        "{case}"
    );
    let at = screen(&h, 3400.0, 1800.0);
    click(&mut h, at, how);
    assert_eq!(
        h.state().selected_layers(),
        [],
        "{case}: a click on nothing"
    );
    let at = screen(&h, 1920.0, 1080.0);
    click(&mut h, at, how);
    assert_eq!(
        h.state().selected_layers(),
        std::slice::from_ref(&s.precomp),
        "{case}"
    );
    // Not selected: a double-click opens it all the same (AE).
    h.state().session().lock().selected_layers.clear();
    settle(&mut h);
    double_click_at(&mut h, at);
    assert_eq!(h.state().active_comp(), Some(s.pre.clone()), "{case}: open");
}

#[test]
fn clicks_in_the_docked_viewer_select_and_open() {
    for (size, ppp) in [
        (egui::vec2(1600.0, 1000.0), 1.0),
        (egui::vec2(1536.0, 816.0), 1.25),
        (egui::vec2(1280.0, 680.0), 1.5),
        (egui::vec2(1440.0, 860.0), 2.0),
    ] {
        check(size, ppp, How::Plain, 0);
    }
}

#[test]
fn clicks_with_a_shaky_pointer_or_a_busy_frame() {
    for ppp in [1.25, 1.5] {
        for how in [How::Jitter, How::Batched] {
            check(egui::vec2(1536.0, 816.0), ppp, how, 40);
        }
    }
}

#[test]
fn timeline_text_double_click_enters_and_the_next_double_click_finishes_the_edit() {
    let mut h = gui();
    comp_with(&mut h, &[]);
    let comp = h.state().active_comp().unwrap();
    h.state_mut().invoke(Invocation::with_params(
        "text.create",
        serde_json::json!({"comp":comp,"name":"Title","text":"Title","position":[100.,200.]}),
    ));
    settle(&mut h);
    let layer = h.state().layers()[0].clone();
    let source = |h: &Ui| {
        let Some(bae_model::Value::TextDocument(doc)) = bae_motion::query::sample_attr(
            h.state().stage(),
            &layer,
            "text:source",
            bae_model::Time::ZERO,
        ) else {
            panic!("missing Source Text")
        };
        doc.text
    };
    let row = bae_ui::a11y::layer(Some(1), "Title");
    let at = h.root().get_by_label(&row).rect().center();
    send(&mut h, Event::PointerMoved(at));
    h.state_mut().invoke(Invocation::new(ids::MAXIMIZE_FRAME));
    settle(&mut h);
    let at = h.root().get_by_label(&row).rect().center();
    send(&mut h, Event::PointerMoved(at));
    for pressed in [true, false, true, false] {
        send(&mut h, button(at, pressed));
    }
    // The viewer has only just been revealed. V already belongs to the
    // editor on the next input pass, even before it first draws its widget.
    let [_, down, up, _] = key_events(Modifiers::NONE, Key::V);
    send_batch(&mut h, vec![down, Event::Text("v".into()), up]);
    assert!(h.ctx.text_edit_focused());
    assert!(h.state().session().lock().opened_layer().is_none());
    let at = h.root().get_by_label(&row).rect().center();
    double_click_at(&mut h, at);
    assert!(
        !h.ctx.text_edit_focused(),
        "click two reopened the old field"
    );
    assert_eq!(source(&h), "Titlev");
    assert_eq!(h.state().layers(), vec![layer.clone()]);
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("timeline")
    );
    let command = Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        ..Modifiers::COMMAND
    };
    key(&mut h, command, Key::Z);
    assert_eq!(source(&h), "Title");
    key(&mut h, command | Modifiers::SHIFT, Key::Z);
    assert_eq!(source(&h), "Titlev");
    double_click_at(&mut h, at);
    assert!(h.ctx.text_edit_focused());
    let preedit = |text: &str| {
        Event::Ime(egui::ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    };
    send(&mut h, preedit("ni"));
    let search = h
        .root()
        .query_all_by_label("Search")
        .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .expect("Project search")
        .rect()
        .center();
    pause(&mut h);
    send(&mut h, Event::PointerMoved(search));
    send_batch(
        &mut h,
        vec![
            preedit(""),
            Event::Ime(egui::ImeEvent::Commit("你".into())),
            button(search, true),
            button(search, false),
        ],
    );
    send(&mut h, button(search, true));
    send(&mut h, button(search, false));
    type_text(&mut h, "filter");
    assert_eq!(source(&h), "Titlev你");
    assert!(
        h.root()
            .query_all_by_label("Search")
            .any(|n| n.value().as_deref() == Some("filter"))
    );
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("project")
    );

    // A different maximized panel can cover the viewer completely. The
    // application can also be in a full-screen viewport while editing.
    h.input_mut()
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .fullscreen = Some(true);
    let at = h.root().get_by_label(&row).rect().center();
    double_click_at(&mut h, at);
    type_text(&mut h, " B");
    send(&mut h, Event::PointerMoved(at));
    h.state_mut().invoke(Invocation::new(ids::MAXIMIZE_FRAME));
    settle(&mut h);
    let blank = h.root().get_by_label(&row).rect().center() + egui::vec2(0., 70.);
    double_click_at(&mut h, blank);
    assert_eq!(source(&h), "Titlev你 B");
    assert!(!h.ctx.text_edit_focused());
    assert_eq!(h.state().layers().len(), 1);
}

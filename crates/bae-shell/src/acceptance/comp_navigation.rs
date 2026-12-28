//! Project and timeline navigation through the actual workbench input routes.

use super::*;
use bae_motion::query;
use egui::{pos2, vec2};
use egui_kittest::kittest::Queryable as _;

fn fixture() -> Ui {
    let mut h = gui();
    for name in ["Parent", "Child", "Other"] {
        h.state_mut().dispatch(Invocation::with_params(
            "comp.create",
            serde_json::json!({"name": name}),
        ));
    }
    settle(&mut h);
    let parent = project_row(&h, "Parent");
    double_click_at(&mut h, parent);
    assert_eq!(h.state().name(&h.state().active_comp().unwrap()), "Parent");
    h
}

fn project_row(h: &Ui, name: &str) -> Pos2 {
    // Project rows are the leftmost copy above the timeline in the Motion workspace.
    find_texts(h, |t| t == name)
        .into_iter()
        .filter(|r| r.center().y < SIZE[1] / 2.0)
        .min_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap_or_else(|| panic!("no project item {name}"))
        .center()
}

fn row(h: &Ui, name: &str) -> Rect {
    let header = timeline_header(h).unwrap();
    find_texts(h, |t| t == name)
        .into_iter()
        .find(|r| r.top() > header.bottom() && r.left() < header.left() + 350.0)
        .unwrap_or_else(|| panic!("no timeline row {name}"))
}

fn drop_item(h: &mut Ui, name: &str, to: Pos2) {
    let source = project_row(h, name);
    drag(h, source, to, Modifiers::NONE);
}

fn button(h: &Ui, name: &str) -> Rect {
    h.query_by(|n| {
        n.role() == egui::accesskit::Role::Button
            && n.toggled().is_none()
            && n.label().as_deref() == Some(name)
    })
    .unwrap_or_else(|| {
        panic!(
            "no button {name}; actions: {:?}",
            h.state()
                .dispatched
                .iter()
                .rev()
                .take(5)
                .collect::<Vec<_>>()
        )
    })
    .rect()
}

fn timeline_tab(h: &Ui, name: &str, selected: bool) -> Rect {
    let label = format!("Timeline {name}");
    let tab = h.get_by(|n| {
        n.role() == egui::accesskit::Role::Button
            && n.label().as_deref() == Some(label.as_str())
            && n.toggled() == Some(selected.into())
    });
    tab.rect()
}

/// #2513: a comp's tab is dragged along the row to another place (AE): before the tab under
/// the pointer, last on what follows the comps. It is the active one then.
#[test]
fn a_comps_tab_is_dragged_along_its_row() {
    let mut h = fixture();
    for name in ["Child", "Other"] {
        let at = project_row(&h, name);
        double_click_at(&mut h, at);
    }
    let order = |h: &Ui| {
        let session = h.state().session();
        let open = session.lock().open_comps.clone();
        let names: Vec<String> = open.iter().map(|c| h.state().name(c)).collect();
        let active = h.state().active_comp().map(|c| h.state().name(&c));
        (names, active.unwrap())
    };
    let of =
        |names: [&str; 3], active: &str| (names.map(str::to_owned).to_vec(), active.to_owned());
    assert_eq!(order(&h), of(["Parent", "Child", "Other"], "Other"));
    let panels = h.state().workspace.open_panels();

    let from = timeline_tab(&h, "Other", true).center();
    let to = timeline_tab(&h, "Parent", false).center();
    drag(&mut h, from, to, Modifiers::NONE);
    settle(&mut h);
    assert_eq!(order(&h), of(["Other", "Parent", "Child"], "Other"));

    // One in the back, onto the tab behind the comps.
    let from = timeline_tab(&h, "Parent", false).center();
    let last = timeline_tab(&h, "Child", false);
    drag(
        &mut h,
        from,
        pos2(last.right() + 6.0, last.center().y),
        Modifiers::NONE,
    );
    settle(&mut h);
    assert_eq!(order(&h), of(["Other", "Child", "Parent"], "Parent"));

    // Onto itself, and onto the next one, before which it is already.
    for name in ["Other", "Child"] {
        let from = timeline_tab(&h, "Other", order(&h).1 == "Other").center();
        let to = timeline_tab(&h, name, order(&h).1 == name).center();
        drag(
            &mut h,
            from + vec2(-4.0, 0.0),
            to + vec2(4.0, 0.0),
            Modifiers::NONE,
        );
        settle(&mut h);
        assert_eq!(order(&h), of(["Other", "Child", "Parent"], "Other"));
    }
    // No panel went anywhere, and it is nothing to undo.
    assert_eq!(h.state().workspace.open_panels(), panels);
    assert!(timeline_header(&h).is_some());
}

/// A nested composition shares the dock strip with its parent and the render queue.
#[test]
fn nested_comps_switch_close_and_reopen_in_one_dock_row() {
    let mut h = gui();
    for name in ["Hub", "Child-19"] {
        h.state_mut().dispatch(Invocation::with_params(
            "comp.create",
            serde_json::json!({"name": name}),
        ));
    }
    settle(&mut h);
    let project_hub = project_row(&h, "Hub");
    double_click_at(&mut h, project_hub);
    let first = timeline_tab(&h, "Hub", true);
    let ruler_top = h.get_by_label("Time Ruler").rect().top();
    let blank = timeline_header(&h).unwrap().center() + vec2(0.0, 80.0);
    drop_item(&mut h, "Child-19", blank);
    let layer = row(&h, "Child-19").center();
    double_click_at(&mut h, layer);
    assert_eq!(
        timeline_tab(&h, "Child-19", true).y_range(),
        first.y_range()
    );
    assert_eq!(h.get_by_label("Time Ruler").rect().top(), ruler_top);
    let hub = timeline_tab(&h, "Hub", false);
    click_at(&mut h, hub.center());
    settle(&mut h);
    assert_eq!(h.state().name(&h.state().active_comp().unwrap()), "Hub");

    let check_row = |h: &Ui| {
        let hub = timeline_tab(h, "Hub", true);
        let child = timeline_tab(h, "Child-19", false);
        assert_eq!(hub.y_range(), child.y_range());
        assert!(hub.right() <= child.left());
        let ruler = h.get_by_label("Time Ruler").rect();
        for name in ["Hub", "Child-19"] {
            let titles = find_texts(h, |t| t == name)
                .into_iter()
                .filter(|r| r.center().y >= hub.top() && r.center().y < ruler.top())
                .collect::<Vec<_>>();
            assert_eq!(
                titles.len(),
                1,
                "{name} between the dock and ruler: {titles:?}"
            );
            assert!(hub.y_range().contains(titles[0].center().y));
        }
    };
    check_row(&h);
    h.set_size(vec2(640.0, 500.0));
    settle(&mut h);
    check_row(&h);
    let at = timeline_tab(&h, "Hub", true).center();
    send(&mut h, Event::PointerMoved(at));
    h.state_mut()
        .dispatch(Invocation::new(bae_ui::action::ids::MAXIMIZE_FRAME));
    settle(&mut h);
    check_row(&h);
    h.state_mut()
        .dispatch(Invocation::new(bae_ui::action::ids::MAXIMIZE_FRAME));
    h.set_size(vec2(1920.0, 1080.0));
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .fullscreen = Some(true);
    settle(&mut h);
    check_row(&h);

    to_front(&mut h, "render_queue");
    let child = timeline_tab(&h, "Child-19", false);
    let queue = h
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button
                && n.label().as_deref() == Some("Render Queue")
                && n.toggled() == Some(true.into())
        })
        .rect();
    assert_eq!(queue.y_range(), child.y_range());
    click_at(&mut h, child.center());
    settle(&mut h);
    timeline_tab(&h, "Child-19", true);
    let close = button(&h, "Timeline Child-19 · Close");
    click_at(&mut h, close.center());
    settle(&mut h);
    assert_eq!(h.state().session().lock().open_comps.len(), 1);
    timeline_tab(&h, "Hub", true);
    let layer = row(&h, "Child-19").center();
    double_click_at(&mut h, layer);
    timeline_tab(&h, "Child-19", true);
    let close = button(&h, "Timeline Hub · Close");
    click_at(&mut h, close.center());
    settle(&mut h);
    timeline_tab(&h, "Child-19", true);
    let close = button(&h, "Timeline Child-19 · Close");
    click_at(&mut h, close.center());
    settle(&mut h);
    assert!(h.state().active_comp().is_none());
    let hub = project_row(&h, "Hub");
    double_click_at(&mut h, hub);
    timeline_tab(&h, "Hub", true);
}

#[test]
fn crowded_dock_selects_hidden_comps_from_overflow() {
    let mut h = gui_sized(Gui::new(), vec2(640.0, 500.0));
    for n in 0..20 {
        h.state_mut().dispatch(Invocation::with_params(
            "comp.create",
            serde_json::json!({"name": format!("Comp-{n:02}")}),
        ));
    }
    let session = h.state().session();
    for comp in query::comps(h.state().stage()) {
        session.lock().open_comp(&comp);
    }
    settle(&mut h);
    let active = h.state().name(&h.state().active_comp().unwrap());
    let bar = timeline_tab(&h, &active, true);
    let name = (0..20)
        .map(|n| format!("Comp-{n:02}"))
        .find(|name| {
            h.query_all_by_role_and_label(
                egui::accesskit::Role::Button,
                &format!("Timeline {name}"),
            )
            .next()
            .is_none()
        })
        .expect("at least one tab should overflow");
    let more = h
        .get_by(|n| {
            n.label().is_some_and(|name| {
                name.starts_with("Timeline ") && name.ends_with(" · More Panels")
            })
        })
        .rect();
    click_at(&mut h, more.center());
    settle(&mut h);
    let item = h
        .query_all_by_role_and_label(egui::accesskit::Role::Button, &name)
        .map(|n| n.rect())
        .find(|r| r.left() > h.get_by_label("Time Ruler").rect().left())
        .expect("overflow entry beside the timeline chevron");
    click_at(&mut h, item.center());
    settle(&mut h);
    assert_eq!(h.state().name(&h.state().active_comp().unwrap()), name);
    assert_eq!(timeline_tab(&h, &name, true).y_range(), bar.y_range());
}

#[test]
fn project_drop_inserts_one_undoable_precomp_and_blocks_cycles() {
    let mut h = fixture();
    let header = timeline_header(&h).unwrap();
    let blank = header.center() + vec2(0.0, 100.0);
    drop_item(&mut h, "Child", blank);
    assert_eq!(h.state().layer_names(), ["Child"]);
    let child = query::precomp_source(h.state().stage(), &h.state().layers()[0]).unwrap();
    assert_eq!(h.state().name(&child), "Child");

    let first = row(&h, "Child");
    drop_item(&mut h, "Other", first.center() - vec2(0.0, 3.0));
    assert_eq!(h.state().layer_names(), ["Other", "Child"]);
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(h.state().layer_names(), ["Child"]);
    drop_item(&mut h, "Other", first.center() + vec2(0.0, 3.0));
    assert_eq!(h.state().layer_names(), ["Child", "Other"]);
    drop_item(&mut h, "Parent", blank);
    assert_eq!(h.state().layer_names(), ["Child", "Other"]);

    double_click_at(&mut h, first.center());
    assert_eq!(h.state().active_comp(), Some(child));
    drop_item(&mut h, "Parent", blank);
    assert!(h.state().layers().is_empty());
}

#[test]
fn composition_preferences_choose_the_pen_and_double_click_destination() {
    use bae_ui_motion::{SharedTools, Tool};
    let mut h = fixture();
    let parent = h.state().active_comp().unwrap();
    let header = timeline_header(&h).unwrap();
    drop_item(&mut h, "Child", header.center() + vec2(0.0, 80.0));
    let layer = h.state().layers()[0].clone();
    let child = query::precomp_source(h.state().stage(), &layer).unwrap();
    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("composition.double_click_comp_layer", "layer_panel");
    prefs.set("composition.pen_shortcut_toggles_mask_feather", false);
    h.state().prefs.set(prefs).unwrap();
    let tools = h.state().app.resource::<SharedTools>().unwrap().clone();
    for expected in [
        Tool::Pen,
        Tool::AddVertex,
        Tool::DeleteVertex,
        Tool::ConvertVertex,
        Tool::MaskFeather,
        Tool::Pen,
    ] {
        key(&mut h, Modifiers::NONE, Key::G);
        assert_eq!(tools.current(), expected);
    }
    key(&mut h, Modifiers::NONE, Key::V);
    let at = row(&h, "Child").center();
    double_click_at(&mut h, at);
    assert!(find_text(&h, "Layer Child").is_some());
    assert_eq!(h.state().active_comp(), Some(parent));
    pause(&mut h);
    let at = row(&h, "Child").center();
    click_at_mods(&mut h, at, Modifiers::ALT);
    click_at_mods(&mut h, at, Modifiers::ALT);
    assert_eq!(h.state().active_comp(), Some(child));
}

#[test]
fn graph_drop_uses_the_ruler_frame_and_precomp_opens_at_its_source_frame() {
    use bae_model::Time;

    let mut h = fixture();
    let ruler_at = |h: &Ui, fraction: f32| {
        let ruler = h.get_by_label("Time Ruler").rect();
        egui::pos2(
            ruler.left() + ruler.width() * fraction,
            ruler.bottom() - 2.0,
        )
    };
    let at = ruler_at(&h, 0.3);
    click_at(&mut h, at);
    let start = h.state().now();
    assert!(start > Time::ZERO);
    let at = ruler_at(&h, 0.7);
    click_at(&mut h, at);
    let parent_time = h.state().now();
    assert!(parent_time > start);

    let blank_y = timeline_header(&h).unwrap().bottom() + 65.0;
    let at = egui::pos2(ruler_at(&h, 0.3).x, blank_y);
    drop_item(&mut h, "Child", at);
    let layer = h.state().layers()[0].clone();
    let timing = query::layer_timing(h.state().stage(), &layer);
    assert_eq!((timing.start_time, timing.in_point), (start, start));
    h.state_mut().invoke(Invocation::with_params(
        "attr.set",
        serde_json::json!({"path": layer, "attr": "stretch", "value": {"type": "float", "value": 200.0}}),
    ));
    settle(&mut h);
    let child = query::precomp_source(h.state().stage(), &layer).unwrap();
    let child_info = query::comp_info(h.state().stage(), &child).unwrap();
    let expected = child_info
        .frame_rate
        .snap(Time((parent_time - start).0 / 2));
    let name = row(&h, "Child").center();
    double_click_at(&mut h, name);
    assert_eq!(h.state().active_comp().as_ref(), Some(&child));
    assert_eq!(h.state().now(), expected);

    let parent = project_row(&h, "Parent");
    double_click_at(&mut h, parent);
    assert_eq!(h.state().now(), parent_time);
    for (attr, value) in [
        (
            "time_remap",
            serde_json::json!({"type": "time", "value": Time::from_seconds(1.0)}),
        ),
        (
            "time_remap_enabled",
            serde_json::json!({"type": "bool", "value": true}),
        ),
    ] {
        h.state_mut().invoke(Invocation::with_params(
            "attr.set",
            serde_json::json!({"path": layer, "attr": attr, "value": value}),
        ));
    }
    settle(&mut h);
    let bar = egui::pos2(ruler_at(&h, 0.5).x, row(&h, "Child").center().y);
    double_click_at(&mut h, bar);
    assert_eq!(h.state().active_comp().as_ref(), Some(&child));
    assert_eq!(h.state().now(), Time::from_seconds(1.0));

    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("composition.synchronize_time_all_related_items", false);
    h.state().prefs.set(prefs).unwrap();
    let at = ruler_at(&h, 0.2);
    click_at(&mut h, at);
    let saved_child_time = h.state().now();
    assert_ne!(saved_child_time, Time::from_seconds(1.0));
    double_click_at(&mut h, parent);
    let name = row(&h, "Child").center();
    double_click_at(&mut h, name);
    assert_eq!(h.state().active_comp(), Some(child));
    assert_eq!(h.state().now(), saved_child_time);
}

#[test]
fn tab_menu_and_toolbar_navigate_direct_parents_and_children() {
    let mut h = fixture();
    let header = timeline_header(&h).unwrap();
    let pointer = header.center() + vec2(30.0, 85.0);
    drop_item(&mut h, "Child", pointer);
    let layer = row(&h, "Child").center();
    click_at(&mut h, layer);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(
        h.root()
            .query_all_by_role(egui::accesskit::Role::TextInput)
            .any(|n| n.value().as_deref() == Some("Child"))
    );
    key(&mut h, Modifiers::NONE, Key::Escape);
    double_click_at(&mut h, layer);
    // AE's Timeline tab shows the comp; its name says "Timeline".
    assert!(h.query_all_by_label("Timeline Child").next().is_some());
    assert!(find_text(&h, "Composition Child").is_some());
    send(&mut h, Event::PointerMoved(pointer));
    key(&mut h, Modifiers::NONE, Key::Tab);
    let parent = button(&h, "Parent");
    assert!(
        button(&h, "Child").contains(pointer),
        "current composition should be under the pointer"
    );
    assert!(
        h.query_by(|n| n.role() == egui::accesskit::Role::Button
            && n.toggled().is_none()
            && n.label().as_deref() == Some("Other"))
            .is_none()
    );
    click_at(&mut h, parent.center());
    assert!(h.query_all_by_label("Timeline Parent").next().is_some());
    assert!(find_text(&h, "Composition Parent").is_some());

    let menu = h
        .state()
        .menu_items()
        .into_iter()
        .find(|item| item.title == "Composition Mini-Flowchart")
        .unwrap();
    assert!(h.state_mut().menu(&menu.id));
    settle(&mut h);
    let child = button(&h, "Child");
    click_at(&mut h, child.center());
    let toolbar = button(&h, "Composition Mini-Flowchart");
    click_at(&mut h, toolbar.center());
    let parent = button(&h, "Parent");
    click_at(&mut h, parent.center());
    assert!(find_text(&h, "Composition Parent").is_some());
}

#[test]
fn mini_flow_opens_at_the_pointer_over_other_panels_and_keeps_its_options() {
    let mut h = fixture();
    let header = timeline_header(&h).unwrap();
    drop_item(&mut h, "Child", header.center() + vec2(30.0, 85.0));
    let first = row(&h, "Child");
    drop_item(&mut h, "Other", first.center() - vec2(0.0, 3.0));
    let project = project_row(&h, "Other");
    click_at(&mut h, project);
    let here = project + vec2(100.0, 35.0);
    send(&mut h, Event::PointerMoved(here));
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(button(&h, "Parent").contains(here));
    let child_first = |h: &Ui| button(h, "Child").top() < button(h, "Other").top();
    let initial = child_first(&h);
    key(&mut h, Modifiers::NONE, Key::S);
    assert_ne!(child_first(&h), initial);
    let child_before = button(&h, "Child").center();
    let options = button(&h, "Flowchart Options").center();
    click_at(&mut h, options);
    assert!(find_text(&h, "Layer Order").is_some());
    let reverse = button(&h, "Flow Left to Right");
    click_at(&mut h, reverse.center());
    assert!(find_text(&h, "Layer Order").is_none());
    assert!(button(&h, "Child").center().x < child_before.x);
    let options = button(&h, "Flowchart Options").center();
    click_at(&mut h, options);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(find_text(&h, "Layer Order").is_none());
    assert!(h.query_by_label("Flowchart Options").is_some());
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Flowchart Options").is_none());
    // The visible graph must fit even when opened against a screen corner.
    send(&mut h, Event::PointerMoved(egui::pos2(2.0, 2.0)));
    key(&mut h, Modifiers::NONE, Key::Tab);
    let child = button(&h, "Child");
    assert!(child.left() >= 0.0 && child.top() >= 0.0);
    assert!(child.center().x < button(&h, "Parent").center().x);
    click_at(&mut h, header.center());
    assert!(h.query_by_label("Flowchart Options").is_none());
}

#[test]
fn mini_flow_tab_closes_then_reopens_over_each_panel_without_a_click() {
    let mut h = fixture();
    let project = project_row(&h, "Other") + vec2(100.0, 35.0);
    let viewer = h
        .query_all_by_label("Composition")
        .map(|n| n.rect())
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .unwrap()
        .center();
    let timeline = timeline_header(&h).unwrap().center() + vec2(0.0, 85.0);
    for at in [project, viewer, timeline, project] {
        send(&mut h, Event::PointerMoved(at));
        key(&mut h, Modifiers::NONE, Key::Tab);
        assert!(button(&h, "Parent").contains(at));
        key(&mut h, Modifiers::NONE, Key::Tab);
        assert!(h.query_by_label("Flowchart Options").is_none());
    }
    // Auto-repeat from holding either press must not toggle the graph again.
    for open in [true, false] {
        for repeat in [false, true] {
            send(
                &mut h,
                Event::Key {
                    key: Key::Tab,
                    physical_key: Some(Key::Tab),
                    pressed: true,
                    repeat,
                    modifiers: Modifiers::NONE,
                },
            );
            settle(&mut h);
            assert_eq!(h.query_by_label("Flowchart Options").is_some(), open);
        }
        send(&mut h, key_events(Modifiers::NONE, Key::Tab)[2].clone());
    }
    // A focused timeline rename field still receives Tab.
    drop_item(&mut h, "Child", timeline);
    let child = row(&h, "Child").center();
    click_at(&mut h, child);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.ctx.text_edit_focused());
    send(&mut h, Event::PointerMoved(viewer));
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!h.ctx.text_edit_focused());
    assert!(h.query_by_label("Flowchart Options").is_none());
}

#[test]
fn mini_flow_menu_fits_its_labels_and_flips_only_at_the_edge() {
    use bae_ui::i18n::tr;
    const TEST: &str =
        "acceptance::comp_navigation::mini_flow_menu_fits_its_labels_and_flips_only_at_the_edge";
    if !in_child(TEST, &[("BAE_LANG", "en")]) {
        in_child(TEST, &[("BAE_LANG", "zh")]);
        return;
    }
    crate::i18n::init_from_env();
    let mut h = gui_scaled(Gui::new(), vec2(SIZE[0], SIZE[1]), 2.0);
    comp_with(&mut h, &[]);
    let screen = h.ctx.content_rect();
    let menu_id = egui::Id::new(("composition_mini_flow", h.ctx.viewport_id())).with("menu");
    for at in [screen.center(), screen.right_bottom() - vec2(2.0, 2.0)] {
        send(&mut h, Event::PointerMoved(at));
        key(&mut h, Modifiers::NONE, Key::Tab);
        let trigger = button(&h, tr("Flowchart Options"));
        let pos = trigger.center();
        send(&mut h, Event::PointerMoved(pos));
        for pressed in [true, false] {
            send(
                &mut h,
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            );
        }
        let bounds = |h: &Ui| h.ctx.memory(|m| m.area_rect(menu_id)).unwrap();
        let first = bounds(&h);
        settle(&mut h);
        let outer = bounds(&h);
        assert!(
            first.min.distance(outer.min) <= 1.0 && first.max.distance(outer.max) <= 1.0,
            "menu moved after opening: {first:?} to {outer:?}"
        );
        let longest = find_text(&h, tr("Toggle Sort Mode  (S)")).unwrap();
        let row = button(&h, tr("Layer Order"));
        assert!(outer.contains_rect(row) && screen.contains_rect(outer));
        assert!(outer.width() < longest.width() + 3.0 * row.height());
        if at == screen.center() {
            assert!((outer.left() - trigger.left()).abs() <= 1.0);
            assert!(outer.top() >= trigger.center().y && outer.top() <= trigger.bottom() + 1.0);
        } else {
            assert!(outer.center().x < trigger.center().x && outer.center().y < trigger.center().y);
        }
        key(&mut h, Modifiers::NONE, Key::Tab);
        assert!(h.query_by_label(tr("Flowchart Options")).is_none());
    }
}

/// #735: double-clicking footage in the Project panel opens it in the Footage
/// panel (AE).
#[test]
fn double_clicking_project_footage_opens_the_footage_panel() {
    let mut h = gui();
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("clip.mov");
    std::fs::write(&clip, b"clip").unwrap();
    h.state_mut().dispatch(Invocation::with_params(
        "item.import",
        serde_json::json!({"files": [{"path": clip, "attrs": {
            "width": {"type": "int", "value": 320},
            "height": {"type": "int", "value": 180}}}]}),
    ));
    settle(&mut h);
    let row = project_row(&h, "clip.mov");
    double_click_at(&mut h, row);
    let open = h.state().workspace.open_panels();
    assert!(
        open.iter().any(|p| p.kind() == "footage"),
        "no Footage panel: {open:?}"
    );
    // A solid opens there too (AE).
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let solid = bae_motion::solid::layer_solid(h.state().stage(), &h.state().layers()[0]).unwrap();
    let name = query::display_name_of(h.state().stage(), &solid);
    let row = project_row(&h, &name);
    double_click_at(&mut h, row);
    let shown = h.state().session().lock().footage_view.clone();
    assert_eq!(shown, Some(solid));
}

/// Clicking a comp to select it, then double-clicking it opens it, though the
/// clicks are 450 ms apart (inside Windows' 500 ms) with a slow frame between
/// them. egui called the second click of such a double-click a triple-click
/// (it counts from the click before last), so nothing opened (user report,
/// Windows).
#[test]
fn select_then_slow_double_click_opens_the_comp() {
    let mut h = fixture();
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 0.5);
    let other = project_row(&h, "Other");
    // A frame of `secs` (the UI thread busy for that long).
    let slow_frame = |h: &mut Ui, secs: f64| {
        let now = h.ctx.input(|i| i.time);
        h.input_mut().time = Some(now + secs);
        frame(h);
        // kittest keeps `time` in its input: back to its fixed steps.
        h.input_mut().time = None;
    };
    let press_release = |h: &mut Ui| {
        for pressed in [true, false] {
            send(
                h,
                Event::PointerButton {
                    pos: other,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            );
        }
    };
    pause(&mut h);
    send(&mut h, Event::PointerMoved(other));
    // Select, wait just over the double-click time, then double-click with
    // a slow frame between the two clicks.
    press_release(&mut h);
    slow_frame(&mut h, 0.5);
    press_release(&mut h);
    slow_frame(&mut h, 0.4);
    press_release(&mut h);
    settle(&mut h);
    assert_eq!(h.state().name(&h.state().active_comp().unwrap()), "Other");
}

/// A movie used in the open comp: double-clicking it in the Project panel
/// shows it in the Footage panel, not its layer in the comp (0.2.0).
#[test]
fn double_clicking_a_movie_used_in_a_comp_opens_the_footage_panel() {
    use bae_model::{FrameRate, Time, Value};
    let mut h = gui();
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("合成 1.mp4");
    std::fs::write(&clip, b"clip").unwrap();
    h.state_mut().dispatch(Invocation::with_params(
        "item.import",
        serde_json::json!({"files": [{"path": clip, "attrs": {
            "kind": Value::Enum("footage".into()),
            "width": Value::Int(320), "height": Value::Int(180),
            "frame_rate": Value::FrameRate(FrameRate::FPS_30),
            "duration": Value::Time(Time::from_seconds(3.0)),
            "has_video": Value::Bool(true), "has_audio": Value::Bool(true)}}]}),
    ));
    settle(&mut h);
    let item = h
        .state()
        .stage()
        .children(&bae_model::PrimPath::new(query::ASSETS_FOLDER).unwrap())[0]
        .clone();
    comp_with(&mut h, &[]);
    let comp = h.state().active_comp().unwrap();
    h.state_mut().dispatch(Invocation::with_params(
        "layer.create",
        serde_json::json!({"comp": comp, "kind": "footage", "source": item}),
    ));
    settle(&mut h);
    let row = project_row(&h, "合成 1.mp4");
    double_click_at(&mut h, row);
    settle(&mut h);
    let session = h.state().session();
    let s = session.lock();
    assert!(s.selected_layers.is_empty(), "its layer was selected");
    assert_eq!(s.footage_view.as_ref(), Some(&item));
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("footage")
    );
}

/// Spacebar plays what the focused panel shows: with the Footage panel in
/// front the footage plays there (its time moves), not the composition.
#[test]
fn spacebar_plays_the_footage_panel_when_it_has_focus() {
    use bae_model::{FrameRate, Time, Value};
    let mut h = gui();
    comp_with(&mut h, &[]);
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("clip.mov");
    std::fs::write(&clip, b"clip").unwrap();
    h.state_mut().dispatch(Invocation::with_params(
        "item.import",
        serde_json::json!({"files": [{"path": clip, "attrs": {
            "kind": Value::Enum("footage".into()),
            "width": Value::Int(320), "height": Value::Int(180),
            "frame_rate": Value::FrameRate(FrameRate::FPS_30),
            "duration": Value::Time(Time::from_seconds(3.0)),
            "has_video": Value::Bool(true)}}]}),
    ));
    settle(&mut h);
    let row = project_row(&h, "clip.mov");
    double_click_at(&mut h, row);
    assert_eq!(
        h.state().workspace.focused_kind().as_deref(),
        Some("footage")
    );
    // A timecode that was not shown before Spacebar: the footage's moving time.
    let codes = |h: &Ui| {
        painted_texts(h)
            .into_iter()
            .filter(|t| t.starts_with("0:00:0") && t.len() == 10)
            .collect::<Vec<_>>()
    };
    let before = codes(&h);
    let moved = |h: &Ui| codes(h).into_iter().find(|t| !before.contains(t));
    key(&mut h, Modifiers::NONE, Key::Space);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while moved(&h).is_none() && std::time::Instant::now() < until {
        frame(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let shown = moved(&h).expect("the footage time did not move");
    assert!(!h.state().is_playing(), "the composition played instead");
    // Spacebar again stops it there.
    key(&mut h, Modifiers::NONE, Key::Space);
    let stopped = codes(&h);
    std::thread::sleep(std::time::Duration::from_millis(200));
    settle(&mut h);
    assert_eq!(codes(&h), stopped, "kept playing after {shown}");
}

//! 3D views and cameras.

use super::*;

#[test]
fn alt_camera_navigation_draws_the_chosen_pivot_indicator() {
    use bae_ui::theme::color;
    for (on, mode) in [
        (false, "indicator"),
        (true, "none"),
        (true, "indicator"),
        (true, "directional_indicator"),
    ] {
        let mut h = H::new();
        h.layer("camera");
        let mut prefs = bae_prefs::Preferences::default();
        prefs.set("3d.override_alt_for_camera_navigation", on);
        prefs.set("3d.camera_point_of_interest", mode);
        h.resources
            .insert(std::sync::Arc::new(bae_prefs::PrefsStore::new(prefs)));
        h.tools().lock().set(Tool::Selection);
        h.frame(Vec::new(), Modifiers::NONE);
        h.drag_to((300.0, 180.0), (330.0, 190.0), Modifiers::ALT);
        assert_eq!(h.viewer.camera_drag.is_some(), on);
        let ring = h.shapes.iter().any(|s| {
            matches!(&s.shape,
                egui::Shape::Circle(c) if c.radius == 5.0 && c.stroke.color == color::ACCENT
            )
        });
        assert_eq!(ring, on && mode != "none", "{mode}");
        let arrow = h.shapes.iter().any(|s| {
            matches!(&s.shape,
                egui::Shape::LineSegment { points, stroke } if stroke.color == color::ACCENT
                    && (points[0].distance(points[1]) - 17.0).abs() < 0.01
            )
        });
        assert_eq!(arrow, on && mode == "directional_indicator", "{mode}");
        if on {
            let request = h.release((330.0, 190.0), Modifiers::ALT);
            assert_eq!(request.invocations[0].id, "attr.set_many");
            assert_eq!(h.tools().current(), Tool::Selection);
        }
    }
}

#[test]
fn three_d_views_switch_and_3d_layers_are_seen_through_their_camera() {
    use crate::viewer::view3d::{View3d, ids};
    use bae_render::camera::OrthoView;
    let mut h = H::new();
    // A 3D solid one default zoom behind z = 0 (640 × 50 / 36 px): the default
    // camera shows it at half size, halfway to the comp centre.
    let far = h.solid([100.0, 100.0], [480.0, 180.0]);
    h.run(
        "attr.set",
        json!({"path": far, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    let z = 640.0 * 50.0 / 36.0;
    h.run(
        "attr.set",
        json!({"path": far, "attr": "transform:position", "value": {"type": "vec3", "value": [480.0, 180.0, z]}}),
    );
    let view = |h: &H| {
        h.session()
            .lock()
            .views3d
            .get(&h.comp)
            .map_or(View3d::Active, |v| v.current)
    };
    let pick = |h: &mut H, x: f64| {
        h.session().lock().selected_layers.clear();
        // A second apart: two picks at one point are not a double-click.
        h.time += 1.0;
        h.click(x, 180.0, Modifiers::NONE);
        !h.session().lock().selected_layers.is_empty()
    };
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(pick(&mut h, 400.0), "Active Camera: at x 375–425");
    assert!(!pick(&mut h, 470.0));
    // Front is orthographic: full size where the 2D position puts it.
    tool_action(&h, ids::SWITCH, json!({"view": "front"}));
    assert_eq!(view(&h), View3d::Ortho(OrthoView::Front));
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(pick(&mut h, 470.0), "Front: at x 430–530");
    // F10, F11, F12: Front, Custom View 1, Active Camera (AE's defaults).
    for (slot, v) in [
        ("b", View3d::Custom(1)),
        ("c", View3d::Active),
        ("a", View3d::Ortho(OrthoView::Front)),
    ] {
        tool_action(&h, ids::SHORTCUT, json!({"slot": slot}));
        assert_eq!(view(&h), v);
    }
    // Esc, whichever panel has focus (AE): the previous view; an open menu
    // takes it first.
    assert!(
        crate::tools::bindings()
            .iter()
            .any(|b| b.action == ids::LAST && b.when.is_none())
    );
    h.right_click(100.0, 100.0);
    assert!(h.labeled("Composition Settings...").is_some());
    assert!(h.action(ids::LAST));
    assert_eq!(
        view(&h),
        View3d::Ortho(OrthoView::Front),
        "the menu took Esc"
    );
    h.frame(Vec::new(), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(
        h.labeled("Composition Settings...").is_none(),
        "menu closed"
    );
    assert!(h.action(ids::LAST));
    assert_eq!(view(&h), View3d::Active);
    // During a preview Esc cancels it (AE) and leaves the view alone.
    let info = bae_motion::query::comp_info(&h.stage, &h.comp).unwrap();
    h.session().lock().play(&info);
    assert!(h.action(ids::LAST));
    assert!(!h.session().lock().is_playing());
    assert_eq!(view(&h), View3d::Active);
    // Assign 3D View Shortcut ▸ A: F10 goes to the current view from now on.
    tool_action(&h, ids::SWITCH, json!({"view": "custom_2"}));
    tool_action(&h, ids::ASSIGN, json!({"slot": "a"}));
    tool_action(&h, ids::SWITCH, json!({"view": "top"}));
    tool_action(&h, ids::SHORTCUT, json!({"slot": "a"}));
    assert_eq!(view(&h), View3d::Custom(2));
}

/// Cameras and lights show in the 3D views other than their own camera's.
#[test]
fn cameras_and_lights_draw_in_the_3d_views() {
    let mut h = H::new();
    let camera = h.layer("camera");
    let light = path(&h.run("layer.create", json!({"comp": h.comp, "kind": "light"}))["path"]);
    h.select(&[&camera, &light]);
    for view in ["active_camera", "top", "custom_1"] {
        tool_action(
            &h,
            crate::viewer::view3d::ids::SWITCH,
            json!({"view": view}),
        );
        h.frame(Vec::new(), Modifiers::NONE);
    }
    // The camera looked through in Active Camera is the one skipped.
    let comp = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
    assert_eq!(comp.camera.map(|i| &comp.layers[i].path), Some(&camera));
}

/// Reset 3D View in Active Camera resets the camera layer ("Reset Camera 1").
#[test]
fn reset_3d_view_in_active_camera_resets_the_camera_layer() {
    let mut h = H::new();
    let camera = h.layer("camera");
    h.run(
        "attr.set",
        json!({"path": camera, "attr": "transform:position", "value": {"type": "vec3", "value": [10.0, 20.0, -300.0]}}),
    );
    let r = tool_action(&h, crate::viewer::view3d::ids::RESET, json!({}));
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    h.apply(&r);
    let zoom = match h.value(&camera, "camera:zoom") {
        Some(Value::Float(z)) => z,
        other => panic!("{other:?}"),
    };
    assert!(close3(
        h.v3(&camera, "transform:position"),
        [320.0, 180.0, -zoom]
    ));
}

#[test]
fn three_d_axis_arrows_move_along_one_axis_and_rings_rotate() {
    let mut h = H::new();
    let l = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.run(
        "attr.set",
        json!({"path": l, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    h.select(&[&l]);
    h.frame(Vec::new(), Modifiers::NONE);
    // The arrows' length at the anchor (z = 0: 1:1).
    let r = gizmo_length(&h);
    // The X arrow: only X changes, wherever the pointer goes.
    let x = 320.0 + r / 2.0;
    let done = h.drag((x, 180.0), (x + 50.0, 210.0), Modifiers::NONE);
    h.apply(&done);
    let p = h.v3(&l, "transform:position");
    assert!(
        (p[0] - 370.0).abs() < 0.5 && p[1] == 180.0 && p[2] == 0.0,
        "{p:?}"
    );
    // The Rotation tool shows the Universal gizmo (AE 26.2): a clockwise drag
    // of 30° on the arc between X and Y turns Orientation Z (the tool's
    // default Set option).
    h.tools().lock().set(Tool::Rotation);
    h.frame(Vec::new(), Modifiers::NONE);
    let at = |deg: f64| {
        let a = deg.to_radians();
        (370.0 + 0.672 * r * a.cos(), 180.0 + 0.672 * r * a.sin())
    };
    let done = h.drag(at(-45.0), at(-15.0), Modifiers::NONE);
    h.apply(&done);
    let o = h.v3(&l, "transform:orientation");
    assert!((o[2] - 30.0).abs() < 1.0 && o[0].abs() < 1e-6, "{o:?}");
}

#[test]
fn three_d_scale_gizmo_scales_along_one_axis() {
    let mut h = H::new();
    let l = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.run(
        "attr.set",
        json!({"path": l, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    h.select(&[&l]);
    // 5: the 3D Gizmo's Scale mode.
    tool_action(&h, "motion.tool.gizmo_scale", json!({}));
    assert_eq!(
        h.tools().lock().options.gizmo,
        crate::tools::GizmoMode::Scale
    );
    h.frame(Vec::new(), Modifiers::NONE);
    let r = gizmo_length(&h);
    // From the X end square to twice as far from the anchor: Scale X doubles.
    let done = h.drag(
        (320.0 + 0.905 * r, 180.0),
        (320.0 + 1.81 * r, 200.0),
        Modifiers::NONE,
    );
    h.apply(&done);
    let s = h.v3(&l, "transform:scale");
    assert!((s[0] - 200.0).abs() < 1.0 && s[1] == 100.0, "{s:?}");
    // The bar in the middle of the triangle's X–Y edge (Y drawn up): X and
    // Y double, Z stays.
    let done = h.drag(
        (320.0 + 0.293 * r, 180.0 - 0.293 * r),
        (320.0 + 0.586 * r, 180.0 - 0.586 * r),
        Modifiers::NONE,
    );
    h.apply(&done);
    let s = h.v3(&l, "transform:scale");
    assert!(
        (s[0] - 400.0).abs() < 1.0 && (s[1] - 200.0).abs() < 1.0 && s[2] == 100.0,
        "{s:?}"
    );
    // The centre knob: dragged right by the gizmo's size, all three double.
    let done = h.drag((320.0, 180.0), (320.0 + r, 180.0), Modifiers::NONE);
    h.apply(&done);
    let s = h.v3(&l, "transform:scale");
    assert!(
        (s[0] - 800.0).abs() < 1.0 && (s[1] - 400.0).abs() < 1.0 && (s[2] - 200.0).abs() < 1.0,
        "{s:?}"
    );
    // 4: Position; the square in the XY plane moves the layer in that plane.
    tool_action(&h, "motion.tool.gizmo_position", json!({}));
    h.frame(Vec::new(), Modifiers::NONE);
    let done = h.drag(
        (320.0 + 0.3 * r, 180.0 - 0.3 * r),
        (340.0 + 0.3 * r, 190.0 - 0.3 * r),
        Modifiers::NONE,
    );
    h.apply(&done);
    let p = h.v3(&l, "transform:position");
    assert!(
        (p[0] - 340.0).abs() < 0.5 && (p[1] - 190.0).abs() < 0.5 && p[2].abs() < 1e-6,
        "{p:?}"
    );
}

/// Universal, AE 26's default 3D Gizmo mode: the arrows move, the squares
/// scale and the arcs turn Orientation, Shift in 15° steps; turning shows
/// only the ring turned, magenta lines and the angle.
#[test]
fn three_d_universal_gizmo_moves_scales_and_turns() {
    let mut h = H::new();
    let l = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.run(
        "attr.set",
        json!({"path": l, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    h.select(&[&l]);
    assert_eq!(
        h.tools().lock().options.gizmo,
        crate::tools::GizmoMode::Universal
    );
    h.frame(Vec::new(), Modifiers::NONE);
    let r = gizmo_length(&h);
    // The X square, at the arcs' radius: Scale X.
    let done = h.drag(
        (320.0 + 0.672 * r, 180.0),
        (320.0 + 1.344 * r, 190.0),
        Modifiers::NONE,
    );
    h.apply(&done);
    let s = h.v3(&l, "transform:scale");
    assert!(
        (s[0] - 200.0).abs() < 1.0 && s[1] == 100.0 && s[2] == 100.0,
        "{s:?}"
    );
    // The X arrow past the square: Position X.
    let done = h.drag(
        (320.0 + 0.85 * r, 180.0),
        (370.0 + 0.85 * r, 210.0),
        Modifiers::NONE,
    );
    h.apply(&done);
    let p = h.v3(&l, "transform:position");
    assert!((p[0] - 370.0).abs() < 0.5 && p[1] == 180.0, "{p:?}");
    // The dot of the arc between X and Y (drawn up): a clockwise drag of 30°
    // turns Orientation Z.
    let at = |deg: f64| {
        let a = deg.to_radians();
        (370.0 + 0.672 * r * a.cos(), 180.0 + 0.672 * r * a.sin())
    };
    h.drag_to(at(-45.0), at(-15.0), Modifiers::NONE);
    let magenta = egui::Color32::from_rgb(0xff, 0x40, 0xff);
    assert!(h.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::LineSegment { stroke, .. } if stroke.color == magenta)));
    assert!(h.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().strip_suffix('°')
            .and_then(|v| v.parse::<f64>().ok())
            .is_some_and(|v| (v - 30.0).abs() <= 0.2))));
    let done = h.release(at(-15.0), Modifiers::NONE);
    h.apply(&done);
    let o = h.v3(&l, "transform:orientation");
    assert!((o[2] - 30.0).abs() < 0.5 && o[0] == 0.0, "{o:?}");
    // Shift: the result in 15° steps (30 + 22 → 45).
    h.frame(Vec::new(), Modifiers::NONE);
    let dot = |deg: f64| {
        let a = (deg + 30.0).to_radians();
        (370.0 + 0.672 * r * a.cos(), 180.0 + 0.672 * r * a.sin())
    };
    let done = h.drag(dot(-45.0), dot(-23.0), Modifiers::SHIFT);
    h.apply(&done);
    let o = h.v3(&l, "transform:orientation");
    assert!((o[2] - 45.0).abs() < 1e-6, "{o:?}");
    // Shift+V goes on to Position.
    tool_action(&h, "motion.tool.gizmo_toggle", json!({}));
    assert_eq!(
        h.tools().lock().options.gizmo,
        crate::tools::GizmoMode::Position
    );
}

/// In a 3D view, a click on a camera selects it and a drag moves it in the
/// view's plane (Top: x and z, not y).
#[test]
fn cameras_are_picked_and_dragged_in_3d_views() {
    let mut h = H::new();
    let camera = h.layer("camera");
    h.run(
        "attr.set",
        json!({"path": camera, "attr": "transform:position", "value": {"type": "vec3", "value": [200.0, 180.0, -100.0]}}),
    );
    tool_action(
        &h,
        crate::viewer::view3d::ids::SWITCH,
        json!({"view": "top"}),
    );
    h.session().lock().selected_layers.clear();
    h.frame(Vec::new(), Modifiers::NONE);
    // Where Top shows the camera.
    let at = {
        let v = h.viewer.last_view.unwrap();
        let p = v
            .project(bae_anim::glam::DVec3::new(200.0, 180.0, -100.0), true)
            .unwrap();
        v.to_comp(p)
    };
    h.click(at.x, at.y, Modifiers::NONE);
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&camera)
    );
    let r = h.drag((at.x, at.y), (at.x + 50.0, at.y), Modifiers::NONE);
    h.apply(&r);
    let p = h.v3(&camera, "transform:position");
    assert!(
        (p[0] - 250.0).abs() < 1.0 && (p[1] - 180.0).abs() < 1e-6,
        "{p:?}"
    );
}

#[test]
fn camera_tools_move_the_default_view_or_the_camera_layer() {
    use crate::viewer::view3d::{View3d, ViewCamera};
    let mut h = H::new();
    let current = |h: &H| {
        let s = h.session();
        let s = s.lock();
        let v = s.views3d.get(&h.comp).cloned().unwrap_or_default();
        (
            v.current,
            v.view_camera(
                v.current,
                bae_anim::glam::DVec2::new(640.0, 360.0),
                1.0,
                None,
            ),
        )
    };
    // No camera layer: Pan Under Cursor switches to Default and pans it (z = 0
    // follows the pointer 1:1).
    h.tools().lock().set(Tool::PanCursor);
    h.frame(Vec::new(), Modifiers::NONE);
    h.drag((300.0, 180.0), (350.0, 180.0), Modifiers::NONE);
    let (view, cam) = current(&h);
    assert_eq!(view, View3d::Default);
    let ViewCamera::Perspective { position, .. } = cam else {
        panic!("{cam:?}")
    };
    assert!((position.x - 270.0).abs() < 0.5, "{position:?}");
    // A two-node camera layer in Active Camera: Orbit Around Camera POI moves
    // Position around the point of interest, one attr.set_many.
    let camera = path(&h.run("layer.create", json!({"comp": h.comp, "kind": "camera"}))["path"]);
    let set = |h: &mut H, attr: &str, v: serde_json::Value| {
        h.run(
            "attr.set",
            json!({"path": camera, "attr": attr, "value": v}),
        );
    };
    set(
        &mut h,
        "auto_orient",
        json!({"type": "enum", "value": "towards_point_of_interest"}),
    );
    set(
        &mut h,
        "transform:position",
        json!({"type": "vec3", "value": [320.0, 180.0, -500.0]}),
    );
    set(
        &mut h,
        "transform:point_of_interest",
        json!({"type": "vec3", "value": [320.0, 180.0, 0.0]}),
    );
    h.session()
        .lock()
        .views3d
        .get_mut(&h.comp)
        .unwrap()
        .switch(View3d::Active);
    h.tools().lock().set(Tool::OrbitPoi);
    h.frame(Vec::new(), Modifiers::NONE);
    let r = h.drag((320.0, 180.0), (420.0, 180.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    assert_eq!(r.invocations[0].id, "attr.set_many");
    h.apply(&r);
    let p = h.v3(&camera, "transform:position");
    let d = (p[0] - 320.0).hypot(p[2]);
    assert!(
        p[0] != 320.0 && (d - 500.0).abs() < 1e-6 && p[1] == 180.0,
        "{p:?}"
    );
}

#[test]
fn view_layouts_show_more_views_and_a_click_makes_one_active() {
    use crate::viewer::view3d::{View3d, ids};
    use bae_render::camera::OrthoView::*;
    let mut h = H::new();
    tool_action(&h, ids::LAYOUT, json!({"views": 4}));
    let panes = |h: &H| {
        let s = h.session();
        let s = s.lock();
        let v = s.views3d.get(&h.comp).unwrap();
        (v.panes(), v.active())
    };
    assert_eq!(
        panes(&h),
        (
            vec![
                View3d::Ortho(Top),
                View3d::Ortho(Front),
                View3d::Ortho(Right),
                View3d::Active
            ],
            3
        )
    );
    h.frame(Vec::new(), Modifiers::NONE);
    // The top left view (Top) becomes the active one; the order stays.
    let at = Pos2::new(100.0, 100.0);
    h.move_to(at, Modifiers::NONE, Vec::new());
    h.pointer_button(at, true, Modifiers::NONE);
    h.pointer_button(at, false, Modifiers::NONE);
    let (p, active) = panes(&h);
    assert_eq!((p[0], active), (View3d::Ortho(Top), 0));
    assert_eq!(p[3], View3d::Active);
    // The 3D view popup and the menu act on the active view.
    tool_action(&h, ids::SWITCH, json!({"view": "custom_2"}));
    assert_eq!(panes(&h).0[0], View3d::Custom(2));
    tool_action(&h, ids::LAYOUT, json!({"views": 1}));
    assert_eq!(panes(&h), (vec![View3d::Custom(2)], 0));
}

/// Share View Options (on by default): off, each view of the layout keeps its
/// own View menu toggles; a click on a view brings its own back.
#[test]
fn unshared_views_keep_their_own_view_options() {
    use crate::viewer::view3d::ids;
    let mut h = H::new();
    h.frame(Vec::new(), Modifiers::NONE);
    tool_action(&h, ids::LAYOUT, json!({"views": 2}));
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(crate::viewer::view3d::shares_options(&h.resources));
    tool_action(&h, ids::SHARE, json!({}));
    assert!(!crate::viewer::view3d::shares_options(&h.resources));
    // Show Grid in the active (right) view only.
    tool_action(&h, "motion.view.show_grid", json!({}));
    assert!(h.session().lock().view_options.grid);
    // A click in the left view: its own options, no grid.
    let left = Pos2::new(300.0, 400.0);
    h.move_to(left, Modifiers::NONE, Vec::new());
    h.pointer_button(left, true, Modifiers::NONE);
    h.pointer_button(left, false, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    let comp = h.comp.clone();
    assert_eq!(h.session().lock().views3d[&comp].active(), 0);
    assert!(!h.session().lock().view_options.grid, "the left view's own");
    // Back to the right view: its grid again.
    let right = Pos2::new(980.0, 400.0);
    h.move_to(right, Modifiers::NONE, Vec::new());
    h.pointer_button(right, true, Modifiers::NONE);
    h.pointer_button(right, false, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(h.session().lock().view_options.grid);
    // Sharing again: one set for all views.
    tool_action(&h, ids::SHARE, json!({}));
    assert!(crate::viewer::view3d::shares_options(&h.resources));
}

/// View ▸ Split with New Locked Viewer: a new Composition viewer to the right
/// of the viewer, locked to the active comp. It keeps showing that comp when
/// another one becomes active; working in it makes its comp active again.
#[test]
fn split_with_new_locked_viewer() {
    use bae_ui::Panel as _;
    let mut h = H::new();
    let r = tool_action(&h, crate::tools::ids::SPLIT_LOCKED, json!({}));
    assert_eq!(r.split.len(), 1, "{:?}", r.split);
    let (id, beside) = &r.split[0];
    assert_eq!(id.kind(), "composition");
    assert_eq!(beside.as_str(), "composition");
    let comp = h.comp.clone();
    assert_eq!(h.session().lock().viewer_pins.get(id.as_str()), Some(&comp));
    // The harness viewer stands in for the new one.
    let pin = h.session().lock().viewer_pins.remove(id.as_str()).unwrap();
    h.session()
        .lock()
        .viewer_pins
        .insert("composition".into(), pin);
    h.viewer = CompositionViewer::new(None);
    h.frame(Vec::new(), Modifiers::NONE);
    let other = path(
        &h.run(
            "comp.create",
            json!({"width": 320, "height": 180, "name": "Other"}),
        )["path"],
    );
    h.session().lock().open_comp(&other);
    let title = {
        let mut requests = PanelRequests::default();
        let pid = PanelId::new("composition");
        let cx = PanelContext::new(
            &pid,
            "Composition",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        h.viewer.tab(&cx).title
    };
    assert!(!title.contains("Other"), "still its own comp: {title}");
    // A frame with the viewer focused makes its comp the active one.
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.session().lock().active_comp.as_ref(), Some(&comp));
    // Saved and restored locked to it.
    let state = h.viewer.save_state().unwrap();
    assert_eq!(state["pinned"], json!(comp));
}

/// The 3D View popup ends with the active camera layer's settings
/// ("Camera 1 Settings...", AE), which open Camera Settings for it.
#[test]
fn the_3d_view_popup_opens_the_active_cameras_settings() {
    let mut h = H::new();
    let camera = h.layer("camera");
    h.frame(Vec::new(), Modifiers::NONE);
    let name = h.name(&camera);
    let field = h.labeled("Active Camera").expect("the 3D View popup");
    h.move_to(field, Modifiers::NONE, Vec::new());
    h.pointer_button(field, true, Modifiers::NONE);
    h.pointer_button(field, false, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    h.choose(&format!("{name} Settings..."));
    let open = crate::dialogs::shared(&h.resources).lock().open.is_some();
    assert!(open, "Camera Settings for {name}");
}

/// New Viewer (Opt/Alt+Shift+N): a Composition viewer tab beside the viewer,
/// following the active comp; the viewer locks to its comp (opposite lock
/// states, as AE).
#[test]
fn new_viewer_opens_a_tab_and_locks_the_viewer() {
    let h = H::new();
    let r = tool_action(&h, crate::tools::ids::NEW_VIEWER, json!({}));
    assert_eq!(r.open.len(), 1, "{:?}", r.open);
    assert_eq!(r.open[0].kind(), "composition");
    assert_ne!(r.open[0].as_str(), "composition");
    let session = h.session();
    let s = session.lock();
    assert_eq!(s.viewer_pins.get("composition"), Some(&h.comp));
    assert!(!s.viewer_pins.contains_key(r.open[0].as_str()));
}

/// With a camera tool, AE's camera-tool keys: F is Look at Selected Layers
/// and Cmd/Ctrl+Shift+F Look at All Layers (they move the active camera
/// layer); with other tools they stay Mask Feather.
#[test]
fn camera_tool_keys_look_at_layers() {
    let mut h = H::new();
    let solid = h.solid([100.0, 100.0], [500.0, 100.0]);
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    h.layer("camera");
    h.frame(Vec::new(), Modifiers::NONE);
    let feather = |h: &mut H| {
        h.action_with(crate::masks::ids::MASK_FEATHER, json!({}))
            .invocations
    };
    // Selection tool: Mask Feather (not a camera move).
    assert!(!feather(&mut h).iter().any(|i| i.id == "attr.set_many"));
    h.tools().lock().set(Tool::OrbitCursor);
    let moved = feather(&mut h);
    assert!(
        moved.iter().any(|i| i.id == "attr.set_many"),
        "Look at All Layers moves the camera: {moved:?}"
    );
}

/// In a comp of non-square pixels the Default view is the comp's default
/// camera: zoom from the square-pixel width (AE).
#[test]
fn the_default_view_of_a_non_square_comp_is_its_default_camera() {
    use crate::viewer::view3d::{View3d, ViewCamera};
    let par = 4.0 / 3.0;
    let size = bae_anim::glam::DVec2::new(1440.0, 1080.0);
    let view = ViewCamera::initial(View3d::Default, size, par).camera(View3d::Default);
    let default = bae_render::camera::Camera::default_for(1440, 1080, par);
    assert!(
        (view.zoom - default.zoom).abs() < 1e-9,
        "{} {}",
        view.zoom,
        default.zoom
    );
    assert!((view.zoom - 1440.0 * par * 50.0 / 36.0).abs() < 1e-9);
    assert!(
        view.world
            .w_axis
            .truncate()
            .distance(default.world.w_axis.truncate())
            < 1e-9
    );
}

/// The 3D gizmo's arrow length in comp pixels at a z = 0 anchor.
fn gizmo_length(h: &H) -> f64 {
    let v = h.viewer.last_view.unwrap();
    f64::from(crate::viewer::gizmo3d::screen_size(&v) / v.scale)
}

/// AE 26.2: Shift moves an arrow ten times as far and makes a square scale
/// all three axes.
#[test]
fn three_d_gizmo_shift_moves_faster_and_scales_uniformly() {
    let mut h = H::new();
    let l = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.run(
        "attr.set",
        json!({"path": l, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    h.select(&[&l]);
    h.frame(Vec::new(), Modifiers::NONE);
    let r = gizmo_length(&h);
    let done = h.drag(
        (320.0 + 0.8 * r, 180.0),
        (330.0 + 0.8 * r, 180.0),
        Modifiers::SHIFT,
    );
    h.apply(&done);
    let p = h.v3(&l, "transform:position");
    assert!((p[0] - 420.0).abs() < 0.5 && p[1] == 180.0, "{p:?}");
    h.frame(Vec::new(), Modifiers::NONE);
    let done = h.drag(
        (420.0 + 0.672 * r, 180.0),
        (420.0 + 1.344 * r, 180.0),
        Modifiers::SHIFT,
    );
    h.apply(&done);
    let s = h.v3(&l, "transform:scale");
    assert!(s.iter().all(|v| (v - 200.0).abs() < 1.0), "{s:?}");
}

/// A selected camera shows the gizmo at its position; its X arrow (World
/// axes) moves it along X only.
#[test]
fn camera_gizmo_moves_the_camera_along_an_axis() {
    let mut h = H::new();
    let camera = h.layer("camera");
    h.run(
        "attr.set",
        json!({"path": camera, "attr": "transform:position", "value": {"type": "vec3", "value": [200.0, 180.0, -100.0]}}),
    );
    tool_action(
        &h,
        crate::viewer::view3d::ids::SWITCH,
        json!({"view": "top"}),
    );
    h.tools().lock().options.axis_mode = crate::tools::AxisMode::World;
    h.select(&[&camera]);
    h.frame(Vec::new(), Modifiers::NONE);
    let at = {
        let v = h.viewer.last_view.unwrap();
        let p = v
            .project(bae_anim::glam::DVec3::new(200.0, 180.0, -100.0), true)
            .unwrap();
        v.to_comp(p)
    };
    let r = gizmo_length(&h);
    let done = h.drag(
        (at.x + 0.8 * r, at.y),
        (at.x + 0.8 * r + 30.0, at.y + 20.0),
        Modifiers::NONE,
    );
    h.apply(&done);
    let p = h.v3(&camera, "transform:position");
    assert!(
        (p[0] - 230.0).abs() < 0.5 && p[1] == 180.0 && p[2] == -100.0,
        "{p:?}"
    );
}

/// A two-node camera's point of interest drags in the view's plane; the
/// camera's Position stays (AE 26.2).
#[test]
fn two_node_camera_target_drags_in_the_view_plane() {
    let mut h = H::new();
    let camera = h.layer("camera");
    for (attr, value) in [
        (
            "transform:position",
            json!({"type": "vec3", "value": [200.0, 180.0, -300.0]}),
        ),
        (
            "transform:point_of_interest",
            json!({"type": "vec3", "value": [320.0, 180.0, 0.0]}),
        ),
        (
            "auto_orient",
            json!({"type": "enum", "value": "towards_point_of_interest"}),
        ),
    ] {
        h.run(
            "attr.set",
            json!({"path": camera, "attr": attr, "value": value}),
        );
    }
    tool_action(
        &h,
        crate::viewer::view3d::ids::SWITCH,
        json!({"view": "top"}),
    );
    h.select(&[&camera]);
    h.frame(Vec::new(), Modifiers::NONE);
    let at = {
        let v = h.viewer.last_view.unwrap();
        let p = v
            .project(bae_anim::glam::DVec3::new(320.0, 180.0, 0.0), true)
            .unwrap();
        v.to_comp(p)
    };
    let done = h.drag((at.x, at.y), (at.x + 40.0, at.y), Modifiers::NONE);
    h.apply(&done);
    let poi = h.v3(&camera, "transform:point_of_interest");
    assert!(
        (poi[0] - 360.0).abs() < 0.5 && (poi[1] - 180.0).abs() < 1e-6,
        "{poi:?}"
    );
    assert_eq!(h.v3(&camera, "transform:position"), [200.0, 180.0, -300.0]);
}

/// AE 26.2: the knob moves the layer with the view (Shift: ten times as
/// far); Shift held at the press on a square draws a marquee, not a scale.
#[test]
fn three_d_gizmo_knob_moves_and_shift_press_draws_a_marquee() {
    let mut h = H::new();
    let l = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.run(
        "attr.set",
        json!({"path": l, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    h.select(&[&l]);
    h.frame(Vec::new(), Modifiers::NONE);
    let done = h.drag((320.0, 180.0), (330.0, 185.0), Modifiers::NONE);
    h.apply(&done);
    let p = h.v3(&l, "transform:position");
    assert!(
        (p[0] - 330.0).abs() < 0.5 && (p[1] - 185.0).abs() < 0.5 && p[2].abs() < 1e-6,
        "{p:?}"
    );
    h.frame(Vec::new(), Modifiers::NONE);
    let done = h.drag((330.0, 185.0), (340.0, 185.0), Modifiers::SHIFT);
    h.apply(&done);
    let p = h.v3(&l, "transform:position");
    assert!((p[0] - 430.0).abs() < 0.5, "{p:?}");
    // Shift down before the press on the X square.
    h.frame(Vec::new(), Modifiers::NONE);
    let r = gizmo_length(&h);
    let (a, b) = (
        h.screen(430.0 + 0.672 * r, 185.0),
        h.screen(430.0 + 1.344 * r, 185.0),
    );
    h.move_to(a, Modifiers::SHIFT, Vec::new());
    h.pointer_button(a, true, Modifiers::SHIFT);
    for i in 1..=6 {
        h.move_to(a + (b - a) * (i as f32 / 6.0), Modifiers::SHIFT, Vec::new());
    }
    let done = h.pointer_button(b, false, Modifiers::SHIFT);
    h.apply(&done);
    assert_eq!(h.v3(&l, "transform:scale"), [100.0, 100.0, 100.0]);
    assert_eq!(h.session().lock().selected_layers, std::slice::from_ref(&l));
}

/// A 2D layer under a tilted 3D null lies as if the null were 2D (AE-ANI-016):
/// dragged, it stays under the pointer, and its motion path goes through it.
#[test]
fn a_2d_layer_under_a_tilted_null_is_dragged_with_the_pointer() {
    let mut h = H::new();
    let tilted = path(&h.run("layer.create", json!({"comp": h.comp, "kind": "null"}))["path"]);
    let on = json!({"layers": [tilted], "attr": "three_d", "value": Value::Bool(true)});
    h.run("layer.set_attr", on);
    for (attr, v) in [
        ("orientation", Value::Vec3([50.0, 40.0, 0.0])),
        ("rotation", Value::Float(30.0)),
        ("scale", Value::Vec3([200.0, 150.0, 100.0])),
        ("position", Value::Vec3([300.0, 150.0, 120.0])),
    ] {
        let attr = format!("transform:{attr}");
        h.run(
            "attr.set",
            json!({"path": tilted, "attr": attr, "value": v}),
        );
    }
    let solid = h.solid([60.0, 40.0], [320.0, 180.0]);
    h.run(
        "layer.set_parent",
        json!({"layers": [solid], "parent": tilted}),
    );
    let on = json!({"path": solid, "attr": "transform:position", "animated": true, "time": 0});
    h.run("attr.set_animated", on);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    let square = |h: &H| h.viewer.motion_path.last.keys[0].1;
    assert!(
        square(&h).distance(h.screen(320.0, 180.0)) < 0.5,
        "the keyframe's square"
    );
    h.drag_to((320.0, 180.0), (390.0, 210.0), Modifiers::NONE);
    let r = h.release((390.0, 210.0), Modifiers::NONE);
    h.apply(&r);
    assert!(
        square(&h).distance(h.screen(390.0, 210.0)) < 0.5,
        "{:?}",
        square(&h)
    );
    let comp = h.viewer.last_comp.clone().unwrap();
    let layer = comp.layer(&solid).unwrap();
    let anchor = layer
        .world_matrix
        .transform_point3(layer.transform.anchor_point);
    assert!(
        (anchor.x - 390.0).abs() < 0.5 && (anchor.y - 210.0).abs() < 0.5,
        "{anchor}"
    );
}

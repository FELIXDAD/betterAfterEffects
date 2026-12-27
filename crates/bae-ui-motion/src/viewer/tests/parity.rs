//! AE 26 parity of the viewer tools: snapping to anchors and path vertices,
//! paint tools opening the Layer panel, dragging while previewing.

use super::*;

/// AE snaps to other layers' anchor points and mask vertices too.
#[test]
fn moving_snaps_to_anchor_points_and_mask_vertices() {
    let mut h = H::new();
    // B: 100 × 100, anchor 25 px right of its left edge, at (100, 180).
    let b = h.solid([100.0, 100.0], [100.0, 180.0]);
    h.run(
        "attr.set",
        json!({"path": b, "attr": "transform:anchor_point",
               "value": {"type": "vec3", "value": [25.0, 50.0, 0.0]}}),
    );
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Selection);
    h.tools().lock().options.snapping = true;
    // A's left midpoint (220, 180) dragged to 103: snaps to B's anchor at 100
    // (B's left edge is now at 75, its centre at 125).
    let r = h.drag((228.0, 180.0), (111.0, 180.0), Modifiers::NONE);
    h.apply(&r);
    let p = h.v3(&a, "transform:position");
    assert!(close3(p, [200.0, 180.0, 0.0]), "{p:?}");
    h.stage.undo(&h.author).unwrap();
    // A mask vertex of B at its layer point (60, 10) = comp (135, 140).
    h.run(
        "mask.create",
        json!({"layer": b, "kind": "rect", "position": [65.0, 15.0], "size": [10.0, 10.0]}),
    );
    // A's top-left corner (220, 130) grabbed nearby and dropped 3 px off.
    let r = h.drag((226.0, 136.0), (144.0, 149.0), Modifiers::NONE);
    h.apply(&r);
    let p = h.v3(&a, "transform:position");
    assert!(close3(p, [235.0, 190.0, 0.0]), "{p:?}");
}

/// With a paint tool, double-clicking a layer opens it in the Layer panel
/// (paint goes there in AE); so does the Selection tool on a solid.
#[test]
fn paint_tools_and_the_selection_tool_open_the_layer_panel() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Brush);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(320.0, 180.0, Modifiers::NONE);
    h.click(320.0, 180.0, Modifiers::NONE);
    assert_eq!(h.session().lock().layer_panel, Some(solid.clone()));
    h.session().lock().layer_panel = None;
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.tools().lock().set(Tool::Selection);
    h.click(320.0, 180.0, Modifiers::NONE);
    h.click(320.0, 180.0, Modifiers::NONE);
    assert_eq!(h.session().lock().layer_panel, Some(solid));
}

/// AE 26.2 (measured): in the Composition panel a paint or Roto Brush click
/// selects the layer under the pointer (or nothing); a drag paints nothing,
/// opens no Layer panel and warns once a session, for all these tools. AE
/// ignores the later drags in silence; here they open the layer, and say so.
#[test]
fn paint_tools_select_on_click_and_warn_once_on_drag() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    let open = |h: &H| crate::dialogs::shared(&h.resources).lock().open.take();
    let idle = |h: &mut H| {
        for _ in 0..40 {
            h.frame(Vec::new(), Modifiers::NONE);
        }
    };
    h.tools().lock().set(Tool::Brush);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(320.0, 180.0, Modifiers::NONE);
    assert_eq!(h.session().lock().selected_layers, vec![solid.clone()]);
    idle(&mut h);
    h.click(20.0, 20.0, Modifiers::NONE);
    assert!(h.session().lock().selected_layers.is_empty());
    assert!(open(&h).is_none(), "a click does not warn");
    idle(&mut h);
    let r = h.drag((300.0, 170.0), (360.0, 200.0), Modifiers::NONE);
    h.apply(&r);
    assert!(matches!(
        open(&h),
        Some(crate::dialogs::Dialog::LayerPanelTools { never: false, layer: Some(l) }) if l == solid
    ));
    assert!(h.session().lock().selected_layers.is_empty());
    assert_eq!(h.session().lock().layer_panel, None);
    assert!(h.children(&solid).is_empty(), "nothing painted");
    // Once a session, for the other tools too.
    for tool in [Tool::Eraser, Tool::CloneStamp, Tool::RotoBrush] {
        idle(&mut h);
        h.tools().lock().set(tool);
        let r = h.drag((300.0, 170.0), (360.0, 200.0), Modifiers::NONE);
        assert!(open(&h).is_none(), "{tool:?} warned again");
        let said = |r: &bae_ui::PanelRequests| {
            r.invocations
                .iter()
                .any(|i| i.id == bae_ui::action::ids::NOTICE)
        };
        assert!(said(&r), "{tool:?} says nothing");
        assert_eq!(h.session().lock().layer_panel.take(), Some(solid.clone()));
        // Beside every layer there is nothing to open, but it is said.
        idle(&mut h);
        let r = h.drag((20.0, 20.0), (40.0, 40.0), Modifiers::NONE);
        assert!(said(&r), "{tool:?} says nothing beside the layers");
        assert_eq!(h.session().lock().layer_panel, None);
    }
}

/// Dragging a layer while previewing stops the preview and moves the layer
/// (AE).
#[test]
fn dragging_while_previewing_stops_and_moves() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    h.session().lock().play(&info);
    assert!(h.session().lock().is_playing());
    let r = h.drag((320.0, 180.0), (360.0, 200.0), Modifiers::NONE);
    assert!(!h.session().lock().is_playing(), "stopped");
    h.apply(&r);
    let p = h.v3(&a, "transform:position");
    assert!(close3(p, [360.0, 200.0, 0.0]), "{p:?}");
}

/// Holding an arrow key: the nudges add up, previewed, and become one undo
/// step when the key comes up.
#[test]
fn held_arrow_keys_nudge_in_one_step() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&a]);
    let key = |pressed| Event::Key {
        key: Key::ArrowRight,
        physical_key: None,
        pressed,
        repeat: !pressed,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![key(true)], Modifiers::NONE);
    for _ in 0..3 {
        let r = h.action_with(crate::tools::ids::NUDGE, json!({"dx": 1, "dy": 0}));
        assert!(r.invocations.is_empty());
        let r = h.frame(Vec::new(), Modifiers::NONE);
        assert!(r.invocations.is_empty(), "still held");
    }
    assert!(h.viewer.nudge.is_some(), "previewed");
    let r = h.frame(vec![key(false)], Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    assert!(close3(h.v3(&a, "transform:position"), [323.0, 180.0, 0.0]));
}

/// With the Pan Behind tool the arrow keys move the anchor point; the layer
/// stays where it is.
#[test]
fn pan_behind_nudges_the_anchor_point() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&a]);
    h.tools().lock().set(Tool::PanBehind);
    h.frame(Vec::new(), Modifiers::NONE);
    h.nudge(10.0, 0.0);
    assert!(close3(
        h.v3(&a, "transform:anchor_point"),
        [110.0, 50.0, 0.0]
    ));
    assert!(close3(h.v3(&a, "transform:position"), [330.0, 180.0, 0.0]));
}

/// Ctrl+T with mask vertices selected: Free Transform Points, not the Type
/// tool (AE).
#[test]
fn ctrl_t_on_a_selected_path_free_transforms_it() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.run(
        "mask.create",
        json!({"layer": a, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    h.select(&[&a]);
    h.tools().lock().set(Tool::Selection);
    // Vertex 0 at comp (370, 155).
    h.click(370.0, 155.0, Modifiers::NONE);
    assert_eq!(h.viewer.select.vertices.indices, [0]);
    tool_action(&h, crate::tools::ids::TYPE, json!({}));
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.tools().lock().current(), Tool::Selection);
    assert!(h.viewer.select.free.is_some(), "Free Transform Points");
    // Without a path selected, Ctrl+T is the Type tool.
    h.viewer.select.free = None;
    h.viewer.select.vertices.clear();
    h.frame(Vec::new(), Modifiers::NONE);
    tool_action(&h, crate::tools::ids::TYPE, json!({}));
    assert_eq!(h.tools().lock().current(), Tool::TypeHorizontal);
}

/// Snap to edges extended beyond layer bounds (off by default): another
/// layer's edge becomes a line across the comp.
#[test]
fn snapping_to_extended_edges_is_an_option() {
    let mut h = H::new();
    // B's right edge: x = 150, from y 130 to 230.
    let _b = h.solid([100.0, 100.0], [100.0, 180.0]);
    // A far below B: its left midpoint (220, 400).
    let a = h.solid([200.0, 100.0], [320.0, 400.0]);
    h.tools().lock().set(Tool::Selection);
    h.tools().lock().options.snapping = true;
    let drag = |h: &mut H| {
        let r = h.drag((228.0, 400.0), (161.0, 400.0), Modifiers::NONE);
        h.apply(&r);
        let p = h.v3(&a, "transform:position");
        h.stage.undo(&h.author).unwrap();
        p
    };
    // Off: 3 px from the extended edge, nothing to snap to.
    assert!(close3(drag(&mut h), [253.0, 400.0, 0.0]));
    h.tools().lock().options.snap_edges = true;
    let p = drag(&mut h);
    assert!(close3(p, [250.0, 400.0, 0.0]), "{p:?}");
}

/// Snap to features inside collapsed compositions (on by default): a
/// collapsed pre-comp's inner layers are targets.
#[test]
fn snapping_reaches_inside_collapsed_precomps() {
    let mut h = H::new();
    let inner = path(&h.run("comp.create", json!({"width": 640, "height": 360}))["path"]);
    // The inner solid's left midpoint: (390, 100).
    h.run(
        "layer.create",
        json!({"comp": inner, "kind": "solid", "size": [20, 20], "position": [400.0, 100.0]}),
    );
    let pc = path(
        &h.run(
            "layer.create",
            json!({"comp": h.comp, "kind": "pre_comp", "source": inner}),
        )["path"],
    );
    h.run(
        "layer.set_attr",
        json!({"layers": [pc], "attr": "collapse_transformation",
               "value": {"type": "bool", "value": true}}),
    );
    // A's right midpoint (200, 300) dropped 3 px from it.
    let a = h.solid([200.0, 100.0], [100.0, 300.0]);
    h.tools().lock().set(Tool::Selection);
    h.tools().lock().options.snapping = true;
    let drag = |h: &mut H| {
        let r = h.drag((192.0, 300.0), (379.0, 103.0), Modifiers::NONE);
        h.apply(&r);
        let p = h.v3(&a, "transform:position");
        h.stage.undo(&h.author).unwrap();
        p
    };
    let p = drag(&mut h);
    assert!(close3(p, [290.0, 100.0, 0.0]), "{p:?}");
    h.tools().lock().options.snap_features = false;
    let p = drag(&mut h);
    assert!(close3(p, [287.0, 103.0, 0.0]), "{p:?}");
}

#[test]
fn collapsed_child_wireframe_follows_the_preference() {
    let mut h = H::new();
    let inner = path(&h.run("comp.create", json!({"width":640,"height":360}))["path"]);
    h.run(
        "layer.create",
        json!({"comp":inner,"kind":"solid","size":[20,20],"position":[400,100]}),
    );
    let layer = path(
        &h.run(
            "layer.create",
            json!({"comp":h.comp,"kind":"pre_comp","source":inner}),
        )["path"],
    );
    h.select(&[&layer]);
    for (collapse, show) in [(true, true), (true, false), (false, true)] {
        h.run("layer.set_attr", json!({"layers":[layer],"attr":"collapse_transformation","value":{"type":"bool","value":collapse}}));
        let mut p = bae_prefs::Preferences::default();
        p.set("composition.show_bounding_box_precomp_layers", show);
        h.resources
            .insert(std::sync::Arc::new(bae_prefs::PrefsStore::new(p)));
        h.frame(Vec::new(), Modifiers::NONE);
        let corner = h.screen(390.0, 90.0);
        assert_eq!(h.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Path(path) if path.closed && path.fill == egui::Color32::TRANSPARENT && path.points.len() == 4 && path.points[0].distance(corner)<1.0)), collapse && show);
    }
}

/// Right-clicking a keyframe square on a motion path opens AE's keyframe
/// menu (and selects the keyframe), not the layer menu.
#[test]
fn right_clicking_a_motion_path_keyframe_opens_the_keyframe_menu() {
    let mut h = H::new();
    let l = h.solid([20.0, 20.0], [100.0, 100.0]);
    h.run(
        "attr.set_animated",
        json!({"path": l, "attr": "transform:position", "animated": true, "time": 0}),
    );
    let sec = bae_model::Time::FLICKS_PER_SECOND;
    for (t, x) in [(0, 100.0), (sec, 300.0)] {
        h.run(
            "attr.set_at",
            json!({"path": l, "attr": "transform:position", "time": t,
                   "value": {"type": "vec3", "value": [x, 100.0, 0.0]}}),
        );
    }
    h.select(&[&l]);
    // The current time away from the keyframe at 1 s.
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    h.session()
        .lock()
        .set_time(&info, bae_model::Time::from_seconds(0.25));
    h.frame(Vec::new(), Modifiers::NONE);
    h.right_click(300.0, 100.0);
    assert!(
        h.labeled("Toggle Hold Keyframe").is_some(),
        "the keyframe menu"
    );
    assert!(h.labeled("Mask").is_none(), "not the layer menu");
    let keys = h.session().lock().selected_keys.clone();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].time, bae_model::Time(sec));
}

/// AE's snapping radius: 13.3 points (13 snaps, 14 does not).
#[test]
fn snapping_reaches_13_points_not_14() {
    let mut h = H::new();
    // B's right midpoint: (150, 180).
    let _b = h.solid([100.0, 100.0], [100.0, 180.0]);
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Selection);
    h.tools().lock().options.snapping = true;
    let scale = h.viewer.last_view.unwrap().scale * h.ctx.pixels_per_point();
    assert!((scale - 1.0).abs() < 1e-4, "100 %: {scale}");
    // A's left midpoint (220, 180) dropped `gap` points right of 150.
    let drop = |h: &mut H, gap: f64| {
        let r = h.drag((228.0, 180.0), (158.0 + gap, 180.0), Modifiers::NONE);
        h.apply(&r);
        let x = h.v3(&a, "transform:position")[0];
        h.stage.undo(&h.author).unwrap();
        x
    };
    assert!((drop(&mut h, 13.0) - 250.0).abs() < 1e-6, "13 points snaps");
    assert!(
        (drop(&mut h, 14.0) - 264.0).abs() < 1e-6,
        "14 points does not"
    );
}

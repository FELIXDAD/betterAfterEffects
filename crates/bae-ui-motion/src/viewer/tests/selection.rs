//! Selection, Rotation and Pan Behind tools: moving, snapping, handles, marquee, nudging, mask vertices, picking under other layers.

use super::*;

#[test]
fn moving_layers_snaps_to_other_layers_and_the_comp() {
    let mut h = H::new();
    // B's right edge midpoint is at (150, 180).
    let b = h.solid([100.0, 100.0], [100.0, 180.0]);
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Selection);
    // Grabbed near its left edge midpoint (220, 180) but away from the scale
    // handle there, A moves by −67.
    let grab = (228.0, 180.0);
    let to = (161.0, 180.0);
    // Snapping off: the layer follows the pointer.
    let r = h.drag(grab, to, Modifiers::NONE);
    one(&r, "attr.set_many");
    h.apply(&r);
    assert!(close3(h.v3(&a, "transform:position"), [253.0, 180.0, 0.0]));
    assert_eq!(h.session().lock().selected_layers, std::slice::from_ref(&a));
    h.stage.undo(&h.author).unwrap();
    // On: the grabbed feature (left midpoint, 153) snaps to B's right midpoint.
    h.tools().lock().options.snapping = true;
    let r = h.drag(grab, to, Modifiers::NONE);
    h.apply(&r);
    assert!(
        close3(h.v3(&a, "transform:position"), [250.0, 180.0, 0.0]),
        "{:?}",
        h.v3(&a, "transform:position")
    );
    h.stage.undo(&h.author).unwrap();
    // Cmd/Ctrl inverts the switch while held.
    let r = h.drag(grab, to, Modifiers::COMMAND);
    h.apply(&r);
    assert!(close3(h.v3(&a, "transform:position"), [253.0, 180.0, 0.0]));
    h.stage.undo(&h.author).unwrap();
    // The comp frame is not a target (AE 26): 5 px from the left edge stays.
    let r = h.drag(grab, (13.0, 180.0), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(h.v3(&a, "transform:position"), [105.0, 180.0, 0.0]));
    let _ = b;
}

#[test]
fn bounding_box_handles_scale_around_the_anchor() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&a]);
    h.tools().lock().set(Tool::Selection);
    // Bottom-right corner (420, 230) out by (100, 50): twice the size.
    let r = h.drag((420.0, 230.0), (520.0, 280.0), Modifiers::NONE);
    one(&r, "attr.set_many");
    h.apply(&r);
    assert!(close3(h.v3(&a, "transform:scale"), [200.0, 200.0, 100.0]));
    assert!(
        close3(h.v3(&a, "transform:position"), [320.0, 180.0, 0.0]),
        "not moved"
    );
    h.stage.undo(&h.author).unwrap();
    // Shift keeps the proportions with the larger ratio (AE 26: 200 % × 120 %
    // becomes 200 % × 200 %).
    let r = h.drag((420.0, 230.0), (520.0, 240.0), Modifiers::SHIFT);
    h.apply(&r);
    let s = h.v3(&a, "transform:scale");
    assert!(
        (s[0] - 200.0).abs() < 0.01 && (s[0] - s[1]).abs() < 1e-9,
        "{s:?}"
    );
    h.stage.undo(&h.author).unwrap();
    // The right edge handle scales X only.
    let r = h.drag((420.0, 180.0), (470.0, 180.0), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(h.v3(&a, "transform:scale"), [150.0, 100.0, 100.0]));
    // One undo step.
    h.stage.undo(&h.author).unwrap();
    assert!(close3(h.v3(&a, "transform:scale"), [100.0, 100.0, 100.0]));
}

#[test]
fn marquee_selects_the_layers_it_touches() {
    let mut h = H::new();
    let b = h.solid([100.0, 100.0], [100.0, 100.0]);
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Selection);
    // AE: until the button goes up the layers it touches only show their
    // corners.
    h.drag_to((10.0, 10.0), (160.0, 160.0), Modifiers::NONE);
    assert!(h.session().lock().selected_layers.is_empty());
    assert_eq!(corner_marks(&h), 1);
    h.move_to(h.screen(240.0, 140.0), Modifiers::NONE, Vec::new());
    assert!(h.session().lock().selected_layers.is_empty());
    assert_eq!(corner_marks(&h), 2);
    let r = h.release((240.0, 140.0), Modifiers::NONE);
    assert!(r.invocations.is_empty());
    assert_eq!(h.session().lock().selected_layers, [a.clone(), b.clone()]);
    // Shift adds to the selection; a plain marquee in empty space replaces it.
    h.select(&[&a]);
    h.drag((10.0, 10.0), (60.0, 60.0), Modifiers::SHIFT);
    assert_eq!(h.session().lock().selected_layers, [a.clone(), b.clone()]);
    // A Shift-marquee over a selected layer deselects it (AE).
    h.drag((10.0, 10.0), (60.0, 60.0), Modifiers::SHIFT);
    assert_eq!(h.session().lock().selected_layers, std::slice::from_ref(&a));
    h.drag((600.0, 10.0), (630.0, 20.0), Modifiers::NONE);
    assert!(h.session().lock().selected_layers.is_empty());
}

#[test]
fn rotation_tool_rotates_around_the_anchor_shift_in_45_degree_steps() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Rotation);
    // A quarter turn clockwise around the anchor (320, 180).
    let r = h.drag((400.0, 180.0), (320.0, 260.0), Modifiers::NONE);
    one(&r, "attr.set_many");
    h.apply(&r);
    assert_eq!(h.session().lock().selected_layers, std::slice::from_ref(&a));
    assert!((float(h.value(&a, "transform:rotation")) - 90.0).abs() < 0.01);
    h.stage.undo(&h.author).unwrap();
    let r = h.drag((400.0, 180.0), (330.0, 260.0), Modifiers::SHIFT);
    h.apply(&r);
    assert!((float(h.value(&a, "transform:rotation")) - 90.0).abs() < 1e-9);
    h.stage.undo(&h.author).unwrap();
    let r = h.drag((400.0, 180.0), (390.0, 230.0), Modifiers::SHIFT);
    h.apply(&r);
    assert!((float(h.value(&a, "transform:rotation")) - 45.0).abs() < 1e-9);
}

#[test]
fn pan_behind_moves_the_anchor_or_pans_the_content() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&a]);
    h.tools().lock().set(Tool::PanBehind);
    // Dragging the anchor point: it moves, the layer stays where it is.
    let r = h.drag((320.0, 180.0), (370.0, 200.0), Modifiers::NONE);
    one(&r, "attr.set_many");
    h.apply(&r);
    assert!(close3(
        h.v3(&a, "transform:anchor_point"),
        [150.0, 70.0, 0.0]
    ));
    assert!(close3(h.v3(&a, "transform:position"), [370.0, 200.0, 0.0]));
    h.stage.undo(&h.author).unwrap();
    // Alt/Opt-drag: only the anchor point changes, the layer shifts with it.
    let r = h.drag((320.0, 180.0), (370.0, 200.0), Modifiers::ALT);
    h.apply(&r);
    assert!(close3(
        h.v3(&a, "transform:anchor_point"),
        [150.0, 70.0, 0.0]
    ));
    assert!(close3(h.v3(&a, "transform:position"), [320.0, 180.0, 0.0]));
    h.stage.undo(&h.author).unwrap();
    // Dragging elsewhere on the layer: the content pans behind the anchor,
    // its masks stay where they are in the comp (AE).
    h.run(
        "mask.create",
        json!({"layer": a, "kind": "rect", "position": [100.0, 50.0], "size": [40.0, 20.0]}),
    );
    let mask = h.children(&a.child("masks").unwrap())[0].clone();
    let before = h.bezier(&mask).vertices[0];
    let r = h.drag((250.0, 150.0), (300.0, 170.0), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(
        h.v3(&a, "transform:anchor_point"),
        [50.0, 30.0, 0.0]
    ));
    assert!(close3(h.v3(&a, "transform:position"), [320.0, 180.0, 0.0]));
    let after = h.bezier(&mask).vertices[0];
    assert_eq!(
        [after[0] + 50.0, after[1] + 20.0],
        before,
        "the mask keeps its place"
    );
    // Cmd/Ctrl double-click on the tool button: the anchor goes to the center
    // of what the mask shows (AE 26.2.1), where it is already.
    h.tools().lock().center_anchor_request = true;
    let r = h.frame(Vec::new(), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(
        h.v3(&a, "transform:anchor_point"),
        [50.0, 30.0, 0.0]
    ));
    // Without the mask: back to the center of the layer.
    h.run("content.delete", json!({"prims": [mask]}));
    h.tools().lock().center_anchor_request = true;
    let r = h.frame(Vec::new(), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(
        h.v3(&a, "transform:anchor_point"),
        [100.0, 50.0, 0.0]
    ));
    // The content moved by (50, 20): its center is at (370, 200) in the comp.
    assert!(close3(h.v3(&a, "transform:position"), [370.0, 200.0, 0.0]));
}

/// Layer > Transform > Center Anchor Point in Layer Content on a masked,
/// turned, mirrored and parented solid: AE 26.2.1 takes the middle of what the
/// masks leave (300 × 200 with a mask 100..350 × 80..300: 200, 140), and the
/// layer stays where it is.
#[test]
fn centering_the_anchor_point_counts_masks_and_moves_nothing() {
    let mut h = H::new();
    let parent = h.solid([50.0, 50.0], [200.0, 100.0]);
    let a = h.solid([300.0, 200.0], [320.0, 180.0]);
    for (layer, attr, value) in [
        (
            &parent,
            "transform:rotation",
            json!({"type": "float", "value": 30.0}),
        ),
        (
            &parent,
            "transform:scale",
            json!({"type": "vec3", "value": [130.0, 70.0, 100.0]}),
        ),
        (
            &a,
            "transform:rotation",
            json!({"type": "float", "value": -40.0}),
        ),
        (
            &a,
            "transform:scale",
            json!({"type": "vec3", "value": [-90.0, 110.0, 100.0]}),
        ),
        (&a, "parent", json!({"type": "prim_ref", "value": parent})),
    ] {
        h.run(
            "attr.set",
            json!({"path": layer, "attr": attr, "value": value}),
        );
    }
    h.run(
        "mask.create",
        json!({"layer": a, "kind": "rect", "position": [225.0, 190.0], "size": [250.0, 220.0]}),
    );
    h.select(&[&a]);
    let corner = |h: &H| {
        let comp = bae_anim::Evaluator::new()
            .evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO)
            .unwrap();
        let layer = comp.layer(&a).unwrap();
        let point = bae_anim::glam::DVec3::new(20.0, 30.0, 0.0);
        layer.world_matrix.transform_point3(point).to_array()
    };
    let before = corner(&h);
    h.tools().lock().center_anchor_request = true;
    let r = h.frame(Vec::new(), Modifiers::NONE);
    h.apply(&r);
    let anchor = h.v3(&a, "transform:anchor_point");
    assert!(close3(anchor, [200.0, 140.0, 0.0]), "{anchor:?}");
    let after = corner(&h);
    assert!(close3(after, before), "{after:?}, was at {before:?}");
}

#[test]
fn arrow_keys_nudge_by_screen_pixels() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&a]);
    h.nudge(1.0, 0.0);
    assert!(close3(h.v3(&a, "transform:position"), [321.0, 180.0, 0.0]));
    h.nudge(0.0, -10.0);
    assert!(close3(h.v3(&a, "transform:position"), [321.0, 170.0, 0.0]));
    // At 200 % one screen pixel is half a comp pixel.
    h.viewer.zoom = Some(2.0);
    h.frame(Vec::new(), Modifiers::NONE);
    h.nudge(-1.0, 0.0);
    assert!(close3(h.v3(&a, "transform:position"), [320.5, 170.0, 0.0]));
    // From another panel the tool handler does the same at the viewer's
    // magnification.
    let mut requests = PanelRequests::default();
    let pid = PanelId::new("timeline");
    {
        let mut cx = PanelContext::new(
            &pid,
            "Timeline",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        use bae_ui::ActionHandler as _;
        let inv = Invocation::with_params(crate::tools::ids::NUDGE, json!({"dx": 0, "dy": 1}));
        assert!(crate::tools::ToolActions.handle(&inv, &mut cx));
    }
    h.apply(&requests);
    assert!(close3(h.v3(&a, "transform:position"), [320.5, 170.5, 0.0]));
}

#[test]
fn selection_tool_edits_mask_vertices() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.run(
        "mask.create",
        json!({"layer": a, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    let mask = h.children(&a.child("masks").unwrap())[0].clone();
    h.select(&[&a]);
    h.tools().lock().set(Tool::Selection);
    // Vertex 0 (top right, layer (150, 25)) is at comp (370, 155).
    let r = h.click(370.0, 155.0, Modifiers::NONE);
    assert!(r.invocations.is_empty());
    assert_eq!(h.viewer.select.vertices.indices, [0]);
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&a),
        "layer stays selected"
    );
    let r = h.drag((370.0, 155.0), (390.0, 165.0), Modifiers::NONE);
    one(&r, "path.set_vertices");
    h.apply(&r);
    let b = h.bezier(&mask);
    assert!(near(b.vertices[0], [170.0, 35.0]), "{:?}", b.vertices);
    assert!(
        close3(h.v3(&a, "transform:position"), [320.0, 180.0, 0.0]),
        "layer not moved"
    );
    // Arrow keys move the selected vertex, Delete removes it.
    h.nudge(0.0, 1.0);
    assert!(near(h.bezier(&mask).vertices[0], [170.0, 36.0]));
    let r = h.action_with(crate::actions::ids::DELETE, json!({}));
    one(&r, "path.set_vertices");
    h.apply(&r);
    assert_eq!(h.bezier(&mask).vertices.len(), 3);
    assert!(h.viewer.select.vertices.is_empty());
    // Clicking empty space deselects the layer (and its vertices).
    h.click(600.0, 20.0, Modifiers::NONE);
    assert!(h.session().lock().selected_layers.is_empty());
}

/// #400: with a layer selected, the viewer edits it even where layers above it
/// cover it; a click on empty space deselects, and then a click picks the
/// topmost layer.
#[test]
fn the_viewer_edits_the_selected_layer_under_others() {
    let mut h = H::new();
    let bottom = h.solid([200.0, 200.0], [320.0, 180.0]);
    let top = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.select(&[&bottom]);
    h.frame(Vec::new(), Modifiers::NONE);
    let r = h.drag((320.0, 180.0), (340.0, 180.0), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(
        h.v3(&bottom, "transform:position"),
        [340.0, 180.0, 0.0]
    ));
    assert!(close3(
        h.v3(&top, "transform:position"),
        [320.0, 180.0, 0.0]
    ));
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&bottom)
    );
    // Outside every layer: nothing selected; then the topmost layer.
    h.click(10.0, 10.0, Modifiers::NONE);
    assert!(h.session().lock().selected_layers.is_empty());
    h.click(320.0, 180.0, Modifiers::NONE);
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&top)
    );
}

/// #400: with the Selection tool, double-clicking a shape layer selects the
/// group under the pointer, a double-click on its path then puts the path in
/// Free Transform (AE 26, recorded); double-clicking a text layer edits its text.
#[test]
fn double_clicking_shape_and_text_layers_edits_them() {
    let mut h = H::new();
    h.tools().lock().options.bezier_path = true;
    let r = h.draw(Tool::Rectangle, (200.0, 100.0), (300.0, 200.0));
    h.apply(&r);
    h.session().lock().selected_layers.clear();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(h.viewer.select.group.is_some(), "the group is selected");
    assert!(h.viewer.select.free.is_none());
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(200.0, 125.0, Modifiers::NONE);
    h.click(200.0, 125.0, Modifiers::NONE);
    assert!(h.viewer.select.free.is_some(), "Free Transform");
    // A text layer: the Type tool edits it.
    let text = path(
        &h.run(
            "layer.create",
            json!({"comp": h.comp, "kind": "text", "text": "Hello World"}),
        )["path"],
    );
    h.viewer.select.free = None;
    h.select(&[&text]);
    // Long enough after the last clicks that these are a new double-click.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let l = {
        let comp = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
        let (a, b) = crate::render::layer_bounds(comp.layer(&text).unwrap()).unwrap();
        let m = comp.layer(&text).unwrap().world_matrix;
        let c = m.transform_point3(((a + b) / 2.0).extend(0.0));
        (c.x, c.y)
    };
    h.click(l.0, l.1, Modifiers::NONE);
    h.click(l.0, l.1, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.tools().lock().current(), Tool::TypeHorizontal);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&text));
}

/// AE 26.2: a double-click on a text layer with the Selection tool edits it
/// with all of its text selected (typing replaces it), as the Timeline's
/// double-click does.
#[test]
fn double_clicking_text_selects_all_of_it() {
    let mut h = H::new();
    let text = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Hello", "position": [100.0, 200.0]}),
        )["path"],
    );
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(110.0, 180.0, Modifiers::NONE);
    h.click(110.0, 180.0, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&text));
    assert_eq!(h.session().lock().text_range(Some(&text)), Some(0..5));
    let r = h.type_text(vec![Event::Text("Bye".into())]);
    assert!(r.invocations.is_empty());
    assert_eq!(one(&h.commit_text(), "text.set_text")["text"], "Bye");
}

/// The bar's Toggle Mask and Shape Path Visibility off: mask paths are not
/// shown, so their vertices cannot be picked.
#[test]
fn hidden_mask_paths_have_no_vertices_to_pick() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.run(
        "mask.create",
        json!({"layer": a, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    h.select(&[&a]);
    h.tools().lock().set(Tool::Selection);
    h.session().lock().view_options.paths = false;
    h.click(370.0, 155.0, Modifiers::NONE);
    assert!(h.viewer.select.vertices.indices.is_empty());
    h.session().lock().view_options.paths = true;
    h.click(370.0, 155.0, Modifiers::NONE);
    assert_eq!(h.viewer.select.vertices.indices, [0]);
    // A locked mask's vertices cannot be picked either (AE).
    let mask = h.children(&a.child("masks").unwrap())[0].clone();
    h.run(
        "attr.set",
        json!({"path": mask, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    h.viewer.select.vertices.indices.clear();
    h.click(370.0, 155.0, Modifiers::NONE);
    assert!(h.viewer.select.vertices.indices.is_empty());
}

/// #400: double-clicking a parametric shape selects its group (AE): its box
/// moves the group, not the layer.
#[test]
fn double_clicking_a_parametric_shape_selects_its_group() {
    let mut h = H::new();
    let r = h.draw(Tool::Rectangle, (200.0, 100.0), (300.0, 200.0));
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let group = h.contents(&layer)[0].clone();
    let before = vec2v(h.value(&group, "transform:position"));
    let layer_pos = h.v3(&layer, "transform:position");
    h.session().lock().selected_layers.clear();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    assert_eq!(h.viewer.select.group.as_ref(), Some(&group));
    let r = h.drag((250.0, 150.0), (280.0, 160.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    h.apply(&r);
    let after = vec2v(h.value(&group, "transform:position"));
    assert!(
        close(after, [before[0] + 30.0, before[1] + 10.0]),
        "{before:?} → {after:?}"
    );
    assert_eq!(
        h.v3(&layer, "transform:position"),
        layer_pos,
        "the layer stays"
    );
}

/// While mask or shape vertices are dragged, the picture follows (#593): the
/// preview goes into the evaluated comp's mask shape and Path item.
#[test]
fn edited_paths_show_in_the_evaluated_comp() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.run(
        "mask.create",
        json!({"layer": solid, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    let mask = h.children(&solid.child("masks").unwrap())[0].clone();
    let out = h.run(
        "shape.add",
        json!({"comp": h.comp, "kind": "rect", "bezier": true,
               "position": [0.0, 0.0], "size": [100.0, 50.0]}),
    );
    let group = path(&out["group"]);
    let item = h.children(&group.child("contents").unwrap())[0].clone();
    let moved = BezierPath {
        vertices: vec![[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]],
        in_tangents: vec![[0.0, 0.0]; 3],
        out_tangents: vec![[0.0, 0.0]; 3],
        closed: true,
        ..BezierPath::default()
    };
    let mut comp = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
    crate::viewer::overlay::apply_path_preview(&mut comp, &mask, &moved);
    crate::viewer::overlay::apply_path_preview(&mut comp, &item, &moved);
    let m = comp
        .layers
        .iter()
        .flat_map(|l| &l.masks)
        .find(|m| m.path == mask)
        .expect("mask");
    assert_eq!(m.shape, moved);
    fn find<'a>(
        items: &'a [bae_anim::EvaluatedPrim],
        p: &PrimPath,
    ) -> Option<&'a bae_anim::EvaluatedPrim> {
        items
            .iter()
            .find_map(|i| (i.path == *p).then_some(i).or_else(|| find(&i.children, p)))
    }
    let e = comp
        .layers
        .iter()
        .find_map(|l| find(&l.contents, &item))
        .expect("path item");
    assert_eq!(e.get("path"), Some(&Value::Bezier(moved.into())));
}

/// AE: a path just drawn with the Pen stays selected, so after V its vertices
/// drag at once and a marquee (even from inside the shape) selects vertices;
/// a marquee around none leaves point editing, back to the layer.
#[test]
fn pen_paths_edit_point_by_point_with_the_selection_tool() {
    let mut h = H::new();
    h.tools().lock().set(Tool::Pen);
    for (x, y) in [
        (200.0, 100.0),
        (300.0, 100.0),
        (300.0, 200.0),
        (200.0, 200.0),
        (200.0, 100.0),
    ] {
        let r = h.click(x, y, Modifiers::NONE);
        h.apply(&r);
    }
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let group = h.contents(&layer)[0].clone();
    let path = h.contents(&group)[0].clone();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    // Drag the top-right vertex.
    let r = h.drag((300.0, 100.0), (320.0, 90.0), Modifiers::NONE);
    h.apply(&r);
    let vertices = |h: &H| match h.value(&path, "path") {
        Some(Value::Bezier(b)) => b.vertices.clone(),
        other => panic!("{other:?}"),
    };
    assert!(
        vertices(&h)
            .iter()
            .any(|v| v[0].abs() < 0.5 && (v[1] + 90.0).abs() < 0.5),
        "{:?}",
        vertices(&h)
    );
    // A marquee from inside the shape around the two bottom vertices.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.drag((250.0, 150.0), (180.0, 220.0), Modifiers::NONE);
    let mut sel = h.viewer.select.vertices.indices.clone();
    sel.sort_unstable();
    assert_eq!(h.viewer.select.vertices.prim.as_ref(), Some(&path));
    assert_eq!(sel.len(), 1, "only the bottom-left vertex: {sel:?}");
    h.drag((350.0, 250.0), (150.0, 160.0), Modifiers::NONE);
    assert_eq!(h.viewer.select.vertices.indices.len(), 2);
    // Around no vertex: point editing ends, the layer stays selected.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.drag((240.0, 140.0), (260.0, 160.0), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(h.viewer.select.vertices.is_empty());
    assert_eq!(h.session().lock().selected_layers, [layer]);
    assert!(h.session().lock().selected_groups.is_empty());
}

/// AE: with the Selection tool a click on a mask's segment selects that
/// segment (its two vertices), also before any point of it is selected.
#[test]
fn clicking_a_mask_segment_selects_it() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.run(
        "mask.create",
        json!({"layer": a, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    h.select(&[&a]);
    h.tools().lock().set(Tool::Selection);
    assert!(h.viewer.select.vertices.indices.is_empty());
    // The mask's top edge runs along comp y 155.
    h.click(320.0, 155.0, Modifiers::NONE);
    let mut sel = h.viewer.select.vertices.indices.clone();
    sel.sort();
    assert_eq!(sel.len(), 2, "{sel:?}");
    let mask = h.children(&a.child("masks").unwrap())[0].clone();
    let b = h.bezier(&mask);
    for i in sel {
        assert!(
            (b.vertices[i][1] + 130.0 - 155.0).abs() < 1e-6,
            "a vertex of the top edge"
        );
    }
}

/// A solid at comp (220…420, 130…230) with 40 × 40 rect masks centered at
/// the layer points `centers`.
fn masked_solid(h: &mut H, centers: &[[f64; 2]]) -> (PrimPath, Vec<PrimPath>) {
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    for c in centers {
        h.run(
            "mask.create",
            json!({"layer": a, "kind": "rect", "position": c, "size": [40.0, 40.0]}),
        );
    }
    let masks = h.children(&a.child("masks").unwrap());
    h.select(&[&a]);
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    (a, masks)
}

fn mask_rows(h: &H) -> Vec<PrimPath> {
    h.session()
        .lock()
        .selected_groups
        .iter()
        .filter_map(|id| crate::session::group_prim(id))
        .collect()
}

/// AE: Alt-clicking a mask's segment or vertex selects the whole mask (its
/// Timeline row), Alt+Shift-click adds masks; dragging a vertex of either
/// moves both masks, one undo step; a click on a vertex then selects only it.
#[test]
fn alt_click_selects_whole_masks_that_move_together() {
    let mut h = H::new();
    // Comp (250…290, 160…200) and (350…390, 160…200).
    let (_, masks) = masked_solid(&mut h, &[[50.0, 50.0], [150.0, 50.0]]);
    let (m1, m2) = (masks[0].clone(), masks[1].clone());
    h.click(270.0, 160.0, Modifiers::ALT);
    assert_eq!(mask_rows(&h), std::slice::from_ref(&m1));
    assert!(h.viewer.select.vertices.is_empty());
    h.click(350.0, 160.0, Modifiers::ALT | Modifiers::SHIFT);
    assert_eq!(mask_rows(&h), [m1.clone(), m2.clone()]);
    let (b1, b2) = (h.bezier(&m1), h.bezier(&m2));
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let r = h.drag((290.0, 200.0), (300.0, 205.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 2, "{:?}", r.invocations);
    h.apply(&r);
    for (m, b) in [(&m1, &b1), (&m2, &b2)] {
        let now = h.bezier(m);
        for (v, w) in now.vertices.iter().zip(&b.vertices) {
            assert!(near(*v, [w[0] + 10.0, w[1] + 5.0]), "{m}: {v:?} from {w:?}");
        }
    }
    h.stage.undo(&h.author).unwrap();
    assert_eq!((h.bezier(&m1), h.bezier(&m2)), (b1, b2));
    // A click on a vertex of a whole mask: only that vertex.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(350.0, 160.0, Modifiers::NONE);
    assert!(mask_rows(&h).is_empty());
    assert_eq!(h.viewer.select.vertices.prim.as_ref(), Some(&m2));
    assert_eq!(h.viewer.select.vertices.indices.len(), 1);
}

/// AE: Select All with part of a mask selected selects the whole mask, again
/// every mask on the layer, again the layers; Deselect All deselects the
/// masks only.
#[test]
fn select_all_escalates_from_a_point_to_masks_to_layers() {
    let mut h = H::new();
    let (a, masks) = masked_solid(&mut h, &[[50.0, 50.0], [150.0, 50.0]]);
    let b = h.solid([50.0, 50.0], [600.0, 400.0]);
    h.click(250.0, 160.0, Modifiers::NONE);
    assert_eq!(h.viewer.select.vertices.prim.as_ref(), Some(&masks[0]));
    assert!(h.action(crate::actions::ids::SELECT_ALL));
    assert_eq!(mask_rows(&h), [masks[0].clone()]);
    assert!(h.viewer.select.vertices.is_empty());
    h.frame(Vec::new(), Modifiers::NONE);
    h.action(crate::actions::ids::SELECT_ALL);
    assert_eq!(mask_rows(&h), masks);
    h.frame(Vec::new(), Modifiers::NONE);
    h.action(crate::actions::ids::SELECT_ALL);
    assert!(mask_rows(&h).is_empty());
    let mut layers = h.session().lock().selected_layers.clone();
    layers.sort();
    let mut both = vec![a.clone(), b];
    both.sort();
    assert_eq!(layers, both);
    // Deselect All with a mask selected: the mask only.
    h.select(&[&a]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(270.0, 160.0, Modifiers::ALT);
    assert!(h.action(crate::actions::ids::DESELECT_ALL));
    assert!(mask_rows(&h).is_empty());
    assert_eq!(h.session().lock().selected_layers, [a]);
}

/// AE: Select All with a shape path's vertex selected selects all its
/// vertices, again all the layer's shapes.
#[test]
fn select_all_on_a_shape_path_selects_its_vertices_then_the_shapes() {
    let mut h = H::new();
    h.tools().lock().set(Tool::Pen);
    for (x, y) in [
        (200.0, 100.0),
        (300.0, 100.0),
        (300.0, 200.0),
        (200.0, 200.0),
        (200.0, 100.0),
    ] {
        let r = h.click(x, y, Modifiers::NONE);
        h.apply(&r);
    }
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let group = h.contents(&layer)[0].clone();
    let path = h.contents(&group)[0].clone();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(300.0, 100.0, Modifiers::NONE);
    assert_eq!(h.viewer.select.vertices.indices.len(), 1);
    assert!(h.action(crate::actions::ids::SELECT_ALL));
    assert_eq!(h.viewer.select.vertices.prim.as_ref(), Some(&path));
    assert_eq!(h.viewer.select.vertices.indices.len(), 4);
    assert!(h.action(crate::actions::ids::SELECT_ALL));
    assert!(h.viewer.select.vertices.is_empty());
    assert_eq!(
        h.session().lock().selected_groups,
        [format!("{layer}#{group}")]
    );
}

/// AE: Alt+` selects the next mask on the layer, Shift+Alt+` the previous
/// one; they wrap around.
#[test]
fn alt_accent_grave_steps_through_the_masks() {
    let mut h = H::new();
    let (_, masks) = masked_solid(&mut h, &[[30.0, 30.0], [100.0, 50.0], [170.0, 70.0]]);
    let next = crate::viewer::SELECT_NEXT_MASK;
    let previous = crate::viewer::SELECT_PREVIOUS_MASK;
    for (id, at) in [
        (next, 0),
        (next, 1),
        (next, 2),
        (next, 0),
        (previous, 2),
        (previous, 1),
    ] {
        assert!(h.action(id));
        assert_eq!(mask_rows(&h), [masks[at].clone()], "{id}");
        h.frame(Vec::new(), Modifiers::NONE);
    }
}

/// AE: each double-click on a shape goes one group level deeper; Cmd/Ctrl
/// (the Direct Selection tool) selects the innermost group at once; with a
/// group selected, a click on a group beside it selects that one.
#[test]
fn double_clicks_go_deeper_and_direct_selection_picks_the_innermost_group() {
    let mut h = H::new();
    let r = h.draw(Tool::Rectangle, (200.0, 100.0), (300.0, 200.0));
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    h.select(&[&layer]);
    let r = h.draw(Tool::Rectangle, (350.0, 100.0), (450.0, 200.0));
    h.apply(&r);
    let rects = h.contents(&layer);
    assert_eq!(rects.len(), 2, "{rects:?}");
    let out = h.run("shape.group", json!({ "items": rects }));
    let outer = path(&out["prims"][0]);
    let inner = h.contents(&outer);
    h.select(&[&layer]);
    h.session().lock().selected_groups.clear();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    assert_eq!(h.viewer.select.group.as_ref(), Some(&outer));
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(250.0, 150.0, Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    let left = inner
        .iter()
        .find(|g| h.viewer.select.group.as_ref() == Some(*g))
        .cloned()
        .expect("an inner group");
    // A click on the group beside it.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(400.0, 150.0, Modifiers::NONE);
    let right = h.viewer.select.group.clone().expect("a group");
    assert!(inner.contains(&right) && right != left, "{right}");
    // Direct Selection from nothing selected.
    h.session().lock().selected_groups.clear();
    h.session().lock().selected_layers.clear();
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(250.0, 150.0, Modifiers::COMMAND);
    assert_eq!(h.viewer.select.group.as_ref(), Some(&left));
    assert_eq!(
        h.session().lock().selected_groups,
        [format!("{layer}#{left}")]
    );
}

/// AE: Shift-click adds shape groups; every selected group shows its box,
/// and a drag moves or scales them all (each about its own anchor), one
/// undo step.
#[test]
fn shift_click_selects_several_groups_that_transform_together() {
    let mut h = H::new();
    let r = h.draw(Tool::Rectangle, (200.0, 100.0), (300.0, 200.0));
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    h.select(&[&layer]);
    let r = h.draw(Tool::Rectangle, (350.0, 100.0), (450.0, 200.0));
    h.apply(&r);
    let (a, b) = {
        let g = h.contents(&layer);
        (g[0].clone(), g[1].clone())
    };
    h.select(&[&layer]);
    h.session().lock().selected_groups.clear();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    h.click(250.0, 150.0, Modifiers::NONE);
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(400.0, 150.0, Modifiers::SHIFT);
    let mut groups = h.viewer.select.groups.clone();
    groups.sort();
    let mut both = vec![a.clone(), b.clone()];
    both.sort();
    assert_eq!(groups, both);
    let pos = |h: &H, g: &PrimPath| vec2v(h.value(g, "transform:position"));
    let (pa, pb) = (pos(&h, &a), pos(&h, &b));
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let r = h.drag((250.0, 150.0), (260.0, 170.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    h.apply(&r);
    assert!(close(pos(&h, &a), [pa[0] + 10.0, pa[1] + 20.0]));
    assert!(close(pos(&h, &b), [pb[0] + 10.0, pb[1] + 20.0]));
    h.stage.undo(&h.author).unwrap();
    assert!(close(pos(&h, &a), pa) && close(pos(&h, &b), pb));
    // A's right edge handle: both groups scale by the same factor.
    h.frame(Vec::new(), Modifiers::NONE);
    let r = h.drag((300.0, 150.0), (350.0, 150.0), Modifiers::NONE);
    h.apply(&r);
    let scale = |h: &H, g: &PrimPath| vec2v(h.value(g, "transform:scale"));
    let (sa, sb) = (scale(&h, &a), scale(&h, &b));
    assert!(sa[0] > 100.0 && close(sa, sb), "{sa:?} {sb:?}");
    assert!(close(pos(&h, &b), pb), "each about its own anchor");
}

/// AE: Alt-dragging a selected group's box leaves the group and moves a copy
/// of it, which becomes the selected group; one undo step.
#[test]
fn alt_dragging_a_group_moves_a_copy() {
    let mut h = H::new();
    let r = h.draw(Tool::Rectangle, (200.0, 100.0), (300.0, 200.0));
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let group = h.contents(&layer)[0].clone();
    let before = vec2v(h.value(&group, "transform:position"));
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.select.groups, std::slice::from_ref(&group));
    let r = h.drag((250.0, 150.0), (280.0, 160.0), Modifiers::ALT);
    assert_eq!(one(&r, "content.duplicate")["prims"], json!([group]));
    h.apply(&r);
    let groups = h.contents(&layer);
    assert_eq!(groups.len(), 2);
    let copy = groups.iter().find(|g| **g != group).unwrap().clone();
    assert!(close(vec2v(h.value(&group, "transform:position")), before));
    assert!(close(
        vec2v(h.value(&copy, "transform:position")),
        [before[0] + 30.0, before[1] + 10.0]
    ));
    assert_eq!(h.viewer.select.groups, [copy]);
    h.stage.undo(&h.author).unwrap();
    assert_eq!(h.contents(&layer), [group]);
}

/// AE 26.2: dragging the anchor point with the Pan Behind tool reports
/// "Position Delta (with Anchor Point):" in the Info panel, and it stays.
#[test]
fn pan_behind_anchor_drags_report_the_position_delta() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&a]);
    h.tools().lock().set(Tool::PanBehind);
    h.frame(Vec::new(), Modifiers::NONE);
    let r = h.drag((320.0, 180.0), (350.0, 200.0), Modifiers::NONE);
    h.apply(&r);
    let (layers, note) = h.session().lock().info.note.clone().expect("a note");
    assert_eq!(layers, [a]);
    assert_eq!(
        note,
        "Position Delta (with Anchor Point):\nPosition: 30.0, 20.0"
    );
}

/// AE 26.2: with Shift the Hand tool pans 11 times as far as the pointer.
#[test]
fn shift_makes_the_hand_tool_pan_faster() {
    let mut h = H::new();
    h.viewer.zoom = Some(1.0);
    h.tools().lock().set(Tool::Hand);
    h.frame(Vec::new(), Modifiers::NONE);
    let pan = |h: &H| h.viewer.pan;
    let before = pan(&h);
    h.drag((300.0, 200.0), (310.0, 200.0), Modifiers::NONE);
    let plain = pan(&h) - before;
    let before = pan(&h);
    h.drag((300.0, 200.0), (310.0, 200.0), Modifiers::SHIFT);
    let fast = pan(&h) - before;
    assert!(
        plain.x > 0.0 && (fast.x / plain.x - 11.0).abs() < 0.2,
        "{plain:?} {fast:?}"
    );
}

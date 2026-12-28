//! Drag-and-drop feedback over the viewer, and moving items into folders.

use super::*;
use crate::project::ItemDrag;

/// A comp dragged over the viewer is taken (its box shows where it lands); a
/// folder or the comp itself is not; a drop makes it a layer at the pointer.
#[test]
fn dragged_items_are_taken_where_they_can_become_layers() {
    let mut h = H::new();
    let other = path(
        &h.run(
            "comp.create",
            json!({"width": 320, "height": 180, "name": "Other"}),
        )["path"],
    );
    let folder = path(&h.run("folder.create", json!({"name": "Folder"}))["path"]);
    crate::drag_feedback::install(&h.ctx);
    let at = h.screen(320.0, 180.0);
    let over = |h: &mut H, items: Vec<PrimPath>| {
        egui::DragAndDrop::set_payload(&h.ctx, ItemDrag(items));
        h.move_to(at, Modifiers::NONE, Vec::new());
        crate::drag_feedback::accepted(&h.ctx)
    };
    assert!(!over(&mut h, vec![folder]), "a folder is not a layer");
    let comp = h.comp.clone();
    assert!(!over(&mut h, vec![comp]), "not the comp into itself");
    assert!(over(&mut h, vec![other.clone()]));
    let r = h.pointer_button(at, false, Modifiers::NONE);
    let made = r
        .invocations
        .iter()
        .find(|i| i.params["source"] == json!(other))
        .expect("a layer of the dropped comp");
    assert_eq!(made.params["position"], json!([320.0, 180.0]));
}

/// What others see of a drag does not depend on a second viewer, whichever is
/// drawn first, and is gone once the layer is let go.
#[test]
fn a_second_viewer_keeps_the_drag_others_see() {
    for second_first in [false, true] {
        let mut h = H::new();
        let layer = h.solid([200.0, 100.0], [320.0, 180.0]);
        h.side = Some(Box::new(CompositionViewer::new(None)));
        h.side_first = second_first;
        h.tools().lock().set(Tool::Selection);
        // As the app does before it draws the panels.
        let begin = |h: &H| {
            let session = h.session();
            session
                .lock()
                .animate_peers(&h.stage, std::time::Instant::now());
        };
        h.frame(Vec::new(), Modifiers::NONE);
        h.drag_to((300.0, 170.0), (340.0, 170.0), Modifiers::NONE);
        begin(&h);
        let at = h.screen(341.0, 170.0);
        h.move_to(at, Modifiers::NONE, Vec::new());
        let seen = h.session().lock().drag_samples();
        assert_eq!(seen.len(), 1, "{second_first}: {seen:?}");
        assert_eq!(seen[0].path, layer);
        h.release((341.0, 170.0), Modifiers::NONE);
        begin(&h);
        h.frame(Vec::new(), Modifiers::NONE);
        assert!(h.session().lock().drag_samples().is_empty());
    }
}

/// Items moved into a folder keep everything that points at them.
#[test]
fn moving_an_item_into_a_folder_keeps_its_layers() {
    let mut h = H::new();
    let other = path(
        &h.run(
            "comp.create",
            json!({"width": 320, "height": 180, "name": "Other"}),
        )["path"],
    );
    let layer = path(
        &h.run(
            "layer.create",
            json!({"comp": h.comp, "kind": "pre_comp", "source": other}),
        )["path"],
    );
    let folder = path(&h.run("folder.create", json!({"name": "Folder"}))["path"]);
    let out = h.run("item.move", json!({"items": [other], "folder": folder}));
    let moved = path(&out["paths"][0]);
    assert_eq!(moved.parent(), Some(folder.clone()));
    assert!(query::comp_info(&h.stage, &moved).is_some());
    assert_eq!(
        h.value(&layer, "source"),
        Some(Value::PrimRef(moved.clone()))
    );
    // A folder does not go into itself.
    let refused = h.reg.execute(
        &mut h.stage,
        &h.author,
        "item.move",
        json!({"items": [folder], "folder": folder}),
    );
    assert!(refused.is_err());
    // Back to the top of the project.
    let out = h.run("item.move", json!({"items": [moved]}));
    assert_eq!(path(&out["paths"][0]).parent(), Some(PrimPath::root()));
}

/// An effect dragged in from Effects & Presets: the row there holds egui's
/// drag, so egui hovers nothing else; the layer under the pointer still takes
/// it (the copy pointer, AE; it was Not Allowed) and a release applies it to
/// that layer.
#[test]
fn an_effect_dragged_from_another_panel_is_taken_by_the_layer_under_it() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    let other = h.solid([40.0, 40.0], [600.0, 40.0]);
    h.session().lock().selected_layers = vec![other];
    crate::drag_feedback::install(&h.ctx);
    h.frame(Vec::new(), Modifiers::NONE);
    let (on, off) = (h.screen(320.0, 180.0), h.screen(40.0, 300.0));
    h.ctx.set_dragged_id(egui::Id::new("effects & presets row"));
    egui::DragAndDrop::set_payload(
        &h.ctx,
        crate::effects::EffectDrag::Effect("ADBE Gaussian Blur 2".into()),
    );
    h.move_to(off, Modifiers::NONE, Vec::new());
    assert!(!crate::drag_feedback::accepted(&h.ctx), "no layer there");
    assert_eq!(h.session().lock().info.drop_target, None);
    h.move_to(on, Modifiers::NONE, Vec::new());
    assert!(crate::drag_feedback::accepted(&h.ctx), "the layer takes it");
    // AE: the Info panel names the layer under the pointer.
    assert_eq!(h.session().lock().info.drop_target, Some(solid.clone()));
    assert_eq!(
        crate::ae_panels::info::message_lines(&h.stage, &h.session().lock()),
        [bae_motion::query::display_name_of(&h.stage, &solid)]
    );
    let r = h.pointer_button(on, false, Modifiers::NONE);
    let apply = r
        .invocations
        .iter()
        .find(|i| i.id == "effect.apply")
        .expect("the drop applies it");
    assert_eq!(apply.params["layers"], json!([solid]));
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(
        h.session().lock().info.drop_target,
        None,
        "the drop ended it"
    );
    // AE: the layer it was dropped on becomes the selected one, and Effect
    // Controls comes to the front.
    assert_eq!(h.session().lock().selected_layers, vec![solid]);
    assert!(r.invocations.iter().any(
        |i| i.id == bae_ui::action::ids::OPEN_PANEL && i.id_param() == Some("effect_controls")
    ));
}

/// AE: with Shift an item dropped into the viewer snaps to the comp's center
/// (or edges); without it lands where it is dropped.
#[test]
fn shift_drop_snaps_to_the_comp_center() {
    let mut h = H::new();
    let other = path(
        &h.run(
            "comp.create",
            json!({"width": 320, "height": 180, "name": "Other"}),
        )["path"],
    );
    crate::drag_feedback::install(&h.ctx);
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    let center = [f64::from(info.width) / 2.0, f64::from(info.height) / 2.0];
    let at = h.screen(center[0] + 6.0, center[1] + 4.0);
    let drop = |h: &mut H, m: Modifiers| {
        egui::DragAndDrop::set_payload(&h.ctx, ItemDrag(vec![other.clone()]));
        h.move_to(at, m, Vec::new());
        let r = h.pointer_button(at, false, m);
        r.invocations
            .iter()
            .find(|i| i.params["source"] == json!(other))
            .map(|i| i.params["position"].clone())
            .expect("a layer")
    };
    assert_eq!(drop(&mut h, Modifiers::SHIFT), json!(center));
    assert_eq!(
        drop(&mut h, Modifiers::NONE),
        json!([center[0] + 6.0, center[1] + 4.0])
    );
}

/// A drag as `h.drag_to`, the button still down, and the comp the viewer shows.
fn dragged(h: &mut H, from: (f64, f64), to: (f64, f64)) -> std::sync::Arc<bae_anim::EvaluatedComp> {
    h.drag_to(from, to, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    h.viewer.last_comp.clone().expect("a comp was shown")
}

fn expression(h: &mut H, prim: &PrimPath, attr: &str, source: &str) {
    h.run(
        "attr.set_expressions",
        json!({"items": [{"path": prim, "attr": attr, "source": source}]}),
    );
}

/// What expressions tie to a layer moves with it while it is dragged, not only
/// once it is let go: another layer, and its own other properties.
#[test]
fn expressions_follow_a_drag_as_it_goes() {
    let mut h = H::new();
    let lead = h.solid([100.0, 100.0], [320.0, 180.0]);
    let follower = h.solid([20.0, 20.0], [50.0, 50.0]);
    let position = format!(
        "var p = thisComp.layer({:?}).position; [p[0] / 2, 300]",
        h.name(&lead)
    );
    expression(&mut h, &follower, "transform:position", &position);
    expression(&mut h, &lead, "transform:rotation", "position[0]");
    h.tools().lock().set(Tool::Selection);
    h.select(&[&lead]);
    h.frame(Vec::new(), Modifiers::NONE);
    let before = h.viewer.last_comp.clone().unwrap();
    assert_eq!(before.layer(&follower).unwrap().transform.position.x, 160.0);
    let shown = dragged(&mut h, (320.0, 180.0), (400.0, 200.0));
    let at = shown.layer(&lead).unwrap().transform;
    assert!((at.position.x - 400.0).abs() < 1.5, "{at:?}");
    let followed = shown.layer(&follower).unwrap();
    assert_eq!(followed.transform.position.x, at.position.x / 2.0);
    assert_eq!(followed.world_matrix.w_axis.y, 290.0, "anchor at (10, 10)");
    assert_eq!(at.rotation.z, at.position.x, "its own rotation");
    // Let go: what was shown is what is there.
    let last = followed.transform.position;
    let r = h.release((400.0, 200.0), Modifiers::NONE);
    h.apply(&r);
    h.frame(Vec::new(), Modifiers::NONE);
    let after = h.viewer.last_comp.clone().unwrap();
    assert_eq!(after.layer(&follower).unwrap().transform.position, last);
}

/// Create Nulls From Paths, Points Follow Nulls: the shape's path goes with the
/// null that is dragged.
#[test]
fn a_shape_follows_the_null_that_drives_it() {
    let mut h = H::new();
    let null = path(
        &h.run(
            "layer.create",
            json!({"comp": h.comp, "kind": "null", "position": [200.0, 100.0]}),
        )["path"],
    );
    let added = h.run(
        "shape.add",
        json!({"comp": h.comp, "kind": "path", "position": [0.0, 0.0], "path": {
            "vertices": [[200.0, 100.0], [400.0, 100.0], [400.0, 200.0]],
            "in_tangents": [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
            "out_tangents": [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]], "closed": true}}),
    );
    let (shape, group) = (path(&added["layer"]), path(&added["group"]));
    let prim = h
        .stage
        .traverse()
        .into_iter()
        .find(|p| {
            p.as_str().starts_with(group.as_str())
                && h.stage.prim(p).unwrap().is_a(&bae_model::PrimType::PATH)
        })
        .expect("a Path item");
    let source = format!(
        "var p = fromComp(thisComp.layer({:?}).toComp([0, 0])); \
         createPath([p, [400, 100], [400, 200]], [], [], true)",
        h.name(&null)
    );
    expression(&mut h, &prim, "path", &source);
    h.tools().lock().set(Tool::Selection);
    h.select(&[&null]);
    h.frame(Vec::new(), Modifiers::NONE);
    fn first_vertex(items: &[bae_anim::EvaluatedPrim], prim: &PrimPath) -> Option<[f64; 2]> {
        items.iter().find_map(|i| match i.get("path") {
            Some(Value::Bezier(b)) if i.path == *prim => b.vertices.first().copied(),
            _ => first_vertex(&i.children, prim),
        })
    }
    let vertex = |comp: &bae_anim::EvaluatedComp| {
        first_vertex(&comp.layer(&shape).unwrap().contents, &prim).unwrap()
    };
    let before = vertex(h.viewer.last_comp.as_ref().unwrap());
    let shown = dragged(&mut h, (210.0, 110.0), (260.0, 150.0));
    let moved = shown.layer(&null).unwrap().transform.position;
    assert!(
        (moved.x - 250.0).abs() < 1.5 && (moved.y - 140.0).abs() < 1.5,
        "{moved:?}"
    );
    let now = vertex(&shown);
    let by = [now[0] - before[0], now[1] - before[1]];
    assert!(close(by, [moved.x - 200.0, moved.y - 100.0]), "{by:?}");
}

/// Nulls Follow Points: the null goes with the point of the mask that is
/// dragged.
#[test]
fn a_null_follows_the_point_of_a_path() {
    let mut h = H::new();
    let layer = h.solid([400.0, 200.0], [320.0, 180.0]);
    h.run(
        "mask.create",
        json!({"layer": layer, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    let mask = h.children(&layer.child("masks").unwrap())[0].clone();
    let null = h.layer("null");
    let source = format!(
        "var l = thisComp.layer({:?}); l.toComp(l.mask(1).maskPath.points()[0])",
        h.name(&layer)
    );
    expression(&mut h, &null, "transform:position", &source);
    h.tools().lock().set(Tool::Selection);
    h.select(&[&layer]);
    h.frame(Vec::new(), Modifiers::NONE);
    let at = |h: &H| {
        let comp = h.viewer.last_comp.clone().unwrap();
        comp.layer(&null).unwrap().transform.position
    };
    let start = at(&h);
    let first = h.bezier(&mask).vertices[0];
    // The mask is in the layer's pixels; its corner is at (120, 80).
    let (x, y) = (first[0] + 120.0, first[1] + 80.0);
    assert!(close([start.x, start.y], [x, y]), "{start:?}");
    h.click(x, y, Modifiers::NONE);
    dragged(&mut h, (x, y), (x + 30.0, y + 20.0));
    let now = at(&h);
    assert!(
        (now.x - start.x - 30.0).abs() < 2.0 && (now.y - start.y - 20.0).abs() < 2.0,
        "{start:?} to {now:?}"
    );
}

/// Where nothing but its children follows, only the layer is moved, as the
/// evaluator would: a 2D child of a 3D layer lies by its 2D side.
#[test]
fn a_drag_nothing_follows_only_moves_the_layer() {
    let mut h = H::new();
    let lead = h.solid([100.0, 100.0], [320.0, 180.0]);
    let other = h.solid([20.0, 20.0], [50.0, 50.0]);
    expression(&mut h, &other, "transform:rotation", "time * 10");
    // (A 2D child of a 3D layer.)
    let child = h.solid([20.0, 20.0], [300.0, 100.0]);
    h.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": lead}),
    );
    for (attr, value) in [
        ("three_d", Value::Bool(true)),
        ("transform:rotation_y", Value::Float(40.0)),
    ] {
        h.run(
            "attr.set",
            json!({"path": lead, "attr": attr, "value": value}),
        );
    }
    h.tools().lock().set(Tool::Selection);
    h.select(&[&lead]);
    let shown = dragged(&mut h, (320.0, 180.0), (400.0, 200.0));
    let x = shown.layer(&lead).unwrap().transform.position.x;
    assert!(x > 390.0, "{x}");
    assert!(!h.viewer.followers.follow());
}

/// The evaluation with a drag's values knows that the dragged layer is another at every
/// step, in a comp shown by another as well. The comp with that layer only moved does not
/// say so; nothing follows for that. (Evaluated here, without the pointer: a drag looks for
/// what follows as often as there is time for it.)
#[test]
fn a_layer_that_is_dragged_does_not_follow_itself() {
    use crate::viewer::follow::Followers;
    let mut h = H::new();
    let lead = h.solid([100.0, 100.0], [320.0, 180.0]);
    let follower = h.solid([20.0, 20.0], [50.0, 50.0]);
    let position = format!("thisComp.layer({:?}).position", h.name(&lead));
    expression(&mut h, &follower, "transform:position", &position);
    let outer = h.run(
        "comp.create",
        json!({"width": 640, "height": 360, "name": "Outer"}),
    );
    let outer = path(&outer["path"]);
    h.run(
        "layer.create",
        json!({"comp": outer, "kind": "pre_comp", "source": h.comp}),
    );
    let follow = |evaluated: &bae_anim::EvaluatedComp, moved: &bae_anim::EvaluatedComp| {
        let mut followers = Followers::default();
        followers.looked(evaluated, moved, std::time::Instant::now());
        followers.follow()
    };
    let mut eval = bae_anim::Evaluator::new();
    for comp in [h.comp.clone(), outer] {
        let mut at = |x: Option<f64>| {
            let of = |x| bae_anim::AttrOverride {
                prim: lead.clone(),
                attr: "transform:position".into(),
                spec: bae_model::AttrSpec::with_value(Value::Vec2([x, 180.0])),
            };
            eval.set_overrides(x.map(of).into_iter().collect());
            let comp = eval.evaluate_comp(&h.stage, &comp, bae_model::Time::ZERO);
            comp.unwrap()
        };
        let (still, dragged, farther) = (at(None), at(Some(320.0)), at(Some(400.0)));
        assert_ne!(dragged, still, "it says that it is dragged");
        assert!(!follow(&dragged, &still), "{comp}");
        assert!(follow(&farther, &still), "{comp}");
        // Only the follower is where it was.
        if let (Some(_), Some(was)) = (farther.layer(&follower), still.layer(&follower)) {
            let mut moved = farther.clone();
            let i = moved.layers.iter().position(|l| l.path == follower);
            moved.layers[i.unwrap()] = was.clone();
            assert!(follow(&farther, &moved));
        }
    }
}

/// The picture and the handles of a dragged layer are made of where the hand is now,
/// not of where it was a picture ago.
#[test]
fn a_dragged_layer_is_under_the_hand_in_the_same_picture() {
    let mut h = H::new();
    let layer = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.drag_to((320.0, 180.0), (340.0, 180.0), Modifiers::NONE);
    for x in [360.0, 400.0, 350.0] {
        let at = h.screen(x, 180.0);
        h.move_to(at, Modifiers::NONE, Vec::new());
        let comp = h.viewer.last_comp.clone().unwrap();
        let shown = comp.layer(&layer).unwrap().transform.position.x;
        assert!((shown - x).abs() < 1.0, "the hand is at {x}, it at {shown}");
    }
    h.release((350.0, 180.0), Modifiers::NONE);
}

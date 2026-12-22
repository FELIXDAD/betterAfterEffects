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

//! Resolution: the comp's or Auto, nested comps, shortcuts.

use super::*;

#[test]
fn the_viewer_renders_at_the_comps_resolution_or_auto() {
    let mut h = H::new();
    assert_eq!(h.viewer.render_factor, [1; 2]);
    // View > Resolution > Half (Cmd/Ctrl+Shift+J): the comp's resolution, which
    // Composition Settings shows too.
    let r = tool_action(&h, crate::tools::ids::RESOLUTION, json!({"factor": 2}));
    let p = one(&r, "comp.set_settings");
    assert_eq!(p["resolution"], json!([2, 2]));
    h.apply(&r);
    assert_eq!(
        h.value(&h.comp, "resolution"),
        Some(Value::Vec2([2.0, 2.0]))
    );
    assert_eq!(h.viewer.render_factor, [2; 2]);
    // Composition Settings changing it: the viewer follows.
    h.run(
        "comp.set_settings",
        json!({"comp": h.comp, "resolution": [3, 3]}),
    );
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.render_factor, [3; 2]);
    // One undo step.
    h.stage.undo(&h.author).unwrap();
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.render_factor, [2; 2]);
    // Auto: the step the magnification hides.
    h.session().lock().fixed_resolution = false;
    for (zoom, factor) in [(1.0, 1), (0.5, 2), (0.333, 3), (0.25, 4), (2.0, 1)] {
        h.viewer.zoom = Some(zoom);
        h.frame(Vec::new(), Modifiers::NONE);
        assert_eq!(h.viewer.render_factor, [factor; 2], "{zoom}");
    }
    // Choosing a resolution turns Auto off.
    let r = tool_action(&h, crate::tools::ids::RESOLUTION, json!({"factor": 1}));
    h.apply(&r);
    assert!(h.session().lock().fixed_resolution);
    assert_eq!(h.viewer.render_factor, [1; 2]);
}

/// Fit takes a whole magnification a little below it, and Auto the step that
/// hides: at the edges measured in AE 26.2 by dragging the panel's border.
#[test]
fn fit_takes_whole_magnifications_and_auto_the_step_they_hide() {
    use crate::viewer::{fitted, render_factor_auto};
    let third = 1.0 / 3.0;
    for (room, fits, factor) in [
        (0.7, 0.7, 1),
        (0.54, 0.54, 1),
        (0.53, 0.5, 2),
        (0.5, 0.5, 2),
        (0.49, 0.49, 2),
        (0.37, 0.37, 2),
        // Exactly a third is still Half; the menu's 33.3 % is Third.
        (0.36, third, 2),
        (0.33, 0.33, 3),
        (0.26, 0.25, 4),
        (0.21, 0.2, 4),
        (1.09, 1.0, 1),
        (1.1, 1.1, 1),
        (2.18, 2.0, 1),
        (2.2, 2.2, 1),
        (3.1, 3.0, 1),
    ] {
        assert_eq!(fitted(room), fits, "room for {room}");
        assert_eq!(render_factor_auto(fits), factor, "room for {room}");
    }
    assert_eq!(render_factor_auto(0.333), 3);

    // The viewer, on a Retina display (two pixels to a point): 4 pt around
    // the comp, and never past 100 % with Fit up to 100 %.
    let mut h = H::new();
    let info = h.viewer.shown_comp(&h.stage, &h.session()).unwrap();
    let comp = vec2(info.width as f32, info.height as f32);
    let mut mag_in = |room: f32, all| {
        h.viewer.fit_all = all;
        let area = Rect::from_min_size(Pos2::ZERO, comp * room / 2.0 + vec2(8.0, 8.0));
        let (view, mag) = h.viewer.view(area, &info, 2.0);
        assert_eq!(view.scale, mag / 2.0);
        mag
    };
    assert_eq!(mag_in(0.52, false), 0.5);
    assert!((mag_in(0.6, false) - 0.6).abs() < 1e-4);
    assert_eq!(mag_in(1.5, false), 1.0);
    assert!((mag_in(1.5, true) - 1.5).abs() < 1e-4);
    assert_eq!(mag_in(2.1, true), 2.0);
}

#[test]
fn resolution_recurse_sets_nested_comps_and_ae_shortcuts_are_bound() {
    let mut h = H::new();
    let inner = path(&h.run("comp.create", json!({"width": 100, "height": 100}))["path"]);
    h.run(
        "layer.create",
        json!({"comp": h.comp, "kind": "pre_comp", "source": inner}),
    );
    let r = tool_action(
        &h,
        crate::tools::ids::RESOLUTION,
        json!({"factor": 4, "nested": true}),
    );
    assert_eq!(r.invocations.len(), 2, "{:?}", r.invocations);
    h.apply(&r);
    assert_eq!(h.value(&inner, "resolution"), Some(Value::Vec2([4.0, 4.0])));
    // AE's shortcuts (Cmd/Ctrl+J, +Shift, …).
    let bound = crate::actions::bindings().bindings;
    let half = bound
        .iter()
        .find(|b| b.action == crate::tools::ids::RESOLUTION && b.params == json!({"factor": 2}))
        .expect("Half bound");
    assert_eq!(half.chord.to_string(), "Cmd+Shift+J");
}

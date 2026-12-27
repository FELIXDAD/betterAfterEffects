//! Layer-bar keyframes, the keyframe menu and dialogs, keyframe labels and selection.

use super::*;

#[test]
fn shift_snaps_a_dragged_keyframe_to_the_cti() {
    let mut h = H::new();
    h.keys(ROT, &[(0.0, float(0.0)), (2.0, float(90.0))]);
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    h.session().lock().set_time(&info, Time::from_seconds(1.0));
    let mut tl = h.bars();
    let k = h.key(ROT, 2.0);
    let from = bar_key(&tl, &k);
    // 3 pt right of the CTI: about one frame off.
    let to = pos2(x_of(&tl, 1.0) + 3.0, from.y);
    let r = h.drag(&mut tl, from, to, Modifiers::SHIFT);
    assert_eq!(r.invocations[0].id, "key.move");
    h.apply(&r);
    assert_eq!(h.times(ROT), vec![0, SEC], "snapped to the CTI");
    assert_eq!(h.session().lock().selected_keys, vec![h.key(ROT, 1.0)]);
    h.undo();
    assert_eq!(h.times(ROT), vec![0, 2 * SEC]);
    // Without Shift it moves by whole frames from the pointer.
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let r = h.drag(&mut tl, from, to, Modifiers::NONE);
    h.apply(&r);
    let t = h.times(ROT);
    let frame = SEC / 30;
    assert!(t[1] > SEC && t[1] % frame == 0, "{t:?}");
}

#[test]
fn alt_drag_scales_the_selected_keyframes_about_the_other_end() {
    let mut h = H::new();
    h.keys(
        ROT,
        &[(0.0, float(0.0)), (1.0, float(45.0)), (2.0, float(90.0))],
    );
    let keys = vec![h.key(ROT, 0.0), h.key(ROT, 1.0), h.key(ROT, 2.0)];
    h.session().lock().selected_keys = keys.clone();
    let mut tl = h.bars();
    // Alt-drag the last keyframe from 2 s to 4 s: the first stays, the timing doubles.
    let from = bar_key(&tl, &keys[2]);
    let to = pos2(x_of(&tl, 4.0), from.y);
    let r = h.drag(&mut tl, from, to, alt());
    assert_eq!(r.invocations.len(), 1, "one command, one undo step");
    assert_eq!(r.invocations[0].id, "key.edit");
    h.apply(&r);
    assert_eq!(h.times(ROT), vec![0, 2 * SEC, 4 * SEC]);
    assert_eq!(
        h.spec(ROT).keyframes[&Time(2 * SEC)].value,
        Value::Float(45.0),
        "values stay"
    );
    assert_eq!(
        h.session().lock().selected_keys,
        vec![h.key(ROT, 0.0), h.key(ROT, 2.0), h.key(ROT, 4.0)]
    );
    h.undo();
    assert_eq!(h.times(ROT), vec![0, SEC, 2 * SEC]);
    // Alt-dragging the first keyframe scales about the last one.
    h.session().lock().selected_keys = keys.clone();
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let from = bar_key(&tl, &keys[0]);
    let to = pos2(x_of(&tl, 1.0), from.y);
    let r = h.drag(&mut tl, from, to, alt());
    h.apply(&r);
    assert_eq!(h.times(ROT), vec![SEC, SEC + SEC / 2, 2 * SEC]);
}

#[test]
fn cmd_click_on_a_layer_bar_keyframe_converts_its_interpolation() {
    let mut h = H::new();
    h.keys(ROT, &[(0.0, float(0.0)), (1.0, float(90.0))]);
    let k = h.key(ROT, 0.0);
    let mut tl = h.bars();
    let p = bar_key(&tl, &k);
    // Linear → Auto Bezier.
    let r = h.click(&mut tl, p, cmd());
    h.apply(&r);
    let kf = h.spec(ROT).keyframes[&Time::ZERO].clone();
    assert!(kf.flags.temporal_auto_bezier, "{kf:?}");
    assert_eq!(kf.interp_out, Interpolation::Bezier);
    assert!(
        h.session().lock().selected_keys.is_empty(),
        "Cmd-click does not select"
    );
    // Bezier → Linear.
    let r = h.click(&mut tl, p, cmd());
    h.apply(&r);
    assert_eq!(
        h.spec(ROT).keyframes[&Time::ZERO].interp_out,
        Interpolation::Linear
    );
    // Cmd+Alt: Linear → Hold, and back.
    let r = h.click(&mut tl, p, cmd() | alt());
    h.apply(&r);
    let kf = h.spec(ROT).keyframes[&Time::ZERO].clone();
    assert_eq!(
        (kf.interp_in, kf.interp_out),
        (Interpolation::Hold, Interpolation::Hold)
    );
    h.undo();
    assert_eq!(
        h.spec(ROT).keyframes[&Time::ZERO].interp_out,
        Interpolation::Linear
    );
    // Shift-click toggles the selection.
    h.click(&mut tl, p, Modifiers::SHIFT);
    assert_eq!(h.session().lock().selected_keys, vec![k.clone()]);
    h.click(&mut tl, p, Modifiers::SHIFT);
    assert!(h.session().lock().selected_keys.is_empty());
}

#[test]
fn cmd_click_on_a_selected_keyframe_converts_the_whole_selection() {
    let mut h = H::new();
    h.keys(
        ROT,
        &[(0.0, float(0.0)), (1.0, float(90.0)), (2.0, float(0.0))],
    );
    let keys = vec![h.key(ROT, 0.0), h.key(ROT, 1.0), h.key(ROT, 2.0)];
    h.session().lock().selected_keys = keys.clone();
    let mut tl = h.bars();
    let p = bar_key(&tl, &keys[1]);
    let r = h.click(&mut tl, p, cmd());
    assert_eq!(r.invocations.len(), 1, "one step");
    h.apply(&r);
    assert!(
        h.spec(ROT)
            .keyframes
            .values()
            .all(|k| k.flags.temporal_auto_bezier),
        "all three became Auto Bezier (R1, AE 26)"
    );
}

#[test]
fn alt_pressed_after_mouse_down_still_moves() {
    let mut h = H::new();
    h.keys(
        ROT,
        &[(0.0, float(0.0)), (1.0, float(45.0)), (2.0, float(90.0))],
    );
    let keys = vec![h.key(ROT, 0.0), h.key(ROT, 1.0), h.key(ROT, 2.0)];
    h.session().lock().selected_keys = keys.clone();
    let mut tl = h.bars();
    let from = bar_key(&tl, &keys[2]);
    let to = pos2(x_of(&tl, 4.0), from.y);
    // Press without Alt, then hold Alt while dragging: a rigid move (AE 26).
    h.frame(&mut tl, vec![Event::PointerMoved(from)], Modifiers::NONE);
    h.frame(
        &mut tl,
        vec![button(from, true, Modifiers::NONE)],
        Modifiers::NONE,
    );
    for i in 1..=6 {
        let p = from + (to - from) * (i as f32 / 6.0);
        h.frame(&mut tl, vec![Event::PointerMoved(p)], alt());
    }
    let r = h.frame(&mut tl, vec![button(to, false, alt())], alt());
    assert_eq!(r.invocations[0].id, "key.move");
    h.apply(&r);
    assert_eq!(h.times(ROT), vec![2 * SEC, 3 * SEC, 4 * SEC]);
}

#[test]
fn keyframe_velocity_shows_linear_sides_as_ae_does() {
    let mut h = H::new();
    h.keys(ROT, &[(0.0, float(0.0)), (2.0, float(90.0))]);
    let d = crate::timeline::VelocityDialog::new(&h.stage, vec![h.key(ROT, 0.0)]).unwrap();
    // Linear: the segment's speed (45 °/s) and 16.667 % influence.
    assert!(
        (d.ease_out[0].speed - 45.0).abs() < 1e-6,
        "{:?}",
        d.ease_out
    );
    assert!((d.ease_out[0].influence - 100.0 / 6.0).abs() < 1e-6);
    // Scale: one row per dimension, Lock Dimensions on.
    h.keys(
        "transform:scale",
        &[(0.0, vec3(100.0, 100.0)), (1.0, vec3(200.0, 100.0))],
    );
    let d = crate::timeline::VelocityDialog::new(&h.stage, vec![h.key("transform:scale", 0.0)])
        .unwrap();
    assert!(d.lock_dims && d.ease_out.len() >= 2);
    assert!((d.ease_out[0].speed - 100.0).abs() < 1e-6 && d.ease_out[1].speed.abs() < 1e-6);
}

#[test]
fn keyframe_labels_and_label_groups() {
    use crate::actions::ids;
    let mut h = H::new();
    h.keys(
        ROT,
        &[(0.0, float(0.0)), (1.0, float(90.0)), (2.0, float(0.0))],
    );
    h.keys(POS, &[(0.0, vec3(0.0, 0.0)), (1.0, vec3(10.0, 0.0))]);
    let labelled = [h.key(ROT, 0.0), h.key(ROT, 2.0), h.key(POS, 1.0)];
    let edits: Vec<Json> = labelled
        .iter()
        .map(|k| json!({"key": k, "label": 3}))
        .collect();
    h.run("key.edit", json!({ "edits": edits }));
    assert_eq!(h.spec(ROT).keyframes[&Time::ZERO].label, 3);
    let session = h.session();
    crate::timeline::select_label_group(&h.stage, &session, &labelled[0]);
    let mut sel = session.lock().selected_keys.clone();
    sel.sort_by_key(|k| (k.attr.clone(), k.time));
    let mut want = labelled.to_vec();
    want.sort_by_key(|k| (k.attr.clone(), k.time));
    assert_eq!(sel, want);
    // Edit > Select Keyframe Label Group ▸ On All Layers, from one labelled key.
    let mut tl = h.bars();
    session.lock().selected_keys = vec![labelled[2].clone()];
    h.action(
        &mut tl,
        Invocation::with_params(ids::SELECT_KEY_LABEL_GROUP, json!({"scope": "all_layers"})),
    );
    assert_eq!(session.lock().selected_keys.len(), 3);
}

#[test]
fn keyframe_interpolation_dialog_sets_temporal_spatial_and_roving() {
    let mut h = H::new();
    h.keys(
        POS,
        &[
            (0.0, vec3(0.0, 0.0)),
            (1.0, vec3(100.0, 0.0)),
            (2.0, vec3(100.0, 100.0)),
        ],
    );
    let keys = vec![h.key(POS, 0.0), h.key(POS, 1.0), h.key(POS, 2.0)];
    h.session().lock().selected_keys = keys.clone();
    let mut tl = h.bars();
    let r = h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::KEY_INTERPOLATION),
    );
    assert!(
        r.invocations.is_empty(),
        "the dialog opens; nothing changes yet"
    );
    {
        let s = h.session();
        let mut s = s.lock();
        let Some(crate::timeline::KeyDialog::Interpolation(d)) = &mut s.key_dialog else {
            panic!("Keyframe Interpolation is open");
        };
        d.temporal = 3; // Continuous Bezier
        d.spatial = 2; // Bezier
        d.roving = 1; // Rove Across Time
    }
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let r = h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "OK is one command");
    assert_eq!(r.invocations[0].id, "key.edit");
    assert!(h.session().lock().key_dialog.is_none());
    h.apply(&r);
    let spec = h.spec(POS);
    let ks: Vec<&bae_model::Keyframe> = spec.keyframes.values().collect();
    assert_eq!(ks.len(), 3);
    for k in &ks {
        assert_eq!(
            (k.interp_in, k.interp_out),
            (Interpolation::Bezier, Interpolation::Bezier)
        );
        assert!(k.flags.temporal_continuous && !k.flags.temporal_auto_bezier);
        assert!(!k.flags.spatial_auto_bezier && !k.flags.spatial_continuous);
    }
    // Bezier from Linear starts from the automatic tangents of the corner key.
    assert!(
        ks[1].spatial_out.is_some_and(|t| t != [0.0; 3]),
        "{:?}",
        ks[1]
    );
    assert!(!ks[0].flags.roving && ks[1].flags.roving && !ks[2].flags.roving);
    h.undo();
    let spec = h.spec(POS);
    assert!(
        spec.keyframes
            .values()
            .all(|k| k.interp_out == Interpolation::Linear && !k.flags.roving)
    );
}

#[test]
fn keyframe_dialogs_cancel_with_esc_and_need_selected_keys() {
    let mut h = H::new();
    h.keys(ROT, &[(0.0, float(0.0)), (1.0, float(90.0))]);
    let mut tl = h.bars();
    // Nothing selected: the action does nothing.
    h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::KEY_INTERPOLATION),
    );
    assert!(h.session().lock().key_dialog.is_none());
    h.session().lock().selected_keys = vec![h.key(ROT, 0.0)];
    h.action(&mut tl, Invocation::new(crate::actions::ids::KEY_VELOCITY));
    assert!(h.session().lock().key_dialog.is_some());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let r = h.frame(&mut tl, vec![press(egui::Key::Escape)], Modifiers::NONE);
    assert!(r.invocations.is_empty());
    assert!(h.session().lock().key_dialog.is_none());
}

#[test]
fn keyframe_velocity_dialog_sets_every_selected_key() {
    let mut h = H::new();
    h.keys(
        ROT,
        &[(0.0, float(0.0)), (1.0, float(90.0)), (2.0, float(0.0))],
    );
    let keys = vec![h.key(ROT, 0.0), h.key(ROT, 1.0)];
    h.session().lock().selected_keys = keys.clone();
    let mut tl = h.bars();
    h.action(&mut tl, Invocation::new(crate::actions::ids::KEY_VELOCITY));
    {
        let s = h.session();
        let mut s = s.lock();
        let Some(crate::timeline::KeyDialog::Velocity(d)) = &mut s.key_dialog else {
            panic!("Keyframe Velocity is open");
        };
        d.ease_in[0] = bae_model::Ease {
            speed: 0.0,
            influence: 75.0,
        };
        d.ease_out[0] = bae_model::Ease {
            speed: 45.0,
            influence: 50.0,
        };
        d.continuous = false;
    }
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let r = h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1);
    h.apply(&r);
    let spec = h.spec(ROT);
    for t in [Time::ZERO, Time(SEC)] {
        let k = &spec.keyframes[&t];
        assert_eq!(k.interp_out, Interpolation::Bezier);
        assert_eq!(k.ease_out[0].speed, 45.0);
        assert_eq!(k.ease_out[0].influence, 50.0);
        assert_eq!(k.ease_in[0].influence, 75.0);
    }
    assert_eq!(
        spec.keyframes[&Time(2 * SEC)].interp_in,
        Interpolation::Linear,
        "unselected keys stay"
    );
    h.undo();
    assert!(
        h.spec(ROT)
            .keyframes
            .values()
            .all(|k| k.interp_out == Interpolation::Linear)
    );
}

#[test]
fn select_equal_previous_and_following_keyframes() {
    use crate::timeline::Related;
    let mut h = H::new();
    h.keys(
        ROT,
        &[
            (0.0, float(0.0)),
            (1.0, float(90.0)),
            (2.0, float(0.0)),
            (3.0, float(45.0)),
        ],
    );
    let session = h.session();
    let clicked = h.key(ROT, 2.0);
    crate::timeline::select_related(&h.stage, &session, &clicked, Related::Equal);
    assert_eq!(
        session.lock().selected_keys,
        vec![h.key(ROT, 0.0), h.key(ROT, 2.0)]
    );
    crate::timeline::select_related(&h.stage, &session, &clicked, Related::Previous);
    assert_eq!(
        session.lock().selected_keys,
        vec![h.key(ROT, 0.0), h.key(ROT, 1.0), h.key(ROT, 2.0)]
    );
    crate::timeline::select_related(&h.stage, &session, &clicked, Related::Following);
    assert_eq!(
        session.lock().selected_keys,
        vec![h.key(ROT, 2.0), h.key(ROT, 3.0)]
    );
}

#[test]
fn rove_across_time_needs_inner_spatial_keyframes() {
    let mut h = H::new();
    h.keys(
        POS,
        &[
            (0.0, vec3(0.0, 0.0)),
            (1.0, vec3(100.0, 0.0)),
            (2.0, vec3(100.0, 100.0)),
        ],
    );
    h.keys(
        ROT,
        &[(0.0, float(0.0)), (1.0, float(9.0)), (2.0, float(0.0))],
    );
    let st = &h.stage;
    assert_eq!(
        crate::timeline::rove_state(st, &[h.key(POS, 1.0)]),
        (true, false)
    );
    assert!(
        !crate::timeline::rove_state(st, &[h.key(POS, 0.0)]).0,
        "first key"
    );
    assert!(
        !crate::timeline::rove_state(st, &[h.key(ROT, 1.0)]).0,
        "not spatial"
    );
    assert!(!crate::timeline::rove_state(st, &[]).0);
}

/// #551: marquee two keys, drag one, F9: the ease applies to both moved keys
/// as its own undo step (timeline and Graph Editor), whatever panels draw
/// between the drag and the move.
#[test]
fn easy_ease_after_dragging_marquee_selected_keys() {
    for graph in [false, true] {
        let mut h = H::new();
        let (t0, t1) = (62.0 / 30.0, 242.0 / 30.0);
        h.keys(POS, &[(t0, vec3(960.0, 540.0)), (t1, vec3(1500.0, 540.0))]);
        let mut tl = if graph { h.graph() } else { h.bars() };
        let keys = vec![h.key(POS, t0), h.key(POS, t1)];
        let (a, b) = if graph {
            (key_pos(&mut tl, &keys[0], 0), key_pos(&mut tl, &keys[1], 0))
        } else {
            (bar_key(&tl, &keys[0]), bar_key(&tl, &keys[1]))
        };
        // Marquee from empty space around both keys.
        let from = pos2(a.x - 20.0, a.y.min(b.y) - 8.0);
        let to = pos2(b.x + 20.0, a.y.max(b.y) + 8.0);
        let r = h.drag(&mut tl, from, to, Modifiers::NONE);
        h.apply(&r);
        let mut sel = h.session().lock().selected_keys.clone();
        sel.sort_by_key(|k| k.time);
        assert_eq!(sel, keys, "graph {graph}: marquee selects both");
        // Drag the first key about a second to the right.
        let from = if graph {
            key_pos(&mut tl, &keys[0], 0)
        } else {
            bar_key(&tl, &keys[0])
        };
        let to = pos2(x_of(&tl, t0 + 1.0), from.y);
        let r = h.drag(&mut tl, from, to, Modifiers::NONE);
        // A panel drawn after the Timeline in the same frame syncs the session
        // before the queued move has run: the selection must survive it.
        h.session().lock().sync(&h.stage);
        assert_eq!(
            h.session().lock().selected_keys.len(),
            2,
            "graph {graph}: kept"
        );
        h.apply(&r);
        let times = h.times(POS);
        assert!(
            times[0] > (t0 * SEC as f64) as i64,
            "graph {graph}: moved {times:?}"
        );
        let sel = h.session().lock().selected_keys.clone();
        for k in &sel {
            assert!(
                h.spec(POS).keyframes.contains_key(&k.time),
                "graph {graph}: selection points at a key: {k:?} in {times:?}"
            );
        }
        assert_eq!(sel.len(), 2, "graph {graph}: both stay selected");
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        // F9.
        let r = h.action(
            &mut tl,
            Invocation::with_params(crate::actions::ids::EASE, json!({"mode": "easy_ease"})),
        );
        assert_eq!(r.invocations.len(), 1, "graph {graph}: {:?}", r.invocations);
        assert_eq!(r.invocations[0].id, "key.ease");
        h.apply(&r);
        assert!(
            h.spec(POS)
                .keyframes
                .values()
                .all(|k| k.interp_in == Interpolation::Bezier
                    && k.interp_out == Interpolation::Bezier),
            "graph {graph}: eased"
        );
        h.undo();
        assert!(
            h.spec(POS)
                .keyframes
                .values()
                .all(|k| k.interp_out == Interpolation::Linear),
            "graph {graph}: undo takes the ease back, not the drag"
        );
        assert_eq!(h.times(POS), times, "graph {graph}: the drag stays");
    }
}

/// Sequence Layers opens its dialog and OK sequences the selected layers in
/// one command; a Shift-click on the ruler snaps the CTI to a keyframe (AE).
#[test]
fn sequence_layers_dialog_and_cti_snap() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    h.keys(ROT, &[(1.0, float(0.0)), (2.0, float(90.0))]);
    let mut tl = h.bars();
    h.session().lock().selected_layers = vec![a.clone(), b.clone()];
    let r = h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::SEQUENCE_LAYERS),
    );
    assert!(r.invocations.is_empty(), "the dialog opens first");
    {
        let s = h.session();
        let mut s = s.lock();
        let Some(crate::timeline::KeyDialog::Sequence(d)) = &mut s.key_dialog else {
            panic!("Sequence Layers is open");
        };
        d.overlap = true;
        d.transition = 2;
    }
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let r = h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "OK is one command");
    assert_eq!(r.invocations[0].id, "layer.sequence");
    assert_eq!(r.invocations[0].params["transition"], "cross_dissolve");
    h.apply(&r);
    assert_eq!(query::layer_timing(&h.stage, &b).in_point, Time(9 * SEC));

    h.session().lock().selected_layers = vec![a.clone()];
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let header_y = h
        .painted_text
        .as_ref()
        .unwrap()
        .iter()
        .find(|(s, _)| s == bae_ui::tr("Source Name"))
        .map(|(_, r)| r.center().y)
        .expect("column header");
    // On the ruler, above the column titles (their row holds the work area, AE).
    let p = pos2(x_of(&tl, 1.0) + 5.0, header_y - 18.0);
    h.click(&mut tl, p, Modifiers::SHIFT);
    assert_eq!(h.session().lock().time(&comp), Time(SEC), "snapped");
    h.click(&mut tl, p, Modifiers::NONE);
    assert_ne!(h.session().lock().time(&comp), Time(SEC));
}

/// AE's timeline keys: M / MM / F reveal masks under their groups, Alt+Shift+M
/// keys the mask path, Shift+J / K step through the selected property's
/// keyframes, Ctrl+Alt+A and Shift+F2 select and deselect what is shown.
#[test]
fn mask_reveals_mask_keys_and_keyframe_selection_shortcuts() {
    use crate::actions::ids;
    let mut h = H::new();
    let solid = h.layer.clone();
    let mask = path(
        &h.run(
            "mask.create",
            json!({"layer": solid, "kind": "rect", "position": [10.0, 10.0], "size": [20.0, 20.0]}),
        )["mask"],
    );
    h.keys(ROT, &[(1.0, float(0.0)), (2.0, float(90.0))]);
    h.keys(POS, &[(3.0, vec3(0.0, 0.0))]);
    let mut tl = h.bars();
    let reveal = |what: &str, add: bool| {
        Invocation::with_params(ids::REVEAL, json!({"what": what, "add": add}))
    };
    let shown = |h: &H, tl: &mut TimelinePanel| {
        let s = h.session();
        let s = s.lock();
        tl.prop_rows(&h.stage, &h.comp, &s)
    };
    // M: the mask's path under Masks > Mask 1; MM: all four mask properties.
    h.action(&mut tl, reveal("mask_path", false));
    assert_eq!(shown(&h, &mut tl), vec![(mask.clone(), "path".to_owned())]);
    {
        let s = h.session();
        let s = s.lock();
        let groups = tl.group_rows(&h.stage, &h.comp, &s);
        assert!(groups.iter().any(|g| g.ends_with("#masks")), "{groups:?}");
        assert!(
            groups.iter().any(|g| g.ends_with(mask.as_str())),
            "{groups:?}"
        );
    }
    h.action(&mut tl, reveal("mask_path", false));
    assert_eq!(shown(&h, &mut tl).len(), 4, "MM");
    // F: the feather.
    h.action(&mut tl, reveal("mask_feather", false));
    assert_eq!(
        shown(&h, &mut tl),
        vec![(mask.clone(), "feather".to_owned())]
    );
    // Alt+Shift+M: a Mask Path keyframe now.
    h.session().lock().selected_layers = vec![solid.clone()];
    let r = h.action(
        &mut tl,
        Invocation::with_params(ids::TOGGLE_KEY, json!({"attr": "mask_path"})),
    );
    h.apply(&r);
    assert!(
        query::attr_spec(&h.stage, &mask, "path").is_some_and(|s| s.is_animated()),
        "mask path keyed"
    );
    // Shift+K on the selected Rotation: 1 s, 2 s, then stays (Position's 3 s key
    // is not selected).
    h.session().lock().selected_props = vec![(solid.clone(), ROT.to_owned())];
    let now = |h: &H| h.session().lock().time(&h.comp);
    for want in [1.0, 2.0, 2.0] {
        h.action(&mut tl, Invocation::new(ids::NEXT_SELECTED_KEY));
        assert_eq!(now(&h), Time::from_seconds(want));
    }
    h.action(&mut tl, Invocation::new(ids::PREV_SELECTED_KEY));
    assert_eq!(now(&h), Time::from_seconds(1.0));
    // U, then Ctrl+Alt+A: every shown keyframe; Shift+F2 deselects them.
    h.session().lock().reveal.clear();
    h.action(&mut tl, reveal("animated", false));
    h.action(&mut tl, Invocation::new(ids::SELECT_VISIBLE_KEYS));
    let selected = h.session().lock().selected_keys.len();
    assert!(selected >= 3, "{selected}");
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_groups = vec![format!("{}#effects", h.layer)];
        s.selected_effects = vec![h.layer.child("effects").unwrap()];
    }
    h.action(&mut tl, Invocation::new(ids::DESELECT_KEYS));
    let s = h.session();
    let s = s.lock();
    assert!(s.selected_keys.is_empty());
    assert!(s.selected_props.is_empty());
    assert!(s.selected_groups.is_empty() && s.selected_effects.is_empty());
    assert!(!s.selected_layers.is_empty(), "the layers stay selected");
}

/// Ctrl+Down / Ctrl+Shift+Up select through the stack, numpad 3 picks layer 3,
/// Alt+PageDown nudges layers, Alt+Shift+Right nudges keyframes 10 frames,
/// numpad + rotates, Ctrl+Alt+numpad − lowers the opacity (AE).
#[test]
fn layer_selection_and_nudge_shortcuts() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    let solid = h.layer.clone();
    h.keys(ROT, &[(1.0, float(0.0)), (2.0, float(90.0))]);
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "null"}))["path"]);
    let c = path(&h.run("layer.create", json!({"comp": comp, "kind": "null"}))["path"]);
    // Stack: c, b, solid.
    let mut tl = h.bars();
    let run = |h: &mut H, tl: &mut TimelinePanel, id: &str, params: Json| {
        let r = h.action(tl, Invocation::with_params(id, params));
        h.apply(&r);
    };
    let selected = |h: &H| h.session().lock().selected_layers.clone();
    h.session().lock().selected_layers = vec![c.clone()];
    run(
        &mut h,
        &mut tl,
        ids::SELECT_NEXT_LAYER,
        json!({"add": false}),
    );
    assert_eq!(selected(&h), vec![b.clone()]);
    run(
        &mut h,
        &mut tl,
        ids::SELECT_PREV_LAYER,
        json!({"add": true}),
    );
    assert_eq!(selected(&h), vec![b.clone(), c.clone()]);
    run(&mut h, &mut tl, ids::SELECT_LAYER_N, json!({"index": 3}));
    assert_eq!(selected(&h), vec![solid.clone()]);
    run(
        &mut h,
        &mut tl,
        ids::SELECT_LAYER_N,
        json!({"index": 1, "toggle": true}),
    );
    assert_eq!(selected(&h), vec![solid.clone(), c.clone()]);
    // Alt+PageDown: one frame later.
    h.session().lock().selected_layers = vec![b.clone()];
    run(&mut h, &mut tl, ids::NUDGE_TIME, json!({"frames": 1}));
    assert_eq!(query::layer_timing(&h.stage, &b).start_time, Time(SEC / 30));
    // Alt+Shift+Right on the 1 s key: 10 frames later, still selected.
    h.session().lock().selected_keys = vec![h.key(ROT, 1.0)];
    run(&mut h, &mut tl, ids::NUDGE_KEYS, json!({"frames": 10}));
    let moved = Time::from_seconds(1.0) + Time(10 * SEC / 30);
    assert!(h.spec(ROT).keyframes.contains_key(&moved));
    assert_eq!(h.session().lock().selected_keys[0].time, moved);
    // Numpad +: rotation +1° at the CTI (a key, Rotation is animated);
    // Ctrl+Alt+numpad −: opacity 99 %.
    h.session().lock().selected_layers = vec![solid.clone()];
    run(&mut h, &mut tl, ids::NUDGE_ROTATION, json!({"delta": 1}));
    assert_eq!(
        h.spec(ROT)
            .keyframes
            .get(&Time::ZERO)
            .map(|k| k.value.clone()),
        Some(Value::Float(1.0))
    );
    run(&mut h, &mut tl, ids::NUDGE_OPACITY, json!({"delta": -1}));
    assert_eq!(
        h.stage
            .prim(&solid)
            .and_then(|v| query::static_value(&v, "transform:opacity")),
        Some(Value::Float(99.0))
    );
}

/// Edit ▸ Paste Reversed Keyframes (Mac Cmd+Shift+V): the copied keyframes
/// pasted at the current time in reverse order.
#[test]
fn paste_reversed_keyframes_reverses_the_copied_keys() {
    use crate::actions::ids;
    let mut h = H::new();
    let layer = h.layer.clone();
    h.keys(ROT, &[(0.0, float(10.0)), (1.0, float(90.0))]);
    let mut tl = h.bars();
    {
        let session = h.session();
        let mut s = session.lock();
        s.selected_layers = vec![layer.clone()];
        s.selected_keys = vec![h.key(ROT, 0.0), h.key(ROT, 1.0)];
    }
    h.action(&mut tl, Invocation::new(ids::COPY));
    {
        let session = h.session();
        let mut s = session.lock();
        s.selected_keys.clear();
        let info = query::comp_info(&h.stage, &h.comp).unwrap();
        s.set_time(&info, Time::from_seconds(3.0));
    }
    let r = h.action(&mut tl, Invocation::new(ids::PASTE_REVERSED));
    h.apply(&r);
    let keys = h.spec(ROT).keyframes;
    assert_eq!(keys[&Time::from_seconds(3.0)].value, Value::Float(90.0));
    assert_eq!(keys[&Time::from_seconds(4.0)].value, Value::Float(10.0));
}

/// AE's "Add and Reveal a New Position Keyframe" (Mac Option+P): a key at the
/// current time, never removed when one is there, and only Position shown.
#[test]
fn add_and_reveal_a_new_keyframe_only_adds() {
    use crate::actions::ids;
    let mut h = H::new();
    let layer = h.layer.clone();
    let mut tl = h.bars();
    {
        let session = h.session();
        let mut s = session.lock();
        s.selected_layers = vec![layer.clone()];
        s.reveal.insert(
            layer.clone(),
            crate::session::Reveal::Attrs(vec![ROT.to_owned()]),
        );
    }
    let only = Invocation::with_params(ids::TOGGLE_KEY, json!({"attr": POS, "only": true}));
    for _ in 0..2 {
        let r = h.action(&mut tl, only.clone());
        h.apply(&r);
        assert_eq!(h.spec(POS).keyframes.len(), 1, "added once, then kept");
    }
    assert!(matches!(
        h.session().lock().reveal.get(&layer),
        Some(crate::session::Reveal::Attrs(a)) if a == &[POS.to_owned()]
    ));
    // The toggle (Alt+Shift+P) still removes it.
    let r = h.action(
        &mut tl,
        Invocation::with_params(ids::TOGGLE_KEY, json!({"attr": POS})),
    );
    h.apply(&r);
    assert!(h.spec(POS).keyframes.is_empty());
}

/// AE: a closed group whose properties have keyframes shows them as gray
/// summary dots on its row.
#[test]
fn closed_groups_summarize_their_keyframes() {
    let mut h = H::new();
    h.keys(ROT, &[(1.0, float(0.0)), (2.0, float(90.0))]);
    let layer = h.layer.clone();
    let mut tl = TimelinePanel::default();
    h.session().lock().reveal.clear();
    tl.expanded.insert(layer.to_string());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let transform = format!("{layer}#transform");
    let summary = |tl: &TimelinePanel| {
        tl.last_summary
            .iter()
            .find(|(g, _)| *g == transform)
            .map(|(_, t)| t.iter().map(|t| t.as_seconds()).collect::<Vec<_>>())
    };
    assert_eq!(summary(&tl), Some(vec![1.0, 2.0]));
    tl.expanded.insert(transform.clone());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert_eq!(
        summary(&tl),
        None,
        "an open group shows its properties' keys instead"
    );
}

/// AE: double-clicking a keyframe opens its property's value dialog for that
/// keyframe, wherever the current time is.
#[test]
fn double_clicking_a_keyframe_edits_its_value() {
    let mut h = H::new();
    h.keys(ROT, &[(1.0, float(0.0)), (2.0, float(90.0))]);
    let mut tl = h.bars();
    let key = h.key(ROT, 2.0);
    let at = tl
        .last_keys
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, p)| *p)
        .expect("drawn");
    h.click(&mut tl, at, Modifiers::NONE);
    h.click(&mut tl, at, Modifiers::NONE);
    assert!(
        crate::dialogs::shared(&h.resources).is_open(),
        "the Rotation dialog"
    );
    assert_eq!(
        h.session().lock().time(&h.comp),
        Time::ZERO,
        "the current time stays"
    );
    assert_eq!(h.session().lock().selected_keys, [key]);
    crate::dialogs::shared(&h.resources).lock().open = None;
}

/// AE 26.2: Alt/Option-click two keyframes and the Info panel shows the
/// duration between them ("Duration between keyframes:" / 0:00:02:00); the
/// selection stays.
#[test]
fn alt_click_two_keyframes_reports_the_duration_between_them() {
    let mut h = H::new();
    h.keys(ROT, &[(1.0, float(0.0)), (3.0, float(90.0))]);
    let mut tl = h.bars();
    let (a, b) = (
        bar_key(&tl, &h.key(ROT, 1.0)),
        bar_key(&tl, &h.key(ROT, 3.0)),
    );
    h.click(&mut tl, a, alt());
    assert!(h.session().lock().info.note.is_none());
    h.click(&mut tl, b, alt());
    let s = h.session();
    let s = s.lock();
    assert!(s.selected_keys.is_empty());
    let (layers, note) = s.info.note.clone().expect("a note");
    assert_eq!(layers, s.selected_layers);
    assert_eq!(note, "Duration between keyframes:\n0:00:02:00");
}

/// Sound turned into keyframes has one for every frame (#2542). Drawn each as a
/// widget they took the panel 90 ms a frame; now those that would cover each
/// other are drawn once, and only those near the pointer answer to it. Which
/// ones a click, a box or a menu gets stays the same.
#[test]
fn a_keyframe_every_frame_stays_fast_and_selectable() {
    let mut h = H::new();
    // 3 minutes at 60 fps.
    h.comp = path(
        &h.run(
            "comp.create",
            json!({"width": 640, "height": 360, "fps": 60, "duration": Time::from_seconds(180.0)}),
        )["path"],
    );
    let comp = h.comp.clone();
    h.layer = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    h.session().lock().open_comp(&comp);
    let layer = h.layer.clone();
    let at = |i: i64| Time(Time::FLICKS_PER_SECOND / 60 * i);
    let mut spec = bae_model::AttrSpec::default();
    for i in 0..10_800 {
        let value = Value::Float((i % 90) as f64);
        spec.keyframes
            .insert(at(i), bae_model::Keyframe::linear(value));
    }
    let author = h.author.clone();
    h.stage
        .transact(&author, "keys", |tx| {
            tx.apply(bae_model::Op::SetAttr {
                path: layer.clone(),
                attr: ROT.into(),
                spec: Some(spec),
            })
        })
        .unwrap();
    assert_eq!(h.spec(ROT).keyframes.len(), 10_800);
    let mut tl = h.bars();
    let drawn = tl.last_keys.clone();
    assert!((300..2_000).contains(&drawn.len()), "{} drawn", drawn.len());
    let gaps = drawn.windows(2).map(|k| k[1].1.x - k[0].1.x);
    assert!(gaps.clone().fold(0.0, f32::max) < 2.0, "without a gap");
    assert!(gaps.fold(9.0, f32::min) >= 1.0);

    // A click selects the one under the pointer.
    let (key, place) = drawn[drawn.len() / 2].clone();
    h.click(&mut tl, place, Modifiers::NONE);
    assert_eq!(h.session().lock().selected_keys, [key]);
    // Its menu stays when the pointer is in it, away from the keyframe.
    h.frame(&mut tl, vec![Event::PointerMoved(place)], Modifiers::NONE);
    for pressed in [true, false] {
        let event = Event::PointerButton {
            pos: place,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(&mut tl, vec![event], Modifiers::NONE);
    }
    for _ in 0..3 {
        let away = place + vec2(60.0, 80.0);
        h.frame(&mut tl, vec![Event::PointerMoved(away)], Modifiers::NONE);
        assert!(egui::Popup::is_any_open(&h.ctx), "the menu is open");
    }
    h.frame(&mut tl, vec![press(egui::Key::Escape)], Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);

    // A box selects every keyframe it covers, also those drawn as one.
    let (from, to) = (drawn[100].1, drawn[200].1);
    let up = vec2(0.0, 40.0);
    h.drag(&mut tl, from + up, to - vec2(0.0, 2.0), Modifiers::NONE);
    let selected = h.session().lock().selected_keys.len() as f32;
    let share = (to.x - from.x) / (drawn[drawn.len() - 1].1.x - drawn[0].1.x);
    assert!(
        (selected / (10_800.0 * share) - 1.0).abs() < 0.15,
        "{selected} selected"
    );
    // All selected, the panel is as fast: each look for a keyframe among the
    // selected ones went through them all.
    let all: Vec<KeyRef> = (0..10_800)
        .map(|i| KeyRef::new(layer.clone(), ROT, at(i)))
        .collect();
    h.session().lock().selected_keys = all;
    let start = std::time::Instant::now();
    for _ in 0..5 {
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    }
    let each = start.elapsed() / 5;
    assert!(each.as_millis() < 250, "{each:?} a frame");
}

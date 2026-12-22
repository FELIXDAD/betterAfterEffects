//! Puppet tools: a click adds a pin (and the Puppet effect), a drag moves it.

use super::*;

#[test]
fn puppet_pins_are_added_on_a_click_and_dragged_in_one_step() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    assert_eq!(r.invocations[0].id, "puppet.add_pin");
    h.apply(&r);
    let effects = bae_motion::effect::effects_of(&h.stage, &solid);
    assert_eq!(effects.len(), 1, "the first pin adds the Puppet effect");
    let pins = bae_motion::puppet::pins_of(&h.stage, &effects[0]);
    assert_eq!(pins.len(), 1);
    let pin = pins[0].clone();
    // Layer pixels: the solid's centre.
    assert!(close(vec2v(h.value(&pin, "rest")), [100.0, 50.0]));
    // A second pin on the same effect.
    let r = h.click(260.0, 160.0, Modifiers::NONE);
    h.apply(&r);
    assert_eq!(bae_motion::puppet::pins_of(&h.stage, &effects[0]).len(), 2);
    assert_eq!(bae_motion::effect::effects_of(&h.stage, &solid).len(), 1);
    // Dragging the first pin: one undo step at the end.
    h.drag_to((320.0, 180.0), (340.0, 190.0), Modifiers::NONE);
    let r = h.release((340.0, 190.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    let ev = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
    let moved = ev.layer(&solid).unwrap().effects[0]
        .children
        .iter()
        .find(|c| c.path == pin)
        .and_then(|c| c.get("position").cloned());
    let moved = vec2v(moved);
    assert!(close(moved, [120.0, 60.0]), "{moved:?}");
    assert!(
        close(vec2v(h.value(&pin, "rest")), [100.0, 50.0]),
        "rest stays"
    );
    // The Timeline shows Puppet ▸ Mesh 1 ▸ Deform ▸ Puppet Pin 1 ▸ Position.
    let labels = |n: &crate::props::Node| match n {
        crate::props::Node::Group {
            label, children, ..
        } => (label.clone(), children.clone()),
        crate::props::Node::Prop { label, .. } => (label.clone(), Vec::new()),
    };
    let fx = crate::props::effect_nodes(&h.stage, &solid);
    let (_, fx_children) = labels(&fx[0]);
    let (mesh, mesh_children) = labels(fx_children.last().unwrap());
    assert_eq!(mesh, "Mesh 1");
    let (deform, pin_rows) = labels(&mesh_children[0]);
    assert_eq!(deform, "Deform");
    let (first, props) = labels(&pin_rows[0]);
    assert_eq!(first, "Puppet Pin 1");
    assert_eq!(labels(&props[0]).0, "Position");
    // Shift adds the second pin; a drag moves both; Delete removes both in
    // one step (the effect stays).
    let second = bae_motion::puppet::pins_of(&h.stage, &effects[0])[1].clone();
    let pin_at = |h: &H, p: &PrimPath| {
        let ev = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
        let v = ev.layer(&solid).unwrap().effects[0]
            .children
            .iter()
            .find(|c| c.path == *p)
            .and_then(|c| c.get("position").cloned());
        vec2v(v)
    };
    let before = pin_at(&h, &second);
    h.click(340.0, 190.0, Modifiers::NONE);
    h.click(260.0, 160.0, Modifiers::SHIFT);
    h.drag_to((340.0, 190.0), (350.0, 190.0), Modifiers::NONE);
    let r = h.release((350.0, 190.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "one undo step for both");
    h.apply(&r);
    let after = pin_at(&h, &second);
    assert!(close(after, [before[0] + 10.0, before[1]]), "{after:?}");
    let r = h.action_with(crate::actions::ids::DELETE, json!({}));
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "puppet.delete_pins");
    h.apply(&r);
    assert!(bae_motion::puppet::pins_of(&h.stage, &effects[0]).is_empty());
    assert_eq!(bae_motion::effect::effects_of(&h.stage, &solid).len(), 1);
}

/// A selected Advanced pin's ring rotates it, its square scales it (live,
/// one undo step each).
#[test]
fn advanced_pins_turn_on_their_ring_and_scale_on_its_square() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetAdvanced);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    let effects = bae_motion::effect::effects_of(&h.stage, &solid);
    let pin = bae_motion::puppet::pins_of(&h.stage, &effects[0])[0].clone();
    // Select it: the ring appears (radius 24 points).
    h.click(320.0, 180.0, Modifiers::NONE);
    let centre = h.screen(320.0, 180.0);
    let value = |h: &H, attr: &str| {
        let ev = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
        ev.layer(&solid).unwrap().effects[0]
            .children
            .iter()
            .find(|c| c.path == pin)
            .and_then(|c| c.f64(attr))
            .unwrap()
    };
    let drag = |h: &mut H, from: Pos2, to: Pos2| {
        h.move_to(from, Modifiers::NONE, Vec::new());
        h.pointer_button(from, true, Modifiers::NONE);
        for i in 1..=6 {
            h.move_to(
                from + (to - from) * (i as f32 / 6.0),
                Modifiers::NONE,
                Vec::new(),
            );
        }
        h.pointer_button(to, false, Modifiers::NONE)
    };
    // The ring below the pin, dragged a quarter turn back: −90°.
    let r = drag(
        &mut h,
        centre + egui::vec2(0.0, 24.0),
        centre + egui::vec2(24.0, 0.0),
    );
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    assert!(
        (value(&h, "rotation") + 90.0).abs() < 1.0,
        "{}",
        value(&h, "rotation")
    );
    // The square now sits at −90° (above the pin): dragged out to twice the
    // radius, 200 %.
    let r = drag(
        &mut h,
        centre + egui::vec2(0.0, -24.0),
        centre + egui::vec2(0.0, -48.0),
    );
    h.apply(&r);
    assert!(
        (value(&h, "scale") - 200.0).abs() < 2.0,
        "{}",
        value(&h, "scale")
    );
}

/// A marquee dragged from off the layer selects the pins inside it (Shift
/// adds); a press on the layer still adds a pin.
#[test]
fn a_marquee_selects_puppet_pins() {
    let mut h = H::new();
    // The solid spans comp x 220…420, y 130…230.
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    for (x, y) in [(260.0, 160.0), (380.0, 200.0)] {
        let r = h.click(x, y, Modifiers::NONE);
        h.apply(&r);
    }
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    let pins = bae_motion::puppet::pins_of(&h.stage, &effect);
    assert_eq!(pins.len(), 2);
    let deleted = |h: &mut H| {
        let r = h.action_with(crate::actions::ids::DELETE, json!({}));
        assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
        r.invocations[0].params["pins"].clone()
    };
    // From above the layer's top-left corner, around the first pin only.
    h.drag_to((200.0, 100.0), (300.0, 180.0), Modifiers::NONE);
    let r = h.release((300.0, 180.0), Modifiers::NONE);
    assert!(
        r.invocations.is_empty(),
        "no pin added: {:?}",
        r.invocations
    );
    assert_eq!(deleted(&mut h), json!([pins[0]]));
    // Shift: a marquee around the other pin adds it to the selected one.
    h.click(260.0, 160.0, Modifiers::NONE);
    h.drag_to((440.0, 250.0), (360.0, 190.0), Modifiers::SHIFT);
    h.release((360.0, 190.0), Modifiers::SHIFT);
    assert_eq!(deleted(&mut h), json!([pins[0], pins[1]]));
}

/// Cmd/Ctrl-dragging a pin records its motion (AE): the comp time runs on
/// while the pointer moves it, and releasing writes its Position keyframes
/// in one undo step.
#[test]
fn command_dragging_a_pin_records_its_motion() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    let pin = bae_motion::puppet::pins_of(&h.stage, &effect)[0].clone();
    let m = Modifiers::COMMAND;
    let a = h.screen(320.0, 180.0);
    h.move_to(a, m, Vec::new());
    h.pointer_button(a, true, m);
    for i in 1..=30 {
        let b = h.screen(320.0 + f64::from(i) * 2.0, 180.0);
        let r = h.move_to(b, m, Vec::new());
        assert!(r.invocations.is_empty(), "nothing written while recording");
    }
    let comp = h.comp.clone();
    let now = h.session().lock().time(&comp);
    assert!(
        now >= bae_model::Time::from_seconds(0.4),
        "the comp time runs while recording: {now:?}"
    );
    let r = h.release((380.0, 180.0), m);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    assert_eq!(r.invocations[0].id, "attr.set_many");
    h.apply(&r);
    let spec = query::attr_spec(&h.stage, &pin, "position")
        .unwrap()
        .clone();
    assert!(spec.keyframes.len() >= 2, "{:?}", spec.keyframes.keys());
    let (_, last) = spec.keyframes.iter().next_back().unwrap();
    // 60 px right of the solid's centre (layer pixels).
    assert!(close(vec2v(Some(last.value.clone())), [160.0, 50.0]));
}

/// A pin added where others have moved the layer takes hold of what shows
/// there, not of what was there: the picture stays. Beside the mesh a click
/// adds none, neither to the layer behind; beyond the layer's own place it
/// does where the mesh is.
#[test]
fn a_pin_goes_on_the_mesh_as_it_is() {
    let mut h = H::new();
    let behind = h.solid([600.0, 340.0], [320.0, 180.0]);
    // Comp x 220…420, y 130…230.
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    h.drag_to((320.0, 180.0), (440.0, 180.0), Modifiers::NONE);
    let r = h.release((440.0, 180.0), Modifiers::NONE);
    h.apply(&r);
    h.frame(Vec::new(), Modifiers::NONE);
    // The mesh is 120 px further right.
    let r = h.click(500.0, 160.0, Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    h.apply(&r);
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    let pins = bae_motion::puppet::pins_of(&h.stage, &effect);
    assert_eq!(pins.len(), 2);
    let rest = vec2v(h.value(&pins[1], "rest"));
    assert!(
        (rest[0] - 160.0).abs() < 1e-6 && (rest[1] - 30.0).abs() < 1e-6,
        "{rest:?}"
    );
    let ev = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
    let pins = bae_anim::puppet::pins(&ev.layer(&solid).unwrap().effects[0].children);
    let by = pins[1].position - pins[1].rest;
    assert!((by.x - 120.0).abs() < 1e-6 && by.y.abs() < 1e-6, "{by}");
    // Where the layer was, with the other one behind.
    let r = h.click(240.0, 160.0, Modifiers::NONE);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    assert!(bae_motion::effect::effects_of(&h.stage, &behind).is_empty());
}

/// The selected layer gets the pin, though another one covers it.
#[test]
fn a_pin_goes_on_the_selected_layer() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    let over = h.solid([600.0, 340.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    assert_eq!(bae_motion::effect::effects_of(&h.stage, &solid).len(), 1);
    assert!(bae_motion::effect::effects_of(&h.stage, &over).is_empty());
}

/// A null that follows a pin by the pick whip's expression moves with it
/// while it is dragged, not only once it is let go.
#[test]
fn what_follows_a_pin_moves_while_it_is_dragged() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    let follower = h.solid([10.0, 10.0], [0.0, 0.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    let pin = bae_motion::puppet::pins_of(&h.stage, &effect)[0].clone();
    let source = crate::expr::reference(&h.stage, &follower, &pin, Some("position")).unwrap();
    let name = query::display_name_of(&h.stage, &solid);
    assert_eq!(
        source,
        format!(
            "thisComp.layer(\"{name}\").effect(\"Puppet\").arap.mesh(\"Mesh 1\")\
             .deform(\"Puppet Pin 1\").position"
        )
    );
    let params = json!({"path": follower, "attr": "transform:position", "source": source});
    h.reg
        .execute(&mut h.stage, &h.author, "attr.set_expression", params)
        .unwrap();
    h.frame(Vec::new(), Modifiers::NONE);
    let at = |h: &H| {
        let comp = h.viewer.last_comp.clone().unwrap();
        comp.layer(&follower).unwrap().transform.position.x
    };
    assert!((at(&h) - 100.0).abs() < 1e-6, "{}", at(&h));
    h.drag_to((320.0, 180.0), (360.0, 180.0), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!((at(&h) - 140.0).abs() < 1.0, "{}", at(&h));
    h.release((360.0, 180.0), Modifiers::NONE);
}

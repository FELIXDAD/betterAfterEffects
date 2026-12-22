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
    // The Timeline shows Puppet ▸ Mesh 1 ▸ Density, Expansion, Deform ▸
    // Puppet Pin 1 ▸ Pin Type, Position.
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
    let names: Vec<String> = mesh_children.iter().map(|n| labels(n).0).collect();
    assert_eq!(names, ["Density", "Expansion", "Deform"]);
    let (deform, pin_rows) = labels(&mesh_children[2]);
    assert_eq!(deform, "Deform");
    let (first, props) = labels(&pin_rows[0]);
    assert_eq!(first, "Puppet Pin 1");
    let names: Vec<String> = props.iter().map(|n| labels(n).0).collect();
    assert_eq!(names, ["Pin Type", "Position"]);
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

/// Alt/Option drags a marquee on the layer too; Select All with a pin
/// selected picks the others of its kind; the Timeline's rows are the
/// selection, so it is the pins that are copied and pasted.
#[test]
fn pins_are_selected_with_alt_and_select_all() {
    let mut h = H::new();
    // Comp x 220…420, y 130…230.
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    for (x, y) in [(250.0, 160.0), (320.0, 200.0), (390.0, 160.0)] {
        let r = h.click(x, y, Modifiers::NONE);
        h.apply(&r);
    }
    h.tools().lock().set(Tool::PuppetOverlap);
    let r = h.click(300.0, 150.0, Modifiers::NONE);
    h.apply(&r);
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    let pins = bae_motion::puppet::pins_of(&h.stage, &effect);
    assert_eq!(pins.len(), 4);
    // An Overlap pin does something from the start, as in AE.
    assert_eq!(h.value(&pins[3], "in_front"), Some(Value::Float(50.0)));
    assert_eq!(h.value(&pins[3], "extent"), Some(Value::Float(15.0)));
    h.tools().lock().set(Tool::PuppetPosition);
    let row = |p: &PrimPath| format!("{solid}#{p}");
    let [a, b] = [h.screen(235.0, 145.0), h.screen(340.0, 215.0)];
    h.move_to(a, Modifiers::ALT, Vec::new());
    let r = h.pointer_button(a, true, Modifiers::ALT);
    assert!(r.invocations.is_empty(), "a pin added: {:?}", r.invocations);
    h.move_to(b, Modifiers::ALT, Vec::new());
    h.pointer_button(b, false, Modifiers::ALT);
    let rows = |h: &H| h.session().lock().selected_groups.clone();
    assert_eq!(rows(&h), [row(&pins[0]), row(&pins[1]), row(&pins[3])]);
    // One pin, then all like it.
    h.click(250.0, 160.0, Modifiers::NONE);
    assert_eq!(rows(&h), [row(&pins[0])]);
    h.action_with(crate::actions::ids::SELECT_ALL, json!({}));
    assert_eq!(rows(&h), [row(&pins[0]), row(&pins[1]), row(&pins[2])]);
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&solid)
    );
}

/// Every selected pin is recorded, each from where it is.
#[test]
fn recording_moves_all_selected_pins() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    for x in [260.0, 380.0] {
        let r = h.click(x, 180.0, Modifiers::NONE);
        h.apply(&r);
    }
    h.click(260.0, 180.0, Modifiers::NONE);
    h.click(380.0, 180.0, Modifiers::SHIFT);
    let m = Modifiers::COMMAND;
    let a = h.screen(260.0, 180.0);
    h.move_to(a, m, Vec::new());
    h.pointer_button(a, true, m);
    for i in 1..=30 {
        let b = h.screen(260.0, 180.0 + f64::from(i));
        h.move_to(b, m, Vec::new());
    }
    let r = h.release((260.0, 210.0), m);
    assert_eq!(r.invocations.len(), 1, "one undo step: {:?}", r.invocations);
    h.apply(&r);
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    for (pin, x) in bae_motion::puppet::pins_of(&h.stage, &effect)
        .iter()
        .zip([40.0, 160.0])
    {
        let spec = query::attr_spec(&h.stage, pin, "position").unwrap();
        let (_, last) = spec.keyframes.iter().next_back().unwrap();
        assert!(spec.keyframes.len() >= 2);
        assert!(
            close(vec2v(Some(last.value.clone())), [x, 80.0]),
            "{last:?}"
        );
    }
}

/// With the Overlap tool the layer's outline shows where it rests, and what
/// the pins reach; with the Position tool it does not.
#[test]
fn the_overlap_tool_shows_the_outline_at_rest() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    // Moved away, 150 px to the right.
    h.drag_to((320.0, 180.0), (470.0, 180.0), Modifiers::NONE);
    let r = h.release((470.0, 180.0), Modifiers::NONE);
    h.apply(&r);
    let left = h.screen(217.0, 180.0).x;
    let reaches_left = |h: &mut H| {
        let grey = egui::Color32::from_gray(170);
        h.frame(Vec::new(), Modifiers::NONE);
        h.shapes.iter().any(|s| match &s.shape {
            egui::Shape::LineSegment { points, stroke } => {
                stroke.color == grey && points.iter().any(|p| (p.x - left).abs() < 2.0)
            }
            _ => false,
        })
    };
    assert!(!reaches_left(&mut h));
    h.tools().lock().set(Tool::PuppetOverlap);
    assert!(reaches_left(&mut h), "the outline where the layer rests");
}

/// With the Selection tool the pins show while the Puppet effect or a pin is
/// selected, not for the layer alone.
#[test]
fn pins_show_with_other_tools_while_the_effect_is_selected() {
    let mut h = H::new();
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    let pin = bae_motion::puppet::pins_of(&h.stage, &effect)[0].clone();
    h.tools().lock().set(Tool::Selection);
    let at = h.screen(320.0, 180.0);
    let shown = |h: &mut H| {
        h.frame(Vec::new(), Modifiers::NONE);
        h.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Circle(c) => {
                c.center.distance(at) < 1.0
                    && c.stroke.color == egui::Color32::from_rgb(250, 215, 40)
            }
            _ => false,
        })
    };
    assert!(!shown(&mut h), "for the layer alone");
    for row in [&effect, &pin] {
        h.session().lock().selected_groups = vec![format!("{solid}#{row}")];
        assert!(shown(&mut h), "{row}");
    }
}

/// A selected pin that moves shows its path, a square per keyframe, and the
/// Selection tool drags them (one `key.edit`).
#[test]
fn a_selected_pin_shows_its_motion_path() {
    let mut h = H::new();
    // Comp x 220…420, y 130…230.
    let solid = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::PuppetPosition);
    let r = h.click(320.0, 180.0, Modifiers::NONE);
    h.apply(&r);
    let effect = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    let pin = bae_motion::puppet::pins_of(&h.stage, &effect)[0].clone();
    let end = bae_model::Time::from_seconds(1.0);
    let params = json!({
        "path": pin, "attr": "position", "time": end,
        "value": Value::Vec2([140.0, 80.0]),
    });
    h.reg
        .execute(&mut h.stage, &h.author, "attr.set_at", params)
        .unwrap();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(h.viewer.motion_path.last.keys.is_empty(), "not selected");
    h.session().lock().selected_groups = vec![format!("{solid}#{pin}")];
    h.frame(Vec::new(), Modifiers::NONE);
    let last = h.viewer.motion_path.last.clone();
    let [from, to] = [h.screen(320.0, 180.0), h.screen(360.0, 210.0)];
    let at: Vec<_> = last.keys.iter().map(|(_, p)| *p).collect();
    assert!(
        at.len() == 2 && at[0].distance(from) < 0.1 && at[1].distance(to) < 0.1,
        "{at:?}"
    );
    assert!(last.dots.len() > 20, "a dot per frame: {}", last.dots.len());
    h.drag_to((360.0, 210.0), (370.0, 200.0), Modifiers::NONE);
    let r = h.release((370.0, 200.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    assert_eq!(r.invocations[0].id, "key.edit");
    h.apply(&r);
    let spec = query::attr_spec(&h.stage, &pin, "position").unwrap();
    let moved = vec2v(Some(spec.keyframes[&end].value.clone()));
    assert!(
        (moved[0] - 150.0).abs() < 0.5 && (moved[1] - 70.0).abs() < 0.5,
        "{moved:?}"
    );
}

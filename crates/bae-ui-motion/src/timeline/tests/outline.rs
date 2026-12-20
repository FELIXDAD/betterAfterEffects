//! The outline's metrics (AE 26).

use super::*;

#[test]
fn outline_follows_ae_metrics() {
    // Positions measured on AE 26's Timeline: the Shy switch at x 275, the
    // expand arrow at x 76 (left of the label), rows 17 points apart.
    let mut h = H::new();
    let comp = h.comp.clone();
    let solid = h.layer.clone();
    let other = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let mut tl = h.bars();
    let bar = |tl: &TimelinePanel, l: &PrimPath| {
        tl.last_bars
            .iter()
            .find(|(p, _)| p == l)
            .map(|(_, r)| r.center().y)
            .unwrap()
    };
    assert_eq!((bar(&tl, &solid) - bar(&tl, &other)).abs(), 17.0);
    let y = bar(&tl, &solid);
    let r = h.click(&mut tl, pos2(275.0, y), Modifiers::NONE);
    h.apply(&r);
    let shy = query::static_value(&h.stage.prim(&solid).unwrap(), "shy");
    assert_eq!(shy.and_then(|v| v.as_bool()), Some(true));
    h.session().lock().reveal.clear();
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let y = bar(&tl, &solid);
    let rows = tl.last_bars.len();
    h.click(&mut tl, pos2(76.0, y), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(
        tl.expanded_layer(&solid),
        "the arrow at x 76 expands the layer"
    );
    assert_eq!(tl.last_bars.len(), rows);
}

/// A property that a sublayer stronger than the edit target decides has a
/// marker after its name; hovering it names the sublayer. One the user's
/// own sublayer decides has none.
#[test]
fn a_property_decided_above_the_edit_target_is_marked() {
    let mut h = H::new();
    let layer = h.layer.clone();
    let agent = bae_model::SublayerId::new("agent/claude").unwrap();
    h.stage.create_sublayer(agent.clone(), 0).unwrap();
    h.stage.set_edit_target(&agent).unwrap();
    h.run(
        "attr.set",
        json!({"path": layer, "attr": POS, "value": vec3(10.0, 20.0)}),
    );
    h.stage
        .set_edit_target(&bae_model::SublayerId::root())
        .unwrap();
    let mut tl = TimelinePanel::default();
    h.session().lock().reveal.insert(
        layer.clone(),
        crate::session::Reveal::Attrs(vec![POS.into(), ROT.into()]),
    );
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let name = |h: &H, text: &str| {
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .find(|(s, _)| s == text)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("no {text}"))
    };
    let tip = crate::origin::tip(&agent);
    let hover = |h: &mut H, tl: &mut TimelinePanel, at: Pos2| {
        h.frame(tl, vec![Event::PointerMoved(at)], Modifiers::NONE);
        for _ in 0..60 {
            h.frame(tl, Vec::new(), Modifiers::NONE);
        }
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .any(|(s, _)| *s == tip)
    };
    let position = name(&h, "Position");
    assert!(
        hover(
            &mut h,
            &mut tl,
            pos2(position.right() + 7.0, position.center().y)
        ),
        "no tip by the Position marker"
    );
    let rotation = name(&h, "Rotation");
    assert!(!hover(
        &mut h,
        &mut tl,
        pos2(rotation.right() + 7.0, rotation.center().y)
    ));
}

/// Someone else changing a property right now: an editing mark after its
/// name (and on its layer's row), named for screen readers and on hover.
#[test]
fn a_property_someone_else_is_changing_is_marked() {
    let mut h = H::new();
    let layer = h.layer.clone();
    let others = bae_ui::presence::Collaborators::default();
    others.set(vec![bae_ui::presence::Collaborator {
        id: "p1".into(),
        name: "小林".into(),
        color: egui::Color32::from_rgb(200, 60, 40),
        editing: vec![(layer.clone(), POS.to_owned())],
        ..Default::default()
    }]);
    h.resources.insert(others);
    let mut tl = TimelinePanel::default();
    h.session().lock().reveal.insert(
        layer.clone(),
        crate::session::Reveal::Attrs(vec![POS.into(), ROT.into()]),
    );
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let labels = h.labels(&mut tl);
    let tip = crate::presence::editing_tip("小林");
    assert_eq!(
        labels.iter().filter(|l| **l == tip).count(),
        2,
        "the Position row and the layer's row: {labels:?}"
    );
}

//! Essential Graphics (AE 26): Animation ▸ Add Property to Essential Graphics
//! publishes the selected property in its comp's list and opens the panel,
//! which shows it; a pre-comp layer of that comp gets its own value for it
//! (its Essential Properties), and only that layer's view of the comp
//! changes. One undo takes the value back.

use super::*;
use bae_model::{Time, essential};
use serde_json::json;

#[test]
fn a_published_property_gets_a_value_per_pre_comp_layer() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let inner = h.state().active_comp().unwrap();
    let solid = h.state().layers()[0].clone();
    h.state().session().lock().selected_props = vec![(solid.clone(), "transform:opacity".into())];
    let item = h
        .state()
        .menu_items()
        .into_iter()
        .find(|i| i.invocation.id == "motion.anim.add_property_to_essential_graphics")
        .expect("Animation ▸ Add Property to Essential Graphics");
    assert!(h.state_mut().menu(&item.id), "the menu item is greyed");
    settle(&mut h);
    let listed = essential::properties(h.state().stage(), &inner);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert!(listed[0].name.ends_with("Opacity"), "{}", listed[0].name);
    let texts = painted_texts(&h);
    assert!(
        texts.iter().any(|t| t.contains(&listed[0].name)),
        "the panel does not show it: {texts:?}"
    );
    // Two pre-comp layers of it in another comp; the first gets 25 %.
    h.state_mut().dispatch(Invocation::with_params(
        "comp.create",
        json!({"name": "Main", "width": 320, "height": 180, "fps": 30}),
    ));
    let stage = h.state().stage();
    let main = bae_motion::query::comps(stage)
        .into_iter()
        .find(|c| bae_motion::query::display_name_of(stage, c) == "Main")
        .unwrap();
    for _ in 0..2 {
        h.state_mut().dispatch(Invocation::with_params(
            "layer.create",
            json!({"kind": "pre_comp", "comp": main, "source": inner}),
        ));
    }
    let layers = bae_motion::query::comp_layers(h.state().stage(), &main);
    let attr = listed[0].override_attr();
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_at",
        json!({"path": layers[0], "attr": attr, "time": 0, "value": {"type": "float", "value": 25.0}}),
    ));
    let nested = |h: &Ui, i: usize| {
        let e = bae_anim::evaluate_comp(h.state().stage(), &main, Time::ZERO).unwrap();
        let bae_anim::LayerSource::Comp { nested, .. } = &e.layers[i].source else {
            panic!()
        };
        nested.as_ref().unwrap().layers[0].opacity
    };
    assert!((nested(&h, 0) - 0.25).abs() < 1e-9);
    assert!((nested(&h, 1) - 1.0).abs() < 1e-9);
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert!((nested(&h, 0) - 1.0).abs() < 1e-9);
}

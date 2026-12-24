//! Warp Stabilizer: what a project already knows about a shot is used as it is.

use super::Harness;
use crate::tracker::stabilizer;
use bae_model::{
    PrimPath, Time, Value,
    effect::{
        param_attr,
        stabilizer::{CELLS, MATCH_NAME, MOTION, QUALITY},
    },
};
use bae_ui::{PanelContext, PanelId, PanelRequests};
use serde_json::json;

/// The effects that wait for their analysis, after the window looked twice.
fn waiting(h: &Harness) -> Vec<PrimPath> {
    let id = PanelId::new("tracker");
    let mut requests = PanelRequests::default();
    for _ in 0..2 {
        let mut cx = PanelContext::new(&id, "T", &h.stage, &h.author, &h.resources, &mut requests);
        stabilizer::tick(&h.ctx, &mut cx);
    }
    stabilizer::waiting_for_test(&h.resources)
}

#[test]
fn an_analysis_stays_until_it_is_asked_for_again() {
    let mut h = Harness::new();
    let mut builder = bae_app::AppBuilder::new();
    builder
        .add_module(bae_render::RenderModule)
        .add_module(bae_effects::EffectsModule);
    let mut app = builder.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    h.resources.insert(stabilizer::Shared::default());
    let (comp, solid, _) = h.comp_with_layers();
    h.session().lock().open_comp(&comp);
    let fx = h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": MATCH_NAME}),
    );
    let fx = PrimPath::new(fx["effects"][0].as_str().unwrap()).unwrap();
    let only = std::slice::from_ref(&fx);
    assert_eq!(waiting(&h), only, "a new one is analyzed by itself");

    // As a project from before has it: found another way, of the same kind.
    let points = |x: f64| vec![json!({"center": [x, 0.], "confidence": 100.}); CELLS];
    let frames: Vec<_> = (0..3)
        .map(|i| json!({"time": Time(i * 1000), "points": points(i as f64)}))
        .collect();
    h.run(
        "tracker.record_stabilization",
        json!({"effect": fx, "quality": 2, "frames": frames}),
    );
    let motion = |h: &Harness| {
        let effect = h.stage.prim(&fx).unwrap();
        effect.attr(&param_attr(MOTION)).unwrap().clone()
    };
    let before = motion(&h);
    assert_eq!(before.keyframes.len(), 3);
    // Just opened.
    h.resources.insert(stabilizer::Shared::default());
    assert_eq!(waiting(&h), []);
    let set = |h: &mut Harness, id: u32, value: Value| {
        h.run(
            "attr.set",
            json!({"path": fx, "attr": param_attr(id), "value": value}),
        );
    };
    // Smoothness, and the method.
    set(&mut h, 20, Value::Float(75.));
    set(&mut h, 28, Value::Int(2));
    assert_eq!(waiting(&h), []);
    assert_eq!(motion(&h), before);
    // Detailed Analysis is another kind.
    set(&mut h, 36, Value::Bool(true));
    assert_eq!(waiting(&h), only);
    assert_eq!(motion(&h), before);
    let kept = h.stage.prim(&fx).unwrap();
    assert_eq!(kept.value(&param_attr(QUALITY)), Some(&Value::Int(2)));
}

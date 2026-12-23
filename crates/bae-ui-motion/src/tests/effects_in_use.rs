//! Plug-ins found while a project is open: only those it uses count.

use super::Harness;
use crate::effects_in_use::EffectsInUse;
use bae_app::Owner;
use bae_render::Effect;
use bae_render::effect::registry_id;
use serde_json::json;
use std::sync::Arc;

#[test]
fn only_effects_the_project_uses_count() {
    let mut builder = bae_app::AppBuilder::new();
    builder
        .add_module(bae_render::RenderModule)
        .add_module(bae_effects::EffectsModule);
    let mut app = builder.build();
    let registry = app.registry::<dyn Effect>();
    let mut h = Harness::new();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    let (_, solid, _) = h.comp_with_layers();
    let blur = "ADBE Gaussian Blur 2";
    let apply = |h: &mut Harness, name: &str| {
        h.run(
            "effect.apply",
            json!({"layers": [solid], "match_name": name}),
        );
    };
    apply(&mut h, blur);
    let any = registry.get(&registry_id(blur)).unwrap();
    let find = |id: &str| {
        let id = registry_id(id).into_owned();
        let owner = Owner::plugin("vendor");
        registry.replace(owner, id, fresh(&any)).unwrap();
    };
    let mut effects = EffectsInUse::default();
    let first = effects.version(&h.stage, &registry);
    find("Vendor One");
    find("Vendor Two");
    assert_eq!(
        effects.version(&h.stage, &registry),
        first,
        "used by nothing"
    );
    // An edit that adds no effect keeps it too.
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "transform:opacity",
               "value": {"type": "float", "value": 50.0}}),
    );
    find("Vendor Three");
    assert_eq!(effects.version(&h.stage, &registry), first);
    // The one it uses is replaced, or gone.
    find(blur);
    let second = effects.version(&h.stage, &registry);
    assert_eq!(second, registry.generation());
    registry.unregister(&registry_id(blur));
    let third = effects.version(&h.stage, &registry);
    assert_eq!(third, registry.generation());
    // One found before the project used it.
    find(blur);
    effects.version(&h.stage, &registry);
    find("ADBE Tint");
    let before = effects.version(&h.stage, &registry);
    assert!(before < registry.generation());
    apply(&mut h, "ADBE Tint");
    let after = effects.version(&h.stage, &registry);
    assert_eq!(after, registry.generation());
    find("ADBE Tint");
    assert_eq!(effects.version(&h.stage, &registry), registry.generation());
}

/// The same effect as another object (as a plug-in found again is).
fn fresh(effect: &Arc<dyn Effect>) -> Arc<dyn Effect> {
    struct Again(Arc<dyn Effect>);
    impl Effect for Again {
        fn def(&self) -> &bae_model::EffectDef {
            self.0.def()
        }
        fn render(
            &self,
            ctx: &mut bae_render::EncodeContext<'_>,
            params: &bae_render::EffectParams<'_>,
            input: &bae_render::GpuImage,
            output_roi: bae_render::IRect,
        ) -> Result<bae_render::GpuImage, bae_render::RenderError> {
            self.0.render(ctx, params, input, output_roi)
        }
    }
    Arc::new(Again(effect.clone()))
}

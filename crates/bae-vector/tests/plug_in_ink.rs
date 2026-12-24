//! What of a shape an AE plug-in gets: where it has pixels, as AE 26.2.1 gives it to one
//! (BAE's own probe plug-in in both).

use std::sync::{Arc, Mutex};

use bae_anim::Evaluator;
use bae_model::effect::EffectDef;
use bae_model::{AuthorId, CommandRegistry, FrameRate, Time, Value};
use bae_render::effect::{Effect, EffectParams};
use bae_render::fixture::SceneBuilder;
use bae_render::source::EncodeContext;
use bae_render::{AnimEvaluator, GpuImage, IRect, RenderError, RenderRequest, Renderer};
use bae_vector::render::ShapeProvider;
use serde_json::json;

/// Hands its input on and notes all it could have had.
struct PlugIn(EffectDef, Arc<Mutex<Option<IRect>>>);

impl Effect for PlugIn {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn uses_comp_layers(&self) -> bool {
        true
    }

    fn gets_only_ink(&self) -> bool {
        true
    }

    fn required_input(&self, _: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        *self.1.lock().unwrap() = Some(available);
        output
    }

    fn render(
        &self,
        _: &mut EncodeContext<'_>,
        _: &EffectParams<'_>,
        input: &GpuImage,
        _: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

/// What the plug-in gets of a rectangle of `size` at `at` in a 320 × 180 comp (`turned`: a
/// 3D layer turned by 30° about y).
fn given(
    renderer: &mut Renderer,
    had: &Mutex<Option<IRect>>,
    size: [f64; 2],
    at: [f64; 2],
    turned: bool,
) -> [i32; 4] {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("main", 320, 180, FrameRate::FPS_30, Time::ONE_SECOND)
        .unwrap();
    let layer = b.layer(&comp, "shape", "shape", None).unwrap();
    let mut stage = b.into_stage();
    let registry = CommandRegistry::with_builtins();
    let mut run = |id: &str, params: serde_json::Value| {
        registry
            .execute(&mut stage, &AuthorId::system(), id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
    };
    let l = layer.as_str();
    for (path, kind) in [
        ("contents", "Folder"),
        ("contents/group", "ShapeGroup"),
        ("contents/group/rect", "Rect"),
        ("contents/group/fill", "Fill"),
        ("effects", "Folder"),
        ("effects/fx", "Effect"),
    ] {
        run(
            "prim.create",
            json!({"path": format!("{l}/{path}"), "prim_type": kind}),
        );
    }
    for (path, attr, value) in [
        ("", "transform:position", Value::Vec3([at[0], at[1], 0.0])),
        ("/contents/group/rect", "size", Value::Vec2(size)),
        (
            "/contents/group/fill",
            "color",
            Value::Color([0.2, 0.8, 0.4, 1.0]),
        ),
        (
            "/effects/fx",
            "match_name",
            Value::String("test.ink".into()),
        ),
    ] {
        let value = serde_json::to_value(&value).unwrap();
        run(
            "attr.set",
            json!({"path": format!("{l}{path}"), "attr": attr, "value": value}),
        );
    }
    let evaluated = Evaluator::new()
        .evaluate_comp(&stage, &comp, Time::ZERO)
        .unwrap();
    let mut comp = AnimEvaluator::new(None)
        .convert(&stage, &evaluated, 0)
        .unwrap();
    if turned {
        let at = glam::DVec3::new(at[0], at[1], 0.0);
        let turn = glam::DMat4::from_rotation_y(30f64.to_radians());
        comp.layers[0].matrix_3d = Some(glam::DMat4::from_translation(at) * turn);
    }
    renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let r = had.lock().unwrap().take().expect("the plug-in was drawn");
    [r.x0, r.y0, r.x1, r.y1]
}

#[test]
fn a_plug_in_gets_where_a_shape_has_pixels() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // Vello's compute pipelines crash on WARP (see tests/gpu.rs).
    if gpu.adapter_info().device_type == bae_gpu::wgpu::DeviceType::Cpu {
        return;
    }
    let mut renderer = Renderer::new(gpu);
    renderer
        .providers_mut()
        .register(Arc::new(ShapeProvider::new()));
    let had = Arc::default();
    let def = EffectDef {
        match_name: "test.ink".into(),
        name: "Ink".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    renderer
        .effects_mut()
        .register(Arc::new(PlugIn(def, Arc::clone(&had))));
    let mut ask = |size, at, turned| given(&mut renderer, &had, size, at, turned);
    // All the comp shows of a 3D one.
    let turned = ask([120.0, 70.0], [160.0, 90.0], true);
    assert_eq!(turned, [0, 0, 320, 180]);
    let mut given = |size, at| ask(size, at, false);
    assert_eq!(given([120.0, 70.0], [160.0, 90.0]), [100, 55, 220, 125]);
    // What reaches out of the comp, too.
    assert_eq!(given([120.0, 70.0], [290.0, 150.5]), [230, 115, 350, 186]);
    // (AE has no limit; BAE keeps to the comp for one many times as large.)
    assert_eq!(given([4000.0, 3000.0], [160.0, 90.0]), [0, 0, 320, 180]);
}

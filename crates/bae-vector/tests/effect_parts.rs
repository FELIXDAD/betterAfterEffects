//! A shape layer drawn at a transform for the first time (a moving layer, every
//! frame) is a part of the frame's vector atlas. An effect that premultiplies
//! its input first (Gaussian Blur, Glow) reads it there, without a copy of its
//! own (#1080). Drawn again at the same transform, the layer gets a texture of
//! its own: both frames are the same bytes, also when the effect hands its
//! input back (no blur).

use std::sync::Arc;

use bae_anim::Evaluator;
use bae_gpu::{GpuContext, wgpu};
use bae_model::{AuthorId, CommandRegistry, FrameRate, PrimPath, Stage, Time, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, RenderRequest, Renderer, RendererConfig};
use bae_vector::render::ShapeProvider;
use serde_json::json;

fn gpu() -> Option<Arc<GpuContext>> {
    let ctx = bae_gpu::testing::shared_context()?;
    // Vello's compute pipelines crash on WARP (see tests/gpu.rs).
    (ctx.adapter_info().device_type != wgpu::DeviceType::Cpu).then_some(ctx)
}

fn run(stage: &mut Stage, registry: &CommandRegistry, id: &str, params: serde_json::Value) {
    registry
        .execute(stage, &AuthorId::system(), id, params)
        .unwrap_or_else(|e| panic!("{id}: {e}"));
}

fn set(stage: &mut Stage, registry: &CommandRegistry, prim: &str, attr: &str, value: Value) {
    let value = serde_json::to_value(&value).unwrap();
    run(
        stage,
        registry,
        "attr.set",
        json!({"path": prim, "attr": attr, "value": value}),
    );
}

/// A 320 × 180 comp with turned rectangles; the last carries `effects`
/// (match name, parameter id, value). The others share the atlas with it,
/// so its raster is not at the atlas's corner.
fn project(effects: &[(&str, u32, f64)]) -> (Stage, PrimPath) {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("main", 320, 180, FrameRate::FPS_30, Time::ONE_SECOND)
        .unwrap();
    let layers: Vec<PrimPath> = (0..4)
        .map(|i| b.layer(&comp, &format!("shape{i}"), "shape", None).unwrap())
        .collect();
    let mut stage = b.into_stage();
    let registry = CommandRegistry::with_builtins();
    let create = |stage: &mut Stage, path: String, ty: &str| {
        run(
            stage,
            &registry,
            "prim.create",
            json!({"path": path, "prim_type": ty}),
        );
        path
    };
    for (i, layer) in layers.iter().enumerate() {
        let l = layer.as_str();
        let i = i as f64;
        set(
            &mut stage,
            &registry,
            l,
            "transform:position",
            Value::Vec3([60.0 + 60.0 * i, 50.0 + 25.0 * i, 0.0]),
        );
        set(
            &mut stage,
            &registry,
            l,
            "transform:rotation",
            Value::Float(23.0 + 11.0 * i),
        );
        create(&mut stage, format!("{l}/contents"), "Folder");
        create(&mut stage, format!("{l}/contents/group"), "ShapeGroup");
        let rect = create(&mut stage, format!("{l}/contents/group/rect"), "Rect");
        set(
            &mut stage,
            &registry,
            &rect,
            "size",
            Value::Vec2([121.0 - 17.0 * i, 67.0 + 9.0 * i]),
        );
        let fill = create(&mut stage, format!("{l}/contents/group/fill"), "Fill");
        set(
            &mut stage,
            &registry,
            &fill,
            "color",
            Value::Color([0.9, 0.4 + 0.1 * i, 0.2, 1.0]),
        );
    }
    let l = layers[3].as_str();
    create(&mut stage, format!("{l}/effects"), "Folder");
    for (i, (match_name, id, value)) in effects.iter().enumerate() {
        let fx = create(&mut stage, format!("{l}/effects/fx{i}"), "Effect");
        set(
            &mut stage,
            &registry,
            &fx,
            "match_name",
            Value::String((*match_name).into()),
        );
        set(
            &mut stage,
            &registry,
            &fx,
            &format!("param:{id:04}"),
            Value::Float(*value),
        );
    }
    (stage, comp)
}

/// Two frames of the same time: the first draws the raster into the atlas
/// (the effect reads it there), the second draws it again into a texture of
/// its own. Their own texels, raw.
fn two_frames(gpu: &Arc<GpuContext>, effects: &[(&str, u32, f64)]) -> [Vec<u8>; 2] {
    let (stage, comp) = project(effects);
    // Every frame drawn: no frame cache, no layered cache.
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..RendererConfig::default()
        },
    );
    renderer
        .providers_mut()
        .register(Arc::new(ShapeProvider::new()));
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    let ec = Evaluator::new()
        .evaluate_comp(&stage, &comp, Time::ZERO)
        .unwrap();
    let rc = AnimEvaluator::new(None).convert(&stage, &ec, 0).unwrap();
    [(); 2].map(|_| {
        let frame = renderer.render_frame(&rc, &RenderRequest::full()).unwrap();
        assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
        let [w, h] = frame.image.texel_size();
        let raw = bae_gpu::transfer::read_texture(gpu, &frame.image.texture).unwrap();
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                out.extend_from_slice(raw.pixel(x, y));
            }
        }
        out
    })
}

fn same_both_ways(what: &str, effects: &[(&str, u32, f64)]) {
    let Some(gpu) = gpu() else {
        return;
    };
    let [atlas, own] = two_frames(&gpu, effects);
    assert!(atlas.iter().any(|b| *b != 0), "{what}: nothing drawn");
    let first = atlas.iter().zip(&own).position(|(a, b)| a != b);
    assert!(
        first.is_none(),
        "{what}: the frame read from the atlas differs from byte {first:?}"
    );
}

#[test]
fn blur_and_glow_read_the_atlas_as_their_own_copy() {
    same_both_ways(
        "Gaussian Blur + Glow",
        &[("ADBE Gaussian Blur 2", 1, 20.0), ("ADBE Glo2", 3, 30.0)],
    );
}

#[test]
fn glow_alone_reads_the_atlas_as_its_own_copy() {
    same_both_ways("Glow", &[("ADBE Glo2", 3, 30.0)]);
}

/// No blur: the effect hands its input back, and what draws it next gets
/// the same copy as ever.
#[test]
fn an_effect_handing_its_input_back_gives_the_same_frame() {
    same_both_ways("Gaussian Blur 0", &[("ADBE Gaussian Blur 2", 1, 0.0)]);
}

/// Motion blur in AE 26.2.1 also covers what moves in a shape layer: a rectangle that gets
/// wider, 24 fps, the shutter open for half a frame (`saveFrameToPng`).
#[test]
fn a_shape_that_grows_is_blurred() {
    use bae_model::FrameRate;
    use bae_render::fixture::SceneBuilder;
    use bae_render::{CompEvaluator as _, OutputAlpha};
    let Some(gpu) = gpu() else { return };
    let fps = FrameRate::FPS_24;
    let mut b = SceneBuilder::new();
    let comp = b.comp("main", 400, 200, fps, Time::ONE_SECOND).unwrap();
    let shape = b.layer(&comp, "box", "shape", None).unwrap();
    for prim in [&comp, &shape] {
        b.set(prim, "motion_blur", Value::Bool(true)).unwrap();
    }
    b.set(&shape, "transform:position", Value::Vec3([200., 100., 0.]))
        .unwrap();
    let contents = format!("{shape}/contents");
    b.prim(&contents, "Folder").unwrap();
    let rect = b.prim(&format!("{contents}/rect"), "Rect").unwrap();
    for (frame, wide) in [(0, 20.), (4, 220.)] {
        let size = Value::Vec2([wide, 40.]);
        b.key(&rect, "size", fps.frame_to_time(frame), size)
            .unwrap();
    }
    let fill = b.prim(&format!("{contents}/fill"), "Fill").unwrap();
    b.set(&fill, "color", Value::Color([1.; 4])).unwrap();
    let scene = AnimEvaluator::new(None)
        .evaluate(&b.into_stage(), &comp, fps.frame_to_time(2))
        .unwrap();
    assert_eq!(scene.layers[0].content_samples.len(), 16);
    let mut renderer = Renderer::new(gpu);
    renderer
        .providers_mut()
        .register(Arc::new(ShapeProvider::new()));
    let mut row = |scene| {
        let frame = renderer
            .render_frame(&scene, &RenderRequest::full())
            .unwrap();
        let image = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        (0..400)
            .map(|x| i32::from(image.pixel(x, 100)[3]))
            .collect::<Vec<_>>()
    };
    let has = row(scene.clone());
    let ae = [
        0, 8, 27, 49, 70, 89, 109, 132, 150, 170, 191, 212, 232, 251, 255,
    ];
    let near = |has: &[i32], ae: &[i32]| has.iter().zip(ae).all(|(a, b)| (a - b).abs() <= 8);
    assert!(near(&has[133..148], &ae), "{:?}", &has[133..148]);
    let ae = [252, 232, 213, 192, 170, 151, 132, 109, 90, 70, 50, 28, 8, 0];
    assert!(near(&has[253..267], &ae), "{:?}", &has[253..267]);
    // As sharp as ever where nothing in it moves.
    let mut still = scene;
    still.layers[0].content_samples = Arc::new([]);
    assert_eq!(row(still)[139..142], [0, 255, 255]);
}

//! Depth of field as compute passes, batched over the frame's layers
//! ([`super::dof::Batch`]), against one to three render passes per layer
//! encoded where the graph puts the layer: the same bits, with 2D layers,
//! adjustment layers and track mattes between the blurred ones.

use std::sync::Arc;

use bae_model::{EffectDef, PrimPath};
use glam::{DAffine2, DMat4, DVec3};

use crate::camera::Camera;
use crate::{
    BlendMode, Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent, RenderComp,
    RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer, RendererConfig, TrackMatte,
    TrackMatteMode,
};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn solid(name: &str, color: [f32; 4], size: [u32; 2]) -> RenderLayer {
    RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color,
            width: size[0],
            height: size[1],
        },
    )
}

/// A 3D solid with its centre at `centre`, turned about y by `degrees`.
fn solid_3d(
    name: &str,
    color: [f32; 4],
    size: [u32; 2],
    centre: DVec3,
    degrees: f64,
) -> RenderLayer {
    let mut l = solid(name, color, size);
    let half = DVec3::new(f64::from(size[0]) / 2.0, f64::from(size[1]) / 2.0, 0.0);
    let m = DMat4::from_translation(centre)
        * crate::camera::xyz_rotation(DVec3::new(0.0, degrees, 0.0))
        * DMat4::from_translation(-half);
    l.matrix_3d = Some(m);
    l.transform = DAffine2::from_cols(
        m.x_axis.truncate().truncate(),
        m.y_axis.truncate().truncate(),
        m.w_axis.truncate().truncate(),
    );
    l
}

/// A pass-through effect (an adjustment layer that splits the composite).
struct Copy(EffectDef);

impl Effect for Copy {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

/// A comp of `layers` (top first) through a camera with depth of field.
fn comp(layers: Vec<RenderLayer>) -> RenderComp {
    let zoom = 200.0;
    let mut comp = RenderComp::new(p("/comps/main"), 240, 140);
    let mut camera = Camera::new(
        DMat4::from_translation(DVec3::new(120.0, 70.0, -zoom)),
        zoom,
    );
    camera.depth_of_field = true;
    camera.focus_distance = zoom;
    camera.aperture = 60.0;
    comp.camera = Some(camera);
    comp.layers = layers;
    comp
}

/// Renders `comp` with the batched compute passes and with render passes per
/// layer; asserts the same bits and returns both pass counts (`None` without
/// a GPU).
fn compare(comp: &RenderComp, what: &str) -> Option<(usize, usize)> {
    let gpu = bae_gpu::testing::shared_context()?;
    let render = |render_passes: bool, request: &RenderRequest| {
        super::dof::RENDER_PASSES.with(|c| c.set(render_passes));
        let mut r = Renderer::with_config(
            gpu.clone(),
            RendererConfig {
                frame_cache_bytes: 0,
                layer_cache: false,
                ..Default::default()
            },
        );
        r.effects_mut().register(Arc::new(Copy(EffectDef {
            match_name: "test.copy".into(),
            name: "Copy".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        })));
        let frame = r.render_frame(comp, request).unwrap();
        let pixels = crate::testing::read_pixels(&gpu, &frame.image).unwrap();
        super::dof::RENDER_PASSES.with(|c| c.set(false));
        let bits: Vec<[u32; 4]> = pixels.iter().map(|p| p.map(f32::to_bits)).collect();
        (bits, frame.stats.passes)
    };
    let mut counts = None;
    // Half floats (the default) and 32-bit floats.
    for format in [
        crate::WorkFormat::Rgba16Float,
        crate::WorkFormat::Rgba32Float,
    ] {
        let request = RenderRequest {
            format,
            ..RenderRequest::default()
        };
        let (batched, batched_passes) = render(false, &request);
        let (per_layer, per_layer_passes) = render(true, &request);
        assert!(batched.iter().any(|p| p[3] != 0), "{what}: nothing drawn");
        assert!(
            batched == per_layer,
            "{what} ({format:?}): compute passes differ from render passes"
        );
        counts.get_or_insert((batched_passes, per_layer_passes));
    }
    counts
}

/// Blurred 3D layers at several depths (some through a reduced copy) give
/// the same bits in compute passes as in render passes.
#[test]
fn batched_depth_of_field_matches_render_passes() {
    let layers: Vec<RenderLayer> = (0..6)
        .map(|i| {
            solid_3d(
                &format!("l{i}"),
                [1.0 - i as f32 * 0.15, 0.2 + i as f32 * 0.1, 0.5, 1.0],
                [50, 40],
                DVec3::new(30.0 + f64::from(i) * 36.0, 70.0, 60.0 + f64::from(i) * 70.0),
                f64::from(i) * 12.0,
            )
        })
        .collect();
    if let Some((batched, per_layer)) = compare(&comp(layers), "six blurred layers") {
        assert!(
            batched < per_layer,
            "{batched} passes, {per_layer} per layer"
        );
    }
}

/// Blurred 3D layers between 2D layers, an adjustment layer and a
/// track-matted layer (which split the 3D layers into groups composited
/// apart): the same bits in compute passes as in render passes.
#[test]
fn batched_depth_of_field_among_other_layers() {
    let mut matte = solid("matte", [1.0, 1.0, 1.0, 1.0], [80, 60]);
    matte.transform = DAffine2::from_translation(glam::DVec2::new(20.0, 10.0));
    matte.visible = false;
    let mut matted = solid_3d(
        "matted",
        [0.2, 0.9, 0.4, 1.0],
        [70, 50],
        DVec3::new(60.0, 40.0, 150.0),
        20.0,
    );
    // Top first: the matte is right above the layer it mattes.
    matted.track_matte = Some(TrackMatte {
        layer: 3,
        mode: TrackMatteMode::Alpha,
    });
    let mut adjust = RenderLayer::new(p("/comps/main/layers/adjust"), LayerContent::None);
    adjust.adjustment = true;
    adjust.effects.push(RenderEffect {
        path: p("/comps/main/layers/adjust/effects/fx"),
        effect: "test.copy".into(),
        enabled: true,
        params: Vec::new(),
    });
    let mut flat = solid("flat", [0.9, 0.8, 0.1, 0.8], [60, 40]);
    flat.transform = DAffine2::from_translation(glam::DVec2::new(150.0, 80.0));
    flat.blend_mode = BlendMode::Multiply;
    let mut ground = solid("ground", [0.3, 0.4, 0.6, 1.0], [240, 140]);
    ground.opacity = 1.0;
    let layers = vec![
        solid_3d(
            "a",
            [1.0, 0.3, 0.2, 1.0],
            [60, 50],
            DVec3::new(50.0, 60.0, 260.0),
            0.0,
        ),
        solid_3d(
            "b",
            [0.3, 0.3, 1.0, 1.0],
            [60, 50],
            DVec3::new(180.0, 70.0, 90.0),
            30.0,
        ),
        adjust,
        matte,
        matted,
        flat,
        solid_3d(
            "c",
            [0.8, 0.2, 0.9, 1.0],
            [80, 60],
            DVec3::new(120.0, 80.0, 420.0),
            -15.0,
        ),
        solid_3d(
            "d",
            [0.2, 0.8, 0.8, 1.0],
            [50, 50],
            DVec3::new(200.0, 40.0, 320.0),
            45.0,
        ),
        ground,
    ];
    compare(&comp(layers), "among 2D, adjustment and matted layers");
}

/// Most difference per channel, and most share of the pixels differing,
/// between the compute and the render passes in
/// [`survey_frame_with_a_point_light_and_a_moving_camera`]. How many pixels
/// differ depends on the GPU's compiler: 0 or 155 of the 8,294,400 on Metal
/// (Apple M6), 15,566 (0.19 %) on the Windows CI's driver, all within the
/// per-channel bound. So the pixels are bounded as a share of the frame.
const SURVEY_FRAME_DIFFERENCE: f32 = 1.0 / 1024.0;
const SURVEY_FRAME_SHARE: f64 = 0.01;

/// The survey's `3d:dof` at 4K as the viewer plays it (frames 30 to 33 at
/// 60 fps in a continuous preview): 50 solids turning about y at depths up to
/// 1200 px either side of the focus, a point light, the camera moving round
/// its point of interest. The compute and the render passes run the same
/// functions, but in some runs (the same build, other times) a lit frame like
/// this one came out up to 0.00049 apart on 155 pixels on Metal, on 15,566 on
/// the Windows CI, and the survey's frame 33 on 4 pixels (one 8-bit step):
/// the compiled arithmetic of a compute and of a fragment shader is not
/// always the same. The bounds catch it growing (the 8-bit differences are
/// printed); every other depth-of-field test is bit for bit.
#[test]
fn survey_frame_with_a_point_light_and_a_moving_camera() {
    use std::io::Write;

    use bae_model::{FrameRate, Time, Value};

    use crate::CompEvaluator;

    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let (w, h) = (3840u32, 2160u32);
    let (cx, cy) = (f64::from(w) / 2.0, f64::from(h) / 2.0);
    let k = 2.0;
    let zoom = 1600.0 * k;
    // The scene at frame `f` (expressions written out as values).
    let scene = |f: i64| {
        let time = FrameRate::FPS_60.frame_to_time(f);
        let t = time.as_seconds();
        let mut b = crate::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", w, h, FrameRate::FPS_60, Time::from_seconds(10.0))
            .unwrap();
        // Top first: the light, the camera, then solid 49 down to 0.
        let light = b.layer(&comp, "light", "light", None).unwrap();
        b.set(&light, "three_d", Value::Bool(true)).unwrap();
        b.set(&light, "light:type", Value::Enum("point".into()))
            .unwrap();
        b.set(
            &light,
            "transform:position",
            Value::Vec3([cx + 80.0, cy - 80.0, -2000.0 / 3.0]),
        )
        .unwrap();
        b.set(
            &light,
            "transform:point_of_interest",
            Value::Vec3([cx, cy, 0.0]),
        )
        .unwrap();
        let cam = b.layer(&comp, "camera", "camera", None).unwrap();
        b.set(&cam, "three_d", Value::Bool(true)).unwrap();
        for (attr, v) in [
            ("camera:zoom", zoom),
            ("camera:focus_distance", zoom),
            ("camera:aperture", 60.0 * k),
            ("camera:blur_level", 100.0),
        ] {
            b.set(&cam, attr, Value::Float(v)).unwrap();
        }
        b.set(&cam, "camera:depth_of_field", Value::Bool(true))
            .unwrap();
        // The survey's `value + [sin(1.5 t)·300, cos(t)·150, 0]`.
        let position = [cx + (t * 1.5).sin() * 300.0, cy + t.cos() * 150.0, -zoom];
        b.set(&cam, "transform:position", Value::Vec3(position))
            .unwrap();
        b.set(
            &cam,
            "transform:point_of_interest",
            Value::Vec3([cx, cy, 0.0]),
        )
        .unwrap();
        let (cols, rows) = (8u32, 7u32);
        for i in (0..50u32).rev() {
            let x = (f64::from(i % cols) + 0.5) * f64::from(w) / f64::from(cols);
            let y = (f64::from(i / cols) + 0.5) * f64::from(h) / f64::from(rows);
            let color = [
                0.2 + f64::from(i % 5) * 0.15,
                0.5,
                0.9 - f64::from(i % 7) * 0.1,
                1.0,
            ];
            let layer = b
                .solid_layer(&comp, &format!("s{i}"), color, [400, 400], [0.0, 0.0])
                .unwrap();
            b.set(&layer, "three_d", Value::Bool(true)).unwrap();
            let z = f64::from(i % 10) * 150.0 * k - 600.0 * k;
            b.set(&layer, "transform:position", Value::Vec3([x, y, z]))
                .unwrap();
            // The survey's `time*40 + i`.
            b.set(
                &layer,
                "transform:rotation_y",
                Value::Float(t * 40.0 + f64::from(i)),
            )
            .unwrap();
        }
        let stage = b.into_stage();
        crate::AnimEvaluator::new(None)
            .evaluate(&stage, &comp, time)
            .unwrap()
    };
    let frames: Vec<RenderComp> = (30..=33).map(scene).collect();
    assert!(frames[3].camera.as_ref().is_some_and(|c| c.depth_of_field));
    let render = |render_passes: bool| {
        super::dof::RENDER_PASSES.with(|c| c.set(render_passes));
        let mut r = Renderer::with_config(
            gpu.clone(),
            RendererConfig {
                frame_cache_bytes: 0,
                layer_cache: false,
                ..Default::default()
            },
        );
        r.set_continuous_preview(true);
        let mut last = None;
        for comp in &frames {
            last = Some(r.render_frame(comp, &RenderRequest::default()).unwrap());
        }
        super::dof::RENDER_PASSES.with(|c| c.set(false));
        let frame = last.unwrap();
        assert!(!frame.incomplete);
        let pixels = crate::testing::read_pixels(&gpu, &frame.image).unwrap();
        let eight = [
            crate::OutputAlpha::Premultiplied,
            crate::OutputAlpha::Straight,
        ]
        .map(|alpha| r.read_rgba8(&frame, alpha).unwrap().data);
        (pixels, eight)
    };
    let (batched, batched_8) = render(false);
    let (per_layer, per_layer_8) = render(true);
    // 8-bit outputs: pixels differing, and by how many steps at most.
    for (what, a, b) in [
        ("premultiplied", &batched_8[0], &per_layer_8[0]),
        ("straight", &batched_8[1], &per_layer_8[1]),
    ] {
        let (mut n, mut most) = (0, 0u8);
        for (pa, pb) in a.chunks(4).zip(b.chunks(4)) {
            if pa != pb {
                n += 1;
                most = most.max(
                    pa.iter()
                        .zip(pb)
                        .map(|(x, y)| x.abs_diff(*y))
                        .max()
                        .unwrap_or(0),
                );
            }
        }
        // Straight to stderr (not captured): CI logs show it for passing runs.
        let _ = writeln!(
            std::io::stderr(),
            "survey frame, 8-bit {what}: {n} of {} pixels ({:.4} %) differ, by up to {most}/255",
            a.len() / 4,
            100.0 * n as f64 / (a.len() / 4) as f64
        );
    }
    assert_eq!(batched.len(), per_layer.len());
    let mut differ = 0;
    let mut most = 0.0f32;
    for (a, b) in batched.iter().zip(&per_layer) {
        if a != b {
            differ += 1;
            for c in 0..4 {
                most = most.max((a[c] - b[c]).abs());
            }
        }
    }
    let _ = writeln!(
        std::io::stderr(),
        "survey frame: {differ} of {} pixels differ, by up to {most}",
        batched.len()
    );
    let share = differ as f64 / batched.len() as f64;
    assert!(
        share <= SURVEY_FRAME_SHARE && most <= SURVEY_FRAME_DIFFERENCE,
        "{differ} pixels ({:.3} %) differ by up to {most} (at most {} %, {SURVEY_FRAME_DIFFERENCE})",
        share * 100.0,
        SURVEY_FRAME_SHARE * 100.0
    );
}

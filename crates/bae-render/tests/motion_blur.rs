//! Motion blur on the GPU (docs/spec/ae/compositing-3d-color.md AE-CMP-064,
//! transform-keyframes-expressions.md AE-ANI-102 … 105): equal-weight averages
//! of the layer at every sample placement against a CPU reference, AE's
//! adaptive sample count for 2D layers, camera motion on 3D layers, and the
//! layer + comp switches through the evaluator.

use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_model::{FrameRate, PrimPath, Time, Value};
use bae_render::camera::Camera;
use bae_render::fixture::SceneBuilder;
use bae_render::{
    AnimEvaluator, CompEvaluator, CompMotionBlur, LayerContent, LayerSample, OutputAlpha,
    RenderComp, RenderLayer, RenderRequest, Renderer,
};
use glam::{DAffine2, DMat4, DVec2, DVec3};

fn gpu() -> Option<Arc<GpuContext>> {
    bae_gpu::testing::shared_context()
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

struct Image {
    w: u32,
    data: Vec<u8>,
}

impl Image {
    fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        self.data[i..i + 4].try_into().unwrap()
    }
}

fn render(r: &mut Renderer, comp: &RenderComp) -> Image {
    let frame = r.render_frame(comp, &RenderRequest::full()).unwrap();
    let img = r.read_rgba8(&frame, OutputAlpha::Premultiplied).unwrap();
    Image {
        w: img.width,
        data: img.data,
    }
}

fn solid(size: [u32; 2]) -> RenderLayer {
    RenderLayer::new(
        p("/comps/main/layers/a"),
        LayerContent::Solid {
            color: [1.0, 1.0, 1.0, 1.0],
            width: size[0],
            height: size[1],
        },
    )
}

fn comp_with_samples(n: usize) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 100, 40);
    comp.motion_blur = Some(Arc::new(CompMotionBlur {
        lights: Vec::new(),
        times: (0..n as i64).map(Time::from_flicks).collect(),
        cameras: vec![None; n],
        adaptive_limit: 128,
    }));
    comp
}

/// Length of `[a0, a1) ∩ [b0, b1)`.
fn overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> f64 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

/// Expected alpha (0–255) of pixel column `x` for a 20 px wide layer whose left
/// edge sits at each of `edges`.
fn expected(x: u32, edges: &[f64]) -> f64 {
    let x = f64::from(x);
    edges
        .iter()
        .map(|e| overlap(x, x + 1.0, *e, e + 20.0))
        .sum::<f64>()
        / edges.len() as f64
        * 255.0
}

#[test]
fn horizontal_motion_averages_every_placement() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = comp_with_samples(16);
    let mut layer = solid([20, 20]);
    // 16 samples 2 px apart (shutter positions k/16 of 32 px).
    let at = |x: f64| DAffine2::from_translation(DVec2::new(x, 10.0));
    layer.transform = at(26.0);
    layer.motion_samples = (0..16)
        .map(|k| LayerSample {
            transform: at(10.0 + 32.0 * f64::from(k) / 16.0),
            matrix_3d: None,
        })
        .collect();
    comp.layers.push(layer);
    let img = render(&mut r, &comp);
    // 32 px of travel: AE samples a 2D layer every 1.9 px or closer, so 17
    // placements at shutter positions j/17 instead of 16.
    let edges: Vec<f64> = (0..17).map(|j| 10.0 + 32.0 * f64::from(j) / 17.0).collect();
    let mut worst = 0.0f64;
    for x in 0..100 {
        let a = f64::from(img.px(x, 20)[3]);
        worst = worst.max((a - expected(x, &edges)).abs());
        // Rows outside the layer stay empty.
        assert_eq!(img.px(x, 5)[3], 0);
    }
    assert!(worst <= 1.5, "max alpha error {worst}");
    // Smeared over the travel: partial coverage on both sides.
    assert!(img.px(15, 20)[3] > 0 && img.px(15, 20)[3] < 128);
    // The smear (32 px) is longer than the layer (20 px): no pixel is ever
    // covered for the whole shutter.
    assert!(img.px(40, 20)[3] < 200);
}

#[test]
fn moving_precomp_matches_the_same_premultiplied_solid_at_its_edges() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = comp_with_samples(8);
    let mut layer = solid([10, 10]);
    let at = |x| DAffine2::from_scale_angle_translation(DVec2::splat(2.), 0., DVec2::new(x, 9.75));
    layer.transform = at(20.25);
    layer.opacity = 0.65;
    layer.motion_samples = (0..8)
        .map(|i| LayerSample {
            transform: at(16.25 + f64::from(i)),
            matrix_3d: None,
        })
        .collect();
    comp.layers.push(layer);
    let reference = render(&mut r, &comp);
    let mut nested = RenderComp::new(p("/comps/nested"), 10, 10);
    nested.layers.push(solid([10, 10]));
    comp.layers[0].content = LayerContent::Comp(Arc::new(nested));
    let image = render(&mut r, &comp);
    assert!(image.px(28, 20)[3] > 150);
    for (a, b) in image.data.iter().zip(reference.data) {
        assert!(a.abs_diff(b) <= 1);
    }
}

#[test]
fn layers_that_do_not_move_stay_sharp() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = comp_with_samples(8);
    let mut layer = solid([20, 20]);
    layer.transform = DAffine2::from_translation(DVec2::new(10.3, 10.0));
    let plain = {
        let mut c = comp.clone();
        c.layers.push(layer.clone());
        render(&mut r, &c)
    };
    layer.motion_samples = vec![
        LayerSample {
            transform: layer.transform,
            matrix_3d: None
        };
        8
    ]
    .into();
    comp.layers.push(layer);
    assert_eq!(render(&mut r, &comp).data, plain.data);
}

#[test]
fn camera_motion_blurs_3d_layers_with_fixed_samples() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let n = 16;
    let mut comp = comp_with_samples(n);
    let zoom = Camera::default_for(100, 40, 1.0).zoom;
    let cam = |dx: f64| {
        Camera::new(
            DMat4::from_translation(DVec3::new(50.0 + dx, 20.0, -zoom)),
            zoom,
        )
    };
    // The camera pans 32 px to the left over the shutter; a static 3D layer at
    // z = 0 slides 32 px to the right in the frame.
    let mb = CompMotionBlur {
        lights: Vec::new(),
        times: (0..n as i64).map(Time::from_flicks).collect(),
        cameras: (0..n)
            .map(|k| Some(cam(-32.0 * (k as f64 + 0.5) / n as f64)))
            .collect(),
        adaptive_limit: 128,
    };
    comp.motion_blur = Some(Arc::new(mb));
    comp.camera = Some(cam(-16.0));
    let mut layer = solid([20, 20]);
    let m = DMat4::from_translation(DVec3::new(10.0, 10.0, 0.0));
    layer.matrix_3d = Some(m);
    layer.transform = DAffine2::from_translation(DVec2::new(10.0, 10.0));
    layer.motion_samples = vec![
        LayerSample {
            transform: layer.transform,
            matrix_3d: Some(m),
        };
        n
    ]
    .into();
    comp.layers.push(layer);
    let img = render(&mut r, &comp);
    // 3D layers keep Samples Per Frame (AE-ANI-104): 16 placements 2 px apart.
    let edges: Vec<f64> = (0..n)
        .map(|k| 10.0 + 32.0 * (k as f64 + 0.5) / n as f64)
        .collect();
    let mut worst = 0.0f64;
    for x in 0..100 {
        let a = f64::from(img.px(x, 20)[3]);
        worst = worst.max((a - expected(x, &edges)).abs());
    }
    assert!(worst <= 1.5, "max alpha error {worst}");
}

/// A 20×20 white solid moving 60 px to the right over frames 0 → 2.
fn moving_scene(comp_switch: bool, layer_switch: bool) -> (bae_model::Stage, PrimPath) {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("main", 120, 40, FrameRate::FPS_30, Time::ONE_SECOND)
        .unwrap();
    b.set(&comp, "motion_blur", Value::Bool(comp_switch))
        .unwrap();
    let layer = b
        .solid_layer(&comp, "a", [1.0, 1.0, 1.0, 1.0], [20, 20], [10.0, 10.0])
        .unwrap();
    b.set(&layer, "motion_blur", Value::Bool(layer_switch))
        .unwrap();
    let frame = FrameRate::FPS_30.frame_duration();
    b.key(
        &layer,
        "transform:position",
        Time::ZERO,
        Value::Vec3([20.0, 20.0, 0.0]),
    )
    .unwrap();
    b.key(
        &layer,
        "transform:position",
        Time::from_flicks(2 * frame.flicks()),
        Value::Vec3([80.0, 20.0, 0.0]),
    )
    .unwrap();
    (b.into_stage(), comp)
}

#[test]
fn both_switches_gate_motion_blur() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let frame1 = FrameRate::FPS_30.frame_duration();
    let partial = |img: &Image| {
        (0..120)
            .filter(|&x| (1..255).contains(&img.px(x, 20)[3]))
            .count()
    };
    for (comp_on, layer_on, blurred) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let (stage, comp) = moving_scene(comp_on, layer_on);
        let mut eval = AnimEvaluator::new(None);
        let rc = eval.evaluate(&stage, &comp, frame1).unwrap();
        assert_eq!(rc.motion_blur.is_some(), blurred);
        let img = render(&mut r, &rc);
        // 30 px per frame, 180° shutter: a 15 px smear at both edges.
        let n = partial(&img);
        if blurred {
            assert!(
                (26..=34).contains(&n),
                "comp {comp_on} layer {layer_on}: {n}"
            );
            // Phase −90°: 16 samples from 7.5 px before the frame-time position
            // (left edge 40) on, 15/16 px apart (AE's t_open + dur·k/N).
            assert_eq!(img.px(50, 20)[3], 255);
            let edges: Vec<f64> = (0..16).map(|k| 32.5 + 15.0 * f64::from(k) / 16.0).collect();
            for x in [40, 59] {
                let a = f64::from(img.px(x, 20)[3]);
                let want = expected(x, &edges);
                assert!((a - want).abs() <= 1.5, "x = {x}: {a} vs {want}");
            }
        } else {
            assert_eq!(n, 0, "comp {comp_on} layer {layer_on}: sharp");
        }
    }
}

#[test]
fn nested_samples_use_the_layers_essential_properties() {
    // The inner solid's position is published; the pre-comp layer keys it
    // 60 px to the right over frames 0 → 2.
    let rate = FrameRate::FPS_30;
    let mut b = SceneBuilder::new();
    let main = b.comp("main", 120, 40, rate, Time::ONE_SECOND).unwrap();
    let inner = b.comp("inner", 120, 40, rate, Time::ONE_SECOND).unwrap();
    for c in [&main, &inner] {
        b.set(c, "motion_blur", Value::Bool(true)).unwrap();
    }
    let solid = b
        .solid_layer(&inner, "a", [1.0, 1.0, 1.0, 1.0], [20, 20], [10.0, 10.0])
        .unwrap();
    b.prim("/comps/inner/essential", "Folder").unwrap();
    let prop = b
        .prim("/comps/inner/essential/Property_1", "EssentialProperty")
        .unwrap();
    b.set(&prop, "target", Value::PrimRef(solid.clone()))
        .unwrap();
    b.set(
        &prop,
        "target_attr",
        Value::String("transform:position".into()),
    )
    .unwrap();
    let pre = b.layer(&main, "pre", "pre_comp", Some(&inner)).unwrap();
    let frame = rate.frame_duration();
    for (l, on) in [(&solid, true), (&pre, true)] {
        b.set(l, "motion_blur", Value::Bool(on)).unwrap();
    }
    b.key(
        &pre,
        "essential:Property_1",
        Time::ZERO,
        Value::Vec3([20.0, 20.0, 0.0]),
    )
    .unwrap();
    b.key(
        &pre,
        "essential:Property_1",
        Time::from_flicks(2 * frame.flicks()),
        Value::Vec3([80.0, 20.0, 0.0]),
    )
    .unwrap();
    let stage = b.into_stage();
    let rc = AnimEvaluator::new(None)
        .evaluate(&stage, &main, frame)
        .unwrap();
    let LayerContent::Comp(nested) = &rc.layers.iter().find(|l| l.path == pre).unwrap().content
    else {
        panic!("pre-comp content")
    };
    let xs: Vec<f64> = nested.layers[0]
        .motion_samples
        .iter()
        .map(|s| s.transform.translation.x)
        .collect();
    // 30 px per frame, 180° shutter: 16 left edges over 15 px from 7.5 px
    // before the frame-time edge (40).
    assert_eq!(xs.len(), 16, "{xs:?}");
    let (lo, hi) = xs
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(
        (lo - 32.5).abs() < 0.01 && (hi - (32.5 + 15.0 * 15.0 / 16.0)).abs() < 0.01,
        "{xs:?}"
    );
}

#[test]
fn tiny_projected_image_integrates_odd_edges_at_each_shutter_position() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = comp_with_samples(2);
    let mut inner = RenderComp::new(p("/comps/inner"), 1025, 513);
    let mut fill = solid([1025, 513]);
    fill.path = p("/comps/inner/layers/fill");
    inner.layers.push(fill);
    let mut layer = RenderLayer::new(
        p("/comps/main/layers/inner"),
        LayerContent::Comp(Arc::new(inner)),
    );
    let at = |x| {
        DAffine2::from_translation(DVec2::new(x, 10.0))
            * DAffine2::from_scale(DVec2::splat(1.0 / 1024.0))
    };
    layer.transform = at(10.5);
    layer.motion_samples = [10.0, 11.0]
        .into_iter()
        .map(|x| LayerSample {
            transform: at(x),
            matrix_3d: None,
        })
        .collect();
    comp.layers.push(layer);
    let img = render(&mut r, &comp);
    for x in 10..=11 {
        let alpha = img.px(x, 10)[3];
        assert!(alpha.abs_diff(64) <= 1, "x {x}: {alpha}");
    }
    assert_eq!(img.px(12, 10)[3], 0);
}

/// Frame `n` at 30 fps.
fn at(n: i64) -> Time {
    Time::from_flicks(n * FrameRate::FPS_30.frame_duration().flicks())
}

/// A comp of 120 × 80 with two 3D solids, and both motion blur switches `blur`.
fn solids_3d(b: &mut SceneBuilder, name: &str, blur: bool) -> PrimPath {
    let comp = b
        .comp(name, 120, 80, FrameRate::FPS_30, Time::ONE_SECOND)
        .unwrap();
    b.set(&comp, "motion_blur", Value::Bool(blur)).unwrap();
    for (name, color, place) in [
        ("a", [1.0, 0.3, 0.2, 1.0], [35.0, 40.0, 0.0]),
        ("b", [0.2, 0.4, 1.0, 1.0], [85.0, 45.0, 30.0]),
    ] {
        let l = b
            .solid_layer(&comp, name, color, [36, 30], [18.0, 15.0])
            .unwrap();
        for attr in ["three_d", "motion_blur"] {
            b.set(&l, attr, Value::Bool(true)).unwrap();
        }
        b.set(&l, "transform:position", Value::Vec3(place)).unwrap();
    }
    comp
}

/// A camera or light that is on from frame `on` to `off`.
fn between(
    b: &mut SceneBuilder,
    comp: &PrimPath,
    (name, kind): (&str, &str),
    (on, off): (i64, i64),
    place: [f64; 3],
) -> PrimPath {
    let l = b.layer(comp, name, kind, None).unwrap();
    let look = Value::Vec3([60.0, 40.0, 0.0]);
    for (attr, value) in [
        ("in_point", Value::Time(at(on))),
        ("out_point", Value::Time(at(off))),
        ("transform:position", Value::Vec3(place)),
        ("transform:point_of_interest", look),
    ] {
        b.set(&l, attr, value).unwrap();
    }
    if kind == "camera" {
        b.set(&l, "camera:zoom", Value::Float(160.0)).unwrap();
    }
    l
}

const LEFT: [f64; 3] = [10.0, 70.0, -140.0];
const RIGHT: [f64; 3] = [110.0, 10.0, -140.0];

/// Nothing moves: a frame with motion blur is the frame without, also where the
/// shutter opens before a camera starts, in the comp or in a pre-comp that starts
/// there. (It showed two pictures at once.)
#[test]
fn one_camera_makes_the_whole_frame() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut pictures = |make: &dyn Fn(&mut SceneBuilder, bool) -> PrimPath, frame: i64| {
        [true, false].map(|blur| {
            let mut b = SceneBuilder::new();
            let comp = make(&mut b, blur);
            let stage = b.into_stage();
            let rc = AnimEvaluator::new(None).evaluate(&stage, &comp, at(frame));
            render(&mut r, &rc.unwrap()).data
        })
    };
    let cut = |b: &mut SceneBuilder, blur: bool| {
        let comp = solids_3d(b, "main", blur);
        between(b, &comp, ("one", "camera"), (0, 5), RIGHT);
        between(b, &comp, ("two", "camera"), (5, 9), LEFT);
        comp
    };
    let nested = |b: &mut SceneBuilder, blur: bool| {
        let inner = cut(b, blur);
        let comp = b
            .comp("outer", 120, 80, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        b.set(&comp, "motion_blur", Value::Bool(blur)).unwrap();
        let pre = b.layer(&comp, "pre", "pre_comp", Some(&inner)).unwrap();
        for attr in ["start_time", "in_point"] {
            b.set(&pre, attr, Value::Time(at(3))).unwrap();
        }
        comp
    };
    // The first frame, both sides of the cut, and where there is none any more.
    let cases = [0, 4, 5, 9].map(|f| ("cut", &cut as &dyn Fn(&mut _, _) -> _, f));
    let nested = [3, 7, 8].map(|f| ("pre-comp", &nested as &dyn Fn(&mut _, _) -> _, f));
    for (name, make, frame) in cases.into_iter().chain(nested) {
        let [blurred, sharp] = pictures(make, frame);
        assert!(sharp.iter().any(|v| *v > 0), "{name}, frame {frame}");
        let off = blurred
            .iter()
            .zip(&sharp)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(off <= Some(2), "{name}, frame {frame}: {off:?}");
    }
}

/// A camera, or light, that starts within the shutter is on for all of it, and
/// is where its keyframes have it at each sample.
#[test]
fn what_starts_within_the_shutter_moves_all_through_it() {
    let mut b = SceneBuilder::new();
    let comp = solids_3d(&mut b, "main", true);
    between(&mut b, &comp, ("one", "camera"), (0, 5), LEFT);
    let camera = between(&mut b, &comp, ("two", "camera"), (5, 9), RIGHT);
    between(&mut b, &comp, ("lamp", "light"), (0, 5), LEFT);
    let light = between(&mut b, &comp, ("lamp_2", "light"), (5, 9), RIGHT);
    for l in [&camera, &light] {
        for (frame, x) in [(0, 0.0), (10, 100.0)] {
            let place = Value::Vec3([x, 10.0, -140.0]);
            b.key(l, "transform:position", at(frame), place).unwrap();
        }
    }
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let mut places = |frame: i64| {
        let blur = eval.evaluate(&stage, &comp, at(frame)).unwrap();
        let blur = blur.motion_blur.clone().unwrap();
        let cameras = blur.cameras.iter();
        let cameras: Vec<f64> = cameras.map(|c| c.unwrap().world.w_axis.x).collect();
        let lights = blur.lights.iter().map(|l| {
            assert_eq!(l.len(), 1);
            l[0].position().x
        });
        (cameras, lights.collect::<Vec<f64>>())
    };
    let (cameras, lights) = places(5);
    // 10 px a frame, half of it from a quarter before the frame on.
    for places in [&cameras, &lights] {
        assert!((places[0] - 47.5).abs() < 0.01, "{places:?}");
        assert!(places.windows(2).all(|p| p[0] < p[1]), "{places:?}");
        assert!(*places.last().unwrap() < 52.5, "{places:?}");
    }
    // The frame before is all the other one's.
    let (cameras, lights) = places(4);
    assert!(cameras.iter().chain(&lights).all(|x| *x == LEFT[0]));
}

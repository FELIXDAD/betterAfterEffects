//! Lit 3D layers on the GPU (docs/spec/ae/compositing-3d-color.md AE-CMP-429 …
//! 436) against the CPU reference `bae_render::light::shade`, plus the cases
//! that stay unlit and the evaluator path from light layers.

use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_model::{PrimPath, Time, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::light::{Falloff, Light, LightKind, Material, shade};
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
    let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    Image {
        w: img.width,
        data: img.data,
    }
}

const COLOR: [f32; 3] = [0.8, 0.6, 0.4];

/// A 3D solid covering the 200×200 comp at z = 0 (or turned about y).
fn plane(rot_y: f64) -> RenderLayer {
    let mut l = RenderLayer::new(
        p("/comps/main/layers/plane"),
        LayerContent::Solid {
            color: [COLOR[0], COLOR[1], COLOR[2], 1.0],
            width: 200,
            height: 200,
        },
    );
    let m = DMat4::from_translation(DVec3::new(100.0, 100.0, 0.0))
        * DMat4::from_rotation_y(rot_y.to_radians())
        * DMat4::from_translation(DVec3::new(-100.0, -100.0, 0.0));
    l.matrix_3d = Some(m);
    l.transform = DAffine2::from_cols(
        m.x_axis.truncate().truncate(),
        m.y_axis.truncate().truncate(),
        m.w_axis.truncate().truncate(),
    );
    l
}

fn light(kind: LightKind, at: DVec3, aim: DVec3) -> Light {
    Light {
        kind,
        world: DMat4::from_translation(at) * bae_render::camera::look_at(aim - at),
        point_of_interest: aim,
        color: [1.0; 3],
        intensity: 100.0,
        cone_angle: 70.0,
        cone_feather: 40.0,
        falloff: Falloff::None,
        radius: 500.0,
        falloff_distance: 500.0,
        casts_shadows: false,
        shadow_darkness: 100.0,
        shadow_diffusion: 0.0,
        scope_below: None,
        environment: None,
    }
}

fn lights() -> Vec<Light> {
    let centre = DVec3::new(100.0, 100.0, 0.0);
    let mut spot = light(
        LightKind::Spot,
        DVec3::new(40.0, 60.0, -120.0),
        DVec3::new(70.0, 90.0, 0.0),
    );
    spot.color = [1.0, 0.8, 0.6];
    spot.falloff = Falloff::Smooth;
    spot.radius = 80.0;
    spot.falloff_distance = 120.0;
    let mut point = light(LightKind::Point, DVec3::new(160.0, 150.0, -60.0), centre);
    point.intensity = 70.0;
    point.falloff = Falloff::InverseSquareClamped;
    point.radius = 60.0;
    let mut parallel = light(
        LightKind::Parallel,
        DVec3::new(0.0, 0.0, -100.0),
        DVec3::new(30.0, 10.0, 0.0),
    );
    parallel.intensity = 40.0;
    let mut ambient = light(LightKind::Ambient, DVec3::ZERO, centre);
    ambient.intensity = 15.0;
    vec![spot, point, parallel, ambient]
}

/// Largest channel difference between the GPU render and `shade` over the
/// interior of the plane (straight colour, 8 bit).
fn worst(img: &Image, comp: &RenderComp, layer: &RenderLayer, lights: &[Light]) -> u8 {
    let m = layer.matrix_3d.unwrap();
    let normal = m.x_axis.truncate().cross(m.y_axis.truncate());
    let eye = comp.view_camera().eye();
    let size = DVec2::splat(200.0);
    let cam = comp.view_camera();
    let h = bae_render::three_d::Homography(cam.plane_homography(&m, size));
    let inv = h.inverse().unwrap();
    let mut worst = 0;
    for y in (4..196).step_by(3) {
        for x in (4..196).step_by(3) {
            let Some(u) = inv.map(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5)) else {
                continue;
            };
            if u.x < 2.0 || u.y < 2.0 || u.x > 198.0 || u.y > 198.0 {
                continue;
            }
            let point = m.transform_point3(u.extend(0.0));
            let c = shade(COLOR, point, normal, eye, &layer.material, lights);
            let want = c.map(|v| (v.min(1.0) * 255.0).round() as i32);
            let got = img.px(x, y);
            for i in 0..3 {
                worst = worst.max((i32::from(got[i]) - want[i]).unsigned_abs() as u8);
            }
        }
    }
    worst
}

#[test]
fn lights_match_the_reference_model() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    for (rot, material) in [
        (0.0, Material::default()),
        (
            35.0,
            Material {
                specular_intensity: 80.0,
                specular_shininess: 40.0,
                metal: 30.0,
                ..Material::default()
            },
        ),
        // Seen from behind: lit on the side facing the camera.
        (180.0, Material::default()),
    ] {
        let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
        comp.lights = lights();
        let mut layer = plane(rot);
        layer.material = material;
        comp.layers.push(layer.clone());
        let img = render(&mut r, &comp);
        let w = worst(&img, &comp, &layer, &comp.lights);
        assert!(w <= 2, "rotation {rot}: max difference {w}");
    }
}

#[test]
fn unlit_cases() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    comp.layers.push(plane(20.0));
    let unlit = render(&mut r, &comp);
    assert_eq!(unlit.px(100, 100), [204, 153, 102, 255]);
    // Accepts Lights off.
    comp.lights = lights();
    comp.layers[0].material.accepts_lights = false;
    assert_eq!(render(&mut r, &comp).data, unlit.data);
    // 2D layers are never lit.
    comp.layers[0].material.accepts_lights = true;
    comp.layers[0].matrix_3d = None;
    comp.layers[0].transform = DAffine2::IDENTITY;
    let flat = render(&mut r, &comp);
    assert_eq!(flat.px(100, 100), [204, 153, 102, 255]);
    // A light whose Adjustment Layer switch is on lights only the layers below
    // it: a layer above it that no light reaches stays unlit (AE 26.2.1).
    comp.layers[0] = plane(0.0);
    let mut only = light(
        LightKind::Point,
        DVec3::new(100.0, 100.0, -100.0),
        DVec3::new(100.0, 100.0, 0.0),
    );
    only.scope_below = Some(1);
    comp.lights = vec![only];
    assert_eq!(render(&mut r, &comp).px(100, 100), [204, 153, 102, 255]);
    comp.lights[0].scope_below = None;
    let lit = render(&mut r, &comp).px(100, 100);
    // Diffuse 50 % + specular 50 % of a light straight ahead.
    assert!(lit[0] > 200 && lit[3] == 255, "{lit:?}");
}

#[test]
fn bright_light_clips_in_8_bpc() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    let mut l = light(
        LightKind::Point,
        DVec3::new(100.0, 100.0, -100.0),
        DVec3::new(100.0, 100.0, 0.0),
    );
    l.intensity = 400.0;
    comp.lights = vec![l];
    comp.layers.push(plane(0.0));
    assert_eq!(render(&mut r, &comp).px(100, 100), [255, 255, 255, 255]);
}

#[test]
fn lit_layers_can_be_motion_blurred() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    comp.lights = lights();
    let mut layer = plane(0.0);
    layer.content = LayerContent::Solid {
        color: [COLOR[0], COLOR[1], COLOR[2], 1.0],
        width: 60,
        height: 60,
    };
    let at = |x: f64| DMat4::from_translation(DVec3::new(x, 70.0, 0.0));
    layer.matrix_3d = Some(at(70.0));
    layer.motion_samples = (0..8)
        .map(|k| LayerSample {
            transform: DAffine2::IDENTITY,
            matrix_3d: Some(at(60.0 + 20.0 * f64::from(k) / 8.0)),
        })
        .collect();
    comp.motion_blur = Some(Arc::new(CompMotionBlur {
        lights: Vec::new(),
        times: (0..8).map(Time::from_flicks).collect(),
        cameras: vec![None; 8],
        adaptive_limit: 128,
    }));
    comp.layers.push(layer);
    let img = render(&mut r, &comp);
    // Blurred edge, lit interior (not the flat layer colour).
    let edge = img.px(65, 100)[3];
    assert!(edge > 0 && edge < 255, "{edge}");
    assert_ne!(img.px(100, 100), [204, 153, 102, 255]);
    assert_eq!(img.px(100, 100)[3], 255);
    // A light that moves during the shutter lights every sample where it is
    // then, not where it is at the frame time.
    let frame_lit = img.px(100, 100);
    let mut moving = comp.clone();
    let mb = moving.motion_blur.as_ref().unwrap();
    let sampled: Vec<Arc<[_]>> = (0..8)
        .map(|k| {
            let mut ls = comp.lights.clone();
            for l in &mut ls {
                let shift = DVec3::new(-40.0 * f64::from(k), 0.0, 0.0);
                l.world = DMat4::from_translation(shift) * l.world;
                l.point_of_interest += shift;
            }
            ls.into()
        })
        .collect();
    moving.motion_blur = Some(Arc::new(CompMotionBlur {
        lights: sampled,
        ..(**mb).clone()
    }));
    let sample_lit = render(&mut r, &moving).px(100, 100);
    assert_ne!(sample_lit, frame_lit, "lights sampled per motion sample");
}

#[test]
fn evaluator_passes_lights_and_materials() {
    let Some(gpu) = gpu() else { return };
    let mut b = SceneBuilder::new();
    let comp = b
        .comp(
            "main",
            200,
            200,
            bae_model::FrameRate::FPS_30,
            Time::ONE_SECOND,
        )
        .unwrap();
    let light = b.layer(&comp, "light", "light", None).unwrap();
    b.set(&light, "light:type", Value::Enum("point".into()))
        .unwrap();
    b.set(
        &light,
        "transform:position",
        Value::Vec3([100.0, 100.0, -100.0]),
    )
    .unwrap();
    let layer = b
        .solid_layer(&comp, "a", [1.0, 1.0, 1.0, 1.0], [200, 200], [0.0, 0.0])
        .unwrap();
    b.set(&layer, "three_d", Value::Bool(true)).unwrap();
    for (attr, v) in [
        ("material:ambient", 0.0),
        ("material:diffuse", 100.0),
        ("material:specular_intensity", 0.0),
    ] {
        b.set(&layer, attr, Value::Float(v)).unwrap();
    }
    b.expression(&layer, "material:metal", "25").unwrap();
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let rc = eval.evaluate(&stage, &comp, Time::ZERO).unwrap();
    assert_eq!(rc.lights.len(), 1);
    let a = rc.layers.iter().find(|l| l.path == layer).unwrap();
    assert_eq!(a.material.diffuse, 100.0);
    // The renderer takes the evaluated options: expressions apply.
    assert_eq!(a.material.metal, 25.0);
    let mut r = Renderer::new(gpu);
    let img = render(&mut r, &rc);
    // AE `pt_near`: straight ahead 255, the corner 148 (Lambert).
    assert_eq!(img.px(100, 100)[0], 255);
    assert!(
        (i32::from(img.px(0, 0)[0]) - 148).abs() <= 1,
        "{:?}",
        img.px(0, 0)
    );
}

/// A wide receiver at z = 0 and a solid caster in front of it, lit by a
/// shadow-casting point light from the upper left.
fn shadow_scene(diffusion: f32, darkness: f32, transmission: f32) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    let mut lamp = light(
        LightKind::Point,
        DVec3::new(30.0, 30.0, -150.0),
        DVec3::new(100.0, 100.0, 0.0),
    );
    lamp.casts_shadows = true;
    lamp.shadow_diffusion = diffusion;
    lamp.shadow_darkness = darkness;
    comp.lights = vec![lamp];
    let mut caster = RenderLayer::new(
        p("/comps/main/layers/caster"),
        LayerContent::Solid {
            color: [1.0, 0.3, 0.2, 1.0],
            width: 60,
            height: 60,
        },
    );
    caster.matrix_3d = Some(DMat4::from_translation(DVec3::new(70.0, 70.0, -60.0)));
    caster.material.casts_shadows = bae_render::light::ShadowMode::On;
    caster.material.light_transmission = transmission;
    let mut receiver = plane(0.0);
    receiver.material = Material {
        ambient: 0.0,
        diffuse: 100.0,
        specular_intensity: 0.0,
        ..Material::default()
    };
    comp.layers = vec![caster, receiver];
    comp
}

/// Largest difference between the GPU and `shade_with_shadows` on receiver
/// pixels the caster does not cover on screen.
fn shadow_worst(img: &Image, comp: &RenderComp) -> u8 {
    use bae_render::light::{CasterPixels, ShadowCaster, shade_with_shadows};
    let caster = &comp.layers[0];
    let receiver = &comp.layers[1];
    let LayerContent::Solid { color, .. } = caster.content else {
        unreachable!()
    };
    let casters = [ShadowCaster {
        matrix: caster.matrix_3d.unwrap(),
        rect: bae_render::Rect::from_size(60.0, 60.0),
        opacity: 1.0,
        transmission: caster.material.light_transmission,
        pixels: CasterPixels::Solid(color),
        shadow_color: caster.material.shadow_color,
        footprints: Arc::new([]),
    }];
    let cam = comp.view_camera();
    let size = DVec2::splat(200.0);
    let m = receiver.matrix_3d.unwrap();
    let normal = m.x_axis.truncate().cross(m.y_axis.truncate());
    let mut worst = 0;
    for y in (2..198).step_by(2) {
        for x in (2..198).step_by(2) {
            let px = DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            // Skip where the caster itself is seen (and its edges).
            let near = cam.unproject(px, cam.zoom - 60.0, size);
            if (near.x - 100.0).abs() < 33.0 && (near.y - 100.0).abs() < 33.0 {
                continue;
            }
            let point = cam.unproject(px, cam.zoom, size);
            let c = shade_with_shadows(
                COLOR,
                point,
                normal,
                cam.eye(),
                &receiver.material,
                &comp.lights,
                &casters,
                cam.world_per_pixel(),
            );
            let got = img.px(x, y);
            for i in 0..3 {
                let want = (c[i].min(1.0) * 255.0).round() as i32;
                worst = worst.max((i32::from(got[i]) - want).unsigned_abs() as u8);
            }
        }
    }
    worst
}

#[test]
fn shadows_match_the_reference_model() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    for (diffusion, darkness, transmission) in
        [(0.0, 100.0, 0.0), (12.0, 70.0, 0.0), (30.0, 100.0, 60.0)]
    {
        let comp = shadow_scene(diffusion, darkness, transmission);
        let img = render(&mut r, &comp);
        let w = shadow_worst(&img, &comp);
        assert!(
            w <= 3,
            "diffusion {diffusion}, darkness {darkness}, transmission {transmission}: {w}"
        );
    }
    // Deep in the hard shadow: no light at all.
    let img = render(&mut r, &shadow_scene(0.0, 100.0, 0.0));
    assert_eq!(img.px(185, 185), [0, 0, 0, 255]);
    // Advanced 3D Shadow Color: the shadow lets that colour through.
    let mut red = shadow_scene(0.0, 100.0, 0.0);
    red.layers[0].material.shadow_color = [1.0, 0.0, 0.0];
    let img = render(&mut r, &red);
    assert!(shadow_worst(&img, &red) <= 3, "shadow colour vs reference");
    let px = img.px(185, 185);
    assert!(
        px[0] > 100 && px[1] == 0 && px[2] == 0,
        "a red shadow: {px:?}"
    );
}

#[test]
fn shadow_switches() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let shadowed = render(&mut r, &shadow_scene(0.0, 100.0, 0.0)).px(185, 185);
    assert_eq!(shadowed, [0, 0, 0, 255]);
    // Light does not cast, caster does not cast, receiver does not accept.
    let mut c = shadow_scene(0.0, 100.0, 0.0);
    c.lights[0].casts_shadows = false;
    let lit = render(&mut r, &c).px(185, 185);
    assert!(lit[0] > 100, "{lit:?}");
    let mut c = shadow_scene(0.0, 100.0, 0.0);
    c.layers[0].material.casts_shadows = bae_render::light::ShadowMode::Off;
    assert_eq!(render(&mut r, &c).px(185, 185), lit);
    let mut c = shadow_scene(0.0, 100.0, 0.0);
    c.layers[1].material.accepts_shadows = bae_render::light::ShadowMode::Off;
    assert_eq!(render(&mut r, &c).px(185, 185), lit);
    // A 2D layer between them splits the 3D group: no shadow across groups.
    let mut c = shadow_scene(0.0, 100.0, 0.0);
    let mut flat = RenderLayer::new(
        p("/comps/main/layers/flat"),
        LayerContent::Solid {
            color: [0.0, 1.0, 0.0, 1.0],
            width: 4,
            height: 4,
        },
    );
    flat.transform = DAffine2::IDENTITY;
    c.layers.insert(1, flat);
    assert_eq!(render(&mut r, &c).px(185, 185), lit);
}

/// Casts Shadows: Only casts without being drawn; Accepts Shadows: Only shows
/// just the shadows falling on the layer (AE-CMP-440).
#[test]
fn shadow_only_modes() {
    use bae_render::light::ShadowMode;
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let normal = render(&mut r, &shadow_scene(0.0, 100.0, 0.0));
    // Where the caster is drawn, and a lit corner of the receiver.
    let on_caster = normal.px(100, 100);
    assert!(on_caster[0] > on_caster[1], "caster colour: {on_caster:?}");
    let corner = normal.px(10, 190);
    assert_eq!(corner[3], 255);
    let mut c = shadow_scene(0.0, 100.0, 0.0);
    c.layers[0].material.casts_shadows = ShadowMode::Only;
    let only_casts = render(&mut r, &c);
    assert_ne!(
        only_casts.px(100, 100),
        on_caster,
        "the caster is not drawn"
    );
    assert_eq!(only_casts.px(185, 185), [0, 0, 0, 255], "it still casts");
    let mut c = shadow_scene(0.0, 100.0, 0.0);
    c.layers[1].material.accepts_shadows = ShadowMode::Only;
    let only_shadows = render(&mut r, &c);
    let shadow = only_shadows.px(185, 185);
    assert!(shadow[3] > 240 && shadow[0] < 8, "the shadow: {shadow:?}");
    assert!(only_shadows.px(10, 190)[3] < 8, "no receiver where lit");
}

/// An environment light's Source and Background options reach the renderer;
/// a hidden source layer still counts (the frame depends on its pixels).
#[test]
fn evaluator_passes_environment_light_sources() {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp(
            "main",
            200,
            200,
            bae_model::FrameRate::FPS_30,
            Time::ONE_SECOND,
        )
        .unwrap();
    let light = b.layer(&comp, "light", "light", None).unwrap();
    b.set(&light, "light:type", Value::Enum("environment".into()))
        .unwrap();
    let hdri = b
        .solid_layer(&comp, "hdri", [1.0, 0.5, 0.0, 1.0], [400, 200], [0.0, 0.0])
        .unwrap();
    b.set(&hdri, "enabled", Value::Bool(false)).unwrap();
    b.set(&light, "light:source", Value::PrimRef(hdri.clone()))
        .unwrap();
    b.set(&light, "light:background_visible", Value::Bool(true))
        .unwrap();
    b.set(&light, "light:background_opacity", Value::Float(50.0))
        .unwrap();
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let rc = eval.evaluate(&stage, &comp, Time::ZERO).unwrap();
    let index = rc.layers.iter().position(|l| l.path == hdri).unwrap();
    assert_eq!(
        rc.lights[0].environment,
        Some(bae_render::light::EnvironmentSource {
            layer: index,
            background: Some([0.5, 0.0]),
        })
    );
    assert!(!rc.layers[index].visible);
    assert!(!rc.layers[index].inert, "the light reads it");
}

/// Shadows that hold still are drawn into a receiver-space map once (the
/// second frame with the same layers and lights) and sampled from then on;
/// the map matches the per-pixel shadows closely.
#[test]
fn still_shadows_come_from_a_cached_map() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::with_config(
        gpu,
        bae_render::RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..bae_render::RendererConfig::default()
        },
    );
    let comp = shadow_scene(10.0, 80.0, 0.0);
    let frame = |r: &mut Renderer| {
        let f = r.render_frame(&comp, &RenderRequest::full()).unwrap();
        let img = r.read_rgba8(&f, OutputAlpha::Straight).unwrap();
        (f.stats.passes, img)
    };
    let (per_pixel_passes, per_pixel) = frame(&mut r);
    let (map_passes, mapped) = frame(&mut r);
    assert_eq!(map_passes, per_pixel_passes + 1, "the map is drawn");
    let (cached_passes, cached) = frame(&mut r);
    assert_eq!(cached_passes, per_pixel_passes, "then reused");
    assert_eq!(cached.data, mapped.data);
    let worst = per_pixel
        .data
        .iter()
        .zip(&mapped.data)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(worst <= 24, "map vs per pixel: {worst}");
}

/// The render queue renders at Best Settings: a Draft layer is drawn at Best
/// in final renders; previews honour the switch.
#[test]
fn final_renders_ignore_the_quality_switch() {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp(
            "main",
            100,
            100,
            bae_model::FrameRate::FPS_30,
            Time::ONE_SECOND,
        )
        .unwrap();
    let layer = b
        .solid_layer(&comp, "a", [1.0, 1.0, 1.0, 1.0], [50, 50], [0.0, 0.0])
        .unwrap();
    b.set(&layer, "quality", Value::Enum("draft".into()))
        .unwrap();
    let stage = b.into_stage();
    let quality = |purpose| {
        let mut eval = AnimEvaluator::new(None).with_purpose(purpose);
        let rc = eval.evaluate(&stage, &comp, Time::ZERO).unwrap();
        rc.layers[0].quality
    };
    assert_eq!(
        quality(bae_render::RenderPurpose::Final),
        bae_anim::LayerQuality::Best
    );
    assert_eq!(
        quality(bae_render::RenderPurpose::Preview),
        bae_anim::LayerQuality::Draft
    );
}

/// AE 26 shows Shadow Color only with Advanced 3D and Light Transmission
/// only without it: a layer gets what its comp's renderer shows.
#[test]
fn material_options_follow_the_renderer() {
    use bae_model::FrameRate;
    for (renderer, transmission, shadow) in [
        ("classic_3d", 40.0, [0.0, 0.0, 0.0]),
        ("advanced_3d", 0.0, [1.0, 0.0, 0.0]),
    ] {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp("main", 100, 100, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        b.set(&comp, "renderer", Value::Enum(renderer.into()))
            .unwrap();
        let solid = b
            .solid_layer(&comp, "s", [1.0; 4], [50, 50], [25.0, 25.0])
            .unwrap();
        b.set(&solid, "three_d", Value::Bool(true)).unwrap();
        b.set(&solid, "material:light_transmission", Value::Float(40.0))
            .unwrap();
        b.set(
            &solid,
            "material:shadow_color",
            Value::Color([1.0, 0.0, 0.0, 1.0]),
        )
        .unwrap();
        let stage = b.into_stage();
        let rc = AnimEvaluator::new(None)
            .evaluate(&stage, &comp, Time::ZERO)
            .unwrap();
        let m = &rc.layers[0].material;
        assert_eq!(
            (m.light_transmission, m.shadow_color),
            (transmission, shadow),
            "{renderer}"
        );
    }
}

/// A picture drawn as a shape layer (an opaque card), at the size asked for.
struct Card;

struct Sheet([u32; 2]);

impl bae_render::LayerSource for Sheet {
    fn size(&self) -> [u32; 2] {
        self.0
    }

    fn content_hash(&self, _: Time) -> u64 {
        1
    }

    fn render(
        &self,
        ctx: &mut bae_render::EncodeContext<'_>,
        request: &bae_render::source::SourceRequest,
    ) -> Result<bae_render::GpuImage, bae_render::RenderError> {
        use bae_gpu::wgpu;
        let image = ctx.allocate(request.roi, 1.0 / request.scale)?;
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &image.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        Ok(image)
    }
}

impl bae_render::source::SourceProvider for Card {
    fn id(&self) -> &str {
        bae_render::anim::SHAPE_PROVIDER
    }

    fn source(
        &self,
        content: &bae_render::CustomContent,
    ) -> Result<Arc<dyn bae_render::LayerSource>, bae_render::RenderError> {
        Ok(Arc::new(Sheet(content.size.unwrap())))
    }
}

/// An effect that hands its input on.
struct Pass(bae_model::EffectDef);

impl bae_render::Effect for Pass {
    fn def(&self) -> &bae_model::EffectDef {
        &self.0
    }

    fn render(
        &self,
        _: &mut bae_render::EncodeContext<'_>,
        _: &bae_render::EffectParams<'_>,
        input: &bae_render::GpuImage,
        _: bae_render::IRect,
    ) -> Result<bae_render::GpuImage, bae_render::RenderError> {
        Ok(input.clone())
    }
}

fn card(size: [u32; 2]) -> LayerContent {
    LayerContent::Custom(bae_render::CustomContent {
        provider: bae_render::anim::SHAPE_PROVIDER.into(),
        prim: p("/comps/main/layers/caster"),
        size: Some(size),
        hash: 1,
        data: Arc::new(()),
    })
}

fn pass_effect() -> bae_render::RenderEffect {
    bae_render::RenderEffect {
        path: p("/comps/main/layers/caster/effects/pass"),
        effect: "test.pass".into(),
        enabled: true,
        params: Vec::new(),
    }
}

/// The caster's top left corner.
fn mask(width: f64, height: f64) -> bae_render::RenderMask {
    bae_render::RenderMask {
        path: p("/comps/main/layers/caster/masks/m"),
        shape: bae_render::fixture::rect_path(0.0, 0.0, width, height),
        mode: bae_render::MaskMode::Add,
        inverted: false,
        opacity: 1.0,
        feather: [0.0, 0.0],
        expansion: 0.0,
        linear_falloff: false,
        motion: Vec::new(),
    }
}

fn shadow_renderer(gpu: Arc<GpuContext>) -> Renderer {
    let mut r = Renderer::new(gpu);
    r.providers_mut().register(Arc::new(Card));
    r.effects_mut()
        .register(Arc::new(Pass(bae_model::EffectDef {
            match_name: "test.pass".into(),
            name: "Pass".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        })));
    r
}

/// AE 26.2.1: a shape with effects throws the shadow it throws without them,
/// from where the shape stands.
#[test]
fn a_shape_with_effects_casts_its_own_shadow() {
    let Some(gpu) = gpu() else { return };
    // A renderer each: the second frame of one draws the shadow from its map.
    let draw = |comp: &RenderComp| render(&mut shadow_renderer(gpu.clone()), comp);
    let mut comp = shadow_scene(0.0, 100.0, 0.0);
    comp.layers[0].content = card([60, 60]);
    comp.layers[0].matrix_3d = Some(
        DMat4::from_translation(DVec3::new(70.0, 70.0, -60.0))
            * DMat4::from_rotation_y(0.4)
            * DMat4::from_rotation_z(0.2),
    );
    let plain = draw(&comp);
    comp.layers[0].effects = vec![pass_effect()];
    let filtered = draw(&comp);
    let shadow = plain
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|c| c[0] < 4)
        .count();
    assert!(shadow > 1000, "{shadow} shadow pixels");
    let worst = plain
        .data
        .iter()
        .zip(&filtered.data)
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(worst <= Some(1), "{worst:?}");
}

/// A masked layer throws the shadow of what its masks leave.
#[test]
fn masks_cut_the_shadow() {
    let Some(gpu) = gpu() else { return };
    let mut r = shadow_renderer(gpu);
    for content in [
        card([60, 60]),
        shadow_scene(0.0, 100.0, 0.0).layers[0].content.clone(),
    ] {
        let mut comp = shadow_scene(0.0, 100.0, 0.0);
        comp.layers[0].content = content;
        let whole = render(&mut r, &comp);
        assert!(
            whole.px(185, 185)[0] < 4,
            "the shadow: {:?}",
            whole.px(185, 185)
        );
        // The lamp is above on the left: the caster's lower right corner
        // throws the shadow at (185, 185).
        comp.layers[0].masks = vec![mask(60.0, 30.0)];
        let cut = render(&mut r, &comp);
        assert!(cut.px(185, 185)[0] > 60, "lit: {:?}", cut.px(185, 185));
        assert!(cut.px(185, 130)[0] < 4, "shadow: {:?}", cut.px(185, 130));
    }
}

/// A layer the frame cuts off or leaves out still throws its whole shadow.
#[test]
fn layers_outside_the_frame_cast_shadows() {
    let Some(gpu) = gpu() else { return };
    let mut r = shadow_renderer(gpu);
    let mut comp = shadow_scene(0.0, 100.0, 0.0);
    comp.lights[0].world.w_axis = DVec3::new(-300.0, 100.0, -150.0).extend(1.0);
    for (content, x) in [
        // Out of the frame, its shadow from x = 100 to 220.
        (
            LayerContent::Solid {
                color: [1.0; 4],
                width: 60,
                height: 60,
            },
            -100.0,
        ),
        (card([60, 60]), -100.0),
        // Partly in it: the part outside throws the shadow at x = 160.
        (card([112, 60]), -100.0),
    ] {
        comp.layers[0].content = content;
        comp.layers[0].matrix_3d = Some(DMat4::from_translation(DVec3::new(x, 70.0, -75.0)));
        let img = render(&mut r, &comp);
        assert!(
            img.px(160, 100)[0] < 4,
            "the shadow: {:?}",
            img.px(160, 100)
        );
        assert!(img.px(60, 100)[0] > 60, "lit: {:?}", img.px(60, 100));
    }
}

/// Whatever their size, the picture a shadow is cut from fits the GPU.
#[test]
fn enormous_layers_cast_shadows() {
    let Some(gpu) = gpu() else { return };
    let mut r = shadow_renderer(gpu);
    let mut comp = shadow_scene(0.0, 100.0, 0.0);
    comp.lights[0].world.w_axis = DVec3::new(-300.0, 100.0, -150.0).extend(1.0);
    let solid = LayerContent::Solid {
        color: [1.0; 4],
        width: 30000,
        height: 60,
    };
    // Each ends at the frame's left edge, its shadow at x = 100 to 220.
    for (what, content, size, times, effect, masked) in [
        (
            "50 times its size",
            card([1000, 60]),
            1000.0,
            50.0,
            false,
            false,
        ),
        ("with a mask", card([1000, 60]), 1000.0, 50.0, false, true),
        (
            "with an effect",
            card([1000, 60]),
            1000.0,
            50.0,
            true,
            false,
        ),
        ("a long line", card([30000, 60]), 30000.0, 1.0, false, true),
        ("a wide solid", solid.clone(), 30000.0, 1.0, true, false),
        ("a wide masked solid", solid, 30000.0, 1.0, false, true),
    ] {
        let layer = &mut comp.layers[0];
        layer.content = content;
        layer.effects = if effect {
            vec![pass_effect()]
        } else {
            Vec::new()
        };
        layer.masks = if masked {
            vec![mask(30000.0, 60.0)]
        } else {
            Vec::new()
        };
        layer.matrix_3d = Some(
            DMat4::from_translation(DVec3::new(-40.0 - size * times, 70.0, -75.0))
                * DMat4::from_scale(DVec3::new(times, times, 1.0)),
        );
        let img = render(&mut r, &comp);
        assert!(img.px(160, 100)[0] < 4, "{what}: {:?}", img.px(160, 100));
    }
}

/// Pre-comps (layers with pixels) casting shadows on each other: each one's
/// shadow map copies those of all the others into one picture first. There
/// was no room for these draws beside the layers', and the GPU got none of
/// the frame's.
#[test]
fn many_layers_with_pixels_cast_shadows_on_each_other() {
    let Some(gpu) = gpu() else { return };
    // Every frame is drawn.
    let mut r = Renderer::with_config(
        gpu,
        bae_render::RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..Default::default()
        },
    );
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    let centre = DVec3::new(100.0, 100.0, 0.0);
    let mut lamp = light(LightKind::Point, DVec3::new(60.0, 40.0, -300.0), centre);
    lamp.casts_shadows = true;
    comp.lights = vec![lamp];
    for i in 0..24 {
        let mut layer = plane(5.0);
        layer.path = p(&format!("/comps/main/layers/l{i}"));
        // A picture of its own.
        let mut inner = RenderComp::new(p(&format!("/comps/inner{i}")), 200, 200);
        let mut solid = plane(0.0);
        solid.matrix_3d = None;
        solid.opacity = 1.0 - i as f32 * 0.01;
        inner.layers = vec![solid];
        layer.content = LayerContent::Comp(Arc::new(inner));
        let [x, y] = [i % 6, i / 6].map(f64::from);
        let m = DMat4::from_translation(DVec3::new(x * 30.0, y * 45.0, 6.0 * f64::from(i)))
            * DMat4::from_scale(DVec3::splat(0.2));
        layer.matrix_3d = Some(m);
        layer.material.casts_shadows = bae_render::light::ShadowMode::On;
        comp.layers.push(layer);
    }
    // The first frame tests the casters, the next ones draw maps.
    for frame in 0..3 {
        let img = render(&mut r, &comp);
        assert_eq!(img.px(20, 20)[3], 255, "frame {frame}: a layer is there");
    }
}

/// Flat layers in a comp of the Advanced 3D renderer are lit as its models are:
/// After Effects 26.2.1's levels at three places of a solid. The hidden light of
/// a comp without lights is fitted (`exec/studio.rs`), the rest is exact.
#[test]
fn flat_layers_in_advanced_3d_are_lit_as_in_after_effects() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let middle = DVec3::new(160.0, 90.0, 0.0);
    let lamp = |kind, intensity| Light {
        intensity,
        ..light(kind, DVec3::new(200.0, 50.0, -150.0), middle)
    };
    let point = |intensity| lamp(LightKind::Point, intensity);
    let falling = |falloff, falloff_distance| Light {
        falloff,
        radius: 100.0,
        falloff_distance,
        ..point(100.0)
    };
    let tinted = Light {
        color: [1.0, 0.5, 0.2],
        ..point(100.0)
    };
    let sun = light(LightKind::Parallel, DVec3::new(300.0, 0.0, -200.0), middle);
    let (gray, brown) = ([0.8; 3], [0.8, 0.5, 0.3]);
    let of = |metal, shininess, specular, diffuse| Material {
        metal,
        specular_shininess: shininess,
        specular_intensity: specular,
        diffuse,
        advanced: true,
        ..Material::default()
    };
    let plain = of(100.0, 5.0, 50.0, 50.0);
    let matt = of(0.0, 5.0, 50.0, 50.0);
    let dim = Material {
        ambient: 50.0,
        ..matt
    };
    let hidden = |intensity| lamp(LightKind::Environment, intensity);
    #[rustfmt::skip]
    let cases = [
        ("no light", gray, [0.0, 0.0], plain, vec![], [[221, 216, 212], [221, 216, 212], [221, 216, 212]]),
        ("no light, turned right", gray, [0.0, 40.0], plain, vec![], [[143, 140, 138], [143, 140, 138], [143, 140, 138]]),
        ("no light, turned left", gray, [0.0, -40.0], plain, vec![], [[231, 227, 222], [233, 228, 224], [230, 225, 221]]),
        ("no light, down", gray, [60.0, 0.0], plain, vec![], [[57, 56, 57], [56, 56, 57], [57, 57, 57]]),
        ("no light, from behind", gray, [0.0, 180.0], plain, vec![], [[221, 216, 212], [221, 216, 212], [221, 216, 212]]),
        ("no light, glossy", brown, [0.0, 25.0], of(100.0, 50.0, 50.0, 50.0), vec![], [[110, 65, 36], [110, 65, 36], [110, 65, 36]]),
        ("no light, no metal", brown, [0.0, 25.0], matt, vec![], [[94, 59, 38], [94, 59, 38], [94, 59, 38]]),
        ("no light, part metal", brown, [-20.0, -25.0], of(75.0, 5.0, 50.0, 50.0), vec![], [[207, 130, 81], [208, 131, 81], [207, 130, 81]]),
        ("environment", gray, [0.0, 0.0], plain, vec![hidden(50.0)], [[109, 107, 105], [109, 107, 105], [109, 107, 105]]),
        ("environment, no metal", gray, [0.0, 0.0], matt, vec![hidden(100.0)], [[114, 111, 109], [114, 111, 109], [114, 111, 109]]),
        ("environment and lamp", gray, [0.0, 0.0], plain, vec![hidden(100.0), point(50.0)], [[235, 231, 227], [233, 229, 225], [234, 230, 226]]),
        ("lamp", gray, [0.0, 0.0], plain, vec![point(100.0)], [[186; 3], [170; 3], [180; 3]]),
        ("lamp, half", gray, [0.0, 0.0], plain, vec![point(50.0)], [[94; 3], [86; 3], [91; 3]]),
        ("lamp below 0", gray, [0.0, 0.0], plain, vec![point(-100.0)], [[0; 3]; 3]),
        ("lamp of a color", gray, [0.0, 0.0], plain, vec![tinted], [[186, 94, 38], [170, 86, 35], [180, 91, 37]]),
        ("lamp, smooth", gray, [0.0, 0.0], plain, vec![falling(Falloff::Smooth, 150.0)], [[121; 3], [86; 3], [107; 3]]),
        ("lamp, inverse square", gray, [0.0, 0.0], plain, vec![falling(Falloff::InverseSquareClamped, 0.0)], [[74; 3], [57; 3], [67; 3]]),
        ("parallel", gray, [0.0, 0.0], plain, vec![sun], [[153; 3]; 3]),
        ("ambient", gray, [0.0, 0.0], plain, vec![lamp(LightKind::Ambient, 50.0)], [[101; 3]; 3]),
        ("ambient, half the material's", brown, [0.0, 0.0], dim, vec![lamp(LightKind::Ambient, 80.0)], [[80, 47, 25]; 3]),
        ("lamp and ambient", gray, [0.0, 0.0], plain, vec![point(100.0), lamp(LightKind::Ambient, 30.0)], [[193; 3], [178; 3], [187; 3]]),
        ("lamp, glossy", brown, [0.0, 0.0], of(100.0, 50.0, 50.0, 50.0), vec![point(100.0)], [[255, 169, 103], [173, 108, 64], [211, 133, 80]]),
        ("lamp, no metal", brown, [0.0, 0.0], matt, vec![point(100.0)], [[97, 63, 42], [88, 56, 38], [94, 60, 40]]),
        ("lamp, only specular", brown, [0.0, 0.0], of(0.0, 5.0, 50.0, 0.0), vec![point(100.0)], [[25; 3], [22; 3], [24; 3]]),
        ("lamp, twice the specular", brown, [0.0, 0.0], of(0.0, 5.0, 100.0, 50.0), vec![point(100.0)], [[100, 68, 51], [91, 62, 45], [97, 66, 49]]),
        ("lamp, half metal alone", brown, [0.0, 0.0], of(50.0, 5.0, 0.0, 0.0), vec![point(100.0)], [[77, 48, 30], [70, 43, 27], [75, 46, 29]]),
        ("lamp, mostly metal", brown, [0.0, 0.0], of(90.0, 50.0, 0.0, 0.0), vec![point(100.0)], [[234, 149, 92], [151, 94, 56], [185, 116, 71]]),
    ];
    let mut far = Vec::new();
    for (what, color, [rx, ry], material, lights, want) in cases {
        let [red, green, blue]: [f32; 3] = color;
        let mut layer = RenderLayer::new(
            p("/comps/main/layers/solid"),
            LayerContent::Solid {
                color: [red, green, blue, 1.0],
                width: 260,
                height: 150,
            },
        );
        layer.matrix_3d = Some(
            DMat4::from_translation(middle)
                * DMat4::from_rotation_x(f64::to_radians(rx))
                * DMat4::from_rotation_y(f64::to_radians(ry))
                * DMat4::from_translation(DVec3::new(-130.0, -75.0, 0.0)),
        );
        layer.material = material;
        let mut comp = RenderComp::new(p("/comps/main"), 320, 180);
        // The fitted light is some levels off.
        let near = if lights.iter().any(|l| l.kind == LightKind::Environment) || lights.is_empty() {
            3
        } else {
            2
        };
        comp.lights = lights;
        comp.layers.push(layer);
        let img = render(&mut r, &comp);
        let got = [(160, 90), (110, 60), (200, 120)].map(|(x, y)| {
            let [r, g, b, _] = img.px(x, y);
            [r, g, b]
        });
        let off = got.iter().flatten().zip(want.iter().flatten());
        let off = off.map(|(a, b): (&u8, &u8)| a.abs_diff(*b)).max().unwrap();
        println!("{what}: {off} off, {got:?}");
        if off > near {
            far.push(format!("{what}: {got:?}, AE {want:?}"));
        }
    }
    assert!(far.is_empty(), "{far:#?}");
}

/// A layer that stands still looks the same with motion blur: each of its samples
/// has the hidden light of Advanced 3D, and the lamps, of its own.
#[test]
fn blurred_layers_in_advanced_3d_are_lit_at_every_sample() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let lamp = light(
        LightKind::Point,
        DVec3::new(160.0, 40.0, -120.0),
        DVec3::new(100.0, 100.0, 0.0),
    );
    for lights in [vec![], vec![lamp]] {
        let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
        let mut layer = plane(25.0);
        layer.material.advanced = true;
        comp.lights = lights.clone();
        comp.layers.push(layer.clone());
        let still = render(&mut r, &comp);
        let n = 8;
        let sample = LayerSample {
            transform: layer.transform,
            matrix_3d: layer.matrix_3d,
        };
        comp.layers[0].motion_samples = vec![sample; n].into();
        comp.motion_blur = Some(Arc::new(CompMotionBlur {
            times: vec![Time::ZERO; n],
            cameras: vec![None; n],
            lights: vec![lights.into(); n],
            adaptive_limit: 128,
        }));
        let blurred = render(&mut r, &comp);
        for (x, y) in [(100, 100), (60, 60), (150, 140)] {
            let (a, b) = (still.px(x, y), blurred.px(x, y));
            let off = a.iter().zip(b).map(|(a, b)| a.abs_diff(b)).max();
            assert!(off <= Some(1), "{a:?}, blurred {b:?}");
        }
    }
}

/// Without lamps the light on a layer of AE's default material is one factor that
/// changes little across it, drawn as a polynomial (`Lighting::smooth_gain`). The
/// picture is that of the light worked out for every pixel.
#[test]
fn the_light_of_a_layer_as_one_factor_is_the_same_picture() {
    let Some(gpu) = gpu() else { return };
    let mut r = Renderer::new(gpu);
    let place = |x: f64, y: f64| {
        DMat4::from_translation(DVec3::new(320.0, 180.0, 0.0))
            * DMat4::from_rotation_x(x.to_radians())
            * DMat4::from_rotation_y(y.to_radians())
            * DMat4::from_translation(DVec3::new(-400.0, -250.0, 0.0))
    };
    let mut worst = (0, String::new());
    for shininess in [0.0, 5.0, 20.0, 40.0, 70.0] {
        for (x, y) in [
            (0.0, 0.0),
            (-25.0, 30.0),
            (40.0, -50.0),
            (70.0, 0.0),
            (0.0, 200.0),
        ] {
            for color in [[1.0, 0.6, 0.2], [0.05, 0.02, 0.0], [0.5, 0.04, 0.9]] {
                let mut comp = RenderComp::new(p("/comps/main"), 640, 360);
                let [red, green, blue] = color;
                let mut layer = RenderLayer::new(
                    p("/comps/main/layers/solid"),
                    LayerContent::Solid {
                        color: [red, green, blue, 1.0],
                        width: 800,
                        height: 500,
                    },
                );
                layer.matrix_3d = Some(place(x, y));
                layer.material = Material {
                    specular_shininess: shininess,
                    advanced: true,
                    ..Material::default()
                };
                comp.layers.push(layer);
                let factor = render(&mut r, &comp);
                // As good as all metal, and no factor.
                comp.layers[0].material.metal = 99.999;
                let pixels = render(&mut r, &comp);
                let off = factor.data.iter().zip(&pixels.data);
                let off = off.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                if off > worst.0 {
                    worst = (off, format!("shininess {shininess}, {x} {y}, {color:?}"));
                }
            }
        }
    }
    println!("{worst:?}");
    assert!(worst.0 <= 1, "{worst:?}");
}

//! Frames whose layers would take more GPU memory than a frame may are drawn
//! in parts: a few layers of a comp, then those onto the comp, then the next.
//! The picture has the same bits as drawn in one go, whatever the layers are,
//! and takes the memory that was expected.

mod common;

use std::sync::Arc;

use bae_model::{BezierPath, PrimPath, Time, Value};
use bae_render::light::{Falloff, Light, LightKind, ShadowMode};
use bae_render::testing::{
    last_frame_plan, with_few_records, with_frame_budget, with_frame_budget_that_saves,
    with_leftovers,
};
use bae_render::{
    BlendMode, Camera, CompMotionBlur, LayerContent, LayerSample, MaskMode, RenderComp,
    RenderEffect, RenderLayer, RenderMask, RenderRequest, Renderer, RendererConfig, TrackMatte,
    TrackMatteMode,
};
use glam::{DAffine2, DMat4, DVec2, DVec3};

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn renderer() -> Option<Renderer> {
    let config = RendererConfig {
        frame_cache_bytes: 0,
        layer_cache: false,
        ..RendererConfig::default()
    };
    let mut renderer = Renderer::with_config(common::context()?, config);
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    Some(renderer)
}

/// The frame's texels, bit for bit, of a final render: a preview draws blend
/// modes with other pipelines, whose last bit differs, until theirs are compiled.
fn frame(renderer: &mut Renderer, comp: &RenderComp) -> Vec<[u32; 4]> {
    let request = RenderRequest {
        purpose: bae_render::RenderPurpose::Final,
        ..RenderRequest::full()
    };
    let frame = renderer.render_frame(comp, &request).unwrap();
    let gpu = common::context().unwrap();
    let pixels = bae_render::testing::read_pixels(&gpu, &frame.image).unwrap();
    // 0 and -0 are the same, and so is all that is no number.
    let bits = |v: f32| match v.is_nan() {
        true => f32::NAN.to_bits(),
        false => (v + 0.0).to_bits(),
    };
    pixels.iter().map(|p| p.map(bits)).collect()
}

fn effect(layer: &PrimPath, name: &str, id: &str, params: Vec<(u32, Value)>) -> RenderEffect {
    RenderEffect {
        path: layer.child("effects").unwrap().child(name).unwrap(),
        enabled: true,
        effect: id.into(),
        params,
    }
}

fn solid(name: &str, color: [f32; 4], size: [u32; 2], at: [f64; 2]) -> RenderLayer {
    let mut layer = RenderLayer::new(
        path(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color,
            width: size[0],
            height: size[1],
        },
    );
    layer.transform = DAffine2::from_translation(DVec2::new(at[0], at[1]));
    layer
}

/// The mask from (5, 5) to (`x`, `y`).
fn rectangle(x: f64, y: f64) -> BezierPath {
    BezierPath {
        vertices: vec![[5.0, 5.0], [x, 5.0], [x, y], [5.0, y]],
        in_tangents: vec![[0.0; 2]; 4],
        out_tangents: vec![[0.0; 2]; 4],
        closed: true,
        feather: Vec::new(),
    }
}

fn mask(layer: &PrimPath, shape: BezierPath, inverted: bool, feather: f32) -> RenderMask {
    RenderMask {
        path: layer.child("masks").unwrap().child("m").unwrap(),
        shape,
        mode: MaskMode::Add,
        inverted,
        opacity: 0.9,
        feather: [feather; 2],
        expansion: 0.0,
        linear_falloff: false,
        motion: Vec::new(),
    }
}

/// A small generator: the same scenes everywhere.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// True `percent` of the time.
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
}

/// Invert ▸ Channel ▸ Alpha.
const INVERT_ALPHA: i64 = 16;

const W: u32 = 200;
const H: u32 = 130;

fn shining(at: DVec3, aim: DVec3, casts_shadows: bool) -> Light {
    Light {
        kind: LightKind::Point,
        world: DMat4::from_translation(at) * bae_render::camera::look_at(aim - at),
        point_of_interest: aim,
        color: [1.0, 0.9, 0.8],
        intensity: 80.0,
        cone_angle: 90.0,
        cone_feather: 50.0,
        falloff: Falloff::None,
        radius: 500.0,
        falloff_distance: 500.0,
        casts_shadows,
        shadow_darkness: 80.0,
        shadow_diffusion: 0.0,
        scope_below: None,
        environment: None,
    }
}

/// A comp of random layers: effects, every blend mode, track mattes, masks,
/// adjustment layers, 3D layers with lights and shadows, motion blur, layer
/// styles, pre-comps within pre-comps.
fn scene(r: &mut Random, name: &str, depth: usize) -> RenderComp {
    let mut comp = RenderComp::new(path(&format!("/comps/{name}")), W, H);
    let count = 3 + r.below(if depth == 0 { 14 } else { 6 });
    if r.chance(25) {
        comp.motion_blur = Some(Arc::new(CompMotionBlur {
            lights: Vec::new(),
            times: (0..8).map(Time::from_flicks).collect(),
            cameras: vec![None; 8],
            adaptive_limit: 128,
        }));
    }
    let three_d = r.chance(35);
    if three_d && r.chance(60) {
        for shadows in [true, false] {
            let at = DVec3::new(r.range(0.0, 200.0), r.range(0.0, 130.0), -220.0);
            let aim = DVec3::new(100.0, 65.0, 0.0);
            comp.lights.push(shining(at, aim, shadows && r.chance(70)));
        }
        let mut camera = Camera::default_for(W, H, 1.0);
        if r.chance(40) {
            camera.depth_of_field = true;
            camera.focus_distance = camera.zoom;
            camera.aperture = 60.0;
            camera.blur_level = 100.0;
        }
        comp.camera = Some(camera);
    }
    // One pre-comp several layers may show.
    let shared = (depth < 2 && r.chance(60))
        .then(|| Arc::new(scene(r, &format!("{name}_shared"), depth + 1)));
    for i in 0..count {
        let at = path(&format!("/comps/{name}/layers/l{i}"));
        let color = [0, 1, 2, 3].map(|c| match c {
            3 => r.range(0.4, 1.0) as f32,
            _ => r.unit() as f32,
        });
        let size = [20 + r.below(200) as u32, 20 + r.below(130) as u32];
        let content = match (&shared, r.below(10)) {
            (Some(comp), 0..=2) => LayerContent::Comp(comp.clone()),
            (_, 3) if depth < 2 => {
                LayerContent::Comp(Arc::new(scene(r, &format!("{name}_{i}"), depth + 1)))
            }
            _ => LayerContent::Solid {
                color,
                width: size[0],
                height: size[1],
            },
        };
        let mut layer = RenderLayer::new(at.clone(), content);
        let place = DVec2::new(r.range(-40.0, 150.0), r.range(-30.0, 90.0));
        layer.transform = match r.below(4) {
            // As large as the comp and nowhere else: composites that copy.
            0 => DAffine2::IDENTITY,
            _ => {
                DAffine2::from_translation(place)
                    * DAffine2::from_angle(r.range(-1.0, 1.0))
                    * DAffine2::from_scale(DVec2::splat(r.range(0.4, 1.6)))
            }
        };
        if r.chance(60) {
            layer.opacity = r.unit() as f32;
        }
        if r.chance(55) {
            layer.blend_mode = BlendMode::ALL[r.below(BlendMode::ALL.len())];
        }
        layer.preserve_transparency = r.chance(8);
        if r.chance(15) {
            layer.quality = bae_anim::LayerQuality::Draft;
        }
        for n in 0..[0, 0, 1, 1, 2, 3][r.below(6)] {
            let name = format!("fx{n}");
            let (id, params) = match r.below(6) {
                0 | 1 => (
                    "ADBE Gaussian Blur 2",
                    vec![(1, Value::Float(r.range(1.0, 20.0)))],
                ),
                2 => ("ADBE Drop Shadow", Vec::new()),
                3 => ("ADBE Invert", Vec::new()),
                4 => ("ADBE Glo2", Vec::new()),
                _ => ("ADBE Tint", Vec::new()),
            };
            layer.effects.push(effect(&at, &name, id, params));
        }
        if r.chance(15) {
            let shape = rectangle(r.range(20.0, 120.0), r.range(20.0, 80.0));
            let (inverted, feather) = (r.chance(30), r.range(0.0, 9.0) as f32);
            layer.masks.push(mask(&at, shape, inverted, feather));
            // What the mask hides shows in its own colours.
            if r.chance(50) {
                let alpha = vec![(1, Value::Int(INVERT_ALPHA))];
                (layer.effects).push(effect(&at, "alpha", "ADBE Invert", alpha));
            }
        }
        layer.adjustment = r.chance(15) && !layer.effects.is_empty();
        if three_d && r.chance(60) {
            let m = DMat4::from_translation(DVec3::new(place.x, place.y, r.range(-80.0, 80.0)))
                * DMat4::from_rotation_y(r.range(-0.8, 0.8));
            layer.matrix_3d = Some(m);
            layer.material.casts_shadows = ShadowMode::On;
        } else if comp.motion_blur.is_some() && r.chance(40) {
            layer.motion_samples = (0..8)
                .map(|k| LayerSample {
                    transform: DAffine2::from_translation(DVec2::new(3.0, 1.0) * f64::from(k))
                        * layer.transform,
                    matrix_3d: None,
                })
                .collect();
        }
        if r.chance(20) && count > 1 {
            let matte = r.below(count);
            if matte != i {
                layer.track_matte = Some(TrackMatte {
                    layer: matte,
                    mode: [
                        TrackMatteMode::Alpha,
                        TrackMatteMode::AlphaInverted,
                        TrackMatteMode::Luma,
                        TrackMatteMode::LumaInverted,
                    ][r.below(4)],
                });
            }
        }
        layer.visible = !r.chance(8);
        comp.layers.push(layer);
    }
    comp
}

/// Whether a 3D layer is in `comp`: turned ones can show a texel of what their
/// texture held at the frame's edge, in one go and in parts.
fn three_d(comp: &RenderComp) -> bool {
    comp.layers
        .iter()
        .any(|l| l.matrix_3d.is_some() || matches!(&l.content, LayerContent::Comp(c) if three_d(c)))
}

/// Drawn in one go and in parts of every size: the same bits, in new
/// renderers with the same rubbish in all textures, and in ones that go on
/// drawing (shadows are drawn another way from the second frame on). The most
/// parts, or what differs. So has a frame whose draws and other records find no
/// room: larger buffers take the place of the full ones.
fn compare(comp: &RenderComp) -> Result<usize, String> {
    let gpu = common::context().unwrap();
    let (mut whole, mut used) = (renderer().unwrap(), renderer().unwrap());
    let reuse = !three_d(comp);
    let image = u64::from(W.next_multiple_of(64)) * u64::from(H.next_multiple_of(64)) * 8;
    let mut parts = 0;
    // The smallest first: every layer is a part of its own.
    let budgets = [0, image * 5 / 2, image * 6];
    for &budget in &budgets[..if software() { 1 } else { 3 }] {
        let one = |r: &mut Renderer| with_frame_budget(u64::MAX, || frame(r, comp));
        let draw = |r: &mut Renderer| with_frame_budget(budget, || frame(r, comp));
        let rubbish = with_leftovers(&gpu, true, || {
            let one = one(&mut renderer().unwrap());
            assert_eq!(last_frame_plan().parts, 0);
            (one, draw(&mut renderer().unwrap()))
        });
        // As if most of what it draws had not been counted beforehand.
        let few = with_leftovers(&gpu, true, || {
            with_few_records(|| draw(&mut renderer().unwrap()))
        });
        let few = (rubbish.0.clone(), few);
        parts = parts.max(last_frame_plan().parts);
        let mut on = || (one(&mut whole), draw(&mut used));
        let on = if reuse {
            on()
        } else {
            with_leftovers(&gpu, false, on)
        };
        for (how, (a, b)) in [("rubbish", rubbish), ("few records", few), ("going on", on)] {
            let count = a.iter().zip(&b).filter(|(a, b)| a != b).count();
            if count > 0 {
                let at = a.iter().zip(&b).position(|(a, b)| a != b).unwrap();
                let [x, y] = [at as u32 % W, at as u32 / W];
                let [a, b] = [a[at], b[at]].map(|p| p.map(f32::from_bits));
                return Err(format!(
                    "{count} pixels differ with {budget} bytes, {how}; at {x}, {y}: {a:?}, {b:?}"
                ));
            }
        }
    }
    Ok(parts)
}

/// The GPU is a program (CI): everything takes a hundred times as long.
fn software() -> bool {
    common::tolerance_scale(&common::context().unwrap()) > 1.0
}

/// [`compare`]. With `BAE_FRAME_PARTS`, what is left of the scene when it
/// differs without its other layers (drawn many times).
fn check(comp: &RenderComp, what: &str) -> usize {
    let mut why = match compare(comp) {
        Ok(parts) => return parts,
        Err(why) => why,
    };
    if std::env::var_os("BAE_FRAME_PARTS").is_none() {
        panic!("{what}: {why}");
    }
    let mut comp = comp.clone();
    let mut i = 0;
    while i < comp.layers.len() {
        let mut less = comp.clone();
        less.layers.remove(i);
        for layer in &mut less.layers {
            layer.track_matte = layer.track_matte.filter(|m| m.layer != i).map(|mut m| {
                m.layer -= usize::from(m.layer > i);
                m
            });
        }
        match compare(&less) {
            Err(still) => (comp, why) = (less, still),
            Ok(_) => i += 1,
        }
    }
    panic!("{what}: {why}: {comp:#?}");
}

fn random_scenes(seeds: std::ops::Range<u64>) {
    let next = std::sync::atomic::AtomicU64::new(seeds.start);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let parts: usize = std::thread::scope(|scope| {
        let run = || {
            let mut parts = 0;
            loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= seeds.end {
                    return parts;
                }
                let mut r = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
                let comp = scene(&mut r, "main", 0);
                parts += check(&comp, &format!("scene {seed}"));
            }
        };
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
        threads.into_iter().map(|t| t.join().unwrap()).sum()
    });
    println!("scenes {seeds:?}: {parts} parts");
    assert!(parts > 0, "nothing was drawn in parts");
    // Every kind has run out in one of them.
    let kinds = bae_render::testing::records_without_room();
    assert_eq!(
        kinds,
        ["depth of field", "draws", "lighting", "motion blur samples"]
    );
}

/// `BAE_FRAME_PARTS=a..b`: other scenes, or more of them.
#[test]
fn random_scenes_have_the_same_bits_in_parts() {
    if common::context().is_none() {
        return;
    }
    let seeds = std::env::var("BAE_FRAME_PARTS").ok().and_then(|v| {
        let (a, b) = v.split_once("..")?;
        Some(a.parse().ok()?..b.parse().ok()?)
    });
    // Scene 7 runs out of room for every kind of record.
    random_scenes(seeds.unwrap_or(if software() { 7..9 } else { 1..13 }));
}

/// Every blend mode where one part ends and the next begins.
#[test]
fn every_blend_mode_goes_on_over_the_part_before() {
    if common::context().is_none() {
        return;
    }
    let mut comp = RenderComp::new(path("/comps/main"), W, H);
    for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
        let t = i as f32 / 38.0;
        let mut layer = solid(
            &format!("l{i}"),
            [t, 1.0 - t, 0.3 + 0.5 * t, 0.9],
            [90, 70],
            [f64::from(i as u32 * 7 % 110), f64::from(i as u32 * 11 % 60)],
        );
        layer.blend_mode = mode;
        layer.opacity = 0.8;
        let at = layer.path.clone();
        let blur = vec![(1, Value::Float(2.0 + f64::from(t) * 6.0))];
        layer.effects = vec![effect(&at, "b", "ADBE Gaussian Blur 2", blur)];
        comp.layers.push(layer);
    }
    assert!(check(&comp, "every mode") > 10);
}

/// Masked layers with Invert ▸ Alpha: what the mask hid is drawn beside the
/// masked layer and put back in its own colours, in whichever part.
#[test]
fn masked_layers_with_inverted_alpha() {
    if common::context().is_none() {
        return;
    }
    let mut comp = RenderComp::new(path("/comps/main"), W, H);
    for i in 0..12u32 {
        let t = i as f32 / 12.0;
        let mut layer = solid(
            &format!("l{i}"),
            [t, 0.9 - 0.5 * t, 0.4, 1.0],
            [120, 90],
            [f64::from(i * 17 % 90), f64::from(i * 13 % 50)],
        );
        layer.opacity = 0.7;
        layer.blend_mode =
            [BlendMode::Normal, BlendMode::Multiply, BlendMode::Overlay][i as usize % 3];
        let at = layer.path.clone();
        layer.masks = vec![mask(&at, rectangle(80.0, 60.0), i % 2 == 0, 6.0)];
        let alpha = vec![(1, Value::Int(INVERT_ALPHA))];
        layer.effects = vec![
            effect(&at, "a", "ADBE Invert", alpha),
            effect(
                &at,
                "b",
                "ADBE Gaussian Blur 2",
                vec![(1, Value::Float(4.0))],
            ),
        ];
        comp.layers.push(layer);
    }
    assert!(check(&comp, "inverted alpha") > 3);
}

/// `count` layers as large as the comp, each with a blur.
fn blurred(count: usize) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/main"), W, H);
    for i in 0..count {
        let mut layer = solid(
            &format!("l{i}"),
            [0.2, 0.01 * i as f32, 0.7, 1.0],
            [W, H],
            [0.0, 0.0],
        );
        layer.opacity = 0.2;
        let at = layer.path.clone();
        let blur = vec![(1, Value::Float(3.0 + i as f64 * 0.1))];
        layer.effects = vec![effect(&at, "b", "ADBE Gaussian Blur 2", blur)];
        comp.layers.push(layer);
    }
    comp
}

/// `count` layers as large as the comp, each with a mask of its own or, every
/// third, with several.
fn masked(count: usize) -> RenderComp {
    let mut comp = blurred(count);
    let modes = [MaskMode::Add, MaskMode::Subtract, MaskMode::Difference];
    for (i, layer) in comp.layers.iter_mut().enumerate() {
        layer.effects.clear();
        let at = layer.path.clone();
        let count = if i % 3 == 2 { 3 } else { 1 };
        for (k, mode) in modes.into_iter().take(count).enumerate() {
            let shape = rectangle(190.0 - k as f64 * 40.0, 120.0 - (i % 11) as f64);
            let mut mask = mask(&at, shape, i % 5 == 1, 2.0 + (i % 7) as f32);
            mask.mode = mode;
            layer.masks.push(mask);
        }
    }
    comp
}

/// So are many masked layers, whose masks take more than all else: with
/// effects and without, one mask or several, some reading another's mask.
#[test]
fn masks_have_the_same_bits_in_parts() {
    if common::context().is_none() {
        return;
    }
    let mut comp = masked(18);
    for (i, layer) in comp.layers.iter_mut().enumerate() {
        let at = layer.path.clone();
        layer.transform = DAffine2::from_translation(DVec2::new(i as f64 * 3.0 - 20.0, 4.0));
        layer.blend_mode = BlendMode::ALL[i * 5 % BlendMode::ALL.len()];
        if i % 4 == 0 {
            let blur = vec![(1, Value::Float(5.0))];
            (layer.effects).push(effect(&at, "b", "ADBE Gaussian Blur 2", blur));
        }
        if i % 7 == 3 {
            layer.track_matte = Some(TrackMatte {
                layer: i - 2,
                mode: TrackMatteMode::Luma,
            });
        }
    }
    assert!(check(&comp, "masks") > 5);
}

/// `count` layers of different sizes with different effects, pre-comps among
/// them, some with a track matte.
fn mixed(count: usize) -> RenderComp {
    let mut comp = blurred(count);
    let inner = Arc::new(blurred(5));
    for (i, layer) in comp.layers.iter_mut().enumerate() {
        let at = layer.path.clone();
        if i % 5 == 2 {
            layer.content = LayerContent::Comp(inner.clone());
        } else if let LayerContent::Solid { width, height, .. } = &mut layer.content {
            (*width, *height) = (W - (i * 37 % 120) as u32, H - (i * 23 % 70) as u32);
        }
        layer.effects.truncate(i % 3);
        if i % 4 == 1 {
            layer
                .effects
                .push(effect(&at, "t", "ADBE Tint", Vec::new()));
        }
        if i % 7 == 3 {
            layer.track_matte = Some(TrackMatte {
                layer: i - 1,
                mode: TrackMatteMode::Alpha,
            });
        }
    }
    comp
}

/// What a frame takes does not grow with its layers, and is what was
/// expected.
#[test]
fn more_layers_do_not_take_more_memory() {
    if common::context().is_none() {
        return;
    }
    let image = u64::from(W.next_multiple_of(64)) * u64::from(H.next_multiple_of(64)) * 8;
    let budget = image * 10;
    for (what, comp) in [
        ("alike", blurred as fn(usize) -> RenderComp),
        ("mixed", mixed),
        ("masked", masked),
    ] {
        let mut took = Vec::new();
        for count in [4, 12, 40, 120] {
            let mut renderer = renderer().unwrap();
            // A worker's: a frame on the UI thread, which may not wait for
            // the GPU, gives up less.
            renderer.yield_to_ui(true);
            with_frame_budget(budget, || {
                let _ = frame(&mut renderer, &comp(count));
            });
            let (plan, stats) = (last_frame_plan(), renderer.pool_stats());
            println!(
                "{count} {what}: {} parts, expected {:.1} images, took {:.1}, {} textures made",
                plan.parts,
                plan.expected as f64 / image as f64,
                stats.most as f64 / image as f64,
                stats.created,
            );
            let ratio = stats.most as f64 / plan.expected as f64;
            // (Masks: pages this small are a third empty, and few of them are
            // drawn at once, uncounted.)
            assert!(
                what == "masked" || (1.0 / 1.2..1.2).contains(&ratio),
                "{count} {what}: {ratio:.2} of what was expected"
            );
            took.push(stats.most);
        }
        // Pictures shown by layers of several parts are held besides: a part
        // may take half as much again as the budget then.
        let most = match what {
            "alike" => budget * 11 / 10,
            "mixed" => budget * 3 / 2,
            _ => budget * 2,
        };
        assert!(took[3] <= most, "{what}: {took:?} of {budget}");
        assert!(took[3] <= took[2] * 12 / 10, "{what}: {took:?}");
    }
}

/// Parts cost time: layers that show the same few pictures are drawn in one
/// go, as those are held to the end anyway. As many of their own are not.
#[test]
fn parts_only_where_they_save_memory() {
    if common::context().is_none() {
        return;
    }
    let image = u64::from(W.next_multiple_of(64)) * u64::from(H.next_multiple_of(64)) * 8;
    let plan = |comp: &RenderComp| {
        with_frame_budget_that_saves(image * 10, || frame(&mut renderer().unwrap(), comp));
        last_frame_plan()
    };
    let pictures: Vec<_> = (0..12)
        .map(|i| {
            let mut inner = blurred(2);
            inner.layers[0].opacity = 0.05 * (i + 1) as f32;
            Arc::new(inner)
        })
        .collect();
    let mut shared = blurred(60);
    for (i, layer) in shared.layers.iter_mut().enumerate() {
        layer.effects.clear();
        layer.content = LayerContent::Comp(pictures[i % 12].clone());
    }
    let one_go = plan(&shared);
    assert!(one_go.expected > image * 10, "{one_go:?}");
    assert_eq!(one_go.parts, 0, "{one_go:?}");
    let own = plan(&blurred(60));
    assert!(own.parts > 5 && own.expected <= image * 11, "{own:?}");
}

/// Every lit layer copies those casting shadows on it into one picture first:
/// draws of their own, for which there was no room beside the layers'.
#[test]
fn many_layers_with_pixels_cast_shadows_on_each_other() {
    if common::context().is_none() {
        return;
    }
    let mut comp = RenderComp::new(path("/comps/main"), W, H);
    let aim = DVec3::new(100.0, 65.0, 0.0);
    comp.lights
        .push(shining(DVec3::new(60.0, 20.0, -300.0), aim, true));
    for i in 0..24 {
        let mut layer = solid(
            &format!("l{i}"),
            [0.8, 0.03 * i as f32, 0.5, 1.0],
            [50, 40],
            [0.0, 0.0],
        );
        let at = layer.path.clone();
        layer.effects = vec![effect(&at, "i", "ADBE Invert", Vec::new())];
        let [x, y] = [i % 6, i / 6].map(f64::from);
        layer.matrix_3d = Some(
            DMat4::from_translation(DVec3::new(x * 28.0, y * 26.0, 8.0 * f64::from(i)))
                * DMat4::from_rotation_y(0.2),
        );
        layer.material.casts_shadows = ShadowMode::On;
        comp.layers.push(layer);
    }
    check(&comp, "many shadows");
}

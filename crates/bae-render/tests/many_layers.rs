//! Frames with very many layers, and with long chains of them, drawn with the stack that
//! Windows gives the first thread of a program: 1 MB. What grows with the project must not
//! be on it.

use std::sync::Arc;

use bae_model::{EffectDef, PrimPath, Time, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::{
    AnimEvaluator, CompEvaluator, Effect, EffectParams, EncodeContext, GpuImage, IRect,
    LayerContent, OutputAlpha, RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest,
    Renderer, RendererConfig, testing,
};
use glam::{DAffine2, DMat4, DVec2, DVec3};

const MANY: usize = 20_000;
const SIZE: [u32; 2] = [160, 90];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

/// What Windows gives.
const STACK: usize = 1 << 20;

/// Runs `test` on a thread with as little stack.
fn on_a_small_stack(test: impl FnOnce(Renderer) + Send) {
    on_a_stack_of(STACK, test);
}

fn on_a_stack_of(bytes: usize, test: impl FnOnce(Renderer) + Send) {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let config = RendererConfig {
        frame_cache_bytes: 0,
        ..RendererConfig::default()
    };
    // (Its shaders are made on any thread, once.)
    let renderer = Renderer::with_config(gpu, config);
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(bytes);
        let run = thread.spawn_scoped(scope, move || test(renderer));
        if let Err(panic) = run.expect("a thread").join() {
            std::panic::resume_unwind(panic);
        }
    });
}

fn path(p: &str) -> PrimPath {
    PrimPath::new(p).unwrap()
}

/// How many pixels of the frame are red.
fn red(renderer: &mut Renderer, comp: &RenderComp) -> usize {
    let frame = renderer
        .render_frame(comp, &RenderRequest::full())
        .expect("the frame");
    let pixels = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let is_red = |p: &&[u8; 4]| p[0] > 250 && p[1] < 5 && p[3] > 250;
    pixels.data.as_chunks().0.iter().filter(is_red).count()
}

/// `count` solids of one pixel, side by side: they fill the comp and go on over it again.
fn solids(count: usize, place: impl Fn(usize, DVec2, &mut RenderLayer)) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/many"), SIZE[0], SIZE[1]);
    let layers = comp.path.child("layers").unwrap();
    for i in 0..count {
        let content = LayerContent::Solid {
            color: RED,
            width: 1,
            height: 1,
        };
        let mut layer = RenderLayer::new(layers.child(&format!("l{i}")).unwrap(), content);
        let [w, h] = SIZE.map(|v| v as usize);
        let at = DVec2::new((i % w) as f64, (i / w % h) as f64);
        layer.transform = DAffine2::from_translation(at);
        place(i, at, &mut layer);
        comp.layers.push(layer);
    }
    comp
}

const ALL: usize = (SIZE[0] * SIZE[1]) as usize;

#[test]
fn twenty_thousand_flat_layers() {
    on_a_small_stack(|mut renderer| {
        assert_eq!(red(&mut renderer, &solids(MANY, |_, _, _| ())), ALL);
    });
}

#[test]
fn twenty_thousand_layers_in_space() {
    on_a_small_stack(|mut renderer| {
        let in_one_plane = solids(MANY, |_, at, layer| {
            layer.matrix_3d = Some(DMat4::from_translation(at.extend(0.0)));
        });
        assert_eq!(red(&mut renderer, &in_one_plane), ALL);
        // Each a little behind the last, up to a hundredth of a pixel in all.
        let one_behind_the_other = solids(4000, |i, at, layer| {
            let away = 0.01 * i as f64 / 4000.0;
            layer.matrix_3d = Some(DMat4::from_translation(DVec3::new(at.x, at.y, away)));
        });
        assert_eq!(red(&mut renderer, &one_behind_the_other), 4000);
    });
}

/// Every layer is parented to the next one: as long as the project has it. An expression
/// asks where the first one is, too.
#[test]
fn a_chain_of_thousands_of_parents() {
    const LONG: usize = 5000;
    let mut scene = SceneBuilder::new();
    let rate = bae_model::FrameRate::FPS_25;
    let end = Time::from_seconds(1.0);
    let comp = scene.comp("chain", SIZE[0], SIZE[1], rate, end).unwrap();
    let solid = scene.solid_asset("s", RED.map(f64::from), 1, 1).unwrap();
    let layers: Vec<PrimPath> = (0..LONG)
        .map(|i| {
            let solid = Some(&solid);
            scene
                .layer(&comp, &format!("l{i}"), "solid", solid)
                .unwrap()
        })
        .collect();
    for (i, layer) in layers.iter().enumerate() {
        // A pixel on from its parent, a row down at the end of each; the last at the corner.
        let on = match (LONG - 1 - i) % SIZE[0] as usize {
            _ if i == LONG - 1 => [0.0; 3],
            0 => [1.0 - f64::from(SIZE[0]), 1.0, 0.0],
            _ => [1.0, 0.0, 0.0],
        };
        let on = Value::Vec3(on);
        scene.set(layer, "transform:position", on).unwrap();
        if i % 3 == 0 {
            scene.set(layer, "three_d", Value::Bool(true)).unwrap();
        }
        if let Some(next) = layers.get(i + 1) {
            let next = Value::PrimRef(next.clone());
            scene.set(layer, "parent", next).unwrap();
        }
    }
    let rows = LONG as f64 / f64::from(SIZE[0]);
    let where_it_is = format!("toComp([0, 0, 0])[1] == {} ? 100 : 0", rows.ceil() - 1.0);
    scene
        .expression(&layers[0], "transform:opacity", &where_it_is)
        .unwrap();
    on_a_small_stack(|mut renderer| {
        let mut evaluator = AnimEvaluator::new(None);
        let comp = evaluator.evaluate(scene.stage(), &comp, Time::ZERO);
        assert_eq!(red(&mut renderer, &comp.unwrap()), LONG);
    });
}

/// Comps in comps: as deep as BAE goes, and what it says of one more.
#[test]
fn comps_in_comps() {
    let deepest = bae_anim::MAX_NESTING - 1;
    let mut scene = SceneBuilder::new();
    let rate = bae_model::FrameRate::FPS_25;
    let end = Time::from_seconds(1.0);
    let mut comps = Vec::new();
    for i in 0..=deepest + 1 {
        let comp = scene.comp(&format!("n{i}"), SIZE[0], SIZE[1], rate, end);
        let comp = comp.unwrap();
        match comps.last() {
            None => scene.solid_layer(&comp, "s", RED.map(f64::from), [1, 1], [0.0; 2]),
            Some(inner) => {
                let layer = scene.layer(&comp, "l", "pre_comp", Some(inner)).unwrap();
                let middle = SIZE.map(|v| f64::from(v) / 2.0);
                let middle = Value::Vec3([middle[0], middle[1], 0.0]);
                scene
                    .set(&layer, "transform:anchor_point", middle.clone())
                    .unwrap();
                scene
                    .set(&layer, "transform:position", middle)
                    .map(|()| layer)
            }
        }
        .unwrap();
        comps.push(comp);
    }
    // (Each takes 10 KB of it, and several times as much without optimization.)
    let stack = if cfg!(debug_assertions) {
        8 * STACK
    } else {
        STACK
    };
    on_a_stack_of(stack, |mut renderer| {
        let mut evaluator = AnimEvaluator::new(None);
        let mut shown = |depth: usize| {
            let comp = evaluator.evaluate(scene.stage(), &comps[depth], Time::ZERO);
            let red = red(&mut renderer, &comp.unwrap());
            (red, evaluator.take_warnings())
        };
        assert_eq!(shown(deepest), (1, Vec::new()));
        let (red, warnings) = shown(deepest + 1);
        assert_eq!(red, 0);
        let said =
            "/comps/n1/layers/l: pre-comp /comps/n0 is inside 64 others, more than can be drawn";
        assert_eq!(warnings, [said]);
    });
}

/// Hands on what it gets.
struct Same(EffectDef);

impl Effect for Same {
    fn def(&self) -> &EffectDef {
        &self.0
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

/// Every adjustment layer is made from what is below it: with little memory left, the frame
/// is planned from the last one down to the first.
#[test]
fn thousands_of_adjustment_layers_with_little_memory() {
    let def = EffectDef {
        match_name: "test.same".into(),
        name: "Same".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    let mut comp = solids(1, |_, _, _| ());
    let adjusts = |i: usize| {
        let path = comp.path.child(&format!("a{i}")).unwrap();
        let mut layer = RenderLayer::new(path.clone(), LayerContent::None);
        layer.adjustment = true;
        layer.effects = vec![RenderEffect {
            path: path.child("e").unwrap(),
            effect: "test.same".into(),
            enabled: true,
            params: Vec::new(),
        }];
        layer
    };
    let above: Vec<_> = (0..4000).map(adjusts).collect();
    comp.layers.splice(0..0, above);
    on_a_small_stack(|mut renderer| {
        renderer.effects_mut().register(Arc::new(Same(def)));
        // Less than two pictures of the comp.
        let little = u64::from(SIZE[0] * SIZE[1]) * 8 * 3 / 2;
        testing::with_frame_budget(little, || assert_eq!(red(&mut renderer, &comp), 1));
        assert!(testing::last_frame_plan().steps >= 4000);
    });
}

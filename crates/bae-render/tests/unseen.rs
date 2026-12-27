//! Pre-comps nobody sees are left out ([`AnimEvaluator::only_seen`]), and no picture is another
//! one for that: every way something uses a hidden pre-comp, against a frame of everything.

use std::sync::Arc;

use bae_anim::{ImageSamples, SAMPLE_ROUNDS};
use bae_model::{EffectDef, FrameRate, PrimPath, StageEvent, Time, Value};
use bae_render::effect::{LayerDependency, LayerStage};
use bae_render::eval::EvaluatorFrames;
use bae_render::fixture::SceneBuilder;
use bae_render::{
    AnimEvaluator, CompEvaluator, Effect, EffectParams, EncodeContext, GpuImage, IRect,
    LayerSwitchUse, OutputAlpha, RenderComp, RenderError, RenderRequest, Renderer,
};

const FPS: FrameRate = FrameRate::FPS_30;
const PRE: &str = "/comps/main/layers/pre";

/// Shows another layer: the one its first parameter names, or, as an AE plug-in may, one that no
/// parameter names.
struct Shows {
    def: EffectDef,
    by_number: bool,
}

fn shows(match_name: &str, by_number: bool) -> Arc<dyn Effect> {
    let name = match_name.to_owned();
    let def = EffectDef {
        match_name: name.clone(),
        name,
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    Arc::new(Shows { def, by_number })
}

impl Shows {
    fn layer(&self, params: &EffectParams<'_>) -> Option<LayerDependency> {
        let layer = match (self.by_number, params.value(1)) {
            (true, _) => PrimPath::new(PRE).unwrap(),
            (false, Some(Value::PrimRef(layer))) => layer.clone(),
            _ => return None,
        };
        Some(LayerDependency {
            layer,
            time: params.comp_time,
            stage: LayerStage::EffectsAndMasks,
        })
    }
}

impl Effect for Shows {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.layer(params).into_iter().collect()
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let shown = self.layer(params).and_then(|d| ctx.effect_layer(&d));
        Ok(shown.unwrap_or(input).clone())
    }
}

/// `main`: a layer `top` over the hidden pre-comp `pre`, in which something moves and turns.
struct Scene {
    b: SceneBuilder,
    main: PrimPath,
    top: PrimPath,
    pre: PrimPath,
}

impl Scene {
    fn new() -> Self {
        let mut b = SceneBuilder::new();
        let inner = b
            .comp("inner", 64, 64, FPS, Time::from_seconds(4.0))
            .unwrap();
        let dot = b
            .solid_layer(&inner, "dot", [1.0, 0.6, 0.1, 0.9], [30, 20], [5.0, 5.0])
            .unwrap();
        let at = |x: f64| Value::Vec3([x, 30.0, 0.0]);
        b.key(&dot, "transform:position", Time::ZERO, at(20.0))
            .unwrap();
        b.key(
            &dot,
            "transform:position",
            Time::from_seconds(4.0),
            at(60.0),
        )
        .unwrap();
        b.expression(&dot, "transform:rotation", "time*90").unwrap();
        let main = b
            .comp("main", 64, 64, FPS, Time::from_seconds(4.0))
            .unwrap();
        let top = b
            .solid_layer(&main, "top", [0.2, 0.4, 1.0, 1.0], [50, 40], [4.0, 10.0])
            .unwrap();
        let pre = b.layer(&main, "pre", "pre_comp", Some(&inner)).unwrap();
        assert_eq!(pre.as_str(), PRE);
        for (attr, x) in [
            ("transform:anchor_point", 32.0),
            ("transform:position", 36.0),
        ] {
            b.set(&pre, attr, Value::Vec3([x, 32.0, 0.0])).unwrap();
        }
        b.set(&pre, "enabled", Value::Bool(false)).unwrap();
        Self { b, main, top, pre }
    }

    fn set(&mut self, prim: &PrimPath, attr: &str, value: Value) {
        self.b.set(prim, attr, value).unwrap();
    }

    /// The effect `match_name` on `layer`, its first parameter set to `shows`.
    fn effect(&mut self, layer: &PrimPath, match_name: &str, shows: &PrimPath) {
        self.b.prim(&format!("{layer}/effects"), "Folder").unwrap();
        let fx = self
            .b
            .prim(&format!("{layer}/effects/fx"), "Effect")
            .unwrap();
        self.set(&fx, "match_name", Value::String(match_name.into()));
        self.set(&fx, "param:0001", Value::PrimRef(shows.clone()));
    }
}

/// Makes `top` use the hidden pre-comp in some way.
type Use = fn(&mut Scene);

/// (On Linux there is no backend to ask: what is left out is looked at there, without pictures.)
fn gpu() -> Option<Arc<bae_gpu::GpuContext>> {
    (cfg!(any(windows, target_os = "macos")))
        .then(bae_gpu::testing::shared_context)
        .flatten()
}

/// What it is, how it is done, and whether the pre-comp's picture is needed for it.
const USES: &[(&str, Use, bool)] = &[
    ("nothing", |_| {}, false),
    (
        "a layer of its own",
        |s| {
            s.set(&s.pre.clone(), "enabled", Value::Bool(true));
        },
        true,
    ),
    (
        "another time",
        |s| {
            s.set(&s.pre.clone(), "enabled", Value::Bool(true));
            s.set(
                &s.pre.clone(),
                "in_point",
                Value::Time(Time::from_seconds(3.0)),
            );
        },
        false,
    ),
    (
        "another layer soloed",
        |s| {
            s.set(&s.pre.clone(), "enabled", Value::Bool(true));
            s.set(&s.top.clone(), "solo", Value::Bool(true));
        },
        false,
    ),
    (
        "a parent",
        |s| {
            s.set(&s.pre.clone(), "transform:rotation", Value::Float(30.0));
            s.set(&s.top.clone(), "parent", Value::PrimRef(s.pre.clone()));
        },
        false,
    ),
    (
        "a matte",
        |s| {
            s.set(&s.top.clone(), "track_matte", Value::Enum("alpha".into()));
            s.set(
                &s.top.clone(),
                "track_matte_layer",
                Value::PrimRef(s.pre.clone()),
            );
        },
        true,
    ),
    (
        "an effect's layer",
        |s| s.effect(&s.top.clone(), "test.shows", &s.pre.clone()),
        true,
    ),
    (
        "an effect of a hidden layer that a visible one shows",
        |s| {
            let [main, top, pre] = [&s.main, &s.top, &s.pre].map(Clone::clone);
            let color = [0.1, 0.9, 0.3, 1.0];
            let between =
                s.b.solid_layer(&main, "between", color, [40, 40], [0.0, 0.0])
                    .unwrap();
            s.set(&between, "enabled", Value::Bool(false));
            s.effect(&between, "test.shows", &pre);
            s.effect(&top, "test.shows", &between);
        },
        true,
    ),
    (
        "an effect of a layer nobody sees either",
        |s| {
            let [main, pre] = [&s.main, &s.pre].map(Clone::clone);
            let color = [0.1, 0.9, 0.3, 1.0];
            let other =
                s.b.solid_layer(&main, "other", color, [40, 40], [0.0, 0.0])
                    .unwrap();
            s.set(&other, "enabled", Value::Bool(false));
            s.effect(&other, "test.shows", &pre);
        },
        false,
    ),
    (
        "a light's picture",
        |s| {
            let main = s.main.clone();
            let light = s.b.layer(&main, "light", "light", None).unwrap();
            s.set(&light, "light:type", Value::Enum("environment".into()));
            s.set(&light, "light:source", Value::PrimRef(s.pre.clone()));
            s.set(&light, "light:background_visible", Value::Bool(true));
        },
        true,
    ),
    (
        "an adjustment layer",
        |s| {
            s.set(&s.pre.clone(), "enabled", Value::Bool(true));
            s.set(&s.pre.clone(), "adjustment", Value::Bool(true));
        },
        true,
    ),
    (
        "expressions reading its values",
        |s| {
            let place = "thisComp.layer(\"pre\").transform.position[0] + \
                     comp(\"inner\").layer(\"dot\").transform.rotation / 2";
            s.b.expression(&s.top.clone(), "transform:rotation", place)
                .unwrap();
        },
        false,
    ),
    (
        "an expression reading its pixels",
        |s| {
            let pixels =
                "100 * thisComp.layer(\"pre\").sampleImage([24, 30], [4, 4], true, time)[0]";
            s.b.expression(&s.top.clone(), "transform:opacity", pixels)
                .unwrap();
        },
        true,
    ),
    (
        "a comp in a comp",
        |s| {
            let main = s.main.clone();
            let outer =
                s.b.comp("outer", 64, 64, FPS, Time::from_seconds(4.0))
                    .unwrap();
            s.b.layer(&outer, "main", "pre_comp", Some(&main)).unwrap();
            s.main = outer;
        },
        false,
    ),
];

struct Drawer {
    eval: AnimEvaluator,
    samples: Arc<ImageSamples>,
    renderer: Option<Renderer>,
}

impl Drawer {
    fn new(only_seen: bool) -> Self {
        let mut eval = AnimEvaluator::new(None);
        if only_seen {
            eval = eval.only_seen();
        }
        let samples = Arc::new(ImageSamples::new());
        eval.set_image_samples(Some(samples.clone()));
        let renderer = gpu().map(|gpu| {
            let mut renderer = Renderer::new(gpu);
            for (name, by_number) in [("test.shows", false), ("test.by_number", true)] {
                renderer.effects_mut().register(shows(name, by_number));
            }
            renderer
        });
        Self {
            eval,
            samples,
            renderer,
        }
    }

    /// The frame at two seconds, and its picture where there is a GPU.
    fn draw(&mut self, s: &Scene) -> (RenderComp, Vec<u8>) {
        let (stage, time) = (s.b.stage(), Time::from_seconds(2.0));
        let request = RenderRequest::default();
        let mut comp = self.eval.evaluate(stage, &s.main, time).unwrap();
        let Some(renderer) = &mut self.renderer else {
            return (comp, Vec::new());
        };
        for _ in 0..SAMPLE_ROUNDS {
            if !self.samples.has_requests() {
                break;
            }
            renderer
                .read_samples(&self.samples, &comp, &request, None)
                .unwrap();
            renderer.wait_samples(&self.samples).unwrap();
            comp = self.eval.evaluate(stage, &s.main, time).unwrap();
        }
        let mut frames = EvaluatorFrames {
            stage,
            evaluator: &mut self.eval,
        };
        let frame = renderer
            .render_frame_with(&comp, &request, Some(&mut frames))
            .unwrap();
        let picture = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        (comp, picture.data)
    }
}

/// Whether the pre-comp was left out of `comp`, wherever in it.
fn left_out(comp: &RenderComp) -> bool {
    comp.layers.iter().any(|l| {
        let gone = l.path.as_str() == PRE && (l.unseen || !l.active);
        gone || matches!(&l.content, bae_render::LayerContent::Comp(inner) if left_out(inner))
    })
}

/// Nothing that shows is another one.
fn same(what: &str, seen: &(RenderComp, Vec<u8>), whole: &(RenderComp, Vec<u8>)) {
    assert!(seen.1 == whole.1, "{what}: another picture");
    let layers = seen.0.layers.iter().zip(&whole.0.layers);
    for (a, b) in layers.filter(|(a, _)| !a.unseen) {
        let deeper = |l: &bae_render::RenderLayer| match &l.content {
            bae_render::LayerContent::Comp(inner) => left_out(inner),
            _ => false,
        };
        assert!(
            a.content_hash() == b.content_hash() || deeper(a),
            "{what}: {} is another one",
            a.path
        );
    }
}

#[test]
fn a_hidden_precomp_is_there_for_whoever_uses_it() {
    for (what, make, needed) in USES {
        let mut scene = Scene::new();
        make(&mut scene);
        let seen = Drawer::new(true).draw(&scene);
        same(what, &seen, &Drawer::new(false).draw(&scene));
        assert_eq!(left_out(&seen.0), !needed, "{what}");
        assert!(!left_out(&Drawer::new(false).draw(&scene).0) || *what == "another time");
        assert_eq!(seen.1.is_empty(), gpu().is_none(), "{what}");
    }
}

/// The very next frame after an edit is right, and what is not used any more is left out again.
#[test]
fn a_hidden_precomp_comes_and_goes_with_the_edit_that_says_so() {
    for (what, make, needed) in USES {
        // (Another comp is shown then, not another state of this one.)
        if *what == "a comp in a comp" {
            continue;
        }
        let mut scene = Scene::new();
        let mut seen = Drawer::new(true);
        assert!(left_out(&seen.draw(&scene).0));
        let mut edit = |scene: &mut Scene, change: &dyn Fn(&mut Scene), needed: bool| {
            let revision = scene.b.stage().revision();
            let _ = scene.b.stage().changes_since(revision);
            change(scene);
            let events: Vec<StageEvent> = scene
                .b
                .stage()
                .changes_since(revision)
                .unwrap()
                .cloned()
                .collect();
            for event in &events {
                seen.eval.invalidate(event);
                if let Some(renderer) = &mut seen.renderer {
                    renderer.invalidate(event);
                }
            }
            let next = seen.draw(scene);
            same(what, &next, &Drawer::new(false).draw(scene));
            assert_eq!(left_out(&next.0), !needed, "{what}");
        };
        edit(&mut scene, &|s| make(s), *needed);
        let pre = scene.pre.clone();
        edit(
            &mut scene,
            &|s| {
                s.set(&pre, "in_point", Value::Time(Time::ZERO));
                s.set(&pre, "enabled", Value::Bool(true));
            },
            *what != "another layer soloed",
        );
        edit(
            &mut scene,
            &|s| s.set(&pre, "in_point", Value::Time(Time::from_seconds(3.0))),
            false,
        );
    }
}

/// Render Settings ▸ Solo Switches: All Off shows what a solo hides.
#[test]
fn a_render_that_ignores_solos_has_what_they_hide() {
    let mut scene = Scene::new();
    scene.set(&scene.pre.clone(), "enabled", Value::Bool(true));
    scene.set(&scene.top.clone(), "solo", Value::Bool(true));
    let mut pictures = Vec::new();
    for only_seen in [true, false] {
        let mut drawer = Drawer::new(only_seen);
        drawer.eval.set_layer_switches(LayerSwitchUse {
            solo: false,
            ..LayerSwitchUse::BEST
        });
        pictures.push(drawer.draw(&scene));
    }
    assert!(!left_out(&pictures[0].0));
    same("solos ignored", &pictures[0], &pictures[1]);
}

/// An AE plug-in asks for any layer of the comp by its number: it gets the layer the first time,
/// and once that is known frames say from the start what they depend on.
#[test]
fn a_plug_in_that_looks_at_other_layers_finds_them() {
    let mut scene = Scene::new();
    scene.effect(&scene.top.clone(), "test.by_number", &scene.top.clone());
    let whole = Drawer::new(false).draw(&scene);
    let mut drawer = Drawer::new(true);
    let first = drawer.draw(&scene);
    assert!(left_out(&first.0));
    same("asked for by its number", &first, &whole);
    let found = bae_render::effect::lookers_found();
    bae_render::effect::looks_around_from_now("test.by_number");
    assert_eq!(bae_render::effect::lookers_found(), found + 1);
    let next = drawer.draw(&scene);
    assert!(!left_out(&next.0));
    same("known to look at others", &next, &whole);
}

/// The frame the viewer keeps while nothing is edited: what was left out of it is in it as soon
/// as an effect of the comp is known to look at other layers, whether that is found out while it
/// is used or said when the plug-in is found, long after the project was opened.
#[test]
fn a_kept_frame_is_made_again_for_a_plug_in_that_looks_at_other_layers() {
    let found = bae_render::effect::looks_around_from_now;
    let said = |name: &str| assert!(bae_render::effect::known_to_look_around(name));
    type Say<'a> = &'a dyn Fn(&str);
    let says: [(&str, Say<'_>); 2] = [("test.found_later", &found), ("test.said_later", &said)];
    for (name, say) in says {
        let mut scene = Scene::new();
        scene.effect(&scene.top.clone(), name, &scene.top.clone());
        let mut eval = bae_anim::Evaluator::new();
        let mut left_out = || {
            eval.set_only_seen(Some(bae_render::effect::only_seen(true)));
            let at = Time::from_seconds(2.0);
            let frame = eval.evaluate_comp_shared(scene.b.stage(), &scene.main, at);
            let left_out = |l: &bae_anim::EvaluatedLayer| matches!(&l.source, bae_anim::LayerSource::Comp { nested: Some(n), .. } if n.unseen);
            frame.unwrap().layers.iter().any(left_out)
        };
        assert!(left_out(), "{name}: nobody sees it");
        assert!(left_out(), "{name}: the kept frame");
        say(name);
        assert!(!left_out(), "{name}: it may be looked at now");
    }
}

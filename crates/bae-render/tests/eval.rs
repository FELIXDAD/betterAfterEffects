//! MockEvaluator against stages built through bae-model commands.

use bae_model::{FrameRate, PrimPath, Time, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::{
    AnimEvaluator, BlendMode, CompEvaluator, LayerContent, MockEvaluator, TrackMatteMode,
};
use glam::DVec2;

const S: i64 = Time::FLICKS_PER_SECOND;

fn t(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

fn evaluators() -> Vec<(&'static str, Box<dyn CompEvaluator>)> {
    vec![
        ("mock", Box::new(MockEvaluator::new(None))),
        ("bae-anim", Box::new(AnimEvaluator::new(None))),
    ]
}

#[test]
fn evaluates_solids_transforms_keyframes_and_layer_time() {
    for (name, mut eval) in evaluators() {
        eprintln!("evaluator: {name}");
        solids_transforms_keyframes(eval.as_mut());
    }
}

#[test]
fn evaluates_precomps_parents_and_track_mattes() {
    for (name, mut eval) in evaluators() {
        eprintln!("evaluator: {name}");
        precomps_parents_mattes(eval.as_mut());
    }
}

fn solids_transforms_keyframes(eval: &mut dyn CompEvaluator) {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp(
            "main",
            400,
            300,
            FrameRate::FPS_30,
            Time::from_flicks(4 * S),
        )
        .unwrap();
    b.set(&comp, "bg_color", Value::Color([0.1, 0.2, 0.3, 1.0]))
        .unwrap();
    let a = b
        .solid_layer(&comp, "a", [1.0, 0.0, 0.0, 1.0], [100, 100], [150.0, 100.0])
        .unwrap();
    b.set(&a, "start_time", Value::Time(t(0.5))).unwrap();
    b.set(&a, "blend_mode", Value::Enum("multiply".into()))
        .unwrap();
    // Opacity 0 → 100 % over the first second of *layer* time.
    b.key(&a, "transform:opacity", Time::ZERO, Value::Float(0.0))
        .unwrap();
    b.key(&a, "transform:opacity", t(1.0), Value::Float(100.0))
        .unwrap();
    b.set(&a, "transform:rotation", Value::Float(90.0)).unwrap();

    let stage = b.into_stage();
    let rc = eval.evaluate(&stage, &comp, t(1.0)).unwrap();
    assert_eq!((rc.width, rc.height), (400, 300));
    assert_eq!(rc.background, [0.1, 0.2, 0.3, 1.0]);
    assert_eq!(rc.layers.len(), 1);
    let l = &rc.layers[0];
    assert_eq!(l.time, t(0.5), "layer time = comp time − start_time");
    assert!((l.opacity - 0.5).abs() < 1e-6);
    assert_eq!(l.blend_mode, BlendMode::Multiply);
    assert!(l.active && l.visible);
    assert!(matches!(
        l.content,
        LayerContent::Solid {
            width: 100,
            height: 100,
            ..
        }
    ));
    // Anchor (50, 50) lands on position (200, 150); rotation is clockwise.
    let c = l.transform.transform_point2(DVec2::new(50.0, 50.0));
    assert!((c - DVec2::new(200.0, 150.0)).length() < 1e-9);
    let right = l.transform.transform_point2(DVec2::new(100.0, 50.0));
    assert!(
        (right - DVec2::new(200.0, 200.0)).length() < 1e-9,
        "{right}"
    );

    // Outside the comp duration the layer is inactive (out_point = duration).
    let rc = eval.evaluate(&stage, &comp, t(4.0)).unwrap();
    assert!(!rc.layers[0].active);
}

/// An effect that reads its own layer at another time gets it before its in point and
/// after its out point too (AE 26.2.1: S_Retime, S_Trails on a trimmed clip). The comp
/// does not show it there, and no other layer is in it.
#[test]
fn a_layer_goes_on_past_its_points_for_its_own_effects() {
    let mut b = SceneBuilder::new();
    let length = Time::from_flicks(4 * S);
    let comp = b.comp("main", 40, 30, FrameRate::FPS_30, length).unwrap();
    let [own, other] = ["own", "other"].map(|name| {
        let l = b
            .solid_layer(&comp, name, [1.0, 0.0, 0.0, 1.0], [10, 10], [5.0, 5.0])
            .unwrap();
        b.set(&l, "in_point", Value::Time(t(1.0))).unwrap();
        b.set(&l, "out_point", Value::Time(t(2.0))).unwrap();
        l
    });
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let there = |rc: &bae_render::RenderComp, layer: &PrimPath| {
        let l = rc.layers.iter().find(|l| l.path == *layer).unwrap();
        let drawn = matches!(l.content, LayerContent::Solid { .. });
        assert_eq!(l.active, drawn);
        drawn
    };
    for (at, shows) in [(0.5, false), (1.5, true), (2.0, false), (3.5, false)] {
        let read = eval.evaluate_beyond(&stage, &comp, t(at), &own).unwrap();
        assert!(there(&read, &own), "at {at}");
        assert!(!there(&read, &other), "at {at}");
        let shown = eval.evaluate(&stage, &comp, t(at)).unwrap();
        for layer in [&own, &other] {
            assert_eq!(there(&shown, layer), shows, "at {at}");
        }
    }
}

fn precomps_parents_mattes(eval: &mut dyn CompEvaluator) {
    let mut b = SceneBuilder::new();
    let inner = b
        .comp(
            "inner",
            200,
            200,
            FrameRate::FPS_30,
            Time::from_flicks(10 * S),
        )
        .unwrap();
    let dot = b
        .solid_layer(&inner, "dot", [0.0, 1.0, 0.0, 1.0], [20, 20], [0.0, 0.0])
        .unwrap();
    b.key(
        &dot,
        "transform:position",
        Time::ZERO,
        Value::Vec3([10.0, 10.0, 0.0]),
    )
    .unwrap();
    b.key(
        &dot,
        "transform:position",
        t(2.0),
        Value::Vec3([110.0, 10.0, 0.0]),
    )
    .unwrap();

    let comp = b
        .comp(
            "main",
            640,
            360,
            FrameRate::FPS_30,
            Time::from_flicks(10 * S),
        )
        .unwrap();
    let matte = b
        .solid_layer(&comp, "matte", [1.0, 1.0, 1.0, 1.0], [100, 100], [0.0, 0.0])
        .unwrap();
    b.set(&matte, "enabled", Value::Bool(false)).unwrap();
    let pre = b.layer(&comp, "pre", "pre_comp", Some(&inner)).unwrap();
    b.set(&pre, "start_time", Value::Time(t(1.0))).unwrap();
    b.set(&pre, "track_matte", Value::Enum("luma_inverted".into()))
        .unwrap();
    b.set(&pre, "track_matte_layer", Value::PrimRef(matte.clone()))
        .unwrap();
    b.set(&pre, "transform:position", Value::Vec3([100.0, 50.0, 0.0]))
        .unwrap();
    let child = b
        .solid_layer(&comp, "child", [0.0, 0.0, 1.0, 1.0], [10, 10], [0.0, 0.0])
        .unwrap();
    b.set(&child, "parent", Value::PrimRef(pre.clone()))
        .unwrap();

    let stage = b.into_stage();
    let rc = eval.evaluate(&stage, &comp, t(2.0)).unwrap();
    let names: Vec<_> = rc.layers.iter().map(|l| l.path.name().to_owned()).collect();
    assert_eq!(
        names,
        ["matte", "pre", "child"],
        "first child is the top layer"
    );

    assert!(!rc.layers[0].visible);
    let tm = rc.layers[1].track_matte.expect("matte");
    assert_eq!(
        (tm.layer, tm.mode),
        (0, TrackMatteMode::LumaInverted),
        "the matte layer"
    );

    let LayerContent::Comp(nested) = &rc.layers[1].content else {
        panic!("pre-comp content")
    };
    assert_eq!(
        nested.time,
        t(1.0),
        "nested comp is evaluated at layer time"
    );
    let dot = &nested.layers[0];
    // Halfway between the keyframes: position (60, 10), anchor (10, 10).
    let p = dot.transform.transform_point2(DVec2::new(10.0, 10.0));
    assert!((p - DVec2::new(60.0, 10.0)).length() < 1e-6, "{p}");

    // The child follows its parent's transform: parent translates by (100, 50).
    let c = rc.layers[2]
        .transform
        .transform_point2(DVec2::new(5.0, 5.0));
    assert!((c - DVec2::new(105.0, 55.0)).length() < 1e-9, "{c}");

    let deps = rc.dependencies();
    assert!(
        deps.iter()
            .any(|d| d.path == PrimPath::new("/comps/inner").unwrap() && d.time == t(1.0))
    );
}

/// A text layer's More Options > Fill & Stroke and Inter-Character Blending
/// change how its glyphs are drawn: its content hash follows them, so a
/// cached drawing is not reused.
#[test]
fn text_fill_and_stroke_order_changes_the_content_hash() {
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("main", 200, 100, FrameRate::FPS_30, Time::from_flicks(S))
        .unwrap();
    let text = b.layer(&comp, "text", "text", None).unwrap();
    b.set(
        &text,
        "text:source",
        Value::TextDocument(Box::new(bae_model::TextDocument::new(
            "Hi", "ArialMT", 40.0,
        ))),
    )
    .unwrap();
    // A fresh evaluator each time (the app invalidates the compiled layer).
    let hash = |b: &SceneBuilder| {
        let frame = AnimEvaluator::new(None)
            .evaluate(b.stage(), &comp, Time::ZERO)
            .unwrap();
        match &frame.layers[0].content {
            LayerContent::Custom(c) => c.hash,
            other => panic!("{other:?}"),
        }
    };
    let per_character = hash(&b);
    b.set(
        &text,
        "text:fill_and_stroke",
        Value::Enum("all_strokes_over_all_fills".into()),
    )
    .unwrap();
    let strokes_over = hash(&b);
    assert_ne!(strokes_over, per_character);
    b.set(
        &text,
        "text:character_blend",
        Value::Enum("multiply".into()),
    )
    .unwrap();
    assert_ne!(hash(&b), strokes_over);
}

/// Plug-ins are told a control's whole keyframes (its eases too, for its
/// value between them) and only expressions that run.
#[test]
fn parameter_keys_carry_whole_keyframes_and_running_expressions() {
    use bae_model::{Ease, Interpolation, Keyframe};
    use bae_render::graph::CompFrames;
    let mut b = SceneBuilder::new();
    let comp = b
        .comp(
            "main",
            100,
            100,
            FrameRate::FPS_30,
            Time::from_flicks(4 * S),
        )
        .unwrap();
    let layer = b
        .solid_layer(&comp, "a", [1.0; 4], [10, 10], [50.0, 50.0])
        .unwrap();
    b.prim(&format!("{}/effects", layer.as_str()), "Folder")
        .unwrap();
    let fx = b
        .prim(&format!("{}/effects/fx", layer.as_str()), "Effect")
        .unwrap();
    b.set(&fx, "match_name", Value::String("test.fx".into()))
        .unwrap();
    let mut eased = Keyframe::linear(Value::Float(2.0));
    eased.interp_in = Interpolation::Bezier;
    eased.ease_in = vec![Ease {
        speed: 0.0,
        influence: 75.0,
    }];
    b.key(&fx, "param:0001", Time::ZERO, Value::Float(1.0))
        .unwrap();
    b.key_with(&fx, "param:0001", t(1.0), eased.clone())
        .unwrap();
    b.set(&fx, "param:0002", Value::Float(5.0)).unwrap();
    b.disabled_expression(&fx, "param:0002", "value * 2")
        .unwrap();
    b.set(&fx, "param:0003", Value::Float(5.0)).unwrap();
    b.expression(&fx, "param:0003", "time").unwrap();
    let stage = b.into_stage();
    let mut eval = MockEvaluator::new(None);
    let frames = bae_render::eval::EvaluatorFrames {
        stage: &stage,
        evaluator: &mut eval,
    };
    let keys = frames.parameter_keys(&fx, &[]);
    let ids: Vec<u32> = keys.iter().map(|k| k.id).collect();
    assert_eq!(ids, [1, 3]);
    assert_eq!(keys[0].keys[1].time, t(1.0));
    assert_eq!(keys[0].keys[1].keyframe, eased);
    assert!(!keys[0].spatial && keys[0].expression.is_none());
    assert_eq!(keys[1].expression.as_deref(), Some("time"));
}

/// A comp of `count` solids that move; the first is over after a second, and reads the last by an
/// effect.
fn over_after_a_second(count: usize) -> (bae_model::Stage, PrimPath, Vec<PrimPath>) {
    let mut b = SceneBuilder::new();
    let long = Time::from_flicks(4 * S);
    let comp = b.comp("main", 400, 300, FrameRate::FPS_30, long).unwrap();
    let mut layers = Vec::new();
    for i in 0..count {
        let name = format!("s{i}");
        let at = [i as f64 % 400.0, 50.0];
        let layer = b
            .solid_layer(&comp, &name, [1.0, 0.0, 0.0, 1.0], [20, 20], at)
            .unwrap();
        for (time, x) in [(0.0, 10.0), (4.0, 300.0)] {
            let to = Value::Vec3([x, i as f64, 0.0]);
            b.key(&layer, "transform:position", t(time), to).unwrap();
        }
        layers.push(layer);
    }
    b.set(&layers[0], "out_point", Value::Time(t(1.0))).unwrap();
    b.prim(&format!("{}/effects", layers[0]), "Folder").unwrap();
    let effect = b
        .prim(&format!("{}/effects/matte", layers[0]), "Effect")
        .unwrap();
    let last = Value::PrimRef(layers[count - 1].clone());
    b.set(&effect, "param:0001", last).unwrap();
    (b.into_stage(), comp, layers)
}

/// What an effect reads of a layer outside its in and out points is that layer as the whole comp
/// has it, with those it needs; the others only keep their places.
#[test]
fn only_the_layer_that_goes_on_is_converted() {
    let (stage, comp, layers) = over_after_a_second(4);
    let mut eval = AnimEvaluator::new(None);
    let whole = eval.evaluate(&stage, &comp, t(2.0)).unwrap();
    let beyond = eval
        .evaluate_beyond(&stage, &comp, t(2.0), &layers[0])
        .unwrap();
    let find = |of: &bae_render::RenderComp, path: &PrimPath| {
        let place = of.layers.iter().position(|l| l.path == *path);
        (place, of.layers[place.unwrap()].clone())
    };
    let (place, layer) = find(&beyond, &layers[0]);
    let (was_at, was) = find(&whole, &layers[0]);
    assert_eq!((place, layer.active, was.active), (was_at, true, false));
    assert_eq!(layer.transform, was.transform);
    let drawn = |l: &bae_render::RenderLayer| !matches!(l.content, LayerContent::None);
    let there = layers.iter().map(|l| drawn(&find(&beyond, l).1));
    assert_eq!(there.collect::<Vec<_>>(), [true, false, false, true]);
    // The frame after it is whole again, but for the layer that is over.
    let next = eval.evaluate(&stage, &comp, t(2.1)).unwrap();
    let there = layers.iter().map(|l| drawn(&find(&next, l).1));
    assert_eq!(there.collect::<Vec<_>>(), [false, true, true, true]);
}

/// What an effect is told of the other layers while the user works with it is so, though they
/// are not drawn.
#[test]
fn the_layers_around_one_are_told_of_without_pictures() {
    let mut b = SceneBuilder::new();
    let long = Time::from_flicks(4 * S);
    let comp = b.comp("main", 400, 300, FrameRate::FPS_30, long).unwrap();
    let [own, other] = ["own", "other"].map(|name| {
        let at = [30.0, 40.0];
        b.solid_layer(&comp, name, [1.0; 4], [20, 20], at).unwrap()
    });
    b.set(&other, "blend_mode", Value::Enum("dancing_dissolve".into()))
        .unwrap();
    b.set(&other, "in_point", Value::Time(t(0.5))).unwrap();
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let whole = eval.evaluate(&stage, &comp, t(1.0)).unwrap();
    let around = eval.evaluate_around(&stage, &comp, t(1.0), &own).unwrap();
    let find = |of: &bae_render::RenderComp| {
        let mut all = of.layers.iter();
        all.find(|l| l.path == other).unwrap().clone()
    };
    let (told, is) = (find(&around), find(&whole));
    assert_eq!((told.blend_mode, told.in_point), (is.blend_mode, t(0.5)));
    assert_eq!(told.blend_mode, bae_render::BlendMode::DancingDissolve);
    assert_eq!(told.transform, is.transform);
    assert!(!told.active && matches!(told.content, LayerContent::None));
    // Only then.
    let read = eval.evaluate_beyond(&stage, &comp, t(1.0), &own).unwrap();
    assert_eq!(find(&read).blend_mode, bae_render::BlendMode::Normal);
}

/// Before its effects an adjustment layer is what is below it: that is converted with it.
#[test]
fn what_is_below_an_adjustment_layer_goes_on_with_it() {
    let mut b = SceneBuilder::new();
    let long = Time::from_flicks(4 * S);
    let comp = b.comp("main", 400, 300, FrameRate::FPS_30, long).unwrap();
    let mut layers = Vec::new();
    for name in ["a", "b", "c", "d"] {
        let at = [0.0, 0.0];
        let layer = b.solid_layer(&comp, name, [1.0; 4], [20, 20], at).unwrap();
        layers.push(layer);
    }
    let own = &layers[1];
    b.set(own, "adjustment_layer", Value::Bool(true)).unwrap();
    let mut eval = AnimEvaluator::new(None);
    let stage = b.into_stage();
    let beyond = eval.evaluate_beyond(&stage, &comp, t(1.0), own).unwrap();
    let place = beyond.layers.iter().position(|l| l.path == *own).unwrap();
    assert!(beyond.layers[place].adjustment && (1..3).contains(&place));
    for (i, layer) in beyond.layers.iter().enumerate() {
        let drawn = !matches!(layer.content, LayerContent::None);
        assert_eq!((layer.active, drawn), (i >= place, i >= place), "layer {i}");
    }
}

/// How long it takes in a comp of 1000 layers: `cargo test --release -p bae-render --test eval
/// beyond_costs -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn beyond_costs() {
    let (stage, comp, layers) = over_after_a_second(1000);
    let mut eval = AnimEvaluator::new(None);
    let (mut frame, mut beyond) = (Vec::new(), Vec::new());
    let ms = |from: std::time::Instant| from.elapsed().as_secs_f64() * 1000.0;
    for i in 0..60 {
        let time = t(1.5 + f64::from(i) / 30.0);
        let start = std::time::Instant::now();
        eval.evaluate(&stage, &comp, time).unwrap();
        frame.push(ms(start));
        let start = std::time::Instant::now();
        eval.evaluate_beyond(&stage, &comp, time, &layers[0])
            .unwrap();
        beyond.push(ms(start));
    }
    for (name, times) in [("frame", &mut frame), ("beyond", &mut beyond)] {
        times.sort_by(f64::total_cmp);
        println!("{name}: median {:.3} ms", times[times.len() / 2]);
    }
}

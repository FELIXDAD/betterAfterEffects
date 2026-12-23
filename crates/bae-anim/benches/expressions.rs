//! Expression-heavy comp: how long one frame's expressions take to evaluate
//! (`cargo bench -p bae-anim --bench expressions`), compiled to Rust and all
//! in JavaScript (QuickJS). Every layer has six expression properties: three
//! simple ones (`wiggle`, `loopOut`, `linear`) and a rig's three (a
//! cross-layer reference, statements with `Math`, another layer's
//! `valueAtTime`); a third set reads a control layer's unanimated values
//! (computed once). `BAE_BENCH_LAYERS` (default 100), `BAE_BENCH_FRAMES`
//! (default 300 = 10 s); `BAE_BENCH_EXPR` times that one expression on every
//! layer's rotation instead.

use std::time::{Duration, Instant};

use bae_anim::Evaluator;
use bae_model::{
    AttrSpec, AuthorId, Expression, FrameRate, Keyframe, Op, PrimPath, PrimType, Stage,
    TextDocument, Time, Value,
};

const MAIN: &str = "/comps/main";

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Set {
    Fast,
    Js,
    Mixed,
    Controls,
    /// Text layers: a counter on Source Text and an Expression Selector.
    Text,
    /// No expressions: the rest of a frame's evaluation.
    None,
    /// `BAE_BENCH_EXPR` on every layer's rotation.
    Custom,
}

fn build(layers: usize, set: Set) -> Stage {
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:bench").unwrap(), "build", |tx| {
            let mut prim = |path: &str, t: PrimType| {
                tx.apply(Op::CreatePrim {
                    path: p(path),
                    specifier: Default::default(),
                    prim_type: Some(t),
                    index: None,
                })
            };
            prim("/comps", PrimType::FOLDER)?;
            prim(MAIN, PrimType::COMP)?;
            prim(&format!("{MAIN}/layers"), PrimType::FOLDER)?;
            let mut names = vec!["Ctrl".to_owned()];
            names.extend((1..layers).map(|i| format!("L{i}")));
            for name in &names {
                prim(&format!("{MAIN}/layers/{name}"), PrimType::LAYER)?;
            }
            if set == Set::Text {
                for name in &names[1..] {
                    let a = format!("{MAIN}/layers/{name}/animators");
                    prim(&a, PrimType::FOLDER)?;
                    prim(&format!("{a}/a1"), PrimType::TEXT_ANIMATOR)?;
                    prim(&format!("{a}/a1/expression_1"), PrimType::TEXT_SELECTOR)?;
                }
            }
            let mut set_attr = |path: &str, attr: &str, spec: AttrSpec| {
                tx.apply(Op::SetAttr {
                    path: p(path),
                    attr: attr.into(),
                    spec: Some(spec),
                })
            };
            set_attr(MAIN, "name", AttrSpec::with_value(Value::String("Main".into())))?;
            set_attr(MAIN, "width", AttrSpec::with_value(Value::Float(1920.0)))?;
            set_attr(MAIN, "height", AttrSpec::with_value(Value::Float(1080.0)))?;
            set_attr(
                MAIN,
                "frame_rate",
                AttrSpec::with_value(Value::FrameRate(FrameRate { num: 30, den: 1 })),
            )?;
            set_attr(
                MAIN,
                "duration",
                AttrSpec::with_value(Value::Time(Time::from_seconds(10.0))),
            )?;
            let expr = |v: Value, src: &str| AttrSpec {
                value: Some(v),
                expression: Some(Expression::new(src)),
                ..Default::default()
            };
            for (i, name) in names.iter().enumerate() {
                let l = format!("{MAIN}/layers/{name}");
                set_attr(&l, "kind", AttrSpec::with_value(Value::Enum("null".into())))?;
                set_attr(&l, "name", AttrSpec::with_value(Value::String(name.clone())))?;
                let mut rotation = AttrSpec::default();
                rotation
                    .keyframes
                    .insert(Time::ZERO, Keyframe::linear(Value::Float(0.0)));
                rotation
                    .keyframes
                    .insert(Time::from_seconds(1.0), Keyframe::linear(Value::Float(360.0)));
                if i == 0 {
                    set_attr(&l, "transform:rotation", rotation)?;
                    continue;
                }
                let previous = &names[i - 1];
                if set == Set::Text {
                    set_attr(&l, "kind", AttrSpec::with_value(Value::Enum("text".into())))?;
                    set_attr(
                        &l,
                        "text:source",
                        expr(
                            Value::TextDocument(Box::new(TextDocument::new("0", "Arial", 40.0))),
                            "\"Score: \" + (time * 123.4 + index).toFixed(1) + \" pts\"",
                        ),
                    )?;
                    let a = format!("{l}/animators/a1");
                    set_attr(
                        &a,
                        "animator:position",
                        AttrSpec::with_value(Value::Vec3([0.0, 10.0, 0.0])),
                    )?;
                    let ex = format!("{a}/expression_1");
                    set_attr(
                        &ex,
                        "selector_type",
                        AttrSpec::with_value(Value::Enum("expression".into())),
                    )?;
                    set_attr(
                        &ex,
                        "amount",
                        expr(
                            Value::Float(100.0),
                            "Math.sin(time * 4 + textIndex / textTotal * 6) * 50 + 50",
                        ),
                    )?;
                    continue;
                }
                if set == Set::None {
                    set_attr(&l, "transform:rotation", rotation)?;
                    continue;
                }
                if set == Set::Custom {
                    let src = std::env::var("BAE_BENCH_EXPR").unwrap_or_default();
                    rotation.expression = Some(Expression::new(&src));
                    set_attr(&l, "transform:rotation", rotation)?;
                    continue;
                }
                if set == Set::Controls {
                    set_attr(
                        &l,
                        "transform:position",
                        expr(
                            Value::Vec3([0.0, 0.0, 0.0]),
                            "var c = thisComp.layer(\"Ctrl\").transform;\n[c.scale[0] * index, c.opacity * 5, 0]",
                        ),
                    )?;
                    set_attr(
                        &l,
                        "transform:scale",
                        expr(
                            Value::Vec3([100.0, 100.0, 100.0]),
                            "var s = thisComp.layer(\"Ctrl\").transform.scale; s / 2 + [index, 0, 0]",
                        ),
                    )?;
                    set_attr(
                        &l,
                        "transform:opacity",
                        expr(
                            Value::Float(100.0),
                            "clamp(thisComp.layer(\"Ctrl\").transform.opacity - index / 10, 0, 100)",
                        ),
                    )?;
                    continue;
                }
                if set != Set::Js {
                    set_attr(
                        &l,
                        "transform:position",
                        expr(Value::Vec3([960.0, 540.0, 0.0]), "wiggle(2, 50)"),
                    )?;
                    rotation.expression = Some(Expression::new("loopOut(\"cycle\")"));
                    set_attr(&l, "transform:rotation", rotation)?;
                    set_attr(
                        &l,
                        "transform:opacity",
                        expr(Value::Float(100.0), "linear(time, 0, 2, 0, 100)"),
                    )?;
                }
                if set != Set::Fast {
                    set_attr(
                        &l,
                        "transform:scale",
                        expr(
                            Value::Vec3([100.0, 100.0, 100.0]),
                            &format!("thisComp.layer(\"{previous}\").transform.scale"),
                        ),
                    )?;
                    set_attr(
                        &l,
                        "transform:anchor_point",
                        expr(
                            Value::Vec3([0.0, 0.0, 0.0]),
                            "var t = time * 2 + index;\n[Math.sin(t) * 100, Math.cos(t) * 100, 0]",
                        ),
                    )?;
                    set_attr(
                        &l,
                        "transform:orientation",
                        expr(
                            Value::Vec3([0.0, 0.0, 0.0]),
                            "var r = thisComp.layer(\"Ctrl\").transform.rotation.valueAtTime(time - index / 30);\n[0, 0, r]",
                        ),
                    )?;
                }
            }
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    stage
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn main() {
    let env = |k: &str, d: usize| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let layers = env("BAE_BENCH_LAYERS", 100);
    let frames = env("BAE_BENCH_FRAMES", 300);
    let custom = std::env::var("BAE_BENCH_EXPR").ok();
    let sets = match &custom {
        Some(src) => vec![(src.as_str(), Set::Custom, 1)],
        None => vec![
            ("simple (wiggle, loopOut, linear)", Set::Fast, 3),
            ("rig (layer refs, var + Math, valueAtTime)", Set::Js, 3),
            ("mixed", Set::Mixed, 6),
            ("controls (unanimated control layer)", Set::Controls, 3),
            ("text (counter, Expression Selector)", Set::Text, 2),
            ("no expressions (the rest of the frame)", Set::None, 0),
        ],
    };
    for (name, set, per_layer) in sets {
        let stage = build(layers, set);
        let comp = p(MAIN);
        for (mode, compiled) in [("JavaScript", false), ("compiled", true)] {
            bae_anim::set_compiled_expressions(compiled);
            let mut ev = Evaluator::new();
            let t = Instant::now();
            let first = ev.evaluate_comp(&stage, &comp, Time::ZERO).unwrap();
            assert!(first.errors.is_empty(), "{:?}", first.errors);
            let first = t.elapsed();
            let mut times: Vec<f64> = (1..=frames)
                .map(|f| {
                    let t = Instant::now();
                    ev.evaluate_comp(&stage, &comp, Time::from_seconds(f as f64 / 30.0))
                        .unwrap();
                    ms(t.elapsed())
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let exprs = (layers - 1) * per_layer;
            let p50 = times[times.len() / 2];
            println!(
                "{name}, {mode}: {exprs} expressions, first frame {:.1} ms, then p50 {p50:.3} ms p95 {:.3} ms per frame ({:.2} µs per expression)",
                ms(first),
                times[times.len() * 95 / 100],
                p50 * 1e3 / exprs.max(1) as f64,
            );
        }
    }
}

//! Expressions through the public API.

use bae_anim::{Evaluator, LayerSource, evaluate_attribute, evaluate_comp};
use bae_model::{
    AttrSpec, AuthorId, Expression, Keyframe, Op, PrimPath, PrimType, Stage, TextDocument, Time,
    Transaction, Value,
};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn secs(s: f64) -> Time {
    Time::from_seconds(s)
}

struct B<'a, 'b>(&'a mut Transaction<'b>);

impl B<'_, '_> {
    fn prim(&mut self, path: &str, t: PrimType) -> &mut Self {
        self.0
            .apply(Op::CreatePrim {
                path: p(path),
                specifier: Default::default(),
                prim_type: Some(t),
                index: None,
            })
            .unwrap();
        self
    }
    fn spec(&mut self, path: &str, attr: &str, spec: AttrSpec) -> &mut Self {
        self.0
            .apply(Op::SetAttr {
                path: p(path),
                attr: attr.into(),
                spec: Some(spec),
            })
            .unwrap();
        self
    }
    fn set(&mut self, path: &str, attr: &str, v: impl Into<Value>) -> &mut Self {
        self.spec(path, attr, AttrSpec::with_value(v.into()))
    }
    /// Static value plus expression.
    fn expr(&mut self, path: &str, attr: &str, v: impl Into<Value>, src: &str) -> &mut Self {
        self.spec(
            path,
            attr,
            AttrSpec {
                value: Some(v.into()),
                expression: Some(Expression::new(src)),
                ..Default::default()
            },
        )
    }
    fn layer(&mut self, comp: &str, name: &str, kind: &str) -> String {
        let path = format!("{comp}/layers/{name}");
        self.prim(&path, PrimType::LAYER)
            .set(&path, "kind", Value::Enum(kind.into()))
            .set(&path, "name", name);
        path
    }
    fn comp(&mut self, path: &str, name: &str) -> &mut Self {
        self.prim(path, PrimType::COMP)
            .set(path, "name", name)
            .set(path, "duration", Value::Time(secs(10.0)))
            .prim(&format!("{path}/layers"), PrimType::FOLDER)
    }
}

fn stage(f: impl FnOnce(&mut B<'_, '_>)) -> Stage {
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
            let mut b = B(tx);
            b.prim("/comps", PrimType::FOLDER)
                .comp("/comps/main", "Main");
            f(&mut b);
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    stage
}

const MAIN: &str = "/comps/main";

fn eval(s: &Stage, t: f64) -> bae_anim::EvaluatedComp {
    evaluate_comp(s, &p(MAIN), secs(t)).unwrap()
}

#[test]
fn localized_pick_whip_lookups_read_the_same_property() {
    let s = stage(|b| {
        let target = b.layer(MAIN, "target", "null");
        b.set(&target, "transform:rotation", 31.0);
        let source = b.layer(MAIN, "source", "null");
        b.expr(&source, "transform:rotation", 0.0,
            r#"var peer = thisComp.layer("target");
               peer("Transform")("Rotation") + peer("变换")("旋转") + (peer.name === "target" ? 1 : 0)"#);
    });
    let comp = eval(&s, 0.0);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    assert!(comp.layers.iter().any(|l| l.transform.rotation.z == 63.0));
}

#[test]
fn vector_and_interpolation_examples() {
    let samples = [
        ("add([4,5],[1,2,3])[2]", 3.0),
        ("sub(5,[2,3])[1]", -3.0),
        ("mul([2,3],4)[1]", 12.0),
        ("div([2,3],4)[1]", 0.75),
        ("clamp([1,2],[0],[3,4])[1]", 2.0),
        ("dot([1,2],[3,4,5])", 11.0),
        ("cross([1,2],[3,4])[0]", 0.0),
        ("length([1,2],[4,6])", 5.0),
        ("normalize([3,4])[0]", 0.6),
        ("lookAt([0,0,0],[1,1,1])[2]", 30.0),
        ("linear(0.4,1,0,10,20)", 14.0),
        ("ease(.25,0,1)", 0.15625),
        ("easeIn(.25,0,1)", 0.109375),
        ("easeOut(.25,0,1)", 0.296875),
    ];
    let s = stage(|b| {
        for (i, (source, _)) in samples.iter().enumerate() {
            let layer = b.layer(MAIN, &format!("case{i}"), "null");
            b.expr(&layer, "transform:rotation", 0.0, source);
        }
    });
    let comp = eval(&s, 0.0);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    for (layer, (source, want)) in comp.layers.iter().zip(samples) {
        assert!(
            (layer.transform.rotation.z - want).abs() < 1e-8,
            "{source}: {}",
            layer.transform.rotation.z
        );
    }
}

#[test]
fn vector_arithmetic_on_2d_position() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.expr(
            &l,
            "transform:position",
            [100.0, 200.0, 0.0],
            "value + [10, 20]",
        )
        .expr(&l, "transform:rotation", 0.0, "time * 90")
        .expr(&l, "transform:scale", [100.0, 100.0, 100.0], "value * 2");
    });
    let ec = eval(&s, 0.5);
    let t = &ec.layers[0].transform;
    assert_eq!(t.position.to_array(), [110.0, 220.0, 0.0]);
    assert_eq!(t.rotation.z, 45.0);
    // 2D layer: scale is [x, y] in expressions; z keeps its value.
    assert_eq!(t.scale.to_array(), [200.0, 200.0, 100.0]);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
}

/// AE's `hasParent ? parent.… : …` idiom works on a layer without a parent.
#[test]
fn parent_is_read_only_when_used() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.expr(
            &l,
            "transform:position",
            [0.0, 0.0, 0.0],
            "var p = [12, 34]; hasParent ? parent.fromWorld(p) : p",
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(
        ec.layers[0].transform.position.to_array(),
        [12.0, 34.0, 0.0]
    );
}

#[test]
fn cross_layer_reads_and_dependencies() {
    let s = stage(|b| {
        let a = b.layer(MAIN, "leader", "null");
        let f = b.layer(MAIN, "follower", "null");
        b.expr(&a, "transform:rotation", 0.0, "time * 10")
            .expr(
                &f,
                "transform:rotation",
                0.0,
                r#"thisComp.layer("leader").transform.rotation * 2"#,
            )
            .expr(
                &f,
                "transform:opacity",
                100.0,
                "thisComp.layer(1).rotation.value + index",
            );
    });
    let ec = eval(&s, 2.0);
    assert_eq!(ec.layers[1].transform.rotation.z, 40.0);
    assert_eq!(ec.layers[1].transform.opacity, 22.0);
    assert_eq!(
        ec.layers[1].depends_on,
        vec![p("/comps/main/layers/leader")]
    );
    assert!(ec.layers[0].depends_on.is_empty());
}

#[test]
fn errors_fall_back_to_the_pre_expression_value() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.expr(&l, "transform:rotation", 15.0, "value +")
            .expr(
                &l,
                "transform:opacity",
                50.0,
                "thisComp.layer(\"nope\").opacity",
            )
            .expr(
                &l,
                "transform:position",
                [1.0, 2.0, 0.0],
                "[value[0], value[1], value[2] + 1]",
            );
    });
    let ec = eval(&s, 0.0);
    let t = &ec.layers[0].transform;
    assert_eq!(t.rotation.z, 15.0);
    assert_eq!(t.opacity, 50.0);
    assert_eq!(t.position.to_array(), [1.0, 2.0, 0.0]);
    assert_eq!(ec.errors.len(), 3, "{:#?}", ec.errors);
    let msg = |attr: &str| {
        ec.errors
            .iter()
            .find(|e| e.attr == attr)
            .map(|e| e.message.clone())
            .unwrap()
    };
    assert!(
        msg("transform:rotation").contains("SyntaxError"),
        "{}",
        msg("transform:rotation")
    );
    assert!(
        msg("transform:opacity").contains("does not exist"),
        "{}",
        msg("transform:opacity")
    );
    // AE's message for value[2] on a 2D position.
    assert!(
        msg("transform:position").contains("Undefined value"),
        "{}",
        msg("transform:position")
    );
}

/// A rotation expression in a project of `engine`: (value, error message, line).
fn engine_expression(engine: &str, source: &str) -> (f64, Option<(String, Option<u32>)>) {
    let s = stage(|b| {
        b.prim("/project", PrimType::PROJECT).set(
            "/project",
            "expression_engine",
            Value::Enum(engine.into()),
        );
        let l = b.layer(MAIN, "a", "null");
        b.expr(&l, "transform:rotation", 0.0, source);
    });
    let comp = eval(&s, 0.0);
    let error = comp.errors.first().map(|e| (e.message.clone(), e.line));
    (comp.layers[0].transform.rotation.z, error)
}

#[test]
fn extendscript_projects_reject_later_syntax_as_ae_does() {
    // AE 26.2.1's ExtendScript engine (the JavaScript engine runs them all).
    for (source, message, line) in [
        ("const a = 5; a", "a redeclared", 1),
        ("let a = 5; a", "Expected: ;", 1),
        ("var f = (x) => x * 2; f(3)", "> does not have a value", 1),
        ("var f = x => x + 1; f(3)", "> does not have a value", 1),
        ("var s = `a${1}`; s.length", "Syntax error", 1),
        ("var [a, b] = [1, 2]; a + b", "Variable expected", 1),
        ("class P { }; 1", "Illegal use of reserved word", 1),
        ("function f(x = 2) { return x; } f()", "Expected: )", 1),
        (
            "var s = 0; for (var x of [1,2]) s += x; s",
            "Expected: ;",
            1,
        ),
        ("Math.max(...[1,5,3])", ".. does not have a value", 1),
        (
            "var s = 0; for (const x in [1,2,3]) s++; s",
            "Illegal use of reserved word",
            1,
        ),
        ("var a = 1;\nlet b = 2;\nb", "Expected: ;", 2),
        ("var o = {a: 3};\no?.a", ". does not have a value", 2),
        ("thisLayer?.index", ". does not have a value", 1),
        ("var o = [3];\no?.[0]", ". does not have a value", 2),
        ("var f = Math.abs;\nf?.(-3)", ". does not have a value", 2),
        ("var a = null;\na ?? 3", "? does not have a value", 2),
        ("null ?? 3", "? does not have a value", 1),
        ("var a = null;\na ??= 3; a", "? does not have a value", 2),
        ("var a = 2;\na ** 3", "Expected: ;", 2),
        ("2 ** 3", "Expected: ;", 1),
        ("var a = 2;\na **= 3; a", "*= does not have a value", 2),
        (
            "var r = 0;\ntry { r = 1; } catch { r = 2; }\nr",
            "Expected: (",
            2,
        ),
        ("try { 1 } catch { 2 }", "Expected: (", 1),
        (
            "var r = 0;\ntry { undefinedName; } catch { r = 5; }\nr",
            "Expected: (",
            2,
        ),
        ("var a = 0;\na ||= 3; a", "= does not have a value", 2),
        ("var a = 1;\na &&= 3; a", "= does not have a value", 2),
        ("var a = 1;\n1_000 + a", "Expected: ;", 2),
        ("var a = 1;\n0b101 + a", "Bad digit in number", 2),
        ("var a = 1;\n0o17 + a", "Expected: ;", 2),
        ("var a = 1;\nvar o = {a};\no.a", "Expected: :", 2),
        ("var o = {f() { return 4; }};\no.f()", "Expected: :", 1),
        (
            "var k = \"a\";\nvar o = {[k]: 4};\no.a",
            "Variable expected",
            2,
        ),
        ("var o = {get a() { return 4; }};\no.a", "Expected: :", 1),
    ] {
        let (value, error) = engine_expression("extendscript", source);
        assert_eq!(error, Some((message.to_owned(), Some(line))), "{source}");
        assert_eq!(value, 0.0, "{source}");
        let (value, error) = engine_expression("javascript", source);
        assert!(
            error.is_none() && value != 0.0,
            "{source}: {value} {error:?}"
        );
    }
    assert_eq!(
        engine_expression("extendscript", "var a = 2; a * 3"),
        (6.0, None)
    );
    assert_eq!(
        engine_expression("extendscript", "Math.max(1, 2,)"),
        (2.0, None)
    );
    // A conditional before a fraction is not `?.`.
    assert_eq!(
        engine_expression("extendscript", "var a = 1; a ?.5 : 2"),
        (0.5, None)
    );
}

#[test]
fn runtime_error_reports_the_line() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.expr(&l, "transform:rotation", 0.0, "var x = 1;\nx = y + 1;\nx");
    });
    let ec = eval(&s, 0.0);
    assert_eq!(ec.errors[0].line, Some(2));
    assert!(
        ec.errors[0].message.starts_with("ReferenceError: "),
        "{}",
        ec.errors[0].message
    );
}

#[test]
fn cycles_terminate() {
    let s = stage(|b| {
        let a = b.layer(MAIN, "a", "null");
        let c = b.layer(MAIN, "c", "null");
        b.expr(
            &a,
            "transform:rotation",
            1.0,
            r#"thisComp.layer("c").rotation + 1"#,
        )
        .expr(
            &c,
            "transform:rotation",
            2.0,
            r#"thisComp.layer("a").rotation + 1"#,
        );
    });
    let ec = eval(&s, 0.0);
    // a = (c's expression reading a's pre value 1) + 1 = 3; c reads a's post value.
    assert_eq!(ec.layers[0].transform.rotation.z, 3.0);
    assert!(ec.layers[1].transform.rotation.z.is_finite());
}

#[test]
fn keys_groups_and_loop_segments_use_composition_time() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "Source", "null");
        b.set(&l, "out_point", Value::Time(secs(5.0)));
        let mut pos = AttrSpec::default();
        for (t, x) in [(1.0, 0.0), (3.0, 100.0)] {
            pos.keyframes
                .insert(secs(t), Keyframe::linear(Value::Vec3([x, 10.0, 0.0])));
        }
        b.spec(&l, "transform:position", pos);
        let text = b.layer(MAIN, "Info", "text");
        b.expr(
            &text,
            "text:source",
            doc(""),
            r#"var p=thisComp.layer("Source").position;
            [p.key(1).value.length,p.nearestKey(2.9).index,p.propertyIndex,
             propertyGroup(1).name,p.valueAtTime(2)[0],Math.round(p.velocityAtTime(2)[0]),
             Math.round(p.speedAtTime(2)),Math.round(p.smooth(1,3,2)[0]),
             p.loopInDuration()[0],p.loopOutDuration()[0]].join("|")"#,
        );
    });
    for (t, suffix) in [(0.5, "100|0"), (3.5, "100|0")] {
        let comp = eval(&s, t);
        assert!(comp.errors.is_empty(), "{:?}", comp.errors);
        assert_eq!(
            comp.layers[1].text.as_ref().unwrap().text,
            format!("2|2|2|Text|50|50|50|50|{suffix}")
        );
    }
}

#[test]
fn loops_cover_each_mode_in_both_directions() {
    let modes = [
        ("cycle", 75.0, 25.0),
        ("pingpong", 25.0, 75.0),
        ("offset", -25.0, 125.0),
        ("continue", -25.0, 125.0),
    ];
    let evaluated = |call: String, time: f64| {
        let s = stage(|b| {
            let l = b.layer(MAIN, "Animated", "null");
            let mut rotation = AttrSpec::default();
            let mut key = |t: f64, v: f64| {
                rotation.keyframes.insert(secs(t), Keyframe::linear(v));
            };
            key(1.0, 0.0);
            key(3.0, 100.0);
            rotation.expression = Some(Expression::new(call));
            b.spec(&l, "transform:rotation", rotation);
        });
        eval(&s, time)
    };
    for (mode, before, after) in modes {
        for (method, arg, time, expected) in [
            ("loopIn", 1, 0.5, before),
            ("loopInDuration", 2, 0.5, before),
            ("loopOut", 1, 3.5, after),
            ("loopOutDuration", 2, 3.5, after),
        ] {
            // AE 26.2.1: "continue" takes no second argument, and the expression is off with one.
            let two = format!("{method}('{mode}',{arg})");
            let comp = match mode {
                "continue" => {
                    let errors = evaluated(two, time).errors;
                    assert!(errors[0].message.contains("second argument"), "{errors:?}");
                    evaluated(format!("{method}('{mode}')"), time)
                }
                _ => evaluated(two, time),
            };
            assert!(comp.errors.is_empty(), "{:?}", comp.errors);
            assert!(
                (comp.layers[0].transform.rotation.z - expected).abs() < 0.01,
                "{method} {mode}"
            );
        }
    }
}

#[test]
fn value_at_time_and_loop_out() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        let mut spec = AttrSpec::default();
        spec.keyframes.insert(secs(0.0), Keyframe::linear(0.0));
        spec.keyframes.insert(secs(1.0), Keyframe::linear(100.0));
        spec.expression = Some(Expression::new("loopOut('cycle')"));
        b.spec(&l, "transform:rotation", spec);
        let mut spec = AttrSpec::default();
        spec.keyframes.insert(secs(0.0), Keyframe::linear(0.0));
        spec.keyframes.insert(secs(1.0), Keyframe::linear(100.0));
        spec.expression = Some(Expression::new("valueAtTime(time - 0.25)"));
        b.spec(&l, "transform:opacity", spec);
    });
    let ec = eval(&s, 1.25);
    assert!((ec.layers[0].transform.rotation.z - 25.0).abs() < 1e-9);
    assert!((ec.layers[0].transform.opacity - 100.0).abs() < 1e-9);
    let ec = eval(&s, 0.5);
    assert!((ec.layers[0].transform.opacity - 25.0).abs() < 1e-9);
}

#[test]
fn wiggle_is_deterministic_and_bounded() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.expr(
            &l,
            "transform:position",
            [500.0, 500.0, 0.0],
            "wiggle(3, 20)",
        );
    });
    let mut seen = Vec::new();
    for i in 0..30 {
        let a = eval(&s, i as f64 / 10.0).layers[0].transform.position;
        let b = eval(&s, i as f64 / 10.0).layers[0].transform.position;
        assert_eq!(a, b);
        assert!(
            (a.x - 500.0).abs() <= 40.0 && (a.y - 500.0).abs() <= 40.0,
            "{a}"
        );
        seen.push(a.x);
    }
    // It moves, and x and y differ.
    assert!(seen.iter().any(|x| (x - seen[0]).abs() > 1.0));
}

fn rotation_expression(source: &str, t: f64) -> f64 {
    let s = stage(|b| {
        let l = b.layer(MAIN, "sample", "null");
        b.expr(&l, "transform:rotation", 0.0, source);
    });
    let comp = eval(&s, t);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    comp.layers[0].transform.rotation.z
}

#[test]
fn seed_random_restarts_the_property_stream() {
    let src = "seedRandom(7, true); var x=random(); seedRandom(9); random(); seedRandom(7,true); random()-x";
    assert_eq!(rotation_expression(src, 1.25), 0.0);
    for timeless in [false, true] {
        let src = format!("seedRandom(7,{timeless});random()");
        assert_eq!(
            rotation_expression(&src, 0.0) == rotation_expression(&src, 1.0),
            timeless
        );
    }
    let s = stage(|b| {
        for name in ["a", "b"] {
            let layer = b.layer(MAIN, name, "null");
            b.expr(
                &layer,
                "transform:rotation",
                0.0,
                "seedRandom(7,true);random()",
            );
        }
    });
    let result = eval(&s, 1.0);
    assert!(result.errors.is_empty());
    assert_ne!(
        result.layers[0].transform.rotation.z,
        result.layers[1].transform.rotation.z
    );
}

#[test]
fn random_pads_vector_ranges_and_consumes_one_draw_per_component() {
    // AE: each component is max − u × (max − min).
    let src = "seedRandom(0,true);var v=random([1],[1,8]);seedRandom(0,true);random();var y=random(8); (v[0]===1 && v[1]===8-y) ? 1 : 0";
    assert_eq!(rotation_expression(src, 0.0), 1.0);
}

#[test]
fn uniform_draws_follow_the_measured_ae26_recurrence() {
    let src = "var a=Math.round(random()*4294967295);var expected=(Math.imul(a,1664525)+1013904223)>>>0; random()===expected/4294967295 ? 1 : 0";
    assert_eq!(rotation_expression(src, 0.0), 1.0);
}

#[test]
fn gauss_random_has_ae_s_tails() {
    // AE 26: about 5% outside 0–1 (its documentation says 10%).
    let src = "var tails=0; for(var i=0;i<2048;i++){var v=gaussRandom([4],[4,1]); if(v[0]!==4) throw Error('range'); if(v[1]<0 || v[1]>1) tails++;} tails/2048";
    assert!((0.03..0.07).contains(&rotation_expression(src, 0.0)));
}

#[test]
fn noise_varies_across_the_plane_and_volume() {
    let src = "var p=noise([0.32,0.27]);var q=noise([0.32,0.27,0.15]); (p!==noise([0.32+31.7,0.27-1]) && q!==p && Math.abs(p-noise([0.32001,0.27]))<0.001 && Math.abs(q)<=1) ? 1 : 0";
    assert_eq!(rotation_expression(src, 0.0), 1.0);
}

#[test]
fn noise_accepts_one_component_arrays() {
    // Four components are an error in AE 26 (compat case err.noise.4).
    let src = "var x=.25; noise([x])===noise(x) ? 1 : 0";
    assert_eq!(rotation_expression(src, 0.0), 1.0);
}

#[test]
fn wiggle_uses_the_offset_independently_of_timeless() {
    let src = "seedRandom(2,true);var a=wiggle(2,4);seedRandom(2,false);var b=wiggle(2,4);seedRandom(3,true); (a===b && a!==wiggle(2,4)) ? 1 : 0";
    assert_eq!(rotation_expression(src, 0.0), 1.0);
}

#[test]
fn wiggle_takes_properties_for_octaves_and_amplitude_multiplier() {
    // wiggle(2, 10, effect("Oct")("Slider")): a property, not a number, reaches the host.
    let src = "var o=transform.opacity, m=transform.opacity; \
               (isFinite(wiggle(2,10,o,m/200)) && isFinite(temporalWiggle(2,0.1,o,m/200))) ? 1 : 0";
    assert_eq!(rotation_expression(src, 0.0), 1.0);
}

#[test]
fn temporal_wiggle_samples_an_animated_property_with_multiple_octaves() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "animated", "null");
        let mut spec = AttrSpec::default();
        spec.keyframes.insert(secs(0.0), Keyframe::linear(0.0));
        spec.keyframes.insert(secs(3.0), Keyframe::linear(300.0));
        spec.expression = Some(Expression::new(
            "temporalWiggle(2,0.25,3,0.5)-temporalWiggle(2,0.25,1)",
        ));
        b.spec(&l, "transform:rotation", spec);
    });
    let comp = eval(&s, 1.25);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    assert!(comp.layers[0].transform.rotation.z.abs() > 0.01);
}

#[test]
fn to_comp_uses_the_parent_chain() {
    let s = stage(|b| {
        let parent = b.layer(MAIN, "parent", "null");
        let child = b.layer(MAIN, "child", "null");
        let probe = b.layer(MAIN, "probe", "null");
        b.set(&parent, "transform:position", [100.0, 100.0, 0.0])
            .set(&parent, "transform:rotation", 90.0)
            .set(&child, "parent", Value::PrimRef(p(&parent)))
            .set(&child, "transform:position", [10.0, 0.0, 0.0])
            .expr(
                &probe,
                "transform:position",
                [0.0, 0.0, 0.0],
                r#"thisComp.layer("child").toComp([0, 0])"#,
            );
    });
    let ec = eval(&s, 0.0);
    let pos = ec.layers[2].transform.position;
    assert!(
        (pos.x - 100.0).abs() < 1e-9 && (pos.y - 110.0).abs() < 1e-9,
        "{pos}"
    );
}

#[test]
fn comp_by_name_and_source() {
    let s = stage(|b| {
        b.comp("/comps/other", "Other");
        let o = b.layer("/comps/other", "spin", "null");
        b.expr(&o, "transform:rotation", 0.0, "time * 30");
        let pre = b.layer(MAIN, "pre", "pre_comp");
        b.set(&pre, "source", Value::PrimRef(p("/comps/other")));
        let l = b.layer(MAIN, "reader", "null");
        b.expr(
            &l,
            "transform:rotation",
            0.0,
            r#"comp("Other").layer("spin").rotation + thisComp.layer("pre").source.numLayers"#,
        );
    });
    let ec = eval(&s, 1.0);
    assert_eq!(ec.layers[1].transform.rotation.z, 31.0);
    // The nested comp's own expressions run too.
    let LayerSource::Comp { nested, .. } = &ec.layers[0].source else {
        panic!()
    };
    assert_eq!(
        nested.as_ref().unwrap().layers[0].transform.rotation.z,
        30.0
    );
}

/// In a comp of 4:3 pixels, where AE 26.2.1 puts a layer's origin and the
/// points 100 px right of and below it (`toComp`): text and shapes have
/// square pixels of their own, alone, parented and in 3D; a null has the
/// comp's.
#[test]
fn text_and_shapes_have_square_pixels_in_any_comp() {
    let position = |x: f64, y: f64, z: f64| Value::Vec3([x, y, z]);
    let s = stage(|b| {
        b.set(MAIN, "width", Value::Int(360))
            .set(MAIN, "height", Value::Int(270))
            .set(MAIN, "pixel_aspect", 1.3333333);
        b.prim("/assets", PrimType::FOLDER)
            .prim("/assets/square", PrimType::ASSET)
            .set("/assets/square", "kind", Value::Enum("solid".into()))
            .set("/assets/square", "width", Value::Int(100))
            .set("/assets/square", "height", Value::Int(100))
            .set("/assets/square", "pixel_aspect", 1.0);
        for (name, kind) in [
            ("null", "null"),
            ("shape", "shape"),
            ("text", "text"),
            ("solid", "solid"),
        ] {
            let l = b.layer(MAIN, name, kind);
            b.set(&l, "transform:position", position(100.0, 100.0, 0.0));
            if kind == "solid" {
                b.set(&l, "source", Value::AssetRef(p("/assets/square")));
            }
        }
        for (name, kind, parent) in [
            ("shape in shape", "shape", "shape"),
            ("text in solid", "text", "solid"),
        ] {
            let l = b.layer(MAIN, &name.replace(' ', "_"), kind);
            b.set(
                &l,
                "parent",
                Value::PrimRef(p(&format!("{MAIN}/layers/{parent}"))),
            )
            .set(&l, "transform:position", position(50.0, 20.0, 0.0))
            .set(&l, "transform:rotation", 30.0);
        }
        let l = b.layer(MAIN, "deep", "shape");
        b.set(&l, "three_d", true)
            .set(&l, "transform:position", position(180.0, 135.0, 30.0))
            .set(&l, "transform:rotation_y", 40.0)
            .set(&l, "transform:rotation", 20.0);
        let probe = b.layer(MAIN, "probe", "text");
        b.expr(
            &probe,
            "text:source",
            doc(""),
            r#"var out = [];
               ["null", "shape", "text", "solid", "shape_in_shape", "text_in_solid", "deep"].forEach(function (n) {
                 var l = thisComp.layer(n);
                 [[0, 0, 0], [100, 0, 0], [0, 100, 0]].forEach(function (q) { var c = l.toComp(q); out.push(c[0], c[1]); });
               });
               out.map(function (v) { return v.toFixed(3); }).join(" ")"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let text = &ec.layers.last().unwrap().text.as_ref().unwrap().text;
    let got: Vec<f64> = text.split(' ').map(|v| v.parse().unwrap()).collect();
    let square = [100.0, 100.0, 175.0, 100.0, 100.0, 200.0];
    let child = [137.5, 120.0, 202.452, 170.0, 100.0, 206.603];
    let want = [
        [100.0, 100.0, 200.0, 100.0, 100.0, 200.0],
        square,
        square,
        square,
        child,
        child,
        [180.0, 135.0, 236.568, 170.836, 161.771, 222.172],
    ];
    for (i, want) in want.iter().enumerate() {
        let got = &got[i * 6..i * 6 + 6];
        let close = got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.01);
        assert!(close, "layer {i}: {got:?}, AE has {want:?}");
    }
}

/// A pre-comp layer is as large as its comp, not as the comp it is in (AE), to
/// `width`, `height` and `sourceRectAtTime`, compiled or in JavaScript, and
/// after the inner comp's size changes.
#[test]
fn a_pre_comp_layer_has_the_size_of_its_comp() {
    let mut s = stage(|b| {
        b.comp("/comps/small", "Small")
            .set("/comps/small", "width", Value::Int(320))
            .set("/comps/small", "height", Value::Int(180));
        let pre = b.layer(MAIN, "pre", "pre_comp");
        b.set(&pre, "source", Value::PrimRef(p("/comps/small")));
        for (name, source) in [
            (
                "fast",
                "[thisComp.layer('pre').width / 2, thisComp.layer('pre').height / 2]",
            ),
            (
                "js",
                "var l = eval(\"thisComp.layer('pre')\"); [l.width / 2, l.height / 2]",
            ),
            (
                "rect",
                "var r = thisComp.layer('pre').sourceRectAtTime(); [r.width / 2, r.height / 2]",
            ),
        ] {
            let l = b.layer(MAIN, name, "null");
            b.expr(&l, "transform:anchor_point", [0.0, 0.0, 0.0], source);
        }
    });
    let mut e = Evaluator::new();
    let check = |s: &Stage, e: &mut Evaluator, want: [f64; 2]| {
        let ec = e.evaluate_comp(s, &p(MAIN), Time::ZERO).unwrap();
        assert!(ec.errors.is_empty(), "{:?}", ec.errors);
        for l in &ec.layers[1..] {
            let a = l.transform.anchor_point;
            assert_eq!([a.x, a.y], want, "{}", l.name);
        }
        let rect = bae_anim::layer_source_rect(&ec, &ec.layers[0], false);
        assert_eq!(rect, [0.0, 0.0, want[0] * 2.0, want[1] * 2.0]);
    };
    check(&s, &mut e, [160.0, 90.0]);
    let event = s
        .transact(&AuthorId::system(), "resize", |tx| {
            tx.apply(Op::SetValue {
                path: p("/comps/small"),
                attr: "width".into(),
                value: Some(Value::Int(500)),
            })
        })
        .unwrap()
        .1;
    e.invalidate(&event);
    check(&s, &mut e, [250.0, 90.0]);
}

#[test]
fn time_conversions_follow_the_display_settings_and_rounding_mode() {
    let s = stage(|b| {
        b.prim("/project", PrimType::PROJECT).set(
            "/project",
            "time_display",
            Value::Enum("frames".into()),
        );
        b.set(MAIN, "display_start_time", Value::Time(secs(2.0)))
            .set(MAIN, "drop_frame", true);
        let l = b.layer(MAIN, "Clock", "text");
        b.expr(&l, "text:source", doc(""), r#"posterizeTime(0);
            [time, timeToFrames(undefined,24), framesToTime(6,24), timeToFrames(0.01,24,true),
             timeToTimecode(-0.01,24), timeToFeetAndFrames(-0.11,24,16,true), timeToNTSCTimecode(60.06,true),
             timeToCurrentFormat(0.11,24,true),thisComp.ntscDropFrame].join("|")"#);
    });
    let comp = eval(&s, 0.5);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    assert_eq!(
        comp.layers[0].text.as_ref().unwrap().text,
        // Feet + frames is C's "%04d+%02d" of a truncated division (AE 26: -1 s at
        // 30 fps is "-001+-14", tests/expr_compat).
        "0|48|0.25|1|-00:00:00:01|0000+-3|00;01;00;02|3|true"
    );
}

#[test]
fn project_timecode_and_signed_footage_display() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "Format", "text");
        b.expr(&l,"text:source",doc(""),r#"[timeToCurrentFormat(60,24),timeToTimecode(60,24),timeToFeetAndFrames(-1,30)].join("|")"#);
    });
    let comp = eval(&s, 0.0);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    assert_eq!(
        comp.layers[0].text.as_ref().unwrap().text,
        "0:01:00:00|00:01:00:00|-001+-14"
    );
}

#[test]
fn posterize_time_and_frames() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.expr(&l, "transform:rotation", 0.0, "posterizeTime(2); time")
            .expr(&l, "transform:opacity", 0.0, "timeToFrames()");
    });
    let ec = eval(&s, 1.9);
    assert_eq!(ec.layers[0].transform.rotation.z, 1.5);
    assert_eq!(ec.layers[0].transform.opacity, 57.0);
}

#[test]
fn source_text_and_effect_parameters() {
    let s = stage(|b| {
        let t = b.layer(MAIN, "title", "text");
        b.expr(
            &t,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0))),
            r#""Frame " + timeToFrames()"#,
        );
        let l = b.layer(MAIN, "fx", "null");
        b.prim(&format!("{l}/effects"), PrimType::FOLDER)
            .prim(&format!("{l}/effects/slider"), PrimType::EFFECT)
            .set(&format!("{l}/effects/slider"), "match_name", "ADBE Slider Control")
            .set(&format!("{l}/effects/slider"), "name", "Amount")
            .expr(&format!("{l}/effects/slider"), "param:0001", 0.0, "time * 4")
            .expr(&l, "transform:rotation", 0.0, r#"effect("Amount")(1) + effect("ADBE Slider Control")("ADBE Slider Control-0001")"#);
    });
    let ec = eval(&s, 1.0);
    assert_eq!(ec.layers[0].text.as_ref().unwrap().text, "Frame 30");
    assert_eq!(ec.layers[1].effects[0].param(1), Some(&Value::Float(4.0)));
    assert_eq!(ec.layers[1].transform.rotation.z, 8.0);
}

#[test]
fn evaluate_attribute_runs_expressions() {
    let s = stage(|b| {
        let a = b.layer(MAIN, "a", "null");
        let c = b.layer(MAIN, "c", "null");
        b.set(&a, "transform:rotation", 7.0).expr(
            &c,
            "transform:rotation",
            0.0,
            r#"thisComp.layer("a").rotation * time"#,
        );
    });
    let v = evaluate_attribute(
        &s,
        &p("/comps/main/layers/c"),
        "transform:rotation",
        secs(2.0),
    )
    .unwrap();
    assert_eq!(v, Value::Float(14.0));
}

#[test]
fn disabled_expressions_are_ignored() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.spec(
            &l,
            "transform:rotation",
            AttrSpec {
                value: Some(Value::Float(5.0)),
                expression: Some(Expression {
                    source: "100".into(),
                    enabled: false,
                }),
                ..Default::default()
            },
        );
    });
    assert_eq!(eval(&s, 0.0).layers[0].transform.rotation.z, 5.0);
}

#[test]
fn evaluator_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Evaluator>();
    // Expressions run on any thread (each has its own QuickJS runtime).
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.expr(&l, "transform:rotation", 0.0, "time * 2");
    });
    // `Stage` is Send (not Sync): move it to the worker.
    let h = std::thread::spawn(move || eval(&s, 3.0).layers[0].transform.rotation.z);
    assert_eq!(h.join().unwrap(), 6.0);
}

/// Run `f` on a thread with a 1 MiB stack (the Windows main-thread size).
fn on_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn long_dependency_chains_fit_a_small_stack() {
    on_small_stack(long_dependency_chains_in_both_directions);
}

#[test]
fn runaway_recursion_is_an_error_not_a_crash() {
    on_small_stack(|| {
        let s = stage(|b| {
            let l = b.layer(MAIN, "a", "null");
            b.expr(
                &l,
                "transform:rotation",
                3.0,
                "function f(n) { return f(n + 1) + 1; } f(0)",
            )
            .expr(
                &l,
                "transform:opacity",
                50.0,
                "var x = 0; while (true) { x++; if (x > 1e6) break; } x / 1e4",
            );
        });
        let ec = eval(&s, 0.0);
        assert_eq!(ec.layers[0].transform.rotation.z, 3.0);
        assert!(
            ec.errors.iter().any(|e| e.message.contains("stack")),
            "{:?}",
            ec.errors
        );
        assert_eq!(ec.layers[0].transform.opacity, 100.0);
    });
}

#[test]
fn long_dependency_chains_in_both_directions() {
    let n = 150;
    let s = stage(|b| {
        for i in 0..n {
            b.layer(MAIN, &format!("l{i}"), "null");
        }
        for i in 0..n {
            let l = format!("{MAIN}/layers/l{i}");
            // Rotation: each layer reads the one above (index - 1).
            let rot = if i == 0 {
                "1".to_owned()
            } else {
                "thisComp.layer(index - 1).rotation + 1".to_owned()
            };
            // Opacity: each layer reads the one below (index + 1).
            let op = if i == n - 1 {
                "1".to_owned()
            } else {
                "thisComp.layer(index + 1).opacity + 1".to_owned()
            };
            b.expr(&l, "transform:rotation", 0.0, &rot)
                .expr(&l, "transform:opacity", 0.0, &op);
        }
    });
    let ec = eval(&s, 0.0);
    assert!(
        ec.errors.is_empty(),
        "{:?}",
        &ec.errors[..ec.errors.len().min(3)]
    );
    assert_eq!(ec.layers[n - 1].transform.rotation.z, n as f64);
    // Opacity is clamped to 0–100 after the expression, as in AE.
    assert_eq!(ec.layers[n - 50].transform.opacity, 50.0);
    assert_eq!(ec.layers[0].transform.opacity, 100.0);
}

#[test]
fn camera_space_and_world_space_round_trip_property_values() {
    let s = stage(|b| {
        let cam = b.layer(MAIN, "Camera", "camera");
        b.set(&cam, "three_d", true)
            .set(&cam, "transform:position", [960.0, 540.0, -1500.0])
            .set(&cam, "transform:rotation", 35.0);
        let l = b.layer(MAIN, "Card", "null");
        b.set(&l, "three_d", true)
            .set(&l, "transform:position", [800.0, 400.0, 300.0])
            .set(&l, "transform:anchor_point", [20.0, 10.0, 0.0]);
        let t = b.layer(MAIN, "Read", "text");
        b.expr(
            &t,
            "text:source",
            doc(""),
            r#"var s=thisComp.layer("Card"), p=s.anchorPoint;
           var cp=s.toComp(p), wp=s.toWorld(p), cv=s.toCompVec([1,0,0]), wv=s.toWorldVec([1,0,0]);
           [length(s.fromComp(cp),p)<0.00001,length(s.fromWorld(wp),p)<0.00001,
            length(s.fromCompVec(cv),[1,0,0])<0.00001,length(s.fromWorldVec(wv),[1,0,0])<0.00001,
            length(wv,cv)>0.01,s.toWorld([0,0]).length,s.fromCompToSurface(cp).length].join("|")"#,
        );
    });
    let comp = eval(&s, 0.0);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    // AE 26's fromCompVec does not undo toCompVec with a camera (the third
    // component of each is its own formula, measured in expr_compat).
    assert_eq!(
        comp.layers[2].text.as_ref().unwrap().text,
        "true|true|false|true|true|3|2"
    );
}

#[test]
fn to_comp_projects_3d_layers_through_the_default_camera() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.set(&l, "three_d", true)
            .set(&l, "transform:position", [800.0, 400.0, 300.0])
            .expr(&l, "transform:rotation", 0.0, "toComp([0, 0, 0])[0]")
            .expr(&l, "transform:opacity", 0.0, "toWorld([0, 0, 0])[2] / 10");
    });
    let ec = eval(&s, 0.0);
    let zoom = 1920.0 * 50.0 / 36.0;
    let want = 960.0 + (800.0 - 960.0) * zoom / (300.0 + zoom);
    assert!((ec.layers[0].transform.rotation.z - want).abs() < 1e-9);
    assert_eq!(ec.layers[0].transform.opacity, 30.0);
}

/// The default camera a comp keeps is a camera like a layer's: AE 26.2.1's `toComp` of a 3D
/// solid through one that is turned, with a point of interest and without, and through one that
/// only has the zoom of another size, which is its distance as well.
#[test]
fn to_comp_looks_through_the_default_camera_the_comp_keeps() {
    let shown = |camera: &[(&str, bae_model::Value)]| {
        let s = stage(|b| {
            b.set(MAIN, "width", 1000_i64).set(MAIN, "height", 800_i64);
            for (attr, v) in camera {
                b.set(MAIN, &format!("default_camera:{attr}"), v.clone());
            }
            let l = b.layer(MAIN, "far", "null");
            b.set(&l, "three_d", true)
                .set(&l, "transform:position", [300.0, 300.0, 400.0])
                .set(&l, "transform:anchor_point", [100.0, 100.0, 0.0]);
            let probe = b.layer(MAIN, "probe", "null");
            let to_comp = "thisComp.layer('far').toComp([0, 0, 0])";
            b.set(&probe, "three_d", true)
                .expr(&probe, "transform:position", [0.0; 3], to_comp);
        });
        let ec = eval(&s, 0.0);
        assert!(ec.errors.is_empty(), "{:?}", ec.errors);
        let probe = ec.layers.iter().find(|l| &*l.name == "probe").unwrap();
        probe.transform.position.truncate().to_array()
    };
    use bae_model::Value::{Enum, Float, Vec3};
    let mut turned = vec![
        ("position", Vec3([700.0, 200.0, -1100.0])),
        ("point_of_interest", Vec3([450.0, 420.0, 50.0])),
        ("orientation", Vec3([5.0, 10.0, 15.0])),
        ("rotation_x", Float(3.0)),
        ("rotation_y", Float(-7.0)),
        ("rotation", Float(11.0)),
        ("zoom", Float(900.0)),
    ];
    let near = |got: [f64; 2], want: [f64; 2]| {
        let off = (got[0] - want[0]).abs().max((got[1] - want[1]).abs());
        assert!(off < 1e-6, "{got:?}, AE {want:?}");
    };
    near(shown(&turned), [348.20928903832714, 455.95825147803265]);
    turned.push(("type", Enum("one_node".into())));
    near(shown(&turned), [227.39957443066737, 703.1076372401347]);
    let k = 500.0 / (500.0 + 400.0);
    near(
        shown(&[("zoom", Float(500.0))]),
        [500.0 - 300.0 * k, 400.0 - 200.0 * k],
    );
}

/// fromComp on a 3D layer: a point given at depth 0 (or behind the camera)
/// is taken at the comp plane, like a 2D point (no projection from the eye).
#[test]
fn from_comp_with_no_depth_uses_the_comp_plane() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "a", "null");
        b.set(&l, "three_d", true)
            .set(&l, "transform:position", [800.0, 400.0, 300.0])
            .expr(
                &l,
                "transform:rotation",
                0.0,
                "fromComp([10, 20, 0])[0] - fromComp([10, 20])[0]",
            );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(ec.layers[0].transform.rotation.z, 0.0);
}

/// key(index) takes a property for its index (e.g. a slider), as AE.
#[test]
fn key_takes_a_property_for_its_index() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "animated", "null");
        b.set(&l, "transform:opacity", 2.0);
        let mut spec = AttrSpec::default();
        spec.keyframes.insert(secs(0.0), Keyframe::linear(0.0));
        spec.keyframes.insert(secs(3.0), Keyframe::linear(300.0));
        spec.expression = Some(Expression::new("thisProperty.key(transform.opacity).time"));
        b.spec(&l, "transform:rotation", spec);
    });
    let ec = eval(&s, 1.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(ec.layers[0].transform.rotation.z, 3.0);
}

#[test]
fn expression_controls_by_name_index_and_layer_reference() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "controls", "null");
        let target = b.layer(MAIN, "target", "null");
        b.set(&target, "transform:rotation", 10.0);
        b.prim(&format!("{l}/effects"), PrimType::FOLDER);
        for (slug, name, mn, value) in [
            (
                "slider",
                "Slider Control",
                "ADBE Slider Control",
                Some(Value::Float(4.0)),
            ),
            (
                "point",
                "Point Control",
                "ADBE Point Control",
                Some(Value::Vec2([5.0, 6.0])),
            ),
            (
                "point_3d",
                "3D Point Control",
                "ADBE Point3D Control",
                Some(Value::Vec3([1.0, 2.0, 7.0])),
            ),
            (
                "angle",
                "Angle Control",
                "ADBE Angle Control",
                Some(Value::Float(8.0)),
            ),
            (
                "check",
                "Checkbox Control",
                "ADBE Checkbox Control",
                Some(Value::Bool(true)),
            ),
            (
                "color",
                "Color Control",
                "ADBE Color Control",
                Some(Value::Color([0.1, 0.2, 0.5, 1.0])),
            ),
            (
                "layer",
                "Layer Control",
                "ADBE Layer Control",
                Some(Value::PrimRef(p(&target))),
            ),
            ("self_layer", "Self", "ADBE Layer Control", None),
            (
                "menu",
                "Dropdown Menu Control",
                "ADBE Dropdown Control",
                Some(Value::Int(3)),
            ),
        ] {
            let fx = format!("{l}/effects/{slug}");
            b.prim(&fx, PrimType::EFFECT)
                .set(&fx, "match_name", mn)
                .set(&fx, "name", name);
            if let Some(value) = value {
                b.set(&fx, "param:0001", value);
            }
        }
        b.set(&format!("{l}/effects/check"), "enabled", false);
        b.expr(&l, "transform:rotation", 0.0, r#"
            if (effect("Checkbox Control").active || !effect("Checkbox Control")("Checkbox").value) {
                throw Error("wrong checkbox state");
            }
            if (effect("Self")("Layer").index !== thisLayer.index) throw Error("wrong default layer");
            effect("Slider Control")("Slider") + effect(1)(1)
              + effect("Point Control")("点")[1] + effect("3D Point Control")("3D Point")[2]
              + effect("Angle Control").param("Angle") + effect("Color Control")("Color")[2]
              + effect("Dropdown Menu Control")("Pseudo/@@wtM8H841Sg2uh023dgZBCw-0001")
              + effect("Layer Control")(1).rotation
        "#);
    });
    let ec = eval(&s, 0.0);
    assert_eq!(ec.layers[0].transform.rotation.z, 42.5);
}

#[test]
fn property_index_and_length_read_its_value() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "A", "solid");
        b.set(&l, "transform:position", Value::Vec3([10.0, 20.0, 0.0]));
        // A 2D layer's Position has two components in expressions.
        b.expr(
            &l,
            "transform:rotation",
            0.0,
            "transform.position[1] + transform.position.length + (transform.position[2] === undefined ? 100 : 0)",
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(ec.layers[0].transform.rotation.z, 122.0);
}

/// A property of one number has one component (AE 26.2.1): `transform.rotation[0]`, a slider's, a
/// key's. Its value is a plain number, which has none.
#[test]
fn a_number_property_has_one_component() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "A", "solid");
        b.set(&l, "transform:opacity", 80.0);
        let mut keyed = AttrSpec::default();
        for (t, x) in [(0.0, 3.0), (2.0, 7.0)] {
            let at = Keyframe::linear(Value::Vec3([x, 9.0, 0.0]));
            keyed.keyframes.insert(secs(t), at);
        }
        b.spec(&l, "transform:position", keyed);
        for (name, source) in [
            ("one", "thisComp.layer('A').transform.opacity[0] + 1"),
            (
                "keys",
                "thisComp.layer('A').transform.position.key(2)[0] * 10 + thisComp.layer('A').transform.position.key(1)[1]",
            ),
            ("own", "[transform.rotation[0] + thisProperty[0]]"),
            (
                "value",
                "thisComp.layer('A').transform.opacity.value[0] === undefined ? 1 : 2",
            ),
        ] {
            let reader = b.layer(MAIN, name, "null");
            b.expr(&reader, "transform:rotation", 5.0, source);
        }
    });
    let ec = eval(&s, 1.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let z = |name: &str| {
        let layer = ec.layers.iter().find(|l| &*l.name == name).unwrap();
        layer.transform.rotation.z
    };
    assert_eq!(
        [z("one"), z("keys"), z("own"), z("value")],
        [81.0, 79.0, 10.0, 1.0]
    );
}

fn doc(text: &str) -> Value {
    Value::TextDocument(Box::new(TextDocument::new(text, "ArialMT", 50.0)))
}

/// `text.sourceText` reads as a string with the property's methods; `value` on
/// Source Text is the text; the AE 17.0+ style API reads and sets the style.
#[test]
fn source_style_copies_formatting_and_sets_text_explicitly() {
    let s = stage(|b| {
        let source = b.layer(MAIN, "Master", "text");
        let mut spec = AttrSpec::default();
        for (t, size) in [(0.0, 20.0), (1.0, 64.0)] {
            let mut d = TextDocument::new("other", "MasterFont", size);
            d.style.fill_color = [0.1, 0.2, 0.3, 0.4];
            spec.keyframes
                .insert(secs(t), Keyframe::linear(Value::TextDocument(Box::new(d))));
        }
        b.spec(&source, "text:source", spec);
        let l = b.layer(MAIN, "Copy", "text");
        b.expr(
            &l,
            "text:source",
            doc("target"),
            r#"thisComp.layer("Master").text.sourceText.style.setJustification("alignCenter")"#,
        );
        let l = b.layer(MAIN, "Now", "text");
        b.expr(
            &l,
            "text:source",
            doc("target"),
            r#"var s=thisComp.layer("Master").text.sourceText;
            style.setFont("Current").setFontSize(s.getStyleAt(0,time).fontSize).setText(s)"#,
        );
    });
    let comp = eval(&s, 1.0);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    let copy = comp.layers[1].text.as_ref().unwrap();
    assert_eq!(
        (
            &*copy.text,
            &*copy.style.font,
            copy.style.font_size,
            &*copy.paragraph_at(0).justification
        ),
        ("target", "MasterFont", 20.0, "center")
    );
    assert_eq!(copy.style.fill_color, [0.1, 0.2, 0.3, 0.4]);
    let now = comp.layers[2].text.as_ref().unwrap();
    assert_eq!(
        (&*now.text, &*now.style.font, now.style.font_size),
        ("other", "Current", 64.0)
    );
}

#[test]
fn color_expression_conversions_preserve_alpha_and_parse_ae_hex() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "Color", "text");
        b.expr(&l, "text:source", doc(""), r##"var c=hexToRgb("0xFF008080"),h=rgbToHsl(c),r=hslToRgb(h);
            [c[0],Math.round(c[2]*255),Math.round(h[3]*255),length(r,c)<0.00001,hexToRgb("#00FF00")[1]].join("|")"##);
    });
    let comp = eval(&s, 0.0);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    assert_eq!(
        comp.layers[0].text.as_ref().unwrap().text,
        "1|128|128|true|1"
    );
}

#[test]
fn source_text_strings_and_styles() {
    let s = stage(|b| {
        let a = b.layer(MAIN, "A", "text");
        b.set(&a, "text:source", doc("Hello world"));
        let c = b.layer(MAIN, "C", "text");
        b.expr(
            &c,
            "text:source",
            doc("x"),
            r#"thisComp.layer("A").text.sourceText + "!""#,
        );
        let v = b.layer(MAIN, "V", "text");
        b.expr(&v, "text:source", doc("Hi"), r#"value + " there""#);
        let st = b.layer(MAIN, "S", "text");
        b.expr(
            &st,
            "text:source",
            doc("Styled"),
            "text.sourceText.style.setLineOrientation(\"vertical\").setFontSize(80).setFillColor([1, 0, 0]).setText(\"New\").setFauxBold(true)",
        );
        let n = b.layer(MAIN, "N", "null");
        b.expr(
            &n,
            "transform:rotation",
            0.0,
            r#"var t = thisComp.layer("A").text.sourceText; t.length * 100 + t.split(" ").length * 10 + t.style.fontSize / 10"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let text = |i: usize| ec.layers[i].text.as_ref().unwrap();
    assert_eq!(text(1).text, "Hello world!");
    assert_eq!(text(2).text, "Hi there");
    let styled = text(3);
    assert_eq!(styled.text, "New");
    assert_eq!(
        styled.line_orientation,
        bae_model::LineOrientation::Vertical
    );
    assert_eq!(styled.style.font_size, 80.0);
    assert_eq!(styled.style.fill_color[..3], [1.0, 0.0, 0.0]);
    assert!(styled.style.faux_bold);
    // 11 characters, 2 words, 50 pt.
    assert_eq!(ec.layers[4].transform.rotation.z, 1100.0 + 20.0 + 5.0);
}

#[test]
fn vertical_styles_follow_the_utf16_selection() {
    let s = stage(|b| {
        let a = b.layer(MAIN, "A", "text");
        let mut document = TextDocument::new("中🙂12A", "Arial", 36.);
        document.line_orientation = bae_model::LineOrientation::Vertical;
        document.style.baseline_direction = bae_model::BaselineDirection::UprightRoman;
        document.edit_styles(2..4, |style| {
            style.baseline_direction = bae_model::BaselineDirection::TateChuYoko
        });
        b.set(&a, "text:source", Value::TextDocument(Box::new(document)));
        let r = b.layer(MAIN, "R", "text");
        b.expr(&r,"text:source",doc("中🙂12A"),r#"
            var s = thisComp.layer("A").text.sourceText;
            // AE 26's styles have no lineOrientation to read, only to set.
            if (s.style.lineOrientation !== undefined || s.getStyleAt(5).baselineDirection !== "default"
                || text.sourceText.style.baselineDirection !== "rotated")
                throw Error("wrong source style");
            text.sourceText.style.setLineOrientation("vertical")
                .setBaselineDirection(s.getStyleAt(3).baselineDirection,3,2)
        "#);
    });
    let ec = eval(&s, 0.);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let d = ec.layers[1].text.as_ref().unwrap();
    assert_eq!(d.line_orientation, bae_model::LineOrientation::Vertical);
    assert_eq!(
        d.style_at(2).baseline_direction,
        bae_model::BaselineDirection::TateChuYoko
    );
    assert_eq!(
        d.style_at(4).baseline_direction,
        bae_model::BaselineDirection::Default
    );
}

#[test]
fn source_text_ranges_read_utf16_offsets_and_preserve_ordered_changes() {
    let s = stage(|b| {
        let a = b.layer(MAIN, "A", "text");
        let mut text = TextDocument::new("A🙂bc", "Arial", 12.);
        text.edit_styles(2..3, |s| s.font_size = 30.);
        b.set(&a, "text:source", Value::TextDocument(Box::new(text)));
        let target = b.layer(MAIN, "B", "text");
        b.expr(&target,"text:source",doc("X🙂yz"),
            r#"var a=thisComp.layer("A").text.sourceText; text.sourceText.style.setFontSize(a.getStyleAt(3).fontSize,1,3).setFontSize(18,3,1)"#);
    });
    let ec = eval(&s, 0.);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let text = ec.layers[1].text.as_ref().unwrap();
    assert_eq!(
        (0..4)
            .map(|i| text.style_at(i).font_size)
            .collect::<Vec<_>>(),
        [50., 30., 18., 50.]
    );
}

/// `sourceRectAtTime`: the measured text through the registered measurer, a
/// solid's own size, a null's 100 × 100.
#[test]
fn source_rect_at_time() {
    struct Fixed;
    impl bae_anim::SourceBounds for Fixed {
        fn text(&self, text: &bae_anim::SourceText<'_>) -> Option<bae_anim::SourceRect> {
            let width = text.doc.text.len() as f64 * 10.0;
            Some([-10.0, -20.0, width, 30.0])
        }
        fn shapes(&self, _: &[bae_anim::EvaluatedPrim], _: bool) -> Option<bae_anim::SourceRect> {
            None
        }
    }
    bae_anim::set_source_bounds(std::sync::Arc::new(Fixed));
    let s = stage(|b| {
        let t = b.layer(MAIN, "T", "text");
        b.set(&t, "text:source", doc("Hello"));
        let n = b.layer(MAIN, "N", "null");
        b.expr(
            &n,
            "transform:position",
            Value::Vec3([0.0; 3]),
            r#"var r = thisComp.layer("T").sourceRectAtTime(time, true); [r.left + r.width, r.top + r.height]"#,
        );
        b.expr(&n, "transform:rotation", 0.0, "sourceRectAtTime().width");
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let p = ec.layers[1].transform.position;
    assert_eq!([p.x, p.y], [-10.0 + 50.0, -20.0 + 30.0]);
    assert_eq!(
        ec.layers[1].transform.rotation.z, 100.0,
        "a null is 100 × 100"
    );
}

/// `marker` / `thisComp.marker`: numKeys, key(index), key(comment), nearestKey and
/// the MarkerKey fields; layer marker times are comp time (AE).
#[test]
fn markers_in_expressions() {
    let s = stage(|b| {
        b.prim(&format!("{MAIN}/markers"), PrimType::FOLDER)
            .prim(&format!("{MAIN}/markers/m1"), PrimType::MARKER)
            .set(
                &format!("{MAIN}/markers/m1"),
                "time",
                Value::Time(secs(2.0)),
            )
            .set(&format!("{MAIN}/markers/m1"), "comment", "intro")
            .set(
                &format!("{MAIN}/markers/m1"),
                "duration",
                Value::Time(secs(0.5)),
            );
        let l = b.layer(MAIN, "A", "null");
        b.set(&l, "start_time", Value::Time(secs(1.0)))
            .prim(&format!("{l}/markers"), PrimType::FOLDER)
            .prim(&format!("{l}/markers/a"), PrimType::MARKER)
            .set(&format!("{l}/markers/a"), "time", Value::Time(secs(3.0)))
            .set(&format!("{l}/markers/a"), "comment", "late")
            .prim(&format!("{l}/markers/b"), PrimType::MARKER)
            .set(&format!("{l}/markers/b"), "time", Value::Time(secs(0.5)))
            .set(&format!("{l}/markers/b"), "chapter", "One")
            .expr(
                &l,
                "transform:rotation",
                0.0,
                r#"marker.numKeys * 1000 + marker.key(1).time * 100 + marker.key("late").time * 10
                   + thisComp.marker.key("intro").duration + marker.nearestKey(4).index / 10"#,
            )
            .expr(
                &l,
                "transform:opacity",
                0.0,
                r#"marker.key(1).chapter == "One" && thisComp.marker.numKeys == 1 ? 50 : 0"#,
            );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    // 2 markers; b at layer 0.5 s = comp 1.5 s; "late" at comp 4 s; intro 0.5 s
    // long; the nearest to 4 s is "late", index 2.
    let r = ec.layers[0].transform.rotation.z;
    assert!(
        (r - (2000.0 + 150.0 + 40.0 + 0.5 + 0.2)).abs() < 1e-9,
        "{r}"
    );
    assert_eq!(ec.layers[0].transform.opacity, 50.0);
}

fn rect_path() -> Value {
    Value::Bezier(
        bae_model::BezierPath {
            vertices: vec![
                [100.0, 100.0],
                [300.0, 100.0],
                [300.0, 200.0],
                [100.0, 200.0],
            ],
            in_tangents: vec![[0.0; 2]; 4],
            out_tangents: vec![[0.0; 2]; 4],
            closed: true,
            feather: Vec::new(),
        }
        .into(),
    )
}

/// Path properties: points / tangents / isClosed, pointOnPath at an arc-length
/// percentage (AE 26: 174.9986, 100 on this rectangle), and a path expression
/// returning createPath(…).
#[test]
fn path_property_methods_and_create_path() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "A", "solid");
        b.prim(&format!("{l}/masks"), PrimType::FOLDER)
            .prim(&format!("{l}/masks/m1"), PrimType::MASK)
            .set(&format!("{l}/masks/m1"), "name", "Mask 1")
            .set(&format!("{l}/masks/m1"), "path", rect_path())
            .prim(&format!("{l}/masks/m2"), PrimType::MASK)
            .set(&format!("{l}/masks/m2"), "name", "Mask 2")
            .expr(
                &format!("{l}/masks/m2"),
                "path",
                rect_path(),
                r#"var p = mask("Mask 1").maskPath;
                   createPath(p.points().map(function (v) { return [v[0] + 10, v[1]]; }),
                              p.inTangents(), p.outTangents(), false)"#,
            )
            .expr(
                &l,
                "transform:rotation",
                0.0,
                r#"var p = mask("Mask 1").maskPath; p.points()[1][0] + p.isClosed() * 1000 + p.tangentOnPath(0.875)[1]"#,
            )
            .expr(
                &l,
                "transform:position",
                Value::Vec3([0.0; 3]),
                r#"mask(1).maskPath.pointOnPath(0.125) + mask(1).maskPath.normalOnPath(0.125)"#,
            );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let l = &ec.layers[0];
    assert_eq!(l.transform.rotation.z, 300.0 + 1000.0 - 1.0);
    // (175, 100) plus the normal (0, 1).
    assert!(
        (l.transform.position.x - 175.0).abs() < 0.01,
        "{:?}",
        l.transform.position
    );
    assert!((l.transform.position.y - 101.0).abs() < 0.01);
    let shifted = &l.masks[1].shape;
    assert_eq!(shifted.vertices[0], [110.0, 100.0]);
    assert!(!shifted.closed);
}

/// Shape layer contents: content(name / index) down to a path, a fill and the
/// group's transform, with AE's property names.
#[test]
fn shape_contents_in_expressions() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "S", "shape");
        let g = format!("{l}/contents/g");
        b.prim(&format!("{l}/contents"), PrimType::FOLDER)
            .prim(&g, PrimType::SHAPE_GROUP)
            .set(&g, "name", "Group 1")
            .set(&g, "transform:position", Value::Vec2([40.0, 50.0]))
            .prim(&format!("{g}/contents"), PrimType::FOLDER)
            .prim(&format!("{g}/contents/p"), PrimType::PATH)
            .set(&format!("{g}/contents/p"), "name", "Path 1")
            .set(&format!("{g}/contents/p"), "path", rect_path())
            .prim(&format!("{g}/contents/f"), PrimType::FILL)
            .set(&format!("{g}/contents/f"), "name", "Fill 1")
            .set(&format!("{g}/contents/f"), "color", Value::Color([0.25, 0.5, 1.0, 1.0]))
            .expr(
                &l,
                "transform:rotation",
                0.0,
                r#"var g = content("Group 1");
                   g.content("Path 1").path.points()[1][0] + g.transform.position[1] * 10
                   + content(1).content(2).color[0] * 4 + (g.content(1).path.pointOnPath(0)[0] == 100)"#,
            );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(ec.layers[0].transform.rotation.z, 300.0 + 500.0 + 1.0 + 1.0);
}

/// A stroke's dashes by AE's names (26.2.1): `dash.offset`, the Dashes group
/// by name, match name and number.
#[test]
fn stroke_dashes_in_expressions() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "S", "shape");
        let k = format!("{l}/contents/k");
        let mut offset = AttrSpec::default();
        offset.keyframes.insert(secs(0.0), Keyframe::linear(0.0));
        offset.keyframes.insert(secs(1.0), Keyframe::linear(100.0));
        b.prim(&format!("{l}/contents"), PrimType::FOLDER)
            .prim(&k, PrimType::GRADIENT_STROKE)
            .set(&k, "name", "Stroke 1")
            .set(&k, "dash_1", 7.0)
            .set(&k, "gap_1", 3.0)
            .spec(&k, "dash_offset", offset)
            .expr(
                &l,
                "transform:rotation",
                0.0,
                r#"var k = content("Stroke 1");
                   k.dash.offset + k.dash.dash * 1000 + k("Dashes")("Gap") * 10000
                   + k("ADBE Vector Stroke Dashes")("ADBE Vector Stroke Dash 1") * 100000
                   + k("虚线")(2) * 1000000"#,
            );
    });
    let ec = eval(&s, 0.5);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(ec.layers[0].transform.rotation.z, 3_737_050.0);
}

/// Motion trackers by AE's names (26.2.1): a tracker's track points by name
/// and number (only the ones its type tracks, then the user's), a point's
/// properties by expression name, name, match name and number.
#[test]
fn motion_trackers_in_expressions() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "S", "solid");
        let folder = format!("{l}/motion_trackers");
        let t = format!("{folder}/tracker_1");
        b.prim(&folder, PrimType::FOLDER)
            .prim(&t, PrimType::MOTION_TRACKER)
            .set(&t, "name", "Tracker 1");
        for (point, name, x) in [
            ("point_1", "Track Point 1", 100.0),
            ("point_2", "Track Point 2", 200.0),
            ("custom_point_1", "Mine", 300.0),
        ] {
            let p = format!("{t}/{point}");
            let mut center = AttrSpec::default();
            let at = |x: f64| Keyframe::linear(Value::Vec2([x, 1.0]));
            center.keyframes.insert(secs(0.0), at(x));
            center.keyframes.insert(secs(1.0), at(x + 10.0));
            b.prim(&p, PrimType::TRACK_POINT)
                .set(&p, "name", name)
                .spec(&p, "feature_center", center)
                .set(&p, "attach_point", Value::Vec2([7.0, 8.0]));
        }
        b.expr(
            &l,
            "transform:rotation",
            0.0,
            r#"var t = motionTracker("Tracker 1"), p = t("Track Point 1");
               p.featureCenter[0] + thisLayer("ADBE MTrackers")(1)("Mine")(1)[0] * 1000
               + p("Attach Point")[1] * 1000000 + p("ADBE MTracker Pt Confidence") * 10000000
               + t.numProperties * 10000000000"#,
        );
    });
    let ec = eval(&s, 0.5);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(ec.layers[0].transform.rotation.z, 21_008_305_105.0);
}

/// A Puppet effect's pins by AE's names (26.2.1): `effect("Puppet").arap
/// .mesh("Mesh 1").deform("Puppet Pin 1").position`, by name, translation,
/// match name and number. What the engine or the pin's type hides is counted
/// but cannot be read.
#[test]
fn puppet_pins_in_expressions() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "S", "solid");
        b.prim(&format!("{l}/effects"), PrimType::FOLDER);
        for (effect, engine) in [("Puppet", 2.0), ("Old", 1.0)] {
            let e = format!("{l}/effects/{effect}");
            b.prim(&e, PrimType::EFFECT)
                .set(&e, "match_name", "ADBE FreePin3")
                .set(&e, "name", effect)
                .set(&e, "param:0001", engine)
                .set(&e, "param:0004", 3.0)
                .set(&e, "param:0005", 10.0);
            for (prim, name, kind, mesh, x) in [
                ("pin_2", "Puppet Pin 2", "bend", "", 20.0),
                ("pin_1", "Puppet Pin 1", "position", "", 10.0),
                ("starch_1", "Starch 1", "starch", "", 40.0),
                ("overlap_1", "重叠 1", "overlap", "", 30.0),
                ("pin_3", "Hand", "position", "网格 2", 50.0),
            ] {
                let pin = format!("{e}/{prim}");
                let mut position = AttrSpec::default();
                let at = |x: f64| Keyframe::linear(Value::Vec2([x, 1.0]));
                position.keyframes.insert(secs(0.0), at(x));
                position.keyframes.insert(secs(1.0), at(x + 10.0));
                b.prim(&pin, PrimType::PUPPET_PIN)
                    .set(&pin, "name", name)
                    .set(&pin, "pin_type", Value::Enum(kind.into()))
                    .set(&pin, "mesh", mesh)
                    .set(&pin, "in_front", 50.0)
                    .set(&pin, "rotation", 7.0)
                    .spec(&pin, "position", position);
            }
        }
        // The number of the first that is not so.
        let source = r#"
            var e = thisComp.layer("S").effect("Puppet"), old = thisComp.layer("S").effect("Old");
            var m = e.arap.mesh("Mesh 1"), p = m.deform("Puppet Pin 1"), n = old.arap.mesh(1);
            var fails = function (f) { try { f(); return false; } catch (x) { return true; } };
            [
                p.position[0] === 15 && p.position.valueAtTime(1)[0] === 20,
                m.deform("操控点 1").position[0] === 15,
                e("arap")("Mesh")("网格 1")("变形")(2)("位置")[0] === 15,
                e(4)(2)(1)(5)(2)(4)[0] === 15,
                m.deform(2)("ADBE FreePin3 PosPin Position")[0] === 15,
                e.arap.name === "arap" && e.arap.numProperties === 2,
                m.name === "Mesh 1" && String(m) === "Mesh 1" && m.propertyIndex === 1,
                e.arap.mesh.numProperties === 2 && m.numProperties === 7,
                p.name === "Puppet Pin 1" && p.propertyIndex === 2 && p.numProperties === 6,
                p.pinType == 1 && m.deform(1).pinType == 3,
                p.rotation === undefined && m.deform(1).rotation == 7,
                m.density == 10 && m.expansion == 3 && m.triangles === undefined,
                n.triangles == 350 && n.density === undefined && fails(function () { n("Density"); }),
                m.overlap(1).inFront == 50 && m.overlap("Overlap 1")("Position")[0] === 35,
                m.deform.numProperties === 3 && m.deform("Starch 1").position[0] === 45,
                n.deform.numProperties === 2 && n("Starch")("Starch 1").position[0] === 45,
                m.starch === undefined && fails(function () { m("Starch"); }),
                e.arap.mesh("网格 2").deform("Hand").position[0] === 55,
                e.arap.mesh(2).deform(1).position[0] === 55,
                fails(function () { m.deform("Hand"); }) && fails(function () { m.deform(9); }),
                p.position.propertyGroup(1).name === "Puppet Pin 1",
                p.position.propertyGroup(6).name === "Puppet",
            ].indexOf(false)"#;
        let reader = b.layer(MAIN, "N", "null");
        b.expr(&reader, "transform:rotation", 0.0, source).expr(
            &reader,
            "transform:position",
            Value::Vec3([0.0; 3]),
            r#"thisComp.layer("S").effect("Puppet").arap.mesh("Mesh 1").deform("Puppet Pin 2").position"#,
        );
    });
    let ec = eval(&s, 0.5);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let n = ec.layers.iter().find(|l| &*l.name == "N").unwrap();
    assert_eq!(n.transform.rotation.z, -1.0);
    assert_eq!(n.transform.position.x, 25.0);
}

/// What is below an effect (a paint stroke) has expressions of its own, and
/// they run even when nothing else in the comp has one.
#[test]
fn a_paint_strokes_expression_runs() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "S", "solid");
        let paint = format!("{l}/effects/Paint");
        let stroke = format!("{paint}/brush_1");
        b.prim(&format!("{l}/effects"), PrimType::FOLDER)
            .prim(&paint, PrimType::EFFECT)
            .set(&paint, "match_name", "ADBE Paint")
            .prim(&stroke, PrimType::PAINT_STROKE)
            .set(&stroke, "diameter", 10.0);
        // Past the fast path: JavaScript.
        let source = "var d = 0; for (var i = 0; i < 3; i++) d += time; d + value";
        b.expr(&stroke, "diameter", 10.0, source).expr(
            &stroke,
            "transform:rotation",
            0.0,
            "time * 5",
        );
    });
    let ec = eval(&s, 2.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let stroke = &ec.layers[0].effects[0].children[0];
    assert_eq!(stroke.f64("diameter"), Some(16.0));
    assert_eq!(stroke.f64("transform:rotation"), Some(10.0));
}

/// Shape contents as AE's pick whip writes them in projects: groups called
/// like functions by match name (`("ADBE Vector Group")` is the first
/// group), properties by match name or name, the group's transform too; a
/// path reached so keeps its path methods.
#[test]
fn shape_contents_by_match_name() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "S", "shape");
        let g = format!("{l}/contents/g");
        b.prim(&format!("{l}/contents"), PrimType::FOLDER)
            .prim(&g, PrimType::SHAPE_GROUP)
            .set(&g, "name", "Group 1")
            .set(&g, "transform:position", Value::Vec2([40.0, 50.0]))
            .prim(&format!("{g}/contents"), PrimType::FOLDER)
            .prim(&format!("{g}/contents/p"), PrimType::PATH)
            .set(&format!("{g}/contents/p"), "name", "Path 1")
            .set(&format!("{g}/contents/p"), "path", rect_path())
            .prim(&format!("{g}/contents/f"), PrimType::FILL)
            .set(&format!("{g}/contents/f"), "name", "Fill 1")
            .set(&format!("{g}/contents/f"), "color", Value::Color([0.25, 0.5, 1.0, 1.0]))
            .expr(
                &l,
                "transform:rotation",
                0.0,
                r#"var c = thisLayer("ADBE Root Vectors Group")("ADBE Vector Group")("ADBE Vectors Group");
                   c("ADBE Vector Graphic - Fill")("ADBE Vector Fill Color").value[0] * 4
                   + c(1)("ADBE Vector Shape").pointOnPath(0.875)[1]
                   + thisLayer("Contents")("Group 1")("Contents")("Fill 1")("Color")[2]
                   + thisLayer("ADBE Root Vectors Group")(1)("ADBE Vector Transform Group")("ADBE Vector Position")[1]"#,
            )
            .expr(
                &l,
                "transform:position",
                Value::Vec3([0.0; 3]),
                r#"var q = thisLayer("ADBE Root Vectors Group")(1)("ADBE Vectors Group")(1)("ADBE Vector Shape");
                   q.pointOnPath(0.125) - content(1).content(1).path.pointOnPath(0.125) + q.tangentOnPath(0.125)"#,
            )
            .expr(
                &l,
                "transform:opacity",
                100.0,
                r#"try { thisLayer("ADBE Root Vectors Group")("ADBE Vector Graphic - Stroke"); 0 }
                   catch (e) { 50 }"#,
            );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let l = &ec.layers[0];
    // Fill red 0.25 × 4, the path at 87.5 % (y 175), fill blue 1, group y 50.
    let r = l.transform.rotation.z;
    assert!((r - (1.0 + 175.0 + 1.0 + 50.0)).abs() < 1e-9, "{r}");
    // The same point either way, plus the tangent (1, 0) along the top edge.
    assert!(
        (l.transform.position.x - 1.0).abs() < 1e-9,
        "{:?}",
        l.transform.position
    );
    assert!(
        l.transform.position.y.abs() < 1e-9,
        "{:?}",
        l.transform.position
    );
    // No stroke: AE's error.
    assert_eq!(l.transform.opacity, 50.0);
}

/// Camera, light and material options, AE property names and property groups.
#[test]
fn camera_light_material_and_property_names() {
    let s = stage(|b| {
        let cam = b.layer(MAIN, "Cam", "camera");
        b.set(&cam, "camera:zoom", 1500.0)
            .set(&cam, "camera:depth_of_field", true);
        let light = b.layer(MAIN, "Key", "light");
        b.set(&light, "light:intensity", 80.0)
            .set(&light, "light:casts_shadows", true);
        let solid = b.layer(MAIN, "Plate", "solid");
        b.set(&solid, "three_d", true)
            .set(&solid, "material:accepts_lights", false)
            .prim(&format!("{solid}/masks"), PrimType::FOLDER)
            .prim(&format!("{solid}/masks/m"), PrimType::MASK)
            .set(&format!("{solid}/masks/m"), "name", "Mask 1")
            .set(
                &format!("{solid}/masks/m"),
                "path",
                Value::Bezier(
                    bae_model::BezierPath {
                        vertices: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
                        in_tangents: vec![[0.0; 2]; 3],
                        out_tangents: vec![[0.0; 2]; 3],
                        closed: true,
                        feather: Vec::new(),
                    }
                    .into(),
                ),
            );
        let t = b.layer(MAIN, "Names", "text");
        b.expr(
            &t,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0))),
            r#"var c = thisComp.layer("Cam"), k = thisComp.layer("Key"), p = thisComp.layer("Plate");
               [c.zoom.value, c.cameraOption.zoom.value, c.depthOfField.value, c.irisShape.value,
                k.intensity.value, k.castsShadows.value, p.castsShadows.value, p.acceptsLights.value,
                p.transform.position.name, p.transform.rotation.name, p.mask(1).maskPath.name,
                p.transform.position.propertyGroup(1).name, p.transform.position.propertyGroup(2).name,
                p.mask(1).maskPath.propertyGroup(1).name, p.mask(1).maskPath.propertyGroup(2).name].join("|")"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(
        ec.layers[3].text.as_ref().unwrap().text,
        "1500|1500|1|1|80|1|0|0|Position|Z Rotation|Mask Path|Transform|Plate|Mask 1|Masks"
    );
}

/// footage(name), a footage layer's source, colorDepth / thisProject, NTSC and
/// feet + frames timecode, and fromCompToSurface on a 2D layer.
#[test]
fn footage_project_and_timecodes() {
    let s = stage(|b| {
        b.prim("/project", PrimType::PROJECT)
            .set("/project", "bit_depth", Value::Enum("32".into()))
            .prim("/assets", PrimType::FOLDER)
            .prim("/assets/clip", PrimType::ASSET)
            .set("/assets/clip", "name", "Clip")
            .set("/assets/clip", "kind", Value::Enum("footage".into()))
            .set("/assets/clip", "width", 640.0)
            .set("/assets/clip", "height", 360.0)
            .set("/assets/clip", "duration", Value::Time(secs(4.0)));
        let l = b.layer(MAIN, "Shot", "footage");
        b.set(&l, "source", Value::AssetRef(p("/assets/clip")));
        let t = b.layer(MAIN, "Info", "text");
        b.expr(
            &t,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0))),
            r#"var s = thisComp.layer("Shot");
               [s.source.width, footage("Clip").duration, footage("Clip").name, colorDepth,
                thisProject.bitsPerChannel, timeToNTSCTimecode(61, true), timeToNTSCTimecode(1),
                timeToFeetAndFrames(1, 30), thisComp.ntscDropFrame,
                fromCompToSurface([10, 20])[0] == fromComp([10, 20])[0]].join("|")"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(
        ec.layers[1].text.as_ref().unwrap().text,
        "640|4|Clip|32|32|00;01;01;00|00:00:00:29|0001+14|false|true"
    );
}

/// hasVideo / hasAudio follow the layer's source (a pre-comp has audio when a
/// layer inside it does), and audioLevels exists only on layers with audio.
#[test]
fn audio_levels_and_has_audio() {
    let s = stage(|b| {
        b.prim("/assets", PrimType::FOLDER)
            .prim("/assets/song", PrimType::ASSET)
            .set("/assets/song", "name", "Song")
            .set("/assets/song", "has_video", false)
            .set("/assets/song", "has_audio", true)
            .prim("/assets/clip", PrimType::ASSET)
            .set("/assets/clip", "name", "Clip")
            .comp("/comps/other", "Other");
        let a = b.layer("/comps/other", "Music", "audio");
        b.set(&a, "source", Value::AssetRef(p("/assets/song")));
        let music = b.layer(MAIN, "Music", "audio");
        b.set(&music, "source", Value::AssetRef(p("/assets/song")))
            .set(&music, "audio:levels", Value::Vec2([-6.0, -3.0]));
        let clip = b.layer(MAIN, "Clip", "footage");
        b.set(&clip, "source", Value::AssetRef(p("/assets/clip")));
        let pre = b.layer(MAIN, "Pre", "pre_comp");
        b.set(&pre, "source", Value::PrimRef(p("/comps/other")));
        let t = b.layer(MAIN, "Info", "text");
        b.expr(
            &t,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0))),
            r#"var m = thisComp.layer("Music"), c = thisComp.layer("Clip"), p = thisComp.layer("Pre");
               // Every layer has Audio Levels; without audio they read [0, 0] (AE 26).
               var e = c.audioLevels.value.join(",");
               [m.audioLevels.value.join(","), m.hasAudio, m.hasVideo, m.audioActive, c.hasAudio,
                c.hasVideo, p.hasAudio, p.audioLevels.value.join(","), e].join("|")"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(
        ec.layers[3].text.as_ref().unwrap().text,
        "-6,-3|true|false|true|false|true|true|0,0|0,0"
    );
}

/// evaluate_attribute_traced reports what the value was read from: the
/// attribute itself, same-layer and other-layer properties at the times read,
/// and what nested expressions read; edits to anything else leave it valid.
#[test]
fn traced_attribute_reports_its_reads() {
    use bae_anim::{ExprRead, ReadKind};
    use bae_model::{Change, TimeRange};
    let a = format!("{MAIN}/layers/A");
    let fx = format!("{a}/effects/rate");
    let s = stage(|b| {
        b.layer(MAIN, "A", "null");
        let l = b.layer(MAIN, "B", "null");
        b.expr(
            &l,
            "transform:rotation",
            0.0,
            r#"thisComp.layer("C").transform.scale[0]"#,
        );
        b.layer(MAIN, "C", "null");
        b.prim(&format!("{a}/effects"), PrimType::FOLDER)
            .prim(&fx, PrimType::EFFECT)
            .set(&fx, "match_name", "ADBE Slider Control")
            .set(&fx, "name", "Rate")
            .expr(
                &fx,
                "param:0001",
                0.0,
                r#"var b = thisComp.layer("B");
                   transform.opacity + b.transform.position.valueAtTime(time - 1)[0] + b.transform.rotation
                   + thisComp.layer("C").marker.numKeys"#,
            );
    });
    let mut ev = bae_anim::Evaluator::new();
    let (v, reads) = ev
        .evaluate_attribute_traced(&s, &p(&fx), "param:0001", secs(2.0))
        .unwrap();
    assert_eq!(v, Value::Float(100.0 + 0.0 + 100.0));
    let attr = |prim: &str, attr: &str, t: f64| ExprRead {
        prim: p(prim),
        kind: ReadKind::Attr(attr.into()),
        time: Some(secs(t)),
    };
    let (b, c) = (format!("{MAIN}/layers/B"), format!("{MAIN}/layers/C"));
    for want in [
        attr(&fx, "param:0001", 2.0),
        attr(&a, "transform:opacity", 2.0),
        attr(&b, "transform:position", 1.0),
        attr(&b, "transform:rotation", 2.0),
        attr(&c, "transform:scale", 2.0),
        ExprRead {
            prim: p(&format!("{c}/markers")),
            kind: ReadKind::Subtree,
            time: None,
        },
    ] {
        assert!(reads.contains(&want), "missing {want:?} in {reads:#?}");
    }
    let set = |path: &str, attr: &str| Change::AttrChanged {
        path: p(path),
        attr: attr.into(),
        range: TimeRange::ALL,
    };
    assert!(bae_anim::reads_touched(
        &reads,
        [&set(&c, "transform:scale")]
    ));
    assert!(bae_anim::reads_touched(
        &reads,
        [&set(&a, "transform:opacity")]
    ));
    assert!(!bae_anim::reads_touched(
        &reads,
        [&set(&c, "transform:position")]
    ));
    assert!(!bae_anim::reads_touched(
        &reads,
        [&set(&a, "transform:rotation")]
    ));
    assert!(!bae_anim::reads_touched(
        &reads,
        [&set(&b, "transform:opacity")]
    ));
    // Without an expression: the attribute itself.
    let (_, plain) = ev
        .evaluate_attribute_traced(&s, &p(&c), "transform:scale", secs(2.0))
        .unwrap();
    assert_eq!(plain, vec![attr(&c, "transform:scale", 2.0)]);
}

/// sampleImage reads layer pixels through the shared sample cache: a miss is
/// transparent black and asks for the sample; once the renderer fills it in,
/// the next evaluation reads it.
#[test]
fn sample_image_through_the_sample_cache() {
    let s = stage(|b| {
        b.layer(MAIN, "Plate", "solid");
        let t = b.layer(MAIN, "Info", "text");
        b.expr(
            &t,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0))),
            r#"var c = thisComp.layer("Plate").sampleImage([10, 20], [2, 1], false, 1);
               c.map(function (v) { return Math.round(v * 100) / 100; }).join(",")"#,
        );
    });
    let samples = std::sync::Arc::new(bae_anim::ImageSamples::new());
    let mut ev = bae_anim::Evaluator::new();
    ev.set_image_samples(Some(samples.clone()));
    let ec = ev.evaluate_comp(&s, &p(MAIN), secs(0.0)).unwrap();
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(ec.layers[1].text.as_ref().unwrap().text, "0,0,0,0");
    let taken = samples.take_requests();
    assert_eq!(taken.keys.len(), 1);
    let key = &taken.keys[0];
    assert_eq!(key.layer, p(&format!("{MAIN}/layers/Plate")));
    assert_eq!((key.time, key.post_effect), (secs(1.0), false));
    // [10, 20] is the middle of a pixel (AE 26.2.1), not its corner.
    assert_eq!(key.area(), [8.5, 19.5, 12.5, 21.5]);
    samples.fulfil(taken.generation, key.clone(), [1.0, 0.5, 0.25, 0.75]);
    let ec = ev.evaluate_comp(&s, &p(MAIN), secs(0.0)).unwrap();
    assert_eq!(ec.layers[1].text.as_ref().unwrap().text, "1,0.5,0.25,0.75");
    assert!(!samples.is_waiting());
}

/// A live drag's values (overrides) reach everything that depends on them —
/// children through parenting, expressions reading them — without changing the
/// stage; clearing them shows the committed values again.
#[test]
fn overrides_show_uncommitted_values_everywhere() {
    use bae_anim::{AttrOverride, Evaluator};
    use bae_model::AttrSpec;
    let s = stage(|b| {
        let parent = b.layer(MAIN, "P", "null");
        let child = b.layer(MAIN, "C", "null");
        b.set(&child, "parent", Value::PrimRef(p(&parent))).set(
            &child,
            "transform:position",
            Value::Vec3([10.0, 0.0, 0.0]),
        );
        let reader = b.layer(MAIN, "R", "null");
        b.expr(
            &reader,
            "transform:rotation",
            0.0,
            r#"thisComp.layer("P").transform.position[0]"#,
        );
    });
    let parent = p(&format!("{MAIN}/layers/P"));
    let mut ev = Evaluator::new();
    let world_x = |ev: &mut Evaluator| {
        let ec = ev.evaluate_comp(&s, &p(MAIN), Time::ZERO).unwrap();
        (
            ec.layers[1].world_matrix.w_axis.x,
            ec.layers[2].transform.rotation.z,
        )
    };
    assert_eq!(world_x(&mut ev), (10.0, 0.0));
    ev.set_overrides(vec![AttrOverride {
        prim: parent.clone(),
        attr: "transform:position".into(),
        spec: AttrSpec {
            value: Some(Value::Vec3([100.0, 0.0, 0.0])),
            ..Default::default()
        },
    }]);
    assert_eq!(
        world_x(&mut ev),
        (110.0, 100.0),
        "child and expression follow"
    );
    ev.set_overrides(Vec::new());
    assert_eq!(world_x(&mut ev), (10.0, 0.0), "committed values again");
}

/// Expression Selector (AE-TXT-076): the Amount expression runs once per
/// unit with `textIndex`, `textTotal` and `selectorValue` (the selectors above
/// it, 0–100); a Wiggly Selector gets the time.
#[test]
fn expression_selectors_run_per_text_unit() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "t", "text");
        b.set(
            &l,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("abcd", "Arial", 40.0))),
        );
        let animators = format!("{l}/animators");
        let a = format!("{animators}/a1");
        b.prim(&animators, PrimType::FOLDER)
            .prim(&a, PrimType::TEXT_ANIMATOR)
            .set(&a, "animator:position", Value::Vec3([0.0, 10.0, 0.0]));
        // Range over the first half (Add), then an expression reading it.
        let range = format!("{a}/range_1");
        b.prim(&range, PrimType::TEXT_SELECTOR)
            .set(&range, "end", 50.0);
        let ex = format!("{a}/expression_1");
        b.prim(&ex, PrimType::TEXT_SELECTOR)
            .set(&ex, "selector_type", Value::Enum("expression".into()))
            .set(&ex, "mode", Value::Enum("intersect".into()))
            .expr(
                &ex,
                "amount",
                100.0,
                "selectorValue[0] * textIndex / textTotal + (textTotal == 4 ? 0 : 1000)",
            );
        let wiggly = format!("{a}/wiggly_1");
        b.prim(&wiggly, PrimType::TEXT_SELECTOR).set(
            &wiggly,
            "selector_type",
            Value::Enum("wiggly".into()),
        );
    });
    let ec = eval(&s, 1.5);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let selectors = &ec.layers[0].text_animators[0].children;
    let Some(Value::FloatList(values)) = selectors[1].get("values") else {
        panic!("{:?}", selectors[1]);
    };
    let first: Vec<f64> = values.chunks(3).map(|c| c[0]).collect();
    assert_eq!(first, [0.25, 0.5, 0.0, 0.0]);
    assert_eq!(selectors[2].f64("time"), Some(1.5));
    // Outside Expression Selectors the names do not exist (AE).
    let s2 = stage(|b| {
        let l = b.layer(MAIN, "n", "null");
        b.expr(&l, "transform:rotation", 0.0, "textIndex");
    });
    assert!(!eval(&s2, 0.0).errors.is_empty());
}

/// What AE's own presets rely on: `Intl.NumberFormat` (strings as AE 26.2.1
/// gives them: each checked on a Source Text in AE 26.2.1 on macOS,
/// 2026-12-19), `Group`, a text animator's groups, and properties inside
/// arrays where numbers are needed.
/// `Intl.NumberFormat` outside en, de and fr where BAE gives AE's strings
/// (AE 26.2.1 on macOS, 2026-12-19, each on a Source Text). The rest is
/// listed in `docs/spec/ae/expressions-compat.md` under known differences.
#[test]
fn intl_matches_ae_outside_en_de_fr() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "t", "text");
        b.expr(
            &l,
            "text:source",
            doc(""),
            r#"const f = (l, o, x) => new Intl.NumberFormat(l, o).format(x);
            [f("ja-JP", {}, 1234567.891), f("zh-CN", {}, 1234567.891), f("en-GB", {}, 1234567.891),
             f(undefined, {}, 1234.5), (1234.5).toLocaleString(),
             f("en-US", { signDisplay: "exceptZero" }, 0)].join("|")"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(
        ec.layers[0].text.as_ref().unwrap().text,
        [
            "1,234,567.891",
            "1,234,567.891",
            "1,234,567.891",
            "1,234.5",
            "1,234.5",
            "0",
        ]
        .join("|")
    );
}

#[test]
fn preset_idioms_run_as_in_ae() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "t", "text");
        let animators = format!("{l}/animators");
        let a = format!("{animators}/a1");
        b.prim(&animators, PrimType::FOLDER)
            .prim(&a, PrimType::TEXT_ANIMATOR)
            .set(&a, "name", "Animator 1")
            .set(&a, "animator:position", Value::Vec3([0.0, 10.0, 0.0]))
            .expr(
                &a,
                "animator:skew",
                0.0,
                "thisProperty.propertyGroup(2).property.position[1] + 1",
            );
        let fx = format!("{l}/effects/r");
        b.prim(&format!("{l}/effects"), PrimType::FOLDER)
            .prim(&fx, PrimType::EFFECT)
            .set(&fx, "match_name", "ADBE Slider Control")
            .set(&fx, "name", "R")
            .set(&fx, "param:0001", 20.0)
            .prim(&format!("{l}/masks"), PrimType::FOLDER)
            .prim(&format!("{l}/masks/m"), PrimType::MASK)
            .expr(
                &format!("{l}/masks/m"),
                "path",
                rect_path(),
                r#"const r = effect("R")(1); createPath([[0, -r], [r, 0], [0, r]], [], [], true)"#,
            )
            .expr(
                &l,
                "transform:position",
                Value::Vec3([0.0; 3]),
                r#"[effect("R")(1), 5]"#,
            );
        b.expr(
            &l,
            "text:source",
            doc(""),
            r#"const f = (l, o, x) => new Intl.NumberFormat(l, o).format(x);
            const pad = { minimumIntegerDigits: 7, maximumFractionDigits: 2, minimumFractionDigits: 2, useGrouping: "always" };
            const money = (c, d) => ({ minimumIntegerDigits: 4, maximumFractionDigits: 2, minimumFractionDigits: 2,
                                       useGrouping: "always", style: "currency", currency: c, currencyDisplay: d });
            const skew = text.animator(1).property.skew;
            [f("en-US", pad, -0), f("fr-FR", pad, -0), f("de-DE", { ...pad, useGrouping: "" }, -0),
             f("de-DE", {}, 1234567.891), f("en-US", money("USD", "code"), -0), f("fr-FR", money("GBP", "symbol"), 1234.5),
             f("de-DE", money("EUR", "narrowSymbol"), 1234.5), f("en-US", { style: "currency", currency: "JPY" }, 1234.5),
             f("fr-FR", { style: "percent" }, 0.256), (1234.5).toLocaleString("de-DE"),
             f("en-US", { maximumFractionDigits: 2 }, 1.005), f("en-US", { maximumFractionDigits: 2 }, 1e21),
             f("en-US", { maximumFractionDigits: 0 }, -2.5), f("en-US", { minimumIntegerDigits: 3 }, 5),
             thisLayer.text instanceof Group,
             [1, 2, 3, 4].map((n) => skew.propertyGroup(n).name).join("/")].join("|")"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let l = &ec.layers[0];
    assert_eq!(
        l.text.as_ref().unwrap().text,
        [
            "-0,000,000.00",
            "-0\u{202f}000\u{202f}000,00",
            "-0000000,00",
            "1.234.567,891",
            "-USD\u{a0}0,000.00",
            "1\u{202f}234,50\u{a0}£GB",
            "1.234,50\u{a0}€",
            "¥1,235",
            "26\u{a0}%",
            "1.234,5",
            "1.01",
            "1,000,000,000,000,000,000,000",
            "-3",
            "005",
            "true",
            "Properties/Animator 1/Animators/Text",
        ]
        .join("|")
    );
    assert_eq!(l.text_animators[0].f64("animator:skew"), Some(11.0));
    assert_eq!(l.masks[0].shape.vertices[1], [20.0, 0.0]);
    assert_eq!(l.transform.position.x, 20.0);
}

/// QuickJS turns properties inside an expression's result into their values
/// (`[effect("R")(1), 5]`, as AE's presets write it), not only a property
/// that is the whole result.
#[test]
fn properties_in_a_result_array_are_values_in_javascript() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "t", "solid");
        let fx = format!("{l}/effects/r");
        b.prim(&format!("{l}/effects"), PrimType::FOLDER)
            .prim(&fx, PrimType::EFFECT)
            .set(&fx, "match_name", "ADBE Slider Control")
            .set(&fx, "name", "R")
            .set(&fx, "param:0001", 20.0)
            .expr(
                &l,
                "transform:position",
                Value::Vec3([0.0; 3]),
                r#"[effect("R")(1), 5]"#,
            );
    });
    bae_anim::set_compiled_expressions(false);
    let ec = eval(&s, 0.0);
    bae_anim::set_compiled_expressions(true);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let position = &ec.layers[0].transform.position;
    assert_eq!((position.x, position.y), (20.0, 5.0));
}

/// The project facts expressions read follow edits of the project and its
/// footage after `invalidate`; a layer edit keeps them (they are not rebuilt
/// for every nudge).
#[test]
fn project_facts_follow_their_own_edits() {
    let mut s = stage(|b| {
        b.prim("/project", PrimType::PROJECT)
            .set("/project", "bit_depth", Value::Enum("8".into()))
            .prim("/assets", PrimType::FOLDER)
            .prim("/assets/clip", PrimType::ASSET)
            .set("/assets/clip", "name", "Clip")
            .set("/assets/clip", "width", 640.0);
        let t = b.layer(MAIN, "Info", "text");
        b.expr(
            &t,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0))),
            r#"[thisProject.bitsPerChannel, footage("Clip").width].join("|")"#,
        );
        b.layer(MAIN, "Other", "null");
    });
    let comp = p(MAIN);
    let mut ev = bae_anim::Evaluator::new();
    let text = |ev: &mut bae_anim::Evaluator, s: &Stage| {
        ev.evaluate_comp(s, &comp, Time::ZERO).unwrap().layers[0]
            .text
            .as_ref()
            .unwrap()
            .text
            .clone()
    };
    assert_eq!(text(&mut ev, &s), "8|640");
    let author = AuthorId::new("user:test").unwrap();
    let edit = |s: &mut Stage, path: &str, attr: &str, value: Value| {
        s.transact(&author, "edit", |tx| {
            tx.apply(bae_model::Op::SetValue {
                path: p(path),
                attr: attr.into(),
                value: Some(value),
            })
        })
        .unwrap()
        .1
    };
    let e = edit(
        &mut s,
        "/comps/main/layers/Other",
        "transform:rotation",
        Value::Float(9.0),
    );
    ev.invalidate(&e);
    assert_eq!(text(&mut ev, &s), "8|640");
    let e = edit(&mut s, "/project", "bit_depth", Value::Enum("32".into()));
    ev.invalidate(&e);
    assert_eq!(text(&mut ev, &s), "32|640");
    let e = edit(&mut s, "/assets/clip", "width", Value::Float(1280.0));
    ev.invalidate(&e);
    assert_eq!(text(&mut ev, &s), "32|1280");
}

/// What the Rust path compiles beyond the compat cases (statements, `switch`,
/// seeded random numbers, shape contents, keys, logic) gives exactly what
/// JavaScript gives, inside and outside the keys.
#[test]
fn gauss_random_survives_reading_other_expressions() {
    let s = stage(|b| {
        let other = b.layer(MAIN, "other", "null");
        b.expr(&other, "transform:rotation", 0.0, "random() * 0 + 5");
        let l = b.layer(MAIN, "a", "null");
        b.expr(
            &l,
            "transform:rotation",
            0.0,
            "seedRandom(1, true); var g = gaussRandom(); var o = thisComp.layer('other').transform.rotation.valueAtTime(0.5); \
             var h = gaussRandom(); seedRandom(1, true); gaussRandom(); (gaussRandom() === h && o === 5) ? 1 : 0",
        );
    });
    for compiled in [false, true] {
        bae_anim::set_compiled_expressions(compiled);
        let comp = eval(&s, 0.0);
        bae_anim::set_compiled_expressions(true);
        assert!(comp.errors.is_empty(), "{:?}", comp.errors);
        assert_eq!(comp.layers[1].transform.rotation.z, 1.0);
    }
}

#[test]
fn let_and_const_match_javascript() {
    // Compiled (JavaScript-engine projects): block scopes, shadowing.
    let compiled: &[&str] = &[
        "let a = 5; a",
        "const a = 2, b = a * 3; b + time",
        "let a = 1; { let a = 2; a } a",
        "let x; x = 4; x + 1",
        "let a = value; if (time > 1) { const b = a * 2; a = b; } a",
        "var v = 1; { let w = v + 1; v = w * 2; } v",
        "function g() { var h = () => arguments[0]; return h(9); } g(4)",
        "var fs = []; for (let i = 0; i < 3; i++) fs.push(function () { return i; }); fs[0]() + fs[1]() * 10 + fs[2]() * 100",
    ];
    // Left to JavaScript, which reports the errors: temporal dead zone, a
    // const assigned, a lone declaration; `this`.
    let javascript: &[&str] = &[
        "let a = b + 1; let b = 2; a",
        "let a = a + 1; a",
        "{ c; } let c = 1; c",
        "const a = 5; a = 6; a",
        "if (time > 0) let x = 1; 2",
        "var o = { v: 3, f: function () { return [1].map(x => this.v)[0]; } }; o.f()",
    ];
    for src in compiled {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for src in javascript {
        assert!(
            !bae_anim::expression_compiles(src),
            "left to JavaScript: {src}"
        );
    }
    for src in compiled.iter().chain(javascript) {
        let s = stage(|b| {
            let p = b.layer(MAIN, "p", "solid");
            let mut spec = AttrSpec::default();
            spec.keyframes.insert(secs(1.0), Keyframe::linear(10.0));
            spec.keyframes.insert(secs(2.0), Keyframe::linear(70.0));
            spec.expression = Some(Expression::new(*src));
            b.spec(&p, "transform:rotation", spec);
        });
        for t in [0.0, 1.5, 3.0] {
            let run = |on: bool| {
                bae_anim::set_compiled_expressions(on);
                let ec = eval(&s, t);
                bae_anim::set_compiled_expressions(true);
                let error = ec.errors.first().map(|e| (e.message.clone(), e.line));
                (ec.layers[0].transform.rotation.z, error)
            };
            assert_eq!(run(false), run(true), "{src} at {t}");
        }
    }
}

/// AE's JavaScript reads a number that starts with 0 in eights, unless it has
/// an 8 or a 9.
#[test]
fn numbers_that_start_with_zero() {
    for (source, value) in [
        ("2 * 010 * 010", 128.0),
        ("010 + 1", 9.0),
        ("09 + 00 + 0.5 + 0", 9.5),
        ("0 + 10", 10.0),
    ] {
        let s = stage(|b| {
            let layer = b.layer(MAIN, "a", "null");
            b.expr(&layer, "transform:rotation", 7.0, source);
        });
        let comp = eval(&s, 0.0);
        assert!(comp.errors.is_empty(), "{source}: {:?}", comp.errors);
        assert_eq!(comp.layers[0].transform.rotation.z, value, "{source}");
    }
}

#[test]
fn compiled_expressions_match_javascript() {
    let exprs: &[&str] = &[
        "var a = 3, b; b = a * 2; if (b > 5) { b += 1 } else b = 0; b",
        "1 / Math.round(-0.4) < 0 ? 1 : 2",
        "1 / Math.round(-0.5) < 0 ? 1 : 2",
        "var d = Math.floor(time * 2) % 3; switch (d) { case 0: 10; break; case 1: 20; default: 30 }",
        "switch ('x') { case 'y': 1; break; default: 2; case 'z': 3 }",
        "time > 1 && time < 3 ? value * 2 : -value",
        "(index === 2) + (thisLayer.name == 'Rig') * 10 + !false",
        "random() * 100 + random(5) + random(2, 4) + random([1, 2], [3, 5])[1]",
        "seedRandom(7, true); random(10, 20) + gaussRandom(0, 1)",
        "seedRandom(index); [random(100), random(100)][0]",
        "seedRandom(3); wiggle(2, 30)",
        "thisComp.layer('Ref').transform.rotation.wiggle(2, 10)",
        "noise(time * 3) * 50",
        "numKeys + key(1).time + key(2).value + key(numKeys).index",
        "inPoint + outPoint * 2 + startTime + width / 10 + thisComp.pixelAspect",
        "var g = thisComp.layer('Rig').content('Group 1'), r = g.content('Rect 1'); r.size[0] + r.roundness + g.transform.position[1]",
        "var c = thisComp.layer('Rig').content(1); c.content('Repeater 1').copies * 10 + c.content(1).size[1] + (c.name == 'Group 1')",
        "toComp([10, 20])[0] + fromComp([0, 0])[1] + thisComp.layer('Ref').toWorld([1, 1])[0]",
        "clamp(value, 20, 60) + length([3, 4]) + length(10, 4)",
        "var v = thisComp.layer('Ref').transform.rotation.valueAtTime(time - 0.5); v / 2",
    ];
    let s = stage(|b| {
        let r = b.layer(MAIN, "Ref", "null");
        let mut rot = AttrSpec::default();
        rot.keyframes.insert(secs(0.0), Keyframe::linear(0.0));
        rot.keyframes.insert(secs(2.0), Keyframe::linear(90.0));
        rot.expression = Some(Expression::new("value + 5"));
        b.spec(&r, "transform:rotation", rot);
        let l = b.layer(MAIN, "Rig", "shape");
        let g = format!("{l}/contents/g");
        b.prim(&format!("{l}/contents"), PrimType::FOLDER)
            .prim(&g, PrimType::SHAPE_GROUP)
            .set(&g, "name", "Group 1")
            .set(&g, "transform:position", Value::Vec2([40.0, 50.0]))
            .prim(&format!("{g}/contents"), PrimType::FOLDER)
            .prim(&format!("{g}/contents/r"), PrimType::RECT)
            .set(&format!("{g}/contents/r"), "name", "Rect 1")
            .set(
                &format!("{g}/contents/r"),
                "size",
                Value::Vec2([120.0, 80.0]),
            )
            .set(&format!("{g}/contents/r"), "roundness", 6.0)
            .prim(&format!("{g}/contents/rep"), PrimType::SHAPE_OPERATOR)
            .set(&format!("{g}/contents/rep"), "name", "Repeater 1")
            .set(
                &format!("{g}/contents/rep"),
                "operator",
                Value::Enum("repeater".into()),
            )
            .set(&format!("{g}/contents/rep"), "repeater:copies", 4.0);
        let mut keyed = AttrSpec::default();
        keyed.keyframes.insert(secs(1.0), Keyframe::linear(10.0));
        keyed.keyframes.insert(secs(2.0), Keyframe::linear(70.0));
        keyed.keyframes.insert(secs(3.0), Keyframe::linear(40.0));
        b.spec(&l, "transform:rotation", keyed);
        for (i, src) in exprs.iter().enumerate() {
            let p = b.layer(MAIN, &format!("p{i}"), "solid");
            let mut spec = AttrSpec::default();
            spec.keyframes.insert(secs(1.0), Keyframe::linear(10.0));
            spec.keyframes.insert(secs(2.0), Keyframe::linear(70.0));
            spec.expression = Some(Expression::new(*src));
            b.spec(&p, "transform:rotation", spec);
        }
    });
    for src in exprs {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for t in [0.0, 0.4, 1.0, 1.37, 2.5, 3.9] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert!(js.errors.is_empty(), "at {t}: {:?}", js.errors);
        assert!(fast.errors.is_empty(), "at {t}: {:?}", fast.errors);
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            let (x, y) = (a.transform.rotation.z, b.transform.rotation.z);
            assert!(
                (x - y).abs() <= 1e-9 * (1.0 + x.abs()),
                "{} at {t}: js {x} compiled {y}",
                a.path
            );
        }
    }
}

/// A compiled expression reading nothing that changes with time is computed
/// once and reused at later frames, and computed again after an edit it
/// reads (a value, a layer renamed so another one takes the name).
#[test]
fn time_invariant_expressions_follow_edits() {
    let mut s = stage(|b| {
        let a = b.layer(MAIN, "A", "null");
        b.set(&a, "transform:rotation", 10.0);
        let other = b.layer(MAIN, "Other", "null");
        b.set(&other, "transform:rotation", 5.0);
        let l = b.layer(MAIN, "B", "null");
        b.expr(
            &l,
            "transform:rotation",
            0.0,
            "thisComp.layer('A').transform.rotation * 2",
        )
        .expr(
            &l,
            "transform:opacity",
            0.0,
            "thisComp.layer('A').transform.rotation + time * 10",
        );
    });
    let comp = p(MAIN);
    let mut ev = bae_anim::Evaluator::new();
    let b = |ev: &mut bae_anim::Evaluator, s: &Stage, t: f64| {
        let l = ev.evaluate_comp(s, &comp, secs(t)).unwrap().layers[2].clone();
        (l.transform.rotation.z, l.transform.opacity)
    };
    assert_eq!(b(&mut ev, &s, 0.0), (20.0, 10.0));
    assert_eq!(b(&mut ev, &s, 1.0), (20.0, 20.0));
    let author = AuthorId::new("user:test").unwrap();
    let edit = |s: &mut Stage, path: &str, attr: &str, value: Value| {
        s.transact(&author, "edit", |tx| {
            tx.apply(bae_model::Op::SetValue {
                path: p(path),
                attr: attr.into(),
                value: Some(value),
            })
        })
        .unwrap()
        .1
    };
    let e = edit(
        &mut s,
        "/comps/main/layers/A",
        "transform:rotation",
        Value::Float(30.0),
    );
    ev.invalidate(&e);
    assert_eq!(b(&mut ev, &s, 2.0), (60.0, 50.0));
    let e = edit(
        &mut s,
        "/comps/main/layers/A",
        "name",
        Value::String("X".into()),
    );
    ev.invalidate(&e);
    let e = edit(
        &mut s,
        "/comps/main/layers/Other",
        "name",
        Value::String("A".into()),
    );
    ev.invalidate(&e);
    assert_eq!(b(&mut ev, &s, 3.0), (10.0, 35.0));
}

/// Text compiled: strings, numbers written as JavaScript writes them,
/// `toFixed` (an exact half rounds away from zero), string methods on UTF-16
/// indices, another layer's `sourceText`, numbers and booleans on Source
/// Text; Expression Selectors with `textIndex`, `textTotal`, `selectorValue`
/// and per-unit random numbers. Everything equals JavaScript.
#[test]
fn try_source_rect_and_string_methods_match_javascript() {
    // Source Text results.
    let texts: &[&str] = &[
        "'a b  c'.split(' ')[2] + '|' + 'a,b,c'.split(',').length + '|' + 'abc'.split('').join('-') + '|' + 'x'.split().length + '|' + ''.split('').length",
        "'a,b,c,d'.split(',', 2).join('+') + '|' + 'a,b'.split(',', 0).length",
        "'  pad\\t'.trim() + '|' + '\\u00a0x\\ufeff'.trim().length + '|' + '\\u0085y'.trim().length",
        "'\\x41\\u0042' + '\\b\\f\\v\\0'.length + '\\u4e16'.length",
        "'banana'.lastIndexOf('an') + ' ' + 'banana'.lastIndexOf('an', 2) + ' ' + 'banana'.lastIndexOf('x') + ' ' + 'ab'.lastIndexOf('') + ' ' + 'ab'.lastIndexOf('b', -5)",
        "'Hello World'.replace('o', '0') + '|' + 'abc'.replace('', '-') + '|' + 'abc'.replace('z', 'y')",
        // These run in JavaScript (a `$` pattern, an array of booleans).
        "'a'.replace('a', '$&$&')",
        "[time < 1, 2].join()",
        "[1, 2.5, 3].join(' / ') + '|' + [4, 5].join()",
        "try { thisComp.layer('Src').text.sourceText + '!' } catch (e) { 'err' }",
        "try { thisComp.layer('nope').name } catch (e) { 'caught' }",
        "try { thisComp.layer('nope').name } catch { 'caught' }",
        "'abc'.includes('b') + '|' + 'abc'.includes('a', 1) + '|' + 'abc'.includes('') + '|' + 'abc'.startsWith('b', 1) + '|' + 'abc'.endsWith('b', 2) + '|' + 'abc'.endsWith('abcd')",
        "'5'.padStart(3, '0') + '|' + 'ab'.padEnd(5, 'xy') + '|' + 'ab'.padStart(1) + '|' + 'ab'.padStart(4) + '|' + 'ab'.padEnd(4, '') + '|' + '-'.repeat(3) + '|' + 'x'.repeat(0)",
        "'A'.charCodeAt(0) + ' ' + 'A'.charCodeAt(5) + ' ' + '世'.charCodeAt() + '|' + 'a'.concat('b', 1, true) + '|' + String.fromCharCode(72, 105, 65536 + 33)",
        "var s = thisComp.layer('Src').text.sourceText.value; s.split('世')[0] + s.split('世').length",
    ];
    // Numbers.
    let numbers: &[&str] = &[
        "try { value * 2 } catch (e) { 0 }",
        "var x = 1; try { x = 2; } catch (e) { x = 3; } x",
        "try { throw 5 } catch (e) { 9 }",
        "var a = 1; try { a = thisComp.layer('Src').sourceRectAtTime().width } catch { a = 2 } a",
        "('abc'.includes('c') ? 7 : 3) + 'abc'.charCodeAt(1) + 'x'.repeat(2).length",
        "var r = thisComp.layer('Src').sourceRectAtTime(); r.width + r.height * 2 + r.top + r.left",
        "thisComp.layer('Src').sourceRectAtTime(time, true).top + sourceRectAtTime().width + sourceRectAtTime(0).height",
        "'a-b-c'.split('-').length * 10 + 'abcabc'.lastIndexOf('c')",
    ];
    for src in texts.iter().chain(numbers) {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for src in [
        "try { 1 } finally { 2 }",
        "'abc'.replace(/b/, 'x')",
        "try { 1 } catch (if) { 2 }",
        "'\\01'",
        "'\\u{41}'",
        "'\\ud83d\\ude00'",
    ] {
        assert!(
            !bae_anim::expression_compiles(src),
            "left to JavaScript: {src}"
        );
    }
    let s = stage(|b| {
        let src = b.layer(MAIN, "Src", "text");
        b.set(
            &src,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("你好世界Abc", "Arial", 40.0))),
        );
        for (i, src) in texts.iter().enumerate() {
            let l = b.layer(MAIN, &format!("t{i}"), "text");
            b.expr(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Own", "Arial", 40.0))),
                src,
            );
        }
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
    });
    for t in [0.0, 0.5, 1.25] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert!(js.errors.is_empty(), "at {t}: {:?}", js.errors);
        assert_eq!(js.errors, fast.errors, "at {t}");
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            assert_eq!(
                a.text.as_ref().map(|t| &t.text),
                b.text.as_ref().map(|t| &t.text),
                "{} at {t}",
                a.path
            );
            assert_eq!(
                a.transform.rotation.z, b.transform.rotation.z,
                "{} at {t}",
                a.path
            );
        }
    }
}

#[test]
fn loops_markers_and_time_functions_match_javascript() {
    // Numbers, on layers with markers and keyframes.
    let numbers: &[&str] = &[
        "var s = 0; for (var i = 0; i < 10; i++) { if (i == 3) continue; if (i == 7) break; s += i; } s",
        "var s = 0, i = 0; while (i < 5) { s += i * i; i += 1; } s",
        "var n = 0; do { n++; } while (n < 3); n",
        "var n = 10; do n--; while (false) n",
        "var s = 0; for (var i = 0; i < 3; i++) { let x; if (i == 0) x = 5; s = s + (x || 1); } s",
        "var s = 0; for (var i = 0; i < 6; i++) { switch (i % 3) { case 0: continue; case 1: s += 10; break; default: s += 1; } s += 100; } s",
        "var s = 0; switch (1) { case 1: for (var i = 0; i < 9; i++) { if (i > 2) break; s += i; } s += 50; } s",
        "var s = 0; for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) { if (j > i) break; s += 1; } s",
        "var s = 0; for (;;) { s++; if (s > 4) break; } s",
        "var i = 5; var a = i++; var b = ++i; var c = i--; var d = --i; a * 1000 + b * 100 + c * 10 + d",
        "var x = 7; x %= 4; x",
        "var t = posterizeTime(4); t + time * 10",
        "posterizeTime(3); value",
        "posterizeTime(5); random() + wiggle(2, 10)",
        "posterizeTime(0); time + 1",
        "posterizeTime(-1) + time",
        "framesToTime(12) + framesToTime(12, 24) * 10 + timeToFrames() * 100",
        "timeToFrames(1.5, 24, true) + timeToFrames(0.1 * 3, 10) * 10 + timeToFrames(time, 30, true) * 100",
        "marker.numKeys * 1000 + marker.key(1).time * 100 + marker.key('late').time * 10 + thisComp.marker.key('intro').duration + marker.nearestKey(time).index / 10",
        "thisComp.marker.nearestKey(time).time + (marker.key(2).protectedRegion ? 1 : 0) + (marker.key(1).eventCuePoint ? 10 : 0)",
        "nearestKey(time).time * 10 + nearestKey(time).index + thisProperty.nearestKey(2).value",
        "var n = 0; for (var i = 1; i <= marker.numKeys; i++) n += marker.key(i).time; n",
    ];
    let texts: &[&str] = &[
        "var s = ''; for (var i = 0; i < 3; i++) s += i; s",
        "marker.key(1).comment + '|' + marker.key(1).chapter + '|' + thisComp.marker.key(1).value + '|' + marker.key(2).url + marker.key(2).cuePointName + marker.key(2).frameTarget",
        "var w = thisComp.layer('Src').text.sourceText.value.split(' '); var s = ''; for (var i = w.length - 1; i >= 0; i--) s += w[i] + (i ? ' ' : ''); s",
    ];
    for src in numbers.iter().chain(texts) {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for src in [
        "for (var k in [1, 2]) {}",
        "outer: for (;;) break outer;",
        "undeclared++",
        "const c = 1; c++",
        "for (var i = 0; i < 2; i++, i++) {}",
    ] {
        assert!(
            !bae_anim::expression_compiles(src),
            "left to JavaScript: {src}"
        );
    }
    let marked = |b: &mut B<'_, '_>, l: &str| {
        b.set(l, "start_time", Value::Time(secs(0.25)))
            .prim(&format!("{l}/markers"), PrimType::FOLDER)
            .prim(&format!("{l}/markers/a"), PrimType::MARKER)
            .set(&format!("{l}/markers/a"), "time", Value::Time(secs(3.0)))
            .set(&format!("{l}/markers/a"), "comment", "late")
            .prim(&format!("{l}/markers/b"), PrimType::MARKER)
            .set(&format!("{l}/markers/b"), "time", Value::Time(secs(0.5)))
            .set(&format!("{l}/markers/b"), "chapter", "One")
            .set(&format!("{l}/markers/b"), "url", "u")
            .set(&format!("{l}/markers/b"), "cue_point_name", "cue")
            .set(&format!("{l}/markers/b"), "frame_target", "f")
            .set(&format!("{l}/markers/b"), "protected_region", true);
    };
    let s = stage(|b| {
        b.set(MAIN, "display_start_time", Value::Time(secs(2.0)))
            .prim(&format!("{MAIN}/markers"), PrimType::FOLDER)
            .prim(&format!("{MAIN}/markers/m1"), PrimType::MARKER)
            .set(
                &format!("{MAIN}/markers/m1"),
                "time",
                Value::Time(secs(2.0)),
            )
            .set(&format!("{MAIN}/markers/m1"), "comment", "intro")
            .set(
                &format!("{MAIN}/markers/m1"),
                "duration",
                Value::Time(secs(0.5)),
            )
            .prim(&format!("{MAIN}/markers/m2"), PrimType::MARKER)
            .set(
                &format!("{MAIN}/markers/m2"),
                "time",
                Value::Time(secs(0.75)),
            );
        let src = b.layer(MAIN, "Src", "text");
        b.set(
            &src,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("one two three", "Arial", 40.0))),
        );
        for (i, src) in texts.iter().enumerate() {
            let l = b.layer(MAIN, &format!("t{i}"), "text");
            marked(b, &l);
            b.expr(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Own", "Arial", 40.0))),
                src,
            );
        }
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            marked(b, &l);
            let mut rotation = AttrSpec::default();
            rotation.keyframes.insert(secs(1.0), Keyframe::linear(0.0));
            rotation
                .keyframes
                .insert(secs(3.0), Keyframe::linear(100.0));
            rotation.expression = Some(Expression::new(*src));
            b.spec(&l, "transform:rotation", rotation);
        }
    });
    for t in [0.0, 0.4, 1.25, 2.6, 3.9] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert!(js.errors.is_empty(), "at {t}: {:?}", js.errors);
        assert_eq!(js.errors, fast.errors, "at {t}");
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            assert_eq!(
                a.text.as_ref().map(|t| &t.text),
                b.text.as_ref().map(|t| &t.text),
                "{} at {t}",
                a.path
            );
            assert_eq!(
                a.transform.rotation.z, b.transform.rotation.z,
                "{} at {t}",
                a.path
            );
        }
    }
}

#[test]
fn functions_and_closures_match_javascript() {
    let numbers: &[&str] = &[
        "function sq(x) { return x * x; } sq(3) + sq(time)",
        "function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); } fact(6)",
        "var f = function (a, b) { return a + b; }; f(1, 2) + f(time, 4)",
        "var g = function me(n) { return n > 0 ? me(n - 1) + 2 : 0; }; g(5)",
        "const sq = x => x * x; const plus = (a, b) => a + b; plus(sq(2), sq(time))",
        "const k = () => { let s = 0; for (let i = 0; i < 4; i++) s += i; return s; }; k()",
        "function counter() { var c = 0; return function () { c++; return c; }; } var a = counter(), b = counter(); a(); a(); b(); a() * 10 + b()",
        "var f0, f1, f2; for (let i = 0; i < 3; i++) { if (i == 0) f0 = () => i; if (i == 1) f1 = () => i; if (i == 2) f2 = () => i; } f0() + f1() * 10 + f2() * 100",
        "var f0, f1, f2; for (var i = 0; i < 3; i++) { if (i == 0) f0 = () => i; if (i == 1) f1 = () => i; if (i == 2) f2 = () => i; } f0() + f1() * 10 + f2() * 100",
        "var g; for (var i = 0; i < 3; i++) { let x = i * 2; if (i == 1) g = () => x; } g()",
        "function sum() { var s = 0; for (var i = 0; i < arguments.length; i++) s += arguments[i]; return s; } sum(1, 2, 3, time)",
        "function outer(a) { const inner = () => arguments[0] + arguments.length; return inner(); } outer(5, 6)",
        "var total = 0; function put(x) { total += x; } put(2); put(time); total",
        "function setIt() { made = 4; } setIt(); made",
        "function first(a, b) { return a; } first(3)",
        "function a(x) { function b(y) { function c(z) { return x + y + z; } return c(3); } return b(2); } a(1)",
        "function mk(a) { return b => a * b; } mk(3)(time + 1)",
        "var x = 1; function f() { var x = 2; return x; } f() * 10 + x",
        "const f = () => later; const later = 4; f()",
        "function d(n) { return n == 0 ? 0 : 1 + d(n - 1); } d(5)",
        "function early(n) { for (var i = 0; i < 10; i++) { if (i == n) return i * 100; } return -1; } early(3) + early(20)",
        "function pick(n) { switch (n) { case 1: return 10; default: return 20; } } pick(1) + pick(2)",
        "var r = wiggle(1, 5); function w() { return wiggle(2, 3); } w() - r",
        "function lin(t) { return linear(t, 0, 2, 0, 100); } lin(time) + thisComp.layer('Src').index",
    ];
    let texts: &[&str] = &[
        "function pad(n) { return n < 10 ? '0' + n : '' + n; } pad(Math.floor(time * 10)) + ':' + pad(12)",
        "const up = s => s.toUpperCase(); up('abc') + up(thisComp.layer('Src').text.sourceText.value)",
    ];
    for src in numbers.iter().chain(texts) {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for src in [
        "function f(a) { a = 2; return arguments[0]; } f(1)",
        "if (true) { function f() { return 1; } } 1",
        "function f() { return this; } f()",
        "arguments.length",
        "const g = () => arguments[0]; g(1)",
        "function index(a) { return a; } index(1)",
        "return 1",
        "var h = function me() { me = 1; return 2; }; h()",
    ] {
        assert!(
            !bae_anim::expression_compiles(src),
            "left to JavaScript: {src}"
        );
    }
    let s = stage(|b| {
        let src = b.layer(MAIN, "Src", "text");
        b.set(
            &src,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("one two", "Arial", 40.0))),
        );
        for (i, src) in texts.iter().enumerate() {
            let l = b.layer(MAIN, &format!("t{i}"), "text");
            b.expr(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Own", "Arial", 40.0))),
                src,
            );
        }
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
        // Errors: the same in both (the compiled path leaves them to JS).
        for (i, src) in [
            "const f = () => later; f(); const later = 4",
            "function d(n) { return 1 + d(n + 1); } d(0)",
        ]
        .iter()
        .enumerate()
        {
            let l = b.layer(MAIN, &format!("e{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
    });
    for t in [0.0, 0.5, 1.25] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert_eq!(js.errors.len(), 2, "at {t}: {:?}", js.errors);
        assert_eq!(js.errors, fast.errors, "at {t}");
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            assert_eq!(
                a.text.as_ref().map(|t| &t.text),
                b.text.as_ref().map(|t| &t.text),
                "{} at {t}",
                a.path
            );
            assert_eq!(
                a.transform.rotation.z, b.transform.rotation.z,
                "{} at {t}",
                a.path
            );
        }
    }
}

#[test]
fn destructuring_and_spread_match_javascript() {
    let numbers: &[&str] = &[
        "var [a, b] = [3, 4]; a * 10 + b",
        "let [x, y] = thisComp.layer('P').position.value; x + y * time",
        "const [w, h] = [thisComp.width, thisComp.height]; w / h",
        "var [, b] = [1, 2]; b",
        "var [a, ...r] = [1, 2, 3]; r.length * 10 + r[1]",
        "var [a = 5, b = 6] = [1]; a * 10 + b",
        "var a = 1, b = 2; [a, b] = [b, a]; a * 10 + b",
        "function f(a, b, c) { return a + b * 10 + c * 100; } f(...[1, 2], 3)",
        "function f([a, b]) { return a * 10 + b; } f([3, 4])",
        "var [kx] = thisComp.layer('P').position.valueAtTime(0); kx",
        "Math.max(...toComp([1, 2]))",
        "Math.max(...[1, 7, 3]) + Math.min(...[4, 2])",
        "[...[1, 2], 5][2] + [0, ...thisComp.layer('P').position.value][2]",
        "function sum(...xs) { var s = 0; for (const x of xs) s += x; return s; } sum(1, 2, 3, time)",
        "var s = 0; for (const v of [1, 2, 3]) s += v * time; s",
        "var s = 0; for (let v of thisComp.layer('P').position.value) { if (v > 15) break; s += v; } s",
        "var fs = 0; for (const v of [1, 2]) { const g = () => v; fs += g(); } fs",
        "const f = (a = 2, [b, c] = [3, 4]) => a + b * c; f() + f(1, [5, 6])",
        "var [a, b = 9] = [1]; b",
        "var r = [1, 2]; var [p] = r; p + r.length",
        "var d = 0; for (var k of [3, 4]) d = k; d + k",
        "var [a, b] = value; [b, a]",
        "var [p, q] = [1, 2], [m] = [time]; p + q + m",
    ];
    let texts: &[&str] = &[
        "var [first, second] = 'one two'.split(' '); second + first",
        "var out = ''; for (const w of thisComp.layer('Src').text.sourceText.value.split(' ')) out += w.charAt(0); out",
    ];
    for src in numbers.iter().chain(texts) {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for src in [
        "var {a} = {a: 1}; a",
        "var x; for (x of [1]) {} x",
        "var a = 1; [a += 1] = [2]; a",
        "function f(a, a) {} 1",
        "function f(...r, b) {} 1",
    ] {
        assert!(
            !bae_anim::expression_compiles(src),
            "left to JavaScript: {src}"
        );
    }
    let s = stage(|b| {
        let p = b.layer(MAIN, "P", "null");
        b.set(&p, "transform:position", Value::Vec3([10.0, 20.0, 0.0]));
        let src = b.layer(MAIN, "Src", "text");
        b.set(
            &src,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("one two three", "Arial", 40.0))),
        );
        for (i, src) in texts.iter().enumerate() {
            let l = b.layer(MAIN, &format!("t{i}"), "text");
            b.expr(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Own", "Arial", 40.0))),
                src,
            );
        }
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            // `value` is a vector here (the position).
            let (attr, own) = if src.contains("= value") {
                ("transform:position", Value::Vec3([7.0, 8.0, 0.0]))
            } else {
                ("transform:rotation", Value::Float(7.0))
            };
            b.expr(&l, attr, own, src);
        }
    });
    for t in [0.0, 0.5, 1.25] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert!(js.errors.is_empty(), "at {t}: {:?}", js.errors);
        assert_eq!(js.errors, fast.errors, "at {t}");
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            assert_eq!(
                a.text.as_ref().map(|t| &t.text),
                b.text.as_ref().map(|t| &t.text),
                "{} at {t}",
                a.path
            );
            assert_eq!(a.transform, b.transform, "{} at {t}", a.path);
        }
    }
}

#[test]
fn array_callbacks_and_null_match_javascript() {
    let numbers: &[&str] = &[
        "[1, 2, 3].map(x => x * 2)[2] + time",
        "[1, 2, 3, 4].filter(x => x % 2 == 0).length * 10 + [1, 2, 3].reduce((a, b) => a + b)",
        "[1, 2, 3].reduce((a, b) => a + b, 10) + [3, 4].reduceRight((a, b) => a * 10 + b)",
        "var s = 0; [1, 2, 3].forEach(function (x, i) { s += x * i; }); s",
        "[1, 5, 9].some(x => x > 4) * 10 + [1, 5, 9].every(x => x > 4)",
        "[4, 7, 9].find(x => x > 5) + [4, 7, 9].findIndex(x => x > 5) * 100 + [4, 7, 9].findLast(x => x > 5) * 1000 + [4, 7, 9].findLastIndex(x => x < 0)",
        "[3, 1, 3].indexOf(3) + [3, 1, 3].lastIndexOf(3) * 10 + [3, 1].indexOf(5) * 100 + [1, NaN].includes(NaN) * 1000 + [1, NaN].indexOf(NaN) * 10000",
        "[1, 2, 3, 4].slice(1, -1).length + [1, 2].concat([3, 4], 5).length * 10 + [1, 2, 3].lastIndexOf(1, -3)",
        "var x; (x === undefined) * 1 + (null == undefined) * 10 + (null === undefined) * 100 + (null == 0) * 1000 + (undefined == 0) * 10000",
        "var v = null; (v ? 1 : 2) + (null >= 0) * 10 + (undefined > 0) * 100",
        "function f(a) { return a === undefined ? 7 : a; } f() + f(3)",
        "[1, 2, 3].map((x, i, arr) => x + i + arr.length)[2]",
        "[1, 2].map(x => [x, x * 2]).map(p => p[0] + p[1])[1]",
        "(NaN === NaN) * 1 + (NaN != NaN) * 10 + (Infinity > 1e300) * 100",
        "[1, 2, 3].map(x => x * time).filter(x => x > 1).reduce((a, b) => a + b, 0)",
        "[5, 6].map(function () { return arguments.length; })[0] + [1, 2].reduce(function () { return arguments.length; }) * 10",
        "var t = 0; for (const p of [1, 2].map(x => [x, -x])) { const [a, b] = p; t += a - b; } t",
        "thisComp.layer('P').position.value.map(v => v / 10).reduce((a, b) => a + b)",
    ];
    let texts: &[&str] = &[
        "'a b c'.split(' ').map(s => s.toUpperCase()).join('-')",
        "'x y z'.split(' ').filter(s => s != 'y').join('') + 'a b'.split(' ').indexOf('b')",
        "[1, 2].map(x => x > 1).join() + '|' + [1, 2].map(x => x * time).join(' ')",
    ];
    for src in numbers.iter().chain(texts) {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    // `undefined` redeclared runs in JS.
    assert!(!bae_anim::expression_compiles(
        "var undefined = 1; undefined"
    ));
    let s = stage(|b| {
        let p = b.layer(MAIN, "P", "null");
        b.set(&p, "transform:position", Value::Vec3([10.0, 20.0, 0.0]));
        for (i, src) in texts.iter().enumerate() {
            let l = b.layer(MAIN, &format!("t{i}"), "text");
            b.expr(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Own", "Arial", 40.0))),
                src,
            );
        }
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
        let l = b.layer(MAIN, "vec", "null");
        b.expr(
            &l,
            "transform:position",
            Value::Vec3([7.0, 8.0, 0.0]),
            "value.map(v => v * 2 + time)",
        );
        // Errors: the same in both (the compiled path leaves them to JS).
        for (i, src) in ["[].reduce((a, b) => a + b)", "[1].map(5)"]
            .iter()
            .enumerate()
        {
            let l = b.layer(MAIN, &format!("e{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
    });
    for t in [0.0, 0.5, 1.25] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert_eq!(js.errors.len(), 2, "at {t}: {:?}", js.errors);
        assert_eq!(js.errors, fast.errors, "at {t}");
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            assert_eq!(
                a.text.as_ref().map(|t| &t.text),
                b.text.as_ref().map(|t| &t.text),
                "{} at {t}",
                a.path
            );
            assert_eq!(a.transform, b.transform, "{} at {t}", a.path);
        }
    }
}

#[test]
fn objects_and_switch_lets_match_javascript() {
    let numbers: &[&str] = &[
        "var o = {a: 1, b: 2}; o.a + o.b * 10 + time",
        "var cfg = {width: 100, height: 50, length: 3}; cfg.width / cfg.height + cfg.length",
        "var o = {}; o.x = 5; o.y = o.x * 2; o.x + o.y",
        "var o = {n: 1}; o.n += 2; o.n++; ++o.n; o.n",
        "var o = {a: 1}; var p = o; p.a = 7; o.a",
        "var k = 'b'; var o = {a: 1, [k]: 2}; o['a'] + o[k] * 10",
        "var a = 1, b = 2; var o = {a, b}; o.a + o.b",
        "var o = {f(x) { return x * 2; }, g: x => x + 1}; o.f(3) + o.g(4)",
        "var o = {a: 1}; var q = {...o, b: 2}; q.a + q.b",
        "function make(w) { return {w: w, area: function (h) { return w * h; }}; } var m = make(3); m.area(4) + m.w",
        "var o = {a: {b: {c: 5}}}; o.a.b.c",
        "var o = {a: 1}; (o.missing === undefined) * 10 + (o === o) + ({} === {}) * 100",
        "var settings = {speed: 2, amp: 30}; wiggle(settings.speed, settings.amp)",
        "var counts = {}; for (var i = 0; i < 5; i++) { var k = i % 2 ? 'odd' : 'even'; counts[k] = (counts[k] || 0) + 1; } counts.odd * 10 + counts.even",
        "var o = {value: 3, time: 4, index: 5, name: 6}; o.value + o.time + o.index + o.name",
        "var o = {a: [1, 2, 3]}; o.a.map(x => x * 2)[2] + o.a.length",
        "var o = {n: 0}; function inc(obj) { obj.n++; } inc(o); inc(o); o.n",
        "var r; switch (Math.floor(time * 2) % 3) { case 0: let a = 1; r = a; break; case 1: const b = 2; r = b * 10; break; default: { let c = 3; r = c; } } r",
        "var f; switch (1) { case 1: let x = 5; f = () => x; } f()",
        "var r = 0; switch (1) { case 1: let a = 4; case 2: r = a; } r",
        "function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); } fact(5) + time",
    ];
    let texts: &[&str] = &[
        "var o = {1: 'x', 2.5: 'y'}; o[1] + o['2.5']",
        "var names = {first: 'Ada', last: 'L'}; names.first + ' ' + names.last",
        "var o = {a: 1}; o.toString()",
    ];
    for src in numbers.iter().chain(texts) {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for src in [
        "var o = {get a() { return 1; }}; o.a",
        "var o = {a: 1}; delete o.a; 1",
    ] {
        assert!(
            !bae_anim::expression_compiles(src),
            "left to JavaScript: {src}"
        );
    }
    let s = stage(|b| {
        for (i, src) in texts.iter().enumerate() {
            let l = b.layer(MAIN, &format!("t{i}"), "text");
            b.expr(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Own", "Arial", 40.0))),
                src,
            );
        }
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
        // Errors: the same in both (the compiled path leaves them to JS).
        for (i, src) in [
            "var r = 0; switch (2) { case 1: let a = 1; case 2: r = a; } r",
            "var o = {}; o.f()",
        ]
        .iter()
        .enumerate()
        {
            let l = b.layer(MAIN, &format!("e{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
    });
    for t in [0.0, 0.5, 1.25] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert_eq!(js.errors.len(), 2, "at {t}: {:?}", js.errors);
        assert_eq!(js.errors, fast.errors, "at {t}");
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            assert_eq!(
                a.text.as_ref().map(|t| &t.text),
                b.text.as_ref().map(|t| &t.text),
                "{} at {t}",
                a.path
            );
            assert_eq!(a.transform, b.transform, "{} at {t}", a.path);
        }
    }
}

#[test]
fn arrays_changed_in_place_match_javascript() {
    let numbers: &[&str] = &[
        "var arr = []; for (var i = 0; i < 5; i++) arr.push(i * time); arr.length + arr[4]",
        "var a = [3, 1, 2]; a.sort(); a[0] * 100 + a[1] * 10 + a[2]",
        "var a = [10, 9, 1]; a.sort(); a[0] + a[1] * 1000",
        "var a = [3, 1, 2]; a.sort((x, y) => y - x); a[0] * 100 + a[1] * 10 + a[2]",
        "var a = [1, 2, 3]; a.reverse(); a[0] + a.pop() * 10 + a.length * 100",
        "var a = [1, 2, 3, 4, 5]; var r = a.splice(1, 2, 9); a.length * 100 + a[1] * 10 + r.length",
        "var a = [1, 2]; a.unshift(0); a.shift() + a.length * 10 + a[0] * 100",
        "var a = [0, 0, 0]; a.fill(7, 1); a[0] + a[1] + a[2]",
        "var a = [1, 2, 3]; a[1] = 5; a[3] = 7; a[0]++; a.length * 1000 + a[0] * 100 + a[1] * 10 + a[3]",
        "var a = [1, 2, 3]; a.length = 1; a.length + a[0] * 10",
        "var a = []; var b = a; b.push(4); a.length * 10 + a[0]",
        "var rows = []; for (var r = 0; r < 3; r++) { var row = []; for (var c = 0; c < 2; c++) row.push(r * 10 + c); rows.push(row); } rows[2][1] + rows.length",
        "var pts = []; for (var i = 0; i < 3; i++) pts.push([i, i * 2]); pts[1][1] + pts.length",
        "var a = [5, 6]; var s = 0; for (const v of a) { s += v; if (v == 5) a.push(7); } s",
        "var a = [1, 2]; a.push(3); Math.max(...a) + a.map(x => x * 2)[2] + a.indexOf(3) * 100 + a.join('').length * 1000",
        "var a = []; a.push(1, 2, 3); a.splice(-1).length * 10 + a.length",
        "var log = []; [1, 2, 3].forEach(x => log.push(x * 2)); log.length * 10 + log[2]",
        "var items = [{n: 3}, {n: 1}, {n: 2}]; items.sort((a, b) => a.n - b.n); items[0].n * 100 + items[2].n",
        "var a = [3, undefined, 1]; a.sort(); a[0] * 10 + a[1] + (a[2] === undefined) * 100",
        "var a = [1, 2, 3]; a[1] += 10; a[1] + a.length",
        "var acc = []; function put(x) { acc.push(x); } put(1); put(time); acc.length + acc[1]",
        "var a = [2, 1]; var b = a.sort(); (a === b) * 10 + b[0]",
        // Still in JS: an array passed to a function that changes it.
        "function append(list, x) { list.push(x); return list.length; } var a = [1]; append(a, 2) + a.length * 10",
    ];
    for src in numbers {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    // A second name the change must show through: JS.
    assert!(!bae_anim::expression_compiles(
        "var a = [1]; function f() { return a; } var b = f(); b.push(2); a.length"
    ));
    let s = stage(|b| {
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            b.expr(&l, "transform:rotation", 3.0, src);
        }
        let l = b.layer(MAIN, "vec", "null");
        b.expr(
            &l,
            "transform:position",
            Value::Vec3([7.0, 8.0, 0.0]),
            "var v = []; v.push(time * 10, 20, 0); v",
        );
        // Errors: the same in both (the compiled path leaves them to JS).
        let l = b.layer(MAIN, "e0", "null");
        b.expr(&l, "transform:rotation", 3.0, "var a = [1]; a.sort(5); 1");
    });
    for t in [0.0, 0.5, 1.25] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert_eq!(js.errors.len(), 1, "at {t}: {:?}", js.errors);
        assert_eq!(js.errors, fast.errors, "at {t}");
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            assert_eq!(a.transform, b.transform, "{} at {t}", a.path);
        }
    }
}

#[test]
fn comparisons_with_properties_match_javascript() {
    let numbers: &[&str] = &[
        "var d = effect('S')(1); (d == 2) * 1 + (d != 2) * 10 + (d > 1) * 100 + (d === 2) * 1000 + (d !== 2) * 10000",
        "var d = effect('S')(1); d == 2 ? 7 : 3",
        "(transform.rotation < 5) * 1 + (thisComp.layer('P').transform.opacity >= 100) * 10",
        "(2 == effect('S')(1)) * 1 + (effect('S')(1) <= 1) * 10",
    ];
    for src in numbers {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    let s = stage(|b| {
        let p = b.layer(MAIN, "P", "null");
        b.set(&p, "transform:opacity", 100.0);
        for (i, src) in numbers.iter().enumerate() {
            let l = b.layer(MAIN, &format!("n{i}"), "null");
            b.prim(&format!("{l}/effects"), PrimType::FOLDER)
                .prim(&format!("{l}/effects/s"), PrimType::EFFECT)
                .set(
                    &format!("{l}/effects/s"),
                    "match_name",
                    "ADBE Slider Control",
                )
                .set(&format!("{l}/effects/s"), "name", "S")
                .set(&format!("{l}/effects/s"), "param:0001", 2.0)
                .expr(&l, "transform:rotation", 3.0, src);
        }
    });
    let run = |on: bool| {
        bae_anim::set_compiled_expressions(on);
        let ec = eval(&s, 0.0);
        bae_anim::set_compiled_expressions(true);
        ec
    };
    let (js, fast) = (run(false), run(true));
    assert!(js.errors.is_empty(), "{:?}", js.errors);
    for (a, b) in js.layers.iter().zip(&fast.layers) {
        assert_eq!(a.transform, b.transform, "{}", a.path);
    }
    // `d == 2` holds, `d === 2` does not (an object is never `===` a number).
    assert_eq!(js.layers[1].transform.rotation.z, 10101.0);
}

/// A value AE's JavaScript engine cannot iterate (destructuring, spread,
/// `for…of`): its error word for word, as measured in AE 26.2.1 (V8 prints
/// the site: a name, a member chain, a call's callee, or the value's type).
#[test]
fn iteration_errors_are_worded_as_ae() {
    const F: &str = "function is not iterable (cannot read property Symbol(Symbol.iterator))";
    let cases: &[(&str, &str)] = &[
        ("var [a] = position; a", "position is not iterable"),
        (
            "var [a] = thisLayer.position; a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var [a] = transform.position; a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var [a] = thisComp.layer(\"P\").position; a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var p = thisComp.layer(\"P\").position; var [a] = p; a",
            "p is not iterable",
        ),
        ("var [a] = 5; a", "5 is not iterable"),
        ("var [a] = time; a", "time is not iterable"),
        ("var [a] = thisLayer; a", "thisLayer is not iterable"),
        ("let [a] = position; a", "position is not iterable"),
        (
            "var a; [a] = position; a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        ("[...position][0]", "position is not iterable"),
        (
            "[...thisLayer.position][0]",
            "thisLayer.position is not iterable",
        ),
        (
            "[...thisComp.layer(\"P\").position][0]",
            "thisComp.layer.position is not iterable",
        ),
        (
            "Math.max(...position)",
            "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
        ),
        (
            "function f(a) { return a; } f(...position)",
            "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
        ),
        ("for (var v of position) {} 1", "position is not iterable"),
        (
            "for (var v of thisComp.layer(\"P\").position) {} 1",
            "thisComp.layer.position is not iterable",
        ),
        (
            "var [a] = \"xy\".length; a",
            "number 2 is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        ("var [a] = null; a", "null is not iterable"),
        ("var [a] = undefined; a", "undefined is not iterable"),
        ("var [a] = {}; a", "{} is not iterable"),
        ("var [a] = value; a", "value is not iterable"),
        (
            "var [a] = effect(\"S\")(1); a",
            "effect is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var [a] = thisComp.layer(1); a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        ("var x = position; [...x][0]", "x is not iterable"),
        (
            "var [a] = transform[\"position\"]; a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var o = {p: 3}; var [a] = o.p; a",
            "number 3 is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        ("var o = {p: 3}; var [a] = o; a", "o is not iterable"),
        (
            "var [a] = 1 + 2; a",
            "__add is not a function or its return value is not iterable",
        ),
        (
            "var [a] = Math.PI; a",
            "number 3.141592653589793 is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "function g() { return 4; } var [a] = g(); a",
            "g is not a function or its return value is not iterable",
        ),
        ("var b = 1, [a] = position; a", "position is not iterable"),
        (
            "Math.max(...5)",
            "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
        ),
        ("[...5][0]", "5 is not iterable"),
        ("var [a] = true; a", "true is not iterable"),
        (
            "var [a] = -1; a",
            "__mul is not a function or its return value is not iterable",
        ),
        ("var [a] = 1.5; a", "1.5 is not iterable"),
        ("var [a] = index; a", "index is not iterable"),
        ("var [a] = thisComp; a", "thisComp is not iterable"),
        (
            "var [a] = effect(\"S\"); a",
            "effect is not a function or its return value is not iterable",
        ),
        (
            "var b = 3; var [a] = b - 1; a",
            "__sub is not a function or its return value is not iterable",
        ),
        (
            "var b = 3; var [a] = b * 2; a",
            "__mul is not a function or its return value is not iterable",
        ),
        (
            "var b = 3; var [a] = b / 2; a",
            "__div is not a function or its return value is not iterable",
        ),
        (
            "var b = 3; var [a] = b % 2; a",
            "number 1 is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        ("var b = 3; var [a] = +b; a", "(+b) is not iterable"),
        ("var b = 3; var [a] = !b; a", "(!b) is not iterable"),
        (
            "var b = 3; var [a] = b < 2; a",
            "boolean false is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var b = 3; var [a] = b ? 1 : 2; a",
            "(intermediate value)(intermediate value)(intermediate value) is not iterable",
        ),
        (
            "[...transform[\"position\"]][0]",
            "transform.position is not iterable",
        ),
        (
            "[...effect(\"S\")(1)][0]",
            "effect is not a function or its return value is not iterable",
        ),
        (
            "function g() { return 4; } [...g()][0]",
            "g is not a function or its return value is not iterable",
        ),
        (
            "function g() { return 4; } for (var v of g()) {} 1",
            "g is not a function or its return value is not iterable",
        ),
        ("[...(position)][0]", "position is not iterable"),
        (
            "Math.max(...null)",
            "null is not iterable (cannot read property null)",
        ),
        (
            "function g() { return 4; } var [a] = g; a",
            "g is not iterable",
        ),
        (
            "var [a] = thisComp.layer(1).nope; a",
            "undefined is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var o = {p: {}}; var [a] = o.p; a",
            "object is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var o = {t: true}; var [a] = o.t; a",
            "boolean true is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "var o = {n: null}; var [a] = o.n; a",
            "object null is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "[...thisLayer.transform.position][0]",
            "thisLayer.transform.position is not iterable",
        ),
        (
            "[...thisComp.layer(1)][0]",
            "thisComp.layer is not a function or its return value is not iterable",
        ),
        ("var o = {p: 5}; [...o.p][0]", "o.p is not iterable"),
        ("[...5.5][0]", "5.5 is not iterable"),
        (
            "var b = 3; [...b + 1][0]",
            "__add is not a function or its return value is not iterable",
        ),
        ("[...time][0]", "time is not iterable"),
        (
            "var x; [x] = 5; x",
            "number 5 is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "let [a] = thisComp.layer(\"P\").position; a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        (
            "const [a] = transform.position; a",
            "function is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        ("var [a = 1] = position; a", "position is not iterable"),
        ("var [a, ...r] = position; a", "position is not iterable"),
        ("var [] = position; 1", "position is not iterable"),
        (
            "for (const v of thisLayer.position) {} 1",
            "thisLayer.position is not iterable",
        ),
        (
            "[...thisComp.layer(\"P\")][0]",
            "thisComp.layer is not a function or its return value is not iterable",
        ),
        (
            "[...thisComp.layer(\"P\").effect(\"S\")(1)][0]",
            "thisComp.layer.effect is not a function or its return value is not iterable",
        ),
        (
            "var e = effect(\"S\"); [...e(1)][0]",
            "e is not a function or its return value is not iterable",
        ),
        ("[...thisComp][0]", "thisComp is not iterable"),
        (
            "var [a] = Math.max(1, 2); a",
            "number 2 is not iterable (cannot read property Symbol(Symbol.iterator))",
        ),
        ("function f([a]) { return a; } f(position)", F),
        ("var [[a]] = [position]; a", F),
    ];
    let s = stage(|b| {
        let fx = |b: &mut B<'_, '_>, l: &str| {
            b.prim(&format!("{l}/effects"), PrimType::FOLDER)
                .prim(&format!("{l}/effects/s"), PrimType::EFFECT)
                .set(
                    &format!("{l}/effects/s"),
                    "match_name",
                    "ADBE Slider Control",
                )
                .set(&format!("{l}/effects/s"), "name", "S")
                .set(&format!("{l}/effects/s"), "param:0001", 0.0);
        };
        let p = b.layer(MAIN, "P", "null");
        b.set(&p, "transform:position", Value::Vec3([10.0, 20.0, 0.0]));
        fx(b, &p);
        for (i, (src, _)) in cases.iter().enumerate() {
            let l = b.layer(MAIN, &format!("c{i}"), "null");
            b.set(&l, "transform:position", Value::Vec3([10.0, 20.0, 0.0]));
            fx(b, &l);
            b.expr(&l, "transform:rotation", 0.0, src);
        }
    });
    for compiled in [false, true] {
        bae_anim::set_compiled_expressions(compiled);
        let ec = eval(&s, 0.0);
        bae_anim::set_compiled_expressions(true);
        for (i, (src, message)) in cases.iter().enumerate() {
            let path = format!("{MAIN}/layers/c{i}");
            let e = ec
                .errors
                .iter()
                .find(|e| e.prim.as_str() == path)
                .unwrap_or_else(|| panic!("no error: {src}"));
            assert_eq!(
                (e.message.as_str(), e.line),
                (format!("TypeError: {message}").as_str(), Some(1)),
                "{src}"
            );
        }
    }
}

#[test]
fn compiled_text_and_selectors_match_javascript() {
    let texts: &[&str] = &[
        "\"Count: \" + Math.round(time * 10)",
        "(time * 123.4567).toFixed(2) + \" \" + (2.5).toFixed(0) + (1.005).toFixed(2) + (-0.001).toFixed(2) + (0.125).toFixed(2)",
        "1e21 + \" \" + 1e-7 + \" \" + (0.1 + 0.2) + \" \" + 123456789012 + \" \" + 1 / 3 + \" \" + -1.5e-9",
        "thisComp.layer('Src').text.sourceText + '!'",
        "var s = thisComp.layer('Src').text.sourceText; s.substr(1, 3) + s.slice(-2) + s.substring(4, 2) + s.charAt(0) + s.length + s.indexOf('世') + s.toUpperCase()",
        "value + ' (' + time.toFixed(1) + ')'",
        "String(true) + (3 > 2) + (5).toString() + String(0.5)",
        "time > 1 ? 'late' : 'early'",
        "time * 1000",
        "time > 1",
        "var t = thisComp.layer('Src').text.sourceText.value; t.length > 3 && t < 'zzz' ? t.toLowerCase() : ''",
    ];
    let selectors: &[&str] = &[
        "textIndex / textTotal * 100",
        "random(100)",
        "selectorValue[0] * 0.5 + textIndex",
        "(textIndex % 2 == 0) ? 100 : 0",
        "seedRandom(textIndex, true); random([0, 50], [100, 100])",
    ];
    let s = stage(|b| {
        let src = b.layer(MAIN, "Src", "text");
        b.set(
            &src,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("你好世界Abc", "Arial", 40.0))),
        );
        for (i, src) in texts.iter().enumerate() {
            let l = b.layer(MAIN, &format!("t{i}"), "text");
            b.expr(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Own", "Arial", 40.0))),
                src,
            );
        }
        for (i, src) in selectors.iter().enumerate() {
            let l = b.layer(MAIN, &format!("s{i}"), "text");
            b.set(
                &l,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("abcdef", "Arial", 40.0))),
            );
            let a = format!("{l}/animators/a1");
            b.prim(&format!("{l}/animators"), PrimType::FOLDER)
                .prim(&a, PrimType::TEXT_ANIMATOR)
                .set(&a, "animator:position", Value::Vec3([0.0, 10.0, 0.0]));
            let ex = format!("{a}/expression_1");
            b.prim(&ex, PrimType::TEXT_SELECTOR)
                .set(&ex, "selector_type", Value::Enum("expression".into()))
                .expr(&ex, "amount", 100.0, src);
        }
    });
    for src in texts.iter().chain(selectors) {
        assert!(bae_anim::expression_compiles(src), "compiles: {src}");
    }
    for t in [0.0, 0.5, 1.25, 2.0] {
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let ec = eval(&s, t);
            bae_anim::set_compiled_expressions(true);
            ec
        };
        let (js, fast) = (run(false), run(true));
        assert!(js.errors.is_empty(), "at {t}: {:?}", js.errors);
        assert!(fast.errors.is_empty(), "at {t}: {:?}", fast.errors);
        for (a, b) in js.layers.iter().zip(&fast.layers) {
            let text = |l: &bae_anim::EvaluatedLayer| l.text.as_ref().map(|d| d.text.clone());
            assert_eq!(text(a), text(b), "{} at {t}", a.path);
            let values = |l: &bae_anim::EvaluatedLayer| {
                l.text_animators
                    .iter()
                    .flat_map(|a| a.children.iter().map(|c| c.get("values").cloned()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(values(a), values(b), "{} at {t}", a.path);
        }
    }
}

/// Essential Properties in expressions (AE): `layer.masterProperty(name or
/// index)` (and `essentialProperty`) is a pre-comp layer's own value of a
/// property its comp publishes, else the comp's; an expression on an
/// Essential Property runs where the pre-comp layer is (`thisComp` is the
/// layer's comp, not the pre-comp), and the pre-comp shows its value.
#[test]
fn master_properties_and_their_expressions() {
    let s = stage(|b| {
        b.comp("/comps/inner", "Inner");
        let ctl = b.layer("/comps/inner", "ctl", "null");
        b.set(&ctl, "transform:rotation", 10.0)
            .prim("/comps/inner/essential", PrimType::FOLDER)
            .prim(
                "/comps/inner/essential/Property_1",
                PrimType::ESSENTIAL_PROPERTY,
            )
            .set(
                "/comps/inner/essential/Property_1",
                "target",
                Value::PrimRef(p(&ctl)),
            )
            .set(
                "/comps/inner/essential/Property_1",
                "target_attr",
                Value::String("transform:rotation".into()),
            )
            .set("/comps/inner/essential/Property_1", "name", "Spin");
        for name in ["A", "B", "D"] {
            let l = b.layer("/comps/main", name, "pre_comp");
            b.set(&l, "source", Value::PrimRef(p("/comps/inner")));
        }
        b.set("/comps/main/layers/A", "essential:Property_1", 30.0);
        b.expr(
            "/comps/main/layers/B",
            "essential:Property_1",
            0.0,
            r#"thisComp.layer("A").masterProperty("Spin") + 1"#,
        );
        let c = b.layer("/comps/main", "C", "null");
        b.expr(
            &c,
            "transform:rotation",
            0.0,
            r#"thisComp.layer("A").masterProperty("Spin") * 2 + thisComp.layer("D").masterProperty(1)"#,
        );
        let e = b.layer("/comps/main", "E", "null");
        b.expr(
            &e,
            "transform:rotation",
            0.0,
            r#"thisComp.layer("B").essentialProperty("Spin")"#,
        );
    });
    let ec = evaluate_comp(&s, &p("/comps/main"), Time::ZERO).unwrap();
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let layer = |name: &str| ec.layers.iter().find(|l| &*l.name == name).unwrap();
    assert_eq!(
        layer("C").transform.rotation.z,
        70.0,
        "30 × 2 + the comp's 10"
    );
    assert_eq!(layer("E").transform.rotation.z, 31.0);
    let inner = |name: &str| {
        let LayerSource::Comp { nested, .. } = &layer(name).source else {
            panic!("{name}")
        };
        let nested = nested.as_ref().unwrap();
        assert!(nested.errors.is_empty(), "{name}: {:?}", nested.errors);
        nested.layers[0].transform.rotation.z
    };
    assert_eq!(inner("A"), 30.0);
    assert_eq!(inner("B"), 31.0, "run in the main comp");
    assert_eq!(inner("D"), 10.0);
}

#[test]
fn frame_reads_follow_branches_and_property_time() {
    use bae_model::{Change, TimeRange};
    let s = stage(|b| {
        b.comp("/comps/other", "Other");
        let a = b.layer("/comps/other", "A", "null");
        let fx = format!("{a}/effects/slider");
        b.set(&a, "start_time", Value::Time(secs(1.)))
            .set(&a, "stretch", 200.)
            .prim(&format!("{a}/effects"), PrimType::FOLDER)
            .prim(&fx, PrimType::EFFECT)
            .set(&fx, "match_name", "ADBE Slider Control")
            .set(&fx, "name", "Amount")
            .set(&fx, "param:0001", 30.);
        let l = b.layer(MAIN, "B", "solid");
        b.expr(
            &l,
            "transform:opacity",
            100.,
            "time < 1 ? 20 : comp('Other').layer('A').effect('Amount')(1).valueAtTime(3)",
        );
    });
    let edit = |at: f64| Change::AttrChanged {
        path: p("/comps/other/layers/A/effects/slider"),
        attr: "param:0001".into(),
        range: TimeRange::new(secs(at), secs(at + 0.1)),
    };
    let mut evaluator = Evaluator::new();
    for t in [0., 1., 2., 0.] {
        let (out, reads) = evaluator
            .evaluate_comp_traced(&s, &p(MAIN), secs(t))
            .unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(reads.touched_by(&edit(1.)), t >= 1., "{reads:?}");
        assert!(!reads.touched_by(&edit(3.)), "{reads:?}");
    }
}

#[test]
fn frame_reads_distinguish_seeded_values_and_opaque_inputs() {
    let unrelated = bae_model::Change::AttrChanged {
        path: p("/comps/other/layers/A"),
        attr: "transform:opacity".into(),
        range: bae_model::TimeRange::ALL,
    };
    for (source, unknown) in [
        ("wiggle(2, 4)", false),
        ("seedRandom(42, true); random(10,20)", false),
        ("clamp(ease(time,0,1,0,90), 0, 80)", false),
        ("valueAtTime(time-0.25)", false),
        ("Math.random() * 100", true),
        ("sampleImage([1,2])[0]", true),
        (
            "try { thisComp.layer('missing').opacity } catch (e) { 25 }",
            true,
        ),
        ("footage('data.json').sourceText.length", true),
    ] {
        let s = stage(|b| {
            let l = b.layer(MAIN, "A", "solid");
            b.expr(&l, "transform:opacity", 60., source);
        });
        let (out, reads) = Evaluator::new()
            .evaluate_comp_traced(&s, &p(MAIN), secs(1.))
            .unwrap();
        assert_eq!(
            reads.touched_by(&unrelated),
            unknown,
            "{source} {reads:?} {:?}",
            out.errors
        );
    }
}

#[test]
#[ignore = "timing probe for cached and traced playback"]
fn playback_expression_cost() {
    use std::time::Instant;
    let s = stage(|b| {
        for i in 0..300 {
            let l = b.layer(MAIN, &format!("L{i}"), "solid");
            if i == 0 {
                let fx = format!("{l}/effects/slider");
                b.prim(&format!("{l}/effects"), PrimType::FOLDER)
                    .prim(&fx, PrimType::EFFECT)
                    .set(&fx, "match_name", "ADBE Slider Control")
                    .set(&fx, "name", "Amount")
                    .set(&fx, "param:0001", 24.);
            }
            let src = match i % 4 {
                0 => "thisComp.width / 2",
                1 => "thisComp.layer('L0').effect('Amount')(1).value * 2",
                2 => "Math.sin(time) * 10",
                _ => "linear(time, 0, 4, 0, 90)",
            };
            b.expr(&l, "transform:rotation", 0., src);
        }
    });
    let root = p(MAIN);
    let mut untraced = Evaluator::new();
    let mut traced = Evaluator::new();
    let mut base = Vec::new();
    let mut samples = Vec::new();
    for n in 0..550 {
        let time = secs(n as f64 / 60.);
        let a = Instant::now();
        let out = untraced.evaluate_comp(&s, &root, time).unwrap();
        let elapsed = a.elapsed();
        assert!(out.errors.is_empty());
        let a = Instant::now();
        let result = traced.evaluate_comp_traced(&s, &root, time).unwrap();
        let tracing = a.elapsed();
        assert!(result.0.errors.is_empty());
        if n >= 50 {
            base.push(elapsed.as_nanos());
            samples.push(tracing.as_nanos());
        }
    }
    base.sort();
    samples.sort();
    eprintln!(
        "evaluation us: baseline {:.2}/{:.2}, traced {:.2}/{:.2} (median/p95)",
        base[249] as f64 / 1000.,
        base[474] as f64 / 1000.,
        samples[249] as f64 / 1000.,
        samples[474] as f64 / 1000.
    );
}

#[test]
fn settled_calls_replay_transitive_reads_after_an_untraced_warmup() {
    let s = stage(|b| {
        let a = b.layer(MAIN, "A", "null");
        let b_layer = b.layer(MAIN, "B", "solid");
        let c = b.layer(MAIN, "C", "solid");
        b.set(&a, "transform:rotation", 25.)
            .expr(
                &b_layer,
                "transform:rotation",
                0.,
                "thisComp.layer('A').rotation.value + 1",
            )
            .expr(
                &c,
                "transform:opacity",
                0.,
                "thisComp.layer('B').rotation.value + 1",
            );
    });
    let mut eval = Evaluator::new();
    let root = p(MAIN);
    eval.evaluate_comp(&s, &root, Time::ZERO).unwrap();
    for t in 1..5 {
        let (_, reads) = eval
            .evaluate_attribute_traced(
                &s,
                &p("/comps/main/layers/C"),
                "transform:opacity",
                secs(f64::from(t)),
            )
            .unwrap();
        assert!(
            reads.iter().any(|r| r.prim == p("/comps/main/layers/A")),
            "{reads:?}"
        );
    }
}

/// Nested deeper than the stack has room for, and long chains as scripts
/// write them: a value or an error, on a thread with as little stack as
/// Windows gives the first one.
#[test]
fn deep_expressions_are_a_value_or_an_error() {
    let deep = |open: &str, close: &str, n: usize| {
        let value = if open.ends_with("{ ") { "" } else { "1" };
        format!("{}{value}{}", open.repeat(n), close.repeat(n))
    };
    let chain = |n: usize| {
        let cases: String = (1..n)
            .map(|i| format!("if (time < {i}) {i};\nelse "))
            .collect();
        format!("{cases}5")
    };
    let sum = |n: usize| format!("1{}", " + 1".repeat(n - 1));
    let run = |source: &str| {
        let s = stage(|b| {
            let layer = b.layer(MAIN, "a", "null");
            b.expr(&layer, "transform:rotation", 7.0, source);
        });
        std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().stack_size(1 << 20);
            let run = || {
                bae_anim::expression_syntax_error(source);
                let comp = eval(&s, 0.0);
                (comp.layers[0].transform.rotation.z, comp.errors.len())
            };
            thread.spawn_scoped(scope, run).unwrap().join().unwrap()
        })
    };
    for n in [40, 400, 1500] {
        assert_eq!(run(&chain(n)), (1.0, 0));
        assert_eq!(run(&sum(n)), (n as f64, 0));
        let cases = "time > 9 ? 1 : ".repeat(n) + "5";
        assert_eq!(run(&cases), (5.0, 0));
        // In a chain the operators still count from the left.
        assert_eq!(run(&format!("{n}{}", " - 1".repeat(n))), (0.0, 0));
        let all = format!("(1{}) ? 3 : 4", " && 1".repeat(n));
        assert_eq!(run(&all), (3.0, 0));
        let any = format!("(1 && 0{} || 6 && 2) + 1", " || 0".repeat(n));
        assert_eq!(run(&any), (3.0, 0));
    }
    for source in [
        chain(500),
        chain(20_000),
        sum(500),
        sum(100_000),
        deep("(", ")", 100),
        deep("(", ")", 100_000),
        deep("[", "]", 5000),
        deep("-(", ")", 5000),
        deep("!", "", 50_000),
        deep("1 ? 1 : ", "", 500),
        deep("1 ? 1 : ", "", 50_000),
        deep("{ ", "}", 5000),
        deep("a => ", "", 5000),
        deep("(function () { ", "})", 3000),
        deep("new ", "", 5000),
        deep("`${", "}`", 1000),
        format!("x{}", ".x".repeat(50_000)),
        format!("x{}", "[1]".repeat(5000)),
        format!("x{}", "(1)".repeat(20_000)),
    ] {
        let (value, errors) = run(&source);
        assert!(value == 7.0 || errors == 0, "{}", &source[..30]);
    }
}

/// What only one type of layer has is undefined on the others (AE 26.2.1,
/// JavaScript engine). AE's own presets ask `thisLayer.text ||
/// thisLayer.content` whether a layer's points are the comp's, and moved
/// pictures by the difference where the answer was always yes.
#[test]
fn layers_have_only_the_members_of_their_type() {
    const ASKS: &str =
        r#"if (thisLayer.text || thisLayer.content) { toComp(anchorPoint) } else { anchorPoint }"#;
    let s = stage(|b| {
        for kind in ["solid", "text", "shape", "null", "camera", "light"] {
            let l = b.layer(MAIN, kind, kind);
            b.set(&l, "transform:position", Value::Vec3([200.0, 100.0, 0.0]))
                .set(&l, "transform:anchor_point", Value::Vec3([30.0, 20.0, 0.0]));
            if !matches!(kind, "camera" | "light") {
                b.prim(&format!("{l}/effects"), PrimType::FOLDER)
                    .prim(&format!("{l}/effects/p"), PrimType::EFFECT)
                    .set(
                        &format!("{l}/effects/p"),
                        "match_name",
                        "ADBE Point Control",
                    )
                    .expr(
                        &format!("{l}/effects/p"),
                        "param:0001",
                        Value::Vec2([0.0; 2]),
                        ASKS,
                    );
            }
        }
        let t = b.layer(MAIN, "probe", "text");
        b.expr(
            &t,
            "text:source",
            Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0))),
            r#"["solid", "text", "shape", "null", "camera", "light"].map((n) => {
                const l = thisComp.layer(n);
                return ["text", "content", "cameraOption", "lightOption", "zoom", "intensity"]
                    .filter((m) => l[m] !== undefined).join(" ");
            }).join("|") + "|" + typeof content"#,
        );
    });
    let ec = eval(&s, 0.0);
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    assert_eq!(
        ec.layers[6].text.as_ref().unwrap().text,
        "|text|content||cameraOption zoom|lightOption intensity|undefined"
    );
    let point = |i: usize| ec.layers[i].effects[0].param(1).cloned();
    for (i, at) in [[30.0, 20.0], [200.0, 100.0], [200.0, 100.0], [30.0, 20.0]]
        .into_iter()
        .enumerate()
    {
        assert_eq!(point(i), Some(Value::Vec2(at)), "layer {i}");
    }
}

/// Expressions, each with the value the property has then (`None`: its own).
type Results = Vec<(&'static str, Option<Value>)>;

/// How many numbers an expression may give a property (AE 26.2.1): one where
/// there is one, two or three for a point, four for a color. With others the
/// expression is off and the property has its own value. Compiled and in
/// JavaScript.
#[test]
fn a_result_of_another_dimension_turns_the_expression_off() {
    let (own2, own3) = (Value::Vec2([10.0, 20.0]), Value::Vec3([10.0, 20.0, 30.0]));
    let color = Value::Color([0.1, 0.2, 0.3, 1.0]);
    let two = |a, b| Some(Value::Vec2([a, b]));
    let three = |a, b, c| Some(Value::Vec3([a, b, c]));
    let one = |v: f64| Some(Value::Float(v));
    #[rustfmt::skip]
    let cases: Vec<(&str, &str, Value, Results)> = vec![
        ("null", "transform:rotation", Value::Float(70.0), vec![
            ("0.5", one(0.5)), ("[0.5]", one(0.5)), ("[1,2]", None), ("[1,2,3]", None), ("[]", None),
            ("'0.5'", one(0.5)), ("'x'", None), ("true", one(1.0)), ("null", None), ("undefined", None), ("value", one(70.0)), ("[value]", one(70.0)),
        ]),
        ("null", "transform:position", own3.clone(), vec![
            ("5", None), ("[5]", None), ("[1,2]", three(1.0, 2.0, 0.0)), ("[1,2,3]", three(1.0, 2.0, 3.0)), ("[1,2,3,4]", None), ("[]", None),
            ("'5'", None), ("['1','2']", three(1.0, 2.0, 0.0)), ("[1,undefined]", None), ("value", three(10.0, 20.0, 30.0)),
            ("value+[1,1]", three(11.0, 21.0, 30.0)), ("[value[0],value[1]]", three(10.0, 20.0, 0.0)),
        ]),
        ("null", "transform:scale", own3.clone(), vec![
            ("50", None), ("[1,2]", three(1.0, 2.0, 100.0)), ("[1,2,3]", three(1.0, 2.0, 3.0)), ("[1,2,3,4]", None),
        ]),
        ("shape", "transform:position", own2.clone(), vec![
            ("5", None), ("[1,2]", two(1.0, 2.0)), ("[1,2,3]", two(1.0, 2.0)), ("[1,2,3,4]", None),
        ]),
        ("fill", "color", color.clone(), vec![
            ("1", None), ("[1,0]", None), ("[1,0,0]", None), ("[1,0,0,1]", Some(Value::Color([1.0, 0.0, 0.0, 1.0]))), ("[1,0,0,1,0]", None),
            ("hexToRgb('ff0000')", Some(Value::Color([1.0, 0.0, 0.0, 1.0]))),
        ]),
    ];
    for compiled in [true, false] {
        bae_anim::set_compiled_expressions(compiled);
        for (kind, attr, own, tried) in &cases {
            for (source, want) in tried {
                let mut path = String::new();
                let s = stage(|b| {
                    let layer = b.layer(MAIN, "L", if *kind == "null" { "null" } else { "shape" });
                    path = layer.clone();
                    if *kind != "null" {
                        path = format!("{layer}/contents/X");
                        let ty = if *kind == "fill" {
                            PrimType::FILL
                        } else {
                            PrimType::SHAPE_GROUP
                        };
                        b.prim(&format!("{layer}/contents"), PrimType::FOLDER)
                            .prim(&path, ty);
                    }
                    b.set(&layer, "three_d", true);
                    b.expr(&path, attr, own.clone(), source);
                });
                let got = evaluate_attribute(&s, &p(&path), attr, secs(0.0)).unwrap();
                assert_eq!(
                    got,
                    want.clone().unwrap_or_else(|| own.clone()),
                    "{attr}: {source}"
                );
                let error = Evaluator::new().expression_error(&s, &p(&path), attr, secs(0.0));
                assert_eq!(
                    error.is_none(),
                    want.is_some(),
                    "{attr}: {source}: {error:?}"
                );
            }
        }
    }
    bae_anim::set_compiled_expressions(true);
}

/// AE keeps every number within the least and the greatest it has for the
/// property: what an expression gives, what keyframes ease to between them, and
/// what other expressions read of it (AE 26.2.1, `range` of the schema).
#[test]
fn numbers_stay_within_the_range_of_their_property() {
    use bae_model::schema::{attr_defs, prim_schema};
    use bae_model::{Ease, Interpolation, ValueType};

    // A prim of every type that animates, below a layer.
    let types: Vec<&PrimType> = PrimType::BUILTIN
        .iter()
        .filter(|t| prim_schema(t).is_some())
        .filter(|t| {
            attr_defs(t)
                .iter()
                .any(|a| a.animatable && a.range.is_some())
        })
        .collect();
    assert!(types.len() > 10, "{types:?}");
    let place = |t: &PrimType| match t.as_str() {
        "Layer" => format!("{MAIN}/layers/l"),
        name => format!("{MAIN}/layers/l/{name}"),
    };
    let numbers = |ty: ValueType, n: f64| match ty {
        ValueType::Float => Value::Float(n),
        ValueType::Int => Value::Int(n as i64),
        ValueType::Vec2 => Value::Vec2([n; 2]),
        ValueType::Vec3 => Value::Vec3([n; 3]),
        ValueType::Time => Value::Time(secs(n)),
        other => panic!("a range of {other:?}"),
    };
    let components = |v: &Value| match v {
        Value::Float(n) => vec![*n],
        Value::Int(n) => vec![*n as f64],
        Value::Vec2(v) => v.to_vec(),
        Value::Vec3(v) => v.to_vec(),
        Value::Time(t) => vec![t.as_seconds()],
        other => panic!("{other:?}"),
    };
    let mut checked = 0;
    for t in types {
        let path = place(t);
        for def in attr_defs(t).into_iter().filter(|a| a.animatable) {
            let Some([min, max]) = def.range else {
                continue;
            };
            // AE's numbers are single precision; so far is far enough.
            let far = 1e6;
            let start = numbers(def.value_type, if min.is_finite() { min } else { max });
            let dims = components(&start).len();
            let bent = |v: f64| Keyframe {
                interp_in: Interpolation::Bezier,
                interp_out: Interpolation::Bezier,
                ease_in: vec![
                    Ease {
                        speed: far,
                        influence: 33.0
                    };
                    dims
                ],
                ease_out: vec![
                    Ease {
                        speed: far,
                        influence: 33.0
                    };
                    dims
                ],
                ..Keyframe::linear(numbers(def.value_type, v))
            };
            let middle = if max.is_finite() {
                (min + max) / 2.0
            } else {
                min + 1.0
            };
            for (source, ends_at) in [("1e6", max), ("-1e6", min)] {
                let source = match dims {
                    1 => source.to_owned(),
                    n => format!("[{}]", vec![source; n].join(",")),
                };
                let s = stage(|b| {
                    b.layer(MAIN, "l", "null");
                    if path != format!("{MAIN}/layers/l") {
                        b.prim(&path, t.clone());
                    }
                    b.expr(&path, def.name, start.clone(), &source);
                });
                let got = evaluate_attribute(&s, &p(&path), def.name, secs(1.0)).unwrap();
                let want = ends_at.clamp(-far, far);
                for n in components(&got) {
                    assert!((n - want).abs() < 1e-6, "{t} {}: {source} is {n}", def.name);
                }
                checked += 1;
            }
            let s = stage(|b| {
                b.layer(MAIN, "l", "null");
                if path != format!("{MAIN}/layers/l") {
                    b.prim(&path, t.clone());
                }
                let keyframes = [(0.0, bent(middle)), (4.0, bent(middle))];
                b.spec(
                    &path,
                    def.name,
                    AttrSpec {
                        keyframes: keyframes.map(|(t, k)| (secs(t), k)).into(),
                        ..Default::default()
                    },
                );
            });
            for at in 0..=16 {
                let at = secs(f64::from(at) * 0.25);
                let got = evaluate_attribute(&s, &p(&path), def.name, at).unwrap();
                for n in components(&got) {
                    assert!((min..=max).contains(&n), "{t} {} at {at:?}: {n}", def.name);
                }
            }
        }
    }
    assert!(checked > 100, "{checked}");
}

/// The ranges that depend on something else: a text selector's in characters,
/// and Time Remap, which ends with the source.
#[test]
fn ranges_follow_the_units_and_the_source() {
    let s = stage(|b| {
        let l = b.layer(MAIN, "text", "text");
        for (name, units) in [("percent", "percentage"), ("index", "index")] {
            let selector = format!("{l}/{name}");
            b.prim(&selector, PrimType::TEXT_SELECTOR)
                .set(&selector, "units", Value::Enum(units.into()))
                .expr(&selector, "offset", 0.0, "time * 1000");
        }
        b.prim("/comps/inner", PrimType::COMP).set(
            "/comps/inner",
            "duration",
            Value::Time(secs(3.0)),
        );
        let l = b.layer(MAIN, "pre", "pre_comp");
        b.set(&l, "source", Value::PrimRef(p("/comps/inner")))
            .set(&l, "time_remap_enabled", true)
            .expr(&l, "time_remap", Value::Time(Time::ZERO), "time * 2 - 1");
    });
    let at = |path: &str, attr: &str, t: f64| {
        evaluate_attribute(&s, &p(&format!("{MAIN}/layers/{path}")), attr, secs(t)).unwrap()
    };
    assert_eq!(at("text/percent", "offset", 1.0), Value::Float(100.0));
    assert_eq!(at("text/index", "offset", 1.0), Value::Float(1000.0));
    for (t, source) in [(0.0, 0.0), (1.0, 1.0), (4.0, 3.0)] {
        assert_eq!(at("pre", "time_remap", t), Value::Time(secs(source)), "{t}");
    }
}

/// [`bae_anim::Pace`]: what stays the same from the first frame to the last, and what is a
/// film, as far as it is sure.
#[test]
fn layers_tell_whether_they_are_still() {
    use bae_anim::{AttrOverride, Pace};
    let inner = "/comps/inner";
    let s = stage(|b| {
        b.comp(inner, "Inner");
        b.prim("/assets", PrimType::FOLDER);
        b.prim("/assets/film", PrimType::ASSET)
            .set("/assets/film", "kind", Value::Enum("footage".into()))
            .set("/assets/film", "duration", Value::Time(secs(60.0)))
            .set("/assets/film", "has_video", true);
        let effect = |b: &mut B<'_, '_>, layer: &str| {
            b.prim(&format!("{layer}/effects"), PrimType::FOLDER);
            let e = format!("{layer}/effects/blur");
            b.prim(&e, PrimType::EFFECT)
                .set(&e, "match_name", "ADBE Gaussian Blur 2");
            e
        };
        let moves = |at: f64, v: [f64; 3]| (secs(at), Keyframe::linear(Value::Vec3(v)));
        let whole = |b: &mut B<'_, '_>, layer: &str| {
            b.set(layer, "in_point", Value::Time(secs(0.0))).set(
                layer,
                "out_point",
                Value::Time(secs(10.0)),
            );
        };
        // What it draws stays the same wherever it goes.
        let goes = b.layer(MAIN, "goes", "solid");
        b.spec(
            &goes,
            "transform:position",
            AttrSpec {
                keyframes: [moves(0.0, [0.0; 3]), moves(1.0, [9.0; 3])].into(),
                ..Default::default()
            },
        );
        let e = effect(b, &goes);
        b.set(&e, "param:0001", 5.0);
        // An effect with keyframes, with an expression of the time, with one that is a number.
        let blurs = b.layer(MAIN, "blurs", "solid");
        let e = effect(b, &blurs);
        b.spec(
            &e,
            "param:0001",
            AttrSpec {
                keyframes: [(0.0, 0.0), (1.0, 9.0)]
                    .map(|(at, v)| (secs(at), Keyframe::linear(Value::Float(v))))
                    .into(),
                ..Default::default()
            },
        );
        let ticks = b.layer(MAIN, "ticks", "solid");
        let e = effect(b, &ticks);
        b.expr(&e, "param:0001", 5.0, "time * 10");
        let number = b.layer(MAIN, "number", "solid");
        let e = effect(b, &number);
        b.expr(&e, "param:0001", 5.0, "value * 2");
        // A film, a comp of still things, and what happens as something in it moves.
        let film = b.layer(MAIN, "film", "footage");
        b.set(&film, "source", Value::PrimRef(p("/assets/film")));
        let shows = b.layer(MAIN, "shows", "pre_comp");
        b.set(&shows, "source", Value::PrimRef(p(inner)));
        for name in ["a", "b"] {
            let l = b.layer(inner, name, "solid");
            whole(b, &l);
        }
    });
    let mut ev = Evaluator::new();
    let mut paces = |s: &Stage, overrides: Vec<AttrOverride>| {
        ev.set_overrides(overrides);
        let comp = ev.evaluate_comp(s, &p(MAIN), secs(0.5)).unwrap();
        assert!(comp.errors.is_empty(), "{:?}", comp.errors);
        let of = |l: &bae_anim::EvaluatedLayer| (l.name.to_string(), l.pace);
        comp.layers
            .iter()
            .map(of)
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let now = paces(&s, Vec::new());
    for (name, pace) in [
        ("goes", Pace::Still),
        ("blurs", Pace::Unknown),
        ("ticks", Pace::Unknown),
        ("number", Pace::Still),
        ("film", Pace::Playing),
        ("shows", Pace::Still),
    ] {
        assert_eq!(now[name], pace, "{name}");
    }
    // While its blur is dragged it is another picture with every step, while it is moved not.
    let drag = |path: &str, attr: &str, v: Value| {
        vec![AttrOverride {
            prim: p(path),
            attr: attr.into(),
            spec: AttrSpec::with_value(v),
        }]
    };
    let goes = format!("{MAIN}/layers/goes");
    let blur = drag(
        &format!("{goes}/effects/blur"),
        "param:0001",
        Value::Float(7.0),
    );
    assert_eq!(paces(&s, blur)["goes"], Pace::Unknown);
    let place = drag(&goes, "transform:position", Value::Vec3([3.0; 3]));
    assert_eq!(paces(&s, place)["goes"], Pace::Still);
    let within = drag(
        &format!("{inner}/layers/a"),
        "transform:rotation",
        Value::Float(7.0),
    );
    assert_eq!(paces(&s, within)["shows"], Pace::Unknown);
    assert_eq!(paces(&s, Vec::new())["shows"], Pace::Still);
}

/// One keyframe of another layer's property is found without going through all of them
/// (#2542: sound turned into keyframes has one for every frame), and it is the one that
/// counting through them finds. They count in the layer's order, which is the comp's from its
/// end where the layer runs backwards (AE 26.2.1).
#[test]
fn a_keyframe_is_found_as_counting_finds_it() {
    let times = [0.5, 1.0, 1.25, 2.0, 3.5, 3.75];
    for stretch in [100.0, 50.0, -100.0] {
        let s = stage(|b| {
            let a = b.layer(MAIN, "Amplitude", "null");
            b.set(&a, "stretch", stretch);
            if stretch < 0.0 {
                b.set(&a, "start_time", Value::Time(secs(4.0)));
            }
            let mut keyed = AttrSpec::default();
            for (i, t) in times.iter().enumerate() {
                let value = Value::Float(10.0 + i as f64);
                keyed.keyframes.insert(secs(*t), Keyframe::linear(value));
            }
            b.spec(&a, "transform:opacity", keyed.clone());
            let found = "[p.numKeys, near(time), near(time + 0.125), near(-9), near(99),
                p.key(1).time, p.key(1).value, p.key(p.numKeys).value,
                p.key(near(time)).time, p.nearestKey(time).value].join('|')";
            for (name, near) in [
                ("Found", "p.nearestKey(t).index"),
                (
                    "Counted",
                    "(function () { var best = 0, d = 1e9;
                    for (var i = 1; i <= p.numKeys; i++) {
                        var e = Math.abs(p.key(i).time - t); if (e < d) { d = e; best = i; }
                    } return best; })()",
                ),
            ] {
                let text = b.layer(MAIN, name, "text");
                let source = format!(
                    "var p = thisComp.layer('Amplitude').transform.opacity;
                    function near(t) {{ return {near}; }} {found}"
                );
                b.expr(&text, "text:source", doc(""), &source);
            }
            // The property's own keyframes, which BAE's own evaluator reads.
            keyed.expression = Some(Expression::new(
                "nearestKey(time).index + key(2).value * 10 + numKeys * 1000",
            ));
            let own = b.layer(MAIN, "Own", "null");
            b.set(&own, "stretch", stretch);
            b.spec(&own, "transform:rotation", keyed);
        });
        for i in 0..40 {
            let comp = eval(&s, f64::from(i) * 0.125);
            assert!(comp.errors.is_empty(), "{:?}", comp.errors);
            let text = |i: usize| comp.layers[i].text.as_ref().unwrap().text.clone();
            assert_eq!(text(1), text(2), "stretch {stretch}, {i}");
            assert!(text(1).starts_with("6|"), "{}", text(1));
            let first = if stretch < 0.0 {
                "|3.5|10|15|"
            } else {
                "|10|15|"
            };
            assert!(text(1).contains(first), "{}", text(1));
            let own = comp.layers[3].transform.rotation.z;
            assert!((6111.0..6147.0).contains(&own), "{own}");
        }
    }
}

/// Without any, `numKeys` is 0 and there is none to find.
#[test]
fn a_property_without_keyframes_has_none_to_find() {
    let s = stage(|b| {
        b.layer(MAIN, "Still", "null");
        let text = b.layer(MAIN, "Info", "text");
        b.expr(
            &text,
            "text:source",
            doc(""),
            "var p = thisComp.layer('Still').transform.opacity, s = p.numKeys;
            try { p.nearestKey(1); s += ' found'; } catch (e) { s += ' none'; }
            try { p.key(1); s += ' found'; } catch (e) { s += ' none'; } s",
        );
    });
    let comp = eval(&s, 1.0);
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    assert_eq!(comp.layers[1].text.as_ref().unwrap().text, "0 none none");
}

/// Three minutes at 60 fps, ten properties asking for the nearest one: 16 ms a frame when
/// each made objects of them all.
#[test]
fn one_of_ten_thousand_keyframes_takes_no_longer() {
    let scene = |keys: i64| {
        stage(|b| {
            let a = b.layer(MAIN, "Amplitude", "null");
            let mut keyed = AttrSpec::default();
            for i in 0..keys {
                let at = Time(secs(1.0).0 / 60 * i);
                let value = Value::Float((i % 100) as f64);
                keyed.keyframes.insert(at, Keyframe::linear(value));
            }
            b.spec(&a, "transform:opacity", keyed);
            for i in 0..10 {
                let layer = b.layer(MAIN, &format!("L{i}"), "null");
                b.expr(
                    &layer,
                    "transform:rotation",
                    0.0,
                    "var p = thisComp.layer('Amplitude').transform.opacity;
                    var k = p.nearestKey(time); p.key(k.index).value + p.numKeys * 0",
                );
            }
        })
    };
    let took = |s: &Stage| {
        let mut evaluator = Evaluator::new();
        let mut at = |t: f64| evaluator.evaluate_comp(s, &p(MAIN), secs(t)).unwrap();
        at(1.0);
        let start = std::time::Instant::now();
        for i in 0..60 {
            at(1.0 + f64::from(i) / 60.0);
        }
        start.elapsed()
    };
    let (few, many) = (took(&scene(100)), took(&scene(10_800)));
    // (A thousand times as long before; the machine may be busy.)
    assert!(
        many < few * 20 + std::time::Duration::from_millis(50),
        "{few:?}, {many:?}"
    );
}

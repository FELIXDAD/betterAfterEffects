//! A rename through `attr.set` (the timeline, Effect Controls, the project
//! panel, MCP and scripts all rename so) rewrites the expressions it breaks,
//! as AE does: the cases are the ones measured in AE 26.2.1
//! (`app.project.autoFixExpressions`, what its rename runs) on comps built
//! from scratch.

use bae_model::{
    AttrSpec, AuthorId, CommandRegistry, Expression, Op, PrimPath, PrimType, Stage, Transaction,
    Value,
};
use serde_json::json;

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn prim(tx: &mut Transaction<'_>, path: &str, t: PrimType) {
    tx.apply(Op::CreatePrim {
        path: p(path),
        specifier: Default::default(),
        prim_type: Some(t),
        index: None,
    })
    .unwrap();
}

fn set(tx: &mut Transaction<'_>, path: &str, attr: &str, spec: AttrSpec) {
    tx.apply(Op::SetAttr {
        path: p(path),
        attr: attr.into(),
        spec: Some(spec),
    })
    .unwrap();
}

fn named(tx: &mut Transaction<'_>, path: &str, t: PrimType, name: &str) {
    prim(tx, path, t);
    set(
        tx,
        path,
        "name",
        AttrSpec::with_value(Value::String(name.into())),
    );
}

fn comp(tx: &mut Transaction<'_>, id: &str, name: &str) {
    named(tx, &format!("/comps/{id}"), PrimType::COMP, name);
    prim(tx, &format!("/comps/{id}/layers"), PrimType::FOLDER);
}

fn layer(tx: &mut Transaction<'_>, comp: &str, id: &str, name: &str) -> String {
    let path = format!("/comps/{comp}/layers/{id}");
    named(tx, &path, PrimType::LAYER, name);
    set(
        tx,
        &path,
        "kind",
        AttrSpec::with_value(Value::Enum("null".into())),
    );
    path
}

/// A Slider Control named `name` on `layer`, its slider at 2.
fn slider(tx: &mut Transaction<'_>, layer: &str, id: &str, name: &str) {
    let fx = format!("{layer}/effects/{id}");
    prim(tx, &format!("{layer}/effects"), PrimType::FOLDER);
    named(tx, &fx, PrimType::EFFECT, name);
    set(
        tx,
        &fx,
        "match_name",
        AttrSpec::with_value(Value::String("ADBE Slider Control".into())),
    );
    set(
        tx,
        &fx,
        "param:0001",
        AttrSpec::with_value(Value::Float(2.0)),
    );
}

fn expr(tx: &mut Transaction<'_>, layer: &str, attr: &str, value: Value, src: &str, on: bool) {
    set(
        tx,
        layer,
        attr,
        AttrSpec {
            value: Some(value),
            expression: Some(Expression {
                source: src.into(),
                enabled: on,
            }),
            ..Default::default()
        },
    );
}

const V3: Value = Value::Vec3([0.0; 3]);

/// The cases, by name: (layer, attribute).
const CASES: &[(&str, &str, &str)] = &[
    ("same_dq", "/comps/A/layers/user1", "transform:position"),
    ("same_sq", "/comps/A/layers/user1", "transform:rotation"),
    (
        "comment_dynamic",
        "/comps/A/layers/user1",
        "transform:opacity",
    ),
    ("effect_other", "/comps/A/layers/user1", "transform:scale"),
    (
        "effect_own",
        "/comps/A/layers/user1",
        "transform:anchor_point",
    ),
    ("substring", "/comps/A/layers/user4", "transform:position"),
    (
        "working_comment",
        "/comps/A/layers/user4",
        "transform:rotation",
    ),
    ("locked", "/comps/A/layers/user5", "transform:position"),
    ("other_comp", "/comps/B/layers/user2", "transform:position"),
    (
        "other_comp_own_ctrl",
        "/comps/B/layers/user2",
        "transform:rotation",
    ),
    ("disabled", "/comps/B/layers/user2", "transform:opacity"),
    ("syntax_error", "/comps/B/layers/user2", "transform:scale"),
    ("dup_first", "/comps/C/layers/user3", "transform:position"),
];

fn scene() -> Stage {
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
            prim(tx, "/comps", PrimType::FOLDER);
            comp(tx, "A", "A");
            comp(tx, "B", "B");
            comp(tx, "C", "C");
            let ctrl = layer(tx, "A", "ctrl", "ctrl");
            slider(tx, &ctrl, "gain", "Gain");
            layer(tx, "A", "ctrlbox", "ctrlbox");
            let u1 = layer(tx, "A", "user1", "user1");
            slider(tx, &u1, "fx", "Fx");
            expr(tx, &u1, "transform:position", V3, r#"thisComp.layer("ctrl").transform.position"#, true);
            expr(tx, &u1, "transform:rotation", Value::Float(0.0), "thisComp.layer('ctrl').rotation", true);
            expr(
                tx,
                &u1,
                "transform:opacity",
                Value::Float(100.0),
                "// thisComp.layer(\"ctrl\")\nvar n = \"ctrl\"; thisComp.layer(n).transform.opacity",
                true,
            );
            expr(
                tx,
                &u1,
                "transform:scale",
                V3,
                r#"var s = thisComp.layer("ctrl").effect("Gain")("Slider"); [s, s, s]"#,
                true,
            );
            expr(
                tx,
                &u1,
                "transform:anchor_point",
                V3,
                r#"var a = effect("Fx")("Slider") + thisLayer.effect("Fx")(1); [a, a, 0]"#,
                true,
            );
            let u4 = layer(tx, "A", "user4", "user4");
            expr(
                tx,
                &u4,
                "transform:position",
                V3,
                r#"thisComp.layer("ctrl").transform.position + thisComp.layer("ctrlbox").transform.position * 0"#,
                true,
            );
            expr(tx, &u4, "transform:rotation", Value::Float(0.0), "// uses \"ctrl\"\nthisComp.layer(1).rotation", true);
            let u5 = layer(tx, "A", "user5", "user5");
            expr(tx, &u5, "transform:position", V3, r#"thisComp.layer("ctrl").transform.position"#, true);
            set(tx, &u5, "locked", AttrSpec::with_value(Value::Bool(true)));
            layer(tx, "B", "ctrl", "ctrl");
            let u2 = layer(tx, "B", "user2", "user2");
            expr(tx, &u2, "transform:position", V3, r#"comp("A").layer("ctrl").transform.position"#, true);
            expr(tx, &u2, "transform:rotation", Value::Float(0.0), r#"thisComp.layer("ctrl").rotation"#, true);
            expr(tx, &u2, "transform:opacity", Value::Float(100.0), r#"comp("A").layer("ctrl").transform.opacity"#, false);
            expr(tx, &u2, "transform:scale", V3, r#"comp("A").layer("ctrl").transform.scale +"#, true);
            layer(tx, "C", "dup", "dup");
            layer(tx, "C", "dup_2", "dup");
            let u3 = layer(tx, "C", "user3", "user3");
            expr(tx, &u3, "transform:position", V3, r#"thisComp.layer("dup").transform.position"#, true);
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    stage
}

fn sources(stage: &Stage) -> Vec<(&'static str, String)> {
    CASES
        .iter()
        .map(|(case, path, attr)| {
            let src = stage
                .prim(&p(path))
                .and_then(|v| v.attr(attr))
                .and_then(|a| a.expression.as_ref())
                .map(|e| e.source.clone())
                .unwrap_or_default();
            (*case, src)
        })
        .collect()
}

/// The cases whose expression changed from `before` to `after`, with it.
fn changed(
    before: &[(&'static str, String)],
    after: &[(&'static str, String)],
) -> Vec<(&'static str, String)> {
    before
        .iter()
        .zip(after)
        .filter(|(b, a)| b.1 != a.1)
        .map(|(_, a)| a.clone())
        .collect()
}

#[test]
fn a_rename_rewrites_the_expressions_it_breaks_as_ae_does() {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let author = AuthorId::new("user:test").unwrap();
    let mut stage = scene();
    let rename = |stage: &mut Stage, path: &str, name: &str| {
        let before = sources(stage);
        reg.execute(
            stage,
            &author,
            "attr.set",
            json!({"path": path, "attr": "name", "value": {"type": "string", "value": name}}),
        )
        .unwrap();
        changed(&before, &sources(stage))
    };
    let s = |a: &'static str, b: &str| (a, b.to_owned());

    assert_eq!(
        rename(&mut stage, "/comps/A/layers/ctrl", "控制 ctrl"),
        [
            s(
                "same_dq",
                r#"thisComp.layer("控制 ctrl").transform.position"#
            ),
            s("same_sq", "thisComp.layer('控制 ctrl').rotation"),
            s(
                "comment_dynamic",
                "// thisComp.layer(\"控制 ctrl\")\nvar n = \"控制 ctrl\"; thisComp.layer(n).transform.opacity"
            ),
            s(
                "effect_other",
                r#"var s = thisComp.layer("控制 ctrl").effect("Gain")("Slider"); [s, s, s]"#
            ),
            s(
                "substring",
                r#"thisComp.layer("控制 ctrl").transform.position + thisComp.layer("ctrlbox").transform.position * 0"#
            ),
            s(
                "other_comp",
                r#"comp("A").layer("控制 ctrl").transform.position"#
            ),
            s(
                "syntax_error",
                r#"comp("A").layer("控制 ctrl").transform.scale +"#
            ),
        ]
    );
    assert_eq!(
        rename(&mut stage, "/comps/A", "A2"),
        [
            s(
                "other_comp",
                r#"comp("A2").layer("控制 ctrl").transform.position"#
            ),
            s(
                "syntax_error",
                r#"comp("A2").layer("控制 ctrl").transform.scale +"#
            ),
        ]
    );
    assert_eq!(
        rename(&mut stage, "/comps/A/layers/ctrl/effects/gain", "Gain2"),
        [s(
            "effect_other",
            r#"var s = thisComp.layer("控制 ctrl").effect("Gain2")("Slider"); [s, s, s]"#
        )]
    );
    assert_eq!(
        rename(&mut stage, "/comps/A/layers/user1/effects/fx", "Fx2"),
        [s(
            "effect_own",
            r#"var a = effect("Fx2")("Slider") + thisLayer.effect("Fx2")(1); [a, a, 0]"#
        )]
    );
    // `layer("dup")` is the first of the two: renaming the second breaks
    // nothing.
    assert_eq!(
        rename(&mut stage, "/comps/C/layers/dup_2", "dup_second"),
        []
    );
    assert_eq!(
        rename(&mut stage, "/comps/C/layers/dup", "dup_first"),
        [s(
            "dup_first",
            r#"thisComp.layer("dup_first").transform.position"#
        )]
    );
    let before_quote = sources(&stage);
    let quoted = rename(&mut stage, "/comps/A/layers/ctrl", r#"q"uote"#);
    assert_eq!(
        quoted[0],
        s("same_dq", r#"thisComp.layer("q\"uote").transform.position"#)
    );
    assert_eq!(
        quoted[1],
        s("same_sq", r#"thisComp.layer('q"uote').rotation"#)
    );
    // The rename and the expressions it fixed are one undo step.
    stage.undo(&author).unwrap();
    assert_eq!(sources(&stage), before_quote);
    // Never touched: another comp's own layer of the name, a disabled
    // expression, a working one naming it in a comment, a locked layer.
    let last = sources(&stage);
    let unchanged = |case: &str| last.iter().find(|(c, _)| *c == case).unwrap().1.clone();
    assert_eq!(
        unchanged("other_comp_own_ctrl"),
        r#"thisComp.layer("ctrl").rotation"#
    );
    assert_eq!(
        unchanged("disabled"),
        r#"comp("A").layer("ctrl").transform.opacity"#
    );
    assert_eq!(
        unchanged("working_comment"),
        "// uses \"ctrl\"\nthisComp.layer(1).rotation"
    );
    assert_eq!(
        unchanged("locked"),
        r#"thisComp.layer("ctrl").transform.position"#
    );
}

/// A script renames many layers in one transaction, which goes through the project's expressions
/// once: what else it changed in between counts as when each step is a transaction of its own.
#[test]
fn renames_of_one_transaction_know_the_edits_between_them() {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let author = AuthorId::new("user:test").unwrap();
    let project = |over: bool| {
        let mut stage = scene();
        if over {
            // The scene in the weaker of two sublayers.
            let id = bae_model::SublayerId::new("over").unwrap();
            stage.create_sublayer(id.clone(), 0).unwrap();
            stage.set_edit_target(&id).unwrap();
        }
        stage
    };
    let expressions = |stage: &Stage| {
        let mut out = Vec::new();
        for path in stage.traverse() {
            let view = stage.prim(&path).unwrap();
            for attr in view.attr_names() {
                let spec = view.attr(attr).unwrap();
                if let Some(e) = &spec.expression {
                    out.push((path.clone(), attr.to_owned(), e.source.clone()));
                }
            }
        }
        out
    };
    let mut rewritten = 0;
    for seed in 1..=16_u64 {
        let run = |tx: &mut Transaction<'_>, n: u64| {
            let mut dice = seed * 7919 + n * 104_729;
            let mut roll = |sides: usize| {
                dice = dice
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695);
                (dice >> 33) as usize % sides
            };
            let named =
                |t: &PrimType| [PrimType::LAYER, PrimType::EFFECT, PrimType::COMP].contains(t);
            let there: Vec<PrimPath> = tx.stage().traverse();
            let prims: Vec<&PrimPath> = there
                .iter()
                .filter(|p| tx.stage().prim(p).unwrap().prim_type().is_some_and(named))
                .collect();
            let layers: Vec<&&PrimPath> = (prims.iter())
                .filter(|p| p.as_str().rsplit('/').nth(1) == Some("layers"))
                .collect();
            if layers.is_empty() {
                return;
            }
            let name = ["ctrl", "Gain", "A", "dup", "x"][roll(5)];
            let (prim, layer) = (prims[roll(prims.len())], layers[roll(layers.len())]);
            let attr = ["transform:position", "transform:rotation"][roll(2)];
            let source = format!("thisComp.layer(\"{name}\").{}", &attr[10..]);
            let to = format!("/comps/{}/layers/n{n}", ["A", "B"][roll(2)]);
            let (id, params) = match roll(10) {
                0..=3 => (
                    "attr.set",
                    json!({"path": prim, "attr": "name", "value": {"type": "string", "value": name}}),
                ),
                4 | 5 => (
                    "attr.set_expression",
                    json!({"path": layer, "attr": attr, "source": source}),
                ),
                6 => ("attr.clear", json!({"path": layer, "attr": attr})),
                7 => ("prim.delete", json!({"path": prim})),
                8 => ("prim.move", json!({"from": layer, "to": to})),
                _ => ("prim.create", json!({"path": to, "prim_type": "Layer"})),
            };
            // (Some are refused.)
            let _ = reg.get(id).unwrap().run_json(tx, params);
        };
        let (mut one, mut many) = (project(seed % 2 == 0), project(seed % 2 == 0));
        one.transact(&author, "all", |tx| {
            (0..30).for_each(|n| run(tx, n));
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
        for n in 0..30 {
            let before = expressions(&many);
            many.transact(&author, "one", |tx| {
                run(tx, n);
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
            let after = expressions(&many);
            let same = before.len() == after.len() && before[..] != after[..];
            rewritten += u32::from(same);
        }
        assert_eq!(expressions(&one), expressions(&many), "seed {seed}");
    }
    assert!(rewritten > 20, "{rewritten} steps rewrote expressions");
}

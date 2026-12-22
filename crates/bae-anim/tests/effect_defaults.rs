//! An effect parameter an instance does not store reads as its default in
//! expressions: the model leaves values at their default out, and AE has a
//! value for every parameter (a new Slider Control reads 0). Its own test
//! binary: the effect definitions are registered process-wide.

use std::sync::Arc;

use bae_anim::evaluate_comp;
use bae_model::{
    AttrSpec, AuthorId, Expression, Op, PrimPath, PrimType, Stage, Time, Transaction, Value,
};

/// The app's effect definitions, as far as the Slider Control goes.
struct Controls;

const SLIDER: &str = "ADBE Slider Control";
/// A plug-in's.
const SCENE: &str = "Vendor/Scene";

impl bae_anim::EffectParams for Controls {
    fn id(&self, match_name: &str, name: &str) -> Option<u32> {
        (match_name == SLIDER && name == "Slider").then_some(1)
    }
    fn name(&self, match_name: &str, id: u32) -> Option<String> {
        (match_name == SLIDER && id == 1).then(|| "Slider".to_owned())
    }
    fn count(&self, match_name: &str) -> Option<usize> {
        (match_name == SLIDER).then_some(1)
    }
    fn id_at(&self, match_name: &str, index: usize) -> Option<u32> {
        (match_name == SLIDER && index == 1).then_some(1)
    }
    fn position(&self, match_name: &str, id: u32) -> Option<usize> {
        (match_name == SLIDER && id == 1).then_some(1)
    }
    fn defaults(&self, match_name: &str) -> Vec<(u32, Value)> {
        if match_name == SLIDER {
            vec![(1, Value::Float(0.0))]
        } else {
            Vec::new()
        }
    }
    fn is_plugin(&self, match_name: &str) -> bool {
        match_name == SCENE
    }
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn apply(tx: &mut Transaction<'_>, path: &str, attr: &str, spec: AttrSpec) {
    tx.apply(Op::SetAttr {
        path: p(path),
        attr: attr.into(),
        spec: Some(spec),
    })
    .unwrap();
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

/// A null layer with a Slider Control named Gain (its slider stored as
/// `stored`, or left at the default) and expressions reading the slider by
/// its Chinese name, English name, number and match name.
fn layer(tx: &mut Transaction<'_>, name: &str, stored: Option<f64>) {
    let l = format!("/comps/main/layers/{name}");
    prim(tx, &l, PrimType::LAYER);
    apply(
        tx,
        &l,
        "kind",
        AttrSpec::with_value(Value::Enum("null".into())),
    );
    apply(
        tx,
        &l,
        "name",
        AttrSpec::with_value(Value::String(name.into())),
    );
    let fx = format!("{l}/effects/gain");
    prim(tx, &format!("{l}/effects"), PrimType::FOLDER);
    prim(tx, &fx, PrimType::EFFECT);
    apply(
        tx,
        &fx,
        "match_name",
        AttrSpec::with_value(Value::String(SLIDER.into())),
    );
    apply(
        tx,
        &fx,
        "name",
        AttrSpec::with_value(Value::String("Gain".into())),
    );
    if let Some(v) = stored {
        apply(tx, &fx, "param:0001", AttrSpec::with_value(Value::Float(v)));
    }
    let expr = |src: &str, v: Value| AttrSpec {
        value: Some(v),
        expression: Some(Expression::new(src)),
        ..Default::default()
    };
    apply(
        tx,
        &l,
        "transform:position",
        expr(
            r#"[125 + effect("Gain")("滑块"), 180]"#,
            Value::Vec3([0.0; 3]),
        ),
    );
    apply(
        tx,
        &l,
        "transform:rotation",
        expr(
            r#"effect("Gain")(1) + effect("Gain")("Slider") * 2 + effect("Gain")("ADBE Slider Control-0001") * 4"#,
            Value::Float(9.0),
        ),
    );
}

#[test]
fn a_parameter_left_at_its_default_reads_as_the_default() {
    bae_anim::set_effect_params(Arc::new(Controls));
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
            prim(tx, "/comps", PrimType::FOLDER);
            prim(tx, "/comps/main", PrimType::COMP);
            apply(
                tx,
                "/comps/main",
                "duration",
                AttrSpec::with_value(Value::Time(Time::from_seconds(1.0))),
            );
            prim(tx, "/comps/main/layers", PrimType::FOLDER);
            layer(tx, "Zero", None);
            layer(tx, "Tiny", Some(0.25));
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    let ec = evaluate_comp(&stage, &p("/comps/main"), Time::ZERO).unwrap();
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let (zero, tiny) = (&ec.layers[0].transform, &ec.layers[1].transform);
    assert_eq!((zero.position.x, zero.position.y), (125.0, 180.0));
    assert_eq!(zero.rotation.z, 0.0);
    assert_eq!(tiny.position.x, 125.25);
    assert_eq!(tiny.rotation.z, 0.25 * 7.0);
}

/// What an effect has besides its parameters is for the plug-in that renders it;
/// BAE's own do not read it, nor does it cost them anything.
#[test]
fn a_plugin_gets_what_it_keeps_besides_the_parameters() {
    bae_anim::set_effect_params(Arc::new(Controls));
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
            prim(tx, "/comps", PrimType::FOLDER);
            prim(tx, "/comps/main", PrimType::COMP);
            let duration = Value::Time(Time::from_seconds(1.0));
            apply(
                tx,
                "/comps/main",
                "duration",
                AttrSpec::with_value(duration),
            );
            prim(tx, "/comps/main/layers", PrimType::FOLDER);
            layer(tx, "L", Some(0.25));
            let own = "/comps/main/layers/L/effects/gain";
            let theirs = "/comps/main/layers/L/effects/Scene";
            prim(tx, theirs, PrimType::EFFECT);
            let name = AttrSpec::with_value(Value::String(SCENE.into()));
            apply(tx, theirs, "match_name", name);
            for fx in [own, theirs] {
                let state = AttrSpec::with_value(Value::Bytes(vec![1, 2]));
                apply(tx, fx, bae_model::effect::STATE_ATTR, state);
            }
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    let ec = evaluate_comp(&stage, &p("/comps/main"), Time::ZERO).unwrap();
    let kept = |match_name: &str| {
        let mut all = ec.layers[0].effects.iter();
        let fx = all.find(|e| e.match_name == match_name).unwrap();
        fx.param(bae_model::effect::STATE_PARAM).cloned()
    };
    assert_eq!(kept(SCENE), Some(Value::Bytes(vec![1, 2])));
    assert_eq!(kept(SLIDER), None);
}

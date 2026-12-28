//! A clip that another track cuts out, while transitions go on around it: what cuts it out stays
//! the right one.

use bae_model::{
    AuthorId, FrameRate, ModelError, Op, PrimPath, PrimType, Specifier, Stage, Time, Transaction,
    Value,
};
use bae_render::{AnimEvaluator, CompEvaluator, LayerContent, RenderComp};

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

fn create(tx: &mut Transaction<'_>, path: &str, t: PrimType, attrs: &[(&str, Value)]) {
    let op = Op::CreatePrim {
        path: p(path),
        specifier: Specifier::Def,
        prim_type: Some(t),
        index: None,
    };
    tx.apply(op).unwrap();
    for (attr, value) in attrs {
        let op = Op::SetValue {
            path: p(path),
            attr: (*attr).to_owned(),
            value: Some(value.clone()),
        };
        tx.apply(op).unwrap();
    }
}

fn clip(tx: &mut Transaction<'_>, path: &str, from: f64, to: f64) {
    let attrs = [
        ("source", Value::PrimRef(p("/red"))),
        ("anchor", Value::Time(s(from))),
        ("tail", Value::Time(s(to - from))),
    ];
    create(tx, path, PrimType::CLIP, &attrs);
}

fn dissolve(tx: &mut Transaction<'_>, path: &str) {
    let attrs = [
        (
            "match_name",
            Value::String("ADBE Cross Dissolve New".into()),
        ),
        ("before", Value::Time(s(0.5))),
        ("after", Value::Time(s(0.5))),
    ];
    create(tx, path, PrimType::TRANSITION, &attrs);
}

/// On V1 `a` and `b`, which dissolve at two seconds, on V2 `c`, on V3 `title`, which comes by a
/// dissolve at three. V3 cuts `b` out.
fn cut() -> Stage {
    let mut stage = Stage::new();
    let author = AuthorId::new("user:test").unwrap();
    let done = stage.transact(&author, "test", |tx| {
        let red = [
            ("kind", Value::Enum("solid".into())),
            ("width", Value::Int(64)),
            ("height", Value::Int(36)),
        ];
        create(tx, "/red", PrimType::ASSET, &red);
        let cut = [
            ("frame_rate", Value::FrameRate(FrameRate::FPS_25)),
            ("width", Value::Int(64)),
            ("height", Value::Int(36)),
        ];
        create(tx, "/cut", PrimType::SEQUENCE, &cut);
        for track in ["v1", "v2", "v3"] {
            create(tx, &format!("/cut/{track}"), PrimType::TRACK, &[]);
        }
        clip(tx, "/cut/v1/a", 0.0, 2.0);
        clip(tx, "/cut/v1/b", 2.0, 6.0);
        dissolve(tx, "/cut/v1/b/transition_in");
        clip(tx, "/cut/v2/c", 0.0, 6.0);
        clip(tx, "/cut/v3/before", 0.0, 3.0);
        clip(tx, "/cut/v3/title", 3.0, 6.0);
        dissolve(tx, "/cut/v3/title/transition_in");
        create(tx, "/cut/v1/b/effects", PrimType::FOLDER, &[]);
        let key = [
            (
                "match_name",
                Value::String("ADBE Legacy Key Track Matte".into()),
            ),
            ("param:0001", Value::Int(4)),
        ];
        create(tx, "/cut/v1/b/effects/key", PrimType::EFFECT, &key);
        Ok::<(), ModelError>(())
    });
    done.unwrap();
    stage
}

fn at(stage: &Stage, seconds: f64) -> RenderComp {
    let mut eval = AnimEvaluator::new(None);
    eval.evaluate(stage, &p("/cut"), s(seconds)).unwrap()
}

/// The layers, each with whether it is seen and what cuts it out.
fn said(comp: &RenderComp) -> Vec<String> {
    let name = |i: usize| comp.layers[i].path.name().to_owned();
    let one = |(i, l): (usize, &bae_render::RenderLayer)| {
        let hidden = if l.visible { "" } else { " hidden" };
        let matte = l.track_matte.map(|m| format!(" by {}", name(m.layer)));
        format!("{}{hidden}{}", name(i), matte.unwrap_or_default())
    };
    comp.layers.iter().enumerate().map(one).collect()
}

#[test]
fn a_matte_is_the_right_one_during_transitions() {
    let stage = cut();
    // By itself.
    let plain = ["title hidden", "c", "b by title"];
    assert_eq!(said(&at(&stage, 4.0)), plain);
    // While it comes it is cut out in the picture that comes, and there alone.
    let comes = at(&stage, 2.0);
    assert_eq!(said(&comes), ["before hidden", "c", "b"]);
    let transition = comes.layers[2].transition.as_ref().unwrap();
    let picture = transition.comes.as_ref().unwrap();
    assert_eq!(said(picture), ["before hidden", "b by before"]);
    let LayerContent::Comp(goes) = &comes.layers[2].content else {
        panic!("{:?}", comes.layers[2].content);
    };
    assert_eq!(said(goes), ["a"]);
    // While what cuts it out comes, that transition does; it has taken the place of two layers.
    let both = at(&stage, 3.0);
    assert_eq!(said(&both), ["title hidden", "c", "b by title"]);
    assert!(both.layers[0].transition.is_some());
}

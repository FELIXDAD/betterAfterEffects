//! A sequence once more in another shape.

use bae_edit::Timeline;
use bae_model::{
    AttrSpec, AuthorId, CommandRegistry, FrameRate, Keyframe, ModelError, Op, PrimPath, PrimType,
    Specifier, Stage, Time, Transaction, Value,
};
use serde_json::{Value as Json, json};

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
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

fn sized(width: i64, height: i64) -> [(&'static str, Value); 2] {
    [("width", Value::Int(width)), ("height", Value::Int(height))]
}

fn clip(tx: &mut Transaction<'_>, path: &str, source: &str) {
    let attrs = [
        ("source", Value::PrimRef(p(source))),
        ("tail", Value::Time(Time::from_seconds(2.0))),
    ];
    create(tx, path, PrimType::CLIP, &attrs);
}

/// 1920 × 1080: a film of 3840 × 2160 that moves, and a title over it.
fn cut() -> (Stage, CommandRegistry, AuthorId) {
    let author = AuthorId::new("user:test").unwrap();
    let mut stage = Stage::new();
    let done = stage.transact(&author, "test", |tx| {
        create(tx, "/film", PrimType::ASSET, &sized(3840, 2160));
        let rate = ("frame_rate", Value::FrameRate(FrameRate::FPS_25));
        let name = ("name", Value::String("Cut".into()));
        let [wide, high] = sized(1920, 1080);
        create(tx, "/cut", PrimType::SEQUENCE, &[rate, name, wide, high]);
        for track in ["v1", "v2"] {
            create(tx, &format!("/cut/{track}"), PrimType::TRACK, &[]);
        }
        create(tx, "/cut/graphics", PrimType::FOLDER, &[]);
        create(
            tx,
            "/cut/graphics/title",
            PrimType::COMP,
            &sized(1920, 1080),
        );
        clip(tx, "/cut/v1/film", "/film");
        clip(tx, "/cut/v2/title", "/cut/graphics/title");
        let key = |t: f64, x: f64| {
            let value = Value::Vec2([x, 540.0]);
            (Time::from_seconds(t), Keyframe::linear(value))
        };
        tx.apply(Op::SetAttr {
            path: p("/cut/v1/film"),
            attr: "transform:position".into(),
            spec: Some(AttrSpec {
                keyframes: [key(0.0, 800.0), key(1.0, 960.0)].into(),
                ..AttrSpec::default()
            }),
        })?;
        Ok::<(), ModelError>(())
    });
    done.unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_edit::register_commands(&mut commands).unwrap();
    bae_motion::register_commands(&mut commands);
    (stage, commands, author)
}

#[test]
fn it_fills_the_new_frame_and_titles_stay_whole() {
    let (mut stage, commands, author) = cut();
    let params = json!({
        "sequence": "/cut", "width": 1080, "height": 1920, "name": "Cut (9x16)",
    });
    let done = commands.execute(&mut stage, &author, "sequence.reframe", params);
    let made: Json = done.unwrap().output;
    let new = p(made["sequence"].as_str().unwrap());
    let t = Timeline::read(&stage, &new).unwrap();
    assert_eq!(
        (t.sequence.size, t.sequence.name.as_str()),
        ([1080, 1920], "Cut (9x16)")
    );
    let said = |track: usize| {
        let clip = &t.tracks[track].clips()[0];
        let view = stage.prim(&clip.path).unwrap();
        let position = view.attr("transform:position").unwrap();
        assert!(position.keyframes.is_empty());
        assert_eq!(position.value, Some(Value::Vec2([540.0, 960.0])));
        let Some(Value::Vec2([x, y])) = view.value("transform:scale").cloned() else {
            panic!("no scale");
        };
        assert_eq!(x, y);
        (x, clip.source.clone().unwrap())
    };
    // As high as the frame; as wide as it, and its own title.
    let (film, _) = said(0);
    assert!((film - 1920.0 / 2160.0 * 100.0).abs() < 1e-6, "{film}");
    let (title, source) = said(1);
    assert!((title - 1080.0 / 1920.0 * 100.0).abs() < 1e-6, "{title}");
    assert!(source.as_str().starts_with(&format!("{new}/")), "{source}");
    // The one there was stays as it is, and it is one step.
    let old = stage.prim(&p("/cut/v1/film")).unwrap();
    assert_eq!(old.attr("transform:position").unwrap().keyframes.len(), 2);
    assert!(stage.undo(&author).is_some());
    assert!(stage.prim(&new).is_none());
    let wrong = json!({"sequence": "/cut", "width": 0, "height": 100});
    assert!(
        commands
            .execute(&mut stage, &author, "sequence.reframe", wrong)
            .is_err()
    );
}

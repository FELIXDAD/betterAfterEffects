//! Clips made into a comp: what is seen afterwards is what was seen before.

use bae_anim::{EvaluatedComp, Evaluator, LayerSource};
use bae_model::{
    AttrSpec, AuthorId, CommandRegistry, FrameRate, Keyframe, ModelError, Op, PrimPath, PrimType,
    Specifier, Stage, Time, Transaction, Value,
};
use serde_json::{Value as Json, json};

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

/// `[start, end, from]`, of a film.
fn clip(tx: &mut Transaction<'_>, path: &str, times: [f64; 3], more: &[(&str, Value)]) {
    let [start, end, from] = times.map(s);
    let mut attrs = vec![
        ("source", Value::PrimRef(p("/film"))),
        ("anchor", Value::Time(start)),
        ("anchor_source", Value::Time(from)),
        ("tail", Value::Time(end - start)),
    ];
    attrs.extend(more.iter().cloned());
    create(tx, path, PrimType::CLIP, &attrs);
}

fn keys(tx: &mut Transaction<'_>, path: &str, attr: &str, keys: [(f64, Value); 2]) {
    let keys = keys.map(|(t, v)| (s(t), Keyframe::linear(v)));
    let op = Op::SetAttr {
        path: p(path),
        attr: attr.into(),
        spec: Some(AttrSpec {
            keyframes: keys.into_iter().collect(),
            ..AttrSpec::default()
        }),
    };
    tx.apply(op).unwrap();
}

struct Film {
    stage: Stage,
    commands: CommandRegistry,
    author: AuthorId,
}

impl Film {
    /// 1280 × 720 at 25 frames a second; a film of 960 × 540 at 24. On V1 `a`, `b` moving and
    /// half as fast, `c` cropped; on V2 `d` twice as fast and backwards. On A1 a sound.
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        bae_motion::register_commands(&mut commands);
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let done = stage.transact(&author, "test", |tx| {
            let film = [
                ("frame_rate", Value::FrameRate(FrameRate::FPS_24)),
                ("duration", Value::Time(s(10.0))),
                ("width", Value::Int(960)),
                ("height", Value::Int(540)),
                ("name", Value::String("Film".into())),
            ];
            create(tx, "/film", PrimType::ASSET, &film);
            let cut = [
                ("frame_rate", Value::FrameRate(FrameRate::FPS_25)),
                ("width", Value::Int(1280)),
                ("height", Value::Int(720)),
                ("name", Value::String("Cut".into())),
            ];
            create(tx, "/cut", PrimType::SEQUENCE, &cut);
            for track in ["v1", "v2"] {
                create(tx, &format!("/cut/{track}"), PrimType::TRACK, &[]);
            }
            let sound = [("track_kind", Value::Enum("audio".into()))];
            create(tx, "/cut/a1", PrimType::TRACK, &sound);
            let half = Value::Vec2([50.0, 50.0]);
            clip(
                tx,
                "/cut/v1/a",
                [1.0, 3.0, 1.0],
                &[("transform:scale", half)],
            );
            let slow = [("speed", Value::Float(50.0))];
            clip(tx, "/cut/v1/b", [3.0, 5.0, 4.0], &slow);
            let from = Value::Vec2([0.0, 0.0]);
            let to = Value::Vec2([640.0, 100.0]);
            keys(
                tx,
                "/cut/v1/b",
                "transform:position",
                [(4.0, from), (5.0, to)],
            );
            let (dark, light) = (Value::Float(20.0), Value::Float(100.0));
            keys(
                tx,
                "/cut/v1/b",
                "transform:opacity",
                [(4.0, dark), (5.0, light)],
            );
            let crop = [("crop:left", Value::Float(25.0))];
            clip(tx, "/cut/v1/c", [5.0, 7.0, 0.0], &crop);
            let back = [
                ("speed", Value::Float(200.0)),
                ("reverse", Value::Bool(true)),
            ];
            clip(tx, "/cut/v2/d", [2.0, 4.0, 9.0], &back);
            clip(tx, "/cut/a1/s", [1.0, 3.0, 1.0], &[]);
            Ok::<(), ModelError>(())
        });
        done.unwrap();
        Film {
            stage,
            commands,
            author,
        }
    }

    fn run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        let done = self
            .commands
            .execute(&mut self.stage, &self.author, id, params);
        done.map(|d| d.output).map_err(|e| e.to_string())
    }

    /// From the top to the bottom: which frame of the film, where two of its corners are, how
    /// much of it is there and how much is cut off.
    fn seen(&self, seconds: f64) -> Vec<String> {
        let comp = Evaluator::new().evaluate_comp(&self.stage, &p("/cut"), s(seconds));
        let mut out = Vec::new();
        shown(&comp.unwrap(), &|at| at, 1.0, &mut out);
        out
    }
}

fn shown(
    comp: &EvaluatedComp,
    outer: &dyn Fn([f64; 2]) -> [f64; 2],
    much: f64,
    out: &mut Vec<String>,
) {
    for layer in comp.layers.iter().filter(|l| l.visible && l.active) {
        let m = layer.world_matrix.to_cols_array();
        let to =
            |[x, y]: [f64; 2]| outer([m[0] * x + m[4] * y + m[12], m[1] * x + m[5] * y + m[13]]);
        let much = much * layer.opacity;
        if let Some(mix) = &layer.transition {
            let name = &mix.effect.match_name;
            out.push(format!("{name} {:.3}", mix.progress));
        }
        match &layer.source {
            LayerSource::Asset { time, .. } => {
                let frame = FrameRate::FPS_24.time_to_frame(*time);
                let corners = [to([0.0, 0.0]), to([960.0, 540.0])];
                let masks = layer.masks.len();
                out.push(format!("{frame} {corners:.2?} {much:.3} {masks}"));
            }
            LayerSource::Comp { nested, .. } => {
                shown(nested.as_ref().expect("a comp"), &to, much, out);
            }
            LayerSource::None => panic!("{}", layer.path),
        }
    }
}

const TIMES: [f64; 9] = [1.0, 1.52, 2.0, 2.52, 3.0, 3.48, 3.96, 4.4, 6.0];

#[test]
fn a_comp_shows_what_the_clips_did() {
    let mut film = Film::new();
    let before = TIMES.map(|t| film.seen(t));
    assert_eq!(before[3].len(), 2, "{before:?}");
    let clips = ["v1/a", "v1/b", "v1/c", "v2/d", "a1/s"].map(|c| format!("/cut/{c}"));
    let made = film.run("comp.from_clips", json!({"clips": clips, "name": "Shot"}));
    let made = made.unwrap();
    let t = bae_edit::Timeline::read(&film.stage, &p("/cut")).unwrap();
    let left: Vec<_> = t.clips().map(|(_, c)| c.path.to_string()).collect();
    assert_eq!(left, [made["clip"].as_str().unwrap(), "/cut/a1/s"]);
    assert_eq!(made["layers"].as_array().unwrap().len(), 4);
    for (seconds, before) in TIMES.into_iter().zip(before) {
        assert_eq!(film.seen(seconds), before, "{seconds}");
    }
    // What is done in the comp shows in the sequence.
    let layer = &made["layers"][1];
    let gone = json!({"path": layer, "attr": "enabled", "value": {"type": "bool", "value": false}});
    film.run("attr.set", gone).unwrap();
    assert_eq!(film.seen(1.0), Vec::<String>::new());
    // One step to undo.
    assert!(film.stage.undo(&film.author).is_some());
    assert!(film.stage.undo(&film.author).is_some());
    assert!(film.stage.prim(&p("/cut/v1/a")).is_some());
    assert!(
        film.stage
            .prim(&p(made["comp"].as_str().unwrap()))
            .is_none()
    );
}

/// One that goes at several speeds does so in the comp.
#[test]
fn a_comp_keeps_the_speeds() {
    let mut film = Film::new();
    let ramp = json!({
        "clip": "/cut/v1/c", "speeds": [100.0, 300.0],
        "points": [{"from": s(0.5), "to": s(1.5)}],
    });
    film.run("clip.set_ramp", ramp).unwrap();
    let times = [5.0, 5.48, 5.76, 6.0];
    let before = times.map(|t| film.seen(t));
    assert_ne!(before[2], before[1]);
    let made = json!({"clips": ["/cut/v1/c"], "name": "Fast"});
    film.run("comp.from_clips", made).unwrap();
    for (seconds, before) in times.into_iter().zip(before) {
        assert_eq!(film.seen(seconds), before, "{seconds}");
    }
}

/// What was cut out by another track is cut out by that layer.
#[test]
fn a_track_matte_is_one_of_the_comp() {
    let mut film = Film::new();
    let author = film.author.clone();
    let done = film.stage.transact(&author, "test", |tx| {
        create(tx, "/cut/v1/b/effects", PrimType::FOLDER, &[]);
        let luma = [
            (
                "match_name",
                Value::String("ADBE Legacy Key Track Matte".into()),
            ),
            ("param:0001", Value::Int(3)),
            ("param:0002", Value::Int(2)),
        ];
        create(tx, "/cut/v1/b/effects/key", PrimType::EFFECT, &luma);
        Ok::<(), ModelError>(())
    });
    done.unwrap();
    // `b` alone is seen, not `d`, which is over it.
    let before = film.seen(3.48);
    assert_eq!(before.len(), 1, "{before:?}");
    let clips = ["/cut/v1/b", "/cut/v2/d"];
    let made = film.run(
        "comp.from_clips",
        json!({"clips": clips, "name": "Cut out"}),
    );
    let made = made.unwrap();
    assert_eq!(film.seen(3.48), before);
    let [matte, cut] = [0, 1].map(|i| p(made["layers"][i].as_str().unwrap()));
    let view = film.stage.prim(&cut).unwrap();
    assert_eq!(view.value("track_matte").unwrap().as_str(), Some("luma"));
    let layer = view.value("track_matte_layer").unwrap().as_prim_ref();
    assert_eq!(layer, Some(&matte));
    assert!(bae_motion::effect::effects_of(&film.stage, &cut).is_empty());
}

/// Only some of them; and what cannot be done says why.
#[test]
fn only_what_was_chosen() {
    let mut film = Film::new();
    let before = TIMES.map(|t| film.seen(t));
    let made = film.run("comp.from_clips", json!({"clips": ["/cut/v2/d"]}));
    let made = made.unwrap();
    assert_eq!(made["layers"].as_array().unwrap().len(), 1);
    assert!(made["clip"].as_str().unwrap().starts_with("/cut/v2/"));
    for (seconds, before) in TIMES.into_iter().zip(before) {
        assert_eq!(film.seen(seconds), before, "{seconds}");
    }
    let sound = film.run("comp.from_clips", json!({"clips": ["/cut/a1/s"]}));
    assert!(sound.unwrap_err().contains("no picture"));
    assert!(
        film.run("comp.from_clips", json!({"clips": ["/film"]}))
            .is_err()
    );
}

/// Two clips that a transition joins stay together, with it.
#[test]
fn a_transition_comes_along() {
    let mut film = Film::new();
    let done = film.stage.transact(&film.author, "test", |tx| {
        let fade = [
            (
                "match_name",
                Value::String("ADBE Cross Dissolve New".into()),
            ),
            ("before", Value::Time(s(0.48))),
            ("after", Value::Time(s(0.52))),
        ];
        create(tx, "/cut/v1/b/transition_in", PrimType::TRANSITION, &fade);
        Ok::<(), ModelError>(())
    });
    done.unwrap();
    const NEAR: [f64; 6] = [2.0, 2.6, 2.96, 3.0, 3.4, 4.4];
    let before = NEAR.map(|t| film.seen(t));
    assert!(before[2].iter().any(|l| l.contains("Dissolve")));
    let clips = ["v1/a", "v1/b", "v2/d"].map(|c| format!("/cut/{c}"));
    let made = film.run("comp.from_clips", json!({"clips": clips}));
    assert_eq!(made.unwrap()["layers"].as_array().unwrap().len(), 2);
    for (seconds, before) in NEAR.into_iter().zip(before) {
        assert_eq!(film.seen(seconds), before, "{seconds}");
    }
}

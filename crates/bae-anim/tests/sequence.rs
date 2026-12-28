//! A sequence evaluated: the clips on screen as layers, with what each shows then.

use bae_anim::{EvaluatedComp, EvaluatedLayer, Evaluator, LayerSource};
use bae_model::{
    AttrSpec, AuthorId, FrameRate, Keyframe, LayerKind, ModelError, Op, PrimPath, PrimType,
    Specifier, Stage, Time, Transaction, Value,
};
use glam::DVec3;

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

fn edit(stage: &mut Stage, f: impl FnOnce(&mut Transaction<'_>)) {
    let author = AuthorId::new("user:test").unwrap();
    let done = stage.transact(&author, "test", |tx| {
        f(tx);
        Ok::<(), ModelError>(())
    });
    done.unwrap();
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
        set(tx, path, attr, value.clone());
    }
}

fn set(tx: &mut Transaction<'_>, path: &str, attr: &str, value: Value) {
    let op = Op::SetValue {
        path: p(path),
        attr: attr.to_owned(),
        value: Some(value),
    };
    tx.apply(op).unwrap();
}

fn clip(
    tx: &mut Transaction<'_>,
    path: &str,
    source: &str,
    times: [f64; 3],
    more: &[(&str, Value)],
) {
    let [start, end, from] = times.map(s);
    let attrs = [
        ("source", Value::PrimRef(p(source))),
        ("anchor", Value::Time(start)),
        ("anchor_source", Value::Time(from)),
        ("tail", Value::Time(end - start)),
    ];
    create(tx, path, PrimType::CLIP, &attrs);
    for (attr, value) in more {
        set(tx, path, attr, value.clone());
    }
}

/// 1920 × 1080 at 25 frames a second: a film of ten seconds at 24, half as large.
fn project() -> Stage {
    let mut stage = Stage::new();
    edit(&mut stage, |tx| {
        let film = [
            ("frame_rate", Value::FrameRate(FrameRate::FPS_24)),
            ("duration", Value::Time(s(10.0))),
            ("width", Value::Int(960)),
            ("height", Value::Int(540)),
        ];
        create(tx, "/film", PrimType::ASSET, &film);
        let cut = [("frame_rate", Value::FrameRate(FrameRate::FPS_25))];
        create(tx, "/cut", PrimType::SEQUENCE, &cut);
        for track in ["v1", "v2"] {
            create(tx, &format!("/cut/{track}"), PrimType::TRACK, &[]);
        }
    });
    stage
}

fn at(stage: &Stage, path: &str, seconds: f64) -> EvaluatedComp {
    Evaluator::new()
        .evaluate_comp(stage, &p(path), s(seconds))
        .unwrap()
}

fn names(comp: &EvaluatedComp) -> Vec<&str> {
    let seen = comp.layers.iter().filter(|l| l.visible);
    seen.map(|l| l.path.name()).collect()
}

/// Which frame of the film a layer shows.
fn frame(l: &EvaluatedLayer) -> i64 {
    match &l.source {
        LayerSource::Asset { time, .. } => {
            let n = FrameRate::FPS_24.time_to_frame(*time);
            assert_eq!(FrameRate::FPS_24.frame_to_time(n), *time, "on a frame");
            n
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_is_on_screen() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        clip(tx, "/cut/v1/a", "/film", [0.0, 2.0, 1.0], &[]);
        clip(
            tx,
            "/cut/v1/b",
            "/film",
            [2.0, 4.0, 5.0],
            &[("speed", Value::Float(200.0))],
        );
        clip(tx, "/cut/v2/top", "/film", [1.0, 3.0, 0.0], &[]);
        clip(
            tx,
            "/cut/v2/off",
            "/film",
            [3.0, 4.0, 0.0],
            &[("enabled", Value::Bool(false))],
        );
        // It begins a second before the film does and ends one after it.
        clip(tx, "/cut/v1/over", "/film", [5.0, 17.0, -1.0], &[]);
    });
    let first = at(&stage, "/cut", 0.5);
    assert_eq!(
        (first.width, first.height, first.duration),
        (1920, 1080, s(17.0))
    );
    assert_eq!(names(&first), ["a"]);
    // The top track first, as a comp has it.
    let both = at(&stage, "/cut", 1.0);
    assert_eq!(names(&both), ["top", "a"]);
    assert_eq!([frame(&both.layers[0]), frame(&both.layers[1])], [0, 48]);
    let fast = at(&stage, "/cut", 2.52);
    assert_eq!(names(&fast), ["top", "b"]);
    assert_eq!(frame(&fast.layers[1]), 144);
    assert_eq!(names(&at(&stage, "/cut", 3.5)), ["b"]);
    for (seconds, there) in [
        (4.5, false),
        (5.5, false),
        (6.0, true),
        (15.96, true),
        (16.0, false),
    ] {
        assert_eq!(
            names(&at(&stage, "/cut", seconds)).len(),
            usize::from(there),
            "{seconds}"
        );
    }
}

/// In the middle unless it says where, and its keys in the source's time.
#[test]
fn where_a_clip_is() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        clip(
            tx,
            "/cut/v1/a",
            "/film",
            [0.0, 2.0, 3.0],
            &[("speed", Value::Float(50.0))],
        );
        clip(
            tx,
            "/cut/v2/b",
            "/film",
            [0.0, 2.0, 0.0],
            &[
                ("fit", Value::Enum("scale_to_frame".into())),
                ("transform:position", Value::Vec2([100.0, 200.0])),
                ("transform:anchor_point", Value::Vec2([0.0, 0.0])),
                ("transform:scale", Value::Vec2([50.0, 100.0])),
                ("crop:left", Value::Float(25.0)),
            ],
        );
        let keys = [(3.0, 0.0), (4.0, 100.0)];
        let keys = keys.map(|(t, v)| (s(t), Keyframe::linear(Value::Float(v))));
        let op = Op::SetAttr {
            path: p("/cut/v1/a"),
            attr: "transform:opacity".into(),
            spec: Some(AttrSpec {
                keyframes: keys.into_iter().collect(),
                ..AttrSpec::default()
            }),
        };
        tx.apply(op).unwrap();
    });
    let comp = at(&stage, "/cut", 1.0);
    let [b, a] = &comp.layers[..] else { panic!() };
    let corner = |l: &EvaluatedLayer, x: f64, y: f64| {
        let q = l.world_matrix.transform_point3(DVec3::new(x, y, 0.0));
        [q.x.round(), q.y.round()]
    };
    assert_eq!(corner(a, 0.0, 0.0), [480.0, 270.0]);
    // Half a second of its source at half the speed.
    assert!((a.opacity - 0.5).abs() < 1e-9, "{}", a.opacity);
    // Twice as large fills the frame; of that half the width.
    assert_eq!(corner(b, 0.0, 0.0), [100.0, 200.0]);
    assert_eq!(corner(b, 960.0, 540.0), [1060.0, 1280.0]);
    assert_eq!(b.masks[0].shape.vertices[0], [240.0, 0.0]);
    assert_eq!((a.kind, a.masks.len()), (LayerKind::Footage, 0));
}

#[test]
fn a_transition_has_both_its_sides() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        clip(tx, "/cut/v1/a", "/film", [0.0, 2.0, 1.0], &[]);
        // There is no more of the film before it.
        clip(tx, "/cut/v1/b", "/film", [2.0, 4.0, 0.0], &[]);
        create(
            tx,
            "/cut/v1/b/transition_in",
            PrimType::TRANSITION,
            &[
                (
                    "match_name",
                    Value::String("ADBE Cross Dissolve New".into()),
                ),
                ("before", Value::Time(s(0.48))),
                ("after", Value::Time(s(0.52))),
                ("param:0016", Value::Float(30.0)),
            ],
        );
    });
    let comp = at(&stage, "/cut", 1.72);
    assert_eq!(names(&comp), ["b"]);
    let t = comp.layers[0].transition.as_deref().unwrap();
    assert_eq!((t.from, t.to), (Some(1), Some(0)));
    assert!((t.progress - 0.2).abs() < 1e-9 && (t.step - 0.04).abs() < 1e-9);
    assert_eq!(t.effect.match_name, "ADBE Cross Dissolve New");
    assert_eq!(t.effect.params["0016"], Value::Float(30.0));
    // Its first frame again and again.
    assert_eq!([frame(&comp.layers[0]), frame(&comp.layers[1])], [0, 65]);
    assert!(
        at(&stage, "/cut", 1.48)
            .layers
            .iter()
            .all(|l| l.transition.is_none())
    );
    // The other way round it goes from what comes.
    edit(&mut stage, |tx| {
        set(tx, "/cut/v1/b/transition_in", "reverse", Value::Bool(true));
    });
    let comp = at(&stage, "/cut", 1.72);
    let t = comp.layers[0].transition.as_deref().unwrap();
    assert_eq!((t.from, t.to), (Some(0), Some(1)));
    assert!((t.progress - 0.8).abs() < 1e-9);
}

/// A comp in a sequence, that sequence in another one, and a sequence in a comp.
#[test]
fn one_in_another() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        let rate = ("frame_rate", Value::FrameRate(FrameRate::FPS_24));
        create(
            tx,
            "/comp",
            PrimType::COMP,
            &[rate, ("duration", Value::Time(s(3.0)))],
        );
        create(tx, "/comp/layers", PrimType::FOLDER, &[]);
        let layer = [
            ("kind", Value::Enum("solid".into())),
            ("out_point", Value::Time(s(3.0))),
        ];
        create(tx, "/comp/layers/title", PrimType::LAYER, &layer);
        clip(tx, "/cut/v1/comp", "/comp", [1.0, 6.0, 0.0], &[]);
        create(tx, "/outer", PrimType::SEQUENCE, &[]);
        create(tx, "/outer/v1", PrimType::TRACK, &[]);
        clip(tx, "/outer/v1/cut", "/cut", [0.0, 9.0, 1.0], &[]);
        create(
            tx,
            "/around",
            PrimType::COMP,
            &[("duration", Value::Time(s(9.0)))],
        );
        create(tx, "/around/layers", PrimType::FOLDER, &[]);
        let layer = [
            ("kind", Value::Enum("pre_comp".into())),
            ("source", Value::PrimRef(p("/cut"))),
            ("out_point", Value::Time(s(9.0))),
        ];
        create(tx, "/around/layers/edit", PrimType::LAYER, &layer);
    });
    let inner = |l: &EvaluatedLayer| match &l.source {
        LayerSource::Comp { nested, time, .. } => (*time, nested.clone().unwrap()),
        other => panic!("{other:?}"),
    };
    let outer = at(&stage, "/outer", 1.0);
    let (time, cut) = inner(&outer.layers[0]);
    assert_eq!((time, names(&cut)), (s(2.0), vec!["comp"]));
    let (time, comp) = inner(&cut.layers[0]);
    assert_eq!((time, names(&comp)), (s(1.0), vec!["title"]));
    // Its three seconds are over then.
    assert!(names(&at(&stage, "/cut", 4.5)).is_empty());
    let around = at(&stage, "/around", 2.0);
    assert_eq!(names(&inner(&around.layers[0]).1), ["comp"]);
}

/// What was evaluated before does not stay when something changes.
#[test]
fn after_an_edit() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        clip(tx, "/cut/v1/a", "/film", [0.0, 2.0, 1.0], &[])
    });
    let mut evaluator = Evaluator::new();
    let mut see = |stage: &Stage| {
        let comp = evaluator.evaluate_comp(stage, &p("/cut"), s(1.0)).unwrap();
        let shown = comp.layers.iter().filter(|l| l.visible);
        shown.map(|l| (frame(l), l.opacity)).collect::<Vec<_>>()
    };
    assert_eq!(see(&stage), [(48, 1.0)]);
    edit(&mut stage, |tx| {
        set(tx, "/cut/v1/a", "anchor_source", Value::Time(s(2.0)));
        set(tx, "/cut/v1/a", "transform:opacity", Value::Float(50.0));
    });
    assert_eq!(see(&stage), [(72, 0.5)]);
}

/// A footage item by itself: as large as it is and at its own rate, nothing done to it.
#[test]
fn an_item_by_itself() {
    let stage = project();
    let film = at(&stage, "/film", 1.0);
    assert_eq!((film.width, film.height), (960, 540));
    assert_eq!(film.frame_rate, FrameRate::FPS_24);
    let layer = &film.layers[0];
    assert_eq!((film.layers.len(), frame(layer)), (1, 24));
    let middle = DVec3::new(480.0, 270.0, 0.0);
    let there = layer.world_matrix.transform_point3(middle);
    assert!((there - middle).length() < 1e-9);
    // It is over after ten seconds.
    assert!(!at(&stage, "/film", 10.5).layers.iter().any(|l| l.visible));
}

/// One frame all along: the first, the last or any other. What is on top of it goes on.
#[test]
fn a_frame_is_held() {
    let mut stage = project();
    let word = |v: &str| ("frame_hold", Value::Enum(v.into()));
    edit(&mut stage, |tx| {
        let first = [
            word("in"),
            ("frame_interp", Value::Enum("frame_blend".into())),
        ];
        clip(tx, "/cut/v1/first", "/film", [0.0, 2.0, 1.0], &first);
        clip(tx, "/cut/v1/last", "/film", [2.0, 4.0, 1.0], &[word("out")]);
        for (name, from, at) in [("some", 4.0, 5.0), ("over", 6.0, 20.0)] {
            let path = format!("/cut/v1/{name}");
            let own = [word("time"), ("frame_hold:time", Value::Time(s(at)))];
            clip(tx, &path, "/film", [from, from + 2.0, 0.0], &own);
        }
        let keys = [(1.0, 0.0), (3.0, 100.0)];
        let keys = keys.map(|(t, v)| (s(t), Keyframe::linear(Value::Float(v))));
        let op = Op::SetAttr {
            path: p("/cut/v1/first"),
            attr: "transform:opacity".into(),
            spec: Some(AttrSpec {
                keyframes: keys.into_iter().collect(),
                ..AttrSpec::default()
            }),
        };
        tx.apply(op).unwrap();
    });
    // (The film has 24 frames a second and the sequence 25: the last is at 2.96 s.)
    for (from, shows) in [(0.0, 24), (2.0, 71), (4.0, 120), (6.0, 239)] {
        for later in [0.0, 0.52, 1.96] {
            let comp = at(&stage, "/cut", from + later);
            assert_eq!(names(&comp).len(), 1, "{from} {later}");
            assert_eq!(frame(&comp.layers[0]), shows, "{from} {later}");
            assert!(comp.layers[0].frame_blend_span.is_none());
        }
    }
    let opacity = at(&stage, "/cut", 1.0).layers[0].opacity;
    assert!((opacity - 0.5).abs() < 1e-9, "{opacity}");
}

/// A caption is a text layer over all of the picture, with the look of its track or its own.
#[test]
fn captions_are_over_the_picture() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        clip(tx, "/cut/v2/a", "/film", [0.0, 4.0, 0.0], &[]);
        let kind = [("track_kind", Value::Enum("caption".into()))];
        create(tx, "/cut/c1", PrimType::TRACK, &kind);
        for (name, from, to, says) in [("x", 1.0, 2.0, "你好"), ("y", 2.0, 3.0, "two")] {
            let attrs = [
                ("anchor", Value::Time(s(from))),
                ("tail", Value::Time(s(to - from))),
                ("caption:text", Value::String(says.into())),
            ];
            create(tx, &format!("/cut/c1/{name}"), PrimType::CLIP, &attrs);
        }
    });
    assert_eq!(names(&at(&stage, "/cut", 0.5)), ["a"]);
    let now = at(&stage, "/cut", 1.5);
    assert_eq!(names(&now), ["x", "a"]);
    let said = &now.layers[0];
    let doc = said.text.as_ref().unwrap();
    assert_eq!((said.kind, doc.text.as_str()), (LayerKind::Text, "你好"));
    assert_eq!((doc.style.font_size, doc.style.stroke_color), (48.0, None));
    // At the bottom in the middle, within the frame.
    let ([x, y], [w, h]) = (doc.box_position.unwrap(), doc.box_size.unwrap());
    assert_eq!(
        (x, w, doc.paragraph.justification.as_str()),
        (96.0, 1728.0, "center")
    );
    assert!((y + h - 1022.76).abs() < 0.01, "{y} {h}");
    assert!(said.visible && said.active);
    let shadow = &said.effects[0];
    assert_eq!(shadow.match_name, "ADBE Drop Shadow");
    assert_eq!(shadow.param(4), Some(&Value::Float(3.0)));

    // The track says it for all, a caption for itself.
    edit(&mut stage, |tx| {
        set(tx, "/cut/c1", "caption:shadow", Value::Bool(false));
        set(
            tx,
            "/cut/c1",
            "caption:area",
            Value::Enum("top_left".into()),
        );
        set(tx, "/cut/c1/y", "caption:shadow", Value::Bool(true));
    });
    let [x, y] = [1.5, 2.5].map(|t| at(&stage, "/cut", t));
    assert!(x.layers[0].effects.is_empty() && y.layers[0].effects.len() == 1);
    let doc = y.layers[0].text.as_ref().unwrap();
    assert_eq!(doc.paragraph.justification, "left");
    assert_eq!(doc.text_box.align, bae_model::BoxAlign::Top);

    // Turned off nothing is said.
    edit(&mut stage, |tx| {
        set(tx, "/cut/c1", "enabled", Value::Bool(false))
    });
    assert_eq!(names(&at(&stage, "/cut", 1.5)), ["a"]);
}

/// A subclip shows the frames of its footage, at the footage's times.
#[test]
fn a_part_of_footage_shows_its_pictures() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        let part = [
            ("kind", Value::Enum("subclip".into())),
            ("subclip:of", Value::PrimRef(p("/film"))),
            ("subclip:in", Value::Time(s(4.0))),
            ("subclip:out", Value::Time(s(6.0))),
        ];
        create(tx, "/part", PrimType::ASSET, &part);
        clip(tx, "/cut/v1/a", "/part", [0.0, 2.0, 4.0], &[]);
        clip(tx, "/cut/v2/b", "/film", [0.0, 2.0, 4.0], &[]);
    });
    let now = at(&stage, "/cut", 1.0);
    let [part, all] = &now.layers[..] else {
        panic!("{}", now.layers.len());
    };
    assert_eq!((frame(part), part.kind), (24 * 5, LayerKind::Footage));
    assert_eq!(part.source, all.source);
}

/// Track Matte Key: the track it names cuts the clip out and is not seen itself.
#[test]
fn another_track_cuts_a_clip_out() {
    use bae_anim::TrackMatte;
    let mut stage = project();
    edit(&mut stage, |tx| {
        clip(tx, "/cut/v1/a", "/film", [0.0, 4.0, 0.0], &[]);
        clip(tx, "/cut/v2/title", "/film", [1.0, 2.0, 0.0], &[]);
        create(tx, "/cut/v1/a/effects", PrimType::FOLDER, &[]);
        let key = [
            (
                "match_name",
                Value::String("ADBE Legacy Key Track Matte".into()),
            ),
            ("param:0001", Value::Int(3)),
        ];
        create(tx, "/cut/v1/a/effects/key", PrimType::EFFECT, &key);
    });
    let comp = at(&stage, "/cut", 1.52);
    assert_eq!(names(&comp), ["a"]);
    let [title, a] = &comp.layers[..] else {
        panic!("{:?}", comp.layers.len());
    };
    assert_eq!((title.path.name(), title.active), ("title", true));
    assert_eq!(
        (a.track_matte, a.track_matte_layer),
        (TrackMatte::Alpha, Some(0))
    );
    assert!(a.effects.is_empty());
    // Where nothing is on that track nothing is left; turned round everything.
    assert_eq!(names(&at(&stage, "/cut", 3.0)), Vec::<&str>::new());
    let key = "/cut/v1/a/effects/key";
    edit(&mut stage, |tx| {
        set(tx, key, "param:0003", Value::Bool(true))
    });
    assert_eq!(names(&at(&stage, "/cut", 3.0)), ["a"]);
    let turned = at(&stage, "/cut", 1.52);
    assert_eq!(turned.layers[1].track_matte, TrackMatte::AlphaInverted);
    // No track, or turned off: as if it was not there.
    edit(&mut stage, |tx| set(tx, key, "param:0001", Value::Int(1)));
    assert_eq!(names(&at(&stage, "/cut", 1.52)), ["title", "a"]);
    edit(&mut stage, |tx| {
        set(tx, key, "param:0001", Value::Int(3));
        set(tx, key, "enabled", Value::Bool(false));
    });
    assert_eq!(names(&at(&stage, "/cut", 1.52)), ["title", "a"]);
}

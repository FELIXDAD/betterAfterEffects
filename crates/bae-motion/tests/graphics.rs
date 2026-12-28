//! Text put into a sequence: a comp of its own on a track above all that is there.

use bae_anim::{Evaluator, LayerSource};
use bae_edit::Timeline;
use bae_edit::query::TrackKind;
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, Time, Value};
use bae_motion::graphics::{is_graphic, texts};
use serde_json::{Value as Json, json};

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

struct Cut {
    stage: Stage,
    commands: CommandRegistry,
    author: AuthorId,
    sequence: PrimPath,
}

impl Cut {
    /// 960 × 540 at 25 frames a second, three video tracks; on V1 a film, on V2 one from 13.12 s
    /// on: as it was when it was measured (PR-PROGRAM-MONITOR-401).
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        bae_motion::register_commands(&mut commands);
        bae_motion::effect::register_effect_commands(&mut commands, Default::default());
        let mut cut = Cut {
            stage: Stage::new(),
            commands,
            author: AuthorId::new("user:test").unwrap(),
            sequence: PrimPath::root(),
        };
        cut.run(
            "prim.create",
            json!({"path": "/film", "prim_type": "Asset"}),
        );
        let long = json!({"type": "time", "value": s(60.0)});
        cut.run(
            "attr.set",
            json!({"path": "/film", "attr": "duration", "value": long}),
        );
        let rate = json!({"num": 25, "den": 1});
        let made = cut.run(
            "sequence.create",
            json!({"name": "cut", "width": 960, "height": 540, "frame_rate": rate}),
        );
        cut.sequence = PrimPath::new(made["sequence"].as_str().unwrap()).unwrap();
        for (i, at) in [(0, 0.0), (1, 13.12)] {
            let track = made["video_tracks"][i].clone();
            let place = json!({"source": "/film", "at": s(at), "video": track});
            cut.run("clip.place", place);
        }
        cut
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.try_run(id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    fn try_run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        let done = { &self.commands }.execute(&mut self.stage, &self.author, id, params);
        done.map(|d| d.output).map_err(|e| e.to_string())
    }

    fn add(&mut self, at: f64, text: &str) -> Json {
        let params = json!({"sequence": self.sequence, "at": s(at), "text": text});
        self.run("graphic.add_text", params)
    }

    /// `V2 2-7` of a clip.
    fn place(&self, clip: &Json) -> String {
        let t = Timeline::read(&self.stage, &self.sequence).unwrap();
        let clip = PrimPath::new(clip.as_str().unwrap()).unwrap();
        let (track, clip) = t.clip(&clip).unwrap();
        let (from, to) = (clip.place.start(), clip.place.end());
        let info = &t.tracks[track].info;
        assert_eq!(info.kind, TrackKind::Video);
        format!("V{} {}-{}", info.number, from.as_seconds(), to.as_seconds())
    }
}

#[test]
fn as_it_was_measured() {
    let mut cut = Cut::new();
    let before = Timeline::read(&cut.stage, &cut.sequence).unwrap();
    let made = cut.add(2.0, "新建文本图层");
    assert_eq!(cut.place(&made["clip"]), "V2 2-7");
    // In the middle of the frame, white, 100 high, and it is seen.
    let mut eval = Evaluator::new();
    let now = eval
        .evaluate_comp(&cut.stage, &cut.sequence, s(3.0))
        .unwrap();
    assert_eq!(now.layers.len(), 2);
    let comp = PrimPath::new(made["comp"].as_str().unwrap()).unwrap();
    assert!(is_graphic(&cut.stage, &comp) && cut.sequence.is_prefix_of(&comp));
    let inside = eval.evaluate_comp(&cut.stage, &comp, s(1.0)).unwrap();
    let doc = inside.layers[0].text.as_ref().unwrap();
    assert_eq!(
        (doc.text.as_str(), doc.style.font_size),
        ("新建文本图层", 100.0)
    );
    let at = inside.layers[0].transform.position;
    assert_eq!([at.x, at.y], [480.0, 270.0]);
    let layer = PrimPath::new(made["layer"].as_str().unwrap()).unwrap();
    assert_eq!(
        texts(&cut.stage, &comp),
        [(layer, "新建文本图层".to_owned())]
    );
    // One step to undo; no clip was cut for it, and no comp is left.
    assert!(cut.stage.undo(&cut.author).is_some());
    let after = Timeline::read(&cut.stage, &cut.sequence).unwrap();
    assert_eq!(after, before);
    assert!(cut.stage.prims_of(&PrimType::COMP).is_empty());
}

#[test]
fn where_there_is_room() {
    let mut cut = Cut::new();
    // Not into the next clip.
    let made = cut.add(10.0, "a");
    assert_eq!(cut.place(&made["clip"]), "V2 10-13.12");
    // Above the other one, and where all tracks have something on a new one.
    let made = cut.add(11.0, "b");
    assert_eq!(cut.place(&made["clip"]), "V3 11-16");
    let made = cut.add(12.0, "c");
    assert_eq!(cut.place(&made["clip"]), "V4 12-17");
    // Behind everything on the lowest one.
    let made = cut.add(100.0, "");
    assert_eq!(cut.place(&made["clip"]), "V1 100-105");
}

#[test]
fn more_of_them_in_one() {
    let mut cut = Cut::new();
    let made = cut.add(2.0, "one");
    let more = json!({
        "sequence": cut.sequence, "at": s(2.0), "text": "two", "clip": made["clip"],
        "vertical": true, "position": [100.0, 50.0], "size": 40.0,
    });
    let other = cut.run("graphic.add_text", more);
    assert_eq!(
        (&other["comp"], &other["clip"]),
        (&made["comp"], &made["clip"])
    );
    let comp = PrimPath::new(made["comp"].as_str().unwrap()).unwrap();
    // The new one is on top.
    let said: Vec<String> = { texts(&cut.stage, &comp).into_iter() }
        .map(|t| t.1)
        .collect();
    assert_eq!(said, ["two", "one"]);
    let film = {
        let t = Timeline::read(&cut.stage, &cut.sequence).unwrap();
        t.tracks[0].clips()[0].path.clone()
    };
    let wrong = json!({"sequence": cut.sequence, "at": s(2.0), "text": "x", "clip": film});
    assert!(cut.try_run("graphic.add_text", wrong).is_err());
    let value = cut.stage.prim(&comp).unwrap().value("width").cloned();
    assert_eq!(value, Some(Value::Int(960)));
}

/// A copy has text of its own; the halves of one that was cut show the same.
#[test]
fn a_copy_has_its_own() {
    let mut cut = Cut::new();
    let made = cut.add(2.0, "one");
    let clip = PrimPath::new(made["clip"].as_str().unwrap()).unwrap();
    let copied = {
        let t = Timeline::read(&cut.stage, &cut.sequence).unwrap();
        bae_edit::copied(&cut.stage, &t, std::slice::from_ref(&clip))
    };
    let paste = json!({"sequence": cut.sequence, "at": s(30.0), "clips": copied});
    let pasted = cut.run("clip.paste", paste)["clips"][0].clone();
    let moved = json!({"clips": [clip], "by": s(18.0), "copy": true});
    let moved = cut.run("clip.move", moved)["clips"][0].clone();
    let comps = |cut: &Cut| cut.stage.prims_of(&PrimType::COMP).to_vec();
    assert_eq!(comps(&cut).len(), 3);
    let shown = |cut: &Cut, clip: &Json| {
        let clip = PrimPath::new(clip.as_str().unwrap()).unwrap();
        let view = cut.stage.prim(&clip).unwrap();
        let comp = view.value("source").unwrap().as_prim_ref().unwrap();
        texts(&cut.stage, comp).remove(0)
    };
    let (layer, says) = shown(&cut, &pasted);
    assert_eq!(says, "one");
    cut.run("text.set_text", json!({"layer": layer, "text": "two"}));
    assert_eq!(shown(&cut, &pasted).1, "two");
    assert_eq!(shown(&cut, &moved).1, "one");
    assert_eq!(shown(&cut, &made["clip"]).1, "one");
    let razor = json!({"sequence": cut.sequence, "at": s(4.0)});
    cut.run("clip.razor", razor);
    assert_eq!(comps(&cut).len(), 3);
}

/// A shape where it was drawn, and one in the middle; in a graphic that is there it is a layer.
#[test]
fn shapes_where_they_were_drawn() {
    let mut cut = Cut::new();
    let place = [100.0, 50.0, 200.0, 80.0];
    let new = json!({"sequence": cut.sequence, "at": s(2.0), "place": place, "color": [1.0, 0.0, 0.0, 1.0]});
    let made = cut.run("graphic.add_shape", new);
    let more = json!({
        "sequence": cut.sequence, "at": s(2.0), "kind": "ellipse", "clip": made["clip"],
    });
    let other = cut.run("graphic.add_shape", more);
    assert_eq!(other["comp"], made["comp"]);
    let comp = PrimPath::new(made["comp"].as_str().unwrap()).unwrap();
    assert!(is_graphic(&cut.stage, &comp));
    let all = Evaluator::new()
        .evaluate_comp(&cut.stage, &comp, s(1.0))
        .unwrap();
    // The new one is on top. Its middle is where the layer is, and the shape around that.
    let places: Vec<_> = { all.layers.iter() }
        .map(|l| {
            let p = l.transform.position;
            (l.kind, [p.x, p.y])
        })
        .collect();
    let shape = bae_model::LayerKind::Shape;
    assert_eq!(places, [(shape, [480.0, 270.0]), (shape, [200.0, 90.0])]);
    for (of, size) in [
        (PrimType::RECT, [200.0, 80.0]),
        (PrimType::ELLIPSE, [180.0, 180.0]),
    ] {
        let path = &cut.stage.prims_of(&of)[0];
        let own = cut.stage.prim(path).unwrap().value("size").cloned();
        assert_eq!(own, Some(Value::Vec2(size)));
    }
}

/// Captions become graphics that look the same as long, and are gone.
#[test]
fn captions_as_graphics() {
    let mut cut = Cut::new();
    let captions = [(1.0, "one"), (14.0, "two\nlines")].map(|(at, text)| {
        let new = json!({
            "sequence": cut.sequence, "at": s(at), "duration": s(2.0), "text": text,
        });
        cut.run("caption.add", new)["clips"][0].clone()
    });
    let seen = |cut: &Cut, at: f64| {
        let now = Evaluator::new().evaluate_comp(&cut.stage, &cut.sequence, s(at));
        let layer = now.unwrap().layers.remove(0);
        let inner = match layer.source {
            LayerSource::Comp {
                nested: Some(mut inner),
                ..
            } => inner.layers.remove(0),
            _ => layer,
        };
        let there = (inner.transform.position, inner.transform.anchor_point);
        assert_eq!(there, Default::default());
        inner.text.unwrap()
    };
    let before = [1.5, 15.0].map(|at| seen(&cut, at));
    assert_eq!(before[1].text, "two\nlines");

    let params = json!({"sequence": cut.sequence, "captions": captions});
    let made = cut.run("graphic.from_captions", params);
    // One track for all, above everything that is there at any of their times.
    let there = [0, 1].map(|i| cut.place(&made["clips"][i]));
    assert_eq!(there, ["V3 1-3", "V3 14-16"]);
    assert_eq!([1.5, 15.0].map(|at| seen(&cut, at)), before);
    let count = |cut: &Cut| {
        let t = Timeline::read(&cut.stage, &cut.sequence).unwrap();
        t.clips().filter(|(_, c)| c.caption.is_some()).count()
    };
    assert_eq!(count(&cut), 0);
    assert!(cut.stage.undo(&cut.author).is_some());
    assert_eq!(count(&cut), 2);
    assert!(cut.stage.prims_of(&PrimType::COMP).is_empty());
}

/// A comp of the project as a clip: over what is there, as long as it is, and not into the next
/// one.
#[test]
fn a_comp_over_everything() {
    let mut cut = Cut::new();
    let size = json!({"width": 960, "height": 540, "fps": 25, "duration": s(4.0)});
    let comp = cut.run("comp.create", size)["path"].clone();
    let mut put = |cut: &mut Cut, at: f64| {
        let params = json!({"sequence": cut.sequence, "source": comp, "at": s(at)});
        let made = cut.run("graphic.place", params);
        cut.place(&made["clip"])
    };
    assert_eq!(put(&mut cut, 2.0), "V2 2-6");
    assert_eq!(put(&mut cut, 11.0), "V2 11-13.12");
    assert_eq!(put(&mut cut, 3.0), "V3 3-7");
}

//! Clean-ups and copies in a project that has sequences: what their clips show is used.

use bae_edit::Timeline;
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, Time};
use serde_json::{Value as Json, json};

struct Cut {
    stage: Stage,
    commands: CommandRegistry,
    author: AuthorId,
}

fn p(path: &Json) -> PrimPath {
    PrimPath::new(path.as_str().unwrap()).unwrap()
}

impl Cut {
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        bae_motion::register_commands(&mut commands);
        Cut {
            stage: Stage::new(),
            commands,
            author: AuthorId::new("user:test").unwrap(),
        }
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let done = { &self.commands }.execute(&mut self.stage, &self.author, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn solid(&mut self, name: &str) -> PrimPath {
        let params = json!({"kind": "solid", "name": name, "width": 100, "height": 100});
        p(&self.run("item.new", params)["item"])
    }

    /// A sequence with `items` one behind the other.
    fn sequence(&mut self, name: &str, items: &[&PrimPath]) -> PrimPath {
        let items: Vec<_> = items.iter().map(|i| json!({ "source": i })).collect();
        let params = json!({"name": name, "items": items});
        p(&self.run("sequence.from_items", params)["sequence"])
    }

    fn part_of(&mut self, part: &PrimPath, whole: &PrimPath) {
        for (attr, value) in [
            ("kind", json!({"type": "enum", "value": "subclip"})),
            ("subclip:of", json!({"type": "prim_ref", "value": whole})),
        ] {
            let params = json!({"path": part, "attr": attr, "value": value});
            self.run("attr.set", params);
        }
    }

    fn shown(&self, sequence: &PrimPath) -> Vec<PrimPath> {
        let t = Timeline::read(&self.stage, sequence).unwrap();
        let clips = t.clips().filter_map(|(_, c)| c.source.clone());
        clips.collect()
    }
}

#[test]
fn what_clips_show_is_used() {
    let mut cut = Cut::new();
    let (used, unused) = (cut.solid("used"), cut.solid("unused"));
    let sequence = cut.sequence("cut", &[&used]);
    assert_eq!(cut.run("item.remove_unused", json!({}))["removed"], 1);
    assert!(cut.stage.has_prim(&used) && !cut.stage.has_prim(&unused));
    assert_eq!(cut.shown(&sequence), [used.clone()]);

    // What a part of it is of stays, though only the part is in the sequence.
    let whole = cut.solid("whole");
    let part = cut.solid("part");
    cut.part_of(&part, &whole);
    let of_part = cut.sequence("part", &[&part]);
    assert_eq!(cut.run("item.remove_unused", json!({}))["removed"], 0);

    // Reduced to a comp the sequences keep what is theirs.
    let comp = p(&cut.run("comp.create", json!({}))["path"]);
    let other = p(&cut.run("comp.create", json!({}))["path"]);
    assert_eq!(
        cut.run("item.reduce", json!({"items": [comp]}))["removed"],
        1
    );
    assert!(!cut.stage.has_prim(&other));
    assert!([&used, &whole, &part].iter().all(|i| cut.stage.has_prim(i)));
    assert_eq!(cut.shown(&of_part), [part]);
}

#[test]
fn of_two_that_are_the_same_the_clips_show_one() {
    let mut cut = Cut::new();
    let (first, second) = (cut.solid("same"), cut.solid("same"));
    let sequence = cut.sequence("cut", &[&first, &second]);
    assert_eq!(cut.run("item.consolidate", json!({}))["removed"], 1);
    let shown = cut.shown(&sequence);
    assert_eq!(shown.len(), 2);
    assert!(shown[0] == shown[1] && cut.stage.has_prim(&shown[0]));

    // What is a part of one that goes is a part of the one that stays.
    let (again, part) = (cut.solid("same"), cut.solid("part"));
    cut.part_of(&part, &again);
    assert_eq!(cut.run("item.consolidate", json!({}))["removed"], 1);
    let whole = cut.stage.prim(&part).unwrap().value("subclip:of").cloned();
    assert_eq!(whole.unwrap().as_prim_ref(), Some(&shown[0]));
}

/// A copy of a sequence has text of its own, and shows the same footage.
#[test]
fn a_sequence_is_duplicated() {
    let mut cut = Cut::new();
    let film = cut.solid("film");
    let sequence = cut.sequence("cut", &[&film]);
    let at = Time::from_seconds(1.0);
    let text = json!({"sequence": sequence, "at": at, "text": "one"});
    let first = p(&cut.run("graphic.add_text", text)["layer"]);
    let copies = cut.run("item.duplicate", json!({"items": [sequence]}));
    let copy = p(&copies["items"][0]);
    assert_eq!(cut.stage.prims_of(&PrimType::SEQUENCE).len(), 2);
    let shown = cut.shown(&copy);
    assert!(shown.contains(&film));
    let graphic = shown.iter().find(|s| **s != film).unwrap();
    assert!(copy.is_prefix_of(graphic), "{graphic}");
    let texts = bae_motion::graphics::texts(&cut.stage, graphic);
    assert_ne!(texts[0].0, first);
    cut.run("text.set_text", json!({"layer": first, "text": "two"}));
    assert_eq!(bae_motion::graphics::texts(&cut.stage, graphic)[0].1, "one");
    let name = cut.stage.prim(&copy).unwrap().value("name").cloned();
    assert_eq!(name.unwrap().as_str(), Some("cut 2"));
}

/// Without its file an item is what it was, and it is known where that was.
#[test]
fn offline_and_what_it_was_called() {
    let mut cut = Cut::new();
    let film = p(&json!("/film"));
    cut.run("prim.create", json!({"path": film, "prim_type": "Asset"}));
    let file = json!({"type": "string", "value": "/footage/take 1.mov"});
    let set = json!({"path": film, "attr": "file:original", "value": file});
    cut.run("attr.set", set);
    let name = |cut: &Cut| bae_motion::offline::file_name(&cut.stage, &film);
    assert_eq!(name(&cut).as_deref(), Some("take 1.mov"));
    let solid = cut.solid("red");
    let gone = cut.run("item.make_offline", json!({"items": [film, solid]}));
    assert_eq!(gone["removed"], 1);
    let view = cut.stage.prim(&film).unwrap();
    assert!(bae_model::AssetFile::from_prim(&view).is_none());
    assert_eq!(name(&cut).as_deref(), Some("take 1.mov"));
}

/// A clip of ten seconds with shots at three and six: cut there, marked, and in a bin.
#[test]
fn a_clip_at_its_shots() {
    let mut cut = Cut::new();
    let film = p(&json!("/film"));
    cut.run("prim.create", json!({"path": film, "prim_type": "Asset"}));
    let s = Time::from_seconds;
    let long = json!({"type": "time", "value": s(20.0)});
    cut.run(
        "attr.set",
        json!({"path": film, "attr": "duration", "value": long}),
    );
    let items = json!([{"source": film, "source_in": s(1.0), "source_out": s(11.0)}]);
    let made = cut.run(
        "sequence.from_items",
        json!({"name": "cut", "items": items}),
    );
    let sequence = p(&made["sequence"]);
    let t = Timeline::read(&cut.stage, &sequence).unwrap();
    let clip = t.clips().next().unwrap().1.path.clone();
    let params = json!({
        "clip": clip, "times": [s(6.0), s(0.5), s(3.0), s(3.0), s(15.0)],
        "cut": true, "markers": true, "bin": "Shots",
    });
    assert_eq!(cut.run("clip.apply_scene_edits", params)["shots"], 3);
    let t = Timeline::read(&cut.stage, &sequence).unwrap();
    let ends: Vec<f64> = t.clips().map(|(_, c)| c.place.end().as_seconds()).collect();
    assert_eq!(ends, [2.0, 5.0, 10.0]);
    let marked = bae_edit::query::markers(&cut.stage, &film);
    let marked: Vec<f64> = marked.iter().map(|m| m.time.as_seconds()).collect();
    assert_eq!(marked, [3.0, 6.0]);
    let parts = cut.stage.prims_of(&PrimType::ASSET);
    let parts = parts.iter();
    let parts = parts.filter_map(|p| bae_edit::query::source(&cut.stage, p)?.part);
    let mut parts: Vec<_> = parts.collect();
    parts.sort_unstable();
    let wanted = [(1.0, 3.0), (3.0, 6.0), (6.0, 11.0)].map(|(a, b)| (s(a), s(b)));
    assert_eq!(parts, wanted);
}

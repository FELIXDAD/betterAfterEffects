//! A sequence of the edit workspace for other applications: what is written is what is there when
//! it is read again.

use bae_interop_edit::timeline::{Clip, SourceKind, Timeline, TransitionKind};
use bae_interop_edit::{
    EDL_CAN, Exported, OTIO_CAN, PRPROJ_CAN, XML_CAN, edl, from_sequence, otio, prproj, read_bytes,
    xmeml,
};
use bae_model::{AuthorId, CommandRegistry, FrameRate, PrimPath, Stage, Time, Value};
use serde_json::{Value as Json, json};

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

struct Cut {
    stage: Stage,
    commands: CommandRegistry,
    author: AuthorId,
    sequence: PrimPath,
}

impl Cut {
    /// A film of ten seconds with sound, a picture, a red and a comp of six seconds; V1, V2, A1.
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        let mut cut = Cut {
            stage: Stage::new(),
            commands,
            author: AuthorId::new("user:test").unwrap(),
            sequence: p("/sequences/Edit"),
        };
        let size = [("width", Value::Int(1920)), ("height", Value::Int(1080))];
        let rate = ("frame_rate", Value::FrameRate(FrameRate::FPS_25));
        let file = |name: &str| ("file:original", Value::String(format!("/footage/{name}")));
        let film = [
            ("name", Value::String("a b.mov".into())),
            file("a b.mov"),
            rate.clone(),
            ("duration", Value::Time(s(10.0))),
            ("has_audio", Value::Bool(true)),
        ];
        let still = [("name", Value::String("s.png".into())), file("s.png")];
        let red = [
            ("name", Value::String("red".into())),
            ("kind", Value::Enum("solid".into())),
            ("solid_color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let comp = [rate, ("duration", Value::Time(s(6.0)))];
        for (path, of, own) in [
            ("/film", "Asset", &film[..]),
            ("/still", "Asset", &still[..]),
            ("/red", "Asset", &red[..]),
            ("/comp", "Comp", &comp[..]),
        ] {
            cut.create(path, of, own);
            cut.set(path, &size);
        }
        cut.create("/comp/layers", "Folder", &[]);
        let moves = [
            ("kind", Value::Enum("text".into())),
            ("out_point", Value::Time(s(4.0))),
        ];
        cut.create("/comp/layers/text", "Layer", &moves);
        let rate = json!({"num": 25, "den": 1});
        let params =
            json!({"name": "Edit", "frame_rate": rate, "video_tracks": 2, "audio_tracks": 1});
        cut.run("sequence.create", params);
        cut
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let done = self
            .commands
            .execute(&mut self.stage, &self.author, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn create(&mut self, path: &str, of: &str, attrs: &[(&str, Value)]) {
        self.run("prim.create", json!({"path": path, "prim_type": of}));
        self.set(path, attrs);
    }

    fn set(&mut self, path: &str, attrs: &[(&str, Value)]) {
        for (attr, value) in attrs {
            self.run(
                "attr.set",
                json!({"path": path, "attr": attr, "value": value}),
            );
        }
    }

    /// The clips' paths, the picture's first.
    fn put(&mut self, source: &str, at: f64, from: f64, long: f64, over: bool) -> Vec<String> {
        let track = |name: &str| format!("{}/{name}", self.sequence);
        let params = json!({
            "source": source, "at": s(at), "source_in": s(from), "source_out": s(from + long),
            "video": track(if over { "video_2" } else { "video" }), "audio": track("audio"),
        });
        let made = self.run("clip.place", params);
        let clips = made["clips"].as_array().unwrap().iter();
        clips.map(|c| c.as_str().unwrap().to_owned()).collect()
    }

    fn dissolve(&mut self, clip: &str, edge: &str) {
        let ends = json!([{"clip": clip, "edge": edge}]);
        let params = json!({"ends": ends, "match_name": "AE_Impact_Dissolve", "duration": s(1.0)});
        self.run("transition.add", params);
    }

    fn export(&self, can: bae_interop_edit::Abilities) -> Exported {
        from_sequence(&self.stage, &self.sequence, can).unwrap()
    }
}

fn seconds(t: Time) -> f64 {
    (t.as_seconds() * 1e4).round() / 1e4
}

/// `name start-end@shows`, with its speed where that is another one.
fn places(t: &Timeline) -> Vec<String> {
    let s = t.sequences.last().unwrap();
    let place = |c: &Clip| {
        let name = &t.sources[c.source.unwrap()].name;
        let [a, b, from] = [c.start, c.end, c.source_in].map(seconds);
        let speed = if c.reverse { -c.speed } else { c.speed };
        let speed = if speed == 1.0 {
            String::new()
        } else {
            format!("×{speed}")
        };
        format!("{name} {a}-{b}@{from}{speed}")
    };
    let tracks = s.video.iter().chain(&s.audio);
    tracks
        .map(|k| k.clips.iter().map(place).collect::<Vec<_>>().join(", "))
        .collect()
}

fn fades(t: &Timeline) -> Vec<(TransitionKind, f64, f64, bool, bool)> {
    let s = t.sequences.last().unwrap();
    let all = s.video.iter().chain(&s.audio).flat_map(|k| &k.transitions);
    let one = |x: &bae_interop_edit::timeline::Transition| {
        (
            x.kind,
            seconds(x.start),
            seconds(x.end),
            x.outgoing,
            x.incoming,
        )
    };
    all.map(one).collect()
}

/// Two pieces of the film with a dissolve between them, fading in and out, the second twice as
/// fast; over them a picture that moves and a red.
fn film() -> Cut {
    let mut cut = Cut::new();
    let first = cut.put("/film", 0.0, 2.0, 3.0, false);
    let second = cut.put("/film", 3.0, 6.0, 2.0, false);
    cut.dissolve(&second[0], "in");
    cut.dissolve(&first[0], "in");
    cut.dissolve(&second[0], "out");
    let over = cut.put("/still", 1.0, 0.0, 2.0, true);
    let keys = [(0.0, 100.0), (1.0, 40.0)];
    for (at, value) in keys {
        let params = json!({
            "path": over[0], "attr": "transform:opacity", "time": s(at),
            "value": {"type": "float", "value": value},
        });
        cut.run("key.set", params);
    }
    cut.set(&over[0], &[("crop:left", Value::Float(12.5))]);
    cut.put("/red", 4.0, 0.0, 1.0, true);
    cut
}

#[test]
fn final_cut_pro_xml_says_it_all() {
    let cut = film();
    let made = cut.export(XML_CAN);
    let t = &made.timeline;
    assert_eq!(
        places(t),
        [
            "a b.mov 0-3@2, a b.mov 3-5@6",
            "s.png 1-3@0, red 4-5@0",
            "a b.mov 0-3@2, a b.mov 3-5@6",
        ]
    );
    assert!(
        made.renders.is_empty() && t.sequences[0].notes.is_empty(),
        "{:?}",
        t.sequences
    );
    let back = read_bytes(xmeml::write(t).as_bytes()).unwrap();
    assert_eq!(places(&back), places(t));
    let dissolve = TransitionKind::CrossDissolve;
    let wanted = [
        (dissolve, 0.0, 1.0, false, true),
        (dissolve, 2.5, 3.5, true, true),
        (dissolve, 4.0, 5.0, true, false),
    ];
    // (Of 25 frames one half is longer.)
    let near = |a: f64, b: f64| (a - b).abs() < 0.03;
    for all in [fades(t), fades(&back)] {
        assert_eq!(all.len(), 3);
        for (a, b) in all.iter().zip(&wanted) {
            assert!(
                a.0 == b.0 && near(a.1, b.1) && near(a.2, b.2),
                "{a:?} {b:?}"
            );
            assert_eq!((a.3, a.4), (b.3, b.4));
        }
    }
    assert_eq!(fades(&back), fades(t));
    let over = &back.sequences[0].video[1].clips;
    assert_eq!(over[0].motion.crop[0].number(), Some(12.5));
    let keys = &over[0].opacity.keys;
    let keys: Vec<_> = keys
        .iter()
        .map(|k| (seconds(k.time), k.value.number()))
        .collect();
    assert_eq!(keys, [(0.0, Some(100.0)), (1.0, Some(40.0))]);
    let red = &back.sources[over[1].source.unwrap()];
    assert_eq!(red.kind, SourceKind::Color([1.0, 0.0, 0.0]));
    // Picture and sound are linked.
    let s = &back.sequences[0];
    let link = s.video[0].clips[0].link;
    assert!(link.is_some() && link == s.audio[0].clips[0].link);
}

#[test]
fn opentimelineio_says_where_and_how_long() {
    let cut = film();
    let made = cut.export(OTIO_CAN);
    let t = &made.timeline;
    let back = read_bytes(otio::write(t).as_bytes()).unwrap();
    assert_eq!(places(&back), places(t));
    assert_eq!(fades(&back).len(), 3);
    assert_eq!(fades(&back), fades(t));
    // What it has no words for is said.
    let said = &t.sequences[0].notes;
    assert!(said.iter().any(|n| n.what == "s.png"), "{said:?}");
}

#[test]
fn other_speeds_and_held_frames() {
    let mut cut = Cut::new();
    let fast = cut.put("/film", 0.0, 1.0, 4.0, false);
    cut.run("clip.set_speed", json!({"clips": fast, "speed": 200.0}));
    let back = cut.put("/film", 3.0, 5.0, 2.0, false);
    cut.run("clip.set_speed", json!({"clips": back, "reverse": true}));
    let held = cut.put("/film", 6.0, 3.0, 2.0, true);
    cut.run("clip.hold_frame", json!({"clips": [held[0]], "at": s(7.0)}));
    let made = cut.export(XML_CAN);
    let t = &made.timeline;
    let wanted = "a b.mov 6-7@3, a b.mov 7-8@4";
    assert_eq!(
        places(t)[..2],
        ["a b.mov 0-2@1×2, a b.mov 3-5@5×-1", wanted]
    );
    for back in [
        read_bytes(xmeml::write(t).as_bytes()).unwrap(),
        read_bytes(otio::write(&cut.export(OTIO_CAN).timeline).as_bytes()).unwrap(),
    ] {
        assert_eq!(places(&back)[0], places(t)[0]);
        let held = &back.sequences[0].video[1].clips[1];
        let shows: Vec<f64> = held.remap.iter().map(|k| seconds(k.source)).collect();
        assert_eq!(shows, [4.0, 4.0]);
    }
}

#[test]
fn an_edit_decision_list() {
    let text = edl::write(&film().export(EDL_CAN).timeline, &edl::Options::default());
    let lines: Vec<&str> = text.lines().collect();
    let wanted = "\
TITLE: Edit
FCM: NON-DROP FRAME

001  BL       V     C        00:00:00:00 00:00:00:00 00:00:00:00 00:00:00:00
001  AX       V     D    025 00:00:02:00 00:00:04:13 00:00:00:00 00:00:02:13
* FROM CLIP NAME: BL
* TO CLIP NAME: a b.mov
002  AX       V     C        00:00:04:13 00:00:04:13 00:00:02:13 00:00:02:13
002  AX       V     D    025 00:00:05:13 00:00:07:00 00:00:02:13 00:00:04:00
* FROM CLIP NAME: a b.mov
* TO CLIP NAME: a b.mov
003  AX       V     C        00:00:07:00 00:00:07:00 00:00:04:00 00:00:04:00
003  BL       V     D    025 00:00:00:00 00:00:01:00 00:00:04:00 00:00:05:00
* FROM CLIP NAME: a b.mov
004  AX       AA    C        00:00:02:00 00:00:05:00 00:00:00:00 00:00:03:00
* FROM CLIP NAME: a b.mov
005  AX       AA    C        00:00:06:00 00:00:08:00 00:00:03:00 00:00:05:00
* FROM CLIP NAME: a b.mov";
    assert_eq!(lines, wanted.lines().collect::<Vec<_>>(), "\n{text}");
}

/// A comp is one picture, and only the part of it that is seen is made.
#[test]
fn a_comp_is_rendered_where_it_is_seen() {
    let mut cut = Cut::new();
    cut.put("/comp", 0.0, 1.0, 2.0, true);
    let made = cut.export(PRPROJ_CAN);
    let [r] = &made.renders[..] else {
        panic!("{:?}", made.renders)
    };
    assert_eq!((&r.comp, r.still), (&p("/comp"), false));
    assert_eq!((r.from, r.to), (s(1.0), s(3.0)));
    assert_eq!(r.layers, [p("/comp/layers/text")]);
    let t = &made.timeline;
    assert_eq!(places(t)[1], "comp 0-2@0");
    let source = &t.sources[r.source];
    assert_eq!((source.duration, source.alpha), (Some(s(2.0)), Some(true)));
    let back = read_bytes(&prproj::write(t)).unwrap();
    assert_eq!(back.sequences.len(), 1);
}

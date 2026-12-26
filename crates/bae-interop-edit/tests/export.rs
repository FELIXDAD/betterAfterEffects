//! Comps as timelines: what keeps its file and what is rendered, and that
//! the files say the same when they are read again.

mod common;

use bae_interop_edit::timeline::{Clip, Param, SourceKind, Timeline, Value};
use bae_interop_edit::{Choice, Exported, OTIO_CAN, XML_CAN, from_comp, otio, read_bytes, xmeml};
use bae_model::{
    AttrSpec, AuthorId, Interpolation, Keyframe, Op, PrimPath, PrimSpec, PrimType, Stage, Time,
};
use common::{Item, import_as, linear, number, project};

const FLOAT: &str = "VideoComponentParam";
const POINT: &str = "PointComponentParam";
const CHOICE: &str = "VideoComponentParam 6e02e8bb-2569-46b2-8ab1-4ab11c43e9c8";

fn edit() -> Stage {
    let point =
        "<StartKeyframe>-91445760000000000,0.25:0.5,0,0,0,0,0,0,5,4,0,0,0,0</StartKeyframe>";
    let scale = linear(&[(1.0, 50.0), (2.0, 100.0)]);
    let xml = project(|p| {
        let a = p.media("a b.mp4", 10.0);
        let small = p.media_of("s.mov", "C:\\footage\\s.mov", (640, 360), Some(10.0), "");
        let still = p.media_of("s.png", "/footage/s.png", (640, 480), None, "");
        p.video(&[
            Item::clip(a, 0.0, 2.0, 1.0),
            Item::clip(a, 2.0, 3.0, 2.0).speed(2.0),
            Item::clip(a, 3.0, 5.0, 1.0).reversed(),
            Item::clip(a, 6.0, 7.0, 1.0).muted(),
        ]);
        p.video(&[
            Item::clip(small, 1.0, 4.0, 1.0)
                .intrinsic(
                    "AE.ADBE Motion",
                    &[
                        (1, POINT, point),
                        (2, FLOAT, &scale),
                        (
                            4,
                            FLOAT,
                            "<StartKeyframe>-91445760000000000,true,0,0,0,0,0,0</StartKeyframe>",
                        ),
                        (5, FLOAT, &number(30.0)),
                    ],
                )
                .intrinsic(
                    "AE.ADBE Opacity",
                    &[(1, FLOAT, &number(50.0)), (2, CHOICE, &number(22.0))],
                ),
            Item::clip(still, 4.0, 6.0, 3600.0).intrinsic(
                "AE.ADBE Opacity",
                &[(1, FLOAT, &linear(&[(3600.0, 0.0), (3601.0, 100.0)]))],
            ),
        ]);
        p.audio(&[Item::clip(a, 0.0, 2.0, 1.0).intrinsic(
            "Internal Volume Stereo",
            &[
                (1, "AudioComponentParam", &number(1.0)),
                (2, "AudioComponentParam", &number(0.0891250938)),
            ],
        )]);
    });
    import_as(xml.as_bytes(), "/nowhere/edit.prproj", Choice::default()).stage
}

fn export(stage: &Stage, can: bae_interop_edit::Abilities) -> Exported {
    from_comp(stage, &PrimPath::new("/Edit").unwrap(), can).unwrap()
}

fn seconds(t: Time) -> f64 {
    (t.as_seconds() * 1e4).round() / 1e4
}

/// Start, end, source time and speed of every clip of a track.
fn places(t: &Timeline, clips: &[Clip]) -> Vec<(String, [f64; 4])> {
    let place = |c: &Clip| {
        let speed = if c.reverse { -c.speed } else { c.speed };
        let [a, b, from] = [c.start, c.end, c.source_in].map(seconds);
        (
            t.sources[c.source.unwrap()].name.clone(),
            [a, b, from, speed],
        )
    };
    clips.iter().map(place).collect()
}

fn all(t: &Timeline) -> Vec<Vec<(String, [f64; 4])>> {
    let s = t.sequences.iter().find(|s| s.name == "Edit").unwrap();
    s.video
        .iter()
        .chain(&s.audio)
        .map(|k| places(t, &k.clips))
        .collect()
}

fn keys(p: &Param) -> Vec<(f64, f64)> {
    let round = |v: f64| (v * 1e3).round() / 1e3;
    let key =
        |k: &bae_interop_edit::timeline::Key| (seconds(k.time), round(k.value.number().unwrap()));
    p.keys.iter().map(key).collect()
}

#[test]
fn footage_that_is_only_placed_keeps_its_file() {
    let made = export(&edit(), XML_CAN);
    assert!(made.renders.is_empty(), "{:?}", made.renders);
    let at = |n: &str, v: [f64; 4]| (n.to_owned(), v);
    assert_eq!(
        all(&made.timeline),
        [
            vec![
                at("a b.mp4", [0.0, 2.0, 1.0, 1.0]),
                at("a b.mp4", [2.0, 3.0, 2.0, 2.0]),
                at("a b.mp4", [3.0, 5.0, 1.0, -1.0]),
                at("a b.mp4", [6.0, 7.0, 1.0, 1.0]),
            ],
            vec![
                at("s.mov", [1.0, 4.0, 1.0, 1.0]),
                at("s.png", [4.0, 6.0, 0.0, 1.0]),
            ],
            vec![at("a b.mp4", [0.0, 2.0, 1.0, 1.0])],
        ]
    );
}

#[test]
fn the_xml_says_the_same_when_it_is_read_again() {
    let made = export(&edit(), XML_CAN);
    let text = xmeml::write(&made.timeline);
    let back = read_bytes(text.as_bytes()).unwrap();
    assert_eq!(all(&back), all(&made.timeline));
    let s = &back.sequences[0];
    assert_eq!(
        (s.size, s.frame_rate),
        ((1920, 1080), bae_model::FrameRate::FPS_30)
    );
    let first = &s.video[0].clips;
    assert!(first[2].reverse && !first[3].enabled);
    let sources = &back.sources;
    let paths: Vec<_> = sources.iter().filter_map(|s| s.path.as_deref()).collect();
    assert_eq!(
        paths,
        ["/footage/a b.mp4", "C:/footage/s.mov", "/footage/s.png"]
    );
    let moved = &s.video[1].clips[0];
    let Some(Value::Point([x, y])) = moved.motion.position.value else {
        panic!();
    };
    assert!((x - 0.25).abs() < 1e-9 && (y - 0.5).abs() < 1e-9);
    assert_eq!(keys(&moved.motion.scale), [(1.0, 50.0), (2.0, 100.0)]);
    assert_eq!(moved.motion.rotation.number(), Some(30.0));
    assert_eq!(
        (moved.opacity.number(), moved.blend_mode),
        (Some(50.0), "screen")
    );
    assert_eq!(
        keys(&s.video[1].clips[1].opacity),
        [(0.0, 0.0), (1.0, 100.0)]
    );
    // One stereo track, half as loud, linked to its picture.
    let sound = &s.audio[0].clips[0];
    assert!((sound.level.number().unwrap() + 6.0).abs() < 1e-3);
    assert!(sound.link.is_some() && sound.link == first[0].link);
}

#[test]
fn open_timeline_io_says_the_same_when_it_is_read_again() {
    let made = export(&edit(), OTIO_CAN);
    let back = read_bytes(otio::write(&made.timeline).as_bytes()).unwrap();
    assert_eq!(all(&back), all(&made.timeline));
    let s = &back.sequences[0];
    assert_eq!(
        (s.size, s.frame_rate),
        ((1920, 1080), bae_model::FrameRate::FPS_30)
    );
    // It has no place for Motion or Screen, and Screen takes along what is
    // below it: that is all rendered.
    let rendered: Vec<_> = made
        .renders
        .iter()
        .map(|r| (seconds(r.from), seconds(r.to)))
        .collect();
    assert_eq!(rendered, [(0.0, 6.0)]);
}

fn change(stage: &mut Stage, make: impl FnOnce(&mut bae_model::Transaction<'_>)) {
    let make = |tx: &mut bae_model::Transaction<'_>| {
        make(tx);
        Ok::<(), bae_model::ModelError>(())
    };
    stage.transact(&AuthorId::system(), "test", make).unwrap();
}

fn add(
    tx: &mut bae_model::Transaction<'_>,
    path: &str,
    ty: PrimType,
    attrs: &[(&str, bae_model::Value)],
) {
    let path = PrimPath::new(path).unwrap();
    let mut spec = PrimSpec::def(ty);
    for (a, v) in attrs {
        spec.attrs
            .insert((*a).to_owned().into(), AttrSpec::with_value(v.clone()));
    }
    let tree = bae_model::PrimTree {
        name: path.name().to_owned(),
        spec,
        children: Vec::new(),
    };
    tx.apply(Op::RestorePrim {
        path,
        tree,
        index: Some(0),
    })
    .unwrap();
}

fn of(v: f64) -> bae_model::Value {
    bae_model::Value::Time(Time::from_seconds(v))
}

fn kind(k: &str) -> bae_model::Value {
    bae_model::Value::Enum(k.into())
}

/// Text and shapes above the footage, two at a time: one picture. A layer
/// with an ease in it is another.
#[test]
fn layers_that_are_drawn_are_rendered_together() {
    let mut stage = edit();
    change(&mut stage, |tx| {
        for (name, from, to) in [("title", 1.0, 3.0), ("line", 0.5, 2.0)] {
            let attrs = [
                ("kind", kind("shape")),
                ("in_point", of(from)),
                ("out_point", of(to)),
            ];
            add(tx, &format!("/Edit/layers/{name}"), PrimType::LAYER, &attrs);
        }
        let key = |v: f64| Keyframe {
            interp_out: Interpolation::Bezier,
            ..Keyframe::linear(v)
        };
        let path = PrimPath::new("/Edit/layers/line").unwrap();
        for (t, v) in [(0.5, 0.0), (1.0, 100.0)] {
            tx.apply(Op::SetKeyframe {
                path: path.clone(),
                attr: "transform:opacity".into(),
                time: Time::from_seconds(t),
                keyframe: key(v),
            })
            .unwrap();
        }
    });
    let made = export(&stage, XML_CAN);
    let [r] = &made.renders[..] else {
        panic!("{:?}", made.renders);
    };
    assert_eq!((seconds(r.from), seconds(r.to), r.still), (0.5, 3.0, false));
    let names: Vec<_> = r.layers.iter().map(|l| l.name()).collect();
    assert_eq!(names, ["line", "title"]);
    // On a track of its own, above the two others.
    let s = &made.timeline.sequences[0];
    assert_eq!(s.video.len(), 3);
    let clip = &s.video[2].clips[0];
    assert_eq!(clip.source, Some(r.source));
    assert_eq!(made.timeline.sources[r.source].kind, SourceKind::Media);
}

/// A layer that mixes with what is below it is a picture of its own, so that
/// it still does. In 3D nobody can say what is below it.
#[test]
fn a_layer_that_mixes_is_not_put_together_with_others() {
    let with = |three_d: bool| {
        let mut stage = edit();
        change(&mut stage, |tx| {
            for (name, mode) in [("line", "normal"), ("glow", "screen"), ("title", "normal")] {
                let attrs = [
                    ("kind", kind("shape")),
                    ("blend_mode", kind(mode)),
                    ("three_d", bae_model::Value::Bool(three_d)),
                    ("in_point", of(1.0)),
                    ("out_point", of(3.0)),
                ];
                add(tx, &format!("/Edit/layers/{name}"), PrimType::LAYER, &attrs);
            }
        });
        let made = export(&stage, XML_CAN);
        let s = &made.timeline.sequences[0];
        let all = made.renders.iter().map(|r| {
            let clips = || s.video.iter().flat_map(|t| &t.clips);
            let clip = clips().find(|c| c.source == Some(r.source)).unwrap();
            (r.layers.len(), clip.blend_mode)
        });
        all.collect::<Vec<_>>()
    };
    assert_eq!(with(false), [(1, ""), (1, "screen"), (1, "")]);
    // The three and the five clips below them.
    assert_eq!(with(true), [(8, "")]);
}

/// An adjustment layer changes everything below it: that is all one picture.
#[test]
fn a_layer_that_works_on_what_is_below_takes_it_along() {
    let mut stage = edit();
    change(&mut stage, |tx| {
        let attrs = [
            ("kind", kind("adjustment")),
            ("adjustment_layer", bae_model::Value::Bool(true)),
            ("in_point", of(0.0)),
            ("out_point", of(7.0)),
        ];
        add(tx, "/Edit/layers/grade", PrimType::LAYER, &attrs);
    });
    let made = export(&stage, XML_CAN);
    let s = &made.timeline.sequences[0];
    assert_eq!((made.renders.len(), s.video.len()), (1, 1));
    // The adjustment layer and five clips. (The one that is off is not in it.)
    assert_eq!(made.renders[0].layers.len(), 6);
    // The sound is still its own file.
    assert_eq!(s.audio.len(), 1);
}

/// A picture that does not move is one frame, not a movie.
#[test]
fn a_still_picture_is_one_frame() {
    let mut stage = edit();
    change(&mut stage, |tx| {
        let attrs = [
            ("kind", kind("shape")),
            ("in_point", of(1.0)),
            ("out_point", of(3.0)),
        ];
        add(tx, "/Edit/layers/logo", PrimType::LAYER, &attrs);
    });
    let made = export(&stage, XML_CAN);
    assert!(made.renders[0].still);
    let source = &made.timeline.sources[made.renders[0].source];
    assert_eq!((&source.kind, source.duration), (&SourceKind::Still, None));
}

/// Pre-comps with footage in them are sequences; one that is only drawn is a
/// picture.
#[test]
fn nested_comps() {
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[Item::clip(a, 0.0, 4.0, 0.0)]);
    });
    let mut stage = import_as(xml.as_bytes(), "/nowhere/e.prproj", Choice::default()).stage;
    change(&mut stage, |tx| {
        let comp = |name: &str| {
            [
                ("name", bae_model::Value::String(name.into())),
                ("width", bae_model::Value::Int(1920)),
                ("height", bae_model::Value::Int(1080)),
                (
                    "frame_rate",
                    bae_model::Value::FrameRate(bae_model::FrameRate::FPS_30),
                ),
                ("duration", of(4.0)),
            ]
        };
        for (name, inner, source) in [("Outer", "/Edit", 1.0), ("Wrapped", "/Drawn", 0.0)] {
            add(tx, &format!("/{name}"), PrimType::COMP, &comp(name));
            add(tx, &format!("/{name}/layers"), PrimType::FOLDER, &[]);
            let layer = [
                ("kind", kind("pre_comp")),
                (
                    "source",
                    bae_model::Value::PrimRef(PrimPath::new(inner).unwrap()),
                ),
                ("start_time", of(-source)),
                ("in_point", of(0.0)),
                ("out_point", of(2.0)),
                (
                    "transform:position",
                    bae_model::Value::Vec3([960.0, 540.0, 0.0]),
                ),
                (
                    "transform:anchor_point",
                    bae_model::Value::Vec3([960.0, 540.0, 0.0]),
                ),
            ];
            add(
                tx,
                &format!("/{name}/layers/inner"),
                PrimType::LAYER,
                &layer,
            );
        }
        add(tx, "/Drawn", PrimType::COMP, &comp("Drawn"));
        add(tx, "/Drawn/layers", PrimType::FOLDER, &[]);
        let shape = [
            ("kind", kind("shape")),
            ("in_point", of(0.0)),
            ("out_point", of(4.0)),
        ];
        add(tx, "/Drawn/layers/shape", PrimType::LAYER, &shape);
    });
    let outer = |name: &str| from_comp(&stage, &PrimPath::new(name).unwrap(), XML_CAN).unwrap();
    let made = outer("/Outer");
    assert!(made.renders.is_empty());
    for text in [xmeml::write(&made.timeline), otio::write(&made.timeline)] {
        let back = read_bytes(text.as_bytes()).unwrap();
        let top = back.sequences.iter().find(|s| s.name == "Outer").unwrap();
        let clip = &top.video[0].clips[0];
        assert_eq!(
            (
                seconds(clip.start),
                seconds(clip.end),
                seconds(clip.source_in)
            ),
            (0.0, 2.0, 1.0)
        );
        let inner = &back.sequences[back.nested_in(clip).unwrap()];
        assert_eq!(
            (inner.name.as_str(), inner.video[0].clips.len()),
            ("Edit", 1)
        );
    }
    assert_eq!(outer("/Wrapped").renders.len(), 1);
}

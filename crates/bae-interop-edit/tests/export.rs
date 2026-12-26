//! Comps as timelines: what keeps its file and what is rendered, and that
//! the files say the same when they are read again.

mod common;

use bae_interop_edit::timeline::{Clip, Interp, Param, Sequence, SourceKind, Timeline, Value};
use bae_interop_edit::{
    Choice, Exported, OTIO_CAN, PRPROJ_CAN, XML_CAN, from_comp, otio, prproj, read_bytes, xmeml,
};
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
                // (Backwards: 1 s from the end of its ten, as in Premiere.)
                at("a b.mp4", [3.0, 5.0, 7.0, -1.0]),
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

/// The pictures of a comp with a very long name still have names of their own.
#[test]
fn long_names_keep_their_number() {
    let mut stage = edit();
    change(&mut stage, |tx| {
        let long = bae_model::Value::String("很长的名字".repeat(40));
        for (name, from) in [("a", 1.0), ("b", 3.0)] {
            let attrs = [
                ("kind", kind("shape")),
                ("name", long.clone()),
                ("blend_mode", kind("screen")),
                ("in_point", of(from)),
                ("out_point", of(from + 1.0)),
            ];
            add(tx, &format!("/Edit/layers/{name}"), PrimType::LAYER, &attrs);
        }
        tx.apply(Op::SetAttr {
            path: PrimPath::new("/Edit").unwrap(),
            attr: "name".into(),
            spec: Some(AttrSpec::with_value(long)),
        })
        .unwrap();
    });
    let made = export(&stage, XML_CAN);
    let names = made
        .renders
        .iter()
        .map(|r| &made.timeline.sources[r.source].name);
    let names: Vec<_> = names.collect();
    assert_eq!(names.len(), 2);
    for (i, n) in names.iter().enumerate() {
        assert!(n.contains(&format!(" {} ", i + 1)) && n.len() < 220, "{n}");
    }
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
    let t = &made.timeline;
    for file in [
        xmeml::write(t).into_bytes(),
        otio::write(t).into_bytes(),
        prproj::write(t),
    ] {
        let back = read_bytes(&file).unwrap();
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

/// `edit()` with an eased and bent path, a scale of its own for each side
/// with an ease on one, and a mode only Premiere has.
fn moving() -> Stage {
    let mut stage = edit();
    let layers = PrimPath::new("/Edit/layers").unwrap();
    let layer = |file: &str| {
        let of = |p: &&PrimPath| {
            let view = stage.prim(p).unwrap();
            let Some(bae_model::Value::PrimRef(source)) = view.value("source") else {
                return false;
            };
            let source = stage.prim(source).unwrap();
            source.value("name").and_then(|v| v.as_str()) == Some(file)
        };
        stage.children(&layers).iter().find(of).unwrap().clone()
    };
    let (movie, still) = (layer("s.mov"), layer("s.png"));
    change(&mut stage, |tx| {
        let path = movie.clone();
        let ease = |speed: f64, influence: f64| bae_model::Ease { speed, influence };
        let bent = |v: [f64; 3], ease_in, ease_out| Keyframe {
            interp_in: Interpolation::Bezier,
            interp_out: Interpolation::Bezier,
            ease_in,
            ease_out,
            ..Keyframe::linear(v)
        };
        let mut set = |attr: &str, t: f64, keyframe: Keyframe| {
            tx.apply(Op::SetKeyframe {
                path: path.clone(),
                attr: attr.into(),
                time: Time::from_seconds(t),
                keyframe,
            })
            .unwrap();
        };
        let slow = || vec![ease(0.0, 75.0)];
        let leaves = Keyframe {
            spatial_out: Some([192.0, 0.0, 0.0]),
            ..bent([480.0, 540.0, 0.0], slow(), vec![ease(576.0, 30.0)])
        };
        let arrives = Keyframe {
            spatial_in: Some([0.0, -108.0, 0.0]),
            ..bent([960.0, 810.0, 0.0], vec![ease(216.0, 40.0)], slow())
        };
        set("transform:position", 1.5, leaves);
        set("transform:position", 3.0, arrives);
        set("transform:position", 3.5, Keyframe::linear([0.0; 3]));
        let sides = |w: f64, h: f64| vec![ease(w, 50.0), ease(h, 20.0), ease(0.0, 20.0)];
        set(
            "transform:scale",
            1.0,
            Keyframe::linear([50.0, 60.0, 100.0]),
        );
        let end = bent([100.0, 90.0, 100.0], sides(10.0, 0.0), sides(10.0, 0.0));
        set("transform:scale", 2.0, end);
        for (path, mode) in [(movie, "vivid_light"), (still, "add")] {
            tx.apply(Op::SetAttr {
                path,
                attr: "blend_mode".into(),
                spec: Some(AttrSpec::with_value(kind(mode))),
            })
            .unwrap();
        }
    });
    stage
}

fn near(a: &Param, b: &Param) {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let same = |a: &Value, b: &Value| match (a, b) {
        (Value::Point(a), Value::Point(b)) => close(a[0], b[0]) && close(a[1], b[1]),
        _ => close(a.number().unwrap(), b.number().unwrap()),
    };
    assert_eq!(a.keys.len(), b.keys.len(), "{a:#?}\n{b:#?}");
    match (&a.value, &b.value) {
        (Some(a), Some(b)) => assert!(same(a, b), "{a:?} {b:?}"),
        (a, b) => assert_eq!(a, b),
    }
    for (a, b) in a.keys.iter().zip(&b.keys) {
        let bent = |k: &bae_interop_edit::timeline::Key| {
            // (A key has one type: an ease on one side is one on both.)
            [k.interp_in, k.interp_out].contains(&Interp::Bezier)
        };
        assert_eq!((a.time, bent(a)), (b.time, bent(b)));
        assert!(same(&a.value, &b.value), "{a:?} {b:?}");
        for i in 0..2 {
            assert!(close(a.spatial_in[i], b.spatial_in[i]), "{a:?} {b:?}");
            assert!(close(a.spatial_out[i], b.spatial_out[i]), "{a:?} {b:?}");
        }
        for (interp, a, b) in [
            (a.interp_in, a.ease_in, b.ease_in),
            (a.interp_out, a.ease_out, b.ease_out),
        ] {
            if interp == Interp::Bezier {
                assert!(close(a.speed, b.speed), "{a:?} {b:?}");
                assert!(close(a.influence, b.influence), "{a:?} {b:?}");
            }
        }
    }
}

#[test]
fn a_premiere_project_says_the_same_when_it_is_read_again() {
    let made = export(&moving(), PRPROJ_CAN);
    assert!(made.renders.is_empty(), "{:?}", made.renders);
    let back = read_bytes(&prproj::write(&made.timeline)).unwrap();
    assert_eq!(all(&back), all(&made.timeline));
    let (s, wanted) = (&back.sequences[0], &made.timeline.sequences[0]);
    assert_eq!((s.size, s.frame_rate), (wanted.size, wanted.frame_rate));
    assert_eq!(
        (back.sequences.len(), s.markers.len()),
        (1, wanted.markers.len())
    );
    let clips = |s: &Sequence| s.clips().cloned().collect::<Vec<_>>();
    for (a, b) in clips(wanted).iter().zip(&clips(s)) {
        assert_eq!((a.reverse, a.enabled), (b.reverse, b.enabled));
        let of = |t: &Timeline, c: &Clip| {
            let s = &t.sources[c.source.unwrap()];
            (
                s.name.clone(),
                s.kind.clone(),
                s.path.as_deref().map(|p| p.replace('\\', "/")),
                s.size,
                s.duration,
            )
        };
        assert_eq!(of(&made.timeline, a), of(&back, b));
        near(&a.motion.position, &b.motion.position);
        near(&a.motion.scale, &b.motion.scale);
        assert_eq!(
            a.motion.scale_width.is_some(),
            b.motion.scale_width.is_some()
        );
        if let (Some(a), Some(b)) = (&a.motion.scale_width, &b.motion.scale_width) {
            near(a, b);
        }
        near(&a.motion.rotation, &b.motion.rotation);
        near(&a.opacity, &b.opacity);
        // Add is Premiere's Linear Dodge (Add).
        let mode = if a.blend_mode == "add" {
            "linear_dodge"
        } else {
            a.blend_mode
        };
        assert_eq!(mode, b.blend_mode);
        match (a.level.number(), b.level.number()) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 1e-3),
            (a, b) => assert_eq!(a, b),
        }
        assert_eq!(a.link.is_some(), b.link.is_some());
    }
    // Windows' paths are as Premiere writes them there.
    let mut paths = back.sources.iter().filter_map(|s| s.path.as_deref());
    assert!(paths.any(|p| p == r"C:\footage\s.mov"));
    // 576 pixels a second to the right are 0.3 of the frame.
    let first = &clips(s)[4].motion.position.keys[0];
    assert!((first.ease_out.speed - 0.3).abs() < 1e-9, "{first:?}");
    assert_eq!(first.spatial_out, [0.1, 0.0]);
}

/// Every object of a project has a class, a version and elements that a
/// project After Effects wrote has too: Premiere opens those.
#[test]
fn a_premiere_project_is_made_of_what_after_effects_writes() {
    use std::collections::{BTreeSet, HashMap};
    type Known = HashMap<String, (BTreeSet<(String, String)>, BTreeSet<String>)>;
    fn read(bytes: &[u8]) -> (Known, String) {
        let mut text = String::new();
        let mut unpacked = flate2::read::GzDecoder::new(bytes);
        std::io::Read::read_to_string(&mut unpacked, &mut text).unwrap();
        let doc = roxmltree::Document::parse(&text).unwrap();
        let mut known = Known::new();
        let named = doc.root_element().children();
        let named: HashMap<&str, _> = named
            .filter_map(|n| Some((n.attribute("ObjectID")?, n)))
            .collect();
        for o in doc
            .root_element()
            .children()
            .filter(|n| n.has_attribute("ClassID"))
        {
            let of = known.entry(o.tag_name().name().to_owned()).or_default();
            let attr = |a: &str| o.attribute(a).unwrap_or_default().to_owned();
            of.0.insert((attr("ClassID"), attr("Version")));
            for e in o.descendants().filter(|n| n.is_element() && *n != o) {
                let inside = e.ancestors().take_while(|n| *n != o);
                let mut path: Vec<&str> = inside.map(|n| n.tag_name().name()).collect();
                path.reverse();
                let mut path = path.join("/");
                if let Some(v) = e.attribute("Version") {
                    path.push_str(" version ");
                    path.push_str(v);
                }
                // The parameters go by their place: a track's volume where its
                // switch belongs, and there is no sound.
                if let ("Param", Some(p)) = (e.tag_name().name(), e.attribute("ObjectRef")) {
                    let class = named[p].attribute("ClassID").unwrap_or_default();
                    let index = e.attribute("Index").unwrap_or_default();
                    path.push_str(&format!(" {index} {class}"));
                }
                of.1.insert(path);
            }
        }
        (known, text)
    }
    let (theirs, _) = read(include_bytes!("data/ae_main.prproj"));
    // In projects Premiere saved.
    const PREMIERES: [&str; 14] = [
        "VideoStream AlphaType",
        "VideoClip TimeInterpolationType",
        "VideoComponentParam Name",
        "PointComponentParam Name",
        "VideoFilterComponent Component/DisplayName",
        "VideoClipTrack ClipTrack/Track/IsMuted",
        "VideoClipTrack ClipTrack/Track/IsLocked",
        "AudioClipTrack ClipTrack/Track/IsMuted",
        "AudioClipTrack ClipTrack/Track/IsLocked",
        "Sequence PersistentGroupContainer/LinkContainer/Links version 1",
        "Sequence PersistentGroupContainer/LinkContainer/Links/Link",
        "Link TrackItemGroup version 1",
        "Link TrackItemGroup/TrackItems version 1",
        "Link TrackItemGroup/TrackItems/TrackItem",
    ];
    let made = export(&moving(), PRPROJ_CAN);
    let (ours, text) = read(&prproj::write(&made.timeline));
    let mut new = Vec::new();
    for (object, (classes, paths)) in &ours {
        if object == "Link" {
            let class = "149d4ea5-a7d4-4b34-9bb7-16d783904bf2".to_owned();
            assert_eq!(classes, &BTreeSet::from([(class, "1".to_owned())]));
        } else {
            let (known, _) = theirs.get(object).expect(object);
            assert!(classes.is_subset(known), "{object}: {classes:?}");
        }
        let known = theirs.get(object).map(|t| &t.1);
        let of = |p: &&String| !known.is_some_and(|k| k.contains(*p));
        new.extend(paths.iter().filter(of).map(|p| format!("{object} {p}")));
    }
    new.retain(|n| !PREMIERES.contains(&n.as_str()));
    assert!(new.is_empty(), "{new:#?}");
    assert!(ours.len() > 40, "{}", ours.len());
    // Every object that is named is there, once.
    let doc = roxmltree::Document::parse(&text).unwrap();
    let all = |a: &str| -> Vec<String> {
        let with = doc.descendants().filter_map(|n| n.attribute(a));
        with.map(str::to_owned).collect()
    };
    for (id, reference) in [("ObjectID", "ObjectRef"), ("ObjectUID", "ObjectURef")] {
        let ids = all(id);
        let once: BTreeSet<_> = ids.iter().cloned().collect();
        assert_eq!(ids.len(), once.len());
        let named: BTreeSet<_> = all(reference).into_iter().collect();
        assert!(named.is_subset(&once), "{:?}", named.difference(&once));
    }
}

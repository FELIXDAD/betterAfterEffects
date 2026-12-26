//! Final Cut Pro XML and OpenTimelineIO: every clip's time, source and keys.

use bae_interop_edit::timeline::{Clip, SourceKind, Timeline, TransitionKind, Value};
use bae_interop_edit::{is_timeline_file, read_bytes, xmeml};
use bae_model::{FrameRate, Time};

const XML: &str = include_str!("data/edit.xml");
const OTIO: &str = include_str!("data/edit.otio");

/// Start, end, source time and speed, in frames.
fn frames(rate: FrameRate, c: &Clip) -> [f64; 4] {
    let of = |t: Time| (t.as_seconds() * rate.as_f64() * 1e4).round() / 1e4;
    let speed = if c.reverse { -c.speed } else { c.speed };
    [of(c.start), of(c.end), of(c.source_in), speed]
}

fn source<'t>(t: &'t Timeline, c: &Clip) -> &'t bae_interop_edit::timeline::Source {
    &t.sources[c.source.expect("a source")]
}

#[test]
fn final_cut_pro_xml() {
    let t = read_bytes(XML.as_bytes()).unwrap();
    assert_eq!(t.name, "From Premiere");
    let s = &t.sequences[0];
    let rate = FrameRate::FPS_29_97;
    assert_eq!(
        (s.name.as_str(), s.size, s.frame_rate),
        ("Main", (1280, 720), rate)
    );
    assert_eq!(s.bins, ["Edits"]);
    assert_eq!(s.start_timecode, rate.frame_to_time(108_000));
    let m = &s.markers[0];
    assert_eq!(
        (m.time, m.duration),
        (rate.frame_to_time(60), rate.frame_to_time(30))
    );
    let [first, second, fast] = &s.video[0].clips[..] else {
        panic!("{:?}", s.video[0].clips.len());
    };
    // The cut is in the middle of the transition, whose handle `in` starts at.
    assert_eq!(frames(rate, first), [0.0, 60.0, 30.0, 1.0]);
    assert_eq!(frames(rate, second), [60.0, 120.0, 165.0, 1.0]);
    // At twice the speed, backwards: `in` counts the clip's own frames, from
    // the end of the media's 300.
    assert_eq!(frames(rate, fast), [120.0, 150.0, 210.0, -2.0]);
    let opacity: Vec<_> = (fast.opacity.keys.iter())
        .map(|k| (k.time, k.value.number().unwrap()))
        .collect();
    let at = |f| rate.frame_to_time(f);
    assert_eq!(opacity, [(at(30), 0.0), (at(90), 100.0)]);
    assert!(!fast.enabled && first.enabled);
    let transition = &s.video[0].transitions[0];
    assert_eq!(transition.kind, TransitionKind::CrossDissolve);
    assert_eq!((transition.start, transition.end), (at(45), at(75)));
    assert!(transition.outgoing && transition.incoming);
    let file = source(&t, first);
    assert_eq!(file.path.as_deref(), Some("C:/footage/a b.mp4"));
    assert_eq!(
        (file.size, file.duration),
        (Some((1920, 1080)), Some(at(300)))
    );
    assert_eq!((file.start_timecode, file.alpha), (at(300), Some(false)));
    assert_eq!(
        first.source, second.source,
        "one file, named by its id the second time"
    );
    // The center: −0.0442708 of a 1920 picture is 85 to the left of the middle.
    let Some(Value::Point([x, y])) = first.motion.position.value else {
        panic!();
    };
    assert!((x * 1280.0 - 555.0).abs() < 0.01 && (y * 720.0 - 468.0).abs() < 0.01);
    assert!(first.motion.anchor.is_default());
    let scale: Vec<_> = (first.motion.scale.keys.iter())
        .map(|k| (k.time, k.value.number().unwrap()))
        .collect();
    assert_eq!(scale, [(at(30), 50.0), (at(60), 100.0)]);
    assert_eq!(first.motion.rotation.number(), Some(15.0));
    assert_eq!(first.opacity.number(), Some(80.0));
    assert_eq!(
        (first.blend_mode, first.markers[0].time),
        ("screen", at(45))
    );
    assert!(s.video[0].locked && s.video[0].enabled && !s.video[1].enabled);
    let nested = &s.video[1].clips[0];
    assert_eq!(
        (nested.start, nested.source_in),
        (Time::ZERO, Time::ONE_SECOND)
    );
    let inner = &t.sequences[t.nested_in(nested).unwrap()];
    assert_eq!((inner.name.as_str(), inner.size), ("Nested", (640, 360)));
    let blue = &source(&t, &inner.video[0].clips[0]).kind;
    assert_eq!(*blue, SourceKind::Color([0.2, 0.4, 1.0]));
    // Two channels of one stereo track.
    assert_eq!(s.audio.len(), 1);
    let sound = &s.audio[0].clips[0];
    assert!((sound.level.number().unwrap() + 6.0).abs() < 1e-3);
    assert!(sound.link.is_some() && sound.link == first.link && second.link.is_none());
    assert_eq!(t.top_sequences(), [0]);
}

#[test]
fn open_timeline_io() {
    let t = read_bytes(OTIO.as_bytes()).unwrap();
    let s = &t.sequences[0];
    let rate = FrameRate::FPS_24;
    assert_eq!(
        (s.name.as_str(), s.size, s.frame_rate),
        ("Main", (1280, 720), rate)
    );
    assert_eq!(s.start_timecode, Time::from_seconds(3600.0));
    let [first, slow, nested] = &s.video[0].clips[..] else {
        panic!("{:?}", s.video[0].clips.len());
    };
    // The media starts at a timecode of 240 frames.
    assert_eq!(frames(rate, first), [0.0, 48.0, 24.0, 1.0]);
    assert_eq!(frames(rate, slow), [48.0, 72.0, 60.0, -0.5]);
    assert_eq!(frames(rate, nested), [84.0, 96.0, 6.0, 1.0]);
    assert_eq!(first.markers[0].time, rate.frame_to_time(36));
    let transition = &s.video[0].transitions[0];
    assert_eq!(transition.kind, TransitionKind::CrossDissolve);
    let at = |f| rate.frame_to_time(f);
    assert_eq!((transition.start, transition.end), (at(36), at(54)));
    let file = source(&t, first);
    assert_eq!(file.path.as_deref(), Some("/footage/a b.mov"));
    assert_eq!(
        (file.duration, file.start_timecode),
        (Some(at(240)), at(240))
    );
    let inner = &t.sequences[t.nested_in(nested).unwrap()];
    let black = &source(&t, &inner.video[0].clips[0]).kind;
    assert_eq!(*black, SourceKind::Color([0.0; 3]));
    let music = &s.audio[0].clips[0];
    assert_eq!(
        (music.end, s.audio[0].enabled),
        (Time::from_seconds(1.5), false)
    );
    let m = &s.markers[0];
    assert_eq!(
        (m.time, m.duration, m.color),
        (at(48), at(24), Some([210, 44, 54]))
    );
}

#[test]
fn damaged_files_are_errors() {
    for (text, step) in [(XML, 61), (OTIO, 53)] {
        for at in (0..text.trim_end().len()).step_by(step) {
            assert!(
                read_bytes(&text.as_bytes()[..at]).is_err(),
                "the first {at} bytes"
            );
        }
    }
    // Numbers that are none, or far too large.
    for (what, broken) in [("240", "NaN"), ("240", "1e300"), ("30", "0"), ("60", "-5")] {
        let xml = XML.replace(what, broken);
        let otio = OTIO.replace(what, broken);
        for text in [xml, otio] {
            if let Ok(t) = read_bytes(text.as_bytes()) {
                bae_interop_edit::to_comps(&t, "x".as_ref(), &Default::default(), &|_| None);
            }
        }
    }
}

/// `.xml` can be anything: its start says whose it is.
#[test]
fn which_files_are_timelines() {
    assert!(xmeml::is_xmeml(XML.as_bytes()));
    let folder = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let p = folder.path().join(name);
        std::fs::write(&p, text).unwrap();
        p
    };
    assert!(is_timeline_file(&write("edit.xml", XML)));
    assert!(!is_timeline_file(&write(
        "rss.xml",
        "<?xml version=\"1.0\"?><rss/>"
    )));
    assert!(is_timeline_file("A.PRPROJ".as_ref()) && is_timeline_file("a.otio".as_ref()));
    assert!(!is_timeline_file("a.mov".as_ref()) && !is_timeline_file("gone.xml".as_ref()));
}

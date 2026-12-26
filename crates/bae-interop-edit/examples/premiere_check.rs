//! The sequence `bridges/pr/check` has Premiere change and render: what BAE
//! could not compare with a picture of Premiere yet, one after the other.
//!
//! ```sh
//! cargo run -p bae-interop-edit --example premiere_check -- FOOTAGE OUT
//! ```
//!
//! Writes `base.prproj`, `base.xml` and `base.otio` to OUT. The footage is
//! what `tests/data/make_ae_projects.jsx` says how to make.

use bae_interop_edit::timeline::{
    Clip, Key, Param, Sequence, Source, SourceKind, Timeline, Track, Value,
};
use bae_interop_edit::{otio, prproj, xmeml};
use bae_model::{FrameRate, Time};

fn t(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (footage, out) = (
        args.next().ok_or("footage?")?,
        args.next().ok_or("where to?")?,
    );
    let movie = |name: &str, size, long: f64, sound: bool| Source {
        name: name.to_owned(),
        path: Some(format!("{footage}/{name}")),
        size: Some(size),
        frame_rate: Some(FrameRate::FPS_25),
        duration: Some(t(long)),
        has_video: true,
        has_audio: sound,
        ..Source::default()
    };
    let sources = vec![
        movie("clip_a.mov", (1280, 720), 4.0, true),
        movie("clip_b.mov", (1920, 1080), 6.0, false),
        Source {
            kind: SourceKind::Still,
            duration: None,
            ..movie("still.png", (800, 600), 0.0, false)
        },
        Source {
            size: None,
            has_video: false,
            ..movie("tone.wav", (0, 0), 5.0, true)
        },
    ];
    let clip = |source: usize, start: f64, end: f64, from: f64, speed: f64| Clip {
        name: sources[source].name.clone(),
        source: Some(source),
        start: t(start),
        end: t(end),
        source_in: t(from),
        source_out: t(from + (end - start) * speed),
        speed,
        ..Clip::default()
    };
    let keys = |all: &[(f64, f64)]| Param {
        value: Some(Value::Number(all[0].1)),
        keys: all
            .iter()
            .map(|(s, v)| Key::linear(t(*s), Value::Number(*v)))
            .collect(),
    };
    let (a, b, still, tone) = (0, 1, 2, 3);
    let back = |c: Clip| Clip { reverse: true, ..c };
    let mut slow = clip(a, 14.0, 16.0, 1.0, 0.5);
    slow.opacity = keys(&[(1.0, 0.0), (2.0, 100.0)]);
    let mut first = vec![
        // The default dissolve at 2 s, the older one at 6 s.
        clip(b, 0.0, 2.0, 1.0, 1.0),
        clip(a, 2.0, 4.0, 1.0, 1.0),
        clip(b, 4.0, 6.0, 2.0, 1.0),
        clip(a, 6.0, 8.0, 1.0, 1.0),
        // Through black at 11 s, to white at 12 s.
        clip(b, 10.0, 11.0, 1.0, 1.0),
        clip(a, 11.0, 12.0, 1.0, 1.0),
        back(clip(a, 12.0, 13.0, 1.0, 1.0)),
        back(clip(a, 13.0, 14.0, 1.0, 2.0)),
        slow,
        clip(a, 18.0, 20.0, 1.0, 1.0),
    ];
    // Keys on a clip that runs backwards: do they, too?
    let mut keyed = back(clip(a, 25.0, 27.0, 1.0, 1.0));
    keyed.opacity = keys(&[(1.0, 0.0), (3.0, 100.0)]);
    // (And a fast one, below.) One effect each.
    first.extend((20..25).map(|s| clip(a, f64::from(s), f64::from(s) + 1.0, 1.0, 1.0)));
    first.push(keyed);
    let mut quick = clip(a, 27.0, 28.0, 1.0, 2.0);
    quick.opacity = keys(&[(1.0, 0.0), (3.0, 100.0)]);
    first.push(quick);
    // Pictures with nothing around them, one into the other at 9 s.
    let small = |start: f64, scale: f64| {
        let mut c = clip(still, start, start + 1.0, 0.0, 1.0);
        c.motion.scale = Param::of(Value::Number(scale));
        c
    };
    let mut fades = clip(tone, 8.0, 12.0, 0.0, 1.0);
    fades.level = keys(&[(0.5, 0.0), (3.5, -20.0)]);
    let sound = vec![
        clip(tone, 0.0, 2.0, 1.0, 1.0),
        clip(tone, 2.0, 4.0, 1.0, 1.0),
        clip(tone, 4.0, 6.0, 1.0, 1.0),
        clip(tone, 6.0, 8.0, 1.0, 1.0),
        fades,
        clip(tone, 12.0, 13.0, 1.0, 1.0),
        clip(tone, 13.0, 14.0, 1.0, 1.0),
    ];
    let track = |clips| Track {
        clips,
        ..Track::default()
    };
    let timeline = Timeline {
        name: "Check".into(),
        sequences: vec![Sequence {
            name: "Check".into(),
            frame_rate: FrameRate::FPS_25,
            video: vec![
                track(first),
                track(vec![small(8.0, 50.0), small(9.0, 30.0)]),
            ],
            audio: vec![track(sound)],
            ..Sequence::default()
        }],
        sources,
        ..Timeline::default()
    };
    let to = std::path::Path::new(&out);
    std::fs::create_dir_all(to)?;
    std::fs::write(to.join("base.prproj"), prproj::write(&timeline))?;
    std::fs::write(to.join("base.xml"), xmeml::write(&timeline))?;
    std::fs::write(to.join("base.otio"), otio::write(&timeline))?;
    Ok(())
}

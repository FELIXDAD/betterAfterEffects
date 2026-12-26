//! Sequences to ask a real Premiere with (`bridges/pr/sample`): which frame of
//! a source shows, what a volume does between two keys, what shows where a
//! source has no more, and what the edits do that BAE has to do the same way.
//!
//! ```sh
//! cargo run -p bae-interop-edit --example premiere_sample -- FOOTAGE OUT
//! ```
//!
//! FOOTAGE: what `bridges/pr/sample/footage.sh` makes: movies whose frames
//! show their number as ten bars, and a tone.

use bae_interop_edit::prproj;
use bae_interop_edit::timeline::{
    Clip, Key, Param, Sequence, Source, SourceKind, Timeline, Track, Value,
};
use bae_model::{FrameRate, Time};

fn t(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

const RATES: [(&str, FrameRate); 4] = [
    ("23976", FrameRate::FPS_23_976),
    ("25", FrameRate::FPS_25),
    ("2997", FrameRate::FPS_29_97),
    ("60", FrameRate::new(60, 1)),
];

/// How many frames of each mixture there are.
const RUN: i64 = 8;

fn track(clips: Vec<Clip>) -> Track {
    Track {
        clips,
        ..Track::default()
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let footage = args.next().ok_or("footage?")?;
    let out = args.next().ok_or("where to?")?;
    let long = |rate: FrameRate, seconds: i64| {
        let frames = (seconds as f64 * rate.as_f64()).round() as i64;
        rate.frame_to_time(frames)
    };
    let mut sources: Vec<Source> = RATES
        .iter()
        .map(|(name, rate)| Source {
            name: format!("coded_{name}.mov"),
            path: Some(format!("{footage}/coded_{name}.mov")),
            size: Some((320, 180)),
            frame_rate: Some(*rate),
            duration: Some(long(*rate, 10)),
            has_video: true,
            ..Source::default()
        })
        .collect();
    let tone = sources.len();
    sources.push(Source {
        name: "tone10.wav".into(),
        path: Some(format!("{footage}/tone10.wav")),
        frame_rate: Some(FrameRate::FPS_25),
        duration: Some(t(10.0)),
        has_audio: true,
        ..Source::default()
    });
    let sequence = |name: &str, rate, video, audio| Sequence {
        name: name.to_owned(),
        size: (320, 180),
        frame_rate: rate,
        video,
        audio,
        ..Sequence::default()
    };
    let clip = |source: usize, sources: &[Source], start: Time, end: Time, from: Time| Clip {
        name: sources[source].name.clone(),
        source: Some(source),
        start,
        end,
        source_in: from,
        source_out: from + (end - start),
        ..Clip::default()
    };
    let mut sequences = Vec::new();

    // Every source in every sequence, at some speeds, both ways: from its
    // frame 40 on, or from there back.
    for (name, rate) in RATES {
        let mut clips = Vec::new();
        for (source, (_, own)) in RATES.iter().enumerate() {
            for speed in [1.0, 0.5, 0.3333, 0.905] {
                for reverse in [false, true] {
                    let at = clips.len() as i64 * RUN;
                    let (start, end) = (rate.frame_to_time(at), rate.frame_to_time(at + RUN));
                    let used = Time(((end - start).0 as f64 * speed).round() as i64);
                    let from = own.frame_to_time(40);
                    let from = if reverse { from - used } else { from };
                    let mut c = clip(source, &sources, start, end, from);
                    (c.speed, c.reverse, c.source_out) = (speed, reverse, from + used);
                    clips.push(c);
                }
            }
        }
        sequences.push(sequence(
            &format!("R{name}"),
            rate,
            vec![track(clips)],
            Vec::new(),
        ));
    }

    // Forty decibels in four seconds, in one go.
    let mut fades = clip(tone, &sources, t(0.0), t(10.0), t(0.0));
    fades.level = Param {
        value: Some(Value::Number(0.0)),
        keys: [(2.0, 0.0), (6.0, -40.0)]
            .map(|(s, v)| Key::linear(t(s), Value::Number(v)))
            .to_vec(),
    };
    let rate = FrameRate::FPS_25;
    sequences.push(sequence(
        "Volume",
        rate,
        Vec::new(),
        vec![track(vec![fades])],
    ));

    // Two seconds of film; the same with a tone.
    let film = clip(1, &sources, t(0.0), t(2.0), t(0.0));
    let quiet = sequences.len();
    sequences.push(sequence(
        "Quiet",
        rate,
        vec![track(vec![film.clone()])],
        Vec::new(),
    ));
    let sound = clip(tone, &sources, t(0.0), t(2.0), t(0.0));
    let with = vec![track(vec![sound])];
    sequences.push(sequence("Loud", rate, vec![track(vec![film])], with));
    let nested = sources.len();
    sources.push(Source {
        name: "Quiet".into(),
        kind: SourceKind::Sequence(quiet),
        size: Some((320, 180)),
        frame_rate: Some(rate),
        duration: Some(t(2.0)),
        has_video: true,
        ..Source::default()
    });
    // Before the beginning and past the end: of a movie, of a sequence.
    let edge = vec![
        clip(1, &sources, t(0.0), t(2.0), t(-1.0)),
        clip(1, &sources, t(2.0), t(4.0), t(9.0)),
        clip(nested, &sources, t(4.0), t(6.0), t(-1.0)),
        clip(nested, &sources, t(6.0), t(8.0), t(1.0)),
    ];
    let below = clip(0, &sources, t(0.0), t(8.0), t(0.0));
    sequences.push(sequence(
        "Edges",
        rate,
        vec![track(vec![below]), track(edge)],
        Vec::new(),
    ));

    // The same edit again and again, to do one thing to each. Every clip has
    // two seconds of its source before and after it.
    for name in [
        "RippleDelete",
        "RippleDeleteFree",
        "Remove",
        "Insert",
        "Overwrite",
        "Razor",
        "TrimEnd",
        "TrimStart",
        "Nest",
        "NestLoud",
        "Lift",
        "Extract",
        "Transitions",
    ] {
        let mut link = 0;
        let mut pair = |start: f64, from: f64| {
            link += 1;
            let mut v = clip(1, &sources, t(start), t(start + 4.0), t(from));
            let mut a = clip(tone, &sources, t(start), t(start + 4.0), t(from));
            (v.link, a.link) = (Some(link), Some(link));
            (v, a)
        };
        let all = [pair(0.0, 2.0), pair(4.0, 3.0), pair(8.0, 4.0)];
        let (mut video, audio): (Vec<_>, Vec<_>) = all.into_iter().unzip();
        video[1].opacity = Param {
            value: Some(Value::Number(20.0)),
            keys: [(4.0, 20.0), (6.0, 80.0)]
                .map(|(s, v)| Key::linear(t(s), Value::Number(v)))
                .to_vec(),
        };
        let titles = vec![
            clip(0, &sources, t(1.0), t(5.0), t(1.0)),
            clip(0, &sources, t(7.0), t(9.0), t(1.0)),
        ];
        let titles = if name == "RippleDeleteFree" {
            Vec::new()
        } else {
            titles
        };
        let music = clip(tone, &sources, t(0.0), t(10.0), t(0.0));
        let video = vec![track(video), track(titles)];
        let audio = vec![track(audio), track(vec![music])];
        sequences.push(sequence(name, rate, video, audio));
    }
    // For real keys: three linked pairs, and what else is there while one goes
    // or something comes in.
    for (name, titles, music) in [
        ("KeyRippleFree", &[][..], None),
        ("KeyRippleMusic", &[], Some(10.0)),
        ("KeyRippleTitles", &[(1.0, 5.0), (7.0, 9.0)], None),
        ("KeyRippleGap", &[(9.0, 11.0)], Some(3.0)),
        (
            "KeyInsert",
            &[(1.0, 5.0), (5.5, 9.0), (13.0, 14.0)],
            Some(10.0),
        ),
        ("KeyOverQuiet", &[], None),
        ("KeyOverLoud", &[], None),
        ("KeyRazor", &[(3.0, 7.0)], None),
        ("KeyClear", &[], None),
        ("KeyTrim", &[], None),
        ("KeyNudge", &[], None),
        ("KeyLift", &[], None),
        ("KeyExtract", &[], None),
    ] {
        let pairs = [(0.0, 2.0), (4.0, 3.0), (8.0, 4.0)];
        let pairs = pairs.iter().zip(1..).map(|((start, from), link)| {
            [1, tone].map(|source| Clip {
                link: Some(link),
                ..clip(source, &sources, t(*start), t(start + 4.0), t(*from))
            })
        });
        let (video, audio): (Vec<_>, Vec<_>) = pairs.map(|[v, a]| (v, a)).unzip();
        let (mut video, mut audio) = (vec![track(video)], vec![track(audio)]);
        if !titles.is_empty() {
            let title = |(from, to): &(f64, f64)| clip(0, &sources, t(*from), t(*to), t(1.0));
            video.push(track(titles.iter().map(title).collect()));
        }
        if let Some(end) = music {
            audio.push(track(vec![clip(tone, &sources, t(0.0), t(end), t(0.0))]));
        }
        sequences.push(sequence(name, rate, video, audio));
    }
    let plain = clip(tone, &sources, t(0.0), t(10.0), t(0.0));
    sequences.push(sequence(
        "Volume2",
        rate,
        Vec::new(),
        vec![track(vec![plain])],
    ));
    let mut slow = clip(1, &sources, t(0.0), t(20.0), t(0.0));
    (slow.speed, slow.reverse, slow.source_out) = (0.5, true, t(10.0));
    let below = clip(0, &sources, t(16.0), t(20.0), t(0.0));
    let video = vec![track(vec![below]), track(vec![slow])];
    sequences.push(sequence("SlowBack", rate, video, Vec::new()));

    let timeline = Timeline {
        name: "Sample".into(),
        sequences,
        sources,
        ..Timeline::default()
    };
    std::fs::create_dir_all(&out)?;
    // A frame that is held, as Final Cut Pro says it: a clip like any other and that it stands.
    let film = clip(1, &timeline.sources, t(0.0), t(2.0), t(4.0));
    let held = Timeline {
        name: "Hold".into(),
        sources: timeline.sources[..2].to_vec(),
        sequences: vec![sequence("Hold", rate, vec![track(vec![film])], Vec::new())],
        ..Timeline::default()
    };
    let still = "<stillframe>TRUE</stillframe><stillframeoffset>100</stillframeoffset>";
    let text = bae_interop_edit::xmeml::write(&held);
    assert_eq!(text.matches("</out>").count(), 1);
    std::fs::write(
        std::path::Path::new(&out).join("hold.xml"),
        text.replace("</out>", &format!("</out>{still}")),
    )?;
    std::fs::write(
        std::path::Path::new(&out).join("sample.prproj"),
        prproj::write(&timeline),
    )?;
    Ok(())
}

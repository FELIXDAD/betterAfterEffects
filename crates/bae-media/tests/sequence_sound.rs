//! What a sequence sounds like: clips where they are, at their speed and backwards, how
//! loud, muted and soloed tracks, fades, and one in another.

use std::path::Path;
use std::sync::Arc;

use bae_media::mix::{AudioMix, Held, Knob, Live};
use bae_model::{
    AttrSpec, AuthorId, FrameRate, Keyframe, ModelError, Op, PrimPath, PrimType, Specifier, Stage,
    Time, Transaction, Value,
};

const RATE: u32 = 48_000;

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
        let op = Op::SetValue {
            path: p(path),
            attr: (*attr).to_owned(),
            value: Some(value.clone()),
        };
        tx.apply(op).unwrap();
    }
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
    create(tx, path, PrimType::CLIP, &[&attrs, more].concat());
}

/// Ten seconds, floats: on the left how far one is, 0 to 1, on the right half of that,
/// negative.
fn ramp(path: &Path) {
    let frames = RATE * 10;
    let bytes = frames * 8;
    let mut out = Vec::with_capacity(bytes as usize + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    for v in [3u16, 2] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in [RATE, RATE * 8] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in [8u16, 32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for i in 0..frames {
        let v = i as f32 / frames as f32;
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&(-v / 2.0).to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

/// `/cut` at 25 frames a second with two audio tracks, `/tone` the ramp.
struct Scene {
    stage: Stage,
    _folder: tempfile::TempDir,
}

fn scene(f: impl FnOnce(&mut Transaction<'_>)) -> Scene {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("ramp.wav");
    ramp(&file);
    let mut stage = Stage::new();
    edit(&mut stage, |tx| {
        let tone = [
            (
                "file:original",
                Value::String(file.to_string_lossy().into()),
            ),
            ("has_audio", Value::Bool(true)),
            ("has_video", Value::Bool(false)),
            ("duration", Value::Time(s(10.0))),
        ];
        create(tx, "/tone", PrimType::ASSET, &tone);
        sequence(tx, "/cut");
        f(tx);
    });
    Scene {
        stage,
        _folder: folder,
    }
}

fn sequence(tx: &mut Transaction<'_>, path: &str) {
    let rate = [("frame_rate", Value::FrameRate(FrameRate::FPS_25))];
    create(tx, path, PrimType::SEQUENCE, &rate);
    for track in ["a1", "a2"] {
        let kind = [("track_kind", Value::Enum("audio".into()))];
        create(tx, &format!("{path}/{track}"), PrimType::TRACK, &kind);
    }
}

impl Scene {
    /// What is heard at some times, left and right.
    fn at<const N: usize>(&self, path: &str, times: [f64; N]) -> [[f32; 2]; N] {
        let mut mix = AudioMix::from_stage(&self.stage, &p(path));
        times.map(|t| {
            let mut out = [[0.0; 2]; 64];
            let start = (t * f64::from(RATE)).round() as i64;
            mix.render(start, RATE, &mut out).unwrap();
            out[0]
        })
    }

    fn left<const N: usize>(&self, path: &str, times: [f64; N]) -> [f32; N] {
        self.at(path, times).map(|s| s[0])
    }
}

#[track_caller]
fn near<const N: usize>(got: [f32; N], want: [f32; N]) {
    let off = got.iter().zip(want).map(|(a, b)| (a - b).abs());
    assert!(off.fold(0.0, f32::max) < 2e-3, "{got:?} is not {want:?}");
}

#[test]
fn clips_play_what_they_show() {
    let scene = scene(|tx| {
        clip(tx, "/cut/a1/a", "/tone", [1.0, 3.0, 4.0], &[]);
        clip(
            tx,
            "/cut/a1/fast",
            "/tone",
            [3.0, 4.0, 2.0],
            &[("speed", Value::Float(200.0))],
        );
        // From 6 s back to 5: its picture begins a frame before the end.
        let back = [("reverse", Value::Bool(true))];
        clip(tx, "/cut/a1/back", "/tone", [5.0, 6.0, 5.96], &back);
        clip(
            tx,
            "/cut/a1/off",
            "/tone",
            [6.0, 7.0, 1.0],
            &[("enabled", Value::Bool(false))],
        );
    });
    near(scene.left("/cut", [0.5, 1.0, 2.5]), [0.0, 0.4, 0.55]);
    near(scene.left("/cut", [3.25, 3.75, 4.5]), [0.25, 0.35, 0.0]);
    near(scene.left("/cut", [5.1, 5.9, 6.5]), [0.59, 0.51, 0.0]);
    // In any order.
    near(scene.left("/cut", [5.5, 1.5, 3.5]), [0.55, 0.45, 0.3]);
    let [stereo] = scene.at("/cut", [2.0]);
    near(stereo, [0.5, -0.25]);
}

#[test]
fn how_loud_it_is() {
    let half = -20.0 * 2.0_f64.log10();
    let scene = scene(|tx| {
        let more = [
            ("audio:gain", Value::Float(half)),
            ("audio:level", Value::Float(half)),
        ];
        clip(tx, "/cut/a1/quiet", "/tone", [0.0, 2.0, 4.0], &more);
        clip(tx, "/cut/a1/moves", "/tone", [2.0, 6.0, 4.0], &[]);
        // From all of it to a tenth in two seconds of its source: as in PR-TIMELINE-083.
        let keys = [(5.0, 0.0), (7.0, -20.0)];
        let keys = keys.map(|(t, v)| (s(t), Keyframe::linear(Value::Float(v))));
        let op = Op::SetAttr {
            path: p("/cut/a1/moves"),
            attr: "audio:level".into(),
            spec: Some(AttrSpec {
                keyframes: keys.into_iter().collect(),
                ..AttrSpec::default()
            }),
        };
        tx.apply(op).unwrap();
        let right = [("source_channels", Value::FloatList(vec![1.0]))];
        clip(tx, "/cut/a1/right", "/tone", [6.0, 7.0, 4.0], &right);
        let away = [("audio:pan", Value::Float(100.0))];
        clip(tx, "/cut/a1/away", "/tone", [7.0, 8.0, 4.0], &away);
    });
    near(scene.left("/cut", [0.0, 1.0]), [0.1, 0.125]);
    near(
        scene.left("/cut", [2.5, 4.0, 5.5]),
        [0.45, 0.6 * 0.4203, 0.075],
    );
    let [right, away] = scene.at("/cut", [6.0, 7.0]);
    near(right, [-0.2, -0.2]);
    near(away, [0.0, -0.2]);
}

#[test]
fn tracks_are_muted_and_soloed() {
    let two = |more: &[(&str, &str, Value)]| {
        let scene = scene(|tx| {
            clip(tx, "/cut/a1/a", "/tone", [0.0, 2.0, 2.0], &[]);
            clip(tx, "/cut/a2/b", "/tone", [0.0, 2.0, 5.0], &[]);
            for (path, attr, value) in more {
                let op = Op::SetValue {
                    path: p(path),
                    attr: (*attr).to_owned(),
                    value: Some(value.clone()),
                };
                tx.apply(op).unwrap();
            }
        });
        scene.left("/cut", [0.0])
    };
    near(two(&[]), [0.7]);
    near(two(&[("/cut/a1", "muted", Value::Bool(true))]), [0.5]);
    near(two(&[("/cut/a1", "solo", Value::Bool(true))]), [0.2]);
    near(
        two(&[("/cut/a2", "audio:level", Value::Float(-20.0))]),
        [0.25],
    );
}

/// Both are heard in it, also where the cut is not reached yet, and a clip that is alone
/// comes from nothing.
#[test]
fn fades() {
    let scene = scene(|tx| {
        clip(tx, "/cut/a1/a", "/tone", [0.0, 2.0, 2.0], &[]);
        clip(tx, "/cut/a1/b", "/tone", [2.0, 4.0, 6.0], &[]);
        let fade = |name: &str, before: f64, after: f64| {
            [
                ("match_name", Value::String(name.into())),
                ("before", Value::Time(s(before))),
                ("after", Value::Time(s(after))),
            ]
        };
        let kind = PrimType::TRANSITION;
        create(
            tx,
            "/cut/a1/b/transition_in",
            kind.clone(),
            &fade("Constant Gain", 1.0, 1.0),
        );
        create(
            tx,
            "/cut/a1/a/transition_in",
            kind.clone(),
            &fade("Constant Power", 0.0, 0.5),
        );
        create(
            tx,
            "/cut/a1/b/transition_out",
            kind,
            &fade("Exponential Fade", 1.0, 0.0),
        );
    });
    let half = std::f32::consts::FRAC_1_SQRT_2;
    near(
        scene.left("/cut", [0.0, 0.25, 0.75]),
        [0.0, 0.225 * half, 0.275],
    );
    // A quarter, a half and three quarters of the way.
    let mix = |t: f32, part: f32| (0.2 + t / 10.0) * (1.0 - part) + (0.4 + t / 10.0) * part;
    near(
        scene.left("/cut", [1.5, 2.0, 2.5]),
        [mix(1.5, 0.25), mix(2.0, 0.5), mix(2.5, 0.75)],
    );
    near(
        scene.left("/cut", [3.5, 3.75]),
        [0.75 * 0.25, 0.775 * 0.0625],
    );
}

/// A source monitor plays an item without a sequence around it.
#[test]
fn an_item_by_itself() {
    near(
        scene(|_| {}).left("/tone", [0.0, 2.5, 9.0]),
        [0.0, 0.25, 0.9],
    );
}

/// A sequence in another, and in a comp.
#[test]
fn one_in_another() {
    let scene = scene(|tx| {
        clip(tx, "/cut/a1/a", "/tone", [1.0, 3.0, 4.0], &[]);
        sequence(tx, "/outer");
        clip(tx, "/outer/a1/cut", "/cut", [0.0, 5.0, 1.0], &[]);
        create(
            tx,
            "/comp",
            PrimType::COMP,
            &[("duration", Value::Time(s(5.0)))],
        );
        create(tx, "/comp/layers", PrimType::FOLDER, &[]);
        let layer = [
            ("kind", Value::Enum("pre_comp".into())),
            ("source", Value::PrimRef(p("/cut"))),
            ("start_time", Value::Time(s(1.0))),
            ("in_point", Value::Time(s(1.0))),
            ("out_point", Value::Time(s(5.0))),
        ];
        create(tx, "/comp/layers/edit", PrimType::LAYER, &layer);
        // One in itself is silent there and nothing else.
        clip(tx, "/cut/a2/self", "/outer", [0.0, 5.0, 0.0], &[]);
    });
    near(scene.left("/outer", [0.5, 1.5, 2.5]), [0.45, 0.55, 0.0]);
    near(scene.left("/comp", [1.5, 2.5, 4.5]), [0.0, 0.45, 0.0]);
}

/// A fader that is moved while it is heard does not jump: within a block the sound goes from how
/// loud it was to how loud it is, when it is let go too, and one track not at the cost of others.
#[test]
fn a_fader_that_moves_does_not_crackle() {
    let scene = scene(|tx| {
        clip(tx, "/cut/a1/a", "/tone", [0.0, 2.0, 4.0], &[]);
        clip(tx, "/cut/a2/b", "/tone", [0.0, 2.0, 2.0], &[]);
    });
    let live = Arc::new(Live::default());
    let mix = || AudioMix::from_stage(&scene.stage, &p("/cut")).with_live(live.clone());
    let hold = |level: Option<f64>| {
        live.hold(level.map(|value| Held {
            of: p("/cut/a1"),
            knob: Knob::Level,
            value,
        }));
    };
    let mut heard: Vec<f32> = Vec::new();
    let mut playing = mix();
    for level in [
        None,
        Some(-6.0),
        Some(-60.0),
        Some(6.0),
        Some(6.0),
        None,
        None,
    ] {
        hold(level);
        let mut out = [[0.0; 2]; 512];
        let start = i64::from(RATE) + heard.len() as i64;
        playing.render(start, RATE, &mut out).unwrap();
        heard.extend(out.iter().map(|s| s[0]));
    }
    // (The ramp itself goes up by a tenth a second: what jumps is the fader's doing.)
    let most = heard
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(most < 0.003, "it jumps by {most}");
    for (block, level) in [(0, 0.0), (1, -6.0), (2, -60.0), (4, 6.0), (6, 0.0)] {
        let last = 512 * (block + 1) - 1;
        let more = last as f32 / RATE as f32 / 10.0;
        let is = 10_f32.powf(level / 20.0) * (0.5 + more) + 0.3 + more;
        let end = heard[last];
        assert!((end - is).abs() < 0.003, "{block}: {end}, not {is}");
    }
    // A mix that is made while something is held begins with that.
    hold(Some(-60.0));
    let mut out = [[0.0; 2]; 512];
    mix().render(i64::from(RATE), RATE, &mut out).unwrap();
    assert!((out[0][0] - 0.3005).abs() < 1e-3, "{}", out[0][0]);
}

/// What somebody holds in a mixer is heard at once, and nothing of it is left when it is let go;
/// each track says how loud it is. The balance of a track is in the mix, too.
#[test]
fn what_is_held_is_heard() {
    let scene = scene(|tx| {
        clip(tx, "/cut/a1/a", "/tone", [0.0, 2.0, 4.0], &[]);
        clip(tx, "/cut/a2/b", "/tone", [0.0, 2.0, 2.0], &[]);
    });
    let live = Arc::new(Live::default());
    let mut mix = AudioMix::from_stage(&scene.stage, &p("/cut")).with_live(live.clone());
    let mut now = |held: Option<(&str, Knob, f64)>| {
        live.hold(held.map(|(of, knob, value)| Held {
            of: p(of),
            knob,
            value,
        }));
        let mut out = [[0.0; 2]; 64];
        // (In the first block it only gets there.)
        for _ in 0..2 {
            mix.render(i64::from(RATE), RATE, &mut out).unwrap();
        }
        out[0]
    };
    let [usual] = scene.at("/cut", [1.0]);
    near(now(None), usual);
    near([usual[0]], [0.8]);
    near(
        [now(Some(("/cut/a2", Knob::Level, f64::NEG_INFINITY)))[0]],
        [0.5],
    );
    near(
        [now(Some(("/cut/a1/a", Knob::Level, -20.0)))[0]],
        [0.05 + 0.3],
    );
    // To the right: the left side of that track is gone.
    near([now(Some(("/cut/a1", Knob::Balance, 100.0)))[0]], [0.3]);
    near([now(Some(("/cut/a2/b", Knob::Balance, 100.0)))[0]], [0.5]);
    for _ in 0..4 {
        near(now(None), usual);
    }
    let loud = |of: Option<&str>| live.peaks(of.map(p).as_ref())[0];
    near(
        [loud(Some("/cut/a1")), loud(Some("/cut/a2")), loud(None)],
        [0.5, 0.3, 0.8],
    );

    let scene = self::scene(|tx| {
        clip(tx, "/cut/a1/a", "/tone", [0.0, 2.0, 4.0], &[]);
        let op = Op::SetValue {
            path: p("/cut/a1"),
            attr: "audio:pan".to_owned(),
            value: Some(Value::Float(100.0)),
        };
        tx.apply(op).unwrap();
    });
    near(scene.left("/cut", [1.0]), [0.0]);
}

/// Effects that need a whole window of the sound before anything comes out are not heard later
/// for it, and not silent at first: neither where the clip begins nor where one starts to listen.
#[test]
fn late_effects_are_on_time() {
    let with = |effects: &[&str]| {
        scene(|tx| {
            clip(tx, "/cut/a1/a", "/tone", [1.0, 4.0, 2.0], &[]);
            create(tx, "/cut/a1/a/effects", PrimType::FOLDER, &[]);
            for (i, name) in effects.iter().enumerate() {
                let own = [
                    ("match_name", Value::String((*name).into())),
                    ("param:0001", Value::Float(0.0)),
                ];
                let path = format!("/cut/a1/a/effects/e{i}");
                create(tx, &path, PrimType::EFFECT, &own);
            }
        })
    };
    // Before it, its first sample, inside, its last and behind it.
    let times = [0.5, 1.0, 1.01, 2.5, 3.9999, 4.5];
    let plain = with(&[]).left("/cut", times);
    assert_eq!((plain[0], plain[5]), (0.0, 0.0));
    assert!(plain[1] > 0.19 && plain[4] > 0.49, "{plain:?}");
    for effects in [
        &["BAE DeNoise"][..],
        &["BAE DeEsser"],
        &["BAE DeReverb", "BAE DeEsser", "BAE DeNoise"],
    ] {
        let scene = with(effects);
        near(scene.left("/cut", times), plain);
        // And all along, block after block, from before it on.
        let mut mix = AudioMix::from_stage(&scene.stage, &p("/cut"));
        let from = i64::from(RATE) * 9 / 10;
        let mut last = 0.0;
        for block in 0..40_i64 {
            let mut out = [[0.0; 2]; 500];
            let start = from + block * 500;
            mix.render(start, RATE, &mut out).unwrap();
            for (i, [left, _]) in out.into_iter().enumerate() {
                let at = start + i as i64;
                let is = match at < i64::from(RATE) {
                    true => 0.0,
                    false => (at + i64::from(RATE)) as f32 / (RATE * 10) as f32,
                };
                assert!(
                    (left - is).abs() < 1e-3,
                    "{effects:?} at {at}: {left}, not {is}"
                );
                last = left;
            }
        }
        assert!(last > 0.2);
    }
}

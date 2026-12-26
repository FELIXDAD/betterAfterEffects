//! Premiere projects: two that After Effects wrote (`data/make_ae_projects.jsx`
//! has what is in them), and small ones made here for what After Effects does
//! not write, with the elements Premiere has for them.

mod common;

use bae_interop_edit::timeline::{
    Clip, FrameBlending, Interp, Param, SourceKind, Timeline, TransitionKind, Value,
};
use bae_interop_edit::{Error, prproj, read_bytes};
use bae_model::{FrameRate, Time};
use common::{Item, project, seconds};

const MAIN: &[u8] = include_bytes!("data/ae_main.prproj");
const KINDS: &[u8] = include_bytes!("data/ae_kinds.prproj");

fn sequence<'t>(t: &'t Timeline, name: &str) -> &'t bae_interop_edit::timeline::Sequence {
    let s = t.sequences.iter().find(|s| s.name == name);
    s.unwrap_or_else(|| panic!("no sequence {name}"))
}

fn numbers(p: &Param) -> Vec<(f64, f64)> {
    let key = |k: &bae_interop_edit::timeline::Key| {
        (k.time.as_seconds(), k.value.number().expect("a number"))
    };
    p.keys.iter().map(key).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[track_caller]
fn same(a: &[(f64, f64)], b: &[(f64, f64)]) {
    let equal =
        a.len() == b.len() && (a.iter().zip(b)).all(|(a, b)| near(a.0, b.0) && near(a.1, b.1));
    assert!(equal, "{a:?} is not {b:?}");
}

/// Where each clip is, what it shows from where, how fast.
fn places(t: &Timeline, clips: &[Clip]) -> Vec<(String, f64, f64, f64, f64, bool)> {
    let place = |c: &Clip| {
        let source = &t.sources[c.source.expect("a source")];
        let [start, end, from] = [c.start, c.end, c.source_in].map(Time::as_seconds);
        (source.name.clone(), start, end, from, c.speed, c.reverse)
    };
    clips.iter().map(place).collect()
}

#[test]
fn clips_of_a_project_after_effects_wrote() {
    let t = read_bytes(MAIN).unwrap();
    assert_eq!(t.sequences.len(), 2);
    assert_eq!(t.top_sequences().len(), 1, "Inner is in Main");
    let s = sequence(&t, "Main");
    assert_eq!((s.size, s.pixel_aspect), ((1920, 1080), 1.0));
    assert_eq!(s.frame_rate, FrameRate::FPS_25);
    let at = |name: &str, start, end, from, speed, back| {
        (name.to_owned(), start, end, from, speed, back)
    };
    let video: Vec<_> = s.video.iter().map(|v| places(&t, &v.clips)).collect();
    assert_eq!(
        video,
        [
            vec![
                at("clip_b.mov", 0.0, 3.0, 1.0, 1.0, false),
                at("still.png", 6.0, 8.0, 6.0, 1.0, false),
            ],
            vec![
                at("clip_a.mov", 2.4, 5.6, 0.4, 1.0, false),
                at("Inner", 6.0, 10.0, 0.0, 1.0, false),
            ],
            vec![at("clip_ntsc.mov", 0.96, 2.96, 0.0, 2.0, false)],
            vec![at("clip_a.mov", 0.0, 5.0, 0.0, 1.0, false)],
            vec![at("clip_a.mov", 5.0, 8.92, 0.0, 1.0, true)],
            vec![at("Blue Solid", 8.0, 18.0, 0.0, 1.0, false)],
        ]
    );
    let audio: Vec<_> = s.audio.iter().map(|v| places(&t, &v.clips)).collect();
    assert_eq!(
        audio,
        [
            vec![
                at("clip_a.mov", 2.4, 5.6, 0.4, 1.0, false),
                at("Inner", 6.0, 10.0, 0.0, 1.0, false),
            ],
            vec![at("clip_a.mov", 0.0, 5.0, 0.0, 1.0, false)],
            vec![at("clip_a.mov", 5.0, 8.92, 0.0, 1.0, true)],
            vec![at("tone.wav", 0.52, 5.52, 0.0, 1.0, false)],
        ]
    );
    // The nested one was hidden.
    let shown: Vec<bool> = s.video[1].clips.iter().map(|c| c.enabled).collect();
    assert_eq!(shown, [true, false]);
    let nested = t.nested_in(&s.video[1].clips[1]).map(|i| &t.sequences[i]);
    assert_eq!(nested.map(|s| s.name.as_str()), Some("Inner"));
    assert_eq!(s.markers.len(), 1);
    let m = &s.markers[0];
    assert_eq!((m.time, m.duration), (seconds(2.0), seconds(1.0)));
    assert_eq!(m.comment, "comp marker");
    assert_eq!(s.video[0].clips[0].markers[0].comment, "layer marker");
}

#[test]
fn what_the_clips_show() {
    let t = read_bytes(MAIN).unwrap();
    let source = |name: &str| t.sources.iter().find(|s| s.name == name).unwrap();
    let a = source("clip_a.mov");
    assert_eq!(a.path.as_deref(), Some("/footage/clip_a.mov"));
    assert_eq!(
        (a.size, a.frame_rate),
        (Some((1280, 720)), Some(FrameRate::FPS_25))
    );
    assert_eq!(a.duration, Some(seconds(4.0)));
    assert!(a.has_video && a.has_audio && a.kind == SourceKind::Media);
    let ntsc = source("clip_ntsc.mov");
    assert_eq!(ntsc.frame_rate, Some(FrameRate::FPS_29_97));
    assert_eq!(ntsc.duration, Some(FrameRate::FPS_29_97.frame_to_time(120)));
    let still = source("still.png");
    assert_eq!((&still.kind, still.duration), (&SourceKind::Still, None));
    let tone = source("tone.wav");
    assert!(!tone.has_video && tone.has_audio);
    let SourceKind::Color(rgb) = source("Blue Solid").kind else {
        panic!("not a color");
    };
    assert!([0.2, 0.4, 0.6].iter().zip(rgb).all(|(a, b)| near(*a, b)));
}

#[test]
fn keys_of_a_clip() {
    let t = read_bytes(MAIN).unwrap();
    let clip = &sequence(&t, "Main").video[1].clips[0];
    same(
        &numbers(&clip.opacity),
        &[(0.4, 0.0), (1.0, 100.0), (3.6, 40.0)],
    );
    same(&numbers(&clip.motion.scale), &[(0.4, 100.0), (2.4, 150.0)]);
    same(&numbers(&clip.motion.rotation), &[(0.4, 0.0), (3.0, 400.0)]);
    // An anchor of 600, 350 in a 1280 × 720 picture.
    let anchor = clip.motion.anchor.value.as_ref().and_then(Value::point);
    assert!(anchor.is_some_and(|[x, y]| near(x, 600.0 / 1280.0) && near(y, 350.0 / 720.0)));
    let position = &clip.motion.position.keys;
    let at: Vec<_> = position
        .iter()
        .map(|k| {
            let [x, y] = k.value.point().unwrap();
            [k.time.as_seconds(), x * 1920.0, y * 1080.0].map(|v| (v * 1000.0).round() / 1000.0)
        })
        .collect();
    assert_eq!(
        at,
        [
            [0.4, 960.0, 540.0],
            [1.0, 1200.0, 300.0],
            [2.0, 700.0, 800.0],
            [3.0, 960.0, 540.0]
        ]
    );
    // The second: 60 % and 75 % of influence, tangents of (−100, 0) and (150, 60).
    let k = &position[1];
    assert_eq!(
        (k.interp_in, k.interp_out),
        (Interp::Bezier, Interp::Bezier)
    );
    assert!(near(k.ease_in.influence, 0.6) && near(k.ease_out.influence, 0.75));
    let tangents = [k.spatial_in[0], k.spatial_out[0], k.spatial_out[1]];
    let wanted = [-100.0 / 1920.0, 150.0 / 1920.0, 60.0 / 1080.0];
    assert!(tangents.iter().zip(wanted).all(|(a, b)| near(*a, b)));
    assert_eq!(position[2].interp_out, Interp::Hold);
    // −20 dB → 0 dB: After Effects wrote the bend as keys.
    let level = numbers(&clip_sound(&t).channel_levels[0]);
    let (first, last) = (level[0], level[level.len() - 1]);
    assert!(
        (first.1 + 20.0).abs() < 0.01 && last.1.abs() < 0.01,
        "{level:?}"
    );
    let blur = &clip.effects[0];
    assert_eq!(blur.match_name, "AE.ADBE Gaussian Blur 2");
    same(&numbers(&blur.params[0].param), &[(0.4, 0.0), (2.0, 30.0)]);
}

fn clip_sound(t: &Timeline) -> &Clip {
    &sequence(t, "Main").audio[0].clips[0]
}

#[test]
fn every_blending_mode() {
    let t = read_bytes(KINDS).unwrap();
    // The solids have the mode's name in After Effects.
    let clips = sequence(&t, "Blend").video.iter().flat_map(|v| &v.clips);
    let mut seen = 0;
    for c in clips {
        let name = t.sources[c.source.unwrap()]
            .name
            .strip_prefix("bm ")
            .unwrap();
        let usual = match name {
            "NORMAL" => "",
            // Premiere has one of each two.
            "CLASSIC_COLOR_BURN" => "color_burn",
            "CLASSIC_COLOR_DODGE" => "color_dodge",
            "CLASSIC_DIFFERENCE" => "difference",
            "ADD" => "linear_dodge",
            "DANCING_DISSOLVE" => "dissolve",
            // It has none of these: Normal.
            n if n.contains("ALPHA") || n.contains("LUMA") || n == "LUMINESCENT_PREMUL" => "",
            _ => &name.to_lowercase(),
        };
        assert_eq!(c.blend_mode, usual, "{name}");
        seen += 1;
    }
    assert!(seen > 30, "{seen}");
}

#[test]
fn keys_of_clips_at_another_speed() {
    let t = read_bytes(KINDS).unwrap();
    let s = sequence(&t, "SpeedKeys");
    let [fast, slow, back2] = &s.video[0].clips[..] else {
        panic!("{:?}", s.video[0].clips.len());
    };
    // Keys are where the picture is, whatever the speed: in Premiere too (its
    // frames of `premiere_check.rs` say so).
    assert_eq!((fast.speed, fast.source_in.as_seconds()), (2.0, 0.8));
    same(
        &numbers(&fast.opacity),
        &[(0.8, 10.0), (2.0, 60.0), (4.0, 90.0)],
    );
    assert_eq!((slow.speed, slow.source_in.as_seconds()), (0.5, 0.96));
    same(
        &numbers(&slow.opacity),
        &[(1.0, 11.0), (2.0, 61.0), (3.0, 91.0)],
    );
    assert!(back2.reverse && back2.speed == 2.0);
    same(
        &numbers(&back2.opacity),
        &[(1.96, 93.0), (3.96, 63.0), (5.16, 13.0)],
    );
    let back = &s.video[1].clips[0];
    assert!(back.reverse && back.speed == 1.0);
}

#[test]
fn other_kinds_of_sequences_and_clips() {
    let t = read_bytes(KINDS).unwrap();
    let ntsc = sequence(&t, "NTSC");
    assert_eq!(ntsc.frame_rate, FrameRate::FPS_29_97);
    assert_eq!(
        ntsc.start_timecode,
        FrameRate::FPS_29_97.snap(ntsc.start_timecode)
    );
    assert!((ntsc.start_timecode.as_seconds() - 3600.0).abs() < 0.04);
    assert_eq!(
        ntsc.video[0].clips[0].start,
        FrameRate::FPS_29_97.frame_to_time(30)
    );
    let pal = sequence(&t, "PAR");
    assert_eq!(pal.size, (720, 576));
    assert!((pal.pixel_aspect - 768.0 / 702.0).abs() < 1e-9);
    assert_eq!(sequence(&t, "Film").frame_rate, FrameRate::FPS_23_976);
    let first = &sequence(&t, "Kinds").video[0].clips[0];
    let kind = &t.sources[first.source.unwrap()].kind;
    assert_eq!(*kind, SourceKind::Adjustment);
    // The parameters of an effect: a menu from 0, a color.
    let clips = || sequence(&t, "Effects").video.iter().flat_map(|v| &v.clips);
    let effect = |name: &str| {
        let e = clips().flat_map(|c| &c.effects);
        e.into_iter().find(|e| e.match_name == name).unwrap()
    };
    let noise = effect("AE.ADBE Fractal Noise");
    assert_eq!(noise.params[1].param.value, Some(Value::Choice(2)));
    let fill = effect("AE.ADBE Fill");
    let Some(Value::Color(c)) = fill.params[1].param.value else {
        panic!("not a color");
    };
    assert_eq!(c, [1.0, 0.0, 0.0, 1.0]);
}

#[test]
fn transitions_with_a_clip_on_each_side_or_one() {
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        let b = p.media("b.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(b, 2.0, 4.0, 0.5),
            Item::transition(
                "AE.ADBE Cross Dissolve New",
                "Cross Dissolve",
                1.5,
                2.5,
                true,
                true,
            ),
            Item::transition("ADBE Dip To Black", "Dip to Black", 3.5, 4.0, true, false),
            Item::transition("ADBE Push", "Push", 0.0, 0.5, false, true),
        ]);
    });
    let t = read_bytes(xml.as_bytes()).unwrap();
    let kinds: Vec<_> = (t.sequences[0].video[0].transitions.iter())
        .map(|t| {
            (
                t.kind,
                t.start.as_seconds(),
                t.end.as_seconds(),
                t.outgoing,
                t.incoming,
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (TransitionKind::Other, 0.0, 0.5, false, true),
            (TransitionKind::CrossDissolve, 1.5, 2.5, true, true),
            (TransitionKind::DipToBlack, 3.5, 4.0, true, false),
        ]
    );
}

#[test]
fn time_remapping_and_other_settings_of_clips() {
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 3.0, 0.0)
                .remap(&[(0.0, 0.0, 6), (1.0, 1.0, 7), (2.0, 2.5, 8), (3.0, 4.5, 6)])
                .shown("<TimeInterpolationType>2</TimeInterpolationType>"),
            Item::clip(a, 3.0, 4.0, 0.0).scaled_to_frame().muted(),
        ]);
    });
    let t = read_bytes(xml.as_bytes()).unwrap();
    let [first, second] = &t.sequences[0].video[0].clips[..] else {
        panic!();
    };
    let keys: Vec<_> = (first.remap.iter())
        .map(|k| (k.time.as_seconds(), k.source.as_seconds(), k.ramp))
        .collect();
    assert_eq!(
        keys,
        [
            (0.0, 0.0, false),
            (1.0, 1.0, true),
            (2.0, 2.5, false),
            (3.0, 4.5, false)
        ]
    );
    assert_eq!(first.frame_blending, FrameBlending::OpticalFlow);
    assert!(second.scale_to_frame && !second.enabled);
}

/// The last effect in the file is the first to apply (After Effects writes
/// Invert, Tint, Gaussian Blur the other way round).
#[test]
fn effects_are_in_the_order_they_apply() {
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[Item::clip(a, 0.0, 1.0, 0.0)
            .effect("AE.ADBE Gaussian Blur 2", &[])
            .effect("AE.ADBE Tint", &[])
            .effect("AE.ADBE Invert", &[])]);
    });
    let t = read_bytes(xml.as_bytes()).unwrap();
    let effects = &t.sequences[0].video[0].clips[0].effects;
    let names: Vec<_> = effects.iter().map(|e| e.match_name.as_str()).collect();
    assert_eq!(
        names,
        ["AE.ADBE Invert", "AE.ADBE Tint", "AE.ADBE Gaussian Blur 2"]
    );
}

#[test]
fn a_comp_of_an_after_effects_project() {
    let xml = project(|p| {
        let comp = p.ae_comp("C:/work/title.aep", "Comp 1", 0x1234);
        p.video(&[Item::clip(comp, 0.0, 2.0, 1.0)]);
    });
    let t = read_bytes(xml.as_bytes()).unwrap();
    let s = &t.sources[0];
    assert_eq!(s.path.as_deref(), Some("C:/work/title.aep"));
    let comp = SourceKind::AeComp {
        comp: "Comp 1".into(),
        id: 0x1234,
    };
    assert_eq!(s.kind, comp);
}

#[test]
fn damaged_files_are_errors() {
    assert!(prproj::is_prproj(MAIN));
    for len in [
        0,
        1,
        2,
        10,
        60,
        500,
        MAIN.len() / 2,
        MAIN.len() - 9,
        MAIN.len() - 1,
    ] {
        assert!(read_bytes(&MAIN[..len]).is_err(), "the first {len} bytes");
    }
    // Every element cut off, and every reference to something that is not
    // there or to itself: read, or an error, but no crash.
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[Item::clip(a, 0.0, 2.0, 0.0)]);
    });
    for at in (0..xml.len()).step_by(97) {
        let _ = read_bytes(&xml.as_bytes()[..at]);
    }
    for id in 0..40 {
        for to in ["1", "7", "999"] {
            let broken = xml.replace(&format!("Ref=\"{id}\""), &format!("Ref=\"{to}\""));
            let _ = read_bytes(broken.as_bytes());
        }
    }
    let none = "<PremiereData Version=\"3\"></PremiereData>";
    assert!(matches!(
        read_bytes(none.as_bytes()),
        Err(Error::NoSequence)
    ));
    assert!(read_bytes(b"<svg></svg>").is_err());
}

#[test]
fn a_sequence_in_itself_does_not_end_it() {
    let xml = project(|p| {
        let own = p.this_sequence();
        p.video(&[Item::clip(own, 0.0, 2.0, 0.0)]);
    });
    let t = read_bytes(xml.as_bytes()).unwrap();
    let doc = bae_interop_edit::to_comps(&t, "x.prproj".as_ref(), &Default::default(), &|_| None);
    assert_eq!(doc.root("comps").unwrap().children.len(), 1);
}

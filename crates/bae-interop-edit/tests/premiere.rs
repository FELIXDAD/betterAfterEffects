//! What Premiere 26.0.2 itself saved and exported of the sequence that
//! `examples/premiere_check.rs` makes, after a script gave it transitions and
//! effects (`bridges/pr/check`). The frames it rendered of it are what the
//! times here were settled with. The footage's folder is written as
//! `D:\footage`.

use bae_interop_edit::read_bytes;
use bae_interop_edit::timeline::{Clip, Timeline, TransitionKind};

const PROJECT: &[u8] = include_bytes!("data/premiere_check.prproj");
const XML: &[u8] = include_bytes!("data/premiere_check.xml");

/// Start, end and the first moment of the source it shows, in frames, and its
/// speed (backwards: negative).
fn places(clips: &[Clip]) -> Vec<[f64; 4]> {
    let frame = |t: bae_model::Time| (t.as_seconds() * 25.0).round();
    let place = |c: &Clip| {
        let speed = if c.reverse { -c.speed } else { c.speed };
        [frame(c.start), frame(c.end), frame(c.source_in), speed]
    };
    clips.iter().map(place).collect()
}

const FIRST_TRACK: [[f64; 4]; 15] = [
    [0.0, 50.0, 25.0, 1.0],
    [50.0, 100.0, 25.0, 1.0],
    [100.0, 150.0, 50.0, 1.0],
    [150.0, 200.0, 25.0, 1.0],
    [250.0, 275.0, 25.0, 1.0],
    [275.0, 300.0, 25.0, 1.0],
    // In at 1 s, from the end of the four seconds there are.
    [300.0, 325.0, 50.0, -1.0],
    [325.0, 350.0, 25.0, -2.0],
    [350.0, 400.0, 25.0, 0.5],
    [450.0, 500.0, 25.0, 1.0],
    [500.0, 525.0, 25.0, 1.0],
    [525.0, 550.0, 25.0, 1.0],
    [550.0, 575.0, 25.0, 1.0],
    [575.0, 600.0, 25.0, 1.0],
    [600.0, 625.0, 25.0, 1.0],
];

fn kinds(t: &Timeline) -> Vec<TransitionKind> {
    let s = &t.sequences[0];
    let all = s.tracks().flat_map(|t| &t.transitions);
    all.map(|x| x.kind).collect()
}

#[test]
fn a_project_premiere_saved() {
    let t = read_bytes(PROJECT).unwrap();
    let s = &t.sequences[0];
    assert_eq!((s.name.as_str(), s.size), ("Check", (1920, 1080)));
    assert_eq!(places(&s.video[0].clips), FIRST_TRACK);
    // Half as fast: the keys are where the picture is all the same.
    let slow = &s.video[0].clips[8].opacity.keys;
    let keys: Vec<_> = slow.iter().map(|k| k.time.as_seconds()).collect();
    assert_eq!(keys, [1.0, 2.0]);
    use TransitionKind::*;
    let wanted = [
        CrossDissolve,
        // "Legacy".
        CrossDissolve,
        DipToBlack,
        DipToWhite,
        CrossDissolve,
        ConstantPower,
        ConstantGain,
        ExponentialFade,
    ];
    assert_eq!(kinds(&t), wanted);
    let effects: Vec<_> = s.video[0].clips.iter().flat_map(|c| &c.effects).collect();
    let names: Vec<_> = effects.iter().map(|e| e.match_name.as_str()).collect();
    assert!(names.contains(&"AE.ADBE AECrop"), "{names:?}");
}

#[test]
fn the_same_as_final_cut_pro_xml() {
    let t = read_bytes(XML).unwrap();
    let s = &t.sequences[0];
    // (Cuts under a transition are said by the transition.)
    assert_eq!(places(&s.video[0].clips), FIRST_TRACK);
    assert_eq!(kinds(&t).len(), 8);
}

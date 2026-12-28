//! Items put on a sequence by themselves.

mod common;

use common::{SEQUENCE, clip, picture, project, read, run, s};
use serde_json::{Value as Json, json};

fn automate(more: Json) -> (Vec<String>, usize) {
    let mut stage = project();
    let mut params = json!({
        "sequence": SEQUENCE, "at": s(1.0), "video": clip("v1"), "audio": clip("a1"),
        "items": [
            {"source": "/film", "source_in": s(0.0), "source_out": s(4.0)},
            {"source": "/film", "source_in": s(5.0), "source_out": s(9.0)},
            {"source": "/still"},
        ],
    });
    let more = more.as_object().unwrap().clone();
    params.as_object_mut().unwrap().extend(more);
    run(&mut stage, "clip.automate", params);
    let t = read(&stage);
    let fades = t.clips().filter(|(_, c)| c.transition_in.is_some());
    (picture(&t), fades.count())
}

#[test]
fn one_behind_the_other() {
    let (there, fades) = automate(json!({ "still": s(2.0) }));
    assert_eq!(there, ["v1: 1-5@0 5-9@5 9-11@0", "a1: 1-5@0 5-9@5"]);
    assert_eq!(fades, 0);
}

/// Of each of the two that meet a second is kept for the transition.
#[test]
fn with_transitions_over_the_cuts() {
    let (there, fades) = automate(json!({
        "still": s(2.0), "overlap": s(2.0), "video_transition": "AE_Impact_Dissolve",
        "audio_transition": "Constant Power",
    }));
    assert_eq!(there, ["v1: 1-4@0 4-6@6 6-8@0", "a1: 1-4@0 4-6@6"]);
    assert_eq!(fades, 3);
}

#[test]
fn at_markers() {
    let (there, _) = automate(json!({ "times": [s(2.0), s(5.0)] }));
    assert_eq!(there, ["v1: 2-5@0 5-9@5", "a1: 2-5@0 5-9@5"]);
}

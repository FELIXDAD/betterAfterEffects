//! Transitions: put on the ends of clips, changed, and taken off again.

mod common;

use bae_edit::query::Transition;
use bae_model::{AuthorId, Stage, Time, Value};
use common::{SEQUENCE, clip, edit, p, place, project, read, run, s, set, try_run};
use serde_json::{Value as Json, json};

/// Clips on V1, each showing its ten seconds of film from the first on.
fn film(at: &[(f64, f64)]) -> Stage {
    let mut stage = project();
    edit(&mut stage, |tx| {
        for (i, (from, to)) in at.iter().enumerate() {
            let name = format!("v1/v1_{i}");
            place(tx, &name, *from, *to);
            set(tx, &clip(&name), "source", Value::PrimRef(p("/film")));
        }
    });
    stage
}

fn add(ends: &[(usize, &str)], more: Json) -> Json {
    let end =
        |(i, edge): &(usize, &str)| json!({"clip": clip(&format!("v1/v1_{i}")), "edge": edge});
    let mut params = json!({
        "ends": ends.iter().map(end).collect::<Vec<_>>(),
        "match_name": "AE_Impact_Dissolve", "duration": s(1.0),
    });
    for (key, value) in more.as_object().unwrap() {
        params[key] = value.clone();
    }
    params
}

/// Of the clip with this number: how far before and after the cut, in frames, and whether both
/// clips are part of it.
fn there(stage: &Stage, i: usize, comes: bool) -> Option<(i64, i64, bool)> {
    let t = read(stage);
    let (_, c) = t.clip(&p(&clip(&format!("v1/v1_{i}")))).unwrap();
    let own: &Option<Transition> = if comes {
        &c.transition_in
    } else {
        &c.transition_out
    };
    let frames = |t: Time| (t.as_seconds() * 25.0).round() as i64;
    own.as_ref()
        .map(|t| (frames(t.before), frames(t.after), t.both))
}

#[test]
fn over_a_cut_it_is_one() {
    let mut stage = film(&[(0.0, 3.0), (3.0, 6.0)]);
    // From either side, and from both at once.
    for ends in [&[(0, "out")][..], &[(1, "in")], &[(0, "out"), (1, "in")]] {
        let done = run(&mut stage, "transition.add", add(ends, json!({})));
        let made = done["transitions"].as_array().unwrap();
        assert_eq!(made.len(), 1);
        // A second in the middle: twelve frames before, thirteen after.
        assert_eq!(there(&stage, 1, true), Some((12, 13, true)));
        assert_eq!(there(&stage, 0, false), None);
        let own = stage.prim(&p(made[0].as_str().unwrap())).unwrap();
        let name = own.value("match_name").and_then(Value::as_str);
        assert_eq!(name, Some("AE_Impact_Dissolve"));
    }
    for (align, is) in [("start", (0, 25, true)), ("end", (25, 0, true))] {
        run(
            &mut stage,
            "transition.add",
            add(&[(1, "in")], json!({"align": align})),
        );
        assert_eq!(there(&stage, 1, true), Some(is));
    }
    // What was there is another one now.
    let other = json!({"match_name": "ADBE Push", "values": {"param:0008": {"type": "float", "value": 2.0}}});
    run(&mut stage, "transition.add", add(&[(1, "in")], other));
    let own = read(&stage);
    let own = own
        .clip(&p(&clip("v1/v1_1")))
        .unwrap()
        .1
        .transition_in
        .clone()
        .unwrap();
    assert_eq!(own.match_name, "ADBE Push");
    let view = stage.prim(&own.path).unwrap();
    assert_eq!(view.value("param:0008"), Some(&Value::Float(2.0)));
}

#[test]
fn at_an_end_it_is_of_that_clip() {
    let mut stage = film(&[(0.0, 3.0), (4.0, 6.0)]);
    run(
        &mut stage,
        "transition.add",
        add(&[(0, "in"), (0, "out"), (1, "in")], json!({})),
    );
    assert_eq!(there(&stage, 0, true), Some((0, 25, false)));
    assert_eq!(there(&stage, 0, false), Some((25, 0, false)));
    assert_eq!(there(&stage, 1, true), Some((0, 25, false)));
    // Asked for alone it is, though another clip follows.
    let mut stage = film(&[(0.0, 3.0), (3.0, 6.0)]);
    run(
        &mut stage,
        "transition.add",
        add(&[(0, "out")], json!({"own": true})),
    );
    assert_eq!(there(&stage, 0, false), Some((25, 0, false)));
    assert_eq!(there(&stage, 1, true), None);
    // One over the cut takes its place.
    run(&mut stage, "transition.add", add(&[(0, "out")], json!({})));
    assert_eq!(there(&stage, 0, false), None);
    assert_eq!(there(&stage, 1, true), Some((12, 13, true)));
}

/// PR-TIMELINE-058, 059 and 063: a new one gives way to the one that is there, and leaves a frame
/// between them where it is not gone from that clip altogether.
#[test]
fn a_new_one_gives_way() {
    for (long, first, second) in [
        (20.0, (12, 13, true), (6, 13, true)),
        (10.0, (12, 10, true), (0, 13, true)),
    ] {
        let end = 3.0 + long / 25.0;
        let mut stage = film(&[(0.0, 3.0), (3.0, end), (end, 6.0)]);
        run(&mut stage, "transition.add", add(&[(1, "in")], json!({})));
        run(&mut stage, "transition.add", add(&[(2, "in")], json!({})));
        assert_eq!(there(&stage, 1, true), Some(first), "{long}");
        assert_eq!(there(&stage, 2, true), Some(second), "{long}");
    }
}

/// The second clip has a second of its film before it begins, the first six after it ends.
#[test]
fn where_there_is_no_more_of_the_source() {
    let mut stage = film(&[(0.0, 3.0), (3.0, 6.0)]);
    let long = |short: &str| json!({"duration": s(2.0), "align": "end", "when_short": short});
    run(
        &mut stage,
        "transition.add",
        add(&[(1, "in")], long("repeat")),
    );
    assert_eq!(there(&stage, 1, true), Some((50, 0, true)));
    run(
        &mut stage,
        "transition.add",
        add(&[(1, "in")], long("shorten")),
    );
    assert_eq!(there(&stage, 1, true), Some((25, 0, true)));
    // Never longer than the clips are, and two do not lie over each other.
    let mut stage = film(&[(0.0, 1.0), (1.0, 2.0)]);
    let long = json!({"duration": s(8.0)});
    run(&mut stage, "transition.add", add(&[(1, "in")], long));
    assert_eq!(there(&stage, 1, true), Some((25, 25, true)));
    let none = try_run(&mut stage, "transition.add", add(&[(1, "out")], json!({})));
    assert!(none.is_err());
}

#[test]
fn changed_and_taken_off() {
    let mut stage = film(&[(0.0, 3.0), (3.0, 6.0)]);
    let before = stage.revision();
    let done = run(&mut stage, "transition.add", add(&[(1, "in")], json!({})));
    let path = done["transitions"][0].clone();
    let set = |stage: &mut Stage, more: Json| {
        let mut params = json!({"transition": path});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        run(stage, "transition.set", params);
    };
    set(&mut stage, json!({"duration": s(0.4)}));
    assert_eq!(there(&stage, 1, true), Some((5, 5, true)));
    set(&mut stage, json!({"align": "start"}));
    assert_eq!(there(&stage, 1, true), Some((0, 10, true)));
    // Longer it still begins at the cut.
    set(
        &mut stage,
        json!({"duration": s(1.0), "reverse": true, "end_percent": 80.0}),
    );
    assert_eq!(there(&stage, 1, true), Some((0, 25, true)));
    let view = stage.prim(&p(path.as_str().unwrap())).unwrap();
    assert_eq!(view.value("reverse"), Some(&Value::Bool(true)));
    assert_eq!(view.value("end_percent"), Some(&Value::Float(80.0)));

    let author = AuthorId::new("user:test").unwrap();
    run(
        &mut stage,
        "transition.remove",
        json!({"transitions": [path]}),
    );
    assert_eq!(there(&stage, 1, true), None);
    assert!(stage.undo(&author).is_some());
    assert_eq!(there(&stage, 1, true), Some((0, 25, true)));
    assert_ne!(stage.revision(), before);
    let track = format!("{SEQUENCE}/v1");
    run(
        &mut stage,
        "track.set",
        json!({"track": track, "locked": true}),
    );
    assert!(
        try_run(
            &mut stage,
            "transition.remove",
            json!({"transitions": [path]})
        )
        .is_err()
    );
    assert!(try_run(&mut stage, "transition.add", add(&[(1, "in")], json!({}))).is_err());
    assert!(try_run(&mut stage, "transition.set", json!({"transition": "/film"})).is_err());
}

/// Both ends go, and as far as both have room: PR-TIMELINE-056, 057 and 063 to 065.
#[test]
fn an_end_is_pulled() {
    let frames = |n: i64| Time(s(1.0).0 / 25 * n);
    let grow = |stage: &mut Stage, i: usize, by: i64| {
        let transition = format!("{}/transition_in", clip(&format!("v1/v1_{i}")));
        let params = json!({"transition": transition, "grow": frames(by)});
        run(stage, "transition.set", params);
        there(stage, i, true).unwrap()
    };
    let mut stage = film(&[(0.0, 3.0), (3.0, 6.0)]);
    run(
        &mut stage,
        "transition.add",
        add(&[(1, "in")], json!({"when_short": "repeat"})),
    );
    assert_eq!(grow(&mut stage, 1, -5), (7, 8, true));
    assert_eq!(grow(&mut stage, 1, 10), (17, 18, true));
    // Two on a clip of twenty frames: the later one leaves a frame between them.
    for (pulled, comes) in [(1, (13, 14, true)), (2, (7, 14, true))] {
        let mut stage = film(&[(0.0, 3.0), (3.0, 3.8), (3.8, 7.0)]);
        for i in [1, 2] {
            run(&mut stage, "transition.add", add(&[(i, "in")], json!({})));
        }
        assert_eq!(there(&stage, 1, true), Some((12, 13, true)));
        assert_eq!(there(&stage, 2, true), Some((6, 13, true)));
        assert_eq!(grow(&mut stage, pulled, 8), comes);
    }
    // At the end of a clip alone there is one end, and a frame stays.
    let mut stage = film(&[(0.0, 3.0)]);
    run(&mut stage, "transition.add", add(&[(0, "out")], json!({})));
    let transition = format!("{}/transition_out", clip("v1/v1_0"));
    for (by, long) in [(-5, 20), (100, 75), (-100, 1)] {
        let params = json!({"transition": transition, "grow": frames(by)});
        run(&mut stage, "transition.set", params);
        assert_eq!(there(&stage, 0, false), Some((long, 0, false)));
    }
}

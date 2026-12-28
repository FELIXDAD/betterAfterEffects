//! A clip that goes at several speeds.

mod common;

use bae_edit::query::Clip;
use bae_model::{Stage, Time};
use common::{SEQUENCE, clip, picture, project, read, run, s, try_run};
use serde_json::{Value as Json, json};

/// `/film` from its first second to its ninth on V1 from the first second on, with its sound, and
/// a still behind it.
fn film() -> Stage {
    let mut stage = project();
    let film = json!({
        "source": "/film", "at": s(1.0), "source_in": s(1.0), "source_out": s(9.0),
        "video": clip("v1"), "audio": clip("a1"),
    });
    run(&mut stage, "clip.place", film);
    let still = json!({
        "source": "/still", "at": s(9.0), "source_in": s(0.0), "source_out": s(1.0),
        "video": clip("v1"),
    });
    run(&mut stage, "clip.place", still);
    stage
}

fn first(stage: &Stage, track: usize) -> Clip {
    read(stage).tracks[track].clips()[0].clone()
}

fn set(stage: &mut Stage, speeds: &[f64], points: Json) {
    let path = first(stage, 0).path;
    let params = json!({"clip": path, "speeds": speeds, "points": points});
    run(stage, "clip.set_ramp", params);
}

fn at_once(second: f64) -> Json {
    json!([{ "from": s(second), "to": s(second) }])
}

fn shows(stage: &Stage, seconds: &[f64]) -> Vec<f64> {
    let t = read(stage);
    let track = &t.tracks[0];
    let own = seconds.iter().map(|at| {
        let clip = track.clips().iter().find(|c| c.place.contains(s(*at)));
        let shows = clip.unwrap().source_at(s(*at));
        (shows.as_seconds() * 1e3).round() / 1e3
    });
    own.collect()
}

#[test]
fn it_shows_the_same_part_in_less_time() {
    let mut stage = film();
    // Three seconds as they are, five four times as fast: on the nearest frame.
    set(&mut stage, &[100.0, 400.0], at_once(4.0));
    assert_eq!(picture(&read(&stage)), ["v1: 1-5.24@1 9-10@0", "a1: 1-9@1"]);
    assert_eq!(shows(&stage, &[1.0, 2.5, 4.0, 4.5]), [1.0, 2.5, 4.0, 6.0]);
    // By and by: two seconds of the source with 250 % between.
    let mut stage = film();
    let slowly = json!([{ "from": s(4.0), "to": s(6.0) }]);
    set(&mut stage, &[100.0, 400.0], slowly);
    // 3 + 0.8 + 0.75 seconds.
    assert_eq!(picture(&read(&stage))[0], "v1: 1-5.56@1 9-10@0");
    assert_eq!(shows(&stage, &[4.0, 4.8, 5.0]), [4.0, 6.0, 6.8]);
    // With two points; slower than it was it ends where the next one begins.
    let mut stage = film();
    let two = json!([{ "from": s(2.0), "to": s(2.0) }, { "from": s(3.0), "to": s(3.0) }]);
    set(&mut stage, &[100.0, 10.0, 100.0], two);
    assert_eq!(picture(&read(&stage))[0], "v1: 1-9@1 9-10@0");
    assert_eq!(shows(&stage, &[2.0, 7.0]), [2.0, 2.5]);
}

/// One speed is a clip as any other, with the part of its source it had.
#[test]
fn without_points_it_is_a_speed() {
    let mut stage = film();
    set(&mut stage, &[100.0, 400.0], at_once(5.0));
    assert!(first(&stage, 0).remapped);
    set(&mut stage, &[200.0], json!([]));
    let clip = first(&stage, 0);
    assert!(!clip.remapped && clip.course.is_none());
    assert_eq!(clip.place.speed, 200.0);
    assert_eq!(picture(&read(&stage))[0], "v1: 1-5@1 9-10@0");
    let view = stage.prim(&clip.path).unwrap();
    assert!(view.attr("time:remap").is_none());
}

/// Cut in two both go on as they did, and come together again.
#[test]
fn it_can_be_cut_and_trimmed() {
    let mut stage = film();
    let slowly = json!([{ "from": s(3.0), "to": s(7.0) }]);
    set(&mut stage, &[100.0, 300.0], slowly);
    let times: Vec<f64> = (0..20).map(|n| 1.0 + f64::from(n) * 0.2).collect();
    let before = shows(&stage, &times);
    let cut = json!({"sequence": SEQUENCE, "at": s(3.0), "tracks": [clip("v1")], "linked": false});
    run(&mut stage, "clip.razor", cut);
    assert_eq!(read(&stage).tracks[0].clips().len(), 3);
    assert_eq!(shows(&stage, &times), before);
    let t = read(&stage);
    let clips = t.tracks[0].clips();
    assert!(bae_edit::Timeline::goes_through(&clips[0], &clips[1]));
    // Longer than its source is it cannot get: the last second goes by in a third.
    let end = json!([{ "clip": clips[1].path, "edge": "out" }]);
    let params = json!({"ends": end, "by": s(20.0), "linked": false});
    let was = clips[1].place.end();
    run(&mut stage, "clip.trim", params);
    let now = read(&stage).tracks[0].clips()[1].place.end();
    let more = (now - was).as_seconds();
    assert!((0.28..=0.36).contains(&more), "{more}");
}

#[test]
fn what_has_no_way_is_refused() {
    let mut stage = film();
    let mut refused = |clip: String, speeds: Json, points: Json| {
        let params = json!({"clip": clip, "speeds": speeds, "points": points});
        assert!(try_run(&mut stage, "clip.set_ramp", params).is_err());
    };
    let t = read(&film());
    let path = |track: usize, i: usize| t.tracks[track].clips()[i].path.to_string();
    // The sound, the still; a speed of nothing, one too few, a point that is not there.
    refused(path(2, 0), json!([100.0, 50.0]), at_once(4.0));
    refused(path(0, 1), json!([100.0, 50.0]), at_once(0.5));
    refused(path(0, 0), json!([100.0, 0.0]), at_once(4.0));
    refused(path(0, 0), json!([100.0]), at_once(4.0));
    refused(path(0, 0), json!([100.0, 50.0]), at_once(12.0));
    assert_eq!(first(&stage, 0).place.duration(), Time(s(8.0).0));
}

//! Subclips: parts of footage as items of their own.

mod common;

use bae_edit::query;
use bae_model::{Stage, Value};
use common::{clip, p, picture, project, read, run, s, try_run};
use serde_json::json;

fn put(stage: &mut Stage, source: &str, at: f64) -> String {
    let params = json!({"source": source, "at": s(at), "video": clip("v1"), "audio": clip("a1")});
    let clips = run(stage, "clip.place", params);
    clips["clips"][0].as_str().unwrap().to_owned()
}

fn part(stage: &mut Stage, source: &str, from: f64, to: f64, restrict: bool) -> String {
    let params = json!({
        "source": source, "from": s(from), "to": s(to), "name": "Part", "restrict": restrict,
    });
    let made = run(stage, "subclip.create", params);
    made["item"].as_str().unwrap().to_owned()
}

fn longer(stage: &mut Stage, clip: &str, edge: &str, by: f64) {
    let ends = json!([{"clip": clip, "edge": edge}]);
    run(stage, "clip.trim", json!({"ends": ends, "by": s(by)}));
}

#[test]
fn a_part_is_what_a_clip_of_it_shows() {
    let mut stage = project();
    let own = part(&mut stage, "/film", 2.0, 6.0, true);
    let source = query::source(&stage, &p(&own)).unwrap();
    assert_eq!(source.part, Some((s(2.0), s(6.0))));
    assert_eq!((source.duration, source.sound), (Some(s(10.0)), true));
    let made = put(&mut stage, &own, 1.0);
    assert_eq!(picture(&read(&stage)), ["v1: 1-5@2", "a1: 1-5@2"]);
    // It has nothing beyond that.
    longer(&mut stage, &made, "out", 2.0);
    longer(&mut stage, &made, "in", -1.0);
    assert_eq!(picture(&read(&stage))[0], "v1: 1-5@2");
    longer(&mut stage, &made, "out", -1.0);
    longer(&mut stage, &made, "out", 3.0);
    assert_eq!(picture(&read(&stage))[0], "v1: 1-5@2");

    // Where nobody wants that the footage goes on.
    run(
        &mut stage,
        "subclip.edit",
        json!({"item": own, "restrict": false}),
    );
    longer(&mut stage, &made, "out", 2.0);
    longer(&mut stage, &made, "in", -1.0);
    assert_eq!(picture(&read(&stage))[0], "v1: 0-7@1");
}

#[test]
fn what_is_put_in_stays_within_it() {
    let mut stage = project();
    let own = part(&mut stage, "/film", 2.0, 6.0, true);
    let place = |stage: &mut Stage, more: serde_json::Value| {
        let mut params = json!({"source": own, "at": s(0.0), "video": clip("v1")});
        let more = more.as_object().unwrap().clone();
        params.as_object_mut().unwrap().extend(more);
        run(stage, "clip.place", params);
        picture(&read(stage)).remove(0)
    };
    let ends = json!({"source_in": s(1.0), "source_out": s(9.0)});
    assert_eq!(place(&mut stage, ends), "v1: 0-4@2");
    // Two seconds of a sequence, from where the part begins.
    let there = json!({"at": s(6.0), "until": s(8.0)});
    assert_eq!(place(&mut stage, there), "v1: 0-4@2 6-8@2");
}

#[test]
fn another_part_or_all_of_it() {
    let mut stage = project();
    let own = part(&mut stage, "/film", 2.0, 6.0, true);
    // A part of a part is one of the footage.
    let inner = part(&mut stage, &own, 3.0, 4.0, true);
    assert_ne!(inner, own);
    assert_eq!(query::whole(&stage, &p(&inner)), p("/film"));

    put(&mut stage, &own, 0.0);
    let to = |stage: &mut Stage, from: f64, to: f64| {
        let params = json!({"item": own, "from": s(from), "to": s(to)});
        try_run(stage, "subclip.edit", params)
    };
    assert!(to(&mut stage, 3.0, 6.0).is_err());
    assert!(to(&mut stage, 7.0, 7.0).is_err());
    to(&mut stage, 1.0, 20.0).unwrap();
    let source = query::source(&stage, &p(&own)).unwrap();
    assert_eq!(source.part, Some((s(1.0), s(10.0))));
    assert_eq!(picture(&read(&stage))[0], "v1: 0-4@2");

    let all = json!({"item": own, "to_source": true});
    run(&mut stage, "subclip.edit", all);
    let source = query::source(&stage, &p(&own)).unwrap();
    assert_eq!((source.part, source.duration), (None, Some(s(10.0))));
    let view = stage.prim(&p(&own)).unwrap();
    assert_eq!(view.value("name").and_then(Value::as_str), Some("Part"));
    assert_eq!(picture(&read(&stage))[0], "v1: 0-4@2");
}

#[test]
fn no_part_of_what_has_no_length() {
    let mut stage = project();
    assert!(try_run(&mut stage, "subclip.create", json!({"source": "/still"})).is_err());
    let comp = run(
        &mut stage,
        "subclip.create",
        json!({"source": "/comp", "to": s(3.0)}),
    );
    let item = p(comp["item"].as_str().unwrap());
    assert_eq!(
        query::source(&stage, &item).unwrap().part,
        Some((s(0.0), s(3.0)))
    );
}

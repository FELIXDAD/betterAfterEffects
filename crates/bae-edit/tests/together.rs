//! Two people cut the same sequence at the same time: every line of the table
//! in `docs/spec/pr/edit-model.md`, 12. Whoever's edits arrive first, all have
//! the same in the end, down to the order of the clips on a track.

mod common;

use bae_edit::Timeline;
use bae_model::{Op, PrimType, Stage, Sublayer, SublayerId, Time, Value};
use common::{SEQUENCE, clip, create, edit, names, p, picture, place, project, read, run, s, set};
use serde_json::json;

/// V1: a 0–4, b 4–8, c 8–12, each showing its source from 1 s on.
fn base() -> Stage {
    let mut stage = project();
    edit(&mut stage, |tx| {
        for (i, name) in ["a", "b", "c"].iter().enumerate() {
            let from = 4.0 * i as f64;
            place(tx, &format!("v1/{name}"), from, from + 4.0);
            set(
                tx,
                &clip(&format!("v1/{name}")),
                "source",
                Value::PrimRef(p("/film")),
            );
        }
    });
    stage
}

/// The same project on another computer.
fn copy(stage: &Stage) -> Stage {
    let root = SublayerId::root();
    let bytes = stage.sublayer(&root).unwrap().export_snapshot().unwrap();
    let mut stage =
        Stage::from_sublayers(vec![Sublayer::from_snapshot(root, &bytes).unwrap()]).unwrap();
    stage.set_names_apart(true);
    stage
}

/// Both do something to a copy of `base`; the sequence once everybody has both.
fn both(base: &Stage, one: impl Fn(&mut Stage), other: impl Fn(&mut Stage)) -> (Stage, Timeline) {
    let root = SublayerId::root();
    let start = base.sublayer(&root).unwrap().version();
    let (mut a, mut b) = (copy(base), copy(base));
    one(&mut a);
    other(&mut b);
    let new = |stage: &Stage| {
        stage
            .sublayer(&root)
            .unwrap()
            .export_updates(&start)
            .unwrap()
    };
    let (from_a, from_b) = (new(&a), new(&b));
    // The two, one who gets them in this order, and one in the other.
    let (mut c, mut d) = (copy(base), copy(base));
    a.import_updates(&root, &from_b).unwrap();
    b.import_updates(&root, &from_a).unwrap();
    c.import_updates(&root, &from_a).unwrap();
    c.import_updates(&root, &from_b).unwrap();
    d.import_updates(&root, &from_b).unwrap();
    d.import_updates(&root, &from_a).unwrap();
    let wanted = read(&a);
    for stage in [&b, &c, &d] {
        assert_eq!(read(stage), wanted);
        let order = |s: &Stage| s.children(&p(&clip("v1")));
        assert_eq!(order(stage), order(&a));
    }
    (a, wanted)
}

fn cut(id: &'static str, params: serde_json::Value) -> impl Fn(&mut Stage) {
    move |stage| {
        run(stage, id, params.clone());
    }
}

fn trim(name: &str, edge: &str, by: f64) -> impl Fn(&mut Stage) {
    let ends = json!([{"clip": clip(&format!("v1/{name}")), "edge": edge}]);
    cut("clip.trim", json!({"ends": ends, "by": s(by)}))
}

fn shift(name: &str, by: f64) -> impl Fn(&mut Stage) {
    cut(
        "clip.move",
        json!({"clips": [clip(&format!("v1/{name}"))], "by": s(by)}),
    )
}

fn slip(name: &str, by: f64) -> impl Fn(&mut Stage) {
    cut(
        "clip.slip",
        json!({"clips": [clip(&format!("v1/{name}"))], "by": s(by)}),
    )
}

fn ripple_delete(name: &str) -> impl Fn(&mut Stage) {
    cut(
        "clip.delete",
        json!({"clips": [clip(&format!("v1/{name}"))], "ripple": true}),
    )
}

#[test]
fn different_things_done_to_one_clip_are_both_done() {
    let base = base();
    let v1 = |(_, t): (Stage, Timeline)| picture(&t)[0].clone();
    // What follows a deleted clip moves up while one of it is trimmed.
    let both_did = both(&base, ripple_delete("a"), trim("c", "in", 1.0));
    assert_eq!(v1(both_did), "v1: 0-4@1 5-8@2");
    let both_did = both(&base, shift("c", 2.0), trim("c", "in", 1.0));
    assert_eq!(v1(both_did), "v1: 0-4@1 4-8@1 11-14@2");
    let both_did = both(&base, shift("c", 2.0), trim("c", "out", -1.0));
    assert_eq!(v1(both_did), "v1: 0-4@1 4-8@1 10-13@1");
    let both_did = both(&base, trim("b", "in", 1.0), trim("b", "out", -1.0));
    assert_eq!(v1(both_did), "v1: 0-4@1 5-7@2 8-12@1");
    let both_did = both(&base, slip("b", 3.0), trim("b", "in", 1.0));
    assert_eq!(v1(both_did), "v1: 0-4@1 5-8@5 8-12@1");
    let both_did = both(&base, slip("c", 3.0), ripple_delete("a"));
    assert_eq!(v1(both_did), "v1: 0-4@1 4-8@4");
}

/// Keyframes are in source time: however the clip is cut meanwhile, they stay
/// on what they were set on.
#[test]
fn effects_and_cuts() {
    let base = base();
    let opacity = |stage: &mut Stage| {
        edit(stage, |tx| {
            let path = p(&clip("v1/c"));
            for (at, value) in [(2.0, 0.0), (3.0, 100.0)] {
                let key = bae_model::Keyframe::linear(Value::Float(value));
                let (path, attr) = (path.clone(), "transform:opacity".to_owned());
                tx.apply(Op::SetKeyframe {
                    path,
                    attr,
                    time: s(at),
                    keyframe: key,
                })
                .unwrap();
            }
        });
    };
    let (stage, t) = both(&base, opacity, |stage| {
        ripple_delete("a")(stage);
        trim("c", "in", 1.0)(stage);
        slip("c", 0.5)(stage);
    });
    assert_eq!(picture(&t), ["v1: 0-4@1 5-8@2.5"]);
    let path = p(&clip("v1/c"));
    let view = stage.prim(&path).unwrap();
    let keys: Vec<Time> = view
        .attr("transform:opacity")
        .unwrap()
        .keyframes
        .keys()
        .copied()
        .collect();
    assert_eq!(keys, [s(2.0), s(3.0)]);
}

#[test]
fn the_same_thing_done_twice_is_done_once() {
    let base = base();
    let (_, t) = both(&base, shift("c", 2.0), shift("c", 5.0));
    let one = ["v1: 0-4@1 4-8@1 10-14@1", "v1: 0-4@1 4-8@1 13-17@1"];
    assert!(one.contains(&picture(&t)[0].as_str()), "{:?}", picture(&t));
    let (_, t) = both(&base, trim("b", "out", -1.0), trim("b", "out", -2.0));
    let one = ["v1: 0-4@1 4-7@1 8-12@1", "v1: 0-4@1 4-6@1 8-12@1"];
    assert!(one.contains(&picture(&t)[0].as_str()), "{:?}", picture(&t));
    // What one deleted is gone, whatever the other did to it.
    let gone = cut("clip.delete", json!({"clips": [clip("v1/b")]}));
    let (_, t) = both(&base, gone, trim("b", "out", -2.0));
    assert_eq!(picture(&t), ["v1: 0-4@1 8-12@1"]);
}

/// Two ripple edits: everything behind them moves with one of the two, and
/// stays together.
#[test]
fn two_ripples() {
    let mut base = base();
    edit(&mut base, |tx| {
        for i in 0..40 {
            let at = 12.0 + f64::from(i);
            place(tx, &format!("v1/m{i}"), at, at + 1.0);
            place(tx, &format!("a1/m{i}"), at, at + 1.0);
        }
    });
    let shorter = |name: &str, by: f64| {
        let ends = json!([{"clip": clip(&format!("v1/{name}")), "edge": "out"}]);
        cut(
            "clip.trim",
            json!({"ends": ends, "by": s(by), "mode": "ripple"}),
        )
    };
    let (_, t) = both(&base, shorter("a", -1.0), shorter("b", -2.0));
    let all = picture(&t);
    // One second or two, for all of them alike.
    let from = |by: f64| -> String {
        let at = |i: i32| 12.0 + f64::from(i) - by;
        (0..40)
            .map(|i| format!(" {}-{}@1", at(i), at(i) + 1.0))
            .collect()
    };
    let one = [1.0, 2.0].map(from);
    let same = one
        .iter()
        .filter(|m| all[0].ends_with(*m) && all[1].ends_with(*m))
        .count();
    assert_eq!(same, 1, "{all:?}");
}

/// Cut in two places at once there are two of the later part, in the same
/// place with the same picture: nobody sees a difference.
#[test]
fn cut_in_two_places() {
    let base = base();
    let razor = |at: f64| cut("clip.razor", json!({"sequence": SEQUENCE, "at": s(at)}));
    let (mut stage, t) = both(&base, razor(5.0), razor(6.0));
    let before = read(&base);
    let shows = |t: &Timeline, n: i64| {
        let time = Time(n * Time::FLICKS_PER_SECOND / 25);
        let frame = t.frame_at(time);
        frame
            .video
            .iter()
            .map(|i| (i.clip.source.clone(), i.clip_time))
            .collect::<Vec<_>>()
    };
    for n in 0..300 {
        assert_eq!(shows(&t, n), shows(&before, n), "frame {n}");
    }
    run(
        &mut stage,
        "clip.resolve_overlaps",
        json!({"sequence": SEQUENCE}),
    );
    let after = read(&stage);
    for n in 0..300 {
        assert_eq!(shows(&after, n), shows(&before, n), "frame {n}");
    }
    let ends: Vec<_> = after.tracks[0]
        .clips()
        .windows(2)
        .map(|w| w[0].place.end() <= w[1].place.start())
        .collect();
    assert!(ends.iter().all(|e| *e), "{:?}", picture(&after));
}

/// Both put something on the same place. Which one is above nobody can say
/// before, but it is the same one everywhere ([`both`] looks at that), and
/// stays above when it is put in order.
#[test]
fn both_on_one_place() {
    let base = base();
    let put = |at: f64, long: f64| {
        let params =
            json!({"source": "/still", "at": s(at), "source_out": s(long), "video": clip("v2")});
        cut("clip.place", params)
    };
    for _ in 0..8 {
        let (mut stage, t) = both(&base, put(2.0, 6.0), put(4.0, 1.0));
        assert_eq!(names(&t, "v2").len(), 2);
        let shown = |t: &Timeline| -> Vec<Time> {
            let at = (0..12).map(|n| t.frame_at(s(f64::from(n))));
            at.filter_map(|f| Some(f.video.iter().find(|i| i.track == 1)?.clip_time))
                .collect()
        };
        let before = shown(&t);
        assert_eq!(
            run(
                &mut stage,
                "clip.resolve_overlaps",
                json!({"sequence": SEQUENCE})
            )["tracks"],
            1
        );
        assert_eq!(shown(&read(&stage)), before);
        let again = run(
            &mut stage,
            "clip.resolve_overlaps",
            json!({"sequence": SEQUENCE}),
        );
        assert_eq!(again["tracks"], 0);
    }
}

/// Two transitions on one cut, one of each clip.
#[test]
fn a_transition_each() {
    let base = base();
    let add = |at: &'static str, own: bool| {
        move |stage: &mut Stage| {
            edit(stage, |tx| {
                let sides = Value::Enum(if own { "own" } else { "both" }.into());
                let long = Value::Time(s(0.5));
                let attrs = [("sides", sides), ("before", long.clone()), ("after", long)];
                create(tx, &clip(at), PrimType::TRANSITION, &attrs);
            });
        }
    };
    let (_, t) = both(
        &base,
        add("v1/a/transition_out", true),
        add("v1/b/transition_in", false),
    );
    // The one that is of both clips.
    for at in [3.6, 4.2] {
        let frame = t.frame_at(s(at));
        let mix = frame.video[0].mix.unwrap();
        assert!(mix.comes && mix.other.is_some());
    }
}

/// What an agent or another person writes is in a sublayer of its own: transitions there show,
/// and new tracks go where they would go in the first one.
#[test]
fn edits_in_a_sublayer_of_their_own() {
    let mut stage = base();
    let own = SublayerId::new("agent/one").unwrap();
    stage.create_sublayer(own.clone(), 0).unwrap();
    stage.set_edit_target(&own).unwrap();
    let ends = json!([{"clip": clip("v1/b"), "edge": "in"}]);
    let how = json!({"ends": ends, "match_name": "AE_Impact_Dissolve", "duration": s(1.0)});
    run(&mut stage, "transition.add", how);
    let t = read(&stage);
    let cut = &t.clip(&p(&clip("v1/b"))).unwrap().1;
    assert!(cut.transition_in.is_some());
    let mix = |at: f64| t.frame_at(s(at)).video[0].mix.is_some();
    assert_eq!([2.0, 3.8, 4.2, 6.0].map(mix), [false, true, true, false]);
    let how = json!({"sequence": SEQUENCE, "kind": "video", "after": 1});
    run(&mut stage, "track.add", how);
    let kinds: Vec<_> = read(&stage)
        .tracks
        .iter()
        .map(|t| (t.info.kind, t.info.number))
        .collect();
    let (v, a) = (
        bae_edit::query::TrackKind::Video,
        bae_edit::query::TrackKind::Audio,
    );
    assert_eq!(kinds, [(v, 1), (v, 2), (v, 3), (a, 1), (a, 2)]);
    let order = stage.children(&p(SEQUENCE));
    assert_eq!(order[0], p(&clip("v1")));
    assert_eq!(order[2], p(&clip("v2")));

    // What the first sublayer has is cut, moved and taken away as well.
    let how = json!({"sequence": SEQUENCE, "at": s(10.0), "tracks": [clip("v1")]});
    run(&mut stage, "clip.razor", how);
    run(&mut stage, "clip.delete", json!({"clips": [clip("v1/a")]}));
    let t = read(&stage);
    let places = t.tracks[0]
        .clips()
        .iter()
        .map(|c| (c.place.start(), c.place.end()));
    let wanted = [(4.0, 8.0), (8.0, 10.0), (10.0, 12.0)].map(|(a, b)| (s(a), s(b)));
    assert_eq!(places.collect::<Vec<_>>(), wanted);
}

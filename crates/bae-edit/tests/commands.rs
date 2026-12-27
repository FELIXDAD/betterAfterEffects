//! What the commands do to a sequence. Every one is one undo step, and what
//! was worked out before ([`Plan::on`]) is what is there afterwards.

mod common;

use bae_edit::query::Hold;
use bae_edit::{Draft, Edge, Move, Retime, Timeline, Trim, Way};
use bae_model::{AttrSpec, AuthorId, Keyframe, Op, PrimType, Stage, Time, Value};
use common::{
    SEQUENCE, clip, create, edit, names, p, picture, place, project, read, run, s, set, transition,
    try_run,
};
use serde_json::json;

const FRAME: i64 = Time::FLICKS_PER_SECOND / 25;

/// Undo brings back what was there, redo what the command did.
fn undone(stage: &mut Stage, before: &Timeline) {
    let author = AuthorId::new("user:test").unwrap();
    let after = read(stage);
    assert!(stage.undo(&author).is_some());
    assert_eq!(picture(&read(stage)), picture(before));
    assert!(stage.redo(&author).is_some());
    assert_eq!(picture(&read(stage)), picture(&after));
}

/// Film clips, each showing its source from 1 s on, with their sound linked.
fn film(at: &[(f64, f64)]) -> Stage {
    let mut stage = project();
    for (i, (from, to)) in at.iter().enumerate() {
        edit(&mut stage, |tx| {
            for track in ["v1", "a1"] {
                let name = format!("{track}/{track}_{i}");
                place(tx, &name, *from, *to);
                set(tx, &clip(&name), "source", Value::PrimRef(p("/film")));
                set(tx, &clip(&name), "link", Value::String(format!("l{i}")));
            }
        });
    }
    stage
}

#[test]
fn a_new_sequence() {
    let mut stage = project();
    let made = run(
        &mut stage,
        "sequence.create",
        json!({"name": "My cut", "frame_rate": {"num": 30000, "den": 1001}, "video_tracks": 2, "audio_tracks": 1}),
    );
    assert_eq!(made["sequence"], "/sequences/My_cut");
    let t = Timeline::read(&stage, &p("/sequences/My_cut")).unwrap();
    assert_eq!(
        (t.sequence.name.as_str(), t.sequence.size),
        ("My cut", [1920, 1080])
    );
    let labels = |t: &Timeline| -> Vec<String> {
        let tracks = t
            .tracks
            .iter()
            .map(|t| format!("{}{}", t.info.kind.as_str(), t.info.number));
        tracks.collect()
    };
    assert_eq!(labels(&t), ["video1", "video2", "audio1"]);
    // Between V1 and V2, and above all.
    let v2 = t.tracks[1].info.path.clone();
    let add = json!({"sequence": "/sequences/My_cut", "kind": "video", "after": 1});
    run(&mut stage, "track.add", add);
    run(
        &mut stage,
        "track.add",
        json!({"sequence": "/sequences/My_cut", "kind": "video"}),
    );
    run(
        &mut stage,
        "track.add",
        json!({"sequence": "/sequences/My_cut", "kind": "audio"}),
    );
    let t = Timeline::read(&stage, &p("/sequences/My_cut")).unwrap();
    assert_eq!(
        labels(&t),
        ["video1", "video2", "video3", "video4", "audio1", "audio2"]
    );
    assert_eq!(t.tracks[2].info.path, v2);
    run(&mut stage, "track.remove", json!({"tracks": [v2.as_str()]}));
    let mut t = t;
    assert!(t.refresh(&stage));
    assert_eq!(
        labels(&t),
        ["video1", "video2", "video3", "audio1", "audio2"]
    );
}

#[test]
fn a_source_on_the_tracks() {
    let mut stage = project();
    let put = |stage: &mut Stage, more: serde_json::Value| {
        let mut params = json!({"source": "/film", "video": clip("v1"), "audio": clip("a1")});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        try_run(stage, "clip.place", params)
    };
    put(
        &mut stage,
        json!({"at": s(2.0), "source_in": s(1.0), "source_out": s(5.0)}),
    )
    .unwrap();
    let t = read(&stage);
    assert_eq!(picture(&t), ["v1: 2-6@1", "a1: 2-6@1"]);
    let own = t.clip(&p(&names(&t, "v1")[0])).unwrap().1.path.clone();
    assert_eq!(t.linked(&own).len(), 2);
    // Its picture on a new track, and then moved to one more.
    let new = json!({"video": null, "new_tracks": ["video"], "at": s(9.0), "source_out": s(1.0)});
    let done = put(&mut stage, new).unwrap();
    let kinds = |stage: &Stage| read(stage).tracks.len();
    let tracks = kinds(&stage);
    let new = p(done["clips"][0].as_str().unwrap());
    let number = |stage: &Stage| {
        let t = read(stage);
        let all = t.clips().filter(|(_, c)| c.place.start() == s(9.0));
        let info = all.map(|(i, _)| &t.tracks[i].info);
        info.map(|i| (i.kind.as_str(), i.number))
            .collect::<Vec<_>>()
    };
    assert_eq!(number(&stage), [("video", 3), ("audio", 1)]);
    let up = json!({"clips": [new], "up": 1, "linked": false, "new_tracks": true});
    run(&mut stage, "clip.move", up);
    assert_eq!(number(&stage)[0], ("video", 4));
    assert_eq!(kinds(&stage), tracks + 1);
    let author = AuthorId::new("user:test").unwrap();
    assert!(stage.undo(&author).is_some() && stage.undo(&author).is_some());
    // Over the middle: what goes on behind it goes on as it did.
    let still = json!({"source": "/still", "at": s(3.0), "source_out": s(1.0), "audio": null});
    put(&mut stage, still).unwrap();
    assert_eq!(
        picture(&read(&stage)),
        ["v1: 2-3@1 3-4@0 4-6@3", "a1: 2-6@1"]
    );
    // Insert: later on all tracks in step, what goes over it is cut.
    let before = read(&stage);
    let insert = json!({"at": s(5.0), "source_out": s(2.0), "mode": "insert", "audio": null});
    put(&mut stage, insert).unwrap();
    let wanted = ["v1: 2-3@1 3-4@0 4-5@3 5-7@0 7-8@4", "a1: 2-5@1 7-8@4"];
    assert_eq!(picture(&read(&stage)), wanted);
    undone(&mut stage, &before);
    // A comp has sound; without a length of its own a still gets five seconds.
    put(&mut stage, json!({"source": "/comp", "at": s(20.0)})).unwrap();
    put(&mut stage, json!({"source": "/still", "at": s(40.0)})).unwrap();
    let t = read(&stage);
    assert!(picture(&t)[0].ends_with(" 20-30@0 40-45@0"));
    assert!(picture(&t)[1].ends_with(" 20-30@0"));
    // So does a drawing, an artboard and a layer of it; they have no sound.
    let parts = ["", "/artboards/front", "/layers/top"].map(|part| format!("/poster{part}"));
    edit(&mut stage, |tx| {
        common::create(tx, &parts[0], PrimType::DRAWING, &[]);
        for (path, t) in [
            (&parts[1], PrimType::ARTBOARD),
            (&parts[2], PrimType::ART_LAYER),
        ] {
            let folder = p(path).parent().unwrap();
            common::create(tx, folder.as_str(), PrimType::FOLDER, &[]);
            common::create(tx, path, t, &[]);
        }
    });
    for (i, part) in parts.iter().enumerate() {
        put(
            &mut stage,
            json!({"source": part, "at": s(50.0 + 5.0 * i as f64)}),
        )
        .unwrap();
    }
    let t = read(&stage);
    assert!(picture(&t)[0].ends_with(" 40-45@0 50-55@0 55-60@0 60-65@0"));
    assert!(picture(&t)[1].ends_with(" 20-30@0"));
    // Not into itself, not on a locked track, not where there is none.
    let sequence = json!({"source": SEQUENCE, "at": 0});
    assert!(put(&mut stage, sequence).unwrap_err().contains("itself"));
    edit(&mut stage, |tx| {
        let layer = "/comp/layers/l";
        common::create(tx, layer, PrimType::LAYER, &[]);
        set(tx, layer, "source", Value::PrimRef(p(SEQUENCE)));
    });
    let comp = json!({"source": "/comp", "at": 0});
    assert!(put(&mut stage, comp).unwrap_err().contains("itself"));
    run(
        &mut stage,
        "track.set",
        json!({"track": clip("v1"), "locked": true}),
    );
    assert!(
        put(&mut stage, json!({"at": 0}))
            .unwrap_err()
            .contains("V1 is locked")
    );
    assert!(put(&mut stage, json!({"at": 0, "video": clip("a1")})).is_err());
}

#[test]
fn moving() {
    let mut stage = film(&[(0.0, 3.0), (4.0, 6.0), (8.0, 10.0)]);
    let before = read(&stage);
    let go = |stage: &mut Stage, more: serde_json::Value| {
        let mut params = json!({"clips": [clip("v1/v1_1")]});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        run(stage, "clip.move", params)["by"].as_i64().unwrap()
    };
    // Its sound goes along; what is under it is covered.
    assert_eq!(go(&mut stage, json!({"by": s(-2.0)})), s(-2.0).0);
    let wanted = ["v1: 0-2@1 2-4@1 8-10@1", "a1: 0-2@1 2-4@1 8-10@1"];
    assert_eq!(picture(&read(&stage)), wanted);
    undone(&mut stage, &before);
    // Not before the beginning; to the tracks above.
    assert_eq!(go(&mut stage, json!({"by": s(-9.0), "up": 1})), s(-2.0).0);
    let wanted = [
        "v1: 0-2@1 8-10@1",
        "v2: 0-2@1",
        "a1: 0-2@1 8-10@1",
        "a2: 0-2@1",
    ];
    assert_eq!(picture(&read(&stage)), wanted);
    // Its picture alone, back down, with room made for it.
    let alone = json!({"clips": [clip("v2/v1_1")], "by": s(1.0), "up": -1, "linked": false, "mode": "insert"});
    go(&mut stage, alone);
    let wanted = [
        "v1: 0-1@1 1-3@1 3-4@2 10-12@1",
        "a1: 0-1@1 3-4@2 10-12@1",
        "a2: 0-1@1 3-4@2",
    ];
    assert_eq!(picture(&read(&stage)), wanted);

    // A copy has its own link.
    let mut stage = film(&[(0.0, 3.0)]);
    let copy = json!({"clips": [clip("v1/v1_0")], "by": s(5.0), "copy": true});
    run(&mut stage, "clip.move", copy);
    let t = read(&stage);
    assert_eq!(picture(&t), ["v1: 0-3@1 5-8@1", "a1: 0-3@1 5-8@1"]);
    for name in names(&t, "v1") {
        assert_eq!(t.linked(&p(&name)).len(), 2, "{name}");
    }
    let up = json!({"clips": [clip("v1/v1_0")], "up": 2});
    assert!(
        try_run(&mut stage, "clip.move", up)
            .unwrap_err()
            .contains("no track")
    );
}

/// As in Premiere 26.0.2, measured there in frames of a 25th of a second: a clip dragged up a
/// track, with room made for it, and as a copy; and one deleted with its gap.
#[test]
fn as_it_was_measured() {
    let f = |frames: i64| frames as f64 / 25.0;
    let start = || {
        let mut stage = film(&[(0.0, f(395)), (f(395), f(793)), (f(793), f(1188))]);
        edit(&mut stage, |tx| {
            create(tx, &format!("{SEQUENCE}/v3"), PrimType::TRACK, &[]);
            place(tx, "v2/over", f(328), f(1135));
        });
        stage
    };
    let frames = |t: &Timeline, track: &str| -> Vec<(i64, i64)> {
        let mut all = t.tracks.iter();
        let own = all.find(|t| t.info.path.name() == track).unwrap();
        let at = |t: Time| t.0 / FRAME;
        let clips = own.clips().iter();
        clips
            .map(|c| (at(c.place.start()), at(c.place.end())))
            .collect()
    };
    let both = |t: &Timeline| {
        assert_eq!(frames(t, "v1"), frames(t, "a1"));
        frames(t, "v1")
    };
    let whole = [(0, 395), (395, 793), (793, 1188)];

    // From V1 to V3: its sound stays where it is, and is still linked with it.
    let mut stage = start();
    let up = json!({"clips": [clip("v1/v1_1")], "up": 2, "up_only": "video"});
    run(&mut stage, "clip.move", up);
    let t = read(&stage);
    assert_eq!(frames(&t, "v3"), [(395, 793)]);
    assert_eq!(frames(&t, "a1"), whole);
    assert_eq!(t.linked(&p(&clip("v3/v1_1"))).len(), 2);

    let lock = |stage: &mut Stage, on: bool| {
        let params = json!({"track": format!("{SEQUENCE}/v2"), "sync_lock": on});
        run(stage, "track.set", params);
    };
    for in_step in [true, false] {
        // Inserted at 793: where it was a gap stays; what lies over that is cut and moves
        // too, unless its track is not in step.
        let mut stage = start();
        lock(&mut stage, in_step);
        let insert = json!({"clips": [clip("v1/v1_0")], "by": s(f(793)), "mode": "insert"});
        run(&mut stage, "clip.move", insert);
        let t = read(&stage);
        assert_eq!(both(&t), [(395, 793), (793, 1188), (1188, 1583)]);
        let over = frames(&t, "v2");
        match in_step {
            true => assert_eq!(over, [(328, 793), (1188, 1530)]),
            false => assert_eq!(over, [(328, 1135)]),
        }

        // Deleted with its gap: what lies over all of it is not cut and does not move.
        let mut stage = start();
        lock(&mut stage, in_step);
        let delete = json!({"clips": [clip("v1/v1_1")], "ripple": true});
        run(&mut stage, "clip.delete", delete);
        let t = read(&stage);
        assert_eq!(both(&t), [(0, 395), (395, 790)]);
        assert_eq!(frames(&t, "v2"), [(328, 1135)]);
    }

    // A copy covers what is there; the first one stays, and no other track moves.
    let mut stage = start();
    let copy = json!({"clips": [clip("v1/v1_0")], "by": s(f(793)), "copy": true});
    run(&mut stage, "clip.move", copy);
    let t = read(&stage);
    assert_eq!(both(&t), whole);
    assert_eq!(frames(&t, "v2"), [(328, 1135)]);
    let there = names(&t, "v1");
    assert_eq!(t.linked(&p(&there[2])).len(), 2);
    assert_eq!(t.linked(&p(&clip("v1/v1_0"))).len(), 2);
}

#[test]
fn trimming() {
    let start = [(0.0, 3.0), (4.0, 6.0), (6.0, 9.0)];
    let go = |edge: &str, by: f64, mode: &str| {
        let mut stage = film(&start);
        let before = read(&stage);
        let params =
            json!({"ends": [{"clip": clip("v1/v1_1"), "edge": edge}], "by": s(by), "mode": mode});
        let by = run(&mut stage, "clip.trim", params)["by"].as_i64().unwrap();
        let after = picture(&read(&stage));
        if by != 0 {
            undone(&mut stage, &before);
        }
        // The sound is trimmed with it.
        assert_eq!(after[0].replace("v1", ""), after[1].replace("a1", ""));
        (Time(by).as_seconds(), after[0].clone())
    };
    let is = |by: f64, picture: &str| (by, format!("v1: {picture}"));
    // Up to the next clip, and as far as its source goes.
    assert_eq!(go("in", 0.4, "regular"), is(0.4, "0-3@1 4.4-6@1.4 6-9@1"));
    assert_eq!(go("in", -5.0, "regular"), is(-1.0, "0-3@1 3-6@0 6-9@1"));
    assert_eq!(go("out", 1.0, "regular"), is(0.0, "0-3@1 4-6@1 6-9@1"));
    assert_eq!(
        go("out", -9.0, "regular"),
        is(-1.96, "0-3@1 4-4.04@1 6-9@1")
    );
    // What follows moves along; at its start the clip stays where it is.
    assert_eq!(go("out", 1.0, "ripple"), is(1.0, "0-3@1 4-7@1 7-10@1"));
    assert_eq!(go("out", -1.0, "ripple"), is(-1.0, "0-3@1 4-5@1 5-8@1"));
    assert_eq!(
        go("in", 0.4, "ripple"),
        is(0.4, "0-3@1 4-5.6@1.4 5.6-8.6@1")
    );
    assert_eq!(
        go("in", -0.4, "ripple"),
        is(-0.4, "0-3@1 4-6.4@0.6 6.4-9.4@1")
    );
    // (Ten seconds of film: from 1 s on nine of them.)
    assert_eq!(go("out", 20.0, "ripple"), is(7.0, "0-3@1 4-13@1 13-16@1"));
    // The cut: one gives what the other takes.
    assert_eq!(go("out", 1.0, "roll"), is(1.0, "0-3@1 4-7@1 7-9@2"));
    assert_eq!(go("out", -1.0, "roll"), is(-1.0, "0-3@1 4-5@1 5-9@0"));
    assert_eq!(go("out", -1.5, "roll"), is(-1.0, "0-3@1 4-5@1 5-9@0"));
    assert_eq!(go("in", -0.4, "roll"), is(-0.4, "0-3@1 3.6-6@0.6 6-9@1"));
    // Whole frames only.
    let (by, _) = go("in", 0.51, "regular");
    assert_eq!(by, 13.0 / 25.0);
}

/// Another track without room holds what follows back everywhere.
#[test]
fn ripple_keeps_the_tracks_in_step() {
    let build = || {
        let mut stage = film(&[(0.0, 4.0), (4.0, 8.0), (8.0, 9.0)]);
        edit(&mut stage, |tx| {
            place(tx, "v2/title", 1.0, 5.0);
            place(tx, "v2/other", 7.0, 9.0);
            // (All the time: nothing after it to move.)
            place(tx, "a2/music", 0.0, 9.0);
        });
        stage
    };
    let mut stage = build();
    let before = read(&stage);
    let delete = json!({"clips": [clip("v1/v1_1")], "ripple": true});
    run(&mut stage, "clip.delete", delete.clone());
    // Four seconds are gone, but there were only two between the titles.
    let wanted = [
        "v1: 0-4@1 6-7@1",
        "v2: 1-5@1 5-7@1",
        "a1: 0-4@1 6-7@1",
        "a2: 0-9@1",
    ];
    assert_eq!(picture(&read(&stage)), wanted);
    undone(&mut stage, &before);
    let mut stage = build();
    run(
        &mut stage,
        "track.set",
        json!({"track": clip("v2"), "sync_lock": false}),
    );
    run(&mut stage, "clip.delete", delete.clone());
    let wanted = [
        "v1: 0-4@1 4-5@1",
        "v2: 1-5@1 7-9@1",
        "a1: 0-4@1 4-5@1",
        "a2: 0-9@1",
    ];
    assert_eq!(picture(&read(&stage)), wanted);
    // Without ripple a gap stays.
    let mut stage = build();
    run(
        &mut stage,
        "clip.delete",
        json!({"clips": [clip("v1/v1_1")]}),
    );
    assert_eq!(picture(&read(&stage))[0], "v1: 0-4@1 8-9@1");
    // Two at once.
    let mut stage = build();
    run(
        &mut stage,
        "track.set",
        json!({"track": clip("v2"), "sync_lock": false}),
    );
    let both = json!({"clips": [clip("v1/v1_0"), clip("v1/v1_1")], "ripple": true});
    run(&mut stage, "clip.delete", both);
    assert_eq!(picture(&read(&stage))[0], "v1: 0-1@1");
}

#[test]
fn slipping() {
    let mut stage = film(&[(0.0, 3.0), (4.0, 6.0)]);
    let slip = |stage: &mut Stage, by: f64| {
        let params = json!({"clips": [clip("v1/v1_0")], "by": s(by)});
        let by = run(stage, "clip.slip", params)["by"].as_i64().unwrap();
        (Time(by).as_seconds(), picture(&read(stage))[0].clone())
    };
    assert_eq!(slip(&mut stage, 2.0), (2.0, "v1: 0-3@3 4-6@1".into()));
    assert_eq!(slip(&mut stage, 20.0), (4.0, "v1: 0-3@7 4-6@1".into()));
    assert_eq!(slip(&mut stage, -20.0), (-7.0, "v1: 0-3@0 4-6@1".into()));
    // Backwards, at twice the speed: six seconds of the ten.
    edit(&mut stage, |tx| {
        for name in ["v1/v1_0", "a1/a1_0"] {
            set(tx, &clip(name), "reverse", Value::Bool(true));
            set(tx, &clip(name), "speed", Value::Float(200.0));
            set(tx, &clip(name), "anchor_source", Value::Time(s(7.96)));
        }
    });
    assert_eq!(slip(&mut stage, 20.0).0, 2.0);
    assert_eq!(slip(&mut stage, -20.0).0, -4.0);
    let t = read(&stage);
    let place = t.clip(&p(&clip("v1/v1_0"))).unwrap().1.place;
    assert_eq!(place.source_range(Time(FRAME)), (s(0.0), s(6.0)));
}

/// Both halves keep everything: keyframes and effects need no change.
#[test]
fn cutting() {
    let mut stage = film(&[(0.0, 4.0), (4.0, 8.0)]);
    edit(&mut stage, |tx| {
        transition(tx, "v1/v1_0/transition_in", 0.0, 1.0, false);
        transition(tx, "v1/v1_1/transition_in", 0.4, 0.6, false);
        place(tx, "v2/title", 0.0, 9.0);
        set(tx, &clip("v1/v1_0"), "speed", Value::Float(33.33));
        set(
            tx,
            &clip("v1/v1_0"),
            "transform:opacity",
            Value::Float(40.0),
        );
    });
    let before = read(&stage);
    let razor = json!({"sequence": SEQUENCE, "at": s(1.0), "tracks": [clip("v1")]});
    assert_eq!(run(&mut stage, "clip.razor", razor)["cuts"], 2);
    let t = read(&stage);
    assert_eq!(picture(&t)[0], "v1: 0-1@1 1-4@1.3333 4-8@1");
    assert_eq!(picture(&t)[2], "a1: 0-1@1 1-4@2 4-8@1");
    assert_eq!(picture(&t)[1], "v2: 0-9@1");
    let halves: Vec<_> = names(&t, "v1")[..2]
        .iter()
        .map(|n| t.clip(&p(n)).unwrap().1.clone())
        .collect();
    assert!(halves[0].transition_in.is_some() && halves[1].transition_in.is_none());
    // Exactly the same at every time, not only at the cut.
    for n in 25..100 {
        let time = Time(n * FRAME);
        assert_eq!(
            halves[1].place.clip_time(time),
            before
                .clip(&halves[0].path)
                .unwrap()
                .1
                .place
                .clip_time(time)
        );
    }
    let opacity = |path: &bae_model::PrimPath| {
        stage
            .prim(path)
            .unwrap()
            .value("transform:opacity")
            .cloned()
    };
    assert_eq!(opacity(&halves[1].path), Some(Value::Float(40.0)));
    // The later halves belong together, and not to the earlier ones.
    assert_eq!(halves[0].link.as_deref(), Some("l0"));
    assert_eq!(t.linked(&halves[1].path).len(), 2);
    assert_ne!(halves[1].link, halves[0].link);
    undone(&mut stage, &before);
    // On all tracks; a cut where one is already is none.
    let all = json!({"sequence": SEQUENCE, "at": s(4.0)});
    assert_eq!(run(&mut stage, "clip.razor", all)["cuts"], 1);
}

/// A picture stands still from a time on, or for a while in between.
#[test]
fn holding() {
    let mut stage = film(&[(0.0, 4.0), (4.0, 8.0)]);
    let before = read(&stage);
    let own = [clip("v1/v1_0"), clip("a1/a1_0")];
    let held = |stage: &Stage, made: &serde_json::Value| {
        let path = p(made["clips"][0].as_str().unwrap());
        assert_eq!(made["clips"].as_array().unwrap().len(), 1);
        read(stage).clip(&path).unwrap().1.clone()
    };
    let params = json!({"clips": own, "at": s(1.0)});
    let made = run(&mut stage, "clip.hold_frame", params);
    let t = read(&stage);
    let there = ["v1: 0-1@1 1-4@2 4-8@1", "a1: 0-4@1 4-8@1"];
    assert_eq!(picture(&t), there);
    let later = held(&stage, &made);
    assert_eq!(
        (later.hold, later.place.start()),
        (Some(Hold::At(s(2.0))), s(1.0))
    );
    for at in [1.0, 2.2, 3.96] {
        assert_eq!(later.shows(s(at), Time(FRAME)), s(2.0));
    }
    // One frame has no end; and it does not go on where the one before stops.
    let ends = json!([{"clip": later.path, "edge": "out"}]);
    let params = json!({"ends": ends, "by": s(60.0), "mode": "ripple"});
    let by = run(&mut stage, "clip.trim", params)["by"].as_i64();
    assert_eq!(by, Some(s(60.0).0));
    let ends = json!([{"clip": later.path, "edge": "in"}]);
    assert!(try_run(&mut stage, "clip.join", json!({ "ends": ends })).is_err());
    let author = AuthorId::new("user:test").unwrap();
    stage.undo(&author).unwrap();
    undone(&mut stage, &before);

    let mut stage = film(&[(0.0, 4.0), (4.0, 8.0)]);
    let params = json!({"clips": own, "at": s(1.0), "insert": s(2.0)});
    let made = run(&mut stage, "clip.hold_frame", params);
    let t = read(&stage);
    let there = ["v1: 0-1@1 1-3@2 3-6@2 6-10@1", "a1: 0-1@1 3-6@2 6-10@1"];
    assert_eq!(picture(&t), there);
    let between = held(&stage, &made);
    assert_eq!((between.hold, between.link), (Some(Hold::At(s(2.0))), None));
    let after = t.clip(&p(&names(&t, "v1")[2])).unwrap().1;
    assert_eq!((after.hold, t.linked(&after.path).len()), (None, 2));
    undone(&mut stage, &before);
    // Nothing to see there: neither in a sound nor beside the clip.
    for (own, at) in [(&own[1], 1.0), (&own[0], 5.0)] {
        let params = json!({"clips": [own], "at": s(at)});
        assert!(try_run(&mut stage, "clip.hold_frame", params).is_err());
    }
    // The first and the last frame follow the ends.
    edit(&mut stage, |tx| {
        set(tx, &own[0], "frame_hold", Value::Enum("out".into()));
    });
    let clip = |stage: &Stage| read(stage).clip(&p(&own[0])).unwrap().1.clone();
    assert_eq!(clip(&stage).held(Time(FRAME)), Some(s(1.96)));
    let ends = json!([{"clip": own[0], "edge": "out"}]);
    let params = json!({"ends": ends, "by": s(-0.4)});
    run(&mut stage, "clip.trim", params);
    assert_eq!(clip(&stage).held(Time(FRAME)), Some(s(1.56)));
}

#[test]
fn linking() {
    let mut stage = film(&[(0.0, 3.0), (4.0, 6.0)]);
    run(
        &mut stage,
        "clip.link",
        json!({"clips": [clip("v1/v1_0")], "on": false}),
    );
    let t = read(&stage);
    assert_eq!(t.linked(&p(&clip("v1/v1_0"))).len(), 1);
    assert_eq!(t.linked(&p(&clip("a1/a1_0"))).len(), 1);
    run(
        &mut stage,
        "clip.link",
        json!({"clips": [clip("v1/v1_0"), clip("a1/a1_1")]}),
    );
    let t = read(&stage);
    assert_eq!(t.linked(&p(&clip("a1/a1_1"))).len(), 2);
    assert_eq!(t.linked(&p(&clip("v1/v1_1"))).len(), 1);
}

/// Two pairs are a group, each pair stays linked, and taken apart they are as before: from
/// PR-TIMELINE-152 to 158. A copy of them is a group of its own.
#[test]
fn grouping() {
    let mut stage = film(&[(0.0, 3.0), (4.0, 6.0), (7.0, 9.0)]);
    let pair = |n: usize| [clip(&format!("v1/v1_{n}")), clip(&format!("a1/a1_{n}"))];
    let all = [pair(0), pair(2)].concat();
    run(&mut stage, "clip.group", json!({"clips": all, "on": true}));
    let grouped = |stage: &Stage, of: &str| read(stage).grouped(&p(of)).len();
    assert_eq!(grouped(&stage, &pair(0)[0]), 4);
    assert_eq!(grouped(&stage, &pair(1)[0]), 1);
    assert_eq!(read(&stage).linked(&p(&pair(0)[0])).len(), 2);
    let away = json!({"clips": all, "by": s(20.0), "copy": true, "linked": false});
    let done = run(&mut stage, "clip.move", away);
    let copy = done["clips"][0].as_str().unwrap();
    assert_eq!((grouped(&stage, copy), grouped(&stage, &all[0])), (4, 4));
    // Who takes one of them apart means its group.
    let one = json!({"clips": [all[0]], "on": false});
    run(&mut stage, "clip.group", one);
    assert_eq!((grouped(&stage, copy), grouped(&stage, &all[0])), (4, 1));
}

/// A picture that goes on alone: PR-TIMELINE-185.
#[test]
fn what_is_out_of_sync() {
    let mut stage = film(&[(0.0, 3.0), (4.0, 6.0)]);
    assert!(read(&stage).out_of_sync().is_empty());
    let frame = Time(s(1.0).0 / 25);
    let alone = json!({"clips": [clip("v1/v1_1")], "by": frame, "linked": false});
    run(&mut stage, "clip.move", alone);
    let off = read(&stage).out_of_sync();
    let of = |name: &str| off.get(&p(&clip(name))).copied();
    assert_eq!((of("v1/v1_1"), of("a1/a1_1")), (Some(1), Some(-1)));
    assert_eq!(off.len(), 2);
}

/// Premiere 26.0.2: what is put over the end of a transition makes it shorter,
/// and the one at the other end of the clip stays as it was.
#[test]
fn over_a_part_of_a_transition() {
    let mut stage = film(&[(0.0, 4.0), (4.0, 8.0), (8.0, 12.0)]);
    edit(&mut stage, |tx| {
        for clip in ["v1/v1_1", "v1/v1_2"] {
            transition(tx, &format!("{clip}/transition_in"), 0.48, 0.52, false);
        }
    });
    let over = json!({
        "source": "/film", "video": clip("v1"), "audio": null,
        "at": s(4.2), "source_in": s(1.0), "source_out": s(3.0),
    });
    run(&mut stage, "clip.place", over);
    let t = read(&stage);
    assert_eq!(
        picture(&t)[0],
        "v1: 0-4@1 4-4.2@1 4.2-6.2@1 6.2-8@3.2 8-12@1"
    );
    let progress = |at: f64| {
        let mix = t.frame_at(s(at)).video[0].mix;
        mix.map(|m| (m.progress * 1e3).round() / 1e3)
    };
    assert_eq!(progress(3.52), Some(0.0));
    assert_eq!(progress(4.16), Some(0.941));
    assert_eq!([progress(3.48), progress(4.2)], [None, None]);
    assert_eq!([progress(7.52), progress(8.48)], [Some(0.0), Some(0.96)]);
    assert_eq!(progress(8.52), None);
}

#[test]
fn a_program_has_them() {
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_edit::EditModule);
    let all = app.registry::<dyn bae_model::DynCommand>();
    assert!(all.contains("clip.place") && all.contains("sequence.create"));
}

#[test]
fn in_and_out() {
    let mut stage = film(&[(0.0, 3.0)]);
    let marks = |stage: &Stage| {
        let s = read(stage).sequence;
        [s.mark_in, s.mark_out].map(|t| t.map(Time::as_seconds))
    };
    let mark = |from: Option<f64>, to: Option<f64>| json!({"sequence": SEQUENCE, "from": from.map(s), "to": to.map(s)});
    // On frames.
    run(&mut stage, "sequence.mark", mark(Some(1.01), Some(2.0)));
    assert_eq!(marks(&stage), [Some(1.0), Some(2.0)]);
    run(&mut stage, "sequence.mark", mark(None, Some(2.0)));
    assert_eq!(marks(&stage), [None, Some(2.0)]);
    assert!(try_run(&mut stage, "sequence.mark", mark(Some(2.0), Some(2.0))).is_err());
}

/// As large as the first picture and at its rate, all of them in it, in one step.
#[test]
fn a_sequence_from_items() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        let size = [("width", Value::Int(1280)), ("height", Value::Int(720))];
        for (attr, value) in size {
            set(tx, "/film", attr, value);
        }
    });
    let part = |item: &str| json!({ "source": item });
    let items = json!({"items": [part("/film"), {"source": "/film", "source_in": s(2.0), "source_out": s(5.0)}, part("/still")]});
    let made = run(&mut stage, "sequence.from_items", items);
    let t = Timeline::read(&stage, &p(made["sequence"].as_str().unwrap())).unwrap();
    assert_eq!(
        (t.sequence.name.as_str(), t.sequence.size),
        ("film", [1280, 720])
    );
    assert_eq!(
        picture(&t),
        ["video: 0-10@0 10-13@2 13-18@0", "audio: 0-10@0 10-13@2"]
    );
    let author = AuthorId::new("user:test").unwrap();
    assert!(stage.undo(&author).is_some());
    assert!(!stage.has_prim(&t.sequence.path));
    let none = json!({"items": [part("/nowhere")]});
    assert!(try_run(&mut stage, "sequence.from_items", none).is_err());
}

/// Three points say where the fourth is.
#[test]
fn three_points_are_enough() {
    let long = Some(s(10.0));
    let go = |source: [Option<f64>; 2], sequence: [Option<f64>; 2]| {
        let pair = |[a, b]: [Option<f64>; 2]| (a.map(s), b.map(s));
        let p = bae_edit::three_points(pair(source), long, pair(sequence), s(3.0), None).ok()?;
        Some([p.at, p.source_in, p.source_out].map(Time::as_seconds))
    };
    let none = [None, None];
    assert_eq!(go(none, none), Some([3.0, 0.0, 10.0]));
    assert_eq!(go([Some(2.0), Some(5.0)], none), Some([3.0, 2.0, 5.0]));
    assert_eq!(
        go([Some(2.0), Some(5.0)], [Some(1.0), None]),
        Some([1.0, 2.0, 5.0])
    );
    // Back from where it is to end.
    assert_eq!(
        go([Some(2.0), Some(5.0)], [None, Some(8.0)]),
        Some([5.0, 2.0, 5.0])
    );
    // As long as the sequence says.
    let marked = [Some(1.0), Some(3.0)];
    assert_eq!(go([Some(2.0), None], marked), Some([1.0, 2.0, 4.0]));
    assert_eq!(go([None, Some(5.0)], marked), Some([1.0, 3.0, 5.0]));
    assert_eq!(go([Some(2.0), Some(4.0)], marked), Some([1.0, 2.0, 4.0]));
    // Four that do not agree: nobody chooses for the user.
    assert_eq!(go([Some(2.0), Some(9.0)], marked), None);
    assert_eq!(go(none, marked), Some([1.0, 0.0, 2.0]));
    assert_eq!(go([Some(5.0), Some(2.0)], none), None);
}

/// As Premiere does it (PR-SOURCE-MONITOR-301 to 306), in frames at 25 a second. An out point
/// is the frame that is still in it: what is written ends after that.
#[test]
fn three_points_as_in_premiere() {
    let f = |frames: i64| Time::from_seconds(frames as f64 / 25.0);
    let long = Some(f(3000));
    let author = AuthorId::new("user:test").unwrap();
    let source = (Some(f(250)), Some(f(300)));
    let measured = [
        (source, (Some(f(1250)), None), (1250, 1300)),
        (source, (None, Some(f(1325))), (1275, 1325)),
        (
            (Some(f(250)), None),
            (Some(f(1250)), Some(f(1325))),
            (1250, 1325),
        ),
    ];
    for mode in ["overwrite", "insert"] {
        for (source, sequence, (from, to)) in measured {
            let mut stage = film(&[(0.0, 80.0)]);
            edit(&mut stage, |tx| {
                set(tx, "/film", "duration", Value::Time(f(3000)))
            });
            let marks = json!({"sequence": SEQUENCE, "from": sequence.0, "to": sequence.1});
            run(&mut stage, "sequence.mark", marks);
            let points = bae_edit::three_points(source, long, sequence, Time::ZERO, None).unwrap();
            assert_eq!(points.source_in, f(250));
            let track = |name: &str| format!("{SEQUENCE}/{name}");
            let before = read(&stage).duration();
            run(
                &mut stage,
                "clip.place",
                json!({
                    "source": "/film", "at": points.at, "mode": mode, "clear_marks": true,
                    "source_in": points.source_in, "source_out": points.source_out,
                    "video": track("v1"), "audio": track("a1"),
                }),
            );
            let t = read(&stage);
            let new: Vec<_> = t
                .clips()
                .filter(|(_, c)| c.place.start() == f(from))
                .collect();
            let [(_, picture), (_, sound)] = new[..] else {
                panic!("{new:?}");
            };
            assert_eq!((picture.place.end(), sound.place.end()), (f(to), f(to)));
            assert_eq!(picture.place.clip_time(f(from)), f(250));
            assert!(picture.link.is_some() && picture.link == sound.link);
            let more = if mode == "insert" {
                f(to - from)
            } else {
                Time::ZERO
            };
            assert_eq!(t.duration(), before + more);
            assert_eq!((t.sequence.mark_in, t.sequence.mark_out), (None, None));
            // One step back has the points again.
            assert!(stage.undo(&author).is_some());
            let t = read(&stage).sequence;
            assert_eq!((t.mark_in, t.mark_out), sequence);
        }
    }
}

/// Fifty frames of the source for seventy-five of the sequence: what gives way
/// (PR-SOURCE-MONITOR-307 to 311).
#[test]
fn four_points_as_in_premiere() {
    let f = |frames: i64| Time::from_seconds(frames as f64 / 25.0);
    let measured = [
        ("change_speed", 250, (1250, 1325), 200.0 / 3.0),
        ("ignore_source_in", 225, (1250, 1325), 100.0),
        ("ignore_source_out", 250, (1250, 1325), 100.0),
        ("ignore_sequence_in", 250, (1275, 1325), 100.0),
        ("ignore_sequence_out", 250, (1250, 1300), 100.0),
    ];
    let place = |stage: &mut Stage, fit: Option<&str>| {
        try_run(
            stage,
            "clip.place",
            json!({
                "source": "/film", "source_in": f(250), "source_out": f(300),
                "at": f(1250), "until": f(1325), "fit": fit,
                "video": format!("{SEQUENCE}/v1"), "audio": format!("{SEQUENCE}/a1"),
            }),
        )
    };
    for (fit, source_in, (from, to), speed) in measured {
        let mut stage = film(&[(0.0, 80.0)]);
        place(&mut stage, Some(fit)).unwrap();
        let t = read(&stage);
        let mut new = t.clips().filter(|(_, c)| c.place.start() == f(from));
        let (_, clip) = new.next().unwrap();
        assert_eq!(clip.place.end(), f(to), "{fit}");
        assert_eq!(clip.place.clip_time(f(from)), f(source_in), "{fit}");
        assert!((clip.place.speed - speed).abs() < 1e-9, "{fit}");
        assert_eq!(new.count(), 1);
    }
    let mut stage = film(&[(0.0, 80.0)]);
    let before = picture(&read(&stage));
    let why = place(&mut stage, None).unwrap_err();
    assert!(why.contains("fit"), "{why}");
    assert_eq!(picture(&read(&stage)), before);
}

#[test]
fn sliding() {
    let start = [(0.0, 3.0), (3.0, 5.0), (5.0, 8.0)];
    let slide = |by: f64| {
        let mut stage = film(&start);
        let params = json!({"clip": clip("v1/v1_1"), "by": s(by)});
        let by = run(&mut stage, "clip.slide", params)["by"]
            .as_i64()
            .unwrap();
        let after = picture(&read(&stage));
        assert_eq!(after[0].replace("v1", ""), after[1].replace("a1", ""));
        (Time(by).as_seconds(), after[0].clone())
    };
    let is = |by: f64, picture: &str| (by, format!("v1: {picture}"));
    assert_eq!(slide(1.0), is(1.0, "0-4@1 4-6@1 6-8@2"));
    // The one behind it has a second before what it shows.
    assert_eq!(slide(-2.0), is(-1.0, "0-2@1 2-4@1 4-8@0"));
    assert_eq!(slide(9.0), is(2.96, "0-5.96@1 5.96-7.96@1 7.96-8@3.96"));
    // Alone between gaps.
    let mut stage = film(&[(0.0, 1.0), (2.0, 4.0), (6.0, 8.0)]);
    let params = json!({"clip": clip("v1/v1_1"), "by": s(9.0)});
    run(&mut stage, "clip.slide", params);
    assert_eq!(picture(&read(&stage))[0], "v1: 0-1@1 4-6@1 6-8@1");
}

#[test]
fn speed() {
    let go = |params: serde_json::Value| {
        let mut stage = film(&[(0.0, 4.0), (4.0, 6.0), (6.0, 7.0)]);
        let before = read(&stage);
        let mut all = json!({"clips": [clip("v1/v1_1")]});
        all.as_object_mut()
            .unwrap()
            .extend(params.as_object().unwrap().clone());
        run(&mut stage, "clip.set_speed", all);
        let t = read(&stage);
        undone(&mut stage, &before);
        let after = picture(&t);
        assert_eq!(after[0].replace("v1", ""), after[1].replace("a1", ""));
        (
            after[0].clone(),
            t.clip(&p(&clip("v1/v1_1"))).unwrap().1.place,
        )
    };
    let (faster, place) = go(json!({"speed": 200.0}));
    assert_eq!(faster, "v1: 0-4@1 4-5@1 6-7@1");
    assert_eq!(place.source_range(Time(FRAME)), (s(1.0), s(3.0)));
    assert_eq!(
        go(json!({"speed": 200.0, "ripple": true})).0,
        "v1: 0-4@1 4-5@1 5-6@1"
    );
    // Longer: up to the next clip, or all that follows goes later.
    assert_eq!(go(json!({"speed": 50.0})).0, "v1: 0-4@1 4-6@1 6-7@1");
    let (slower, place) = go(json!({"speed": 50.0, "ripple": true}));
    assert_eq!(slower, "v1: 0-4@1 4-8@1 8-9@1");
    assert_eq!(place.source_range(Time(FRAME)), (s(1.0), s(3.0)));
    // Backwards it begins with the last frame.
    let (back, place) = go(json!({"reverse": true}));
    assert_eq!(back, "v1: 0-4@1 4-6@2.96 6-7@1");
    assert_eq!(place.source_range(Time(FRAME)), (s(1.0), s(3.0)));
    // As long as is said; backwards at the speed each has; nothing said, nothing changed.
    let (_, place) = go(json!({"duration": s(1.0)}));
    assert_eq!((place.speed, place.duration()), (200.0, s(1.0)));
    let mut stage = film(&[(0.0, 4.0), (10.0, 12.0)]);
    let both = [clip("v1/v1_0"), clip("v1/v1_1")];
    let slow = json!({"clips": [both[1]], "speed": 50.0});
    run(&mut stage, "clip.set_speed", slow);
    run(
        &mut stage,
        "clip.set_speed",
        json!({"clips": both, "reverse": true}),
    );
    let t = read(&stage);
    let place = |i: usize| t.clip(&p(&both[i])).unwrap().1.place;
    assert_eq!((place(0).speed, place(1).speed), (100.0, 50.0));
    assert!(place(0).reverse && place(1).reverse);
    let mut stage = film(&[(0.0, 4.0)]);
    let none = json!({"clips": [clip("v1/v1_0")], "speed": 0.0});
    assert!(try_run(&mut stage, "clip.set_speed", none).is_err());
}

#[test]
fn nesting() {
    let mut stage = film(&[(0.0, 2.0), (2.0, 5.0), (6.0, 8.0)]);
    edit(&mut stage, |tx| {
        place(tx, "v2/title", 3.0, 7.0);
        set(
            tx,
            &clip("v1/v1_1"),
            "transform:opacity",
            Value::Float(40.0),
        );
    });
    let before = read(&stage);
    let shown = |t: &Timeline, at: f64| -> Vec<(f64, f64)> {
        let frame = t.frame_at(s(at));
        let video = frame.video.iter();
        video
            .map(|i| (i.clip_time.as_seconds(), i.clip.place.speed))
            .collect()
    };
    let nest = json!({"clips": [clip("v1/v1_1"), clip("v2/title")], "name": "Opening"});
    let made = run(&mut stage, "clip.nest", nest);
    assert_eq!(made["sequence"], "/sequences/Opening");
    let t = read(&stage);
    // From 2 s to 7 s; what was not chosen there is covered.
    assert_eq!(
        picture(&t),
        ["v1: 0-2@1 2-7@0 7-8@2", "a1: 0-2@1 2-7@0 7-8@2"]
    );
    let own = t.clip(&p(&names(&t, "v1")[1])).unwrap().1;
    assert_eq!(own.source, Some(p("/sequences/Opening")));
    assert_eq!(t.linked(&own.path).len(), 2);
    let inner = Timeline::read(&stage, &p("/sequences/Opening")).unwrap();
    assert_eq!(
        (inner.sequence.frame_rate, inner.sequence.size),
        (before.sequence.frame_rate, [1920, 1080])
    );
    assert_eq!(inner.duration(), s(5.0));
    // The same pictures at the same time, two seconds earlier inside.
    for at in [2.0, 3.0, 4.5] {
        assert_eq!(shown(&inner, at - 2.0), shown(&before, at), "{at}");
    }
    let opacity = inner.clips().filter(|(_, c)| {
        stage.prim(&c.path).unwrap().value("transform:opacity") == Some(&Value::Float(40.0))
    });
    assert_eq!(opacity.count(), 1);
    undone(&mut stage, &before);
    // Not itself in itself.
    let again = json!({"source": SEQUENCE, "at": 0, "video": "/sequences/Opening/video"});
    assert!(
        try_run(&mut stage, "clip.place", again)
            .unwrap_err()
            .contains("itself")
    );
}

/// A part of a sequence as one of its own, and the clips stay as they are.
#[test]
fn a_part_as_a_sequence() {
    let mut stage = film(&[(0.0, 2.0), (2.0, 5.0), (6.0, 8.0)]);
    edit(&mut stage, |tx| {
        place(tx, "v2/title", 3.0, 7.0);
        transition(tx, "v1/v1_0/transition_out", 0.4, 0.0, true);
        transition(tx, "v1/v1_1/transition_in", 0.0, 0.4, true);
    });
    let before = read(&stage);
    let all = ["v1/v1_0", "a1/a1_0", "v1/v1_1", "a1/a1_1", "v2/title"].map(clip);
    let some = json!({"clips": all, "name": "Part", "range": [s(1.0), s(6.0)]});
    let made = run(&mut stage, "sequence.from_clips", some);
    assert_eq!(made["clips"].as_array().unwrap().len(), 5);
    assert_eq!(picture(&read(&stage)), picture(&before));
    let part = Timeline::read(&stage, &p(made["sequence"].as_str().unwrap())).unwrap();
    let there: Vec<_> = picture(&part);
    let there: Vec<_> = there.iter().filter_map(|t| t.split_once(':')).collect();
    let there: Vec<_> = there.iter().map(|(_, clips)| *clips).collect();
    assert_eq!(there, [" 0-1@2 1-4@1", " 2-5@1", " 0-1@2 1-4@1"]);
    let first = &part.tracks[0].clips()[0];
    // The end that came along brought its transition.
    assert!(first.transition_out.is_some() && first.transition_in.is_none());
    assert_eq!(part.linked(&first.path).len(), 2);
    undone(&mut stage, &before);
    // Clips alone begin with the first of them.
    let made = run(
        &mut stage,
        "sequence.from_clips",
        json!({"clips": [clip("v1/v1_2")], "name": "Part"}),
    );
    assert_eq!(made["sequence"], "/sequences/Part_2");
    let part = Timeline::read(&stage, &p("/sequences/Part_2")).unwrap();
    assert_eq!((part.tracks.len(), part.duration()), (1, s(2.0)));
}

/// Another source in the same place: where a clip is and what it was given stays.
#[test]
fn replacing() {
    let mut stage = film(&[(0.0, 4.0), (4.0, 8.0)]);
    let own = clip("v1/v1_0");
    edit(&mut stage, |tx| {
        let large = [("width", Value::Int(400)), ("height", Value::Int(400))];
        create(tx, "/other", PrimType::ASSET, &large);
        for (side, n) in [("width", 200), ("height", 100)] {
            set(tx, "/film", side, Value::Int(n));
        }
        let anchor = Value::Vec2([100.0, 50.0]);
        set(tx, &own, "transform:anchor_point", anchor);
        set(tx, &own, "frame_hold", Value::Enum("in".into()));
        set(tx, &own, "name", Value::String("of the film".into()));
        let keys = [(1.0, 0.0), (2.0, 100.0)];
        let keys = keys.map(|(t, v)| (s(t), Keyframe::linear(Value::Float(v))));
        let spec = AttrSpec {
            keyframes: keys.into_iter().collect(),
            ..AttrSpec::default()
        };
        tx.apply(Op::SetAttr {
            path: p(&own),
            attr: "transform:opacity".into(),
            spec: Some(spec),
        })
        .unwrap();
    });
    let before = read(&stage);
    let there = ["v1: 0-4@3 4-8@1", "a1: 0-4@1 4-8@1"];
    // It has no sound: that stays. The same twice: by its beginning and by a time in it.
    for params in [
        json!({"clips": [own], "source": "/other", "shows": s(3.0)}),
        json!({"clips": [own], "source": "/other", "shows": s(5.0), "at": s(2.0)}),
    ] {
        let made = run(&mut stage, "clip.replace", params);
        assert_eq!(made["clips"], json!([own]));
        let t = read(&stage);
        assert_eq!(picture(&t), there);
        let is = t.clip(&p(&own)).unwrap().1.clone();
        assert_eq!((is.source.clone(), is.hold), (Some(p("/other")), None));
        assert_eq!(is.name, "");
        let view = stage.prim(&p(&own)).unwrap();
        let keys = view.attr("transform:opacity").unwrap().keyframes.keys();
        assert_eq!(keys.copied().collect::<Vec<_>>(), [s(3.0), s(4.0)]);
        let anchor = view.value("transform:anchor_point").cloned();
        assert_eq!(anchor, Some(Value::Vec2([200.0, 200.0])));
        let author = AuthorId::new("user:test").unwrap();
        stage.undo(&author).unwrap();
        assert_eq!(picture(&read(&stage)), picture(&before));
    }
    // Not itself in itself, and a sound cannot show a still.
    for (clips, source) in [(&own, SEQUENCE), (&clip("a1/a1_0"), "/still")] {
        let params = json!({"clips": [clips], "source": source, "linked": false});
        assert!(try_run(&mut stage, "clip.replace", params).is_err());
    }
}

/// What the timeline shows while something is dragged is what is there when it
/// is let go: thousands of edits, one after the other.
#[test]
fn what_is_shown_is_what_is_written() {
    let mut stage = film(&[(0.0, 3.0), (3.0, 6.0), (8.0, 10.0), (10.0, 12.0)]);
    edit(&mut stage, |tx| {
        transition(tx, "v1/v1_1/transition_in", 0.4, 0.6, false);
        place(tx, "v2/title", 2.0, 5.0);
        place(tx, "a2/music", 0.0, 12.0);
    });
    let author = AuthorId::new("user:test").unwrap();
    let mut random = 11_u64;
    let mut next = |below: usize| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (random >> 33) as usize % below
    };
    let mut t = read(&stage);
    let mut done = 0;
    for step in 0..600 {
        let all: Vec<_> = t.clips().map(|(_, c)| c.path.clone()).collect();
        let time = Time(next(300) as i64 * FRAME);
        let by = Time((next(200) as i64 - 100) * FRAME);
        let plan = {
            let mut draft = Draft::new(&stage, &t);
            let one = all
                .get(next(all.len().max(1)))
                .cloned()
                .into_iter()
                .collect::<Vec<_>>();
            let (linked, sync) = (next(3) > 0, next(3) > 0);
            let way = [Way::Overwrite, Way::Insert][next(2)];
            let trims = [Trim::Regular, Trim::Ripple, Trim::Roll][next(3)];
            let edge = [Edge::In, Edge::Out][next(2)];
            let (video, audio) = (
                p(&clip(["v1", "v2"][next(2)])),
                p(&clip(["a1", "a2"][next(2)])),
            );
            let film = p("/film");
            let what = if one.is_empty() { 0 } else { next(9) };
            let said = match what {
                0 => {
                    let put = bae_edit::Put {
                        source: &film,
                        at: time,
                        source_in: s(1.0),
                        duration: Time((1 + next(60) as i64) * FRAME),
                        speed: 100.0,
                        video: Some(&video),
                        audio: linked.then_some(&audio),
                    };
                    draft.put_source(&put, way, sync).map(|_| ())
                }
                1 => draft
                    .move_clips(&Move {
                        clips: &one,
                        linked,
                        by,
                        up: next(3) as i32 - 1,
                        of: None,
                        way,
                        copies: next(4) == 0,
                        extract: next(4) == 0,
                    })
                    .map(|_| ()),
                2 | 3 => draft
                    .trim(&[(one[0].clone(), edge)], linked, by, trims, sync)
                    .map(|_| ()),
                4 => draft.slip(&one, linked, by).map(|_| ()),
                5 => draft.razor(None, time, linked).map(|_| ()),
                6 => draft.slide(&one[0], linked, by).map(|_| ()),
                7 => {
                    let speed = [25.0, 90.5, 100.0, 300.0][next(4)];
                    {
                        let how = Retime {
                            speed: Some(speed),
                            reverse: Some(next(3) == 0),
                            ..Retime::default()
                        };
                        draft.retime(&one, linked, how, next(2) == 0, sync)
                    }
                }
                _ => draft.delete(&one, linked, next(2) == 0, sync),
            };
            if said.is_err() {
                continue;
            }
            draft.plan()
        };
        let shown = plan.on(&t);
        let written = stage.transact(&author, "edit", |tx| plan.write(tx));
        written.unwrap();
        assert!(t.refresh(&stage));
        assert_eq!(t, read(&stage), "step {step}");
        assert_eq!(picture(&shown), picture(&t), "step {step}: {plan:?}");
        let links = |t: &Timeline| -> Vec<_> {
            let mut all: Vec<_> = t
                .clips()
                .map(|(_, c)| (c.path.clone(), c.link.clone(), c.transition_in.is_some()))
                .collect();
            all.sort();
            all
        };
        assert_eq!(links(&shown), links(&t), "step {step}");
        // One person's edits never leave clips over each other, nor empty ones.
        for track in &t.tracks {
            for pair in track.clips().windows(2) {
                assert!(
                    pair[0].place.end() <= pair[1].place.start(),
                    "step {step}: {plan:?}"
                );
            }
            for c in track.clips() {
                assert!(c.place.duration() > Time::ZERO && c.place.start() >= Time::ZERO);
                assert_eq!(c.place.start().0 % FRAME, 0);
                assert_eq!(c.place.end().0 % FRAME, 0);
            }
        }
        done += 1;
    }
    assert!(done > 450, "{done}");
}

/// Copied clips come back with all they have: at another place, on higher tracks that are made for
/// them, and after what was copied is gone.
#[test]
fn copied_clips_are_pasted() {
    let mut stage = project();
    for at in [0.0, 4.0] {
        let how = json!({
            "source": "/film", "source_in": s(1.0), "source_out": s(5.0), "at": s(at),
            "video": clip("v1"), "audio": clip("a1"),
        });
        run(&mut stage, "clip.place", how);
    }
    let t = read(&stage);
    let second = |track: usize| t.tracks[track].clips()[1].path.clone();
    let all = [second(0), second(2)];
    let name = format!("v1/{}", all[0].name());
    edit(&mut stage, |tx| {
        set(tx, &clip(&name), "transform:opacity", Value::Float(40.0));
        common::transition(tx, &format!("{name}/transition_in"), 0.5, 0.5, false);
    });
    // One over the cut stays there unless both clips of it are copied (PR-TIMELINE-054).
    let t = read(&stage);
    assert!(
        bae_edit::copied(&stage, &t, &all)[0]
            .clip
            .children
            .is_empty()
    );
    let both = [t.tracks[0].clips()[0].path.clone(), all[0].clone()];
    assert_eq!(
        bae_edit::copied(&stage, &t, &both)[1].clip.children.len(),
        1
    );
    edit(&mut stage, |tx| {
        let own = Value::Enum("own".into());
        set(tx, &clip(&format!("{name}/transition_in")), "sides", own);
    });
    let t = read(&stage);
    let kept = bae_edit::copied(&stage, &t, &all);
    let kinds: Vec<_> = kept.iter().map(|c| (c.kind.as_str(), c.up)).collect();
    assert_eq!(kinds, [("video", 0), ("audio", 0)]);
    let was = t.clip(&all[0]).unwrap().1.clone();
    run(&mut stage, "clip.delete", json!({"clips": all}));

    let how = json!({
        "sequence": SEQUENCE, "at": s(20.0), "clips": kept, "video": clip("v2"),
    });
    let done = run(&mut stage, "clip.paste", how);
    let t = read(&stage);
    let new = p(done["clips"][0].as_str().unwrap());
    let (track, new) = t.clip(&new).unwrap();
    assert_eq!(t.tracks[track].info.path, p(&clip("v2")));
    assert_eq!(new.place.start(), s(20.0));
    assert_eq!(new.place.duration(), was.place.duration());
    assert_eq!(
        new.place.source_range(s(0.04)),
        was.place.source_range(s(0.04))
    );
    assert_eq!(new.source, was.source);
    let long = |c: &bae_edit::query::Clip| c.transition_in.as_ref().map(|t| (t.before, t.after));
    assert_eq!(long(new), Some((s(0.5), s(0.5))));
    let view = stage.prim(&new.path).unwrap();
    let opacity = view.value("transform:opacity").and_then(Value::as_f64);
    assert_eq!(opacity, Some(40.0));
    // Its sound is linked with it again, and with nothing else.
    assert_eq!(t.linked(&new.path).len(), 2);

    // Above the highest track one is made; what is there goes later.
    let higher = json!({"kind": "video", "up": 1, "after": s(0.0), "clip": kept[0].clip});
    let how = json!({
        "sequence": SEQUENCE, "at": s(0.0), "clips": [higher], "video": clip("v2"),
        "mode": "insert",
    });
    run(&mut stage, "clip.paste", how);
    let t = read(&stage);
    let is = |t: &&bae_edit::Track| t.info.kind == bae_edit::query::TrackKind::Video;
    let videos: Vec<_> = t.tracks.iter().filter(is).collect();
    assert_eq!(videos.len(), 3);
    assert_eq!(videos[2].clips()[0].place.start(), s(0.0));
    assert_eq!(videos[0].clips()[0].place.start(), s(4.0));
}

/// PR-TIMELINE-163 to 176: the picture has a longer gap than the sound; closed goes what both have.
#[test]
fn gaps_are_closed() {
    let mut stage = project();
    edit(&mut stage, |tx| {
        for (track, clips) in [
            ("v1", [(0.0, 8.0), (24.0, 32.0)]),
            ("a1", [(0.0, 16.0), (24.0, 32.0)]),
        ] {
            for (i, (from, to)) in clips.iter().enumerate() {
                place(tx, &format!("{track}/{track}_{i}"), *from, *to);
            }
        }
    });
    let starts = |stage: &Stage| -> Vec<f64> {
        let t = read(stage);
        t.clips()
            .map(|(_, c)| c.place.start().as_seconds())
            .collect()
    };
    let t = read(&stage);
    let common: Vec<_> = t
        .gaps(|_| true)
        .into_iter()
        .map(|g| (g.start, g.end))
        .collect();
    assert_eq!(common, [(s(16.0), s(24.0))]);
    let v1 = t
        .tracks
        .iter()
        .position(|t| t.info.path.name() == "v1")
        .unwrap();
    assert_eq!(t.gap_at(v1, s(20.0)).map(|g| g.start), Some(s(8.0)));
    assert!(t.gap_at(v1, s(40.0)).is_none());
    let one = |at: f64| json!({"sequence": SEQUENCE, "track": t.tracks[v1].info.path, "at": s(at)});
    let author = AuthorId::new("user:test").unwrap();
    for params in [json!({ "sequence": SEQUENCE }), one(20.0)] {
        run(&mut stage, "gap.close", params);
        assert_eq!(starts(&stage), [0.0, 16.0, 0.0, 16.0]);
        assert!(stage.undo(&author).is_some());
    }
    assert!(stage.redo(&author).is_some());
    // The gap that is left is none for the sound under it.
    assert!(try_run(&mut stage, "gap.close", one(9.0)).is_err());
}

/// A marker of the sequence behind what goes or comes goes along; one in what goes stays
/// (PR-TIMELINE-302 to 306, measured with Ripple Delete).
#[test]
fn markers_go_along_with_what_ripples() {
    let after = |command: &str, params: serde_json::Value| {
        let mut stage = film(&[(0.0, 4.0), (4.0, 8.0), (9.0, 10.0)]);
        edit(&mut stage, |tx| {
            create(tx, clip("markers").as_str(), PrimType::FOLDER, &[]);
            for (i, time) in [1.0, 6.0, 9.5].into_iter().enumerate() {
                let path = format!("{}/m{i}", clip("markers"));
                create(
                    tx,
                    &path,
                    PrimType::MARKER,
                    &[("time", Value::Time(s(time)))],
                );
            }
        });
        run(&mut stage, command, params);
        let all = bae_edit::query::markers(&stage, &p(SEQUENCE));
        all.iter().map(|m| m.time.as_seconds()).collect::<Vec<_>>()
    };
    let second = clip("v1/v1_1");
    let delete = json!({"clips": [second], "ripple": true});
    assert_eq!(after("clip.delete", delete), [1.0, 5.5, 6.0]);
    let stay = json!({"clips": [second], "ripple": true, "markers": false});
    assert_eq!(after("clip.delete", stay), [1.0, 6.0, 9.5]);
    let gap = json!({"clips": [second]});
    assert_eq!(after("clip.delete", gap), [1.0, 6.0, 9.5]);
    let close = json!({"sequence": SEQUENCE, "track": clip("v1"), "at": s(8.5)});
    assert_eq!(after("gap.close", close), [1.0, 6.0, 8.5]);
    let trim = |by: f64| {
        let ends = [json!({"clip": second, "edge": "out"})];
        json!({"ends": ends, "by": s(by), "mode": "ripple"})
    };
    assert_eq!(after("clip.trim", trim(-1.0)), [1.0, 6.0, 8.5]);
    assert_eq!(after("clip.trim", trim(1.0)), [1.0, 6.0, 10.5]);
    let insert = json!({"clips": [clip("v1/v1_2")], "by": s(-5.0), "mode": "insert"});
    assert_eq!(after("clip.move", insert), [1.0, 7.0, 10.5]);
}

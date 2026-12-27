//! Captions: their tracks, what they say and how they look.

mod common;

use bae_edit::captions::{Look, cues};
use bae_edit::query::TrackKind;
use bae_edit::{Timeline, copied};
use bae_model::{AuthorId, PrimPath, Stage, Time, Value};
use common::{SEQUENCE, edit, p, place, project, read, run, s, set, try_run};
use serde_json::{Value as Json, json};

/// What the first caption track says: from and to in seconds.
fn said(t: &Timeline) -> Vec<(f64, f64, String)> {
    let track = t.tracks.iter().find(|t| t.info.kind == TrackKind::Caption);
    let all = cues(t, &track.unwrap().info.path).into_iter();
    all.map(|c| (c.from.as_seconds(), c.to.as_seconds(), c.text))
        .collect()
}

fn line(from: f64, to: f64, text: &str) -> (f64, f64, String) {
    (from, to, text.to_owned())
}

fn undo(stage: &mut Stage) {
    assert!(stage.undo(&AuthorId::new("user:test").unwrap()).is_some());
}

fn clips(made: &Json) -> Vec<PrimPath> {
    let all = made["clips"].as_array().unwrap().iter();
    all.map(|c| p(c.as_str().unwrap())).collect()
}

const FILE: &str = "1\n00:00:01,000 --> 00:00:02,510\n做动画的人\n\n2\n00:00:02,500 --> 00:00:04,000\n应该把时间花在动画上\n\n3\n00:00:06,000 --> 00:00:06,001\n短\n";

#[test]
fn one_at_the_playhead() {
    let mut stage = project();
    let add = |at: f64| json!({"sequence": SEQUENCE, "at": s(at), "text": "新建字幕"});
    // Without a track there is one then: over the pictures, and one step to undo.
    let made = run(&mut stage, "caption.add", add(2.0));
    let t = read(&stage);
    let kinds: Vec<_> = t.tracks.iter().map(|t| t.info.kind.as_str()).collect();
    assert_eq!(kinds, ["video", "video", "audio", "audio", "caption"]);
    assert_eq!(said(&t), [line(2.0, 5.0, "新建字幕")]);
    assert_eq!(t.frame_at(s(3.0)).captions.len(), 1);
    assert!(t.frame_at(s(3.0)).video.is_empty());
    // Not over another one, and not into it.
    assert!(try_run(&mut stage, "caption.add", add(4.0)).is_err());
    run(&mut stage, "caption.add", add(1.0));
    let t = read(&stage);
    assert_eq!(said(&t)[0], line(1.0, 2.0, "新建字幕"));
    assert_eq!(t.tracks.len(), 5);
    undo(&mut stage);
    undo(&mut stage);
    assert_eq!(read(&stage).tracks.len(), 4);

    let track = p(made["track"].as_str().unwrap());
    let wrong =
        json!({"sequence": SEQUENCE, "track": format!("{SEQUENCE}/v1"), "at": s(0.0), "text": "x"});
    assert!(try_run(&mut stage, "caption.add", wrong).is_err());
    run(&mut stage, "caption.add", add(2.0));
    run(
        &mut stage,
        "track.set",
        json!({"track": track, "locked": true}),
    );
    assert!(try_run(&mut stage, "caption.add", add(8.0)).is_err());
}

#[test]
fn a_file_comes_and_goes() {
    let mut stage = project();
    let import = json!({"sequence": SEQUENCE, "file": FILE});
    let made = run(&mut stage, "caption.import", import.clone());
    let clips = clips(&made);
    let t = read(&stage);
    let all = [
        line(1.0, 2.52, "做动画的人"),
        line(2.52, 4.0, "应该把时间花在动画上"),
        // (A frame at least.)
        line(6.0, 6.04, "短"),
    ];
    assert_eq!(said(&t), all);
    let track = p(made["track"].as_str().unwrap());
    let file = bae_edit::srt::write(&cues(&t, &track));
    assert_eq!(bae_edit::srt::read(&file), cues(&t, &track));

    // Another file in its place; and one beside it.
    let other = json!({"sequence": SEQUENCE, "track": track, "at": s(10.0), "file": "1\n00:00:00,000 --> 00:00:01,000\na\n\n2\n00:00:00,000 --> 00:00:02,000\nb"});
    run(&mut stage, "caption.import", other);
    assert_eq!(said(&read(&stage)), [line(10.0, 12.0, "a\nb")]);
    undo(&mut stage);
    run(&mut stage, "caption.import", import);
    assert_eq!(read(&stage).tracks.len(), 6);
    assert!(
        try_run(
            &mut stage,
            "caption.import",
            json!({"sequence": SEQUENCE, "file": "no"})
        )
        .is_err()
    );

    // They are clips: trimmed, moved, cut and deleted as all are.
    let trim = json!({"ends": [{"clip": clips[2], "edge": "out"}], "by": s(1.0)});
    run(&mut stage, "clip.trim", trim);
    run(
        &mut stage,
        "clip.move",
        json!({"clips": [clips[0]], "by": s(-1.0)}),
    );
    run(&mut stage, "clip.delete", json!({"clips": [clips[1]]}));
    assert_eq!(
        said(&read(&stage)),
        [line(0.0, 1.52, "做动画的人"), line(6.0, 7.04, "短")]
    );
}

#[test]
fn they_are_written_split_and_merged() {
    let mut stage = project();
    let made = run(
        &mut stage,
        "caption.import",
        json!({"sequence": SEQUENCE, "file": FILE}),
    );
    let all = clips(&made);
    let write =
        json!({"captions": [{"clip": all[0], "text": "一\r\n二"}, {"clip": all[2], "text": "三"}]});
    run(&mut stage, "caption.write", write);
    assert_eq!(said(&read(&stage))[0].2, "一\n二");
    assert_eq!(said(&read(&stage))[2].2, "三");
    undo(&mut stage);
    assert_eq!(said(&read(&stage))[0].2, "做动画的人");

    let split = json!({"clip": all[1], "at": s(3.0), "texts": ["应该把时间", "花在动画上"]});
    let halves = clips(&run(&mut stage, "caption.split", split));
    assert_eq!(
        said(&read(&stage))[1..3],
        [line(2.52, 3.0, "应该把时间"), line(3.0, 4.0, "花在动画上")]
    );
    // (One of a single frame has no middle.)
    assert!(try_run(&mut stage, "caption.split", json!({"clip": all[2]})).is_err());
    // Back to one, whatever order they are named in; not over one in between.
    let apart = json!({"clips": [all[0], halves[1]]});
    assert!(try_run(&mut stage, "caption.merge", apart).is_err());
    let merge = json!({"clips": [halves[1], halves[0]]});
    run(&mut stage, "caption.merge", merge);
    assert_eq!(
        said(&read(&stage))[1],
        line(2.52, 4.0, "应该把时间 花在动画上")
    );
    assert_eq!(said(&read(&stage)).len(), 3);

    // What is no caption is not taken for one.
    edit(&mut stage, |tx| place(tx, "v1/film", 0.0, 1.0));
    let film = format!("{SEQUENCE}/v1/film");
    let write = json!({"captions": [{"clip": film, "text": "x"}]});
    assert!(try_run(&mut stage, "caption.write", write).is_err());
}

#[test]
fn how_they_look() {
    let mut stage = project();
    let made = run(
        &mut stage,
        "caption.import",
        json!({"sequence": SEQUENCE, "file": FILE}),
    );
    let (all, track) = (clips(&made), p(made["track"].as_str().unwrap()));
    let look = |stage: &Stage, of: &PrimPath| Look::of(stage, of, &read(stage).sequence);
    assert_eq!(look(&stage, &all[0]).area, "bottom");
    let ink = [0.227, 0.231, 0.286, 1.0];
    let style = json!({"of": [track], "size": 42.0, "stroke": 7.5, "stroke_color": ink, "shadow_blur": 0.0});
    run(&mut stage, "caption.style", style);
    let own = look(&stage, &all[0]);
    assert_eq!(
        (own.text.style.font_size, own.text.style.stroke_color),
        (42.0, Some(ink))
    );
    assert_eq!(own.shadow.unwrap().blur, 0.0);
    // One of them says it otherwise; the outline is off, its color stays known.
    run(
        &mut stage,
        "caption.style",
        json!({"of": [all[1]], "stroke": 0.0, "area": "top", "shadow": false}),
    );
    let other = look(&stage, &all[1]);
    assert_eq!(
        (other.text.style.font_size, other.text.style.stroke_color),
        (42.0, None)
    );
    assert_eq!((other.area.as_str(), other.shadow), ("top", None));
    assert_eq!(look(&stage, &all[0]), own);
    run(
        &mut stage,
        "caption.style",
        json!({"of": [all[1]], "stroke": 2.0}),
    );
    assert_eq!(look(&stage, &all[1]).text.style.stroke_color, Some(ink));
    // All again as the track, and it as it was new.
    run(
        &mut stage,
        "caption.style",
        json!({"of": [track], "all": true, "size": 50.0}),
    );
    assert_eq!(look(&stage, &all[1]).text.style.font_size, 50.0);
    assert_eq!(look(&stage, &all[1]).area, "bottom");
    run(
        &mut stage,
        "caption.style",
        json!({"of": [track], "reset": true}),
    );
    assert_eq!(look(&stage, &all[0]).text.style.font_size, 48.0);
    assert!(
        try_run(
            &mut stage,
            "caption.style",
            json!({"of": [format!("{SEQUENCE}/v1")], "size": 1.0})
        )
        .is_err()
    );

    // On a frame twice as large they are twice as large.
    edit(&mut stage, |tx| {
        set(tx, SEQUENCE, "width", Value::Int(3840));
        set(tx, SEQUENCE, "height", Value::Int(2160));
    });
    assert_eq!(look(&stage, &all[0]).text.style.font_size, 96.0);
}

#[test]
fn they_are_copied_with_what_they_say() {
    let mut stage = project();
    let made = run(
        &mut stage,
        "caption.import",
        json!({"sequence": SEQUENCE, "file": FILE}),
    );
    let all = clips(&made);
    run(
        &mut stage,
        "caption.style",
        json!({"of": [all[0]], "size": 60.0}),
    );
    let t = read(&stage);
    let taken = copied(&stage, &t, &all[..2]);
    let paste = json!({"sequence": SEQUENCE, "at": s(20.0), "clips": taken});
    let pasted = clips(&run(&mut stage, "clip.paste", paste));
    let t = read(&stage);
    assert_eq!(said(&t)[3], line(20.0, 21.52, "做动画的人"));
    assert_eq!(said(&t).len(), 5);
    assert_eq!(
        Look::of(&stage, &pasted[0], &t.sequence)
            .text
            .style
            .font_size,
        60.0
    );
    // Where there are none a track is made.
    run(&mut stage, "sequence.create", json!({"name": "other"}));
    let paste = json!({"sequence": "/sequences/other", "at": Time::ZERO, "clips": taken});
    run(&mut stage, "clip.paste", paste);
    let other = Timeline::read(&stage, &p("/sequences/other")).unwrap();
    assert_eq!(said(&other)[0].2, "做动画的人");
}

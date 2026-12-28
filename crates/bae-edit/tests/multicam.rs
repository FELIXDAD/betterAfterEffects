//! Cameras laid over each other, and which of them is seen.

mod common;

use bae_edit::multicam::{angle, audio_angle, cameras};
use bae_edit::{Timeline, query};
use bae_model::{PrimPath, PrimType, Stage, Value};
use common::{clip, create, edit, names, p, picture, project, read, run, s, try_run};
use serde_json::{Value as Json, json};

/// `/film` and a second camera of eight seconds that began two seconds later.
fn two(sounds: &str) -> (Stage, PrimPath) {
    let mut stage = project();
    edit(&mut stage, |tx| {
        let own = [
            ("duration", Value::Time(s(8.0))),
            ("has_audio", Value::Bool(true)),
        ];
        create(tx, "/other", PrimType::ASSET, &own);
    });
    let cameras = json!([
        {"source": "/film", "sync": s(3.0), "name": "Wide"},
        {"source": "/other", "sync": s(1.0)},
    ]);
    let new = json!({"name": "Talk", "cameras": cameras, "sounds": sounds});
    let made = run(&mut stage, "multicam.create", new);
    (stage, p(made["sequence"].as_str().unwrap()))
}

/// Four seconds of it from its third on, in the cut.
fn put(stage: &mut Stage, talk: &PrimPath) -> (PrimPath, PrimPath) {
    let params = json!({
        "source": talk, "source_in": s(3.0), "source_out": s(7.0), "at": s(1.0),
        "video": clip("v1"), "audio": clip("a1"),
    });
    let made = run(stage, "clip.place", params);
    let path = |i: usize| p(made["clips"][i].as_str().unwrap());
    (path(0), path(1))
}

fn seen(stage: &Stage) -> Vec<Option<usize>> {
    let t = read(stage);
    t.tracks[0].clips().iter().map(|c| c.camera).collect()
}

#[test]
fn the_same_moment_is_over_each_other() {
    let (mut stage, talk) = two("camera_1");
    let t = Timeline::read(&stage, &talk).unwrap();
    assert_eq!(
        picture(&t),
        [
            "video: 0-10@0",
            "video_2: 2-10@0",
            "audio: 0-10@0",
            "audio_2: 2-10@0"
        ]
    );
    let called: Vec<&str> = t.tracks.iter().map(|t| t.info.name.as_str()).collect();
    assert_eq!(called, ["Wide", "Camera 2", "Wide", "Camera 2"]);
    let muted: Vec<bool> = t.tracks.iter().map(|t| t.info.muted).collect();
    assert_eq!(muted, [false, false, false, true]);
    assert_eq!(cameras(&stage, &talk).len(), 2);
    let nobody = json!({"name": "x", "cameras": []});
    assert!(try_run(&mut stage, "multicam.create", nobody).is_err());
}

#[test]
fn another_camera_from_a_time_on() {
    let (mut stage, talk) = two("camera_1");
    let (film, sound) = put(&mut stage, &talk);
    assert_eq!(seen(&stage), [Some(1)]);
    let to = |stage: &mut Stage, clip: &PrimPath, camera: usize, at: Json| {
        let params = json!({"clips": [clip], "camera": camera, "at": at});
        try_run(stage, "multicam.switch", params)
    };
    to(&mut stage, &film, 2, json!(s(3.0))).unwrap();
    assert_eq!(picture(&read(&stage)), ["v1: 1-3@3 3-5@5", "a1: 1-5@3"]);
    assert_eq!(seen(&stage), [Some(1), Some(2)]);
    // The sound is not cut, and both parts are linked with it.
    let t = read(&stage);
    assert_eq!(t.linked(&sound).len(), 3);
    // To the one it is, and to one there is not.
    let before = picture(&read(&stage));
    to(&mut stage, &film, 1, json!(s(2.0))).unwrap();
    assert_eq!(picture(&read(&stage)), before);
    assert!(to(&mut stage, &film, 3, Json::Null).is_err());
    // Without a time all of it.
    to(&mut stage, &film, 2, Json::Null).unwrap();
    assert_eq!(seen(&stage), [Some(2), Some(2)]);
    assert_eq!(angle(&stage, &film), cameras(&stage, &talk).pop());
    assert_eq!(audio_angle(&stage, &sound), None);
}

#[test]
fn the_sound_goes_along_where_each_has_its_own() {
    let (mut stage, talk) = two("switch");
    let (film, sound) = put(&mut stage, &talk);
    let heard = |stage: &Stage| -> Vec<String> {
        let t = read(stage);
        let own = t.tracks[2].clips().iter();
        own.map(|c| audio_angle(stage, &c.path).unwrap().name().to_owned())
            .collect()
    };
    assert_eq!(heard(&stage), ["audio"]);
    let params = json!({"clips": [film], "camera": 2, "at": s(3.0)});
    run(&mut stage, "multicam.switch", params);
    assert_eq!(
        picture(&read(&stage)),
        ["v1: 1-3@3 3-5@5", "a1: 1-3@3 3-5@5"]
    );
    assert_eq!(heard(&stage), ["audio", "audio_2"]);
    let t = read(&stage);
    assert_eq!(t.linked(&sound).len(), 2);
    let later = p(&names(&t, "a1")[1]);
    assert_eq!(t.linked(&later).len(), 2);
}

#[test]
fn flattened_it_is_the_footage() {
    let (mut stage, talk) = two("camera_1");
    let (film, _) = put(&mut stage, &talk);
    let params = json!({"clips": [film], "camera": 2, "at": s(3.0)});
    run(&mut stage, "multicam.switch", params);
    let all = names(&read(&stage), "v1");
    run(&mut stage, "multicam.flatten", json!({"clips": all}));
    // (The second camera is two seconds behind.)
    assert_eq!(picture(&read(&stage)), ["v1: 1-3@3 3-5@3", "a1: 1-5@3"]);
    let t = read(&stage);
    let shows: Vec<PrimPath> = t.clips().filter_map(|(_, c)| c.source.clone()).collect();
    assert_eq!(shows, [p("/film"), p("/other"), p("/film")]);
    assert!(t.clips().all(|(_, c)| c.camera.is_none()));
    assert!(query::is_sequence(&stage, &talk));
    let again = json!({"clips": [film]});
    assert!(try_run(&mut stage, "multicam.flatten", again).is_err());
}

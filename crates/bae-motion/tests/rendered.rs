//! Render and Replace: a clip shows its film at the same times, twice over, and is given back
//! what it showed.

use bae_edit::Timeline;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, Value};
use serde_json::{Value as Json, json};

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

#[test]
fn a_clip_shows_its_film() {
    let folder = std::env::temp_dir().join(format!("bae-rendered-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_edit::register_commands(&mut commands).unwrap();
    bae_motion::register_commands(&mut commands);
    let author = AuthorId::new("user:test").unwrap();
    let mut stage = Stage::new();
    let run = |stage: &mut Stage, id: &str, params: Json| {
        let done = commands.execute(stage, &author, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    };
    let size = json!({"width": 640, "height": 360, "fps": 25, "duration": s(20.0)});
    let comp = run(&mut stage, "comp.create", size)["path"].clone();
    let rate = json!({"num": 25, "den": 1});
    let new = json!({"name": "Cut", "frame_rate": rate});
    let made = run(&mut stage, "sequence.create", new);
    let place = json!({
        "source": comp, "at": s(3.0), "source_in": s(6.0), "source_out": s(10.0),
        "video": made["video_tracks"][0],
    });
    let clip = run(&mut stage, "clip.place", place)["clips"][0].clone();
    let sequence = PrimPath::new(made["sequence"].as_str().unwrap()).unwrap();
    let path = PrimPath::new(clip.as_str().unwrap()).unwrap();
    // What it shows, where it is, and what of that it shows there.
    let now = |stage: &Stage| {
        let t = Timeline::read(stage, &sequence).unwrap();
        let clip = t.clip(&path).unwrap().1.clone();
        let at = [clip.place.start(), clip.place.end()];
        let shows = at.map(|t| clip.place.clip_time(t).as_seconds());
        let source = clip.source.unwrap().to_string();
        (source, at.map(Time::as_seconds), shows)
    };
    let comp = comp.as_str().unwrap().to_owned();
    assert_eq!(now(&stage), (comp.clone(), [3.0, 7.0], [6.0, 10.0]));

    // A second more on both sides was rendered.
    let film = |name: &str| {
        let file = folder.join(name);
        std::fs::write(&file, name).unwrap();
        json!({"path": file, "attrs": {
            "kind": Value::Enum("footage".into()), "duration": Value::Time(s(6.0)),
            "has_video": Value::Bool(true),
        }})
    };
    let params = json!({"clip": clip, "file": film("a.mov"), "from": s(5.0)});
    let first = run(&mut stage, "clip.render_replace", params);
    let first = first.as_str().unwrap().to_owned();
    assert_eq!(now(&stage), (first.clone(), [3.0, 7.0], [1.0, 5.0]));
    let params = json!({"clip": clip, "file": film("b.mov"), "from": s(0.5)});
    let second = run(&mut stage, "clip.render_replace", params);
    let second = second.as_str().unwrap().to_owned();
    assert_eq!(now(&stage), (second, [3.0, 7.0], [0.5, 4.5]));
    let own = bae_motion::cleanup::unused_by(&stage, std::slice::from_ref(&sequence));
    assert!(own.iter().any(|p| p.to_string() == first), "{own:?}");
    assert!(own.iter().all(|p| p.to_string() != comp), "{own:?}");

    // Back to the comp, not to the first film.
    run(
        &mut stage,
        "clip.restore_rendered",
        json!({"clips": [clip]}),
    );
    assert_eq!(now(&stage), (comp.clone(), [3.0, 7.0], [6.0, 10.0]));
    run(
        &mut stage,
        "clip.restore_rendered",
        json!({"clips": [clip]}),
    );
    assert_eq!(now(&stage).0, comp);
    std::fs::remove_dir_all(&folder).unwrap();
}

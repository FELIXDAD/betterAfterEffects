//! A small sequence to try things on.

// Each test program uses a different part of it.
#![allow(dead_code)]

use bae_edit::Timeline;
use bae_model::{
    AuthorId, FrameRate, ModelError, Op, PrimPath, PrimType, Specifier, Stage, Time, Transaction,
    Value,
};

pub fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// Seconds.
pub fn s(n: f64) -> Time {
    Time::from_seconds(n)
}

pub const SEQUENCE: &str = "/sequences/cut";

pub fn edit(stage: &mut Stage, f: impl FnOnce(&mut Transaction<'_>)) {
    let author = AuthorId::new("user:test").unwrap();
    let done = stage.transact(&author, "test", |tx| {
        f(tx);
        Ok::<(), ModelError>(())
    });
    done.unwrap();
}

pub fn create(tx: &mut Transaction<'_>, path: &str, t: PrimType, attrs: &[(&str, Value)]) {
    let path = p(path);
    let op = Op::CreatePrim {
        path: path.clone(),
        specifier: Specifier::Def,
        prim_type: Some(t),
        index: None,
    };
    tx.apply(op).unwrap();
    for (attr, value) in attrs {
        set(tx, path.as_str(), attr, value.clone());
    }
}

pub fn set(tx: &mut Transaction<'_>, path: &str, attr: &str, value: Value) {
    let op = Op::SetValue {
        path: p(path),
        attr: attr.to_owned(),
        value: Some(value),
    };
    tx.apply(op).unwrap();
}

/// V1, V2, A1, A2 at 25 frames a second.
pub fn sequence() -> Stage {
    let mut stage = Stage::new();
    edit(&mut stage, |tx| {
        create(tx, "/sequences", PrimType::FOLDER, &[]);
        let rate = ("frame_rate", Value::FrameRate(FrameRate::FPS_25));
        create(tx, SEQUENCE, PrimType::SEQUENCE, &[rate]);
        for (name, kind) in [
            ("v1", "video"),
            ("v2", "video"),
            ("a1", "audio"),
            ("a2", "audio"),
        ] {
            let kind = ("track_kind", Value::Enum(kind.into()));
            create(tx, &format!("{SEQUENCE}/{name}"), PrimType::TRACK, &[kind]);
        }
    });
    stage
}

pub fn place(tx: &mut Transaction<'_>, clip: &str, from: f64, to: f64) {
    let clip = format!("{SEQUENCE}/{clip}");
    let times = [
        ("anchor", s(from)),
        ("anchor_source", s(1.0)),
        ("tail", s(to - from)),
    ];
    let times = times.map(|(a, t)| (a, Value::Time(t)));
    create(tx, &clip, PrimType::CLIP, &times);
}

pub fn transition(tx: &mut Transaction<'_>, at: &str, before: f64, after: f64, own: bool) {
    let attrs = [
        ("before", Value::Time(s(before))),
        ("after", Value::Time(s(after))),
        (
            "sides",
            Value::Enum(if own { "own" } else { "both" }.into()),
        ),
    ];
    create(
        tx,
        &format!("{SEQUENCE}/{at}"),
        PrimType::TRANSITION,
        &attrs,
    );
}

pub fn read(stage: &Stage) -> Timeline {
    Timeline::read(stage, &p(SEQUENCE)).unwrap()
}

/// V1, V2, A1, A2 and three sources: `/film` with sound, ten seconds long,
/// `/still` without a length and `/comp`.
pub fn project() -> Stage {
    let mut stage = sequence();
    edit(&mut stage, |tx| {
        let rate = ("frame_rate", Value::FrameRate(FrameRate::FPS_25));
        let long = ("duration", Value::Time(s(10.0)));
        let sound = ("has_audio", Value::Bool(true));
        create(
            tx,
            "/film",
            PrimType::ASSET,
            &[rate.clone(), long.clone(), sound],
        );
        create(tx, "/still", PrimType::ASSET, &[]);
        create(tx, "/comp", PrimType::COMP, &[rate, long]);
        create(tx, "/comp/layers", PrimType::FOLDER, &[]);
    });
    stage
}

pub fn commands() -> bae_model::CommandRegistry {
    let mut r = bae_model::CommandRegistry::new();
    bae_edit::register_commands(&mut r).unwrap();
    r
}

pub fn run(stage: &mut Stage, id: &str, params: serde_json::Value) -> serde_json::Value {
    try_run(stage, id, params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

pub fn try_run(
    stage: &mut Stage,
    id: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let author = AuthorId::new("user:test").unwrap();
    let done = commands().execute(stage, &author, id, params);
    done.map(|d| d.output).map_err(|e| e.to_string())
}

/// `/sequences/cut/v1/a` for `v1/a`.
pub fn clip(name: &str) -> String {
    format!("{SEQUENCE}/{name}")
}

/// Every clip of a track: from when to when, and what it shows at its start,
/// in seconds. By track: `v1: 0-4@1 5-8@1`.
pub fn picture(t: &Timeline) -> Vec<String> {
    let mut out = Vec::new();
    for track in &t.tracks {
        if track.clips().is_empty() {
            continue;
        }
        let round = |t: Time| (t.as_seconds() * 1e4).round() / 1e4;
        let clips = track.clips().iter().map(|c| {
            let place = c.place;
            let shows = round(place.clip_time(place.start()));
            format!(" {}-{}@{shows}", round(place.start()), round(place.end()))
        });
        out.push(format!(
            "{}:{}",
            track.info.path.name(),
            clips.collect::<String>()
        ));
    }
    out
}

/// The clips of a track, by where they begin.
pub fn names(t: &Timeline, track: &str) -> Vec<String> {
    let track = t
        .tracks
        .iter()
        .find(|t| t.info.path.name() == track)
        .unwrap();
    track.clips().iter().map(|c| c.path.to_string()).collect()
}

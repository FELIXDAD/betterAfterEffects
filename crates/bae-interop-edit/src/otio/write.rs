//! A timeline as OpenTimelineIO, in the schemas of OTIO 0.15 and later.

use bae_model::{FrameRate, Time};
use serde_json::{Map, Value as Json, json};

use crate::timeline::{
    Clip, Marker, Sequence, Source, SourceKind, Timeline, Track, Transition, TransitionKind,
};
use crate::xmeml::{transitions, url_of};

/// The timeline's last sequence, with the ones in it as stacks.
pub fn write(t: &Timeline) -> String {
    let Some(s) = t.sequences.last() else {
        return String::new();
    };
    let whole = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": s.name,
        "metadata": about(s),
        "global_start_time": rational(s.start_timecode, s.frame_rate),
        "tracks": stack(t, s, 0),
    });
    let mut out = serde_json::to_string_pretty(&whole).expect("JSON of plain values");
    out.push('\n');
    out
}

/// What OpenTimelineIO has no place for: the frame's size and rate.
fn about(s: &Sequence) -> Json {
    json!({ "bae": {
        "width": s.size.0,
        "height": s.size.1,
        "frame_rate": s.frame_rate.as_f64(),
    } })
}

fn rational(t: Time, rate: FrameRate) -> Json {
    let frame = rate.time_to_frame(t);
    let exact = rate.frame_to_time(frame) == t;
    let value = if exact {
        frame as f64
    } else {
        t.as_seconds() * rate.as_f64()
    };
    json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": rate.as_f64(), "value": value })
}

fn range(from: Time, long: Time, rate: FrameRate) -> Json {
    json!({
        "OTIO_SCHEMA": "TimeRange.1",
        "start_time": rational(from, rate),
        "duration": rational(long, rate),
    })
}

fn stack(t: &Timeline, s: &Sequence, depth: usize) -> Json {
    let tracks = (s.video.iter().map(|k| (k, "Video"))).chain(s.audio.iter().map(|k| (k, "Audio")));
    let tracks: Vec<Json> = tracks
        .map(|(k, kind)| track(t, s, k, kind, depth))
        .collect();
    json!({
        "OTIO_SCHEMA": "Stack.1",
        "name": s.name,
        "metadata": about(s),
        "source_range": null,
        "effects": [],
        "markers": markers(&s.markers, s.frame_rate),
        "enabled": true,
        "children": tracks,
    })
}

fn track(t: &Timeline, s: &Sequence, k: &Track, kind: &str, depth: usize) -> Json {
    let rate = s.frame_rate;
    let mut children = Vec::new();
    let mut at = Time::ZERO;
    for c in &k.clips {
        if c.start > at {
            children.push(json!({
                "OTIO_SCHEMA": "Gap.1",
                "name": "",
                "metadata": {},
                "source_range": range(Time::ZERO, c.start - at, rate),
                "effects": [],
                "markers": [],
                "enabled": true,
            }));
        }
        // One over a cut comes between its two clips, else beside the one it has.
        let (comes, goes) = transitions(k, c);
        let comes = comes.filter(|x| !x.outgoing);
        children.extend(comes.map(|x| transition(x, c.start, rate)));
        children.push(clip(t, s, c, depth));
        children.extend(goes.map(|x| transition(x, c.end, rate)));
        at = c.end;
    }
    json!({
        "OTIO_SCHEMA": "Track.1",
        "name": k.name,
        "metadata": {},
        "source_range": null,
        "effects": [],
        "markers": [],
        "enabled": k.enabled,
        "kind": kind,
        "children": children,
    })
}

fn transition(x: &Transition, cut: Time, rate: FrameRate) -> Json {
    let dissolve = x.kind == TransitionKind::CrossDissolve;
    json!({
        "OTIO_SCHEMA": "Transition.1",
        "name": x.name,
        "metadata": {},
        "transition_type": if dissolve { "SMPTE_Dissolve" } else { "Custom_Transition" },
        "in_offset": rational(cut - x.start, rate),
        "out_offset": rational(x.end - cut, rate),
    })
}

fn clip(t: &Timeline, s: &Sequence, c: &Clip, depth: usize) -> Json {
    let source = c.source.and_then(|i| t.sources.get(i));
    let zero = source.map_or(Time::ZERO, |s| s.start_timecode);
    let mut effects = Vec::new();
    // (Others are not in this format: `OTIO_CAN`.)
    if !c.remap.is_empty() {
        effects.push(json!({
            "OTIO_SCHEMA": "FreezeFrame.1",
            "name": "",
            "metadata": {},
            "effect_name": "FreezeFrame",
            "time_scalar": 0.0,
        }));
    } else if c.speed != 1.0 || c.reverse {
        effects.push(json!({
            "OTIO_SCHEMA": "LinearTimeWarp.1",
            "name": "",
            "metadata": {},
            "effect_name": "LinearTimeWarp",
            "time_scalar": if c.reverse { -c.speed } else { c.speed },
        }));
    }
    let own = |t: Time| t + zero;
    let marks: Vec<Marker> = c
        .markers
        .iter()
        .map(|m| Marker {
            time: own(m.time),
            ..m.clone()
        })
        .collect();
    let mut out = Map::new();
    let nested = match source.map(|s| &s.kind) {
        Some(SourceKind::Sequence(i)) if depth < 32 => t.sequences.get(*i),
        _ => None,
    };
    if let Some(n) = nested {
        let Json::Object(inner) = stack(t, n, depth + 1) else {
            return Json::Null;
        };
        out = inner;
    } else {
        out.insert("OTIO_SCHEMA".into(), json!("Clip.2"));
        out.insert("metadata".into(), json!({}));
        let media = source.map_or(Json::Null, |source| reference(source, s));
        out.insert("media_references".into(), json!({ "DEFAULT_MEDIA": media }));
        out.insert("active_media_reference_key".into(), json!("DEFAULT_MEDIA"));
        out.insert("markers".into(), markers(&marks, s.frame_rate));
        out.insert("name".into(), json!(c.name));
    }
    // How long it is in the timeline; where in the media it starts.
    let shown = json!({
        "OTIO_SCHEMA": "TimeRange.1",
        "start_time": rational(own(c.source_in), s.frame_rate),
        "duration": rational(c.end - c.start, s.frame_rate),
    });
    out.insert("source_range".into(), shown);
    out.insert("effects".into(), Json::Array(effects));
    out.insert("enabled".into(), json!(c.enabled));
    Json::Object(out)
}

fn reference(source: &Source, s: &Sequence) -> Json {
    let rate = source.frame_rate.unwrap_or(s.frame_rate);
    let there = source
        .duration
        .map(|d| range(source.start_timecode, d, rate));
    let bounds = source.size.map(|(w, h)| {
        let corner = |x: u32, y: u32| json!({ "OTIO_SCHEMA": "V2d.1", "x": x, "y": y });
        json!({ "OTIO_SCHEMA": "Box2d.1", "min": corner(0, 0), "max": corner(w, h) })
    });
    if let SourceKind::Color([r, g, b]) = source.kind {
        return json!({
            "OTIO_SCHEMA": "GeneratorReference.1",
            "name": source.name,
            "metadata": {},
            "generator_kind": "SolidColor",
            "available_range": null,
            "available_image_bounds": bounds,
            "parameters": { "color": [r, g, b, 1.0] },
        });
    }
    let Some(path) = &source.path else {
        return json!({ "OTIO_SCHEMA": "MissingReference.1", "name": source.name, "metadata": {} });
    };
    json!({
        "OTIO_SCHEMA": "ExternalReference.1",
        "name": source.name,
        "metadata": {},
        "available_range": there,
        "available_image_bounds": bounds,
        "target_url": url_of(path, ""),
    })
}

fn markers(all: &[Marker], rate: FrameRate) -> Json {
    let marker = |m: &Marker| {
        json!({
            "OTIO_SCHEMA": "Marker.2",
            "name": m.name,
            "metadata": {},
            "color": "GREEN",
            "comment": m.comment,
            "marked_range": range(m.time, m.duration, rate),
        })
    };
    all.iter().map(marker).collect()
}

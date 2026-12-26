//! OpenTimelineIO (`.otio`): the open JSON format editing applications and
//! pipelines exchange timelines in. Its schemas are documented; there is no
//! Python here, the JSON is read as it is.

mod write;

use bae_model::{FrameRate, Time};
use serde_json::Value as Json;

use crate::Error;
use crate::timeline::{
    Clip, Effect, Marker, Note, Sequence, Source, SourceKind, Timeline, Track, Transition,
    TransitionKind,
};

pub use write::write;

pub fn is_otio(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    head.windows(13).any(|w| w == b"\"OTIO_SCHEMA\"")
}

pub fn read(bytes: &[u8]) -> Result<Timeline, Error> {
    let root: Json =
        serde_json::from_slice(bytes).map_err(|e| Error::Format(format!("not whole JSON: {e}")))?;
    let mut reader = Reader::default();
    reader.collection(&root, &mut Vec::new());
    Ok(reader.out)
}

#[derive(Default)]
struct Reader {
    out: Timeline,
}

/// `Clip` of `Clip.2`.
fn schema(v: &Json) -> &str {
    let s = v.get("OTIO_SCHEMA").and_then(Json::as_str).unwrap_or("");
    s.split('.').next().unwrap_or("")
}

fn name(v: &Json) -> String {
    let n = v.get("name").and_then(Json::as_str);
    n.unwrap_or_default().to_owned()
}

fn list<'v>(v: &'v Json, key: &str) -> impl Iterator<Item = &'v Json> {
    v.get(key).and_then(Json::as_array).into_iter().flatten()
}

fn rate(v: &Json) -> Option<FrameRate> {
    let r = v.get("rate")?.as_f64()?;
    (r.is_finite() && (1.0..=100_000.0).contains(&r)).then(|| FrameRate::from_fps(r))
}

fn time(v: &Json) -> Option<Time> {
    let value = v.get("value")?.as_f64().filter(|v| v.is_finite())?;
    let rate = rate(v)?;
    if value.fract() == 0.0 {
        return Some(rate.frame_to_time(value as i64));
    }
    Some(Time::from_seconds(value / rate.as_f64()))
}

/// Start and duration.
fn range(v: Option<&Json>) -> Option<(Time, Time)> {
    let v = v?;
    Some((time(v.get("start_time")?)?, time(v.get("duration")?)?))
}

fn flag(v: &Json, key: &str) -> Option<bool> {
    v.get(key).and_then(Json::as_bool)
}

/// The first `key` anywhere in what applications add.
fn find<'v>(v: &'v Json, key: &str, depth: usize) -> Option<&'v Json> {
    let o = v.as_object().filter(|_| depth < 6)?;
    o.get(key)
        .or_else(|| o.values().find_map(|v| find(v, key, depth + 1)))
}

impl Reader {
    fn collection(&mut self, v: &Json, bins: &mut Vec<String>) {
        match schema(v) {
            "Timeline" => {
                let start = v.get("global_start_time").and_then(time);
                if let Some(stack) = v.get("tracks") {
                    let i = self.sequence(stack, name(v), v);
                    let s = &mut self.out.sequences[i];
                    s.start_timecode = start.unwrap_or(Time::ZERO);
                    s.bins = bins.clone();
                }
            }
            "SerializableCollection" if bins.len() < 64 => {
                bins.push(name(v));
                for c in list(v, "children") {
                    self.collection(c, bins);
                }
                bins.pop();
            }
            _ => {}
        }
    }

    /// A stack of tracks (`whole`: the timeline or clip it is in).
    fn sequence(&mut self, stack: &Json, name: String, whole: &Json) -> usize {
        let i = self.out.sequences.len();
        self.out.sequences.push(Sequence::default());
        let own = whole.get("metadata").and_then(|m| {
            let r = ["frame_rate", "frameRate", "timebase"].map(|k| find(m, k, 0));
            let r = r.into_iter().flatten().find_map(Json::as_f64);
            r.filter(|r| (1.0..=1000.0).contains(r))
                .map(FrameRate::from_fps)
        });
        let start = whole.get("global_start_time").and_then(rate);
        let found = own.or(start).or_else(|| first_rate(stack, 0));
        let mut s = Sequence {
            name,
            frame_rate: found.unwrap_or(FrameRate::FPS_24),
            ..Sequence::default()
        };
        let side = |k: [&str; 2]| {
            let m = whole.get("metadata")?;
            let v = k.iter().find_map(|k| find(m, k, 0))?;
            let v = v.as_f64().or_else(|| v.as_str()?.parse().ok())?;
            (1.0..=100_000.0).contains(&v).then_some(v as u32)
        };
        let size = side(["width", "timelineResolutionWidth"])
            .zip(side(["height", "timelineResolutionHeight"]));
        for t in list(stack, "children") {
            let audio = t.get("kind").and_then(Json::as_str) == Some("Audio");
            // Something in the stack that is not a track is one of its own.
            let track = self.track(t);
            if audio { &mut s.audio } else { &mut s.video }.push(track);
        }
        s.markers = markers(stack);
        match size.or_else(|| self.largest(&s)) {
            Some(size) => s.size = size,
            None => s.notes.push(Note::new(
                "frame size",
                "not in the file: 1920 × 1080 is used",
            )),
        }
        self.out.sequences[i] = s;
        i
    }

    /// The size of the largest picture a sequence shows.
    fn largest(&self, s: &Sequence) -> Option<(u32, u32)> {
        let clips = s.video.iter().flat_map(|t| &t.clips);
        let sizes = clips.filter_map(|c| self.out.sources.get(c.source?)?.size);
        sizes.max_by_key(|(w, h)| u64::from(*w) * u64::from(*h))
    }

    fn track(&mut self, v: &Json) -> Track {
        let mut track = Track {
            name: name(v),
            enabled: flag(v, "enabled") != Some(false),
            ..Track::default()
        };
        let one = [v];
        let in_track = schema(v) == "Track";
        let children: Vec<&Json> = if in_track {
            list(v, "children").collect()
        } else {
            one.to_vec()
        };
        let mut at = Time::ZERO;
        for c in children {
            match schema(c) {
                "Gap" => at += range(c.get("source_range")).map_or(Time::ZERO, |r| r.1),
                "Transition" => {
                    let offset = |k: &str| c.get(k).and_then(time).unwrap_or(Time::ZERO);
                    let how = c.get("transition_type").and_then(Json::as_str);
                    let shown = Some(name(c)).filter(|n| !n.is_empty());
                    let shown = shown.unwrap_or_else(|| how.unwrap_or_default().to_owned());
                    track.transitions.push(Transition {
                        start: (at - offset("in_offset")).max(Time::ZERO),
                        end: at + offset("out_offset"),
                        kind: transition_kind(how.unwrap_or_default(), &shown),
                        name: shown,
                        match_name: String::new(),
                        direction: 0,
                        border: 0.0,
                        params: Vec::new(),
                        raw: None,
                        outgoing: false,
                        incoming: false,
                        ease: (0.0, 0.0),
                        percent: (0.0, 100.0),
                        reverse: false,
                    });
                }
                "Clip" | "Stack" | "Track" => {
                    if let Some(clip) = self.clip(c, at) {
                        at = clip.end;
                        track.clips.push(clip);
                    }
                }
                _ => {}
            }
        }
        for t in &mut track.transitions {
            let near = |at: Time| at >= t.start && at <= t.end;
            t.outgoing = track.clips.iter().any(|c| near(c.end) && c.start < t.start);
            t.incoming = track.clips.iter().any(|c| near(c.start) && c.end > t.end);
        }
        track
    }

    fn clip(&mut self, v: &Json, start: Time) -> Option<Clip> {
        let mut clip = Clip {
            name: name(v),
            start,
            enabled: flag(v, "enabled") != Some(false),
            ..Clip::default()
        };
        let shown = range(v.get("source_range"));
        let (zero, long) = if schema(v) == "Clip" {
            let (i, begins, lasts) = self.media(v, &clip.name);
            clip.source = i;
            (begins, lasts)
        } else {
            let stack = serde_json::json!({ "children": [v] });
            let stack = if schema(v) == "Stack" { v } else { &stack };
            let i = self.sequence(stack, clip.name.clone(), v);
            let nested = &self.out.sequences[i];
            let long = nested.duration();
            self.out.sources.push(Source {
                name: nested.name.clone(),
                kind: SourceKind::Sequence(i),
                size: Some(nested.size),
                has_video: !nested.video.is_empty(),
                has_audio: !nested.audio.is_empty(),
                ..Source::default()
            });
            clip.source = Some(self.out.sources.len() - 1);
            (Time::ZERO, Some(long))
        };
        let (from, lasts) = shown.or_else(|| Some((zero, long?)))?;
        if lasts <= Time::ZERO {
            return None;
        }
        // Source times are timecodes; here 0 is the first frame.
        clip.source_in = from - zero;
        clip.end = start + lasts;
        for e in list(v, "effects") {
            self.effect(e, &mut clip);
        }
        let media = Time((lasts.0 as f64 * clip.speed).round() as i64);
        clip.source_out = clip.source_in + media;
        clip.markers = markers(v);
        for m in &mut clip.markers {
            m.time -= zero;
        }
        Some(clip)
    }

    fn effect(&self, e: &Json, clip: &mut Clip) {
        match schema(e) {
            "LinearTimeWarp" => {
                let by = e.get("time_scalar").and_then(Json::as_f64).unwrap_or(1.0);
                if by == 0.0 {
                    hold(clip);
                } else if by.is_finite() {
                    clip.speed = by.abs();
                    clip.reverse = by < 0.0;
                }
            }
            "FreezeFrame" => hold(clip),
            _ => {
                let own = e.get("effect_name").and_then(Json::as_str);
                let shown = name(e);
                clip.effects.push(Effect {
                    match_name: own.unwrap_or(&shown).to_owned(),
                    name: if shown.is_empty() {
                        own.unwrap_or_default().to_owned()
                    } else {
                        shown
                    },
                    enabled: flag(e, "enabled") != Some(false),
                    ..Effect::default()
                });
            }
        }
    }

    /// A clip's media, the timecode it starts at and its length.
    fn media(&mut self, v: &Json, clip: &str) -> (Option<usize>, Time, Option<Time>) {
        let active = v.get("active_media_reference_key").and_then(Json::as_str);
        let several = v.get("media_references");
        let several = several.and_then(|m| m.get(active.unwrap_or("DEFAULT_MEDIA")));
        let Some(m) = several.or_else(|| v.get("media_reference")) else {
            return (None, Time::ZERO, None);
        };
        let there = range(m.get("available_range"));
        let bounds = m.get("available_image_bounds").and_then(|b| {
            let side = |k: &str| {
                let of = |p: &str| b.get(p)?.get(k)?.as_f64();
                let v = (of("max")? - of("min")?).abs();
                (1.0..=100_000.0).contains(&v).then_some(v as u32)
            };
            side("x").zip(side("y"))
        });
        let mut source = Source {
            name: Some(name(m))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| clip.to_owned()),
            duration: there.map(|r| r.1).filter(|d| *d > Time::ZERO),
            start_timecode: there.map_or(Time::ZERO, |r| r.0),
            size: bounds,
            has_video: true,
            has_audio: true,
            ..Source::default()
        };
        let available = m.get("available_range").and_then(|r| r.get("duration"));
        source.frame_rate = available.and_then(rate);
        match schema(m) {
            "ExternalReference" => {
                let url = m.get("target_url").and_then(Json::as_str);
                source.path = url.map(crate::xmeml::path_of).filter(|p| !p.is_empty());
            }
            "ImageSequenceReference" => {
                let of = |k: &str| m.get(k).and_then(Json::as_str).unwrap_or_default();
                let number = |k: &str| m.get(k).and_then(Json::as_u64);
                let first = number("start_frame").unwrap_or(0);
                let digits = number("frame_zero_padding").unwrap_or(0).min(20) as usize;
                let folder = crate::xmeml::path_of(of("target_url_base"));
                let folder = folder.trim_end_matches('/');
                source.path = Some(format!(
                    "{folder}/{}{first:0digits$}{}",
                    of("name_prefix"),
                    of("name_suffix")
                ));
                source.frame_rate = rate(m);
            }
            "GeneratorReference" => {
                let kind = m.get("generator_kind").and_then(Json::as_str);
                let color = m.get("parameters").and_then(|p| p.get("color"));
                let color: Vec<f64> = color
                    .and_then(Json::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Json::as_f64)
                    .collect();
                source.duration = None;
                source.kind = match color[..] {
                    [r, g, b, ..] => SourceKind::Color([r, g, b]),
                    _ if kind.is_some_and(|k| k.eq_ignore_ascii_case("black")) => {
                        SourceKind::Color([0.0; 3])
                    }
                    _ => SourceKind::Generated(kind.unwrap_or_default().to_owned()),
                };
            }
            _ => {}
        }
        let path = source.path.as_deref().unwrap_or_default();
        let ext = path.rsplit('.').next().unwrap_or_default().to_lowercase();
        const STILLS: [&str; 9] = [
            "png", "jpg", "jpeg", "tif", "tiff", "tga", "bmp", "psd", "webp",
        ];
        const SOUNDS: [&str; 7] = ["wav", "mp3", "aif", "aiff", "m4a", "aac", "flac"];
        if STILLS.contains(&ext.as_str()) && schema(m) == "ExternalReference" {
            source.kind = SourceKind::Still;
            source.duration = None;
        }
        source.has_video = !SOUNDS.contains(&ext.as_str());
        let zero = source.start_timecode;
        let long = there.map(|r| r.1);
        let same =
            |s: &Source| s.path == source.path && s.name == source.name && s.kind == source.kind;
        let known = self.out.sources.iter().position(same);
        let i = known.unwrap_or_else(|| {
            self.out.sources.push(source);
            self.out.sources.len() - 1
        });
        (Some(i), zero, long)
    }
}

/// The first frame all along.
fn hold(clip: &mut Clip) {
    clip.remap = [Time::ZERO, clip.end - clip.start]
        .map(|t| crate::timeline::RemapKey {
            time: clip.source_in + t,
            source: clip.source_in,
            ramp: false,
        })
        .into();
}

fn transition_kind(how: &str, name: &str) -> TransitionKind {
    let known = |s: &str| how.eq_ignore_ascii_case(s) || name.eq_ignore_ascii_case(s);
    if known("SMPTE_Dissolve") || known("Cross Dissolve") {
        TransitionKind::CrossDissolve
    } else if known("Dip to Black") {
        TransitionKind::DipToBlack
    } else if known("Dip to White") {
        TransitionKind::DipToWhite
    } else if known("Constant Gain") {
        TransitionKind::ConstantGain
    } else if known("Constant Power") {
        TransitionKind::ConstantPower
    } else if known("Exponential Fade") {
        TransitionKind::ExponentialFade
    } else if known("Film Dissolve") || known("Additive Dissolve") {
        TransitionKind::OtherDissolve
    } else {
        TransitionKind::Other
    }
}

/// The rate most of a timeline is counted in: the first one in it.
fn first_rate(v: &Json, depth: usize) -> Option<FrameRate> {
    if depth > 8 {
        return None;
    }
    for c in list(v, "children") {
        let own = c.get("source_range").and_then(|r| r.get("duration"));
        if let Some(r) = own.and_then(rate).or_else(|| first_rate(c, depth + 1)) {
            return Some(r);
        }
    }
    None
}

fn markers(v: &Json) -> Vec<Marker> {
    let color = |name: &str| {
        Some(match name {
            "RED" => [210, 44, 54],
            "GREEN" => [113, 134, 55],
            "ORANGE" => [227, 97, 28],
            "YELLOW" => [208, 161, 43],
            "BLUE" => [66, 141, 252],
            "CYAN" => [25, 244, 214],
            "PURPLE" | "MAGENTA" | "PINK" => [175, 139, 177],
            "WHITE" => [255; 3],
            _ => return None,
        })
    };
    let all = list(v, "markers").filter_map(|m| {
        let (at, long) = range(m.get("marked_range"))?;
        let comment = m.get("comment").and_then(Json::as_str);
        Some(Marker {
            time: at,
            duration: long,
            name: name(m),
            comment: comment.unwrap_or_default().to_owned(),
            color: m.get("color").and_then(Json::as_str).and_then(color),
            ..Marker::default()
        })
    });
    let mut all: Vec<Marker> = all.collect();
    all.sort_by_key(|m| m.time);
    all
}

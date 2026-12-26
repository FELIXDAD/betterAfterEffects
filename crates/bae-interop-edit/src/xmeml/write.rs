//! A timeline as Final Cut Pro XML, with the elements and in the order
//! Premiere writes them.

use std::collections::HashSet;
use std::fmt::Write as _;

use bae_model::{FrameRate, Time};

use crate::decibels::amplitudes;
use crate::timeline::{
    Clip, FrameBlending, Interp, Key, Marker, Param, Sequence, Source, SourceKind, Timeline, Track,
    Value,
};

/// Premiere's ticks are 360 to a flick.
const TICKS_PER_FLICK: i64 = 360;

/// The timeline's last sequence, with the ones in it.
pub fn write(t: &Timeline) -> String {
    let mut own = t.clone();
    own.turn_backwards();
    let t = &own;
    let mut w = Writer {
        t,
        out: String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n"),
        depth: 0,
        current: 0,
        files: HashSet::new(),
        sequences: HashSet::new(),
        links: Vec::new(),
    };
    w.open("xmeml version=\"4\"");
    if let Some(last) = t.sequences.len().checked_sub(1) {
        w.sequence(last);
    }
    w.close("xmeml");
    w.out
}

struct Writer<'t> {
    t: &'t Timeline,
    out: String,
    depth: usize,
    /// The number of the sequence being written.
    current: usize,
    /// Written out already: named by their id from then on.
    files: HashSet<usize>,
    sequences: HashSet<usize>,
    /// The linked clips of that sequence: number, whether it is sound, its
    /// track and its place there.
    links: Vec<(u32, bool, usize, usize)>,
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Not allowed in XML at all.
            c if u32::from(c) < 32 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// `file://localhost/C%3a/a%20b.mov`, as Premiere writes it.
pub(crate) fn url_of(path: &str, host: &str) -> String {
    let path = path.replace('\\', "/");
    let mut out = format!("file://{host}");
    if !path.starts_with('/') {
        out.push('/');
    }
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            write!(out, "%{b:02x}").expect("a string");
        }
    }
    out
}

impl Writer<'_> {
    fn line(&mut self, text: std::fmt::Arguments<'_>) {
        self.out.extend(std::iter::repeat_n('\t', self.depth));
        self.out.write_fmt(text).expect("a string");
        self.out.push('\n');
    }

    /// `<tag>`: a name and its attributes.
    fn open(&mut self, tag: &str) {
        self.line(format_args!("<{tag}>"));
        self.depth += 1;
    }

    fn close(&mut self, name: &str) {
        self.depth -= 1;
        self.line(format_args!("</{name}>"));
    }

    fn text(&mut self, name: &str, value: &str) {
        let value = escaped(value);
        self.line(format_args!("<{name}>{value}</{name}>"));
    }

    fn put(&mut self, name: &str, value: impl std::fmt::Display) {
        self.line(format_args!("<{name}>{value}</{name}>"));
    }

    fn flag(&mut self, name: &str, on: bool) {
        self.put(name, if on { "TRUE" } else { "FALSE" });
    }

    fn rate(&mut self, rate: FrameRate) {
        self.open("rate");
        self.put("timebase", rate.as_f64().round());
        self.flag("ntsc", rate.den == 1001);
        self.close("rate");
    }

    fn timecode(&mut self, rate: FrameRate, at: Time) {
        let frame = rate.time_to_frame(at);
        let base = (rate.as_f64().round() as i64).max(1);
        let (s, f) = (frame / base, frame % base);
        let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
        self.open("timecode");
        self.rate(rate);
        self.put("string", format_args!("{h:02}:{m:02}:{s:02}:{f:02}"));
        self.put("frame", frame);
        self.put("displayformat", "NDF");
        self.close("timecode");
    }

    fn size(&mut self, (w, h): (u32, u32), aspect: f64) {
        self.put("width", w);
        self.put("height", h);
        self.flag("anamorphic", false);
        let known = [
            (1.0, "square"),
            (10.0 / 11.0, "NTSC-601"),
            (128.0 / 117.0, "PAL-601"),
            (4.0 / 3.0, "HD-(1440x1080)"),
            (1.5, "HD-(1280x1080)"),
        ];
        let near = known.iter().find(|(a, _)| (a - aspect).abs() < 0.01);
        self.put("pixelaspectratio", near.map_or("square", |n| n.1));
    }

    fn markers(&mut self, all: &[Marker], frame: impl Fn(Time) -> i64) {
        for m in all {
            self.open("marker");
            self.text("comment", &m.comment);
            self.text("name", &m.name);
            self.put("in", frame(m.time));
            let end = (m.duration > Time::ZERO).then(|| frame(m.time + m.duration));
            self.put("out", end.unwrap_or(-1));
            self.close("marker");
        }
    }

    fn sequence(&mut self, i: usize) {
        let t = self.t;
        let Some(s) = t.sequences.get(i) else { return };
        if !self.sequences.insert(i) {
            self.line(format_args!("<sequence id=\"sequence-{}\"/>", i + 1));
            return;
        }
        // (Each clip names all it is linked to, before those are written.)
        let of = |tracks: &[Track], sound: bool| {
            let clips = tracks.iter().enumerate().flat_map(|(n, t)| {
                let clips = t.clips.iter().enumerate();
                clips.filter_map(move |(c, clip)| Some((clip.link?, sound, n, c)))
            });
            clips.collect::<Vec<_>>()
        };
        let links = [of(&s.video, false), of(&s.audio, true)].concat();
        let outer = (std::mem::replace(&mut self.links, links), self.current);
        self.current = i + 1;
        let rate = s.frame_rate;
        self.open(&format!("sequence id=\"sequence-{}\"", i + 1));
        self.put("duration", rate.time_to_frame(s.duration()));
        self.rate(rate);
        self.text("name", &s.name);
        self.open("media");
        self.open("video");
        self.open("format");
        self.open("samplecharacteristics");
        self.rate(rate);
        self.size(s.size, s.pixel_aspect);
        self.put("fielddominance", "none");
        self.close("samplecharacteristics");
        self.close("format");
        for (n, track) in s.video.iter().enumerate() {
            self.track("track", s, track, n, None);
        }
        self.close("video");
        self.open("audio");
        self.put("numOutputChannels", 2);
        for (n, track) in s.audio.iter().enumerate() {
            // Premiere writes a stereo track once for each channel.
            for channel in 0..2 {
                let tag = format!(
                    "track currentExplodedTrackIndex=\"{channel}\" totalExplodedTrackCount=\"2\" \
                     premiereTrackType=\"Stereo\""
                );
                self.track(&tag, s, track, n, Some(channel));
            }
        }
        self.close("audio");
        self.close("media");
        self.timecode(rate, s.start_timecode);
        self.markers(&s.markers, |t| rate.time_to_frame(t));
        self.close("sequence");
        (self.links, self.current) = outer;
    }

    fn track(
        &mut self,
        tag: &str,
        s: &Sequence,
        track: &Track,
        number: usize,
        channel: Option<usize>,
    ) {
        self.open(tag);
        for (place, c) in track.clips.iter().enumerate() {
            let id = clip_id(self.current, number, place, channel);
            self.clip(s, c, &id, channel);
        }
        self.flag("enabled", track.enabled);
        self.flag("locked", track.locked);
        self.close("track");
    }

    fn clip(&mut self, s: &Sequence, c: &Clip, id: &str, channel: Option<usize>) {
        let t = self.t;
        let Some((at, source)) = c.source.and_then(|i| Some((i, t.sources.get(i)?))) else {
            return;
        };
        let still = source.kind == SourceKind::Still;
        let own = source.frame_rate.filter(|_| source.has_video && !still);
        let rate = own.unwrap_or(s.frame_rate);
        // Frames of the clip as fast as it plays, as Final Cut Pro counts.
        let frame = |t: Time| rate.time_to_frame(Time((t.0 as f64 / c.speed).round() as i64));
        let kind = if channel.is_some() {
            " premiereChannelType=\"stereo\""
        } else {
            ""
        };
        self.open(&format!("clipitem id=\"{id}\"{kind}"));
        self.text("name", &c.name);
        self.flag("enabled", c.enabled);
        let long = source.duration.unwrap_or(c.end - c.start);
        self.put("duration", frame(long));
        self.rate(rate);
        self.put("start", s.frame_rate.time_to_frame(c.start));
        self.put("end", s.frame_rate.time_to_frame(c.end));
        let from = frame(c.source_in);
        self.put("in", from);
        self.put("out", from + rate.time_to_frame(c.end - c.start).max(1));
        // (These are the media's own time, whatever the speed: Premiere 26.)
        let ticks = |t: Time| t.0 * TICKS_PER_FLICK;
        self.put("pproTicksIn", ticks(c.source_in));
        let long = Time(((c.end - c.start).0 as f64 * c.speed).round() as i64);
        self.put("pproTicksOut", ticks(c.source_in + long));
        if still {
            self.flag("stillframe", true);
        }
        if channel.is_none() {
            let alpha = if source.alpha == Some(true) {
                "straight"
            } else {
                "none"
            };
            self.put("alphatype", alpha);
            self.put("compositemode", composite_mode(c.blend_mode));
        }
        match source.kind {
            SourceKind::Sequence(i) => self.sequence(i),
            _ => self.file(at, source, s),
        }
        if let Some(channel) = channel {
            self.open("sourcetrack");
            self.put("mediatype", "audio");
            self.put("trackindex", channel + 1);
            self.close("sourcetrack");
        }
        if channel.is_some() {
            let level = c.loudness();
            if !level.is_default() {
                let level = amplitudes(&level, s.frame_rate.frame_duration());
                self.open("filter");
                self.effect("Audio Levels", "audiolevels", "audiolevels", "audio");
                self.param(("level", "Level"), Some((0.0, 3.98107)), &level, &frame);
                self.close("effect");
                self.close("filter");
            }
        } else {
            self.motion(s, c, source, &frame);
        }
        if c.speed != 1.0 || c.reverse || c.frame_blending != FrameBlending::Off {
            self.open("filter");
            let media = if channel.is_some() { "audio" } else { "video" };
            self.effect("Time Remap", "timeremap", "motion", media);
            let percent = c.speed * 100.0;
            let of = |v: f64| Param::of(Value::Number(v));
            let on = |v: bool| Param::of(Value::Bool(v));
            let whole = Some((0.0, 1.0));
            self.param(("variablespeed", "variablespeed"), whole, &of(0.0), &frame);
            let range = Some((-100_000.0, 100_000.0));
            self.param(("speed", "speed"), range, &of(percent), &frame);
            self.param(("reverse", "reverse"), None, &on(c.reverse), &frame);
            let blend = c.frame_blending != FrameBlending::Off;
            self.param(("frameblending", "frameblending"), None, &on(blend), &frame);
            self.close("effect");
            self.close("filter");
        }
        self.markers(&c.markers, frame);
        self.link(c);
        self.close("clipitem");
    }

    fn link(&mut self, c: &Clip) {
        let Some(number) = c.link else { return };
        for (of, sound, track, place) in self.links.clone() {
            if of != number {
                continue;
            }
            let channels = if sound { 2 } else { 1 };
            for channel in 0..channels {
                let own = sound.then_some(channel);
                self.open("link");
                self.put("linkclipref", clip_id(self.current, track, place, own));
                self.put("mediatype", if sound { "audio" } else { "video" });
                self.put("trackindex", track * channels + channel + 1);
                self.put("clipindex", place + 1);
                self.close("link");
            }
        }
    }

    fn file(&mut self, at: usize, source: &Source, s: &Sequence) {
        if !self.files.insert(at) {
            self.line(format_args!("<file id=\"file-{}\"/>", at + 1));
            return;
        }
        let rate = source.frame_rate.unwrap_or(s.frame_rate);
        self.open(&format!("file id=\"file-{}\"", at + 1));
        self.text("name", &source.name);
        if let Some(p) = &source.path {
            self.put("pathurl", url_of(p, "localhost"));
        }
        self.rate(rate);
        let still = source.kind == SourceKind::Still;
        if let Some(d) = source.duration.filter(|_| !still) {
            self.put("duration", rate.time_to_frame(d));
        }
        self.timecode(rate, source.start_timecode);
        self.open("media");
        if source.has_video {
            self.open("video");
            self.open("samplecharacteristics");
            self.rate(rate);
            let size = source.size.unwrap_or(s.size);
            self.size(size, source.pixel_aspect.unwrap_or(1.0));
            self.close("samplecharacteristics");
            self.close("video");
        }
        if source.has_audio {
            self.open("audio");
            self.put("channelcount", 2);
            self.close("audio");
        }
        self.close("media");
        self.close("file");
    }

    fn effect(&mut self, name: &str, id: &str, category: &str, media: &str) {
        self.open("effect");
        self.put("name", name);
        self.put("effectid", id);
        self.put("effectcategory", category);
        self.put("effecttype", category);
        self.put("mediatype", media);
    }

    fn motion(&mut self, s: &Sequence, c: &Clip, source: &Source, frame: &dyn Fn(Time) -> i64) {
        let m = &c.motion;
        // From the middle, in the media's own size.
        let own = source.size.unwrap_or(s.size);
        let part = [
            f64::from(s.size.0) / f64::from(own.0),
            f64::from(s.size.1) / f64::from(own.1),
        ];
        let off = |p: &Param, by: [f64; 2]| {
            let from_middle = |v: &Value| match v {
                Value::Point([x, y]) => Value::Point([(x - 0.5) * by[0], (y - 0.5) * by[1]]),
                v => v.clone(),
            };
            if p.is_default() {
                Param::of(Value::Point([0.0; 2]))
            } else {
                p.clone().map(1.0, from_middle)
            }
        };
        let or = |p: &Param, usual: f64| {
            if p.is_default() {
                Param::of(Value::Number(usual))
            } else {
                p.clone()
            }
        };
        let moved = [&m.position, &m.anchor, &m.scale, &m.rotation];
        if moved.iter().any(|p| !p.is_default()) {
            self.open("filter");
            self.effect("Basic Motion", "basic", "motion", "video");
            let turns = Some((-8640.0, 8640.0));
            self.param(
                ("scale", "Scale"),
                Some((0.0, 1000.0)),
                &or(&m.scale, 100.0),
                frame,
            );
            self.param(
                ("rotation", "Rotation"),
                turns,
                &or(&m.rotation, 0.0),
                frame,
            );
            self.param(("center", "Center"), None, &off(&m.position, part), frame);
            let anchor = off(&m.anchor, [1.0; 2]);
            self.param(("centerOffset", "Anchor Point"), None, &anchor, frame);
            self.close("effect");
            self.close("filter");
        }
        if !c.opacity.is_default() {
            self.open("filter");
            self.effect("Opacity", "opacity", "motion", "video");
            let percent = Some((0.0, 100.0));
            self.param(("opacity", "opacity"), percent, &c.opacity, frame);
            self.close("effect");
            self.close("filter");
        }
    }

    fn param(
        &mut self,
        (id, name): (&str, &str),
        range: Option<(f64, f64)>,
        p: &Param,
        frame: &dyn Fn(Time) -> i64,
    ) {
        self.open("parameter authoringApp=\"PremierePro\"");
        self.put("parameterid", id);
        self.put("name", name);
        if let Some((low, high)) = range {
            self.put("valuemin", low);
            self.put("valuemax", high);
        }
        if let Some(v) = &p.value {
            self.value(v);
        }
        let mut last: Option<&Key> = None;
        for k in &p.keys {
            let at = frame(k.time);
            // Only straight lines are read the same everywhere: a value that
            // holds has a second key just before the next one.
            if let Some(b) = last.filter(|b| b.interp_out == Interp::Hold)
                && at - 1 > frame(b.time)
            {
                self.key(at - 1, &b.value);
            }
            self.key(at, &k.value);
            last = Some(k);
        }
        self.close("parameter");
    }

    fn key(&mut self, at: i64, v: &Value) {
        self.open("keyframe");
        self.put("when", at);
        self.value(v);
        self.close("keyframe");
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Number(n) => self.put("value", n),
            Value::Choice(n) => self.put("value", n),
            Value::Bool(b) => self.flag("value", *b),
            Value::Point([x, y]) => {
                self.open("value");
                self.put("horiz", x);
                self.put("vert", y);
                self.close("value");
            }
            Value::Color(_) | Value::Path(_) | Value::Text(_) => {}
        }
    }
}

/// The id of a clip: its sequence, track (`channel`: of sound) and place.
fn clip_id(sequence: usize, track: usize, place: usize, channel: Option<usize>) -> String {
    match channel {
        Some(c) => format!("clipitem-{sequence}-a{track}-{place}-{c}"),
        None => format!("clipitem-{sequence}-v{track}-{place}"),
    }
}

/// The modes `compositemode` has, by BAE's tokens.
pub const MODES: &[&str] = &[
    "add",
    "subtract",
    "difference",
    "multiply",
    "screen",
    "overlay",
    "hard_light",
    "soft_light",
    "darken",
    "lighten",
];

fn composite_mode(mode: &str) -> &'static str {
    match mode {
        "add" => "add",
        "subtract" => "subtract",
        "difference" => "difference",
        "multiply" => "multiply",
        "screen" => "screen",
        "overlay" => "overlay",
        "hard_light" => "hardlight",
        "soft_light" => "softlight",
        "darken" => "darken",
        "lighten" => "lighten",
        _ => "normal",
    }
}

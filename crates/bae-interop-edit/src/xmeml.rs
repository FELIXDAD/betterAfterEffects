//! Final Cut Pro XML (`xmeml`, versions 1–5): what Final Cut Pro 7, Premiere
//! and DaVinci Resolve exchange timelines in. Apple documents the elements
//! (*Final Cut Pro XML Interchange Format*, archived); how Premiere fills them
//! is noted where it matters.

mod write;

use std::collections::HashMap;

use bae_model::{FrameRate, Time};
use roxmltree::{Document, Node, ParsingOptions};

use crate::Error;
use crate::decibels::decibels;
use crate::timeline::{
    Clip, Effect, EffectParam, Interp, Key, Marker, Note, Param, RemapKey, Sequence, Source,
    SourceKind, Timeline, Track, Transition, TransitionKind, Value,
};

pub use write::{MODES, write};
pub(crate) use write::{transitions, url_of};

pub fn is_xmeml(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    head.windows(6).any(|w| w == b"<xmeml")
}

pub fn read(bytes: &[u8]) -> Result<Timeline, Error> {
    let text = std::str::from_utf8(bytes).map_err(|e| Error::Format(format!("not UTF-8: {e}")))?;
    let options = ParsingOptions {
        // `<!DOCTYPE xmeml>` is in every one.
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let xml = Document::parse_with_options(text, options)
        .map_err(|e| Error::Format(format!("not whole XML: {e}")))?;
    let root = xml.root_element();
    if root.tag_name().name() != "xmeml" {
        return Err(Error::Format("not a Final Cut Pro XML".into()));
    }
    let mut whole = HashMap::new();
    for n in root.descendants() {
        let name = n.tag_name().name();
        if matches!(name, "file" | "sequence" | "clip" | "clipitem")
            && let Some(id) = n.attribute("id")
            && n.children().any(|c| c.is_element())
        {
            whole.entry((name, id)).or_insert(n);
        }
    }
    let mut reader = Reader {
        whole,
        sequences: HashMap::new(),
        files: HashMap::new(),
        links: 0,
        out: Timeline::default(),
    };
    reader.items(root, &mut Vec::new());
    reader.out.turn_backwards();
    Ok(reader.out)
}

/// A transition and the cut it is over.
type Over = (Transition, Time);

struct Reader<'a, 'x> {
    /// A file or sequence is written out once, and later only named by its id.
    whole: HashMap<(&'a str, &'a str), Node<'a, 'x>>,
    sequences: HashMap<roxmltree::NodeId, usize>,
    files: HashMap<String, usize>,
    links: u32,
    out: Timeline,
}

fn child<'a, 'x>(n: Node<'a, 'x>, name: &str) -> Option<Node<'a, 'x>> {
    n.children().find(|c| c.tag_name().name() == name)
}

fn at<'a, 'x>(n: Node<'a, 'x>, names: &[&str]) -> Option<Node<'a, 'x>> {
    names.iter().try_fold(n, |n, name| child(n, name))
}

fn text<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(n, name)?.text().map(str::trim)
}

fn number(n: Node<'_, '_>, name: &str) -> Option<f64> {
    text(n, name)?.parse().ok().filter(|v: &f64| v.is_finite())
}

fn is_true(v: Option<&str>) -> Option<bool> {
    let v = v?;
    Some(v.eq_ignore_ascii_case("true") || v == "1")
}

fn flag(n: Node<'_, '_>, name: &str) -> Option<bool> {
    is_true(text(n, name))
}

fn rate(n: Node<'_, '_>) -> Option<FrameRate> {
    let r = child(n, "rate")?;
    let base = number(r, "timebase").filter(|b| *b >= 1.0 && *b < 1000.0)?;
    Some(if flag(r, "ntsc") == Some(true) {
        FrameRate::new((base.round() as u32) * 1000, 1001)
    } else {
        FrameRate::from_fps(base)
    })
}

/// `frames` (they can have a part) of `rate` as a time.
fn frames(rate: FrameRate, frames: f64) -> Time {
    if frames.fract() == 0.0 {
        return rate.frame_to_time(frames as i64);
    }
    Time::from_seconds(frames / rate.as_f64())
}

fn aspect(n: Node<'_, '_>) -> Option<f64> {
    match text(n, "pixelaspectratio")?.to_lowercase().as_str() {
        "square" => Some(1.0),
        "ntsc-601" => Some(10.0 / 11.0),
        "pal-601" => Some(128.0 / 117.0),
        "hd-(960x720)" | "hd-(1440x1080)" => Some(4.0 / 3.0),
        "hd-(1280x1080)" => Some(1.5),
        other => other.parse().ok().filter(|v: &f64| *v > 0.1 && *v < 10.0),
    }
}

impl<'a, 'x> Reader<'a, 'x> {
    /// The sequences in projects, bins and next to each other.
    fn items(&mut self, n: Node<'a, 'x>, bins: &mut Vec<String>) {
        for c in n.children().filter(Node::is_element) {
            match c.tag_name().name() {
                "project" => {
                    if self.out.name.is_empty() {
                        self.out.name = text(c, "name").unwrap_or_default().to_owned();
                    }
                    if let Some(c) = child(c, "children") {
                        self.items(c, bins);
                    }
                }
                "bin" if bins.len() < 64 => {
                    bins.push(text(c, "name").unwrap_or_default().to_owned());
                    if let Some(c) = child(c, "children") {
                        self.items(c, bins);
                    }
                    bins.pop();
                }
                "sequence" => {
                    if let Some(i) = self.sequence(c)
                        && self.out.sequences[i].bins.is_empty()
                    {
                        self.out.sequences[i].bins = bins.clone();
                    }
                }
                _ => {}
            }
        }
    }

    /// The element itself, or the one written out where it is only named.
    fn written(&self, n: Node<'a, 'x>) -> Node<'a, 'x> {
        if n.children().any(|c| c.is_element()) {
            return n;
        }
        let key = n.attribute("id").map(|id| (n.tag_name().name(), id));
        key.and_then(|k| self.whole.get(&k)).copied().unwrap_or(n)
    }

    fn sequence(&mut self, n: Node<'a, 'x>) -> Option<usize> {
        let n = self.written(n);
        if let Some(i) = self.sequences.get(&n.id()) {
            return Some(*i);
        }
        let media = child(n, "media")?;
        // (Its place first: a sequence in itself would not end.)
        let i = self.out.sequences.len();
        self.sequences.insert(n.id(), i);
        self.out.sequences.push(Sequence::default());
        let video = child(media, "video");
        let format = video.and_then(|v| at(v, &["format", "samplecharacteristics"]));
        let own = rate(n).or_else(|| format.and_then(rate));
        let mut s = Sequence {
            name: text(n, "name").unwrap_or_default().to_owned(),
            frame_rate: own.unwrap_or(FrameRate::FPS_30),
            ..Sequence::default()
        };
        let size = |f: Node<'a, 'x>| {
            let side = |n| number(f, n).filter(|v| (1.0..=100_000.0).contains(v));
            Some((side("width")? as u32, side("height")? as u32))
        };
        match format.and_then(size) {
            Some(size) => s.size = size,
            None => s.notes.push(Note::new(
                "frame size",
                "not in the file: 1920 × 1080 is used",
            )),
        }
        s.pixel_aspect = format.and_then(aspect).unwrap_or(1.0);
        let start = child(n, "timecode").and_then(|t| number(t, "frame"));
        s.start_timecode = start.map_or(Time::ZERO, |f| frames(s.frame_rate, f));
        let mark = |name: &str| {
            let f = number(n, name).filter(|f| *f >= 0.0)?;
            Some(frames(s.frame_rate, f))
        };
        s.mark_in = mark("in");
        s.mark_out = mark("out").filter(|t| Some(*t) > s.mark_in);
        s.markers = markers(n, s.frame_rate);
        let mut links = HashMap::new();
        for (kind, group) in [(false, video), (true, child(media, "audio"))] {
            let tracks = group.into_iter().flat_map(|g| g.children());
            for t in tracks.filter(|t| t.tag_name().name() == "track") {
                // A stereo track of Premiere's is written once for each of
                // its channels.
                let part = t.attribute("currentExplodedTrackIndex");
                let parts = t.attribute("totalExplodedTrackCount");
                if parts.is_some_and(|n| n != "1") && part.is_some_and(|i| i != "0") {
                    continue;
                }
                let track = self.track(t, &s, kind, &mut links);
                if kind { &mut s.audio } else { &mut s.video }.push(track);
            }
        }
        self.out.sequences[i] = s;
        Some(i)
    }

    fn track(
        &mut self,
        n: Node<'a, 'x>,
        s: &Sequence,
        audio: bool,
        links: &mut HashMap<&'a str, u32>,
    ) -> Track {
        let mut track = Track {
            enabled: flag(n, "enabled") != Some(false),
            locked: flag(n, "locked") == Some(true),
            ..Track::default()
        };
        // In their order: a clip whose end is in a transition only says so.
        let items: Vec<Node<'a, 'x>> = n
            .children()
            .filter(|c| {
                let name = c.tag_name().name();
                matches!(name, "transitionitem" | "clipitem" | "generatoritem")
            })
            .collect();
        let transitions: Vec<Option<Over>> = items
            .iter()
            .map(|c| match c.tag_name().name() {
                "transitionitem" => transition(*c, s.frame_rate),
                _ => None,
            })
            .collect();
        for (i, c) in items.iter().enumerate() {
            if c.tag_name().name() == "transitionitem" {
                continue;
            }
            let near = |i: Option<usize>| transitions.get(i?)?.as_ref();
            let around = (near(i.checked_sub(1)), near(Some(i + 1)));
            if let Some(mut clip) = self.clip(*c, s, audio, around) {
                clip.link = self.link(*c, links);
                track.clips.push(clip);
            }
        }
        track.clips.sort_by_key(|c| c.start);
        track.transitions = transitions.into_iter().flatten().map(|(t, _)| t).collect();
        track.transitions.sort_by_key(|t| t.start);
        // Only its place says which sides one has.
        for t in &mut track.transitions {
            let near = |at: Time| at >= t.start && at <= t.end;
            let out = track.clips.iter().any(|c| near(c.end) && c.start < t.start);
            let next = track.clips.iter().any(|c| near(c.start) && c.end > t.end);
            (t.outgoing, t.incoming) = (out, next);
        }
        track
    }

    /// Clips linked to each other have the same number.
    fn link(&mut self, n: Node<'a, 'x>, links: &mut HashMap<&'a str, u32>) -> Option<u32> {
        let own = n.attribute("id")?;
        let with = |l: Node<'a, 'x>| text(l, "linkclipref");
        let all = n.children().filter(|c| c.tag_name().name() == "link");
        let all: Vec<&str> = all.filter_map(with).collect();
        if all.len() < 2 && !all.iter().any(|l| *l != own) {
            return None;
        }
        let known = all.iter().chain([&own]).find_map(|l| links.get(l)).copied();
        let number = known.unwrap_or_else(|| {
            self.links += 1;
            self.links
        });
        for l in all.into_iter().chain([own]) {
            links.insert(l, number);
        }
        Some(number)
    }

    fn clip(
        &mut self,
        n: Node<'a, 'x>,
        s: &Sequence,
        audio: bool,
        (before, after): (Option<&Over>, Option<&Over>),
    ) -> Option<Clip> {
        let here = s.frame_rate;
        let own = rate(n).unwrap_or(here);
        let edge = |name: &str, near: Option<&Over>| {
            let f = number(n, name)?;
            if f >= 0.0 {
                return Some((frames(here, f), Time::ZERO));
            }
            // The cut the transition is over; its handles are in `in`/`out`.
            let (t, cut) = near?;
            Some((*cut, *cut - t.start))
        };
        let (start, head) = edge("start", before)?;
        let (end, _) = edge("end", after)?;
        if end <= start {
            return None;
        }
        let mut clip = Clip {
            name: text(n, "name").unwrap_or_default().to_owned(),
            start,
            end,
            enabled: flag(n, "enabled") != Some(false),
            blend_mode: blend_mode(text(n, "compositemode").unwrap_or_default()),
            markers: markers(n, own),
            ..Clip::default()
        };
        if n.tag_name().name() == "generatoritem" {
            clip.source = Some(self.generator(n, s, &clip.name));
        } else if let Some(inner) = child(n, "sequence") {
            let i = self.sequence(inner)?;
            clip.source = Some(self.nested(i));
        } else if let Some(file) = child(n, "file") {
            clip.source = Some(self.file(file, n, audio));
        }
        let mut remap = None;
        let filters = n.children().filter(|c| c.tag_name().name() == "filter");
        for f in filters {
            let on = flag(f, "enabled") != Some(false);
            let Some(e) = child(f, "effect") else {
                continue;
            };
            let on = on && flag(e, "pproBypass") != Some(true);
            let id = text(e, "effectid").unwrap_or_default();
            match id.to_lowercase().as_str() {
                "timeremap" => remap = Some(e),
                "basic" => self.motion(e, &mut clip, s, own),
                "opacity" => clip.opacity = param(e, "opacity", own).unless(100.0),
                "audiolevels" => {
                    let level = param(e, "level", own);
                    if !level.is_default() {
                        clip.level = decibels(level, 1.0).unless(0.0);
                    }
                }
                "crop" => {
                    for (i, side) in ["left", "top", "right", "bottom"].iter().enumerate() {
                        clip.motion.crop[i] = param(e, side, own).unless(0.0);
                    }
                }
                "audiopan" => {
                    if !param(e, "pan", own).unless(0.0).is_default() {
                        clip.notes.push(Note::new("Pan", "not brought over"));
                    }
                }
                _ => clip.effects.push(effect(e, id, on, own)),
            }
        }
        if let Some(e) = remap {
            self.speed(e, &mut clip, own);
        }
        let (from, to) = (number(n, "in"), number(n, "out"));
        let from = from
            .filter(|f| *f >= 0.0)
            .map_or(Time::ZERO, |f| frames(own, f));
        let to = to.filter(|f| *f >= 0.0).map(|f| frames(own, f));
        // `in`, `out` and the keys are frames of the clip at its new speed
        // (as Final Cut Pro counts) or of the media: their span says which.
        let shown = to.map(|t| (t - from).as_seconds());
        let long = (end - start).as_seconds();
        let retimed = clip.speed != 1.0
            && shown.is_none_or(|s| (s - long).abs() < (s - long * clip.speed).abs());
        let scale = |t: Time| Time((t.0 as f64 * clip.speed).round() as i64);
        // Premiere says it in the media's own time as well, to the tick.
        let exact = number(n, "pproTicksIn").filter(|t| *t >= 0.0);
        let from = match exact {
            Some(t) => Time((t / crate::prproj::TICKS_PER_FLICK as f64).round() as i64),
            None if retimed => scale(from),
            None => from,
        };
        clip.source_in = from + scale(head);
        clip.source_out = clip.source_in + scale(end - start);
        if retimed {
            let speed = clip.speed;
            each_param(&mut clip, |p| {
                for k in &mut p.keys {
                    k.time = Time((k.time.0 as f64 * speed).round() as i64);
                }
            });
        }
        Some(clip)
    }

    /// Time Remap: a constant speed, or keys of the media's frame.
    fn speed(&self, e: Node<'a, 'x>, clip: &mut Clip, own: FrameRate) {
        let value = |id: &str| parameter(e, id).and_then(|p| text(p, "value"));
        clip.reverse = is_true(value("reverse")) == Some(true);
        if is_true(value("frameblending")) == Some(true) {
            clip.frame_blending = crate::timeline::FrameBlending::Blend;
        }
        let percent = value("speed").and_then(|v| v.parse::<f64>().ok());
        if let Some(p) = percent.filter(|p| p.is_finite() && *p != 0.0) {
            clip.speed = p.abs() / 100.0;
            clip.reverse |= p < 0.0;
        }
        if is_true(value("variablespeed")) != Some(true) {
            return;
        }
        let Some(graph) = parameter(e, "graphdict") else {
            return;
        };
        let key = |k: Node<'a, 'x>| {
            Some(RemapKey {
                time: frames(own, number(k, "when")?),
                source: frames(own, number(k, "value")?),
                ramp: false,
            })
        };
        let keys = graph
            .children()
            .filter(|c| c.tag_name().name() == "keyframe");
        clip.remap = keys.filter_map(key).collect();
        clip.remap.sort_by_key(|k| k.time);
        if clip.remap.len() < 2 {
            clip.remap.clear();
        } else {
            (clip.speed, clip.reverse) = (1.0, false);
        }
    }

    fn motion(&self, e: Node<'a, 'x>, clip: &mut Clip, s: &Sequence, own: FrameRate) {
        let source = clip.source.and_then(|i| self.out.sources.get(i));
        let size = source.and_then(|s| s.size).unwrap_or(s.size);
        // Both are off the middle, in the media's own size, wherever the
        // sequence's is another one.
        let part = [
            f64::from(size.0) / f64::from(s.size.0),
            f64::from(size.1) / f64::from(s.size.1),
        ];
        let off = |p: Param, by: [f64; 2]| {
            let p = p.map(1.0, |v| match v {
                Value::Point([x, y]) => Value::Point([0.5 + x * by[0], 0.5 + y * by[1]]),
                v => v.clone(),
            });
            let middle = |v: &Value| *v == Value::Point([0.5; 2]);
            let still = p.keys.iter().all(|k| middle(&k.value));
            if still && p.value.as_ref().is_none_or(middle) {
                return Param::default();
            }
            p
        };
        let m = &mut clip.motion;
        m.position = off(param(e, "center", own), part);
        m.anchor = off(param(e, "centerOffset", own), [1.0; 2]);
        m.scale = param(e, "scale", own).unless(100.0);
        m.rotation = param(e, "rotation", own).unless(0.0);
        m.anti_flicker = param(e, "antiflicker", own).unless(0.0);
    }

    fn nested(&mut self, i: usize) -> usize {
        let key = format!("sequence {i}");
        let of = self.out.sequences.get(i).map(|s| s.name.clone());
        let source = Source {
            name: of.unwrap_or_default(),
            kind: SourceKind::Sequence(i),
            has_video: true,
            has_audio: true,
            ..Source::default()
        };
        self.keep(key, source)
    }

    fn keep(&mut self, key: String, source: Source) -> usize {
        if let Some(i) = self.files.get(&key) {
            return *i;
        }
        self.out.sources.push(source);
        let i = self.out.sources.len() - 1;
        self.files.insert(key, i);
        i
    }

    fn generator(&mut self, n: Node<'a, 'x>, s: &Sequence, name: &str) -> usize {
        let e = child(n, "effect");
        let id = e.and_then(|e| text(e, "effectid")).unwrap_or_default();
        let color = e.and_then(|e| parameter(e, "fillcolor"));
        let color = color.and_then(|p| child(p, "value")).map(|v| {
            ["red", "green", "blue"].map(|c| number(v, c).unwrap_or(0.0).clamp(0.0, 255.0) / 255.0)
        });
        let kind = match (id.to_lowercase().as_str(), color) {
            ("color", c) => SourceKind::Color(c.unwrap_or_default()),
            ("slug", _) => SourceKind::Color([0.0; 3]),
            _ => SourceKind::Generated(id.to_owned()),
        };
        let key = format!("{name} {kind:?}");
        self.keep(
            key,
            Source {
                name: name.to_owned(),
                kind,
                size: Some(s.size),
                has_video: true,
                alpha: Some(false),
                ..Source::default()
            },
        )
    }

    fn file(&mut self, n: Node<'a, 'x>, clip: Node<'a, 'x>, audio: bool) -> usize {
        let n = self.written(n);
        let id = n.attribute("id").unwrap_or_default();
        let url = text(n, "pathurl").unwrap_or_default();
        let key = format!("file {id} {url}");
        if let Some(i) = self.files.get(&key) {
            return *i;
        }
        let own = rate(n).or_else(|| rate(clip)).unwrap_or(FrameRate::FPS_30);
        let picture = at(n, &["media", "video"]);
        let sound = at(n, &["media", "audio"]);
        let sample = picture.and_then(|v| child(v, "samplecharacteristics"));
        let side = |name: &str| {
            let v = sample.and_then(|s| number(s, name))?;
            (1.0..=100_000.0).contains(&v).then_some(v as u32)
        };
        let path = path_of(url);
        let ext = path.rsplit('.').next().unwrap_or_default().to_lowercase();
        const STILLS: [&str; 12] = [
            "png", "jpg", "jpeg", "tif", "tiff", "tga", "bmp", "psd", "gif", "webp", "heic", "ai",
        ];
        let still = flag(clip, "stillframe") == Some(true) || STILLS.contains(&ext.as_str());
        let long = number(n, "duration").filter(|d| *d > 0.0);
        let start = child(n, "timecode");
        let start = start.and_then(|t| Some((rate(t).unwrap_or(own), number(t, "frame")?)));
        let alpha = text(clip, "alphatype").map(|a| a != "none" && a != "ignore");
        let mut kind = if still {
            SourceKind::Still
        } else {
            SourceKind::Media
        };
        if ext == "aep" || ext == "aepx" {
            let name = text(n, "name").unwrap_or_default();
            let comp = name.rsplit_once('/').map_or(name, |(comp, _)| comp);
            kind = SourceKind::AeComp {
                comp: comp.to_owned(),
                id: 0,
            };
        }
        let source = Source {
            name: text(n, "name")
                .or_else(|| text(clip, "name"))
                .unwrap_or_default()
                .to_owned(),
            path: Some(path).filter(|p| !p.is_empty()),
            size: side("width").zip(side("height")),
            pixel_aspect: sample.and_then(aspect),
            frame_rate: Some(own),
            duration: long.filter(|_| !still).map(|d| frames(own, d)),
            has_video: picture.is_some() || sound.is_none() && !audio,
            has_audio: sound.is_some() || picture.is_none() && audio,
            alpha: alpha.filter(|_| ext != "png" && ext != "psd"),
            start_timecode: start.map_or(Time::ZERO, |(r, f)| frames(r, f)),
            kind,
            ..Source::default()
        };
        self.keep(key, source)
    }
}

/// Every parameter with keys in the clip's own time.
pub(crate) fn each_param(clip: &mut Clip, mut f: impl FnMut(&mut Param)) {
    let m = &mut clip.motion;
    for p in [
        &mut m.position,
        &mut m.anchor,
        &mut m.scale,
        &mut m.rotation,
        &mut m.anti_flicker,
        &mut clip.opacity,
        &mut clip.level,
    ] {
        f(p);
    }
    m.scale_width.iter_mut().for_each(&mut f);
    m.crop.iter_mut().for_each(&mut f);
    clip.channel_levels.iter_mut().for_each(&mut f);
    let effects = clip.effects.iter_mut();
    effects.for_each(|e| e.params.iter_mut().for_each(|p| f(&mut p.param)));
}

/// `file://localhost/C%3a/a%20b.mov`, `file:///Volumes/x/a.mov`.
pub(crate) fn path_of(url: &str) -> String {
    let rest = url.strip_prefix("file://").unwrap_or(url);
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let all = rest.as_bytes();
    let digit = |i: usize| char::from(*all.get(i)?).to_digit(16);
    let mut bytes = Vec::with_capacity(all.len());
    let mut i = 0;
    while let Some(b) = all.get(i) {
        let written = digit(i + 1).zip(digit(i + 2)).filter(|_| *b == b'%');
        bytes.push(written.map_or(*b, |(high, low)| (high * 16 + low) as u8));
        i += if written.is_some() { 3 } else { 1 };
    }
    let path = String::from_utf8_lossy(&bytes).into_owned();
    // `/C:/…` is a Windows path; `//server/…` a share.
    let drive = path.as_bytes();
    if drive.len() > 3 && drive[0] == b'/' && drive[2] == b':' {
        return path[1..].to_owned();
    }
    path
}

fn blend_mode(name: &str) -> &'static str {
    match name.to_lowercase().as_str() {
        "add" => "add",
        "subtract" => "subtract",
        "difference" => "difference",
        "multiply" => "multiply",
        "screen" => "screen",
        "overlay" => "overlay",
        "hardlight" | "hard light" => "hard_light",
        "softlight" | "soft light" => "soft_light",
        "darken" => "darken",
        "lighten" => "lighten",
        _ => "",
    }
}

fn parameter<'a, 'x>(e: Node<'a, 'x>, id: &str) -> Option<Node<'a, 'x>> {
    e.children().find(|p| {
        p.tag_name().name() == "parameter"
            && text(*p, "parameterid").is_some_and(|i| i.eq_ignore_ascii_case(id))
    })
}

fn param(e: Node<'_, '_>, id: &str, rate: FrameRate) -> Param {
    parameter(e, id).map_or_else(Param::default, |p| param_of(p, rate))
}

fn param_of(p: Node<'_, '_>, rate: FrameRate) -> Param {
    let mut keys: Vec<Key> = p
        .children()
        .filter(|c| c.tag_name().name() == "keyframe")
        .filter_map(|k| {
            let at = number(k, "when")?;
            let mut key = Key::linear(frames(rate, at), value(child(k, "value")?)?);
            let how = child(k, "interpolation").and_then(|i| text(i, "name"));
            if how.is_some_and(|h| h.eq_ignore_ascii_case("hold")) {
                key.interp_out = Interp::Hold;
            }
            Some(key)
        })
        .collect();
    keys.sort_by_key(|k| k.time);
    keys.dedup_by_key(|k| k.time);
    let first = keys.first().map(|k| k.value.clone());
    Param {
        value: first.or_else(|| value(child(p, "value")?)),
        keys,
    }
}

fn value(v: Node<'_, '_>) -> Option<Value> {
    if let (Some(x), Some(y)) = (number(v, "horiz"), number(v, "vert")) {
        return Some(Value::Point([x, y]));
    }
    if child(v, "red").is_some() {
        let c = |n: &str| number(v, n).map(|c| c / 255.0);
        let rgb = ["red", "green", "blue"].map(|n| c(n).unwrap_or(0.0));
        return Some(Value::Color([rgb[0], rgb[1], rgb[2], 1.0]));
    }
    let t = v.text()?.trim();
    match t.to_lowercase().as_str() {
        "true" => Some(Value::Bool(true)),
        "false" => Some(Value::Bool(false)),
        _ => match t.parse::<f64>() {
            Ok(n) if n.is_finite() => Some(Value::Number(n)),
            _ => Some(Value::Text(t.to_owned())),
        },
    }
}

fn effect(e: Node<'_, '_>, id: &str, enabled: bool, rate: FrameRate) -> Effect {
    let params = e.children().filter(|p| p.tag_name().name() == "parameter");
    let params = params.enumerate().map(|(index, p)| EffectParam {
        index,
        id: text(p, "parameterid").and_then(|i| i.parse().ok()),
        name: text(p, "name").unwrap_or_default().to_owned(),
        param: param_of(p, rate),
    });
    Effect {
        match_name: id.to_owned(),
        name: text(e, "name").unwrap_or(id).to_owned(),
        enabled,
        params: params.collect(),
        masks: Vec::new(),
        raw: None,
    }
}

/// A transition and the cut it is over.
fn transition(n: Node<'_, '_>, rate: FrameRate) -> Option<Over> {
    let start = frames(rate, number(n, "start").filter(|f| *f >= 0.0)?);
    let end = frames(rate, number(n, "end")?);
    if end <= start {
        return None;
    }
    // (Premiere says how far in the cut is.)
    let ticks = number(n, "cutPointTicks").map(|t| t / crate::prproj::TICKS_PER_FLICK as f64);
    let cut = ticks.map(|t| bae_edit::nearest_frame(rate, start + Time(t.round() as i64)));
    let cut = match text(n, "alignment").unwrap_or("center") {
        "start" | "start-black" => start,
        "end" | "end-black" => end,
        _ => cut
            .filter(|cut| *cut >= start && *cut <= end)
            .unwrap_or_else(|| rate.snap(Time((start + end).0 / 2))),
    };
    let e = child(n, "effect");
    let name = e.and_then(|e| text(e, "name")).unwrap_or_default();
    let id = e.and_then(|e| text(e, "effectid")).unwrap_or(name);
    let known = |s: &str| id.eq_ignore_ascii_case(s) || name.eq_ignore_ascii_case(s);
    let kind = if known("Cross Dissolve") {
        TransitionKind::CrossDissolve
    } else if known("Dip to Color Dissolve") || known("Dip to Black") {
        TransitionKind::DipToBlack
    } else if known("Dip to White") {
        TransitionKind::DipToWhite
    } else if known("Cross Fade (0dB)") || known("KGAudioTransCrossFade0dB") {
        TransitionKind::ConstantGain
    } else if known("Cross Fade (+3dB)") || known("KGAudioTransCrossFade3dB") {
        TransitionKind::ConstantPower
    } else if known("Exponential Fade") {
        TransitionKind::ExponentialFade
    } else if known("Film Dissolve") || known("Additive Dissolve") || known("Morph Cut") {
        TransitionKind::OtherDissolve
    } else {
        TransitionKind::Other
    };
    let transition = Transition {
        start,
        end,
        kind,
        match_name: String::new(),
        direction: 0,
        border: 0.0,
        params: Vec::new(),
        raw: None,
        name: name.to_owned(),
        outgoing: false,
        incoming: false,
        ease: (0.0, 0.0),
        percent: (0.0, 100.0),
        reverse: false,
    };
    Some((transition, cut))
}

fn markers(n: Node<'_, '_>, rate: FrameRate) -> Vec<Marker> {
    let marker = |m: Node<'_, '_>| {
        let from = number(m, "in")?;
        let to = number(m, "out").filter(|t| *t > from);
        let at = frames(rate, from);
        Some(Marker {
            time: at,
            duration: to.map_or(Time::ZERO, |t| frames(rate, t) - at),
            name: text(m, "name").unwrap_or_default().to_owned(),
            comment: text(m, "comment").unwrap_or_default().to_owned(),
            ..Marker::default()
        })
    };
    let all = n.children().filter(|c| c.tag_name().name() == "marker");
    let mut all: Vec<Marker> = all.filter_map(marker).collect();
    all.sort_by_key(|m| m.time);
    all
}

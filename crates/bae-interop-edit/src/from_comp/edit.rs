//! A sequence of the edit workspace as a timeline: its clips keep their files, what they show and
//! how they move. A comp in it is one picture with its transparency, and so is text. What the
//! format has no words for is left out and said.

use std::collections::HashMap;

use bae_edit::Timeline as Cut;
use bae_edit::query::{self, Clip as Own, SequenceInfo, TrackKind};
use bae_model::{FrameRate, PrimPath, PrimType, PrimView, Stage, Time, Value as Of};

use super::{Abilities, Exported, Frame, Layer, Maker, Render, name_of, on, param, size_of, token};
use crate::timeline::{
    Clip, FrameBlending, Interp, Marker, Note, Param, RemapKey, Sequence, Source, SourceKind,
    Track, Transition, TransitionKind, Value,
};

/// `sequence` of `stage` as a timeline; `None` when it is no sequence.
pub fn from_sequence(stage: &Stage, sequence: &PrimPath, can: Abilities) -> Option<Exported> {
    let mut made = Maker::new(stage, can);
    let i = made.edit(sequence)?;
    made.out.timeline.name = made.out.timeline.sequences[i].name.clone();
    made.only_what_is_seen();
    Some(made.out)
}

/// The files `items` are, for a list of them.
pub fn sources(stage: &Stage, items: &[PrimPath]) -> Vec<Source> {
    let mut made = Maker::new(stage, crate::EDL_CAN);
    for item in items {
        let is_file = |v: PrimView<'_>| v.is_a(&PrimType::ASSET) && token(&v, "kind") != "subclip";
        if stage.prim(item).is_some_and(is_file) {
            made.item(item);
        }
    }
    made.out.timeline.sources
}

/// What to do with all of a sequence's clips, and what is said of them.
struct Here<'a> {
    s: &'a SequenceInfo,
    frame: Time,
    /// By their names: the number each link has.
    links: HashMap<String, u32>,
    notes: Vec<Note>,
}

impl Here<'_> {
    fn note(&mut self, what: impl Into<String>, detail: &'static str) {
        let note = Note::new(what, detail);
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }
}

fn number(v: &Of) -> Option<Value> {
    v.as_f64().map(Value::Number)
}

fn side(i: usize) -> impl Fn(&Of) -> Option<Value> {
    move |v| match v {
        Of::Vec3([x, y, _]) | Of::Vec2([x, y]) => Some(Value::Number([*x, *y][i])),
        _ => None,
    }
}

fn point(of: (u32, u32)) -> impl Fn(&Of) -> Option<Value> {
    move |v| match v {
        Of::Vec3([x, y, _]) | Of::Vec2([x, y]) => {
            let part = [x / f64::from(of.0), y / f64::from(of.1)];
            Some(Value::Point(part))
        }
        _ => None,
    }
}

fn read(v: &PrimView<'_>, attr: &str, i: usize, value: &dyn Fn(&Of) -> Option<Value>) -> Param {
    v.attr(attr).map(|a| param(a, i, value)).unwrap_or_default()
}

/// A value that is not where the middle of the frame is.
fn off_middle(p: Param) -> Param {
    let near = |v: &Value| {
        let p = v.point();
        p.is_some_and(|p| (p[0] - 0.5).abs() + (p[1] - 0.5).abs() < 1e-9)
    };
    let still = p.keys.is_empty() && p.value.as_ref().is_none_or(near);
    if still { Param::default() } else { p }
}

const COMPLEX: &str = "a source of BAE's own: left out";
const NO_MOTION: &str = "position, size, turning and opacity: not in this format";
const NO_EASES: &str = "keys with eases: evenly in this format";
const NO_REMAP: &str = "time remapping: left out, it plays at its speed";
const NO_HOLD: &str = "a frame that is held: not in this format, it plays";
const NO_TRANSITION: &str = "transitions: not in this format, a cut";
const NOT_ENOUGH: &str = "too little of the source for its transition: shorter";
const NO_EFFECT: &str = "effects do not go along";
const NO_MASK: &str = "masks do not go along";
const NO_MODE: &str = "its blend mode: not in this format";
const ONE_SCALE: &str = "a scale for each side: the height's";
const CAPTIONS: &str = "captions: they are exported as a file of their own";

impl<'s> Maker<'s> {
    /// The number of `sequence` in the timeline.
    fn edit(&mut self, sequence: &PrimPath) -> Option<usize> {
        if let Some(i) = self.sequences.get(sequence) {
            return Some(*i);
        }
        if self.open.contains(sequence) || !query::is_sequence(self.stage, sequence) {
            return None;
        }
        let cut = Cut::read(self.stage, sequence)?;
        let own = &cut.sequence;
        self.open.push(sequence.clone());
        let mut here = Here {
            s: own,
            frame: own.frame_rate.frame_duration(),
            links: HashMap::new(),
            notes: Vec::new(),
        };
        let mut s = Sequence {
            name: own.name.clone(),
            size: (own.size[0], own.size[1]),
            pixel_aspect: own.pixel_aspect,
            frame_rate: own.frame_rate,
            start_timecode: own.start_timecode,
            mark_in: own.mark_in,
            mark_out: own.mark_out,
            work_in: own.work_in,
            work_out: own.work_out,
            audio_rate: Some(own.audio_sample_rate),
            markers: self.marks(sequence),
            ..Sequence::default()
        };
        // (Where some are heard alone the others are off.)
        let solo = |t: &bae_edit::Track| t.info.solo && t.info.kind == TrackKind::Audio;
        let solo = cut.tracks.iter().any(solo);
        for track in &cut.tracks {
            let info = &track.info;
            let into = match info.kind {
                TrackKind::Video => &mut s.video,
                TrackKind::Audio => &mut s.audio,
                _ => {
                    if !track.clips().is_empty() {
                        here.note(info.name.clone(), CAPTIONS);
                    }
                    continue;
                }
            };
            let view = self.stage.prim(&info.path);
            let level = view.map(|v| read(&v, "audio:level", 0, &number));
            let mut made = Track {
                name: info.name.clone(),
                enabled: match info.kind {
                    TrackKind::Audio => !info.muted && (info.solo || !solo),
                    _ => info.enabled,
                },
                locked: info.locked,
                sync_lock: info.sync_lock,
                level: level.unwrap_or_default().unless(0.0),
                ..Track::default()
            };
            let clips = track.clips();
            for clip in clips {
                made.clips.extend(self.cut_clip(clip, info.kind, &mut here));
            }
            for clip in clips {
                self.transitions(clip, clips, &mut made, &mut here);
            }
            made.transitions.sort_by_key(|t| t.start);
            into.push(made);
        }
        s.notes = here.notes;
        let i = self.out.timeline.sequences.len();
        self.out.timeline.sequences.push(s);
        self.sequences.insert(sequence.clone(), i);
        self.open.pop();
        Some(i)
    }

    fn cut_clip(&mut self, own: &Own, kind: TrackKind, here: &mut Here<'_>) -> Option<Clip> {
        let stage = self.stage;
        let v = stage.prim(&own.path)?;
        let of = own.source.as_ref()?;
        let name = match own.name.is_empty() {
            true => name_of(&stage.prim(of)?, of),
            false => own.name.clone(),
        };
        let Some(source) = self.item(of) else {
            here.note(name, COMPLEX);
            return None;
        };
        // (A comp without a sound is on a sound track all the same.)
        let has = &self.out.timeline.sources[source];
        let has = match kind {
            TrackKind::Audio => has.has_audio,
            _ => has.has_video,
        };
        if !has {
            return None;
        }
        let place = &own.place;
        let (start, end) = (place.start(), place.end());
        let speed = place.speed / 100.0;
        let long = Time(((end - start).0 as f64 * speed).round() as i64);
        let first = place.clip_time(start);
        // (Backwards it begins a frame before the end of what it shows.)
        let source_in = match place.reverse {
            true => first + here.frame - long,
            false => first,
        };
        let link = own.link.as_ref().map(|l| {
            *here.links.entry(l.clone()).or_insert_with(|| {
                self.links += 1;
                self.links
            })
        });
        let markers = self.marks(&query::whole(stage, of));
        let within = |m: &Marker| m.time >= source_in && m.time < source_in + long;
        let mut clip = Clip {
            name: name.clone(),
            source: Some(source),
            start,
            end,
            source_in,
            source_out: source_in + long,
            speed,
            reverse: place.reverse,
            enabled: own.enabled,
            markers: markers.into_iter().filter(within).collect(),
            link,
            ..Clip::default()
        };
        if own.remapped {
            match self.can.remap {
                true => clip.remap = remap(&v),
                false => here.note(name.clone(), NO_REMAP),
            }
        }
        if own.hold.is_some() && kind == TrackKind::Video {
            let at = own.held(here.frame).unwrap_or(first);
            match self.can.hold {
                true => {
                    (clip.speed, clip.reverse) = (1.0, false);
                    (clip.source_in, clip.source_out) = (at, at + (end - start));
                    let keys = [at, at + (end - start)];
                    clip.remap = keys
                        .map(|time| RemapKey {
                            time,
                            source: at,
                            ramp: false,
                        })
                        .into();
                }
                false => here.note(name.clone(), NO_HOLD),
            }
        }
        for (group, detail) in [("effects", NO_EFFECT), ("masks", NO_MASK)] {
            let all = own.path.child(group).map(|g| stage.children(&g));
            for one in all.unwrap_or_default() {
                let Some(v) = stage.prim(&one).filter(|v| on(v, "enabled", true)) else {
                    continue;
                };
                here.note(format!("{name} ▸ {}", name_of(&v, &one)), detail);
            }
        }
        match kind {
            TrackKind::Audio => self.cut_sound(&v, &mut clip, here),
            _ => self.cut_picture(&v, &mut clip, own, here),
        }
        let kind = &self.out.timeline.sources[source].kind;
        if matches!(kind, SourceKind::Still | SourceKind::Color(_)) {
            start_at_zero(&mut clip);
        }
        Some(clip)
    }

    fn cut_picture(&self, v: &PrimView<'_>, clip: &mut Clip, own: &Own, here: &mut Here<'_>) {
        let mode = token(v, "blend_mode");
        match self.can.modes.iter().find(|m| **m == mode) {
            Some(mode) => clip.blend_mode = mode,
            None if matches!(mode, "" | "normal") => {}
            None => here.note(clip.name.clone(), NO_MODE),
        }
        clip.frame_blending = match token(v, "frame_interp") {
            "frame_blend" => FrameBlending::Blend,
            "optical_flow" => FrameBlending::OpticalFlow,
            _ => FrameBlending::Off,
        };
        let all = (here.s.size[0], here.s.size[1]);
        let of = own.source.as_ref().and_then(|s| query::size(self.stage, s));
        let size = of.map_or(all, |([w, h], _)| (w, h));
        let place = |attr: &str, of: (u32, u32)| {
            let mut p = read(v, attr, 0, &point(of));
            p.in_fractions([of.0, of.1].map(f64::from));
            off_middle(p)
        };
        let plain = |attr: &str, usual: f64| read(v, attr, 0, &number).unless(usual);
        let [wide, high] = [0, 1].map(|i| read(v, "transform:scale", i, &side(i)));
        let mut m = std::mem::take(&mut clip.motion);
        m.position = place("transform:position", all);
        m.anchor = place("transform:anchor_point", size);
        m.rotation = plain("transform:rotation", 0.0);
        m.anti_flicker = plain("transform:anti_flicker", 0.0);
        let sides = ["crop:left", "crop:top", "crop:right", "crop:bottom"];
        m.crop = sides.map(|s| plain(s, 0.0));
        m.scale_width = (wide != high).then_some(wide);
        m.scale = high;
        // As large as the frame: no format says that by itself.
        if token(v, "fit") == "scale_to_frame"
            && let Some(of) = of
        {
            let by = query::fits(of, here.s, false);
            let larger = |p: Param| match p.is_default() {
                true => Param::of(Value::Number(100.0 * by)),
                false => p.map(by, |v| match v {
                    Value::Number(n) => Value::Number(n * by),
                    v => v.clone(),
                }),
            };
            m.scale = larger(m.scale);
            m.scale_width = m.scale_width.map(larger);
        }
        if m.scale_width.is_none() {
            m.scale = m.scale.unless(100.0);
        } else if !self.can.eases {
            m.scale_width = None;
            here.note(clip.name.clone(), ONE_SCALE);
        }
        let opacity = plain("transform:opacity", 100.0);
        clip.motion = m;
        clip.opacity = opacity;
        let mut moves = false;
        let mut bent = false;
        crate::xmeml::each_param(clip, |p| {
            moves |= !p.is_default();
            let straight = |i: Interp| i != Interp::Bezier;
            bent |= p
                .keys
                .iter()
                .any(|k| !straight(k.interp_in) || !straight(k.interp_out));
        });
        if moves && !self.can.motion {
            here.note(clip.name.clone(), NO_MOTION);
            (clip.motion, clip.opacity) = Default::default();
        } else if bent && !self.can.eases {
            here.note(clip.name.clone(), NO_EASES);
        }
    }

    fn cut_sound(&self, v: &PrimView<'_>, clip: &mut Clip, here: &mut Here<'_>) {
        clip.gain = v.value("audio:gain").and_then(Of::as_f64).unwrap_or(0.0);
        clip.level = read(v, "audio:level", 0, &number).unless(0.0);
        if !self.can.volume && !clip.loudness().is_default() {
            here.note(clip.name.clone(), "its audio levels: not in this format");
            (clip.gain, clip.level) = Default::default();
        }
        if let Some(Of::FloatList(channels)) = v.value("source_channels") {
            clip.channels = channels.iter().map(|c| c.max(0.0) as u32).collect();
        }
    }

    /// The transitions of one clip, where they are and only as long as its source allows.
    fn transitions(&self, own: &Own, all: &[Own], track: &mut Track, here: &mut Here<'_>) {
        let made = |c: &Own, track: &Track| {
            let is = |m: &&Clip| m.start == c.place.start() && m.end == c.place.end();
            track.clips.iter().find(is).cloned()
        };
        for (x, comes) in [(&own.transition_in, true), (&own.transition_out, false)] {
            let Some(x) = x else { continue };
            let place = &own.place;
            let cut = if comes { place.start() } else { place.end() };
            let beside = all.iter().filter(|_| x.both).find(|c| match comes {
                true => c.place.end() == cut,
                false => c.place.start() == cut,
            });
            let other = beside.and_then(|c| made(c, track));
            let Some(clip) = made(own, track) else {
                continue;
            };
            if !self.can.transitions {
                here.note(clip.name.clone(), NO_TRANSITION);
                continue;
            }
            let (goes, comes) = match comes {
                true => (other, Some(clip.clone())),
                false => (Some(clip.clone()), other),
            };
            let (mut before, mut after) = (x.before, x.after);
            if let Some(c) = &comes {
                before = before.min(self.spare(c).0);
            }
            if let Some(c) = &goes {
                after = after.min(self.spare(c).1);
            }
            let whole = |t: Time| Time(t.0.div_euclid(here.frame.0) * here.frame.0);
            let (before, after) = (whole(before), whole(after));
            if (before, after) != (x.before, x.after) {
                here.note(clip.name.clone(), NOT_ENOUGH);
            }
            if before + after <= Time::ZERO {
                continue;
            }
            let view = self.stage.prim(&x.path);
            let percent = |attr: &str, usual: f64| {
                let own = view.as_ref().and_then(|v| v.value(attr)?.as_f64());
                own.unwrap_or(usual)
            };
            let (kind, name) = known(&x.match_name);
            track.transitions.push(Transition {
                match_name: x.match_name.clone(),
                start: cut - before,
                end: cut + after,
                kind,
                name,
                outgoing: goes.is_some(),
                incoming: comes.is_some(),
                ease: (0.0, 0.0),
                percent: (percent("start_percent", 0.0), percent("end_percent", 100.0)),
                reverse: view.as_ref().is_some_and(|v| on(v, "reverse", false)),
                direction: 0,
                border: 0.0,
                params: Vec::new(),
                raw: None,
            });
        }
    }

    /// How much more of its source there is before and after what a clip shows, in the time of
    /// the sequence.
    fn spare(&self, clip: &Clip) -> (Time, Time) {
        let source = clip.source.and_then(|i| self.out.timeline.sources.get(i));
        let long = match source.map(|s| (&s.kind, s.duration)) {
            Some((SourceKind::Media | SourceKind::Sequence(_), Some(long))) => long,
            _ => return (Time::MAX, Time::MAX),
        };
        if !clip.remap.is_empty() {
            return (Time::MAX, Time::MAX);
        }
        let slow = |t: Time| Time((t.0.max(0) as f64 / clip.speed) as i64);
        let (before, after) = (slow(clip.source_in), slow(long - clip.source_out));
        match clip.reverse {
            true => (after, before),
            false => (before, after),
        }
    }

    /// The item a clip shows, as a source.
    fn item(&mut self, path: &PrimPath) -> Option<usize> {
        let path = query::whole(self.stage, path);
        if let Some(i) = self.sources.get(&path) {
            return Some(*i);
        }
        let view = self.stage.prim(&path)?;
        let size = size_of(&view);
        let source = if view.is_a(&PrimType::SEQUENCE) {
            let i = self.edit(&path)?;
            let of = query::source(self.stage, &path)?;
            Source {
                name: name_of(&view, &path),
                kind: SourceKind::Sequence(i),
                size,
                frame_rate: of.frame_rate,
                duration: of.duration,
                has_video: of.picture,
                has_audio: of.sound,
                ..Source::default()
            }
        } else if view.is_a(&PrimType::COMP) {
            return self.picture_of(&path);
        } else if view.is_a(&PrimType::ASSET) {
            match token(&view, "kind") {
                "solid" => {
                    let color = match view.value("solid_color") {
                        Some(Of::Color(c)) => *c,
                        _ => [0.0, 0.0, 0.0, 1.0],
                    };
                    // (Nothing can be seen of it.)
                    if color[3] <= 0.0 {
                        return None;
                    }
                    Source {
                        name: name_of(&view, &path),
                        kind: SourceKind::Color([color[0], color[1], color[2]]),
                        size,
                        has_video: true,
                        alpha: Some(false),
                        ..Source::default()
                    }
                }
                "adjustment" | "generator" => return None,
                _ => {
                    let own = Cut::read(self.stage, &path).map(|t| t.sequence);
                    Source {
                        start_timecode: own.map_or(Time::ZERO, |s| s.start_timecode),
                        ..self.footage(&view, &path)
                    }
                }
            }
        } else {
            return None;
        };
        let i = self.out.timeline.sources.len();
        if source.path.is_some() {
            self.out.footage.push((i, path.clone()));
        }
        self.out.timeline.sources.push(source);
        self.sources.insert(path, i);
        Some(i)
    }

    /// A comp as one picture to be rendered, with its sound.
    fn picture_of(&mut self, comp: &PrimPath) -> Option<usize> {
        let view = self.stage.prim(comp)?;
        let of = query::source(self.stage, comp)?;
        let frame = Frame {
            size: size_of(&view)?,
            aspect: view
                .value("pixel_aspect")
                .and_then(Of::as_f64)
                .unwrap_or(1.0),
            rate: of.frame_rate?,
            long: of.duration?,
        };
        let layers = self.stage.children(&comp.child("layers").ok()?).into_iter();
        let layers = layers.filter_map(|p| Layer::read(self.stage, p, frame.long));
        let layers: Vec<Layer<'s>> = layers.filter(|l| l.seen() && l.enabled).collect();
        let all = |l: &Layer<'_>| l.from <= Time::ZERO && l.to >= frame.long;
        let still = layers.iter().all(|l| self.is_still(l) && all(l));
        let sound = self.has_sound(comp, 0);
        let still = still && !sound;
        let i = self.out.timeline.sources.len();
        self.out.timeline.sources.push(Source {
            name: name_of(&view, comp),
            kind: match still {
                true => SourceKind::Still,
                false => SourceKind::Media,
            },
            size: Some(frame.size),
            pixel_aspect: Some(frame.aspect),
            frame_rate: Some(frame.rate),
            duration: (!still).then_some(frame.long),
            has_video: true,
            has_audio: sound,
            alpha: Some(true),
            ..Source::default()
        });
        self.out.renders.push(Render {
            comp: comp.clone(),
            layers: layers.into_iter().map(|l| l.path).collect(),
            from: Time::ZERO,
            to: frame.long,
            still,
            source: i,
        });
        self.sources.insert(comp.clone(), i);
        Some(i)
    }

    /// Of what is rendered only that part which a clip shows or needs for a transition. Stills
    /// have no time of their own.
    fn only_what_is_seen(&mut self) {
        let t = &mut self.out.timeline;
        for r in &mut self.out.renders {
            let mut seen: Option<(Time, Time)> = None;
            let tracks = t
                .sequences
                .iter()
                .flat_map(|s| s.video.iter().chain(&s.audio));
            for track in tracks {
                for c in track.clips.iter().filter(|c| c.source == Some(r.source)) {
                    // (A held frame is one.)
                    let held = c.remap.iter().map(|k| k.source);
                    let (mut from, mut to) = (c.source_in, c.source_out);
                    if let Some(first) = held.clone().min() {
                        (from, to) = (first, held.max().unwrap_or(first));
                    }
                    for x in &track.transitions {
                        let more = |t: Time| Time((t.0.max(0) as f64 * c.speed).ceil() as i64);
                        let near = |at: Time| at >= x.start && at <= x.end;
                        let head = more(c.start - x.start);
                        let tail = more(x.end - c.end);
                        let (head, tail) = match c.reverse {
                            true => (tail, head),
                            false => (head, tail),
                        };
                        if near(if c.reverse { c.end } else { c.start }) {
                            from -= head;
                        }
                        if near(if c.reverse { c.start } else { c.end }) {
                            to += tail;
                        }
                    }
                    let (a, b) = seen.unwrap_or((from, to));
                    seen = Some((a.min(from), b.max(to)));
                }
            }
            let rate = t.sources[r.source].frame_rate.unwrap_or(FrameRate::FPS_25);
            let one = rate.frame_duration();
            let (from, to) = seen.unwrap_or((Time::ZERO, r.to));
            let from = rate.frame_to_time(rate.time_to_frame(from.max(Time::ZERO)));
            let to = rate.frame_to_time(rate.time_to_frame(to - Time(1)) + 1);
            let to = to.min(r.to).max(from + one);
            if !r.still {
                (r.from, r.to) = (from, to);
                t.sources[r.source].duration = Some(to - from);
            }
            let tracks = t.sequences.iter_mut();
            let tracks = tracks.flat_map(|s| s.video.iter_mut().chain(&mut s.audio));
            let clips = tracks.flat_map(|t| &mut t.clips);
            for c in clips.filter(|c| c.source == Some(r.source)) {
                match r.still {
                    true => start_at_zero(c),
                    false => earlier(c, from),
                }
            }
        }
    }

    /// The markers of a sequence or of an item.
    fn marks(&self, of: &PrimPath) -> Vec<Marker> {
        let marker = |m: query::Marker| {
            let v = self.stage.prim(&m.path);
            let word = |attr: &str| v.as_ref().map_or("", |v| token(v, attr)).to_owned();
            Marker {
                chapter: word("marker:type") == "chapter",
                url: word("url"),
                time: m.time,
                duration: m.duration,
                name: m.name,
                comment: m.comment,
                color: None,
            }
        };
        let all = query::markers(self.stage, of).into_iter();
        all.map(marker).collect()
    }
}

/// All that a clip says in the time of its source, `by` earlier.
fn earlier(clip: &mut Clip, by: Time) {
    crate::xmeml::each_param(clip, |p| p.keys.iter_mut().for_each(|k| k.time -= by));
    clip.markers.iter_mut().for_each(|m| m.time -= by);
    for k in &mut clip.remap {
        (k.time, k.source) = (k.time - by, k.source - by);
    }
    (clip.source_in, clip.source_out) = (clip.source_in - by, clip.source_out - by);
}

/// What stands still has no time of its own.
fn start_at_zero(clip: &mut Clip) {
    clip.remap.clear();
    earlier(clip, clip.source_in);
}

/// Time Remapping as the keys a file has.
fn remap(v: &PrimView<'_>) -> Vec<RemapKey> {
    let Some(a) = v.attr("time:remap") else {
        return Vec::new();
    };
    let key = |(t, k): (&Time, &bae_model::Keyframe)| {
        let source = match &k.value {
            Of::Time(t) => *t,
            v => Time::from_seconds(v.as_f64()?),
        };
        Some(RemapKey {
            time: *t,
            source,
            ramp: k.interp_out == bae_model::Interpolation::Bezier,
        })
    };
    a.keyframes.iter().filter_map(key).collect()
}

/// What a transition is, and what applications call it.
fn known(match_name: &str) -> (TransitionKind, String) {
    let own = match_name.strip_prefix("AE.").unwrap_or(match_name);
    let own = own.strip_prefix("ADBE ").unwrap_or(own);
    let own = own.strip_prefix("AE_").unwrap_or(own);
    let own = own.strip_prefix("Impact_").unwrap_or(own);
    let own = own.strip_suffix(" New").unwrap_or(own).replace('_', " ");
    let is = |s: &str| own.eq_ignore_ascii_case(s);
    let (kind, name) = if is("Cross Dissolve") || is("Dissolve") {
        (TransitionKind::CrossDissolve, "Cross Dissolve")
    } else if is("Dip To Black") {
        (TransitionKind::DipToBlack, "Dip to Black")
    } else if is("Dip To White") {
        (TransitionKind::DipToWhite, "Dip to White")
    } else if is("Constant Gain") {
        (TransitionKind::ConstantGain, "Constant Gain")
    } else if is("Constant Power") {
        (TransitionKind::ConstantPower, "Constant Power")
    } else if is("Exponential Fade") {
        (TransitionKind::ExponentialFade, "Exponential Fade")
    } else if own.to_lowercase().ends_with("dissolve") {
        (TransitionKind::OtherDissolve, "")
    } else {
        (TransitionKind::Other, "")
    };
    let name = if name.is_empty() { &own } else { name };
    (kind, name.to_owned())
}

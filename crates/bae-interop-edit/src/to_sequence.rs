//! Sequences as sequences: the tracks, clips and transitions of an edit as
//! `docs/spec/pr/edit-model.md` has them. A clip keeps the times its file has:
//! what it shows, and its keys, in the source's own time.

use std::collections::HashMap;
use std::path::Path as FilePath;

use bae_interop_ae::{EffectLookup, Interchange};
use bae_model::{AttrSpec, PrimPath, PrimTree, PrimType, Time, Value};

use crate::items::{
    Clock, Items, NOT_HERE, Names, attr, container, float, free_name, keep, marker, mask, point,
    prim, put, remapped, scale, set, setting, token,
};
use crate::timeline::{
    self as edit, Clip, FrameBlending, Param, Sequence, SourceKind, Timeline, Track, Transition,
    TransitionKind,
};
use crate::to_comp::Choice;
use crate::transitions::known;

/// The sequences `choice` names, and what they show, as BAE's own, with their
/// footage and folders: the document `bae-interop-ae` imports. `file` is where
/// the timeline was read from, `effects` knows what BAE's effects have for
/// parameters.
pub fn to_sequences<'t>(
    t: &'t Timeline,
    file: &FilePath,
    choice: &Choice,
    effects: EffectLookup<'t>,
) -> Interchange {
    let mut made = Maker {
        t,
        audio: choice.audio,
        sequences: Names::new("sequences"),
        of: HashMap::new(),
        wanted: Vec::new(),
        items: Items::new(t, file, effects),
    };
    made.items.keeps = true;
    let all = || (0..t.sequences.len()).collect();
    for i in choice.sequences.clone().unwrap_or_else(all) {
        if i < t.sequences.len() {
            made.path_of(i);
        }
    }
    while let Some(i) = made.wanted.pop() {
        made.sequence(i);
    }
    made.items.document(file, Vec::new(), made.sequences.trees)
}

struct Maker<'t> {
    t: &'t Timeline,
    audio: bool,
    sequences: Names,
    of: HashMap<usize, PrimPath>,
    wanted: Vec<usize>,
    items: Items<'t>,
}

/// What a track is called, the lowest of its kind first.
fn track_name(kind: &str, number: usize) -> String {
    match number {
        0 => kind.to_owned(),
        n => format!("{kind}_{n}"),
    }
}

/// As the file has it, in the source's time or, for a track, the sequence's.
fn own(p: &Param, value: impl Fn(&edit::Value) -> Option<Value>) -> AttrSpec {
    let mut p = p.clone();
    p.keys.retain(|k| !k.added);
    attr(&p, |t| t, value)
}

impl<'t> Maker<'t> {
    /// Where a sequence will be; it is made when its turn comes.
    fn path_of(&mut self, i: usize) -> PrimPath {
        if let Some(p) = self.of.get(&i) {
            return p.clone();
        }
        let name = self.sequences.free(&self.t.sequences[i].name);
        let p = self.sequences.path(&name);
        self.of.insert(i, p.clone());
        self.wanted.push(i);
        p
    }

    fn sequence(&mut self, i: usize) {
        let s = &self.t.sequences[i];
        let path = self.of[&i].clone();
        let mut t = prim(path.name(), PrimType::SEQUENCE);
        set(&mut t, "name", Value::String(s.name.clone()));
        set(&mut t, "frame_rate", Value::FrameRate(s.frame_rate));
        set(&mut t, "width", Value::Int(i64::from(s.size.0)));
        set(&mut t, "height", Value::Int(i64::from(s.size.1)));
        if s.pixel_aspect != 1.0 {
            set(&mut t, "pixel_aspect", Value::Float(s.pixel_aspect));
        }
        if s.start_timecode != Time::ZERO {
            set(&mut t, "start_timecode", Value::Time(s.start_timecode));
        }
        if let Some(rate) = s.audio_rate {
            set(&mut t, "audio_sample_rate", Value::Int(i64::from(rate)));
        }
        // (There always is one; it says something where it leaves some out.)
        let (from, to) = (s.work_in.unwrap_or_default(), s.work_out);
        let part = from > Time::ZERO || to.is_some_and(|to| to < s.duration());
        let work = |t| part.then_some(t);
        let marks = [
            ("mark_in", s.mark_in),
            ("mark_out", s.mark_out),
            ("work_in", work(from)),
            ("work_out", to.and_then(work)),
        ];
        for (name, at) in marks {
            if let Some(at) = at {
                set(&mut t, name, Value::Time(at));
            }
        }
        if let Some(folder) = self.items.folder(&s.bins) {
            set(&mut t, "folder", Value::PrimRef(folder));
        }
        for n in &s.notes {
            self.items.note(path.as_str(), n.what.clone(), n.detail);
        }
        let audio: &[Track] = if self.audio { &s.audio } else { &[] };
        for (kind, tracks) in [("video", &s.video[..]), ("audio", audio)] {
            for (number, track) in tracks.iter().enumerate() {
                let made = self.track(s, &path, (kind, number), track);
                t.children.push(made);
            }
        }
        for (number, track) in s.captions.iter().enumerate() {
            let made = self.track(s, &path, ("caption", number), track);
            t.children.push(made);
        }
        keep(&mut t, s.raw.as_deref());
        let markers = s.markers.iter().enumerate();
        let markers: Vec<_> = markers.map(|(i, m)| marker(i, m)).collect();
        if !markers.is_empty() {
            t.children.push(container("markers", markers));
        }
        self.sequences.trees.push(t);
    }

    fn track(
        &mut self,
        s: &'t Sequence,
        sequence: &PrimPath,
        (kind, number): (&'static str, usize),
        track: &'t Track,
    ) -> PrimTree {
        let mut t = prim(&track_name(kind, number), PrimType::TRACK);
        let at = format!("{sequence}/{}", t.name);
        set(&mut t, "track_kind", token(kind));
        if !track.name.is_empty() {
            set(&mut t, "name", Value::String(track.name.clone()));
        }
        if !track.enabled {
            let (switch, off) = match kind {
                "audio" => ("muted", true),
                _ => ("enabled", false),
            };
            set(&mut t, switch, Value::Bool(off));
        }
        if track.locked {
            set(&mut t, "locked", Value::Bool(true));
        }
        if !track.sync_lock {
            set(&mut t, "sync_lock", Value::Bool(false));
        }
        if !track.level.is_default() {
            put(&mut t, "audio:level", own(&track.level, float));
        }
        for n in &track.notes {
            self.items.note(&at, n.what.clone(), n.detail);
        }
        keep(&mut t, track.raw.as_deref());
        let mut names = HashMap::new();
        for clip in &track.clips {
            let made = self.clip(s, &at, kind == "audio", clip, &mut names);
            t.children.push(made);
        }
        for x in &track.transitions {
            self.transition(s, track, &mut t, x, &at);
        }
        t
    }

    fn clip(
        &mut self,
        s: &'t Sequence,
        track: &str,
        audio: bool,
        clip: &'t Clip,
        names: &mut HashMap<String, usize>,
    ) -> PrimTree {
        let source = clip.source.and_then(|i| self.t.sources.get(i));
        let of = source.map_or("", |s| s.name.as_str());
        let name = Some(clip.name.as_str()).filter(|n| !n.is_empty());
        let mut t = prim(&free_name(names, name.unwrap_or(of)), PrimType::CLIP);
        let at = format!("{track}/{}", t.name);
        for n in &clip.notes {
            self.items.note(&at, n.what.clone(), n.detail);
        }
        // Without one of its own it is called as its source is.
        if let Some(name) = name.filter(|n| *n != of) {
            set(&mut t, "name", Value::String(name.to_owned()));
        }
        if let Some(shows) = self.shown(clip, s, &mut t, &at) {
            self.items.mark(&shows, &clip.markers);
            set(&mut t, "source", Value::PrimRef(shows));
        }

        // When it is there and what it shows. Backwards it begins a frame of
        // the sequence before the end (`bae_edit::Place`).
        let frame = s.frame_rate.frame_duration();
        let shows = match clip.reverse {
            true => clip.source_out - frame,
            false => clip.source_in,
        };
        let start = on_frame(s, clip.start);
        let times = [
            ("anchor", start),
            ("anchor_source", shows),
            ("tail", on_frame(s, clip.end) - start),
        ];
        for (name, at) in times {
            set(&mut t, name, Value::Time(at));
        }
        if clip.speed != 1.0 {
            set(&mut t, "speed", Value::Float(clip.speed * 100.0));
        }
        if clip.reverse {
            set(&mut t, "reverse", Value::Bool(true));
        }
        if !clip.enabled {
            set(&mut t, "enabled", Value::Bool(false));
        }
        if let Some(link) = clip.link {
            set(&mut t, "link", Value::String(format!("link_{}", link + 1)));
        }
        if !clip.remap.is_empty() {
            let keys = clip.remap.iter().map(|k| (k.time, k.source, k.ramp));
            let keys = remapped(&keys.collect::<Vec<_>>()).into_iter();
            let time = |v: Value| match v {
                Value::Float(v) => Value::Time(Time::from_seconds(v)),
                v => v,
            };
            let keyframes = keys.map(|(at, mut k)| {
                k.value = time(k.value);
                (at, k)
            });
            let spec = AttrSpec {
                keyframes: keyframes.collect(),
                ..AttrSpec::default()
            };
            set(&mut t, "time:remap_enabled", Value::Bool(true));
            put(&mut t, "time:remap", spec);
        }
        if audio {
            self.sound(clip, &mut t, &at);
        } else {
            self.picture(clip, s, &mut t, frame);
        }
        let size = source.and_then(|s| s.size).unwrap_or(s.size);
        let effects = (self.items).effects(clip, size, &Clock::OWN, &at, |_, _| false);
        if !effects.is_empty() {
            t.children.push(container("effects", effects));
        }
        t
    }

    /// Motion, Opacity and how frames are made between those there are.
    fn picture(&self, clip: &Clip, s: &Sequence, t: &mut PrimTree, frame: Time) {
        let source = clip.source.and_then(|i| self.t.sources.get(i));
        let size = source.and_then(|s| s.size).unwrap_or(s.size);
        let m = &clip.motion;
        for (name, p, of) in [
            ("transform:position", &m.position, s.size),
            ("transform:anchor_point", &m.anchor, size),
        ] {
            if !p.is_default() {
                put(t, name, own(p, point(of)));
            }
        }
        if !m.scale.is_default() || m.scale_width.is_some() {
            let both = scale(&m.scale, m.scale_width.as_ref(), 1.0, frame, |t| t);
            put(t, "transform:scale", flat(both));
        }
        if m.scale_width.is_some() {
            set(t, "transform:uniform_scale", Value::Bool(false));
        }
        let [left, top, right, bottom] = &m.crop;
        for (name, p) in [
            ("transform:rotation", &m.rotation),
            ("transform:anti_flicker", &m.anti_flicker),
            ("crop:left", left),
            ("crop:top", top),
            ("crop:right", right),
            ("crop:bottom", bottom),
            ("transform:opacity", &clip.opacity),
        ] {
            if !p.is_default() {
                put(t, name, own(p, float));
            }
        }
        if !clip.blend_mode.is_empty() {
            set(t, "blend_mode", token(clip.blend_mode));
        }
        if clip.scale_to_frame {
            set(t, "fit", token("scale_to_frame"));
        }
        match clip.frame_blending {
            FrameBlending::Off => {}
            FrameBlending::Blend => set(t, "frame_interp", token("frame_blend")),
            FrameBlending::OpticalFlow => set(t, "frame_interp", token("optical_flow")),
        }
        let masks = clip.masks.iter().enumerate();
        let masks: Vec<_> = masks
            .filter_map(|(i, m)| mask(i, m, size, &Clock::OWN))
            .collect();
        if !masks.is_empty() {
            t.children.push(container("masks", masks));
        }
    }

    fn sound(&mut self, clip: &Clip, t: &mut PrimTree, at: &str) {
        if clip.gain != 0.0 {
            set(t, "audio:gain", Value::Float(clip.gain));
        }
        if !clip.level.is_default() {
            put(t, "audio:level", own(&clip.level, float));
        }
        if clip.channel_levels.iter().any(|p| !p.is_default()) {
            self.items.note(at, "Channel Volume".into(), NOT_HERE);
        }
        // (All of a stereo or a mono source, one after the other, is what a
        // clip that says nothing plays.)
        let known = [&[0][..], &[0, 1]].contains(&&clip.channels[..]);
        if !clip.channels.is_empty() && !known {
            let channels = clip.channels.iter().map(|c| f64::from(*c)).collect();
            set(t, "source_channels", Value::FloatList(channels));
        }
    }

    /// What a clip shows, as an item of the project.
    fn shown(&mut self, clip: &Clip, s: &Sequence, t: &mut PrimTree, at: &str) -> Option<PrimPath> {
        let i = clip.source?;
        let source = self.t.sources.get(i)?;
        let size = source.size.unwrap_or(s.size);
        match &source.kind {
            SourceKind::Sequence(of) => {
                let path = self.path_of(*of);
                let nested = &self.t.sequences[*of];
                if let Some(camera) = clip.camera.filter(|_| nested.multicam) {
                    set(t, "multicam", Value::Bool(true));
                    let angle = path.child(&track_name("video", camera));
                    if let Ok(angle) = angle
                        && camera < nested.video.len()
                    {
                        set(t, "multicam:angle", Value::PrimRef(angle));
                    }
                }
                Some(path)
            }
            SourceKind::Color(rgb) => Some(self.items.solid(&source.name, *rgb, size)),
            SourceKind::Adjustment => Some(self.items.asset(i, "adjustment", size)),
            SourceKind::Transparent => Some(self.items.generated(i, "transparent_video", size)),
            SourceKind::Generated(what) => {
                let detail = "made in Premiere itself: its place is kept, BAE cannot draw it yet";
                self.items.note(at, source.name.clone(), detail);
                Some(self.items.generated(i, what, size))
            }
            SourceKind::AeComp { .. } | SourceKind::Media | SourceKind::Still => {
                Some(self.items.footage(i, size, at))
            }
        }
    }

    /// A transition, at the clip that comes in it or, where none does, at the
    /// one that goes.
    fn transition(
        &mut self,
        s: &Sequence,
        track: &Track,
        made: &mut PrimTree,
        x: &Transition,
        at: &str,
    ) {
        let (from, to) = (on_frame(s, x.start), on_frame(s, x.end));
        let within = |t: Time| t >= from && t <= to;
        // (A file may not say which sides it has.)
        let said = x.outgoing || x.incoming;
        let clips = &track.clips;
        let goes = clips
            .iter()
            .rposition(|c| within(on_frame(s, c.end)) && c.start < x.start)
            .filter(|_| x.outgoing || !said);
        let comes = clips
            .iter()
            .position(|c| within(on_frame(s, c.start)) && c.end > x.end)
            .filter(|_| x.incoming || !said);
        let (i, name, cut) = match (goes, comes) {
            (_, Some(i)) => (i, "transition_in", on_frame(s, clips[i].start)),
            (Some(i), None) => (i, "transition_out", on_frame(s, clips[i].end)),
            (None, None) => {
                self.items
                    .note(at, x.name.clone(), "no clip for it here: left out");
                return;
            }
        };
        let mut t = prim(name, PrimType::TRANSITION);
        let at = format!("{at}/{}/{name}", made.children[i].name);
        let known = known(&x.match_name);
        // Premiere's own name, as an effect's: the older and the newer version
        // of one look different. Without one, what Premiere 26 adds.
        let usual = match x.kind {
            TransitionKind::CrossDissolve => "AE_Impact_Dissolve",
            TransitionKind::DipToBlack => "AE_Impact_Dip_To_Black",
            TransitionKind::DipToWhite => "AE_Impact_Dip_To_White",
            TransitionKind::ConstantGain => "Constant Gain",
            TransitionKind::ConstantPower => "Constant Power",
            TransitionKind::ExponentialFade => "Exponential Fade",
            TransitionKind::OtherDissolve | TransitionKind::Other => {
                if known.is_none() {
                    let detail = "a transition BAE does not have yet: kept, a cross dissolve here";
                    self.items.note(&at, x.name.clone(), detail);
                }
                &x.name
            }
        };
        let own_name = x.match_name.strip_prefix("AE.").unwrap_or(&x.match_name);
        let match_name = if own_name.is_empty() { usual } else { own_name };
        set(&mut t, "match_name", Value::String(match_name.to_owned()));
        set(&mut t, "before", Value::Time(cut - from));
        set(&mut t, "after", Value::Time(to - cut));
        if goes.is_none() || comes.is_none() {
            set(&mut t, "sides", token("own"));
        }
        for (attr, percent, usual) in [
            ("start_percent", x.percent.0, 0.0),
            ("end_percent", x.percent.1, 100.0),
        ] {
            if percent != usual {
                set(&mut t, attr, Value::Float(percent.clamp(0.0, 100.0)));
            }
        }
        if x.reverse {
            set(&mut t, "reverse", Value::Bool(true));
        }
        for p in &x.params {
            let (Some(id), Some(v)) = (p.id, p.param.value.as_ref().and_then(setting)) else {
                continue;
            };
            if known.is_none_or(|k| k.params.contains(&id)) {
                put(&mut t, format!("param:{id:04}"), AttrSpec::with_value(v));
            }
        }
        if let Some(known) = known {
            if let Some(from) = known.option(x.direction) {
                put(
                    &mut t,
                    "param:0008",
                    AttrSpec::with_value(Value::Float(from)),
                );
            }
            let not_drawn = known.not_drawn(x);
            if !not_drawn.is_empty() {
                let detail = format!("not drawn yet, kept: {}", not_drawn.join(", "));
                self.items.note(&at, x.name.clone(), &detail);
            }
        }
        keep(&mut t, x.raw.as_deref());
        made.children[i].children.push(t);
    }
}

/// On the frame, where a file is a hair next to it. (Premiere writes some a
/// hundred-millionth of a second off.)
fn on_frame(s: &Sequence, at: Time) -> Time {
    let frame = bae_edit::nearest_frame(s.frame_rate, at);
    let near = (frame - at).0.abs() < 100;
    if near { frame } else { at }
}

/// A scale without its depth.
fn flat(mut a: AttrSpec) -> AttrSpec {
    let two = |v: &mut Value| {
        if let Value::Vec3([x, y, _]) = *v {
            *v = Value::Vec2([x, y]);
        }
    };
    a.value.iter_mut().for_each(two);
    for k in a.keyframes.values_mut() {
        two(&mut k.value);
        k.ease_in.truncate(2);
        k.ease_out.truncate(2);
    }
    a
}

//! Sequences as the comps After Effects makes of them when it imports a
//! Premiere project: a layer for each clip, the top track's on top, the
//! sound's below; speed as time stretch, Motion and Opacity as the layer's
//! transform, dissolves as opacity keys, nested sequences as pre-comps.
//!
//! The result is the document `bae-interop-ae` imports ([`Interchange`]).

use std::collections::{HashMap, HashSet};
use std::path::Path as FilePath;
use std::sync::Arc;

use bae_interop_ae::format::{Generator, Source as Origin};
use bae_interop_ae::{AssetEntry, EffectLookup, Interchange, ReportItem};
use bae_model::effect::ParamKind;
use bae_model::{
    AttrSpec, BezierPath, Ease, Interpolation, Keyframe, PrimPath, PrimSpec, PrimTree, PrimType,
    Time, Value,
};

use crate::curve::{joined, sample};
use crate::linked::Projects;
use crate::timeline::{
    self as edit, Clip, FrameBlending, Interp, Key, Mask, Param, Sequence, Source, SourceKind,
    Timeline, Track, Transition, TransitionKind,
};

/// What of a timeline to bring over.
#[derive(Clone, Debug)]
pub struct Choice {
    /// Indexes of [`Timeline::sequences`]; `None`: all.
    pub sequences: Option<Vec<usize>>,
    /// The sound tracks too.
    pub audio: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Choice {
            sequences: None,
            audio: true,
        }
    }
}

/// The sequences `choice` names (and what they show) as an AE project's
/// comps, footage and folders. `file` is where the timeline was read from:
/// linked After Effects projects are looked for next to it. `effects` knows
/// what BAE's effects have for parameters.
pub fn to_comps<'t>(
    t: &'t Timeline,
    file: &FilePath,
    choice: &Choice,
    effects: EffectLookup<'t>,
) -> Interchange {
    let mut doc = Interchange::new(Generator {
        name: "bae-interop-edit".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    });
    doc.source = Some(Origin {
        project_path: Some(file.to_string_lossy().into_owned()),
        project_name: Some(t.name.clone()),
    });
    let mut made = Maker {
        t,
        audio: choice.audio,
        comps: Names::new("comps"),
        assets: Names::new("assets"),
        folders: Names::new("folders"),
        comp_trees: Vec::new(),
        of_sequence: HashMap::new(),
        wanted: Vec::new(),
        of_source: HashMap::new(),
        of_bins: HashMap::new(),
        report: Vec::new(),
        entries: Vec::new(),
        linked: Projects::new(file),
        effects,
    };
    for n in &t.notes {
        made.note("", n.what.clone(), n.detail);
    }
    let all = || (0..t.sequences.len()).collect();
    for i in choice.sequences.clone().unwrap_or_else(all) {
        if i < t.sequences.len() {
            made.comp_of(i, None);
        }
    }
    while let Some((i, camera)) = made.wanted.pop() {
        made.sequence(i, camera);
    }
    let Maker {
        comps,
        assets,
        folders,
        comp_trees,
        report,
        entries,
        linked,
        ..
    } = made;
    let mut trees = [folders.trees, assets.trees, comp_trees];
    linked.into_document(&mut trees, &mut doc);
    for (name, children) in [folders.root, assets.root, comps.root]
        .into_iter()
        .zip(trees)
    {
        doc.prims.push(PrimTree {
            name: name.to_owned(),
            spec: PrimSpec::default(),
            children,
        });
    }
    doc.assets.extend(entries);
    doc.report.unsupported.extend(report);
    doc
}

/// The prims of one container: names that are free, and what has been made.
struct Names {
    root: &'static str,
    taken: HashMap<String, usize>,
    trees: Vec<PrimTree>,
}

impl Names {
    fn new(root: &'static str) -> Self {
        Names {
            root,
            taken: HashMap::new(),
            trees: Vec::new(),
        }
    }

    fn free(&mut self, name: &str) -> String {
        free_name(&mut self.taken, name)
    }

    fn path(&self, name: &str) -> PrimPath {
        path(&format!("/{}/{name}", self.root))
    }
}

/// A prim name for `name` that nothing in `taken` has (which counts them, so
/// that a thousand clips of one file do not try a thousand names each).
fn free_name(taken: &mut HashMap<String, usize>, name: &str) -> String {
    let base = bae_interop_ae::prim_name(name, "item");
    let mut candidate = base.clone();
    loop {
        match taken.get_mut(&candidate) {
            None => {
                taken.insert(candidate.clone(), 1);
                return candidate;
            }
            Some(_) => {
                let n = taken.entry(base.clone()).or_insert(1);
                *n += 1;
                candidate = format!("{base}_{n}");
            }
        }
    }
}

fn path(p: &str) -> PrimPath {
    PrimPath::new(p).expect("made of valid names")
}

fn prim(name: &str, ty: PrimType) -> PrimTree {
    PrimTree {
        name: name.to_owned(),
        spec: PrimSpec::def(ty),
        children: Vec::new(),
    }
}

fn set(t: &mut PrimTree, attr: &'static str, value: Value) {
    let value = AttrSpec::with_value(value);
    t.spec.attrs.insert(attr.into(), value);
}

fn put(t: &mut PrimTree, attr: impl Into<String>, spec: AttrSpec) {
    t.spec.attrs.insert(attr.into().into(), spec);
}

fn token(v: &str) -> Value {
    Value::Enum(v.into())
}

fn container(name: &str, children: Vec<PrimTree>) -> PrimTree {
    PrimTree {
        name: name.to_owned(),
        spec: PrimSpec::default(),
        children,
    }
}

struct Maker<'t> {
    t: &'t Timeline,
    audio: bool,
    comps: Names,
    assets: Names,
    folders: Names,
    comp_trees: Vec<PrimTree>,
    /// The comp of a sequence, seen by one camera or whole.
    of_sequence: HashMap<(usize, Option<usize>), PrimPath>,
    wanted: Vec<(usize, Option<usize>)>,
    /// Sources, and which of the comps' sizes they were made for (colors).
    of_source: HashMap<(usize, (u32, u32)), PrimPath>,
    of_bins: HashMap<Vec<String>, PrimPath>,
    report: Vec<ReportItem>,
    entries: Vec<AssetEntry>,
    linked: Projects,
    effects: EffectLookup<'t>,
}

/// When a clip is there, its transitions included, and how it comes and goes.
#[derive(Clone, Default)]
struct Shown {
    from: Time,
    to: Time,
    fade_in: Option<Fade>,
    fade_out: Option<Fade>,
    /// The clip before it, that it dissolves from.
    after: Option<usize>,
}

#[derive(Clone, Copy)]
struct Fade {
    from: Time,
    to: Time,
    kind: TransitionKind,
    ease: (f64, f64),
}

/// A clip's own time (what its keys are in) ↔ the comp's.
struct Clock {
    /// The layer's.
    start: Time,
    stretch: f64,
    /// A clip's time is this times its layer's, plus an offset.
    rate: f64,
    offset: Time,
}

impl Clock {
    fn of(clip: &Clip, source: Option<&Source>, frame: Time) -> Self {
        let speed = clip.speed;
        let over = |t: Time| Time((t.0 as f64 / speed).round() as i64);
        // A picture that never ends: its time starts with the clip.
        let endless = source.is_none_or(|s| {
            !matches!(
                s.kind,
                SourceKind::Media | SourceKind::Sequence(_) | SourceKind::AeComp { .. }
            )
        });
        if !clip.remap.is_empty() {
            return Clock {
                start: clip.start - over(clip.source_in),
                stretch: 100.0,
                rate: speed,
                offset: Time::ZERO,
            };
        }
        if endless {
            return Clock {
                start: clip.start,
                stretch: 100.0,
                rate: speed,
                offset: clip.source_in,
            };
        }
        if clip.reverse {
            // The last frame is the first one shown.
            let own = source.and_then(|s| s.frame_rate);
            let frame = own.map_or(frame, |r| r.frame_duration());
            let last = clip.source_out.max(clip.source_in + frame) - frame;
            return Clock {
                start: clip.start + over(last),
                stretch: -100.0 / speed,
                rate: 1.0,
                offset: Time::ZERO,
            };
        }
        Clock {
            start: clip.start - over(clip.source_in),
            stretch: 100.0 / speed,
            rate: 1.0,
            offset: Time::ZERO,
        }
    }

    /// The layer's time of a clip's.
    fn layer(&self, clip: Time) -> Time {
        Time(((clip - self.offset).0 as f64 / self.rate).round() as i64)
    }

    fn comp(&self, layer: Time) -> Time {
        Time(self.start.0 + (layer.0 as f64 * self.stretch / 100.0).round() as i64)
    }

    /// The layer's time at a comp's.
    fn at(&self, comp: Time) -> Time {
        Time(((comp - self.start).0 as f64 * 100.0 / self.stretch).round() as i64)
    }

    /// A clip's parameter in its layer's time.
    fn param(&self, p: &Param) -> Param {
        let mut p = p.clone();
        for k in &mut p.keys {
            k.time = self.layer(k.time);
            k.ease_in.speed *= self.rate;
            k.ease_out.speed *= self.rate;
        }
        p
    }
}

/// A place in a comp and what is there.
struct Scene<'t> {
    sequence: &'t Sequence,
    comp: PrimPath,
    frame: Time,
    names: HashMap<String, usize>,
    /// The picture layers made: their track, where they show, their name.
    placed: Vec<(usize, Time, Time, String)>,
    /// Track Matte Keys: a layer, and the track and way it is cut out by.
    mattes: Vec<Matte>,
}

struct Matte {
    layer: String,
    from: Time,
    to: Time,
    track: usize,
    token: &'static str,
}

impl<'t> Maker<'t> {
    fn note(&mut self, at: &str, what: String, detail: &str) {
        self.report.push(ReportItem {
            // Its message is shown as it is.
            code: "aep_not_read".into(),
            path: Some(at.to_owned()).filter(|p| !p.is_empty()),
            match_name: Some(what),
            message: Some(detail.to_owned()),
            ..ReportItem::default()
        });
    }

    /// The comp of a sequence; it is made when its turn comes.
    fn comp_of(&mut self, i: usize, camera: Option<usize>) -> PrimPath {
        if let Some(p) = self.of_sequence.get(&(i, camera)) {
            return p.clone();
        }
        let name = self.comps.free(&self.t.sequences[i].name);
        let p = self.comps.path(&name);
        self.of_sequence.insert((i, camera), p.clone());
        self.wanted.push((i, camera));
        p
    }

    fn folder(&mut self, bins: &[String]) -> Option<PrimPath> {
        let (name, above) = bins.split_last()?;
        if let Some(p) = self.of_bins.get(bins) {
            return Some(p.clone());
        }
        let parent = self.folder(above);
        let free = self.folders.free(name);
        let mut t = prim(&free, PrimType::FOLDER);
        set(&mut t, "name", Value::String(name.clone()));
        if let Some(parent) = parent {
            set(&mut t, "ae:parentFolder", Value::PrimRef(parent));
        }
        self.folders.trees.push(t);
        let p = self.folders.path(&free);
        self.of_bins.insert(bins.to_vec(), p.clone());
        Some(p)
    }

    fn sequence(&mut self, i: usize, camera: Option<usize>) {
        let t = self.t;
        let s = &t.sequences[i];
        let comp = self.of_sequence[&(i, camera)].clone();
        let mut name = s.name.clone();
        if let Some(c) = camera {
            name = format!("{name} {}", c + 1);
        }
        let mut tree = self.comp(comp.name(), &name, s);
        if let Some(folder) = self.folder(&s.bins) {
            set(&mut tree, "folder", Value::PrimRef(folder));
        }
        for n in &s.notes {
            self.note(comp.as_str(), n.what.clone(), n.detail);
        }
        let mut scene = Scene {
            sequence: s,
            comp: comp.clone(),
            frame: s.frame_rate.frame_duration(),
            names: HashMap::new(),
            placed: Vec::new(),
            mattes: Vec::new(),
        };
        let mut layers = Vec::new();
        for (index, track) in s.video.iter().enumerate().rev() {
            // A multi-camera source: only the camera that is looked through.
            if camera.is_none_or(|c| c == index) {
                self.pictures(&mut scene, index, track, &mut layers);
            }
        }
        self.track_mattes(&scene, &mut layers);
        if self.audio {
            for track in &s.audio {
                self.sounds(&mut scene, track, &mut layers);
            }
        }
        if s.multicam && camera.is_none() && s.video.len() > 1 {
            self.note(
                comp.as_str(),
                s.name.clone(),
                "a multi-camera source: all its cameras are there, one above the other",
            );
        }
        let markers = s.markers.iter().enumerate();
        let markers: Vec<_> = markers.map(|(i, m)| marker(i, m, m.time)).collect();
        if !markers.is_empty() {
            tree.children.push(container("markers", markers));
        }
        let blended = |c: &Clip| c.frame_blending != FrameBlending::Off;
        if s.video.iter().any(|t| t.clips.iter().any(blended)) {
            set(&mut tree, "frame_blending", Value::Bool(true));
        }
        tree.children.push(container("layers", layers));
        self.comp_trees.push(tree);
    }

    fn comp(&self, prim_name: &str, name: &str, s: &Sequence) -> PrimTree {
        let mut t = prim(prim_name, PrimType::COMP);
        set(&mut t, "name", Value::String(name.to_owned()));
        set(&mut t, "width", Value::Int(i64::from(s.size.0)));
        set(&mut t, "height", Value::Int(i64::from(s.size.1)));
        set(&mut t, "pixel_aspect", Value::Float(s.pixel_aspect));
        set(&mut t, "frame_rate", Value::FrameRate(s.frame_rate));
        let long = s.duration().max(s.frame_rate.frame_duration());
        set(&mut t, "duration", Value::Time(long));
        if s.start_timecode != Time::ZERO {
            let start = Value::Time(s.start_timecode);
            set(&mut t, "display_start_time", start);
        }
        let from = s.mark_in.filter(|t| *t > Time::ZERO && *t < long);
        let to = s.mark_out.filter(|t| *t < long);
        if from.is_some() || to.is_some() {
            let from = from.unwrap_or(Time::ZERO);
            set(&mut t, "work_area_start", Value::Time(from));
            let area = to.unwrap_or(long) - from;
            if area > Time::ZERO {
                set(&mut t, "work_area_duration", Value::Time(area));
            }
        }
        t
    }

    /// Where the clips of `track` are with their transitions, what to do at
    /// those, and the marks of the ones BAE does not have (clip, transition).
    fn arrange(&mut self, scene: &Scene<'t>, track: &Track) -> (Vec<Shown>, Vec<Fade>, Marks) {
        let clips = &track.clips;
        let mut shown: Vec<Shown> = clips
            .iter()
            .map(|c| Shown {
                from: c.start,
                to: c.end,
                ..Shown::default()
            })
            .collect();
        let mut dips = Vec::new();
        let mut marks = Marks::new();
        // (Premiere writes some a hundred-millionth of a second behind the frame.)
        let on_frame = |at: Time| {
            let frame = scene.sequence.frame_rate.snap(at);
            let near = (frame - at).0.abs() < 100;
            if near { frame } else { at }
        };
        for t in &track.transitions {
            let t = &Transition {
                start: on_frame(t.start),
                end: on_frame(t.end),
                ..t.clone()
            };
            // (A file may not say which sides it has.)
            let sides = t.outgoing || t.incoming;
            let within = |at: Time| at >= t.start && at <= t.end;
            let out = clips
                .iter()
                .rposition(|c| within(c.end) && c.start < t.start)
                .filter(|_| t.outgoing || !sides);
            let next = clips
                .iter()
                .position(|c| within(c.start) && c.end > t.end)
                .filter(|_| t.incoming || !sides);
            let fade = Fade {
                from: t.start,
                to: t.end,
                kind: t.kind,
                ease: t.ease,
            };
            match t.kind {
                TransitionKind::Other => {
                    let on = next.or(out);
                    if let Some(i) = on {
                        marks.push((i, t.start, t.end, t.name.clone()));
                    }
                    let at = scene.comp.as_str();
                    self.note(at, t.name.clone(), NO_TRANSITION);
                    continue;
                }
                TransitionKind::DipToBlack | TransitionKind::DipToWhite => {
                    let middle = scene
                        .sequence
                        .frame_rate
                        .snap(Time((t.start + t.end).0 / 2));
                    if let (Some(a), Some(b)) = (out, next) {
                        shown[a].to = middle;
                        shown[b].from = middle;
                    }
                    let mut dip = fade;
                    if out.is_none() {
                        dip.from = t.start - (t.end - t.start);
                    } else if next.is_none() {
                        dip.to = t.end + (t.end - t.start);
                    }
                    dips.push(dip);
                    continue;
                }
                TransitionKind::OtherDissolve => {
                    let at = scene.comp.as_str();
                    self.note(at, t.name.clone(), "shown as a cross dissolve");
                }
                _ => {}
            }
            if let Some(a) = out {
                shown[a].to = t.end;
                shown[a].fade_out = Some(fade);
            }
            if let Some(b) = next {
                shown[b].from = t.start;
                shown[b].fade_in = Some(fade);
                shown[b].after = out;
            }
        }
        (shown, dips, marks)
    }

    /// Track Matte Key: the layer on the other track cuts this one out, and is
    /// not seen itself.
    fn track_mattes(&mut self, scene: &Scene<'t>, layers: &mut [PrimTree]) {
        for m in &scene.mattes {
            let meets = scene
                .placed
                .iter()
                .filter(|(track, from, to, _)| *track == m.track && *from < m.to && m.from < *to);
            let on: Vec<&String> = meets.map(|(.., name)| name).collect();
            let at = format!("{}/layers/{}", scene.comp, m.layer);
            let [matte] = on[..] else {
                self.note(&at, "Track Matte Key".into(), MATTES);
                continue;
            };
            for l in layers.iter_mut() {
                if l.name == *matte {
                    set(l, "enabled", Value::Bool(false));
                } else if l.name == m.layer {
                    set(l, "track_matte", token(m.token));
                    let matte = path(&format!("{}/layers/{matte}", scene.comp));
                    set(l, "track_matte_layer", Value::PrimRef(matte));
                }
            }
        }
    }

    fn pictures(
        &mut self,
        scene: &mut Scene<'t>,
        number: usize,
        track: &'t Track,
        out: &mut Vec<PrimTree>,
    ) {
        let (mut shown, dips, marks) = self.arrange(scene, track);
        for n in &track.notes {
            self.note(scene.comp.as_str(), n.what.clone(), n.detail);
        }
        for dip in dips.iter().rev() {
            out.push(self.dip(scene, dip, track.enabled));
        }
        // Clips that dissolve into each other, one after the other.
        let mut last = track.clips.len();
        while last > 0 {
            let mut first = last - 1;
            while let Some(before) = shown[first].after.filter(|b| *b < first) {
                first = before;
            }
            let chain = first..last;
            last = first;
            let pairs = chain.clone().skip(1);
            let plain = pairs.clone().all(|b| {
                let (a, b) = (&track.clips[b - 1], &track.clips[b]);
                self.covers(scene.sequence, b, a)
            });
            if chain.len() == 1 || plain {
                // The one that comes covers the one that goes.
                for i in chain.clone() {
                    if i + 1 < chain.end {
                        shown[i].fade_out = None;
                    }
                }
                for i in chain.rev() {
                    let at = &shown[i];
                    let of = marks.iter().filter(|m| m.0 == i);
                    let layer = self.picture(scene, track, &track.clips[i], at, of);
                    if let Some(l) = &layer {
                        let place = (number, at.from, at.to, l.name.clone());
                        scene.placed.push(place);
                    }
                    out.extend(layer);
                }
                continue;
            }
            // Else what is transparent in either would show the other: in a
            // comp of their own the two pictures add up to a whole one.
            let name = track.clips[chain.start].name.clone();
            let free = self.comps.free(&name);
            let comp = self.comps.path(&free);
            let mut inner = Scene {
                sequence: scene.sequence,
                comp: comp.clone(),
                frame: scene.frame,
                names: HashMap::new(),
                placed: Vec::new(),
                mattes: Vec::new(),
            };
            let mut layers = Vec::new();
            for i in chain.clone().rev() {
                let of = marks.iter().filter(|m| m.0 == i);
                let clip = &track.clips[i];
                let layer = self.picture(&mut inner, track, clip, &shown[i], of);
                let Some(mut layer) = layer else { continue };
                if shown[i].after.is_some() {
                    set(&mut layer, "blend_mode", token("alpha_add"));
                }
                layers.push(layer);
            }
            for m in &inner.mattes {
                let at = format!("{comp}/layers/{}", m.layer);
                self.note(&at, "Track Matte Key".into(), MATTES);
            }
            let mut tree = self.comp(&free, &name, scene.sequence);
            tree.children.push(container("layers", layers));
            self.comp_trees.push(tree);
            let (from, to) = (shown[chain.start].from, shown[chain.end - 1].to);
            let mut layer = self.layer(scene, &name, "pre_comp", (Time::ZERO, 100.0), (from, to));
            set(&mut layer, "source", Value::PrimRef(comp));
            set(&mut layer, "enabled", Value::Bool(track.enabled));
            let mode = track.clips[chain.start].blend_mode;
            if !mode.is_empty() {
                set(&mut layer, "blend_mode", token(mode));
            }
            center(&mut layer, scene.sequence.size, scene.sequence.size);
            out.push(layer);
        }
    }

    /// A dip to a color: a solid above the clips that comes and goes.
    fn dip(&mut self, scene: &mut Scene<'t>, dip: &Fade, enabled: bool) -> PrimTree {
        let white = dip.kind == TransitionKind::DipToWhite;
        let name = if white {
            "Dip to White"
        } else {
            "Dip to Black"
        };
        let rgb = [f64::from(u8::from(white)); 3];
        let source = self.solid(name, rgb, scene.sequence.size);
        let long = scene.sequence.duration();
        let place = (dip.from.max(Time::ZERO), dip.to.min(long));
        let mut layer = self.layer(scene, name, "solid", (Time::ZERO, 100.0), place);
        set(&mut layer, "source", Value::PrimRef(source));
        set(&mut layer, "enabled", Value::Bool(enabled));
        center(&mut layer, scene.sequence.size, scene.sequence.size);
        let middle = scene
            .sequence
            .frame_rate
            .snap(Time((dip.from + dip.to).0 / 2));
        let keys = [(dip.from, 0.0), (middle, 100.0), (dip.to, 0.0)];
        let keys = keys.map(|(t, v)| Key::linear(t, edit::Value::Number(v)));
        let opacity = Param {
            value: None,
            keys: keys.into(),
        };
        put(&mut layer, OPACITY, attr(&opacity, |t| t, float));
        layer
    }

    /// Whether `top` hides `below` when it is whole: it is not transparent
    /// anywhere `below` is seen.
    fn covers(&self, s: &Sequence, top: &Clip, below: &Clip) -> bool {
        let whole =
            |c: &Clip| c.opacity.is_default() && c.blend_mode.is_empty() && c.masks.is_empty();
        let kind = |c: &Clip| {
            c.source
                .and_then(|i| self.t.sources.get(i))
                .map(|s| &s.kind)
        };
        // Adjustment layers work on what is below them, which is not in a
        // comp of their own.
        if kind(top) == Some(&SourceKind::Adjustment)
            || kind(below) == Some(&SourceKind::Adjustment)
        {
            return true;
        }
        if !whole(top) || !self.is_opaque(top, 0) {
            return false;
        }
        let size = |c: &Clip| c.source.and_then(|i| self.t.sources.get(i)?.size);
        let same_place = top.motion == below.motion
            && top.scale_to_frame == below.scale_to_frame
            && size(top) == size(below);
        same_place || self.fills(s, top)
    }

    fn is_opaque(&self, clip: &Clip, depth: usize) -> bool {
        let Some(source) = clip.source.and_then(|i| self.t.sources.get(i)) else {
            return false;
        };
        match &source.kind {
            SourceKind::Color(_) => true,
            SourceKind::Sequence(i) if depth < 8 => {
                let Some(s) = self.t.sequences.get(*i) else {
                    return false;
                };
                // Its bottom track is full all the time.
                let Some(track) = s.video.first().filter(|t| t.enabled) else {
                    return false;
                };
                let mut at = Time::ZERO;
                track.clips.iter().all(|c| {
                    let follows = c.start <= at;
                    at = c.end;
                    let plain = c.opacity.is_default() && c.masks.is_empty() && c.enabled;
                    follows && plain && self.is_opaque(c, depth + 1) && self.fills(s, c)
                }) && at >= s.duration()
            }
            SourceKind::Media | SourceKind::Still => source.alpha.map_or_else(
                || {
                    let ext = source.path.as_deref().unwrap_or_default();
                    let ext = ext.rsplit('.').next().unwrap_or_default().to_lowercase();
                    let clear = [
                        "png", "psd", "psb", "tif", "tiff", "tga", "gif", "ai", "exr",
                    ];
                    source.path.is_some() && !clear.contains(&ext.as_str())
                },
                |a| !a,
            ),
            _ => false,
        }
    }

    /// Whether a clip fills the frame and does not move.
    fn fills(&self, s: &Sequence, clip: &Clip) -> bool {
        let Some(source) = clip.source.and_then(|i| self.t.sources.get(i)) else {
            return false;
        };
        let size = source.size.unwrap_or(s.size);
        let m = &clip.motion;
        if !(m.position.is_default() && m.anchor.is_default() && m.rotation.is_default())
            || m.crop.iter().any(|c| !c.is_default())
            || !clip.effects.is_empty()
        {
            return false;
        }
        // The smallest it gets.
        let part = |p: &Param| {
            let keys = p.keys.iter().filter_map(|k| k.value.number());
            let least = keys.fold(f64::MAX, f64::min);
            let still = || sample(p, Time::ZERO, 100.0);
            (if p.keys.is_empty() { still() } else { least }) / 100.0
        };
        let fit = fit(clip, source, s);
        let high = part(&m.scale) * fit;
        let wide = m.scale_width.as_ref().map_or(high, |w| part(w) * fit);
        let aspect = source.pixel_aspect.unwrap_or(1.0) / s.pixel_aspect;
        f64::from(size.0) * wide * aspect >= f64::from(s.size.0) - 1.0
            && f64::from(size.1) * high >= f64::from(s.size.1) - 1.0
    }

    fn layer(
        &self,
        scene: &mut Scene<'_>,
        name: &str,
        kind: &str,
        (start, stretch): (Time, f64),
        (from, to): (Time, Time),
    ) -> PrimTree {
        let mut t = prim(&free_name(&mut scene.names, name), PrimType::LAYER);
        set(&mut t, "name", Value::String(name.to_owned()));
        set(&mut t, "kind", token(kind));
        set(&mut t, "start_time", Value::Time(start));
        set(&mut t, "in_point", Value::Time(from));
        set(&mut t, "out_point", Value::Time(to));
        set(&mut t, "stretch", Value::Float(stretch));
        t
    }

    fn picture<'m>(
        &mut self,
        scene: &mut Scene<'t>,
        track: &Track,
        clip: &'t Clip,
        shown: &Shown,
        marks: impl Iterator<Item = &'m Mark>,
    ) -> Option<PrimTree> {
        let t = self.t;
        let s = scene.sequence;
        let source = clip.source.and_then(|i| t.sources.get(i));
        let kind = match source.map(|s| &s.kind) {
            Some(SourceKind::Sequence(_) | SourceKind::AeComp { .. }) => "pre_comp",
            Some(SourceKind::Color(_) | SourceKind::Transparent) => "solid",
            Some(SourceKind::Adjustment) => "adjustment",
            _ => "footage",
        };
        let clock = Clock::of(clip, source, scene.frame);
        let timing = (clock.start, clock.stretch);
        let mut layer = self.layer(scene, &clip.name, kind, timing, (shown.from, shown.to));
        let at = format!("{}/layers/{}", scene.comp, layer.name);
        for n in &clip.notes {
            self.note(&at, n.what.clone(), n.detail);
        }
        let Some(shows) = clip.source.and_then(|i| self.shown(i, clip, s, &at)) else {
            let what = source.map_or_else(|| clip.name.clone(), |s| s.name.clone());
            self.note(&at, what, "made in Premiere itself: not brought over");
            return None;
        };
        set(&mut layer, "source", Value::PrimRef(shows));
        set(
            &mut layer,
            "enabled",
            Value::Bool(clip.enabled && track.enabled),
        );
        // Its sound is a layer of its own.
        set(&mut layer, "audio_enabled", Value::Bool(false));
        if track.locked {
            set(&mut layer, "locked", Value::Bool(true));
        }
        if kind == "adjustment" {
            set(&mut layer, "adjustment_layer", Value::Bool(true));
        }
        if !clip.blend_mode.is_empty() {
            set(&mut layer, "blend_mode", token(clip.blend_mode));
        }
        let blending = match clip.frame_blending {
            FrameBlending::Off => None,
            FrameBlending::Blend => Some("frame_mix"),
            FrameBlending::OpticalFlow => Some("pixel_motion"),
        };
        if let Some(b) = blending {
            set(&mut layer, "ae:frameBlendingType", token(b));
        }
        self.remap(&mut layer, clip, source, &clock, shown);
        self.transform(scene, &mut layer, clip, source, &clock, shown, &at);
        let size = source.and_then(|s| s.size).unwrap_or(s.size);
        self.masks(&mut layer, clip, size, &clock);
        self.effects(&mut layer, clip, size, &clock, &at);
        let on = clip.effects.iter().filter(|e| e.enabled);
        for e in on.clone().filter(|e| is_matte_key(e)) {
            // Premiere cuts out first, wherever the effect is among the
            // others: Transform moves the matte along.
            if on.clone().count() > 1 {
                self.note(&at, e.name.clone(), "cut out after its other effects here");
            }
            let value = |id: u32| {
                let p = e.params.iter().find(|p| p.id == Some(id));
                p.and_then(|p| p.param.value.as_ref()?.number())
                    .unwrap_or(0.0)
            };
            let token = match (value(2) >= 1.0, value(3) >= 1.0) {
                (false, false) => "alpha",
                (false, true) => "alpha_inverted",
                (true, false) => "luma",
                (true, true) => "luma_inverted",
            };
            // (0 is no track.)
            let track = (value(1) as usize).checked_sub(1);
            scene.mattes.extend(track.map(|track| Matte {
                layer: layer.name.clone(),
                from: shown.from,
                to: shown.to,
                track,
                token,
            }));
        }
        let own = clip.markers.iter().filter_map(|m| {
            let at = clock.comp(clock.layer(m.time));
            (at >= shown.from && at < shown.to && clip.remap.is_empty()).then_some((m, at))
        });
        let mut markers: Vec<_> = own
            .enumerate()
            .map(|(i, (m, at))| marker(i, m, at))
            .collect();
        for (_, from, to, name) in marks {
            let m = edit::Marker {
                duration: *to - *from,
                comment: name.clone(),
                ..edit::Marker::default()
            };
            markers.push(marker(markers.len(), &m, *from));
        }
        if !markers.is_empty() {
            layer.children.push(container("markers", markers));
        }
        Some(layer)
    }

    /// What a clip shows, as an item of the project.
    fn shown(&mut self, i: usize, clip: &Clip, s: &Sequence, at: &str) -> Option<PrimPath> {
        let t = self.t;
        let source = &t.sources[i];
        let size = source.size.unwrap_or(s.size);
        match &source.kind {
            SourceKind::Sequence(of) => {
                let multicam = t.sequences.get(*of).is_some_and(|s| s.multicam);
                Some(self.comp_of(*of, clip.camera.filter(|_| multicam)))
            }
            SourceKind::Color(rgb) => Some(self.solid(&source.name, *rgb, size)),
            SourceKind::Adjustment | SourceKind::Transparent => {
                let shown = self.solid(&source.name, [1.0; 3], size);
                if source.kind == SourceKind::Transparent {
                    let what = source.name.clone();
                    self.note(at, what, "a transparent picture: a white solid here");
                }
                Some(shown)
            }
            SourceKind::Generated(_) => None,
            SourceKind::AeComp { comp, id } => {
                let found = self.linked.comp(source, comp, *id);
                Some(found.unwrap_or_else(|| {
                    let what = source.path.clone().unwrap_or_else(|| comp.clone());
                    self.note(at, what, NO_LINKED);
                    self.asset(i, "placeholder", size)
                }))
            }
            SourceKind::Media | SourceKind::Still => {
                if source.path.is_none() {
                    let what = source.name.clone();
                    self.note(at, what, "offline in the project: a placeholder here");
                    return Some(self.asset(i, "placeholder", size));
                }
                Some(self.asset(i, "footage", size))
            }
        }
    }

    fn solid(&mut self, name: &str, [r, g, b]: [f64; 3], size: (u32, u32)) -> PrimPath {
        // (Keyed by what it looks like, among the sources past the last.)
        let word = [r, g, b].map(|c| (c * 255.0).round() as usize);
        let key = usize::MAX - (word[0] << 16 | word[1] << 8 | word[2]);
        if let Some(p) = self.of_source.get(&(key, size))
            && self.assets.trees.iter().any(|t| {
                t.name == p.name()
                    && t.spec.attrs.get("name").and_then(|a| a.value.as_ref())
                        == Some(&Value::String(name.to_owned()))
            })
        {
            return p.clone();
        }
        let free = self.assets.free(name);
        let mut t = prim(&free, PrimType::ASSET);
        set(&mut t, "name", Value::String(name.to_owned()));
        set(&mut t, "kind", token("solid"));
        set(&mut t, "solid_color", Value::Color([r, g, b, 1.0]));
        set(&mut t, "width", Value::Int(i64::from(size.0)));
        set(&mut t, "height", Value::Int(i64::from(size.1)));
        let p = self.assets.path(&free);
        self.assets.trees.push(t);
        self.of_source.insert((key, size), p.clone());
        p
    }

    fn asset(&mut self, i: usize, kind: &str, size: (u32, u32)) -> PrimPath {
        if let Some(p) = self.of_source.get(&(i, (0, 0))) {
            return p.clone();
        }
        let source = &self.t.sources[i];
        let free = self.assets.free(&source.name);
        let p = self.assets.path(&free);
        let mut t = prim(&free, PrimType::ASSET);
        set(&mut t, "name", Value::String(source.name.clone()));
        let mut kind = kind;
        if source.has_video {
            set(&mut t, "width", Value::Int(i64::from(size.0)));
            set(&mut t, "height", Value::Int(i64::from(size.1)));
            let aspect = source.pixel_aspect.unwrap_or(1.0);
            set(&mut t, "pixel_aspect", Value::Float(aspect));
            if let Some(rate) = source.frame_rate.filter(|_| source.duration.is_some()) {
                set(&mut t, "frame_rate", Value::FrameRate(rate));
            }
        }
        if let Some(d) = source.duration {
            set(&mut t, "duration", Value::Time(d));
        }
        if let Some(file) = &source.path {
            if source.kind == SourceKind::Media
                && let Some((pattern, first)) = numbered(file)
            {
                kind = "sequence";
                set(&mut t, "sequence:pattern", Value::String(pattern));
                set(&mut t, "sequence:first_frame", Value::Int(first));
            }
            set(&mut t, "file:original", Value::String(file.clone()));
            self.entries.push(AssetEntry {
                prim: p.to_string(),
                path_absolute: Some(file.clone()),
                path_relative: source.relative.as_ref().map(|r| r.replace('\\', "/")),
                ..AssetEntry::default()
            });
        }
        if kind != "placeholder" {
            set(&mut t, "has_video", Value::Bool(source.has_video));
            set(&mut t, "has_audio", Value::Bool(source.has_audio));
        }
        set(&mut t, "kind", token(kind));
        let bins = source.bins.clone();
        if let Some(folder) = self.folder(&bins) {
            set(&mut t, "folder", Value::PrimRef(folder));
        }
        self.assets.trees.push(t);
        self.of_source.insert((i, (0, 0)), p.clone());
        p
    }

    /// Time Remapping; or a held frame where a transition needs more of the
    /// media than there is (Premiere repeats the last one).
    fn remap(
        &self,
        layer: &mut PrimTree,
        clip: &Clip,
        source: Option<&Source>,
        clock: &Clock,
        shown: &Shown,
    ) {
        let mut keys: Vec<(Time, Keyframe)> = Vec::new();
        let key = |v: Time| Keyframe {
            interp_in: Interpolation::Linear,
            interp_out: Interpolation::Linear,
            ..Keyframe::linear(Value::Float(v.as_seconds()))
        };
        if !clip.remap.is_empty() {
            let at: Vec<(Time, Time, bool)> = clip
                .remap
                .iter()
                .map(|k| (clock.comp(clock.layer(k.time)), k.source, k.ramp))
                .collect();
            // Source seconds a second between two keys.
            let speed = |i: usize| {
                let (a, b) = (at.get(i)?, at.get(i + 1)?);
                let long = (b.0 - a.0).as_seconds();
                (long > 0.0).then(|| (b.1 - a.1).as_seconds() / long)
            };
            let ease = |speed: f64| {
                vec![Ease {
                    speed,
                    influence: 100.0 / 3.0,
                }]
            };
            for (i, (t, v, ramp)) in at.iter().enumerate() {
                let mut k = key(*v);
                let before = i.checked_sub(1).filter(|b| !at[*b].2).and_then(speed);
                if *ramp && let Some(s) = before.or_else(|| speed(i)) {
                    k.interp_out = Interpolation::Bezier;
                    k.ease_out = ease(s);
                }
                let ramped = i.checked_sub(1).is_some_and(|b| at[b].2);
                if ramped && let Some(s) = speed(i).filter(|_| !*ramp).or_else(|| speed(i - 1)) {
                    k.interp_in = Interpolation::Bezier;
                    k.ease_in = ease(s);
                }
                keys.push((*t, k));
            }
        } else if let Some(s) = source
            && let Some(long) = s.duration
            && s.kind == SourceKind::Media
            && !clip.reverse
        {
            let frame = s.frame_rate.map_or(Time(1), |r| r.frame_duration());
            let last = long - frame;
            let (from, to) = (clock.at(shown.from), clock.at(shown.to));
            // (Up to a frame past the end is how rates round.)
            if from >= -frame && to <= long + frame || last <= Time::ZERO {
                return;
            }
            let ends = [from.max(Time::ZERO), to.min(last)];
            for t in ends {
                keys.push((clock.comp(t), key(t)));
            }
        } else {
            return;
        }
        if clip.remap.is_empty() {
            // Its keys are the layer's own time.
            set(layer, "stretch", Value::Float(100.0));
            let start = clock.comp(Time::ZERO);
            set(layer, "start_time", Value::Time(start));
        }
        set(layer, "time_remap_enabled", Value::Bool(true));
        let keyframes = keys.into_iter().collect();
        let keyed = AttrSpec {
            keyframes,
            ..AttrSpec::default()
        };
        put(layer, REMAP, keyed);
    }

    #[allow(clippy::too_many_arguments)]
    fn transform(
        &mut self,
        scene: &Scene<'_>,
        layer: &mut PrimTree,
        clip: &Clip,
        source: Option<&Source>,
        clock: &Clock,
        shown: &Shown,
        at: &str,
    ) {
        let s = scene.sequence;
        let size = source.and_then(|s| s.size).unwrap_or(s.size);
        let comp = |t: Time| clock.comp(t);
        let points = |p: &Param, size: (u32, u32)| {
            let p = clock.param(p);
            let p = if p.is_default() {
                Param::of(edit::Value::Point([0.5; 2]))
            } else {
                p
            };
            attr(&p, comp, place(size))
        };
        put(layer, POSITION, points(&clip.motion.position, s.size));
        put(layer, ANCHOR, points(&clip.motion.anchor, size));
        let m = &clip.motion;
        let fit = source.map_or(1.0, |source| fit(clip, source, s));
        if !m.scale.is_default() || m.scale_width.is_some() || (fit - 1.0).abs() > 1e-9 {
            let high = clock.param(&m.scale);
            let wide = m.scale_width.as_ref().map(|w| clock.param(w));
            let frame = clock.layer(scene.frame) - clock.layer(Time::ZERO);
            put(layer, SCALE, scale(&high, wide.as_ref(), fit, frame, comp));
        }
        if !m.rotation.is_default() {
            let rotation = clock.param(&m.rotation);
            put(layer, ROTATION, attr(&rotation, comp, float));
        }
        if !m.anti_flicker.is_default() {
            self.note(at, "Anti-flicker Filter".into(), NOT_HERE);
        }
        let fades = [shown.fade_in, shown.fade_out].map(|f| fade(f, clock));
        let [fade_in, fade_out] = [
            fades[0].clone().unwrap_or_default(),
            fades[1].as_ref().map_or_else(Param::default, |f| {
                f.clone().map(-1.0, |v| {
                    edit::Value::Number(100.0 - v.number().unwrap_or(0.0))
                })
            }),
        ];
        let opacity = clock.param(&clip.opacity);
        if !(opacity.is_default() && fade_in.is_default() && fade_out.is_default()) {
            let frame = Time((scene.frame.0 as f64 * 100.0 / clock.stretch.abs()) as i64);
            let parts = [&opacity, &fade_in, &fade_out];
            let product = |[a, b, c]: [f64; 3]| a * b * c / 10_000.0;
            let p = joined(parts, [100.0; 3], frame, product);
            put(layer, OPACITY, attr(&p, comp, float));
        }
    }

    fn masks(&self, layer: &mut PrimTree, clip: &Clip, size: (u32, u32), clock: &Clock) {
        let mut out = Vec::new();
        let comp = |t: Time| clock.comp(t);
        for m in &clip.masks {
            out.extend(mask(out.len(), m, size, clock));
        }
        let cropped = clip.motion.crop.iter().any(|c| !c.is_default());
        let effect = clip.effects.iter().find(|e| is_crop(e));
        let crops = cropped.then_some(&clip.motion.crop).cloned();
        for sides in crops.into_iter().chain(effect.map(crop_of)) {
            let sides = sides.map(|p| clock.param(&p));
            let mut times: Vec<Time> = sides
                .iter()
                .flat_map(|p| p.keys.iter().map(|k| k.time))
                .collect();
            times.sort();
            times.dedup();
            let rect = |t: Time| {
                let [l, u, r, d] = [0, 1, 2, 3].map(|i| sample(&sides[i], t, 0.0) / 100.0);
                let (w, h) = (f64::from(size.0), f64::from(size.1));
                let (x1, x2) = (l * w, ((1.0 - r) * w).max(l * w));
                let (y1, y2) = (u * h, ((1.0 - d) * h).max(u * h));
                Value::Bezier(Arc::new(BezierPath {
                    vertices: vec![[x1, y1], [x2, y1], [x2, y2], [x1, y2]],
                    in_tangents: vec![[0.0; 2]; 4],
                    out_tangents: vec![[0.0; 2]; 4],
                    closed: true,
                    feather: Vec::new(),
                }))
            };
            let shape = match times.len() {
                0 | 1 => AttrSpec::with_value(rect(times.first().copied().unwrap_or_default())),
                _ => AttrSpec {
                    keyframes: times
                        .iter()
                        .map(|t| (comp(*t), Keyframe::linear(rect(*t))))
                        .collect(),
                    ..AttrSpec::default()
                },
            };
            let mut t = prim(&format!("mask_{}", out.len() + 1), PrimType::MASK);
            set(&mut t, "name", Value::String("Crop".into()));
            let mode = if out.is_empty() { "add" } else { "intersect" };
            set(&mut t, "mode", token(mode));
            put(&mut t, "path", shape);
            out.push(t);
        }
        if !out.is_empty() {
            layer.children.push(container("masks", out));
        }
    }

    fn effects(
        &mut self,
        layer: &mut PrimTree,
        clip: &Clip,
        size: (u32, u32),
        clock: &Clock,
        at: &str,
    ) {
        let mut out = Vec::new();
        let mut names = HashMap::new();
        for e in &clip.effects {
            if is_crop(e) {
                for p in e.params.iter().filter(|p| p.id.is_some_and(|i| i > 4)) {
                    if p.param.value.as_ref().and_then(edit::Value::number) > Some(0.0) {
                        self.note(at, format!("{} ▸ {}", e.name, p.name), NOT_HERE);
                    }
                }
                if !e.enabled {
                    self.note(at, e.name.clone(), "turned off: its mask is on here");
                }
                continue;
            }
            if is_matte_key(e) {
                continue;
            }
            // After Effects' own have its name after `AE.`.
            let name = e.match_name.strip_prefix("AE.").unwrap_or(&e.match_name);
            if !e.masks.is_empty() {
                self.note(
                    at,
                    e.name.clone(),
                    "its masks: the effect is everywhere here",
                );
            }
            let def = (self.effects)(name);
            let shown = match &def {
                // (After Effects writes no names.)
                Some(d) if e.name == e.match_name => &d.name,
                _ => &e.name,
            };
            let mut t = prim(&free_name(&mut names, shown), PrimType::EFFECT);
            set(&mut t, "match_name", Value::String(name.to_owned()));
            set(&mut t, "name", Value::String(shown.clone()));
            set(&mut t, "enabled", Value::Bool(e.enabled));
            for p in &e.params {
                if p.param.is_default() {
                    continue;
                }
                let id = p.id.unwrap_or_else(|| number_of(name, p.index));
                // Buttons and the titles of groups are in the list too.
                let holds = |k: &ParamKind| {
                    use ParamKind::{Button, GroupEnd, GroupStart};
                    !matches!(k, Button | GroupStart | GroupEnd)
                };
                if let Some(d) = &def
                    && !d.param(id).is_some_and(|p| holds(&p.kind))
                {
                    continue;
                }
                let value = |v: &edit::Value| match v {
                    // Menus start at 1 in After Effects.
                    edit::Value::Choice(n) => Some(Value::Float((*n + 1) as f64)),
                    edit::Value::Bool(b) => Some(Value::Bool(*b)),
                    edit::Value::Number(n) => Some(Value::Float(*n)),
                    edit::Value::Color(c) => Some(Value::Color([c[0], c[1], c[2], 1.0])),
                    edit::Value::Point(_) => point(size)(v),
                    edit::Value::Path(_) | edit::Value::Text(_) => None,
                };
                let own = clock.param(&p.param);
                let a = attr(&own, |t| clock.comp(t), value);
                if a.value.is_some() || !a.keyframes.is_empty() {
                    put(&mut t, format!("param:{id:04}"), a);
                }
            }
            out.push(t);
        }
        if !out.is_empty() {
            layer.children.push(container("effects", out));
        }
    }

    fn sounds(&mut self, scene: &mut Scene<'t>, track: &'t Track, out: &mut Vec<PrimTree>) {
        let (shown, _, _) = self.arrange(scene, track);
        for n in &track.notes {
            self.note(scene.comp.as_str(), n.what.clone(), n.detail);
        }
        for (clip, shown) in track.clips.iter().zip(&shown) {
            let source = clip.source.and_then(|i| self.t.sources.get(i));
            let nested = matches!(
                source.map(|s| &s.kind),
                Some(SourceKind::Sequence(_) | SourceKind::AeComp { .. })
            );
            let kind = if nested { "pre_comp" } else { "footage" };
            let clock = Clock::of(clip, source, scene.frame);
            let timing = (clock.start, clock.stretch);
            let mut layer = self.layer(scene, &clip.name, kind, timing, (shown.from, shown.to));
            let at = format!("{}/layers/{}", scene.comp, layer.name);
            for n in &clip.notes {
                self.note(&at, n.what.clone(), n.detail);
            }
            let source = clip
                .source
                .and_then(|i| self.shown(i, clip, scene.sequence, &at));
            let Some(source) = source else {
                let what = clip.name.clone();
                self.note(&at, what, "made in Premiere itself: not brought over");
                continue;
            };
            set(&mut layer, "source", Value::PrimRef(source));
            set(&mut layer, "enabled", Value::Bool(false));
            let heard = clip.enabled && track.enabled;
            set(&mut layer, "audio_enabled", Value::Bool(heard));
            if track.locked {
                set(&mut layer, "locked", Value::Bool(true));
            }
            for e in &clip.effects {
                self.note(&at, e.name.clone(), "an effect on sound: not brought over");
            }
            self.levels(&mut layer, track, clip, shown, &clock, scene.frame, &at);
            out.push(layer);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn levels(
        &mut self,
        layer: &mut PrimTree,
        track: &Track,
        clip: &Clip,
        shown: &Shown,
        clock: &Clock,
        frame: Time,
        at: &str,
    ) {
        let mut fader = track.level.clone();
        if !fader.keys.is_empty() {
            self.note(
                at,
                "Volume".into(),
                "the track's volume moves: not brought over",
            );
            fader = Param::default();
        }
        let fades = [(shown.fade_in, false), (shown.fade_out, true)];
        let fades =
            fades.map(|(f, out)| f.map_or_else(Param::default, |f| sound_fade(&f, out, clock)));
        let own = clock.param(&clip.level);
        let sides = [0, 1].map(|i| {
            let side = clock.param(&clip.channel_levels[i]);
            let parts = [&own, &side, &fader, &fades[0], &fades[1]];
            joined(parts, [0.0; 5], frame, |p| {
                p.iter().sum::<f64>().clamp(-192.0, 24.0)
            })
        });
        let quiet = |p: &Param| p.number().is_some_and(|v| v.abs() < 1e-6);
        if sides.iter().all(quiet) {
            return;
        }
        let mut times: Vec<Time> = sides
            .iter()
            .flat_map(|p| p.keys.iter().map(|k| k.time))
            .collect();
        times.sort();
        times.dedup();
        let both = |t: Time| Value::Vec2([0, 1].map(|i| sample(&sides[i], t, 0.0)));
        let level = if times.is_empty() {
            AttrSpec::with_value(both(Time::ZERO))
        } else {
            let hold = |t: Time| {
                let on = |p: &Param| {
                    let k = p.keys.iter().find(|k| k.time == t);
                    k.is_some_and(|k| k.interp_out == Interp::Hold)
                };
                sides.iter().all(on)
            };
            let key = |t: &Time| {
                let mut k = Keyframe {
                    interp_in: Interpolation::Linear,
                    interp_out: Interpolation::Linear,
                    ..Keyframe::linear(both(*t))
                };
                if hold(*t) {
                    k.interp_out = Interpolation::Hold;
                }
                (clock.comp(*t), k)
            };
            AttrSpec {
                keyframes: times.iter().map(key).collect(),
                ..AttrSpec::default()
            }
        };
        put(layer, LEVELS, level);
    }
}

type Mark = (usize, Time, Time, String);
type Marks = Vec<Mark>;

const NO_TRANSITION: &str =
    "a transition BAE does not have: a cut, with a layer marker where it was";
const NO_LINKED: &str = "the linked After Effects comp was not found: a placeholder here";
const MATTES: &str = "needs one clip on the matte's track all along: not brought over";
const NOT_HERE: &str = "BAE has nothing for it: not brought over";

const POSITION: &str = "ae:ADBE_Transform_Group:ADBE_Position";
const ANCHOR: &str = "ae:ADBE_Transform_Group:ADBE_Anchor_Point";
const SCALE: &str = "ae:ADBE_Transform_Group:ADBE_Scale";
const ROTATION: &str = "ae:ADBE_Transform_Group:ADBE_Rotate_Z";
const OPACITY: &str = "ae:ADBE_Transform_Group:ADBE_Opacity";
const REMAP: &str = "ae:ADBE_Time_Remapping";
const LEVELS: &str = "ae:ADBE_Audio_Group:ADBE_Audio_Levels";

/// What *Scale to Frame Size* scales a clip by.
fn fit(clip: &Clip, source: &Source, s: &Sequence) -> f64 {
    let Some((w, h)) = source.size.filter(|_| clip.scale_to_frame) else {
        return 1.0;
    };
    let wide = f64::from(w) * source.pixel_aspect.unwrap_or(1.0);
    let frame = f64::from(s.size.0) * s.pixel_aspect;
    (frame / wide).min(f64::from(s.size.1) / f64::from(h))
}

/// The layer in the middle of its comp.
fn center(layer: &mut PrimTree, comp: (u32, u32), own: (u32, u32)) {
    for (attr, size) in [(POSITION, comp), (ANCHOR, own)] {
        let v = place(size)(&edit::Value::Point([0.5; 2]));
        put(layer, attr, AttrSpec::with_value(v.expect("a point")));
    }
}

fn float(v: &edit::Value) -> Option<Value> {
    Some(Value::Float(v.number()?))
}

/// Fractions of a frame in its pixels.
fn point(size: (u32, u32)) -> impl Fn(&edit::Value) -> Option<Value> {
    move |v| {
        let [x, y] = v.point()?;
        Some(Value::Vec2([x * f64::from(size.0), y * f64::from(size.1)]))
    }
}

/// The same of a layer's transform, which has a third dimension.
fn place(size: (u32, u32)) -> impl Fn(&edit::Value) -> Option<Value> {
    move |v| match point(size)(v)? {
        Value::Vec2([x, y]) => Some(Value::Vec3([x, y, 0.0])),
        _ => None,
    }
}

/// A parameter in the layer's time as an attribute, keyed in the comp's. A
/// point's tangents and speeds are fractions too, of what its value is
/// multiplied by.
fn attr(
    p: &Param,
    time: impl Fn(Time) -> Time,
    value: impl Fn(&edit::Value) -> Option<Value>,
) -> AttrSpec {
    let one = value(&edit::Value::Point([1.0; 2])).and_then(|v| match v {
        Value::Vec2([x, y]) | Value::Vec3([x, y, _]) => Some([x, y]),
        _ => None,
    });
    if p.keys.len() < 2 {
        let only = p.keys.first().map(|k| &k.value).or(p.value.as_ref());
        return AttrSpec {
            value: only.and_then(value),
            ..AttrSpec::default()
        };
    }
    let mut keyframes = std::collections::BTreeMap::new();
    for (i, k) in p.keys.iter().enumerate() {
        let Some(v) = value(&k.value) else { continue };
        let is_point = matches!(k.value, edit::Value::Point(_));
        let size = one.unwrap_or([1.0; 2]);
        let ease = |e: edit::Ease, out: bool| {
            let rate = if is_point {
                edit::stretch(&p.keys, i, out, size)
            } else {
                1.0
            };
            vec![Ease {
                speed: e.speed * rate,
                influence: (e.influence * 100.0).clamp(0.1, 100.0),
            }]
        };
        let interp = |i: Interp| match i {
            Interp::Linear => Interpolation::Linear,
            Interp::Bezier => Interpolation::Bezier,
            Interp::Hold => Interpolation::Hold,
        };
        let tangent = |t: [f64; 2]| is_point.then(|| [t[0] * size[0], t[1] * size[1], 0.0]);
        let key = Keyframe {
            interp_in: interp(k.interp_in),
            interp_out: interp(k.interp_out),
            ease_in: ease(k.ease_in, false),
            ease_out: ease(k.ease_out, true),
            spatial_in: tangent(k.spatial_in),
            spatial_out: tangent(k.spatial_out),
            ..Keyframe::linear(v)
        };
        keyframes.insert(time(k.time), key);
    }
    AttrSpec {
        keyframes,
        ..AttrSpec::default()
    }
}

/// Scale (and Scale Width) as one: with keys at different times of the two,
/// one a frame.
fn scale(
    high: &Param,
    wide: Option<&Param>,
    fit: f64,
    frame: Time,
    time: impl Fn(Time) -> Time,
) -> AttrSpec {
    let wide = wide.unwrap_or(high);
    let whole = |v: f64| v * fit;
    if high.keys.len() < 2 && wide.keys.len() < 2 {
        let [w, h] = [wide, high].map(|p| whole(sample(p, Time::ZERO, 100.0)));
        return AttrSpec::with_value(Value::Vec3([w, h, 100.0]));
    }
    let times = |p: &Param| p.keys.iter().map(|k| k.time).collect::<Vec<_>>();
    let mut own = times(if high.keys.len() < 2 { wide } else { high });
    let together = high.keys.len() < 2 || wide.keys.len() < 2 || times(high) == times(wide);
    if !together {
        own.extend(times(wide));
        let (first, last) = (own.iter().min().copied(), own.iter().max().copied());
        let (mut t, last) = (first.unwrap_or_default(), last.unwrap_or_default());
        while t < last && frame > Time::ZERO {
            own.push(t);
            t += frame;
        }
        own.sort();
        own.dedup();
    }
    let mut keyframes = std::collections::BTreeMap::new();
    for (i, t) in own.iter().enumerate() {
        let [w, h] = [wide, high].map(|p| whole(sample(p, *t, 100.0)));
        let mut key = Keyframe {
            interp_in: Interpolation::Linear,
            interp_out: Interpolation::Linear,
            ..Keyframe::linear(Value::Vec3([w, h, 100.0]))
        };
        if together {
            let sides = [wide, high].map(|p| p.keys.get(i));
            let of = |out: bool| {
                let side = |k: Option<&Key>| {
                    let k = k.filter(|k| {
                        out && k.interp_out == Interp::Bezier
                            || !out && k.interp_in == Interp::Bezier
                    })?;
                    Some(if out { k.ease_out } else { k.ease_in })
                };
                let bent = sides.map(side);
                let mut eases = Vec::new();
                for (e, p) in bent.iter().zip([wide, high]) {
                    // The one that has a straight line there.
                    let straight = || {
                        let other = if out {
                            own.get(i + 1)
                        } else {
                            own.get(i.wrapping_sub(1))
                        };
                        let other = other.copied().unwrap_or(*t);
                        let long = (other - *t).as_seconds();
                        let step = sample(p, other, 100.0) - sample(p, *t, 100.0);
                        edit::Ease {
                            speed: if long == 0.0 { 0.0 } else { step / long },
                            influence: 1.0 / 6.0,
                        }
                    };
                    let e = e.unwrap_or_else(straight);
                    eases.push(Ease {
                        speed: whole(e.speed),
                        influence: (e.influence * 100.0).clamp(0.1, 100.0),
                    });
                }
                // (Of the depth, which does not change.)
                eases.push(Ease {
                    speed: 0.0,
                    ..eases[1]
                });
                (bent.iter().any(Option::is_some), eases)
            };
            let hold = sides.iter().flatten().any(|k| k.interp_out == Interp::Hold);
            let ((bent_in, ease_in), (bent_out, ease_out)) = (of(false), of(true));
            if bent_in {
                (key.interp_in, key.ease_in) = (Interpolation::Bezier, ease_in);
            }
            if hold {
                key.interp_out = Interpolation::Hold;
            } else if bent_out {
                (key.interp_out, key.ease_out) = (Interpolation::Bezier, ease_out);
            }
        }
        keyframes.insert(time(*t), key);
    }
    AttrSpec {
        keyframes,
        ..AttrSpec::default()
    }
}

/// How much of a clip a transition shows, 0 → 100, in its layer's time.
fn fade(f: Option<Fade>, clock: &Clock) -> Option<Param> {
    let f = f?;
    let mut keys = [(f.from, 0.0), (f.to, 100.0)].map(|(t, v)| {
        let mut k = Key::linear(clock.at(t), edit::Value::Number(v));
        let slow = |influence: f64| edit::Ease {
            speed: 0.0,
            influence,
        };
        if f.ease.0 > 0.0 {
            (k.interp_out, k.ease_out) = (Interp::Bezier, slow(f.ease.0));
        }
        if f.ease.1 > 0.0 {
            (k.interp_in, k.ease_in) = (Interp::Bezier, slow(f.ease.1));
        }
        k
    });
    if keys[0].time > keys[1].time {
        // Backwards: what comes later on the layer is earlier in the comp.
        keys.reverse();
        for k in &mut keys {
            std::mem::swap(&mut k.interp_in, &mut k.interp_out);
            std::mem::swap(&mut k.ease_in, &mut k.ease_out);
        }
    }
    Some(Param {
        value: None,
        keys: keys.into(),
    })
}

/// A sound's way in or out, dB in its layer's time.
fn sound_fade(f: &Fade, out: bool, clock: &Clock) -> Param {
    const STEPS: i32 = 12;
    let long = (f.to - f.from).0 as f64;
    let key = |i: i32| {
        let at = f64::from(i) / f64::from(STEPS);
        let part = if out { 1.0 - at } else { at };
        let amplitude = match f.kind {
            TransitionKind::ConstantGain => part,
            TransitionKind::ExponentialFade => part * part,
            _ => (part * std::f64::consts::FRAC_PI_2).sin(),
        };
        let db = if amplitude < 1e-3 {
            -60.0
        } else {
            20.0 * amplitude.log10()
        };
        let t = Time(f.from.0 + (long * at).round() as i64);
        Key::linear(clock.at(t), edit::Value::Number(db))
    };
    let mut keys: Vec<Key> = (0..=STEPS).map(key).collect();
    keys.sort_by_key(|k| k.time);
    Param { value: None, keys }
}

fn mask(index: usize, m: &Mask, size: (u32, u32), clock: &Clock) -> Option<PrimTree> {
    let shape = |v: &edit::Value| {
        let edit::Value::Path(p) = v else { return None };
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let all = |i: usize| {
            p.points
                .iter()
                .map(|v| [v[i][0] * w, v[i][1] * h])
                .collect()
        };
        Some(Value::Bezier(Arc::new(BezierPath {
            vertices: all(0),
            in_tangents: all(1),
            out_tangents: all(2),
            closed: p.closed,
            feather: Vec::new(),
        })))
    };
    let comp = |t: Time| clock.comp(t);
    let path = attr(&clock.param(&m.path), comp, shape);
    if path.value.is_none() && path.keyframes.is_empty() {
        return None;
    }
    let mut t = prim(&format!("mask_{}", index + 1), PrimType::MASK);
    let name = if m.name.is_empty() {
        format!("Mask {}", index + 1)
    } else {
        m.name.clone()
    };
    set(&mut t, "name", Value::String(name));
    set(&mut t, "mode", token("add"));
    set(&mut t, "inverted", Value::Bool(m.inverted));
    put(&mut t, "path", path);
    if !m.feather.is_default() {
        let both = |v: &edit::Value| v.number().map(|v| Value::Vec2([v, v]));
        let feather = clock.param(&m.feather);
        put(&mut t, "feather", attr(&feather, comp, both));
    }
    for (name, p) in [("opacity", &m.opacity), ("expansion", &m.expansion)] {
        if !p.is_default() {
            put(&mut t, name, attr(&clock.param(p), comp, float));
        }
    }
    Some(t)
}

fn is_matte_key(e: &edit::Effect) -> bool {
    e.match_name == "AE.ADBE Legacy Key Track Matte"
}

fn is_crop(e: &edit::Effect) -> bool {
    e.match_name == "AE.ADBE AECrop"
}

fn crop_of(e: &edit::Effect) -> [Param; 4] {
    [1, 2, 3, 4].map(|id| {
        let p = e
            .params
            .iter()
            .find(|p| p.id.unwrap_or(p.index as u32 + 1) == id);
        p.map(|p| p.param.clone()).unwrap_or_default()
    })
}

/// The number of an effect's parameter by its place: they count up, but for
/// Transform, which got Uniform Scale and Sampling later.
fn number_of(match_name: &str, index: usize) -> u32 {
    const TRANSFORM: [u32; 12] = [1, 2, 11, 3, 4, 5, 6, 7, 8, 9, 10, 12];
    if matches!(match_name, "ADBE Geometry" | "ADBE Geometry2")
        && let Some(id) = TRANSFORM.get(index)
    {
        return *id;
    }
    index as u32 + 1
}

fn marker(i: usize, m: &edit::Marker, at: Time) -> PrimTree {
    let mut t = prim(&format!("marker_{}", i + 1), PrimType::MARKER);
    set(&mut t, "time", Value::Time(at));
    set(&mut t, "duration", Value::Time(m.duration));
    let mut comment = m.comment.clone();
    if m.chapter {
        set(&mut t, "chapter", Value::String(m.name.clone()));
    } else if !m.name.is_empty() {
        // After Effects has no name for a marker.
        let rest = if comment.is_empty() { "" } else { "\r" };
        comment = format!("{}{rest}{comment}", m.name);
    }
    set(&mut t, "comment", Value::String(comment));
    if !m.url.is_empty() {
        set(&mut t, "url", Value::String(m.url.clone()));
    }
    t
}

/// An image sequence's pattern and first number: a picture file with a length.
fn numbered(file: &str) -> Option<(String, i64)> {
    let name = file.rsplit(['/', '\\']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    const PICTURES: [&str; 13] = [
        "png", "jpg", "jpeg", "tif", "tiff", "tga", "bmp", "dpx", "exr", "psd", "gif", "webp",
        "heic",
    ];
    if !PICTURES.contains(&ext.to_lowercase().as_str()) || ext.eq_ignore_ascii_case("gif") {
        return None;
    }
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let (before, number) = stem.split_at(stem.len() - digits);
    let pattern = format!("{before}{}.{ext}", "#".repeat(digits));
    Some((pattern, number.parse().ok()?))
}

/// The top-level prims a tree refers to.
pub(crate) fn references(t: &PrimTree, out: &mut HashSet<String>) {
    let mut look = |v: &Value| {
        if let Value::PrimRef(p) | Value::AssetRef(p) = v {
            let item: Vec<&str> = p.as_str().split('/').take(3).collect();
            out.insert(item.join("/"));
        }
    };
    for a in t.spec.attrs.values() {
        a.value.iter().for_each(&mut look);
        a.keyframes.values().for_each(|k| look(&k.value));
    }
    for c in &t.children {
        references(c, out);
    }
}

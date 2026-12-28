//! What the comps and the sequences made of a timeline have in common: the
//! items of the project they show (footage, colors, folders), and effects,
//! masks and keyed values as attributes.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::Path as FilePath;
use std::sync::Arc;

use bae_interop_ae::format::{Generator, Source as Origin};
use bae_interop_ae::{AssetEntry, EffectLookup, Interchange, ReportItem};
use bae_model::effect::ParamKind;
use bae_model::{
    AttrSpec, BezierPath, Ease, Interpolation, Keyframe, PrimPath, PrimSpec, PrimTree, PrimType,
    Time, Value,
};

use crate::curve::sample;
use crate::linked::Projects;
use crate::timeline::{self as edit, Clip, Interp, Key, Mask, Param, Source, SourceKind, Timeline};

/// The prims of one container: names that are free, and what has been made.
pub(crate) struct Names {
    root: &'static str,
    taken: HashMap<String, usize>,
    pub(crate) trees: Vec<PrimTree>,
}

impl Names {
    pub(crate) fn new(root: &'static str) -> Self {
        Names {
            root,
            taken: HashMap::new(),
            trees: Vec::new(),
        }
    }

    pub(crate) fn free(&mut self, name: &str) -> String {
        free_name(&mut self.taken, name)
    }

    pub(crate) fn path(&self, name: &str) -> PrimPath {
        path(&format!("/{}/{name}", self.root))
    }
}

/// A prim name for `name` that nothing in `taken` has (which counts them, so
/// that a thousand clips of one file do not try a thousand names each).
pub(crate) fn free_name(taken: &mut HashMap<String, usize>, name: &str) -> String {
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

pub(crate) fn path(p: &str) -> PrimPath {
    PrimPath::new(p).expect("made of valid names")
}

pub(crate) fn prim(name: &str, ty: PrimType) -> PrimTree {
    PrimTree {
        name: name.to_owned(),
        spec: PrimSpec::def(ty),
        children: Vec::new(),
    }
}

pub(crate) fn set(t: &mut PrimTree, attr: &'static str, value: Value) {
    let value = AttrSpec::with_value(value);
    t.spec.attrs.insert(attr.into(), value);
}

pub(crate) fn put(t: &mut PrimTree, attr: impl Into<String>, spec: AttrSpec) {
    t.spec.attrs.insert(attr.into().into(), spec);
}

pub(crate) fn token(v: &str) -> Value {
    Value::Enum(v.into())
}

pub(crate) fn container(name: &str, children: Vec<PrimTree>) -> PrimTree {
    PrimTree {
        name: name.to_owned(),
        spec: PrimSpec::default(),
        children,
    }
}

/// A clip's own time (what its keys are in) ↔ the comp's.
pub(crate) struct Clock {
    /// The layer's.
    pub(crate) start: Time,
    pub(crate) stretch: f64,
    /// A clip's time is this times its layer's, plus an offset.
    rate: f64,
    offset: Time,
}

impl Clock {
    /// Of a clip that keeps its own time.
    pub(crate) const OWN: Clock = Clock {
        start: Time::ZERO,
        stretch: 100.0,
        rate: 1.0,
        offset: Time::ZERO,
    };

    pub(crate) fn of(clip: &Clip, source: Option<&Source>, frame: Time) -> Self {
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
            // It begins a frame of the sequence before the end, whatever its
            // speed and its own frames (`bae_edit::Place`).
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
    pub(crate) fn layer(&self, clip: Time) -> Time {
        Time(((clip - self.offset).0 as f64 / self.rate).round() as i64)
    }

    pub(crate) fn comp(&self, layer: Time) -> Time {
        Time(self.start.0 + (layer.0 as f64 * self.stretch / 100.0).round() as i64)
    }

    /// The layer's time at a comp's.
    pub(crate) fn at(&self, comp: Time) -> Time {
        Time(((comp - self.start).0 as f64 * 100.0 / self.stretch).round() as i64)
    }

    /// A clip's parameter in its layer's time.
    pub(crate) fn param(&self, p: &Param) -> Param {
        let mut p = p.clone();
        for k in &mut p.keys {
            k.time = self.layer(k.time);
            k.ease_in.speed *= self.rate;
            k.ease_out.speed *= self.rate;
        }
        p
    }
}

/// The items of the project a timeline becomes, made as they are asked for, and
/// what is said about it.
pub(crate) struct Items<'t> {
    pub(crate) t: &'t Timeline,
    assets: Names,
    folders: Names,
    /// Sources, and which of the comps' sizes they were made for (colors).
    of_source: HashMap<(usize, (u32, u32)), PrimPath>,
    of_bins: HashMap<Vec<String>, PrimPath>,
    report: Vec<ReportItem>,
    entries: Vec<AssetEntry>,
    linked: Projects,
    lookup: EffectLookup<'t>,
    /// What of the file is not understood goes along ([`RAW`]).
    pub(crate) keeps: bool,
}

pub(crate) const NO_LINKED: &str =
    "the linked After Effects comp was not found: a placeholder here";
pub(crate) const NOT_HERE: &str = "BAE has nothing for it: not brought over";

impl<'t> Items<'t> {
    /// `file`: where the timeline was read from.
    pub(crate) fn new(t: &'t Timeline, file: &FilePath, lookup: EffectLookup<'t>) -> Self {
        let mut made = Items {
            t,
            assets: Names::new("assets"),
            folders: Names::new("folders"),
            of_source: HashMap::new(),
            of_bins: HashMap::new(),
            report: Vec::new(),
            entries: Vec::new(),
            linked: Projects::new(file),
            lookup,
            keeps: false,
        };
        for n in &t.notes {
            made.note("", n.what.clone(), n.detail);
        }
        made
    }

    /// All of it as the document `bae-interop-ae` imports.
    pub(crate) fn document(
        self,
        file: &FilePath,
        comps: Vec<PrimTree>,
        sequences: Vec<PrimTree>,
    ) -> Interchange {
        let mut doc = Interchange::new(Generator {
            name: "bae-interop-edit".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        });
        doc.source = Some(Origin {
            project_path: Some(file.to_string_lossy().into_owned()),
            project_name: Some(self.t.name.clone()),
        });
        let mut trees = [self.folders.trees, self.assets.trees, comps];
        self.linked.into_document(&mut trees, &mut doc);
        let [folders, assets, comps] = trees;
        doc.prims = vec![
            container("folders", folders),
            container("assets", assets),
            container("comps", comps),
        ];
        if !sequences.is_empty() {
            doc.prims.push(container("sequences", sequences));
        }
        doc.assets.extend(self.entries);
        doc.report.unsupported.extend(self.report);
        doc
    }

    pub(crate) fn note(&mut self, at: &str, what: String, detail: &str) {
        self.report.push(ReportItem {
            // Its message is shown as it is.
            code: "aep_not_read".into(),
            path: Some(at.to_owned()).filter(|p| !p.is_empty()),
            match_name: Some(what),
            message: Some(detail.to_owned()),
            ..ReportItem::default()
        });
    }

    pub(crate) fn folder(&mut self, bins: &[String]) -> Option<PrimPath> {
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

    /// Footage, or a comp of an After Effects project; a placeholder for what
    /// is not there.
    pub(crate) fn footage(&mut self, i: usize, size: (u32, u32), at: &str) -> PrimPath {
        let t = self.t;
        let source = &t.sources[i];
        if let SourceKind::AeComp { comp, id } = &source.kind {
            if let Some(found) = self.linked.comp(source, comp, *id) {
                return found;
            }
            let what = source.path.clone().unwrap_or_else(|| comp.clone());
            self.note(at, what, NO_LINKED);
            return self.asset(i, "placeholder", size);
        }
        if source.path.is_none() {
            let what = source.name.clone();
            self.note(at, what, "offline in the project: a placeholder here");
            return self.asset(i, "placeholder", size);
        }
        self.asset(i, "footage", size)
    }

    /// The markers of a clip, on the footage it shows: every clip of it has
    /// them.
    pub(crate) fn mark(&mut self, item: &PrimPath, markers: &[edit::Marker]) {
        let trees = self.assets.trees.iter_mut();
        let mut own = trees.filter(|t| item.as_str() == format!("/assets/{}", t.name));
        let Some(t) = own.next().filter(|_| !markers.is_empty()) else {
            return;
        };
        let i = t.children.iter().position(|c| c.name == "markers");
        let i = i.unwrap_or_else(|| {
            t.children.push(container("markers", Vec::new()));
            t.children.len() - 1
        });
        let list = &mut t.children[i].children;
        for m in markers {
            let new = marker(list.len(), m);
            if list.iter().all(|old| old.spec != new.spec) {
                list.push(new);
            }
        }
    }

    pub(crate) fn solid(&mut self, name: &str, [r, g, b]: [f64; 3], size: (u32, u32)) -> PrimPath {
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

    /// What the editing application makes itself.
    pub(crate) fn generated(&mut self, i: usize, what: &str, size: (u32, u32)) -> PrimPath {
        let raw = self.t.sources[i].raw.as_deref();
        let p = self.asset(i, "generator", size);
        if let Some(t) = self.assets.trees.iter_mut().find(|t| t.name == p.name()) {
            set(t, "generator:type", Value::String(what.to_owned()));
            keep(t, raw);
        }
        p
    }

    pub(crate) fn asset(&mut self, i: usize, kind: &str, size: (u32, u32)) -> PrimPath {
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
        if let Some(file) = source.path.as_ref().filter(|_| kind != "generator") {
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

    /// The effects of a clip, but for what `other` says it takes care of.
    pub(crate) fn effects(
        &mut self,
        clip: &Clip,
        size: (u32, u32),
        clock: &Clock,
        at: &str,
        other: impl Fn(&mut Self, &edit::Effect) -> bool,
    ) -> Vec<PrimTree> {
        let mut out = Vec::new();
        let mut names = HashMap::new();
        for e in &clip.effects {
            if other(self, e) {
                continue;
            }
            let name = if self.keeps && AS_PREMIERE.contains(&e.match_name.as_str()) {
                &e.match_name
            } else {
                without_ae(&e.match_name)
            };
            if !e.masks.is_empty() {
                self.note(
                    at,
                    e.name.clone(),
                    "its masks: the effect is everywhere here",
                );
            }
            let def = (self.lookup)(name);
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
                    edit::Value::Point(_) => point(size)(v),
                    v => setting(v),
                };
                let own = clock.param(&p.param);
                let a = attr(&own, |t| clock.comp(t), value);
                if a.value.is_some() || !a.keyframes.is_empty() {
                    put(&mut t, format!("param:{id:04}"), a);
                }
            }
            if self.keeps {
                keep(&mut t, e.raw.as_deref());
            }
            out.push(t);
        }
        out
    }
}

/// The effects of After Effects' Premiere draws in a way of its own: in a sequence they keep
/// the `AE.` Premiere puts before their names, which is what BAE calls the way they look there
/// (`bae-effects`, `premiere`).
pub const AS_PREMIERE: [&str; 2] = ["AE.ADBE Linear Wipe", "AE.ADBE Motion Blur"];

/// After Effects' own name for one of its effects, which Premiere has after `AE.`.
fn without_ae(name: &str) -> &str {
    name.strip_prefix("AE.").unwrap_or(name)
}

/// A parameter's value as BAE's has it, a point as it is.
pub(crate) fn setting(v: &edit::Value) -> Option<Value> {
    Some(match v {
        // Menus start at 1 in After Effects.
        edit::Value::Choice(n) => Value::Float((*n + 1) as f64),
        edit::Value::Bool(b) => Value::Bool(*b),
        edit::Value::Number(n) => Value::Float(*n),
        edit::Value::Color(c) => Value::Color([c[0], c[1], c[2], 1.0]),
        edit::Value::Point(p) => Value::Vec2(*p),
        edit::Value::Path(_) | edit::Value::Text(_) => return None,
    })
}

pub(crate) fn float(v: &edit::Value) -> Option<Value> {
    Some(Value::Float(v.number()?))
}

/// Fractions of a frame in its pixels.
pub(crate) fn point(size: (u32, u32)) -> impl Fn(&edit::Value) -> Option<Value> {
    move |v| {
        let [x, y] = v.point()?;
        Some(Value::Vec2([x * f64::from(size.0), y * f64::from(size.1)]))
    }
}

/// A parameter in the layer's time as an attribute, keyed in the comp's. A
/// point's tangents and speeds are fractions too, of what its value is
/// multiplied by.
pub(crate) fn attr(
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
pub(crate) fn scale(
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

pub(crate) fn mask(index: usize, m: &Mask, size: (u32, u32), clock: &Clock) -> Option<PrimTree> {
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

/// A marker of a sequence or of footage.
pub(crate) fn marker(i: usize, m: &edit::Marker) -> PrimTree {
    let mut t = prim(&format!("marker_{}", i + 1), PrimType::MARKER);
    set(&mut t, "time", Value::Time(m.time));
    if m.duration > Time::ZERO {
        set(&mut t, "duration", Value::Time(m.duration));
    }
    for (name, text) in [("name", &m.name), ("comment", &m.comment), ("url", &m.url)] {
        if !text.is_empty() {
            set(&mut t, name, Value::String(text.clone()));
        }
    }
    let kind = match (m.chapter, m.url.is_empty()) {
        (true, _) => Some("chapter"),
        (false, false) => Some("web_link"),
        _ => None,
    };
    if let Some(kind) = kind {
        set(&mut t, "marker:type", token(kind));
    }
    t
}

/// What the file has of something, for writing it back: [`RAW`], deflated.
pub(crate) fn keep(t: &mut PrimTree, raw: Option<&str>) {
    if let Some(raw) = raw {
        let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = out.write_all(raw.as_bytes()).and_then(|()| out.finish());
        set(
            t,
            RAW,
            Value::Bytes(packed.expect("writing to memory").into()),
        );
    }
}

/// The attribute with what a Premiere project has of something BAE does not
/// know all of.
pub(crate) const RAW: &str = "pr:raw";

/// Time Remapping: from where, what of the source, and whether the speed
/// changes evenly from there on.
pub(crate) fn remapped(at: &[(Time, Time, bool)]) -> Vec<(Time, Keyframe)> {
    let key = |v: Time| Keyframe {
        interp_in: Interpolation::Linear,
        interp_out: Interpolation::Linear,
        ..Keyframe::linear(Value::Float(v.as_seconds()))
    };
    let mut keys = Vec::new();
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
    keys
}

/// The number of an effect's parameter by its place: they count up, but for
/// Transform, which got Uniform Scale and Sampling later.
pub(crate) fn number_of(match_name: &str, index: usize) -> u32 {
    const TRANSFORM: [u32; 12] = [1, 2, 11, 3, 4, 5, 6, 7, 8, 9, 10, 12];
    if matches!(match_name, "ADBE Geometry" | "ADBE Geometry2")
        && let Some(id) = TRANSFORM.get(index)
    {
        return *id;
    }
    index as u32 + 1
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

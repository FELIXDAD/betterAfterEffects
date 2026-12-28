//! A comp as a timeline for an editing application: footage that is only
//! placed, moved and faded stays its own file; everything else is a picture
//! to render, with its transparency, where it was.
//!
//! Layers next to each other that have to be rendered become one picture, so
//! mattes, parents and the like stay together. A layer that works on what is
//! below it takes all of that with it.

mod edit;

use std::collections::HashMap;

pub use edit::{from_sequence, sources};

use bae_model::asset::AssetFile;
use bae_model::schema;
use bae_model::{AttrSpec, FrameRate, Interpolation, PrimPath, PrimView, Stage, Time, Value as Of};

use crate::timeline::{
    Clip, Ease, FrameBlending, Interp, Key, Marker, Note, Param, Sequence, Source, SourceKind,
    Timeline, Track, Value,
};

/// What a format can say about a clip. What it cannot is rendered.
#[derive(Clone, Copy, Debug)]
pub struct Abilities {
    /// Position, scale, rotation and opacity, and linear keys of them.
    pub motion: bool,
    /// Keys with eases and curved paths, and a scale for each side.
    pub eases: bool,
    /// The sound's level.
    pub volume: bool,
    /// Blending modes (BAE's tokens).
    pub modes: &'static [&'static str],
    pub transitions: bool,
    /// Another speed at every moment, and one frame that is held.
    pub remap: bool,
    pub hold: bool,
}

/// A comp as a timeline, and what has to be rendered for it.
#[derive(Clone, Debug)]
pub struct Exported {
    /// Its last sequence is the comp; the ones before it are nested in it.
    pub timeline: Timeline,
    pub renders: Vec<Render>,
    /// The footage items that sources are the files of. Their paths are the
    /// recorded ones: a file may have been found somewhere else since.
    pub footage: Vec<(usize, PrimPath)>,
}

/// A picture to render: `layers` of `comp` and none of its others.
#[derive(Clone, Debug, PartialEq)]
pub struct Render {
    pub comp: PrimPath,
    /// From the top one down.
    pub layers: Vec<PrimPath>,
    pub from: Time,
    pub to: Time,
    /// Nothing in it moves: one frame is enough.
    pub still: bool,
    /// The source of [`Exported::timeline`] whose file it is.
    pub source: usize,
}

/// `comp` of `stage` as a timeline; `None` when it is no comp.
pub fn from_comp(stage: &Stage, comp: &PrimPath, can: Abilities) -> Option<Exported> {
    let mut made = Maker::new(stage, can);
    let i = made.sequence(comp)?;
    made.out.timeline.name = made.out.timeline.sequences[i].name.clone();
    Some(made.out)
}

/// What becomes of a layer.
#[derive(Clone, Copy, PartialEq)]
enum As {
    /// A clip of its own file.
    File,
    /// A picture of its own: it mixes with what is below it.
    Picture,
    /// Part of one picture with its neighbours.
    Part,
}

struct Maker<'s> {
    stage: &'s Stage,
    can: Abilities,
    out: Exported,
    sequences: HashMap<PrimPath, usize>,
    sources: HashMap<PrimPath, usize>,
    /// The comps being made, the outermost first.
    open: Vec<PrimPath>,
    links: u32,
}

/// A layer with what everything here asks of it.
struct Layer<'s> {
    view: PrimView<'s>,
    path: PrimPath,
    kind: &'s str,
    name: String,
    /// Where it shows, within the comp.
    from: Time,
    to: Time,
    start: Time,
    stretch: f64,
    enabled: bool,
}

fn token<'s>(v: &PrimView<'s>, attr: &str) -> &'s str {
    v.value(attr).and_then(Of::as_str).unwrap_or_default()
}

fn on(v: &PrimView<'_>, attr: &str, usual: bool) -> bool {
    v.value(attr).and_then(Of::as_bool).unwrap_or(usual)
}

fn time(v: &PrimView<'_>, attr: &str) -> Option<Time> {
    match v.value(attr)? {
        Of::Time(t) => Some(*t),
        _ => None,
    }
}

fn name_of(v: &PrimView<'_>, path: &PrimPath) -> String {
    let own = v.value("name").and_then(Of::as_str);
    own.unwrap_or_else(|| path.name()).to_owned()
}

impl<'s> Layer<'s> {
    fn read(stage: &'s Stage, path: PrimPath, long: Time) -> Option<Self> {
        let view = stage.prim(&path)?;
        let (a, b) = (
            time(&view, "in_point").unwrap_or(Time::ZERO),
            time(&view, "out_point").unwrap_or(long),
        );
        let stretch = view.value("stretch").and_then(Of::as_f64);
        Some(Layer {
            kind: token(&view, "kind"),
            name: name_of(&view, &path),
            // (Backwards, they may be the other way round.)
            from: a.min(b).max(Time::ZERO),
            to: a.max(b).min(long),
            start: time(&view, "start_time").unwrap_or(Time::ZERO),
            stretch: stretch.filter(|s| *s != 0.0).unwrap_or(100.0),
            enabled: on(&view, "enabled", true),
            view,
            path,
        })
    }

    /// The layer's time at a comp's.
    fn at(&self, comp: Time) -> Time {
        Time(((comp - self.start).0 as f64 * 100.0 / self.stretch).round() as i64)
    }

    fn seen(&self) -> bool {
        let picture = !matches!(self.kind, "null" | "camera" | "light" | "audio");
        picture && self.to > self.from && !on(&self.view, "guide", false)
    }
}

/// What a comp has said about its size and rate.
struct Frame {
    size: (u32, u32),
    aspect: f64,
    rate: FrameRate,
    long: Time,
}

fn size_of(v: &PrimView<'_>) -> Option<(u32, u32)> {
    let side = |a: &str| match v.value(a)? {
        Of::Int(n) => u32::try_from(*n).ok().filter(|n| *n > 0),
        _ => None,
    };
    side("width").zip(side("height"))
}

impl<'s> Maker<'s> {
    fn new(stage: &'s Stage, can: Abilities) -> Self {
        Maker {
            stage,
            can,
            out: Exported {
                timeline: Timeline::default(),
                renders: Vec::new(),
                footage: Vec::new(),
            },
            sequences: HashMap::new(),
            sources: HashMap::new(),
            open: Vec::new(),
            links: 0,
        }
    }

    fn sequence(&mut self, comp: &PrimPath) -> Option<usize> {
        if let Some(i) = self.sequences.get(comp) {
            return Some(*i);
        }
        if self.open.contains(comp) {
            return None;
        }
        let view = self.stage.prim(comp)?;
        let rate = match view.value("frame_rate") {
            Some(Of::FrameRate(r)) => *r,
            _ => return None,
        };
        let frame = Frame {
            size: size_of(&view)?,
            aspect: view
                .value("pixel_aspect")
                .and_then(Of::as_f64)
                .unwrap_or(1.0),
            rate,
            long: time(&view, "duration")?,
        };
        self.open.push(comp.clone());
        let mut s = Sequence {
            name: name_of(&view, comp),
            size: frame.size,
            pixel_aspect: frame.aspect,
            frame_rate: rate,
            start_timecode: time(&view, "display_start_time").unwrap_or(Time::ZERO),
            markers: self.markers(comp, |t| t),
            ..Sequence::default()
        };
        let layers = self.stage.children(&comp.child("layers").ok()?);
        let layers: Vec<Layer<'s>> = layers
            .into_iter()
            .filter_map(|p| Layer::read(self.stage, p, frame.long))
            .collect();
        self.pictures(comp, &frame, &layers, &mut s);
        self.sounds(&layers, &mut s);
        let i = self.out.timeline.sequences.len();
        self.out.timeline.sequences.push(s);
        self.sequences.insert(comp.clone(), i);
        self.open.pop();
        Some(i)
    }

    fn markers(&self, of: &PrimPath, at: impl Fn(Time) -> Time) -> Vec<Marker> {
        let Ok(markers) = of.child("markers") else {
            return Vec::new();
        };
        let marker = |p: &PrimPath| {
            let v = self.stage.prim(p)?;
            let (chapter, comment) = (token(&v, "chapter"), token(&v, "comment"));
            Some(Marker {
                time: at(time(&v, "time")?),
                duration: time(&v, "duration").unwrap_or(Time::ZERO),
                name: chapter.to_owned(),
                comment: comment.to_owned(),
                chapter: !chapter.is_empty(),
                url: token(&v, "url").to_owned(),
                color: None,
            })
        };
        let all = self.stage.children(&markers);
        all.iter().filter_map(marker).collect()
    }

    fn pictures(&mut self, comp: &PrimPath, frame: &Frame, all: &[Layer<'s>], s: &mut Sequence) {
        let mattes: Vec<PrimPath> = all
            .iter()
            .enumerate()
            .filter(|(_, l)| !matches!(token(&l.view, "track_matte"), "" | "none"))
            .filter_map(|(i, l)| match l.view.value("track_matte_layer") {
                Some(Of::PrimRef(p)) => Some(p.clone()),
                _ => Some(all.get(i.checked_sub(1)?)?.path.clone()),
            })
            .collect();
        let solo = all.iter().any(|l| on(&l.view, "solo", false));
        // From the top: each layer as its own clip, or to be rendered.
        let mut kept: Vec<(usize, As)> = Vec::new();
        let mut rest = false;
        for (i, l) in all.iter().enumerate() {
            let shown = l.enabled && (!solo || on(&l.view, "solo", false));
            // (Footage with its picture off is there for its sound.)
            if !l.seen() || !l.enabled && self.sounds_like(l) {
                continue;
            }
            let matte = mattes.contains(&l.path);
            let own = !rest && !matte && self.is_plain(l, frame, comp);
            if !shown {
                // (A clip can be switched off; a picture nobody sees is not
                // worth rendering.)
                if own {
                    kept.push((i, As::File));
                } else if !matte {
                    s.notes.push(Note::new(l.name.clone(), HIDDEN));
                }
                continue;
            }
            rest |= self.works_below(l);
            let mixes = !matches!(token(&l.view, "blend_mode"), "" | "normal");
            kept.push((
                i,
                match (rest, own) {
                    (true, _) => As::Part,
                    (_, true) => As::File,
                    _ if mixes && !matte => As::Picture,
                    _ => As::Part,
                },
            ));
        }
        // Runs of layers to render are one picture each.
        let mut clips: Vec<Clip> = Vec::new();
        let mut run: Vec<usize> = Vec::new();
        for (i, how) in kept.iter().copied().chain([(usize::MAX, As::File)]) {
            if how == As::Part {
                run.push(i);
                continue;
            }
            if !run.is_empty() {
                clips.extend(self.rendered(comp, frame, all, &run, &mattes));
                run.clear();
            }
            clips.extend(match all.get(i) {
                Some(_) if how == As::Picture => self.rendered(comp, frame, all, &[i], &mattes),
                Some(l) => self.placed(l, frame),
                None => None,
            });
        }
        // The lowest track a clip fits on, above everything it covers.
        for clip in clips.into_iter().rev() {
            let clear = |t: &Track| {
                let meets = |c: &Clip| c.start < clip.end && clip.start < c.end;
                !t.clips.iter().any(meets)
            };
            let above = s.video.iter().rposition(|t| !clear(t)).map_or(0, |t| t + 1);
            if above == s.video.len() {
                s.video.push(Track::default());
            }
            s.video[above].clips.push(clip);
        }
        for t in &mut s.video {
            t.clips.sort_by_key(|c| c.start);
        }
    }

    /// Whether a layer is heard.
    fn sounds_like(&self, l: &Layer<'_>) -> bool {
        let Some(Of::PrimRef(source)) = l.view.value("source") else {
            return false;
        };
        on(&l.view, "audio_enabled", true)
            && match l.kind {
                "pre_comp" => self.has_sound(source, 0),
                "footage" | "audio" => {
                    let has = |v: PrimView<'_>| on(&v, "has_audio", false);
                    self.stage.prim(source).is_some_and(has)
                }
                _ => false,
            }
    }

    /// Whether the picture of `l` depends on what is below it, in a way a clip
    /// on a track cannot say.
    fn works_below(&self, l: &Layer<'_>) -> bool {
        let mode = token(&l.view, "blend_mode");
        let usual = mode.is_empty() || mode == "normal";
        l.kind == "adjustment"
            || on(&l.view, "adjustment_layer", false)
            || on(&l.view, "preserve_transparency", false)
            // (In 3D its neighbours may be in front of it or behind it.)
            || !usual && (!self.can.modes.contains(&mode) || on(&l.view, "three_d", false))
    }

    /// Whether a clip of its own file shows `l` as it is.
    fn is_plain(&self, l: &Layer<'s>, frame: &Frame, comp: &PrimPath) -> bool {
        let v = &l.view;
        let mode = token(v, "blend_mode");
        let known = mode.is_empty() || mode == "normal" || self.can.modes.contains(&mode);
        let matte = token(v, "track_matte");
        if !known
            || !matches!(matte, "" | "none")
            || !matches!(token(v, "auto_orient"), "" | "off")
            || v.value("parent").is_some()
            || [
                "three_d",
                "adjustment_layer",
                "preserve_transparency",
                "time_remap_enabled",
            ]
            .iter()
            .any(|a| on(v, a, false))
            || on(v, "transform:separate_dimensions", false)
        {
            return false;
        }
        // Expressions, and children that change the picture.
        let moves = v.attr_names().into_iter().filter_map(|a| v.attr(a));
        if moves
            .into_iter()
            .any(|a| a.expression.as_ref().is_some_and(|e| e.enabled))
        {
            return false;
        }
        for (group, off) in [
            ("effects", "enabled"),
            ("masks", ""),
            ("layer_styles", "enabled"),
        ] {
            let Ok(group_path) = l.path.child(group) else {
                continue;
            };
            if group == "layer_styles" {
                if self.stage.has_prim(&group_path) {
                    return false;
                }
                continue;
            }
            let counts = |p: &PrimPath| {
                let view = self.stage.prim(p);
                view.is_some_and(|v| {
                    if off.is_empty() {
                        token(&v, "mode") != "none"
                    } else {
                        on(&v, off, true)
                    }
                })
            };
            let effects_off = group == "effects" && !on(v, "effects_enabled", true);
            if !effects_off && self.stage.children(&group_path).iter().any(counts) {
                return false;
            }
        }
        if !self.moves_plainly(l, frame, comp) {
            return false;
        }
        let Some(Of::PrimRef(source)) = v.value("source") else {
            return false;
        };
        match l.kind {
            "footage" => self.is_file(source),
            "pre_comp" => self.has_files(source, 0),
            _ => false,
        }
    }

    /// Its transform is none, or one the format has: with straight keys.
    fn moves_plainly(&self, l: &Layer<'_>, frame: &Frame, comp: &PrimPath) -> bool {
        const MOVES: [&str; 5] = [
            "transform:position",
            "transform:anchor_point",
            "transform:scale",
            "transform:rotation",
            "transform:opacity",
        ];
        let v = &l.view;
        let mut keyed = false;
        for a in MOVES {
            let Some(own) = v.attr(a) else { continue };
            if own.keyframes.len() < 2 {
                continue;
            }
            keyed = true;
            if !self.can.eases && !own.keyframes.values().all(is_straight) {
                return false;
            }
        }
        let blur = |v: &PrimView<'_>| on(v, "motion_blur", false);
        if keyed && blur(v) && self.stage.prim(comp).is_some_and(|c| blur(&c)) {
            return false;
        }
        let (position, anchor, scale) = (
            vector(v.attr("transform:position")),
            vector(v.attr("transform:anchor_point")),
            v.attr("transform:scale"),
        );
        // One scale for both sides is all there is, and no mirroring.
        let fits = |v: &Of| match v {
            Of::Vec3([x, y, _]) | Of::Vec2([x, y]) => {
                (self.can.eases || (x - y).abs() < 1e-6) && *x >= 0.0 && *y >= 0.0
            }
            _ => true,
        };
        if scale.is_some_and(|a| {
            !a.value
                .iter()
                .chain(a.keyframes.values().map(|k| &k.value))
                .all(fits)
        }) {
            return false;
        }
        if self.can.motion {
            return true;
        }
        let own = v.value("source").and_then(|s| match s {
            Of::PrimRef(p) => size_of(&self.stage.prim(p)?),
            _ => None,
        });
        let (w, h) = own.unwrap_or(frame.size);
        let middle = |p: Option<[f64; 2]>, (w, h): (u32, u32)| {
            p.is_some_and(|p| {
                (p[0] - f64::from(w) / 2.0).abs() < 0.01 && (p[1] - f64::from(h) / 2.0).abs() < 0.01
            })
        };
        let is = |a: &str, usual: f64| {
            let value = v.attr(a).and_then(|a| a.value.as_ref());
            value
                .and_then(Of::as_f64)
                .is_none_or(|n| (n - usual).abs() < 1e-6)
        };
        let whole = scale.is_none_or(|a| match a.value {
            Some(Of::Vec3([x, ..])) => (x - 100.0).abs() < 1e-6,
            _ => true,
        });
        !keyed
            && middle(position, frame.size)
            && middle(anchor, (w, h))
            && whole
            && is("transform:rotation", 0.0)
            && is("transform:opacity", 100.0)
    }

    /// Footage another application reads the way it is used here.
    fn is_file(&self, asset: &PrimPath) -> bool {
        let Some(v) = self.stage.prim(asset) else {
            return false;
        };
        let path = v.value("file:original").and_then(Of::as_str);
        let usual = |a: &str| {
            let def = v.prim_type().and_then(|t| schema::attr_def(t, a));
            let default = def.and_then(|d| d.default.to_value());
            v.value(a).is_none_or(|own| Some(own) == default.as_ref())
        };
        // Interpreted another way than the file says.
        let as_is = ["loop", "invert_alpha", "linear_light"]
            .iter()
            .all(|a| usual(a))
            && v.value("file:frame_rate").is_none();
        token(&v, "kind") == "footage" && path.is_some_and(|p| !p.is_empty()) && as_is
    }

    /// Whether a comp has footage worth keeping (else it is one picture).
    fn has_files(&self, comp: &PrimPath, depth: usize) -> bool {
        let Ok(layers) = comp.child("layers") else {
            return false;
        };
        depth < 16
            && !self.open.contains(comp)
            && self.stage.children(&layers).iter().any(|l| {
                let Some(v) = self.stage.prim(l) else {
                    return false;
                };
                let Some(Of::PrimRef(source)) = v.value("source") else {
                    return false;
                };
                match token(&v, "kind") {
                    "footage" => self.is_file(source),
                    "pre_comp" => self.has_files(source, depth + 1),
                    _ => false,
                }
            })
    }

    /// The clip of layers that have to be rendered.
    fn rendered(
        &mut self,
        comp: &PrimPath,
        frame: &Frame,
        all: &[Layer<'s>],
        run: &[usize],
        mattes: &[PrimPath],
    ) -> Option<Clip> {
        let layers: Vec<&Layer<'s>> = run.iter().filter_map(|i| all.get(*i)).collect();
        let from = layers.iter().map(|l| l.from).min()?;
        let to = layers.iter().map(|l| l.to).max()?;
        let (from, to) = (frame.rate.snap(from), frame.rate.snap(to));
        if to <= from {
            return None;
        }
        let first = layers.first()?;
        let still = layers
            .iter()
            .all(|l| self.is_still(l) && l.from <= from && l.to >= to);
        let n = self.out.renders.len() + 1;
        // (Its file is called like this: long names are cut, never the number.)
        let whole = name_of(&self.stage.prim(comp)?, comp);
        let whole = start_of(&whole, 120);
        let name = match &layers[..] {
            [only] => format!("{whole} {n} {}", start_of(&only.name, 80)),
            _ => format!("{whole} {n}"),
        };
        let source = self.out.timeline.sources.len();
        self.out.timeline.sources.push(Source {
            name: name.clone(),
            kind: if still {
                SourceKind::Still
            } else {
                SourceKind::Media
            },
            size: Some(frame.size),
            pixel_aspect: Some(frame.aspect),
            frame_rate: Some(frame.rate),
            duration: (!still).then_some(to - from),
            has_video: true,
            alpha: Some(true),
            ..Source::default()
        });
        // Mattes are not seen, but what they cut is drawn with them; parents
        // are followed wherever they are.
        let with = all
            .iter()
            .filter(|l| layers.iter().any(|r| r.path == l.path) || mattes.contains(&l.path));
        self.out.renders.push(Render {
            comp: comp.clone(),
            layers: with.map(|l| l.path.clone()).collect(),
            from,
            to,
            still,
            source,
        });
        let mode = token(&first.view, "blend_mode");
        let mode = self
            .can
            .modes
            .iter()
            .find(|m| **m == mode && layers.len() == 1);
        Some(Clip {
            name,
            source: Some(source),
            start: from,
            end: to,
            source_out: to - from,
            blend_mode: mode.copied().unwrap_or_default(),
            ..Clip::default()
        })
    }

    /// Nothing about a layer changes while it is there.
    fn is_still(&self, l: &Layer<'_>) -> bool {
        let quiet = |v: &PrimView<'_>| {
            let mut all = v.attr_names().into_iter().filter_map(|a| v.attr(a));
            all.all(|a| a.keyframes.len() < 2 && a.expression.is_none())
        };
        fn below(stage: &Stage, p: &PrimPath, quiet: &dyn Fn(&PrimView<'_>) -> bool) -> bool {
            stage.children(p).iter().all(|c| {
                let v = stage.prim(c);
                // An effect may move by itself.
                let effect = v.as_ref().and_then(|v| v.prim_type());
                let effect = effect.is_some_and(|t| t.as_str() == "Effect");
                !effect && v.is_none_or(|v| quiet(&v)) && below(stage, c, quiet)
            })
        }
        let source = l.view.value("source").and_then(|s| match s {
            Of::PrimRef(p) => self.stage.prim(p),
            _ => None,
        });
        let still = match l.kind {
            "shape" | "text" | "solid" => true,
            "footage" => source.is_some_and(|s| s.value("duration").is_none()),
            _ => false,
        };
        still && quiet(&l.view) && below(self.stage, &l.path, &quiet)
    }

    /// The clip of a layer that keeps its file.
    fn placed(&mut self, l: &Layer<'s>, frame: &Frame) -> Option<Clip> {
        let (source, size) = self.source_of(l)?;
        let mut clip = self.clip(l, source, frame.rate);
        let mode = token(&l.view, "blend_mode");
        clip.blend_mode = self
            .can
            .modes
            .iter()
            .find(|m| **m == mode)
            .copied()
            .unwrap_or("");
        clip.enabled = l.enabled;
        clip.frame_blending = match token(&l.view, "frame_blending") {
            "frame_mix" => FrameBlending::Blend,
            "pixel_motion" => FrameBlending::OpticalFlow,
            _ => FrameBlending::Off,
        };
        if self.can.motion {
            let of = |a: &str, side: usize, value: &dyn Fn(&Of) -> Option<Value>| {
                let own = l.view.attr(a).map(|a| param(a, side, value));
                own.unwrap_or_default()
            };
            let param = |a: &str, value: &dyn Fn(&Of) -> Option<Value>| of(a, 0, value);
            let part = |of: (u32, u32)| {
                move |v: &Of| match v {
                    Of::Vec3([x, y, _]) | Of::Vec2([x, y]) => {
                        Some(Value::Point([x / f64::from(of.0), y / f64::from(of.1)]))
                    }
                    _ => None,
                }
            };
            // (Not set, it is the corner.)
            let place = |a: &str, of: (u32, u32)| {
                let mut own = param(a, &part(of));
                own.in_fractions([of.0, of.1].map(f64::from));
                if own.is_default() {
                    Param::of(Value::Point([0.0; 2]))
                } else {
                    own
                }
            };
            let number = |v: &Of| v.as_f64().map(Value::Number);
            let side = |i: usize| {
                move |v: &Of| match v {
                    Of::Vec3([x, y, _]) | Of::Vec2([x, y]) => Some(Value::Number([*x, *y][i])),
                    _ => None,
                }
            };
            let centered = |p: Param| {
                let near = |v: &Value| {
                    v.point()
                        .is_some_and(|p| (p[0] - 0.5).abs() + (p[1] - 0.5).abs() < 1e-9)
                };
                let still = p.keys.is_empty() && p.value.as_ref().is_none_or(near);
                if still { Param::default() } else { p }
            };
            let m = &mut clip.motion;
            m.position = centered(place("transform:position", frame.size));
            m.anchor = centered(place("transform:anchor_point", size));
            let [wide, high] = [0, 1].map(|i| of("transform:scale", i, &side(i)));
            m.scale_width = (wide != high).then_some(wide);
            m.scale = match m.scale_width {
                None => high.unless(100.0),
                Some(_) => high,
            };
            m.rotation = param("transform:rotation", &number).unless(0.0);
            clip.opacity = param("transform:opacity", &number).unless(100.0);
        }
        self.shift(l, &mut clip);
        Some(clip)
    }

    fn sounds(&mut self, all: &[Layer<'s>], s: &mut Sequence) {
        let solo = all.iter().any(|l| on(&l.view, "solo", false));
        for l in all {
            let silent = solo && !on(&l.view, "solo", false);
            if silent || l.to <= l.from || !self.sounds_like(l) {
                continue;
            }
            if on(&l.view, "time_remap_enabled", false) {
                let what = l.name.clone();
                s.notes
                    .push(Note::new(what, "its sound: time remapping has none"));
                continue;
            }
            // (The sound of a comp that is only a picture there.)
            let Some((source, _)) = self.source_of(l) else {
                continue;
            };
            let mut clip = self.clip(l, source, s.frame_rate);
            if let Some(a) = l.view.attr("audio:levels") {
                let side = |i: usize| {
                    move |v: &Of| match v {
                        Of::Vec2(v) => Some(Value::Number(v[i])),
                        _ => None,
                    }
                };
                let [left, right] = [0, 1].map(|i| param(a, i, &side(i)).unless(0.0));
                if self.can.volume {
                    if left != right {
                        let what = l.name.clone();
                        s.notes.push(Note::new(
                            what,
                            "a level of its own on each channel: the left one's",
                        ));
                    }
                    clip.level = left;
                } else if !left.is_default() || !right.is_default() {
                    s.notes.push(Note::new(
                        l.name.clone(),
                        "its audio levels: not in this format",
                    ));
                }
            }
            self.shift(l, &mut clip);
            // The picture of the same layer, if it is there as its own file.
            let pictures = s.video.iter_mut().flat_map(|t| &mut t.clips);
            let mut same = pictures.filter(|c| {
                let place = c.source == clip.source && c.source_in == clip.source_in;
                place && c.link.is_none() && c.start == clip.start && c.end == clip.end
            });
            if let Some(twin) = same.next() {
                self.links += 1;
                (twin.link, clip.link) = (Some(self.links), Some(self.links));
            }
            let clear = |t: &Track| {
                let meets = |c: &Clip| c.start < clip.end && clip.start < c.end;
                !t.clips.iter().any(meets)
            };
            match s.audio.iter().position(clear) {
                Some(t) => s.audio[t].clips.push(clip),
                None => s.audio.push(Track {
                    clips: vec![clip],
                    ..Track::default()
                }),
            }
        }
        for t in &mut s.audio {
            t.clips.sort_by_key(|c| c.start);
        }
    }

    fn has_sound(&self, comp: &PrimPath, depth: usize) -> bool {
        let Ok(layers) = comp.child("layers") else {
            return false;
        };
        depth < 16
            && self.stage.children(&layers).iter().any(|l| {
                let Some(v) = self.stage.prim(l) else {
                    return false;
                };
                let source = match v.value("source") {
                    Some(Of::PrimRef(p)) => p,
                    _ => return false,
                };
                on(&v, "audio_enabled", true)
                    && match token(&v, "kind") {
                        "footage" | "audio" => self
                            .stage
                            .prim(source)
                            .is_some_and(|v| on(&v, "has_audio", false)),
                        "pre_comp" => self.has_sound(source, depth + 1),
                        _ => false,
                    }
            })
    }

    /// The source of a layer and its size.
    fn source_of(&mut self, l: &Layer<'s>) -> Option<(usize, (u32, u32))> {
        let Some(Of::PrimRef(p)) = l.view.value("source") else {
            return None;
        };
        let view = self.stage.prim(p)?;
        let size = size_of(&view).unwrap_or((1, 1));
        if let Some(i) = self.sources.get(p) {
            return Some((*i, size));
        }
        let source = if l.kind == "pre_comp" {
            let i = self.sequence(p)?;
            Source {
                name: name_of(&view, p),
                kind: SourceKind::Sequence(i),
                size: Some(size),
                frame_rate: Some(self.out.timeline.sequences[i].frame_rate),
                duration: time(&view, "duration"),
                has_video: true,
                has_audio: self.has_sound(p, 0),
                ..Source::default()
            }
        } else {
            self.footage(&view, p)
        };
        let i = self.out.timeline.sources.len();
        if source.path.is_some() {
            self.out.footage.push((i, p.clone()));
        }
        self.out.timeline.sources.push(source);
        self.sources.insert(p.clone(), i);
        Some((i, size))
    }

    /// A file as a source.
    fn footage(&self, view: &PrimView<'_>, path: &PrimPath) -> Source {
        let video = on(view, "has_video", true);
        let duration = time(view, "duration");
        let alpha = view.value("alpha_mode").and_then(Of::as_str);
        Source {
            name: name_of(view, path),
            kind: if video && duration.is_none() {
                SourceKind::Still
            } else {
                SourceKind::Media
            },
            path: AssetFile::from_prim(view).map(|f| f.original),
            size: size_of(view).filter(|_| video),
            pixel_aspect: view.value("pixel_aspect").and_then(Of::as_f64),
            frame_rate: match view.value("frame_rate") {
                Some(Of::FrameRate(r)) => Some(*r),
                _ => None,
            },
            duration,
            has_video: video,
            has_audio: on(view, "has_audio", false),
            alpha: alpha.map(|a| a != "ignore"),
            ..Source::default()
        }
    }

    fn clip(&self, l: &Layer<'_>, source: usize, rate: FrameRate) -> Clip {
        let speed = 100.0 / l.stretch.abs();
        let (from, to) = (rate.snap(l.from), rate.snap(l.to).max(rate.snap(l.from)));
        let long = Time(((to - from).0 as f64 * speed).round() as i64);
        let first = l.at(from);
        let own = self
            .out
            .timeline
            .sources
            .get(source)
            .and_then(|s| s.frame_rate);
        let source_in = if l.stretch < 0.0 {
            // Its first frame is the last one of what it shows.
            first + own.unwrap_or(rate).frame_duration() - long
        } else {
            first
        };
        Clip {
            name: l.name.clone(),
            source: Some(source),
            start: from,
            end: to,
            source_in,
            source_out: source_in + long,
            speed,
            reverse: l.stretch < 0.0,
            markers: self.markers(&l.path, |t| t),
            ..Clip::default()
        }
    }

    /// A still has no time of its own: it, and the keys, start at 0.
    fn shift(&self, _l: &Layer<'_>, clip: &mut Clip) {
        let source = clip.source.and_then(|i| self.out.timeline.sources.get(i));
        if source.is_none_or(|s| s.kind != SourceKind::Still) {
            return;
        }
        let by = clip.source_in;
        crate::xmeml::each_param(clip, |p| {
            for k in &mut p.keys {
                k.time -= by;
            }
        });
        for m in &mut clip.markers {
            m.time -= by;
        }
        clip.source_out -= by;
        clip.source_in = Time::ZERO;
    }
}

const HIDDEN: &str = "switched off, and would have to be rendered: left out";

/// The start of `name`, `most` bytes at most.
fn start_of(name: &str, most: usize) -> &str {
    let ends = name.char_indices().map(|(i, c)| i + c.len_utf8());
    let end = ends.take_while(|end| *end <= most).last().unwrap_or(0);
    name[..end].trim_end()
}

fn vector(a: Option<&AttrSpec>) -> Option<[f64; 2]> {
    match a?.value.as_ref()? {
        Of::Vec3([x, y, _]) | Of::Vec2([x, y]) => Some([*x, *y]),
        _ => None,
    }
}

/// A key without an ease or a bend in its path.
fn is_straight(k: &bae_model::Keyframe) -> bool {
    let flat = |t: Option<[f64; 3]>| t.is_none_or(|t| t.iter().all(|v| v.abs() < 1e-6));
    k.interp_in != Interpolation::Bezier
        && k.interp_out != Interpolation::Bezier
        && flat(k.spatial_in)
        && flat(k.spatial_out)
}

/// `side`: which of its eases, for a value that has one for each side.
fn param(a: &AttrSpec, side: usize, value: &dyn Fn(&Of) -> Option<Value>) -> Param {
    let interp = |i: Interpolation| match i {
        Interpolation::Linear => Interp::Linear,
        Interpolation::Bezier => Interp::Bezier,
        Interpolation::Hold => Interp::Hold,
    };
    let ease = |all: &[bae_model::Ease], i: Interpolation| {
        if i != Interpolation::Bezier {
            return Ease::default();
        }
        let own = all.get(side).or(all.last()).copied().unwrap_or_default();
        Ease {
            speed: own.speed,
            influence: own.influence / 100.0,
        }
    };
    let tangent = |t: Option<[f64; 3]>| t.map_or([0.0; 2], |[x, y, _]| [x, y]);
    let key = |(t, k): (&Time, &bae_model::Keyframe)| {
        Some(Key {
            time: *t,
            value: value(&k.value)?,
            interp_in: interp(k.interp_in),
            interp_out: interp(k.interp_out),
            ease_in: ease(&k.ease_in, k.interp_in),
            ease_out: ease(&k.ease_out, k.interp_out),
            spatial_in: tangent(k.spatial_in),
            spatial_out: tangent(k.spatial_out),
            added: false,
        })
    };
    let keys: Vec<Key> = a.keyframes.iter().filter_map(key).collect();
    let first = keys.first().map(|k| k.value.clone());
    Param {
        value: first.or_else(|| value(a.value.as_ref()?)),
        keys: if keys.len() > 1 { keys } else { Vec::new() },
    }
}

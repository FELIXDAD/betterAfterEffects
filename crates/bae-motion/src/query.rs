//! Read-only helpers over the composed stage, shared by the motion commands and the
//! motion workspace UI (`bae-ui-motion`): comp settings, the layers of a comp, layer
//! timing, display names and the time base of keyframes.
//!
//! Nothing here writes to the stage.

use std::collections::HashSet;

use bae_anim::LayerTiming;
use bae_model::schema::attr_def;
use bae_model::{
    AttrSpec, FrameRate, PrimPath, PrimType, PrimView, SoloGroup, Stage, Time, TimeRange, Value,
};

/// Folder new comps go into when no parent is given (the convention used by
/// importers, fixtures and the agent guide: `/comps/<name>`).
pub const COMPS_FOLDER: &str = "/comps";
/// Folder for project items such as footage.
pub const ASSETS_FOLDER: &str = "/assets";
/// Folder for the solid items that solid and adjustment layers use (AE's "Solids").
pub const SOLIDS_FOLDER: &str = "/assets/solids";
/// Child folder of a comp holding its layers, topmost first.
pub const LAYERS: &str = "layers";
/// Child folder of a layer or shape group holding shape contents.
pub const CONTENTS: &str = "contents";
/// Child folder of a comp or layer holding its markers.
pub const MARKERS: &str = "markers";

/// The source interval used when adding footage to a composition. The end is exclusive.
pub fn footage_range(stage: &Stage, asset: &PrimPath, duration: Time) -> (Time, Time) {
    let view = stage.prim(asset);
    let mark = |attr| view.as_ref().and_then(|v| static_value(v, attr)?.as_time());
    let first = mark("footage:in").unwrap_or(Time::ZERO);
    let end = mark("footage:out").unwrap_or(duration).min(duration);
    if first >= Time::ZERO && first < end {
        (first, end)
    } else {
        (Time::ZERO, duration)
    }
}

/// The settings of a comp that the timeline and viewer need.
#[derive(Clone, Debug, PartialEq)]
pub struct CompInfo {
    pub path: PrimPath,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub pixel_aspect: f64,
    pub frame_rate: FrameRate,
    pub duration: Time,
    /// Work area in comp time, clamped to `[0, duration]`.
    pub work_area: TimeRange,
    pub bg_color: [f64; 4],
    /// Timecode of comp time 0 (AE "Start Timecode").
    pub display_start: Time,
}

impl CompInfo {
    /// The nearest frame at which the playhead can rest inside this composition.
    pub fn playhead_time(&self, time: Time) -> Time {
        let last = (self.duration - self.frame_duration()).max(Time::ZERO);
        self.frame_rate.snap(time.clamp(Time::ZERO, last))
    }

    /// Number of frames in the comp.
    pub fn frame_count(&self) -> i64 {
        self.frame_rate.time_to_frame(self.duration).max(1)
    }

    /// Snap a playhead or insertion point to a visible frame in this composition.
    pub fn snap_visible_time(&self, time: Time) -> Time {
        self.playhead_time(time)
    }

    /// Duration of one frame.
    pub fn frame_duration(&self) -> Time {
        self.frame_rate.frame_duration()
    }
}

/// Static value of `attr` on `view`, falling back to the schema default (for
/// `auto_orient`, that of the layer's kind).
/// Ignores keyframes (see [`attr_spec`] for animation).
pub fn static_value(view: &PrimView<'_>, attr: &str) -> Option<Value> {
    view.value(attr).cloned().or_else(|| {
        if attr == "auto_orient" && view.is_a(&PrimType::LAYER) {
            let orient = bae_model::schema::auto_orient(|a| view.value(a)?.as_str());
            return Some(Value::Enum(orient.to_owned()));
        }
        view.prim_type()
            .and_then(|t| attr_def(t, attr))
            .and_then(|d| d.default.to_value())
    })
}

/// The flag of `attr`'s Constrain Proportions chain (`<attr>_unlinked`, AE's
/// chain beside Scale and Size), when the prim has one.
pub fn chain_attr(stage: &Stage, path: &PrimPath, attr: &str) -> Option<String> {
    let flag = format!("{attr}_unlinked");
    let view = stage.prim(path)?;
    attr_def(view.prim_type()?, &flag).map(|_| flag)
}

/// Whether `attr` keeps its proportions (its chain is on, AE's default).
pub fn constrained(stage: &Stage, path: &PrimPath, attr: &str) -> bool {
    chain_attr(stage, path, attr).is_some_and(|flag| {
        stage
            .prim(path)
            .and_then(|v| static_value(&v, &flag))
            .and_then(|v| v.as_bool())
            != Some(true)
    })
}

/// The winning attribute opinion (value, keyframes, expression) of `attr`.
pub fn attr_spec<'a>(stage: &'a Stage, path: &PrimPath, attr: &str) -> Option<&'a AttrSpec> {
    stage.prim(path)?.attr(attr)
}

fn int(view: &PrimView<'_>, attr: &str, default: i64) -> i64 {
    match static_value(view, attr) {
        Some(Value::Int(v)) => v,
        Some(Value::Float(v)) => v as i64,
        _ => default,
    }
}

fn time(view: &PrimView<'_>, attr: &str) -> Option<Time> {
    static_value(view, attr).and_then(|v| v.as_time())
}

/// Display name: the `name` attribute, else the prim name.
pub fn display_name(view: &PrimView<'_>) -> String {
    match view.value("name") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => view.name().to_owned(),
    }
}

/// Display name of the prim at `path` (its path name when it does not exist).
pub fn display_name_of(stage: &Stage, path: &PrimPath) -> String {
    stage
        .prim(path)
        .map_or_else(|| path.name().to_owned(), |v| display_name(&v))
}

/// Comp settings, or `None` when `comp` is not a `Comp` prim.
pub fn comp_info(stage: &Stage, comp: &PrimPath) -> Option<CompInfo> {
    let view = stage.prim(comp)?;
    if !view.is_a(&PrimType::COMP) {
        return None;
    }
    let frame_rate = match static_value(&view, "frame_rate") {
        Some(Value::FrameRate(r)) if r.num > 0 && r.den > 0 => r,
        _ => FrameRate::FPS_30,
    };
    let duration = time(&view, "duration")
        .filter(|d| d.0 > 0)
        .unwrap_or(Time::from_seconds(10.0));
    let ws = time(&view, "work_area_start")
        .unwrap_or(Time::ZERO)
        .clamp(Time::ZERO, duration);
    let we = time(&view, "work_area_duration")
        .map_or(duration, |d| ws + d)
        .clamp(ws, duration);
    let bg_color = match static_value(&view, "bg_color") {
        Some(Value::Color(c)) => c,
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    let pixel_aspect = static_value(&view, "pixel_aspect")
        .and_then(|v| v.as_f64())
        .filter(|v| *v > 0.0)
        .unwrap_or(1.0);
    Some(CompInfo {
        path: comp.clone(),
        name: display_name(&view),
        width: int(&view, "width", 1920).clamp(1, 30_000) as u32,
        height: int(&view, "height", 1080).clamp(1, 30_000) as u32,
        pixel_aspect,
        frame_rate,
        duration,
        work_area: TimeRange::new(ws, we),
        bg_color,
        display_start: time(&view, "display_start_time").unwrap_or(Time::ZERO),
    })
}

/// Every comp on the stage, in traversal order.
pub fn comps(stage: &Stage) -> Vec<PrimPath> {
    stage.prims_of(&PrimType::COMP).to_vec()
}

/// The `layers` folder of a comp.
pub fn layers_folder(comp: &PrimPath) -> PrimPath {
    comp.child(LAYERS).expect("valid name")
}

/// Layers of a comp, topmost first (AE index 1 first).
pub fn comp_layers(stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
    stage.children_of_type(&layers_folder(comp), &PrimType::LAYER)
}

/// `comp` and every comp nested in it, at any depth, each once.
pub fn with_nested_comps(stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
    let mut all = vec![comp.clone()];
    let mut seen: HashSet<PrimPath> = all.iter().cloned().collect();
    let mut next = 0;
    while let Some(comp) = all.get(next) {
        next += 1;
        let layers = comp_layers(stage, comp);
        let nested = layers.iter().filter_map(|l| precomp_source(stage, l));
        let new: Vec<_> = nested.filter(|c| seen.insert(c.clone())).collect();
        all.extend(new);
    }
    all
}

/// Whether `layer` has a sound to switch on: its footage has one, or a layer
/// heard in the comp it shows.
pub fn has_sound(stage: &Stage, layer: &PrimPath) -> bool {
    // The comp it shows, else whether it has one.
    let of = |layer: &PrimPath| match layer_kind(stage, layer).as_deref() {
        Some("audio") => Err(true),
        Some("footage") => {
            let source = stage.prim(layer).and_then(|v| v.value("source"));
            let item = source.and_then(Value::as_prim_ref);
            let sound = item.and_then(|item| stage.prim(item)?.value("has_audio")?.as_bool());
            Err(sound == Some(true))
        }
        Some("pre_comp") => precomp_source(stage, layer).ok_or(false),
        Some("camera" | "light") => Err(false),
        // Any other with a Tone on it.
        _ => Err(crate::effect::effects_of(stage, layer).iter().any(|e| {
            let name = stage
                .prim(e)
                .and_then(|e| e.value("match_name")?.as_str().map(str::to_owned));
            name.as_deref() == Some("ADBE Aud Tone")
        })),
    };
    // (A comp may be in another many times.)
    let mut comps = match of(layer) {
        Ok(comp) => vec![comp],
        Err(sound) => return sound,
    };
    let mut seen: HashSet<PrimPath> = comps.iter().cloned().collect();
    while let Some(comp) = comps.pop() {
        for l in comp_layers(stage, &comp) {
            if !layer_switch(stage, &l, "audio_enabled", true) {
                continue;
            }
            match of(&l) {
                Err(true) => return true,
                Err(false) => {}
                Ok(comp) => {
                    if seen.insert(comp.clone()) {
                        comps.push(comp);
                    }
                }
            }
        }
    }
    false
}

/// The switch `attr` of `layer`, `default` where it was never set.
fn layer_switch(stage: &Stage, layer: &PrimPath, attr: &str, default: bool) -> bool {
    let value = stage.prim(layer).and_then(|v| static_value(&v, attr));
    value.and_then(|v| v.as_bool()).unwrap_or(default)
}

/// Whether anything of `layer` is on: its picture (a light's or camera's work)
/// or its sound. One that is all off cannot be soloed (AE 26.2.1).
pub fn is_on(stage: &Stage, layer: &PrimPath) -> bool {
    let picture = layer_kind(stage, layer).as_deref() != Some("audio");
    (picture && layer_switch(stage, layer, "enabled", true))
        || (layer_switch(stage, layer, "audio_enabled", true) && has_sound(stage, layer))
}

/// The groups of `comp`'s layers one is soloed in.
pub fn soloed_groups(stage: &Stage, comp: &PrimPath) -> HashSet<SoloGroup> {
    let layers = comp_layers(stage, comp).into_iter();
    layers
        .filter(|l| layer_switch(stage, l, "solo", false) && is_on(stage, l))
        .map(|l| solo_group(stage, &l))
        .collect()
}

/// The group the layer's solo switch counts in.
pub fn solo_group(stage: &Stage, layer: &PrimPath) -> SoloGroup {
    match layer_kind(stage, layer).as_deref() {
        Some("camera") => SoloGroup::Camera,
        Some("light") => SoloGroup::Light,
        Some("audio") => SoloGroup::Sound,
        _ => SoloGroup::Picture,
    }
}

/// The composition opened by double-clicking this pre-comp layer.
pub fn precomp_source(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(layer)?;
    if view.value("kind")?.as_str()? != "pre_comp" {
        return None;
    }
    let source = view.value("source")?.as_prim_ref()?;
    stage
        .prim(source)?
        .is_a(&PrimType::COMP)
        .then(|| source.clone())
}

/// The composition source of each pre-comp layer, in layer order, each
/// followed by the comps the layer shows in it instead of its own media
/// ([`bae_model::essential`]).
pub fn child_comps<'a>(stage: &'a Stage, comp: &PrimPath) -> impl Iterator<Item = PrimPath> + 'a {
    comp_layers(stage, comp).into_iter().flat_map(|layer| {
        let source = precomp_source(stage, &layer);
        // Only a pre-comp layer has a comp to show other media in.
        let replaced = match &source {
            Some(_) => bae_model::essential::replaced_media(stage, &layer),
            None => Vec::new(),
        };
        let comps = replaced.into_iter().map(|(_, item)| item);
        let is_comp = |item: &PrimPath| stage.prim(item).is_some_and(|v| v.is_a(&PrimType::COMP));
        source.into_iter().chain(comps.filter(is_comp))
    })
}

/// Whether using `source` inside `parent` would close a composition cycle.
pub fn would_nest_recursively(stage: &Stage, parent: &PrimPath, source: &PrimPath) -> bool {
    let mut stack = vec![source.clone()];
    let mut visited = std::collections::HashSet::new();
    while let Some(comp) = stack.pop() {
        if &comp == parent {
            return true;
        }
        if visited.insert(comp.clone()) {
            stack.extend(child_comps(stage, &comp));
        }
    }
    false
}

/// Whether `path` is a `Layer` prim.
pub fn is_layer(stage: &Stage, path: &PrimPath) -> bool {
    stage.prim(path).is_some_and(|v| v.is_a(&PrimType::LAYER))
}

/// Nearest ancestor-or-self of `path` of type `ty`.
pub fn ancestor_of_type(stage: &Stage, path: &PrimPath, ty: &PrimType) -> Option<PrimPath> {
    std::iter::once(path.clone())
        .chain(path.ancestors())
        .find(|p| !p.is_root() && stage.prim(p).is_some_and(|v| v.is_a(ty)))
}

/// The comp a layer (or anything below a comp) belongs to.
pub fn owning_comp(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    ancestor_of_type(stage, path, &PrimType::COMP)
}

/// The layer a prim belongs to (itself for a layer).
pub fn owning_layer(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    ancestor_of_type(stage, path, &PrimType::LAYER)
}

/// The layer's Lock switch is on (AE: it cannot be selected or edited until
/// unlocked).
pub fn is_locked(stage: &Stage, layer: &PrimPath) -> bool {
    stage
        .prim(layer)
        .and_then(|v| static_value(&v, "locked"))
        .and_then(|v| v.as_bool())
        == Some(true)
}

/// The locked layer `path` belongs to (itself, or the layer of a property,
/// shape or effect below it), if any.
pub fn locked_layer_of(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    owning_layer(stage, path).filter(|l| is_locked(stage, l))
}

/// A layer's placement in comp time. An unset out point is the comp's end.
pub fn layer_timing(stage: &Stage, layer: &PrimPath) -> LayerTiming {
    let Some(view) = stage.prim(layer) else {
        return LayerTiming::default();
    };
    let comp_end = owning_comp(stage, layer)
        .and_then(|c| comp_info(stage, &c))
        .map_or(Time::MAX, |c| c.duration);
    let stretch = static_value(&view, "stretch")
        .and_then(|v| v.as_f64())
        .unwrap_or(100.0);
    let timing = LayerTiming {
        start_time: time(&view, "start_time").unwrap_or(Time::ZERO),
        stretch,
        in_point: time(&view, "in_point").unwrap_or(Time::ZERO),
        out_point: time(&view, "out_point").unwrap_or(comp_end),
    };
    match bae_anim::assumed_end(&view) {
        Some(end) if !is_remapped(stage, layer) => timing.ending_at(end),
        _ => timing,
    }
}

/// Whether the layer's Time Remap is on.
pub fn is_remapped(stage: &Stage, layer: &PrimPath) -> bool {
    let view = stage.prim(layer);
    let on = view.and_then(|v| static_value(&v, "time_remap_enabled"));
    on.and_then(|v| v.as_bool()) == Some(true)
}

/// Duration of a layer's time-based source (a pre-comp, or footage with a duration),
/// in source time; None for stills, solids, text, shapes and other layers without one
/// (AE: they can be trimmed without limit and have no slip-edit bar).
pub fn source_duration(stage: &Stage, layer: &PrimPath) -> Option<Time> {
    let view = stage.prim(layer)?;
    let source = view
        .value("source")
        .and_then(|v| v.as_prim_ref())
        .cloned()?;
    let src = stage.prim(&source)?;
    if bae_model::asset::is_still(&src) {
        return None;
    }
    let d = match time(&src, "duration")? {
        d if src.is_a(&PrimType::ASSET) => bae_model::asset::item_duration(&src).unwrap_or(d),
        d => d,
    };
    (d > Time::ZERO).then_some(d)
}

/// What Time Remapping maps: [`source_duration`], or for a 3D model layer the
/// length of the animation it plays.
pub fn remap_duration(stage: &Stage, layer: &PrimPath) -> Option<Time> {
    source_duration(stage, layer).or_else(|| {
        let view = stage.prim(layer)?;
        let playing = view.value("model:clip")?.as_str()?;
        let source = view.value("source")?.as_prim_ref()?;
        let clips = bae_model::asset::model_clips(&stage.prim(source)?);
        let (_, seconds) = clips[bae_model::asset::model_clip(&clips, playing)?];
        (seconds > 0.0).then(|| Time::from_seconds(seconds))
    })
}

/// Comp-time span a layer's whole source covers (start, end), when it has one.
pub fn source_span(stage: &Stage, layer: &PrimPath) -> Option<(Time, Time)> {
    let d = source_duration(stage, layer)?;
    let t = layer_timing(stage, layer);
    let a = t.comp_time(Time::ZERO);
    let b = t.comp_time(d);
    Some((a.min(b), a.max(b)))
}

/// How keyframe times of the prim at `path` relate to comp time: the owning layer's
/// timing for layers and the prims below them (masks, effects, shape contents), the
/// identity for everything else (comp attributes are keyed in comp time).
pub fn key_timing(stage: &Stage, path: &PrimPath) -> LayerTiming {
    match owning_layer(stage, path) {
        Some(layer) => {
            let t = layer_timing(stage, &layer);
            LayerTiming {
                in_point: Time::MIN,
                out_point: Time::MAX,
                ..t
            }
        }
        None => LayerTiming::default(),
    }
}

/// Where the frame a layer showed at comp time `t` is after its placement
/// changed from `then` to `now`.
pub fn moved_time(t: Time, then: &LayerTiming, now: &LayerTiming) -> Time {
    let speed = now.stretch_percent() / then.stretch_percent();
    now.start_time + Time(((t - then.start_time).0 as f64 * speed).round() as i64)
}

/// Comp time → keyframe time of `path` (see [`key_timing`]).
pub fn to_key_time(stage: &Stage, path: &PrimPath, comp_time: Time) -> Time {
    key_timing(stage, path).layer_time(comp_time)
}

/// Keyframe time of `path` → comp time.
pub fn to_comp_time(stage: &Stage, path: &PrimPath, key_time: Time) -> Time {
    key_timing(stage, path).comp_time(key_time)
}

/// Layer kind token (`kind` attribute).
pub fn layer_kind(stage: &Stage, layer: &PrimPath) -> Option<String> {
    let view = stage.prim(layer)?;
    static_value(&view, "kind").and_then(|v| v.as_str().map(str::to_owned))
}

/// A prim name derived from a display name: characters other than letters, digits,
/// `_` and `-` become `_`; empty names become `item`. A default name in Chinese
/// gives the English default's segment ("矩形 1" → `Rectangle_1`,
/// [`crate::names::english_default`]), so paths do not depend on the UI
/// language.
pub fn sanitize_name(display: &str) -> String {
    let english = crate::names::english_default(display);
    let mut s: String = english
        .as_deref()
        .unwrap_or(display)
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    while s.starts_with('-') {
        s.remove(0);
    }
    if s.is_empty() { "item".to_owned() } else { s }
}

/// A name for a new child of `parent`, based on `base`, that no sublayer uses
/// yet (`base`, `base_2`, `base_3` …), nor anybody who edits the project at
/// the same time ([`Stage::name_tag`]).
pub fn unique_child_name(stage: &Stage, parent: &PrimPath, base: &str) -> String {
    free_child_name(stage, parent, &own_name(stage, base))
}

/// What [`unique_child_name`] starts from.
pub(crate) fn own_name(stage: &Stage, base: &str) -> String {
    let base = sanitize_name(base);
    match stage.name_tag() {
        Some(tag) => format!("{base}_{tag}"),
        None => base,
    }
}

/// [`unique_child_name`] for a prim that comes from elsewhere with its name.
pub(crate) fn free_child_name(stage: &Stage, parent: &PrimPath, base: &str) -> String {
    next_child_name(&sanitize_name(base), &mut 0, |name| {
        child_name_is_free(stage, parent, name)
    })
}

/// Whether no sublayer has a child `name` of `parent`.
pub(crate) fn child_name_is_free(stage: &Stage, parent: &PrimPath, name: &str) -> bool {
    !(parent.child(name))
        .is_ok_and(|p| stage.has_prim(&p) || stage.sublayers().any(|s| s.has_spec(&p)))
}

/// The first of `base`, `base_2`, `base_3` … after the `last` one given that is
/// `free`.
pub(crate) fn next_child_name(base: &str, last: &mut u32, free: impl Fn(&str) -> bool) -> String {
    loop {
        *last += 1;
        let name = match *last {
            1 => base.to_owned(),
            n => format!("{base}_{n}"),
        };
        if free(&name) {
            return name;
        }
    }
}

/// AE-style next default name: `"<base> N"` where N is one more than the highest
/// number already used by siblings named `"<base> n"` (e.g. "Shape Layer 3").
/// Commands use [`crate::names::next_numbered`].
pub fn next_numbered_name(stage: &Stage, parent: &PrimPath, base: &str) -> String {
    let max = stage
        .children(parent)
        .iter()
        .filter_map(|p| name_number(&display_name_of(stage, p), base))
        .max()
        .unwrap_or(0);
    format!("{base} {}", max + 1)
}

/// `n` of a name `"<base> n"`.
pub(crate) fn name_number(name: &str, base: &str) -> Option<u32> {
    name.strip_prefix(base)?.trim_start().parse().ok()
}

/// Number of interpolated dimensions of an attribute's values (used for per-dimension
/// ease arrays). Spatial properties (position, anchor point) and Orientation have one.
pub fn ease_dimensions(attr: &str, spec: &AttrSpec, value: &Value) -> usize {
    match bae_anim::schema::curve_kind(attr, spec) {
        bae_anim::CurveKind::Spatial | bae_anim::CurveKind::Turn => 1,
        bae_anim::CurveKind::PerDimension => value.dimensions().max(1),
    }
}

/// Value of an animated attribute at keyframe time `t` (no expressions), or the
/// static value / schema default when it has no keyframes.
pub fn sample_attr(stage: &Stage, path: &PrimPath, attr: &str, t: Time) -> Option<Value> {
    let view = stage.prim(path)?;
    match view.attr(attr) {
        Some(spec) if spec.is_animated() => {
            let curve = bae_anim::curve_of(&view, attr, spec)?;
            Some(curve.sample(t))
        }
        None if attr.starts_with(bae_model::essential::OVERRIDE_PREFIX) => {
            essential_default(stage, path, attr, t)
        }
        _ => static_value(&view, attr),
    }
}

/// A pre-comp layer's Essential Property without a value of its own: the
/// published property's value at layer time `t` (the pre-comp's time).
pub fn essential_default(stage: &Stage, layer: &PrimPath, attr: &str, t: Time) -> Option<Value> {
    let comp = bae_model::essential::layer_comp(stage, layer)?;
    let p = bae_model::essential::properties(stage, &comp)
        .into_iter()
        .find(|p| p.override_attr() == attr)?;
    sample_attr(stage, &p.target, &p.attr, to_key_time(stage, &p.target, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_name("Shape Layer 1"), "Shape_Layer_1");
        // A Chinese default name gives the English segment; other names stay.
        assert_eq!(sanitize_name("形状图层 1"), "Shape_Layer_1");
        assert_eq!(sanitize_name("标题 1"), "标题_1");
        assert_eq!(sanitize_name("--a.b"), "a_b");
        assert_eq!(sanitize_name("  "), "item");
    }
}

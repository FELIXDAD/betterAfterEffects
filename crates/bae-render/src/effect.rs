//! The effect interface of the render graph (built-in effects, workstream 07's
//! library and plugin effects from 19 all implement [`Effect`]).
//!
//! Parameter *definitions* live in `bae-model` ([`bae_model::EffectDef`], shared with
//! the UI and agents); this trait adds the GPU implementation. An effect declares
//! how it changes bounds and which input region it needs (ROI negotiation, the
//! equivalent of AE SmartFX pre-render), then encodes GPU work. Effects whose
//! definition says `thread_safe: false` are called one at a time.

use std::fmt;
use std::sync::Arc;

use bae_model::{EffectDef, FrameRate, PrimPath, Time, Value};
use rustc_hash::FxHashMap;

use crate::error::RenderError;
use crate::geom::IRect;
use crate::input::{RenderEffect, RenderMask};
use crate::request::RenderPurpose;
use crate::source::{EncodeContext, GpuImage};

/// Audio analysis and optional mask geometry supplied only for the two Generate effects.
pub const AUDIO_VISUAL_VALUES: u32 = u32::MAX;
pub const AUDIO_VISUAL_PATH: u32 = u32::MAX - 1;

/// A parameter lookup can borrow the evaluated values and shadow individual IDs.
/// A shadow with no value hides that ID from the target effect.
#[derive(Clone, Copy, Debug)]
pub struct EffectValues<'a> {
    source: &'a [(u32, Value)],
    changes: &'a [(u32, Option<Value>)],
}

impl<'a> EffectValues<'a> {
    /// Read the changed IDs first, then the borrowed source values.
    pub fn new(source: &'a [(u32, Value)], changes: &'a [(u32, Option<Value>)]) -> Self {
        Self { source, changes }
    }

    fn value(&self, id: u32) -> Option<&Value> {
        if let Some((_, value)) = self.changes.iter().find(|(n, _)| *n == id) {
            return value.as_ref();
        }
        self.source.iter().find(|(n, _)| *n == id).map(|(_, v)| v)
    }
}

/// A layer of the comp an effect's layer is in, as AE's layer queries see
/// it ([`Effect::uses_comp_layers`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SceneLayer {
    /// The `Layer` prim.
    pub path: PrimPath,
    /// Comp time of its time 0.
    pub start_time: Time,
    /// Its in point (comp time).
    pub in_point: Time,
    /// After its last frame (comp time).
    pub out_point: Time,
    /// Comp-time seconds per layer-time second.
    pub time_scale: f64,
    /// An adjustment layer.
    pub adjustment: bool,
    /// A 3D layer.
    pub three_d: bool,
    /// What it holds.
    pub kind: LayerKind,
    /// Layer pixels to comp pixels at the frame's time.
    pub world: glam::DMat4,
    /// Its effects in stack order: the prim and the effect ID.
    pub effects: Vec<(PrimPath, String)>,
    /// Its properties at the frame's time, for effects that read layers'
    /// properties ([`Effect::uses_comp_layers`]).
    pub properties: Vec<LayerProperty>,
    /// Its AE id (`Layer.id`), when it has one.
    pub ae_id: Option<u32>,
    /// Its blending mode.
    pub blend_mode: crate::BlendMode,
    /// Preserve Underlying Transparency.
    pub preserve_transparency: bool,
    /// Its track matte: the matte layer and the mode.
    pub track_matte: Option<(PrimPath, crate::TrackMatteMode)>,
    /// Video switch.
    pub visible: bool,
    /// Within its in and out points at the frame's time, and not left out
    /// by another layer's solo.
    pub active: bool,
    /// Its name, switches and source ([`crate::graph::CompFrames::layer_facts`]),
    /// for effects that ask ([`LayerDetail::Facts`]).
    pub facts: Option<Arc<LayerFacts>>,
    /// The keyframes of its own properties, and its markers, for effects that ask
    /// ([`LayerDetail::Keys`]).
    pub curves: Option<Arc<LayerCurves>>,
    /// What the comp it shows sounds like, for effects that listen
    /// ([`Effect::listens`]).
    pub comp_sound: Option<Arc<CompSound>>,
    /// Its prims and their properties, for effects that walk them
    /// ([`LayerDetail::Trees`]).
    pub tree: Option<Arc<TreeNode>>,
    /// A text layer's character contours in layer pixels, for effects that
    /// walk layers (AE's text outlines).
    pub text_outlines: Option<Arc<[bae_model::BezierPath]>>,
    /// A nested comp's own layers, for effects that walk layers.
    pub nested: Option<Arc<NestedScene>>,
    /// Its effects with what they are set to, in stack order, for effects that call the
    /// others on their layer ([`LayerDetail::Effects`]).
    pub given: Option<Arc<[GivenEffect]>>,
}

/// An effect of a layer as its own frame gets it.
#[derive(Clone, Debug, PartialEq)]
pub struct GivenEffect {
    /// Which it is, and its values at the frame's time.
    pub effect: crate::input::RenderEffect,
    /// Its controls' keyframes ([`EffectParams::parameter_keys`]).
    pub keys: Vec<ParameterKeys>,
}

/// How much of the comp's layers an effect reads ([`Effect::layer_detail`]):
/// each frame costs what it asks for of every layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerDetail {
    /// Where they are, and what they are drawn with.
    Placement,
    /// Their names, switches and sources too ([`SceneLayer::facts`]): AE
    /// plug-ins that ask AEGP's Layer suite.
    Facts,
    /// And the keyframes of their own properties and their markers
    /// ([`SceneLayer::curves`]): AE plug-ins that ask AEGP's Keyframe suite, or for a
    /// moving layer's place at another time.
    Keys,
    /// And their prims and properties ([`SceneLayer::tree`]), those of nested
    /// comps as well: AE plug-ins that walk them (the Dynamic Stream suite).
    Trees,
    /// And all their effects are set to ([`SceneLayer::given`]): AE plug-ins that call
    /// others on their layer (AEGP_EffectCallGeneric).
    Effects,
}

/// The comp a layer shows, for effects that walk into it.
#[derive(Clone, Debug, PartialEq)]
pub struct NestedScene {
    /// What it is.
    pub comp: Arc<CompFacts>,
    /// Its time then.
    pub time: Time,
    /// Its layers at that time.
    pub layers: Arc<[SceneLayer]>,
}

/// A prim of a layer (the layer itself at the root) as effects that walk
/// a layer's properties see it: its attributes at the frame's time, whether
/// each varies, and its child prims.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    /// `Layer`, `Mask`, `Effect`, `ShapeGroup` …
    pub prim_type: String,
    pub attrs: Vec<TreeAttr>,
    pub children: Vec<TreeNode>,
}

/// An attribute of a [`TreeNode`].
#[derive(Clone, Debug, PartialEq)]
pub struct TreeAttr {
    pub attr: String,
    pub value: Value,
    /// Keyframed or driven by an expression.
    pub animated: bool,
}

impl TreeNode {
    /// Hashes the tree (effect caches key on it).
    pub fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.prim_type.hash(h);
        for a in &self.attrs {
            (&a.attr, a.animated).hash(h);
            crate::input::hash_value(&a.value, h);
        }
        self.children.len().hash(h);
        for c in &self.children {
            c.hash_into(h);
        }
    }
}

/// What a layer is besides its pixels, for effects that look at other
/// layers (AE's Layer and Item suites): its name, switches and source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerFacts {
    pub name: String,
    /// The layer's kind (`solid`, `camera`, `light`, `null` …).
    pub kind: String,
    pub parent: Option<PrimPath>,
    /// Label colour, 0 none.
    pub label: i64,
    /// The video switch (the eye).
    pub enabled: bool,
    pub audio: bool,
    /// The effects switch (fx).
    pub effects: bool,
    pub solo: bool,
    pub shy: bool,
    pub locked: bool,
    pub motion_blur: bool,
    /// Collapse Transformations / Continuous Rasterization.
    pub collapse: bool,
    pub guide: bool,
    pub environment: bool,
    pub markers_locked: bool,
    pub hide_locked_masks: bool,
    pub time_remap: bool,
    /// A null object.
    pub null: bool,
    /// `off`, `frame_mix`, `pixel_motion`.
    pub frame_blending: String,
    /// `off`, `along_path`, `towards_point_of_interest`.
    pub auto_orient: String,
    /// `best`, `draft`, `wireframe`.
    pub quality: String,
    pub bicubic: bool,
    pub source: Option<SourceFacts>,
    /// Of a light its kind (`point`, `spot` …), and the layer an environment light shows.
    pub light: Option<(String, Option<PrimPath>)>,
}

impl LayerFacts {
    /// Hashes everything an effect sees of these facts (effect caches key
    /// on them).
    pub fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        (&self.name, &self.kind, &self.parent, self.label).hash(h);
        (
            self.enabled,
            self.audio,
            self.effects,
            self.solo,
            self.shy,
            self.locked,
            self.motion_blur,
            self.collapse,
        )
            .hash(h);
        (
            self.guide,
            self.environment,
            self.markers_locked,
            self.hide_locked_masks,
            self.time_remap,
            self.null,
        )
            .hash(h);
        (
            &self.frame_blending,
            &self.auto_orient,
            &self.quality,
            self.bicubic,
            &self.light,
        )
            .hash(h);
        if let Some(s) = &self.source {
            (&s.path, s.ae_id, s.kind, &s.name, s.size, s.duration).hash(h);
            (
                s.frame_rate,
                s.pixel_aspect.to_bits(),
                s.has_video,
                s.has_audio,
            )
                .hash(h);
            if let Some(sound) = &s.sound {
                sound.hash_into(h);
            }
        }
    }
}

/// A layer's source item: a comp, footage or a solid.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceFacts {
    pub path: PrimPath,
    /// Its AE item id.
    pub ae_id: u32,
    /// `comp`, `footage` or `solid`.
    pub kind: &'static str,
    pub name: String,
    pub size: [u32; 2],
    /// Zero for stills.
    pub duration: Time,
    pub frame_rate: FrameRate,
    pub pixel_aspect: f64,
    pub has_video: bool,
    pub has_audio: bool,
    /// What it sounds like, footage with sound.
    pub sound: Option<SourceSound>,
    /// Label colour, 0 none.
    pub label: i64,
    pub comment: String,
}

pub use crate::source_sound::{CompSound, SourceSound};

/// A marker of a comp or of a layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkerFacts {
    /// In the comp's time or the layer's.
    pub time: Time,
    pub duration: Time,
    pub comment: String,
    pub chapter: String,
    pub url: String,
    pub frame_target: String,
    pub cue_point_name: String,
    /// The cue point's parameters: name (as its attribute has it) and value.
    pub parameters: Vec<(String, String)>,
    /// Label colour, 0 none.
    pub label: i64,
    /// The cue point is an event, not a place to go to.
    pub event: bool,
    pub protected: bool,
}

/// The keyframes of a layer's own properties, and its markers, by layer time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerCurves {
    pub curves: Vec<LayerCurve>,
    pub markers: Vec<MarkerFacts>,
    /// Of all of it: effect caches key on it.
    pub(crate) hash: u64,
    /// What effects make of it ([`Self::made`]).
    pub(crate) made: Made,
}

/// What was made of something, as long as that is there.
#[derive(Default)]
pub(crate) struct Made(std::sync::OnceLock<Arc<dyn std::any::Any + Send + Sync>>);

impl std::fmt::Debug for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.get().is_some() {
            "made"
        } else {
            "not made"
        })
    }
}

impl Clone for Made {
    fn clone(&self) -> Self {
        Made(self.0.clone())
    }
}

impl PartialEq for Made {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl LayerCurves {
    /// A number for what is in it.
    pub fn hash(&self) -> u64 {
        self.hash
    }

    /// What `make` makes of it: made once, and gone with it. `None` when something else
    /// was made of it.
    pub fn made<T: Send + Sync + 'static>(&self, make: impl FnOnce() -> T) -> Option<Arc<T>> {
        let made = self.made.0.get_or_init(|| Arc::new(make()));
        made.clone().downcast().ok()
    }
}

/// A keyframed property of a layer, as [`LayerProperty::attr`] names it.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerCurve {
    pub attr: &'static str,
    pub keys: Vec<(Time, bae_model::Keyframe)>,
    /// Interpolated along a spatial path (`bae_anim::CurveKind::Spatial`).
    pub spatial: bool,
}

/// A layer property at the frame's time, before expressions (what AE's
/// layer streams read).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerProperty {
    /// The attribute (`transform:position`, `light:intensity` …).
    pub attr: &'static str,
    pub value: Value,
    /// It is keyframed or has an expression.
    pub animated: bool,
    /// It has an expression that is on.
    pub expression: Option<LayerExpression>,
}

/// The expression of a [`LayerProperty`].
#[derive(Clone, Debug, PartialEq)]
pub struct LayerExpression {
    pub source: Arc<str>,
    /// What it gives at the frame's time, for effects that ask ([`LayerDetail::Keys`]);
    /// nothing when it fails.
    pub value: Option<Value>,
}

/// Composition projection and lighting for effects with an internal 3D scene.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectScene {
    /// Layer plane to composition pixels (homogeneous coordinates).
    pub projection: glam::DMat3,
    /// First composition light, in layer units; RGB includes intensity.
    pub light: Option<([f64; 3], [f32; 3])>,
    /// Active composition camera for volumetric effects.
    pub camera: Option<crate::camera::Camera>,
    /// The default camera the composition keeps ([`crate::RenderComp::default_camera`]).
    pub default_camera: Option<crate::camera::Camera>,
    /// Composition size in pixels.
    pub size: [u32; 2],
    /// Layer placement used to map projected particles back to effect pixels.
    pub placement: glam::DAffine2,
    /// First enabled light whose scope includes this layer, in composition space.
    pub layer_light: Option<crate::light::Light>,
    /// The layer's plane in composition space (layer pixels to comp pixels).
    pub world: glam::DMat4,
    /// For an effect that shades with the comp's lights ([`Effect::scene_lights`]):
    /// the lights whose scope includes this layer, in composition space.
    pub lights: Vec<crate::light::Light>,
}

/// Nonnegative animated scalar in layer seconds. Each knot carries the integral
/// from zero, so a seek only searches authored curve intervals.
#[derive(Debug, Clone, Default)]
pub struct ScalarTrack {
    knots: Vec<ScalarKnot>,
}

#[derive(Debug, Clone, Copy)]
struct ScalarKnot {
    time: f64,
    value: f64,
    incoming: f64,
    area: f64,
    signed_area: f64,
    peak: f64,
    fingerprint: u64,
}

impl ScalarTrack {
    pub(crate) fn push(&mut self, time: Time, value: f64, incoming: f64) {
        use std::hash::{Hash, Hasher};
        let time = time.as_seconds();
        let area = self.knots.last().map_or(0., |p| {
            p.area + (time - p.time) * (p.value.max(0.) + incoming.max(0.)) * 0.5
        });
        let signed_area = self.knots.last().map_or(0., |p| {
            p.signed_area + (time - p.time) * (p.value + incoming) * 0.5
        });
        let peak = self
            .knots
            .last()
            .map_or(value.max(0.), |p| p.peak.max(value).max(incoming));
        let mut h = rustc_hash::FxHasher::default();
        (
            self.fingerprint(),
            time.to_bits(),
            value.to_bits(),
            incoming.to_bits(),
        )
            .hash(&mut h);
        self.knots.push(ScalarKnot {
            time,
            value,
            incoming,
            area,
            signed_area,
            peak,
            fingerprint: h.finish(),
        });
    }

    pub(crate) fn fingerprint(&self) -> u64 {
        self.knots.last().map_or(0, |last| last.fingerprint)
    }
    pub(crate) fn truncate_from(&mut self, time: Time) {
        // The expression VM rounds property reads to its subframe grid. When
        // the edited segment starts between samples, resample its left neighbor.
        let through = self.knots.partition_point(|k| k.time <= time.as_seconds());
        self.knots.truncate(through.saturating_sub(1));
    }
    /// Keeps the first `len` knots (samples recomputed after an edit).
    pub(crate) fn truncate_to(&mut self, len: usize) {
        self.knots.truncate(len);
    }
    pub(crate) fn len(&self) -> usize {
        self.knots.len()
    }

    /// Largest value reached up to t, independent of any later samples.
    pub fn maximum_through(&self, t: f64) -> f64 {
        let n = self.knots.partition_point(|k| k.time <= t);
        self.at(t)
            .0
            .max(n.checked_sub(1).map_or(0., |i| self.knots[i].peak))
    }

    /// Authored or sampled knot times strictly inside the interval.
    pub fn breaks(&self, start: f64, end: f64) -> impl Iterator<Item = f64> + '_ {
        let first = self.knots.partition_point(|k| k.time <= start);
        self.knots[first..]
            .iter()
            .take_while(move |k| k.time < end)
            .map(|k| k.time)
    }

    /// Left limit at a key. Hold interpolation can jump at the exact key.
    pub fn incoming(&self, t: f64) -> f64 {
        self.knots
            .binary_search_by(|k| k.time.total_cmp(&t))
            .map_or_else(|_| self.at(t).0, |i| self.knots[i].incoming.max(0.))
    }

    /// Value and cumulative integral at a nonnegative layer time.
    pub fn at(&self, t: f64) -> (f64, f64) {
        let i = self.knots.partition_point(|k| k.time <= t);
        let Some(a) = i.checked_sub(1).map(|i| self.knots[i]) else {
            return (0., 0.);
        };
        let dt = t - a.time;
        let start = a.value.max(0.);
        let end = self.knots.get(i).map_or(start, |b| {
            start + (b.incoming.max(0.) - start) * dt / (b.time - a.time)
        });
        (end, a.area + dt * (start + end) * 0.5)
    }

    /// Integral of the signed rate from zero (negative speeds run backwards).
    pub fn signed_integral(&self, t: f64) -> f64 {
        let i = self.knots.partition_point(|k| k.time <= t);
        let Some(a) = i.checked_sub(1).map(|i| self.knots[i]) else {
            return self.knots.first().map_or(0., |k| t * k.value);
        };
        let dt = t - a.time;
        let end = self.knots.get(i).map_or(a.value, |b| {
            a.value + (b.incoming - a.value) * dt / (b.time - a.time)
        });
        a.signed_area + dt * (a.value + end) * 0.5
    }
}

/// One evaluated set of controls in layer time.
#[derive(Clone, Debug)]
pub struct ParameterSample {
    /// Layer time of the sample.
    pub time: Time,
    /// Sampled controls. An omitted control keeps its current instance value.
    pub values: Vec<(u32, Value)>,
}

/// A control's keyframes and whether an expression drives it, for an effect
/// that tells plug-ins about them ([`Effect::parameter_keys`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterKeys {
    /// The control.
    pub id: u32,
    /// Its keyframes in time order.
    pub keys: Vec<ParameterKey>,
    /// Its keyframes interpolate along a spatial path
    /// ([`bae_anim::CurveKind::Spatial`]).
    pub spatial: bool,
    /// The expression that drives it, if one does.
    pub expression: Option<String>,
}

/// One keyframe of a control.
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterKey {
    /// Layer time.
    pub time: Time,
    /// Its value, interpolation, eases and spatial tangents: with the
    /// others, the control's value at every time (`bae_anim::Curve`).
    pub keyframe: bae_model::Keyframe,
}

impl ParameterKey {
    /// Its value holds until the next keyframe.
    pub fn hold(&self) -> bool {
        self.keyframe.interp_out == bae_model::Interpolation::Hold
    }
}

impl ParameterKeys {
    pub(crate) fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.id.hash(h);
        self.spatial.hash(h);
        self.expression.hash(h);
        let bits = |v: &[f64], h: &mut _| v.iter().for_each(|x| x.to_bits().hash(h));
        for k in &self.keys {
            let key = &k.keyframe;
            k.time.hash(h);
            crate::input::hash_value(&key.value, h);
            (key.interp_in, key.interp_out, key.flags).hash(h);
            for e in key.ease_in.iter().chain(&key.ease_out) {
                bits(&[e.speed, e.influence], h);
            }
            for t in [key.spatial_in, key.spatial_out] {
                t.is_some().hash(h);
                bits(&t.unwrap_or_default(), h);
            }
        }
    }
}

/// The comp an effect's layer is in, as AE's comp queries tell plug-ins
/// ([`Effect::uses_comp_layers`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CompFacts {
    /// The comp prim.
    pub path: PrimPath,
    /// Its AE item id (`Item.id`, AEGP's).
    pub ae_id: u32,
    pub name: String,
    pub size: [u32; 2],
    pub pixel_aspect: f64,
    pub frame_rate: FrameRate,
    pub duration: Time,
    /// Background colour (RGB).
    pub background: [f32; 3],
    /// Work area start and duration.
    pub work_area: [Time; 2],
    /// The time its first frame shows as.
    pub display_start: Time,
    /// Shutter angle and phase (degrees).
    pub shutter: [f64; 2],
    /// Enable Motion Blur (the comp switch).
    pub motion_blur: bool,
    pub motion_blur_samples: u32,
    pub motion_blur_adaptive_limit: u32,
    /// Enable Frame Blending (the comp switch).
    pub frame_blending: bool,
    pub draft_3d: bool,
    pub hide_shy_layers: bool,
    /// Preserve resolution when nested.
    pub preserve_resolution: bool,
    /// Preserve frame rate when nested or in the render queue.
    pub preserve_frame_rate: bool,
    /// Label colour, 0 none.
    pub label: i64,
    pub comment: String,
    /// The default camera it keeps, when it is not AE's own for its size.
    pub default_camera: Option<bae_anim::CameraState>,
    /// The file the project is in, once it was saved.
    pub project: Option<std::path::PathBuf>,
    /// Drop-frame timecode.
    pub drop_frame: bool,
    /// The project shows time in frames, not in timecode.
    pub in_frames: bool,
    pub markers: Vec<MarkerFacts>,
    /// The project's working space and its name, if it has one of three colours and a curve.
    pub working_space: Option<(String, bae_color::ColorSpace)>,
}

impl NestedScene {
    pub(crate) fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        self.comp.hash_into(h);
        std::hash::Hash::hash(&self.time, h);
    }
}

impl CompFacts {
    pub(crate) fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        // (Frames stay when the project is saved somewhere else.)
        let facts = CompFacts {
            project: None,
            ..self.clone()
        };
        format!("{facts:?}").hash(h);
    }
}

/// What a layer holds, as AE's layer object types tell plug-ins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerKind {
    /// Footage, a solid, a nested comp.
    #[default]
    Av,
    /// A text layer.
    Text,
    /// A shape layer.
    Shape,
    /// A 3D model or mesh.
    Model,
}

impl LayerKind {
    /// The corresponding model kind token for the effect coordinate rule.
    /// AV and model layers have no more specific kind at this point.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Av => "av",
            Self::Model => "model",
            Self::Text => "text",
            Self::Shape => "shape",
        }
    }

    /// The kind of a layer with `content`.
    pub fn of(content: &crate::input::LayerContent) -> Self {
        use crate::input::LayerContent;
        match content {
            LayerContent::Custom(c) if c.provider == crate::anim::TEXT_PROVIDER => LayerKind::Text,
            LayerContent::Custom(c) if c.provider == crate::anim::SHAPE_PROVIDER => {
                LayerKind::Shape
            }
            LayerContent::Model(_) | LayerContent::Mesh(_) => LayerKind::Model,
            _ => LayerKind::Av,
        }
    }
}

/// Evaluated parameters of one effect instance plus the frame context an
/// effect needs (the equivalents of AE's `PF_InData`), with typed accessors.
#[derive(Clone, Copy, Debug)]
pub struct EffectParams<'a> {
    /// The auxiliary source uses the output grid and covers just the requested
    /// region. Its image rect is a crop, not the size of the source layer.
    pub aligned_layer_roi: bool,
    /// The instance (prim, effect ID, values).
    pub effect: &'a RenderEffect,
    /// Values the implementation reads, after any effect alias translation.
    pub translated_values: Option<&'a EffectValues<'a>>,
    /// Prior values of animated controls requested by this effect.
    pub parameter_samples: &'a [ParameterSample],
    /// Cumulative scalar controls requested by the effect, in layer time.
    pub tracks: &'a [(u32, Arc<ScalarTrack>)],
    /// Composition scene requested by the effect.
    pub scene: Option<&'a EffectScene>,
    /// Layer time of the frame.
    pub time: Time,
    /// Time in the comp containing the layer.
    pub comp_time: Time,
    /// Comp time at the first visible frame of the effect's layer.
    pub layer_in: Time,
    /// Comp time after its last visible frame (the layer's out point).
    pub layer_out: Time,
    /// The effect's layer is an adjustment layer.
    pub layer_adjustment: bool,
    /// What the effect is asked for: what the comp shows of the layer and some of it
    /// around ([`Effect::beyond_seen`]), in the layer's pixels at the render scale; the
    /// layer need not reach that far. `None`: just what is needed of its output.
    pub asked: Option<IRect>,
    /// The layer's Quality switch is at Draft (or Wireframe).
    pub layer_draft: bool,
    /// How wide the layer's pixels are to their height (its source's; the
    /// comp's without one).
    pub layer_pixel_aspect: f64,
    /// How long the layer's source is, in layer time; zero: not known.
    pub layer_duration: Time,
    /// The effect's layer is 3D.
    pub layer_3d: bool,
    /// It gets one colour all over: a solid's, without masks or effects before it.
    pub layer_solid: bool,
    /// Every pixel it gets has an alpha of 1, as the layer's source and the
    /// effects before it promise ([`Effect::keeps_opaque`]). `false`: not known.
    pub input_opaque: bool,
    /// What all of its input covers, in the layer's pixels at the render scale: the image it
    /// gets may be a part of that ([`Effect::input_roi`], [`Effect::ink_in_room`]). `None`:
    /// not known.
    pub input_all: Option<IRect>,
    /// Where its input is transparent it has the colours the layer's masks hide, not
    /// multiplied with an alpha of 0 ([`Effect::takes_hidden_colors`]).
    pub hidden_colors: bool,
    /// Where its input was planned, in the same pixels: the image it gets may be less, and
    /// there is nothing around that. `None`: not known.
    pub input_rect: Option<IRect>,
    /// What the effect's layer holds.
    pub layer_kind: LayerKind,
    /// The background colour of the comp the layer is in (straight RGBA).
    pub comp_background: [f32; 4],
    /// Ordered, evaluated masks requested through [`Effect::path_dependencies`].
    pub mask_paths: &'a [RenderMask],
    /// The layers of the comp the effect's layer is in, top first; empty
    /// unless [`Effect::uses_comp_layers`].
    pub comp_layers: &'a [SceneLayer],
    /// The table [`Self::comp_layers`] are, for who works something out of it for all the
    /// effects that get the same one. `None`: they are of nobody else's.
    pub comp_table: Option<&'a Arc<[SceneLayer]>>,
    /// Evaluated parameters requested through [`Effect::parameter_sample_times`].
    pub history: &'a [(Time, RenderEffect)],
    /// What is otherwise than now at each [`Self::history`] time, for an effect with a scene
    /// ([`Effect::uses_scene`]); empty otherwise.
    pub history_at: &'a [AtTime],
    /// The comp at the times asked for ([`Effect::scene_times`]).
    pub moments: &'a [Moment],
    /// Some of [`Self::mask_paths`] may be otherwise at other times.
    pub masks_move: bool,
    /// The frame is not the rendered comp's own at its time: another one reads it, as an
    /// Echo after the effect does at earlier times.
    pub aside: bool,
    /// Comp times rendered next, in order (export, RAM preview), when the
    /// effect is in the rendered comp at its time: an effect may start on
    /// them now ([`crate::graph::CompFrames::next_times`]).
    pub ahead: &'a [Time],
    /// Comp-time seconds per layer-time second (AE time stretch).
    pub layer_time_scale: f64,
    /// Resolution scale (0.5 at half resolution): pixel-sized parameters such as a
    /// blur radius must be multiplied by it (AE `downsample_x/y`).
    pub scale: f64,
    /// Full-resolution effect coordinate space. For continuous 2D vectors
    /// filtered after placement this is the composition rectangle.
    pub layer_bounds: IRect,
    /// Comp frame rate.
    pub frame_rate: FrameRate,
    /// Duration of one comp frame (AE `time_step`; not yet rescaled for
    /// time-stretched layers).
    pub time_step: Time,
    /// The working space is linearized for blending (effects that mix colours
    /// should do so in linear light too).
    pub linear: bool,
    /// The project has no working space and AE's working gamma of 2.2 (that of
    /// older projects) in place of 2.4 (a new one's): the power effects take
    /// their colours to light with ([`Self::light_gamma`]).
    pub gamma_22: bool,
    /// The configuration of a project OCIO manages the colours of.
    pub ocio: Option<&'a bae_color::OcioProject>,
    /// Preview or final render.
    pub purpose: RenderPurpose,
    /// 32-bpc float project: values outside `[0, 1]` survive between effects.
    /// `false` (8 / 16 bpc, AE's default) means every effect's output is
    /// clamped like AE's integer buffers, and AE options such as Levels' "Off
    /// for 32 bpc Color" clip.
    pub float: bool,
    /// How the effect before wrote `input`.
    pub input: Store,
    /// The result is whole numbers in After Effects, 0 to 255 or 32768
    /// ([`Self::store`]): not between two effects it runs on the GPU.
    pub whole: bool,
    /// 16-bpc integer project (AE uses 32768 for white).
    pub sixteen_bpc: bool,
    /// Comp shutter angle in degrees (AE default 180).
    pub shutter_angle: f64,
    /// Comp shutter phase in degrees (AE default −90).
    pub shutter_phase: f64,
    /// The layer is motion blurred: its Motion Blur switch and the comp's
    /// Enable Motion Blur are both on.
    pub motion_blur: bool,
    /// Stable per effect instance (hash of the effect prim path): seeds random
    /// generators so noise does not change between frames or renders.
    pub seed: u64,
    /// Its controls' keyframes, for an effect that asks
    /// ([`Effect::parameter_keys`]); only animated controls are listed.
    pub parameter_keys: &'a [ParameterKeys],
    /// The document state the frame comes from (`Stage::revision`; 0 when
    /// not known), for an effect that asks ([`Effect::parameter_keys`]):
    /// the same state, the same inputs at every time.
    pub document: u64,
    /// Its comp, for an effect that looks at the comp
    /// ([`Effect::uses_comp_layers`]).
    pub comp: Option<&'a CompFacts>,
    /// How many pictures the size of its input an effect may ask for at once
    /// ([`Effect::layer_dependencies`]): they are all in GPU memory until it
    /// has drawn. An effect whose settings ask for more makes do with these
    /// and says so ([`effect_short`]).
    pub pictures: usize,
    /// For a transition: where it is.
    pub transition: Option<TransitionAt>,
    /// It draws in parts, and this is one of them ([`Effect::layers_at_once`]).
    pub part: Option<EffectPart<'a>>,
}

/// The comp at another time, as an effect sees it ([`EffectParams::history_at`]).
#[derive(Clone, Debug)]
pub struct AtTime {
    /// The layer's placement (its pixels to comp pixels).
    pub world: glam::DMat4,
    /// [`EffectParams::asked`].
    pub asked: Option<IRect>,
    /// [`EffectParams::comp_layers`], for a frame to start ahead of an effect that asks what
    /// they are ([`LayerDetail::Facts`]).
    pub layers: Option<Arc<[SceneLayer]>>,
    /// [`EffectParams::mask_paths`], for a frame to start ahead.
    pub masks: Vec<RenderMask>,
}

/// The comp at another time, for an effect that asks what is in it then
/// ([`Effect::scene_times`]).
#[derive(Clone, Debug)]
pub struct Moment {
    /// Comp time.
    pub time: Time,
    /// [`EffectParams::comp_layers`] then.
    pub layers: Arc<[SceneLayer]>,
    /// [`EffectParams::mask_paths`] then.
    pub masks: Vec<RenderMask>,
}

/// One of the parts an effect draws in ([`Effect::layers_at_once`]).
#[derive(Clone, Copy, Debug)]
pub struct EffectPart<'a> {
    /// Which, from 0.
    pub index: usize,
    /// Its result is the effect's.
    pub last: bool,
    /// What the part before drew.
    pub before: Option<&'a GpuImage>,
}

impl<'a> EffectParams<'a> {
    /// Parameters of `effect` with default frame context: time 0, full
    /// resolution, empty layer bounds, 30 fps, preview, 8 bpc, 180° / −90°
    /// shutter.
    pub fn new(effect: &'a RenderEffect) -> Self {
        use std::hash::{Hash, Hasher};
        let mut h = rustc_hash::FxHasher::default();
        effect.path.hash(&mut h);
        Self {
            effect,
            aligned_layer_roi: false,
            part: None,
            translated_values: None,
            parameter_samples: &[],
            tracks: &[],
            scene: None,
            time: Time::ZERO,
            comp_time: Time::ZERO,
            layer_in: Time::ZERO,
            layer_out: Time::MAX,
            layer_adjustment: false,
            asked: None,
            layer_draft: false,
            layer_pixel_aspect: 1.0,
            layer_duration: Time::ZERO,
            layer_3d: false,
            layer_solid: false,
            input_opaque: false,
            input_all: None,
            hidden_colors: false,
            input_rect: None,
            layer_kind: LayerKind::Av,
            comp_background: [0.0, 0.0, 0.0, 1.0],
            mask_paths: &[],
            comp_layers: &[],
            comp_table: None,
            history: &[],
            history_at: &[],
            moments: &[],
            masks_move: false,
            aside: false,
            ahead: &[],
            layer_time_scale: 1.0,
            scale: 1.0,
            layer_bounds: IRect::EMPTY,
            frame_rate: FrameRate::FPS_30,
            time_step: FrameRate::FPS_30.frame_duration(),
            linear: false,
            gamma_22: false,
            ocio: None,
            purpose: RenderPurpose::Preview,
            float: false,
            input: Store::Cut,
            whole: false,
            sixteen_bpc: false,
            shutter_angle: 180.0,
            shutter_phase: -90.0,
            motion_blur: false,
            seed: h.finish(),
            parameter_keys: &[],
            document: 0,
            comp: None,
            pictures: usize::MAX,
            transition: None,
        }
    }
}

/// How After Effects hands pictures from one effect to the next in 8 and 16
/// bpc, with GPU acceleration on (its default): effects on the GPU work with
/// floats and leave them to the next one there; everything else reads and
/// writes whole numbers from black to white, and so do layers, compositions
/// and adjustment layers after the last effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Range {
    /// After Effects runs it on the GPU: nothing is rounded between two of
    /// these.
    pub gpu: bool,
    /// Works with the values outside `[0, 1]` that the effect before left.
    pub takes: bool,
    /// Leaves such values to the next effect, where that one takes them.
    pub gives: bool,
}

/// How a shader writes an effect's result (`fx_stored` in WGSL).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Store {
    /// Cut off below black and above white.
    #[default]
    Cut = 0,
    /// As it is.
    All = 1,
    /// Cut off and rounded to 255 steps.
    Whole8 = 2,
    /// Cut off and rounded to 32768 steps.
    Whole16 = 3,
}

impl Store {
    pub(crate) fn of(float: bool, whole: bool, sixteen_bpc: bool) -> Self {
        match (float, whole, sixteen_bpc) {
            (true, ..) => Self::All,
            (_, false, _) => Self::Cut,
            (_, _, false) => Self::Whole8,
            (_, _, true) => Self::Whole16,
        }
    }

    /// Whether a picture written like this is one written as `how` too.
    pub fn is(self, how: Self) -> bool {
        match how {
            Self::All => true,
            Self::Cut => self != Self::All,
            Self::Whole8 | Self::Whole16 => self == how,
        }
    }
}

impl EffectParams<'_> {
    /// The power that takes the project's colours to light in AE's effects
    /// (Exposure's, measured in AE 26.2 at both working gammas).
    pub fn light_gamma(&self) -> f64 {
        match (self.linear, self.gamma_22) {
            (true, _) => 1.0,
            (_, true) => 2.2,
            _ => 2.4,
        }
    }

    /// How the result is written.
    pub fn store(&self) -> Store {
        Store::of(self.float, self.whole, self.sixteen_bpc)
    }

    /// How a step on the way to the result is written.
    pub fn step(&self) -> Store {
        match self.float {
            true => Store::All,
            false => Store::Cut,
        }
    }

    /// Raw value of parameter `id`.
    pub fn value(&self, id: u32) -> Option<&Value> {
        match self.translated_values {
            Some(values) => values.value(id),
            None => self.effect.param(id),
        }
    }

    /// A slider / angle value.
    pub fn float(&self, id: u32) -> Option<f64> {
        self.value(id).and_then(Value::as_f64)
    }

    /// A checkbox value.
    pub fn bool(&self, id: u32) -> Option<bool> {
        match self.value(id)? {
            Value::Bool(b) => Some(*b),
            Value::Int(i) => Some(*i != 0),
            _ => None,
        }
    }

    /// A popup value (1-based, as in AE).
    pub fn popup(&self, id: u32) -> Option<i64> {
        match self.value(id)? {
            Value::Int(i) => Some(*i),
            Value::Float(f) => Some(f.round() as i64),
            _ => None,
        }
    }

    /// A colour value (straight RGBA).
    pub fn color(&self, id: u32) -> Option<[f64; 4]> {
        match self.value(id)? {
            Value::Color(c) => Some(*c),
            _ => None,
        }
    }

    /// A 2D point value.
    pub fn point(&self, id: u32) -> Option<[f64; 2]> {
        match self.value(id)? {
            Value::Vec2(p) => Some(*p),
            Value::Vec3([x, y, _]) => Some([*x, *y]),
            _ => None,
        }
    }
}

/// A layer's pixels an effect reads (AE layer parameters; also the effect's
/// own layer before its effect stack). The image is in that layer's own
/// space: its transform, opacity, visibility and track matte do not apply.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerDependency {
    /// The layer (of the comp the effect's layer is in).
    pub layer: PrimPath,
    /// The comp time to sample it at (another time: previous / next frames).
    pub time: Time,
    /// How much of the layer: its source, with its masks, or with masks and
    /// effects (AE's Source / Masks / Effects & Masks).
    pub stage: LayerStage,
}

impl LayerDependency {
    /// The source of `layer` at comp time `time` (AE's default).
    pub fn source(layer: PrimPath, time: Time) -> Self {
        Self {
            layer,
            time,
            stage: LayerStage::Source,
        }
    }

    /// The picture a transition leads to: whoever draws one gives it with this
    /// ([`crate::EncodeContext::transition_other`]).
    pub fn comes() -> Self {
        Self::source(
            PrimPath::new("/transition/comes").expect("a path"),
            Time::ZERO,
        )
    }

    /// The layer with masks and the effects that precede `effect` in its stack.
    pub fn before_effect(layer: PrimPath, time: Time, effect: PrimPath) -> Self {
        Self {
            layer,
            time,
            stage: LayerStage::BeforeEffect {
                effect,
                native_motion_blur: true,
            },
        }
    }
}

/// What an effect does to the colours under transparent pixels. After Effects
/// keeps them (Linear Wipe takes a picture's alpha to nothing, Invert's Alpha
/// brings the picture back); images here are premultiplied, so the graph brings
/// them along where a later effect of the layer reveals them.
#[derive(Clone, Default)]
pub struct Transparency {
    /// What becomes of them.
    pub colors: Colors,
    /// It can make transparent pixels visible: what puts their colours under
    /// its input first, an effect that takes them from the image of its layer
    /// ([`EncodeContext::effect_input`] at its own path, which is the layer's).
    pub reveals: Option<std::sync::Arc<dyn Effect>>,
}

impl From<Colors> for Transparency {
    fn from(colors: Colors) -> Self {
        Self {
            colors,
            reveals: None,
        }
    }
}

/// [`Transparency::colors`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colors {
    /// Gone, or no longer where they were (a blur, a warp).
    #[default]
    Lost,
    /// As they were: only the alpha changes.
    Kept,
    /// Each changed as if it were visible (a colour correction).
    PerPixel,
}

/// Where a transition is between its two pictures ([`Effect::is_transition`]). Both are as
/// large as the frame, premultiplied, and have what is done to their clips: effects, motion,
/// opacity. The one that goes is the effect's input, transparent where there is none; the one
/// that comes is [`crate::EncodeContext::transition_other`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionAt {
    /// From 0, the picture that goes, to 1, the one that comes: evenly in time, by where the
    /// transition starts and ends and which way it runs. Premiere's first frame is at 0, its
    /// last a frame before 1. An effect with a curve of its own puts it on top.
    pub progress: f64,
    /// How much of it a frame is, less than nothing where it runs backwards: some of Premiere's
    /// count their frames.
    pub step: f64,
    /// Which of the two there are.
    pub sides: TransitionSides,
}

/// [`TransitionAt::sides`]: a transition at a cut has both, one at the end of a clip with
/// nothing after it, or that is to take in one side only, has one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransitionSides {
    #[default]
    Both,
    /// Only the one that goes.
    Goes,
    /// Only the one that comes.
    Comes,
}

/// How much of a referenced layer an effect reads (AE's layer popup).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerStage {
    /// The layer's source.
    #[default]
    Source,
    /// The source with the layer's masks.
    Masks,
    /// The source with masks and effects. A reference back to a layer whose
    /// effects are being resolved (A reads B, B reads A) uses `Masks` and
    /// warns.
    EffectsAndMasks,
    /// The same as AE renders a layer for a plug-in (AEGP's layer renders):
    /// text, shapes and other layers whose effects see them placed in the comp
    /// are, also without effects.
    Rendered,
    /// The prefix of the layer’s effect stack, stopping at this effect prim.
    BeforeEffect {
        /// Stop before this effect.
        effect: PrimPath,
        /// Include native motion blur when drawing nested compositions.
        native_motion_blur: bool,
    },
}

/// Selects masks of an effect's own layer (AE path parameters and All Masks).
/// Effects can request either rendered coverage or the evaluated paths.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MaskSelect {
    /// One mask (a `Mask` prim of the layer). Its coverage includes inversion,
    /// feather and expansion and ignores the mask mode.
    One(PrimPath),
    /// Every mask in layer order. A coverage request combines them as they
    /// cut the layer.
    All,
}

/// GPU implementation of an effect.
pub trait Effect: Send + Sync {
    /// The parameter definition (same object as in `bae_model::EffectRegistry`).
    fn def(&self) -> &EffectDef;

    /// What becomes of values outside black and white, and of fractions of a
    /// level, next to this effect in 8 and 16 bpc.
    fn range(&self) -> Range {
        Range::default()
    }

    /// Whether this effect contributes a render node. Parameter-only controls
    /// are registered so their definitions are available without encoding GPU work.
    fn renders_pixels(&self) -> bool {
        true
    }

    /// An alias that renders through another effect with translated parameters
    /// (obsolete AE identities). The planner calls this once per frame and plans
    /// the returned effect and instance in its place. Default: not an alias.
    fn resolve_alias(&self, _instance: &RenderEffect) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        None
    }

    /// [`Self::resolve_alias`] for an effect that also has to know what its controls
    /// do at other times (so that one part of a layer is not drawn by another effect
    /// than the rest): `keys` gives the keyframes and expressions of those of the
    /// controls it names that have any. Default: it does not.
    fn resolve_alias_by_keys(
        &self,
        instance: &RenderEffect,
        _keys: &mut dyn FnMut(&[u32]) -> Vec<ParameterKeys>,
    ) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        self.resolve_alias(instance)
    }

    /// This effect with the controls of `plugin`, an installed plug-in's effect, to draw
    /// it in the plug-in's place as far as [`Self::resolve_alias_by_keys`] of what is
    /// returned says. Default: it draws no plug-in's.
    fn stand_in(&self, _plugin: &EffectDef) -> Option<Arc<dyn Effect>> {
        None
    }

    /// Another number where the same settings make another picture than they did (an
    /// effect drawn another way): frames kept of that, also on disk, are not this
    /// one's. Default: 0.
    fn variant(&self) -> u64 {
        0
    }

    /// Output bounds for input bounds (layer pixels at the request scale).
    /// Default: unchanged. A blur grows them by its radius.
    fn output_bounds(&self, _params: &EffectParams<'_>, input: IRect) -> IRect {
        input
    }

    /// Input region needed to produce `output_roi`. Default: the same region.
    fn input_roi(&self, _params: &EffectParams<'_>, output_roi: IRect) -> IRect {
        output_roi
    }

    /// Part of the available input needed to produce the requested output.
    fn required_input(&self, params: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        self.input_roi(params, output).intersect(&available)
    }

    /// Requests the composition camera and first light for its internal scene.
    fn uses_scene(&self, _params: &EffectParams<'_>) -> bool {
        false
    }

    /// Reads the comp's layer list ([`EffectParams::comp_layers`]): AE
    /// plug-ins that look other layers up through AEGP.
    fn uses_comp_layers(&self) -> bool {
        false
    }

    /// How much it reads of the comp's layers. Only with
    /// [`Effect::uses_comp_layers`].
    fn layer_detail(&self) -> LayerDetail {
        LayerDetail::Placement
    }

    /// Comp times to say what the comp's layers and the masks are at, besides the frame's
    /// ([`EffectParams::moments`]). Only with [`Effect::uses_comp_layers`].
    fn scene_times(&self, _params: &EffectParams<'_>) -> Vec<Time> {
        Vec::new()
    }

    /// Reads what layers sound like ([`SceneLayer::comp_sound`]).
    fn listens(&self) -> bool {
        false
    }

    /// Shades with the comp's lights (AE Lights): its scene carries them
    /// ([`EffectScene::lights`]); only asked when [`Self::uses_scene`].
    fn scene_lights(&self, _params: &EffectParams<'_>) -> bool {
        false
    }

    /// A window of parameter values needed to simulate this frame.
    fn parameter_times(&self, _params: &EffectParams<'_>) -> Vec<Time> {
        Vec::new()
    }

    /// Whether it reads its controls' keyframes and the document state
    /// ([`EffectParams::parameter_keys`], [`EffectParams::document`]), as
    /// AE plug-ins can through the Param Utils suite. Default: no.
    fn parameter_keys(&self) -> bool {
        false
    }

    /// Whether it recognises what it reads by [`GpuImage::content_key`], which
    /// the images of a frame with it have then. Default: no.
    fn traces_inputs(&self) -> bool {
        false
    }

    /// Controls to sample at parameter_times. Empty selects all authored controls.
    fn parameter_ids(&self) -> &'static [u32] {
        &[]
    }

    /// Animated scalars for which the effect needs a random-access integral.
    fn integrated_parameters(&self) -> &'static [u32] {
        &[]
    }

    /// Can filter a tightly cropped, transformed vector raster. This only
    /// saves the transparent margins on shapes and text: all their effects
    /// run after placement, with composition-sized `layer_bounds`. Imported
    /// vector footage retains its opt-in placement when rasterized continuously.
    fn filters_transformed_vectors(&self, _instance: &RenderEffect) -> bool {
        false
    }

    /// Whether the effect repeats the pixels at its input's edges and draws
    /// nothing beyond: its input is then the layer's whole box, whatever its
    /// masks leave of it, or cropped as [`Self::ink_in_room`] says.
    fn repeats_edges(&self, _instance: &RenderEffect) -> bool {
        false
    }

    /// On an adjustment layer: whether it sees no more of what is below than it is asked for,
    /// which is where the layer and its masks are (or what the effect after it needs of that),
    /// and repeats the pixels at the edges of that. So AE's Gaussian Blur does with Repeat Edge
    /// Pixels; Fast Box Blur sees all of the comp all the same (measured in AE 26.2.1).
    fn sees_only_what_it_draws(&self, _instance: &RenderEffect) -> bool {
        false
    }

    /// Where the effect draws on a shape or text that covers only `ink` of
    /// the composition-sized surface its effects run on (`layer_bounds`), or
    /// `None` when it has to see all of that surface. `Some` promises the
    /// same pixels from an input cropped to `ink` as from the whole surface,
    /// nothing outside the returned bounds (which may go beyond its
    /// [`Self::output_bounds`] on the whole surface), and nothing at all for a
    /// surface without pixels. In render pixels, like those bounds.
    fn ink_output(&self, params: &EffectParams<'_>, ink: IRect) -> Option<IRect> {
        (self.filters_transformed_vectors(params.effect) && !self.repeats_edges(params.effect))
            .then(|| self.output_bounds(params, ink))
    }

    /// The effect goes by the colours of the layers it reads also where those are
    /// transparent: what puts those of a comp there ([`Transparency::reveals`]).
    fn sees_colors_under(&self) -> Option<Arc<dyn Effect>> {
        None
    }

    /// On a masked layer the effect draws where it does on a comp with that layer in it: all
    /// over the layer. `false`: only in the box of what the masks can leave. (An AE plug-in
    /// that asks for the colours under transparent pixels: AE 26.2.1 tells it of the layer
    /// as if there were no masks.)
    fn draws_beyond_masks(&self) -> bool {
        false
    }

    /// It takes the colours under transparent pixels, as an AE plug-in that asks for them:
    /// those a layer's masks hide are in its input where [`EffectParams::hidden_colors`]
    /// says so.
    fn takes_hidden_colors(&self) -> bool {
        false
    }

    /// [`Self::ink_output`] of an effect that goes by where its input ends, for one that
    /// covers `all` ([`EffectParams::input_all`]): it may be cropped to `ink` and a
    /// transparent texel around that, except where `all` ends.
    fn ink_in_room(&self, _params: &EffectParams<'_>, _ink: IRect, _all: IRect) -> Option<IRect> {
        None
    }

    /// Where the effect draws when its input has something only in `ink`, for one that has to
    /// see what is around that all the same (colours under transparent pixels, how far it is
    /// to the edges): its input is not cropped to `ink`. `None`: maybe everywhere.
    fn draws_within(&self, _params: &EffectParams<'_>, _ink: IRect) -> Option<IRect> {
        None
    }

    /// On a shape or text the effect gets where that has pixels and nothing around it,
    /// whatever its picture is then: an AE plug-in, as in AE. ([`Self::ink_output`] is
    /// for those whose picture is the same either way.)
    fn gets_only_ink(&self) -> bool {
        false
    }

    /// Asked for a part of its picture, it draws the same to the last bit as that part of
    /// the whole: only what shows of it is drawn then (behind a track matte).
    fn same_in_parts(&self) -> bool {
        false
    }

    /// Not [`Self::same_in_parts`], but as good as: a part of its picture and that part of
    /// the whole are rounded otherwise, by an eighth of a level of 8 bits at most.
    fn near_in_parts(&self) -> bool {
        false
    }

    /// What differs by a hair in its input may differ by more in its picture, but does not
    /// jump: more contrast, a glow; not a threshold.
    fn is_smooth(&self) -> bool {
        self.is_gentle()
    }

    /// What differs by a hair in its input differs by no more in its picture: a blur, a
    /// tint; not a threshold, nor more contrast. A layer it is made of may be read between
    /// its texels from a part of its picture then, which rounds a little otherwise.
    fn is_gentle(&self) -> bool {
        false
    }

    /// Whether drawing this effect needs the whole output surface at once.
    fn full_surface(&self) -> bool {
        false
    }

    /// How much more than the comp shows of its layer the effect is asked to
    /// draw, on each side, as a part of the comp's size: for an effect whose
    /// picture depends on what of the layer it is asked for.
    fn beyond_seen(&self) -> f64 {
        0.0
    }

    /// Whether the output changes with time by itself, beyond its evaluated
    /// parameters, its input and the layers it reads (noise that evolves on
    /// its own, a seed that changes every frame, a wave that travels, a
    /// simulation, a picture taken at another time). The others are drawn
    /// once and their picture reused at every time their parameters and
    /// inputs stay the same (the layered preview cache): animated parameters
    /// and moving inputs already change what they are keyed by. Effect types
    /// that read the time themselves must say so. Default: they do not.
    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        false
    }

    /// [`Self::varies_with_time`] of this very frame, asked after its
    /// [`Self::output_bounds`], and what else its picture is kept under: a number that
    /// changes when the picture does for a reason BAE does not know of.
    fn kept_by(&self, params: &EffectParams<'_>) -> (bool, u64) {
        (self.varies_with_time(params), 0)
    }

    /// Other layers this instance reads (scheduled before it). Default: none.
    fn layer_dependencies(&self, _params: &EffectParams<'_>) -> Vec<LayerDependency> {
        Vec::new()
    }

    /// How many of its [`Self::layer_dependencies`] it draws with at a time. With more
    /// of them it draws in parts, one after the other: each has that many, in their
    /// order, and what the part before drew ([`EffectParams::part`]), so that no more
    /// than these are in GPU memory at once. `None`: with all at once.
    fn layers_at_once(&self, _params: &EffectParams<'_>) -> Option<usize> {
        None
    }

    /// Frames of [`EffectParams::ahead`] it starts on while it renders this one:
    /// each time, and the layer before the effect then. It finds the layer in
    /// the context and its parameters in [`EffectParams::history`]. This frame's
    /// picture does not depend on them: one that is there already is used again
    /// at the next times (a layer that stands still), and nothing is started.
    fn starts_ahead(&self, _params: &EffectParams<'_>) -> Vec<(Time, LayerDependency)> {
        Vec::new()
    }

    /// Can a single equal-sized layer source be sampled at the output pixel
    /// centers, without a halo? See [`EffectParams::aligned_layer_roi`].
    fn accepts_aligned_layer_roi(&self) -> bool {
        false
    }

    /// Masks of its own layer this instance reads. Default: none.
    fn mask_dependencies(&self, _params: &EffectParams<'_>) -> Vec<MaskSelect> {
        Vec::new()
    }

    /// Raw, evaluated mask geometry, in layer order and without rasterization.
    fn path_dependencies(&self, _params: &EffectParams<'_>) -> Option<MaskSelect> {
        None
    }

    /// Comp times to sample the parameters of this same effect, without rendering
    /// layer pixels. Available in `EffectParams::history` during rendering.
    fn parameter_sample_times(&self, _params: &EffectParams<'_>) -> Vec<Time> {
        Vec::new()
    }

    /// Whether this instance, given `input` (its rect, scale and alpha: its
    /// pixels are not drawn yet), looks at the pixels only through a
    /// premultiplied copy that reads an image where it sits in a shared
    /// texture ([`GpuImage::origin`], as `bae_effects`' `premultiplied`
    /// does), or hands `input` back unchanged. The executor then gives it a
    /// moving vector layer's raster where it sits in the frame's atlas
    /// ([`GpuImage::part`]) instead of copying it out first. Default: no.
    fn premultiplies_input(&self, _params: &EffectParams<'_>, _input: &GpuImage) -> bool {
        false
    }

    /// Leaves the alpha of an opaque picture at 1 where the picture is, with the
    /// settings of `instance`: nothing under such a layer shows there. (It can
    /// draw a shadow around it, and one before it can have.) Default: not promised.
    fn keeps_opaque(&self, _instance: &RenderEffect) -> bool {
        false
    }

    /// It leads from one picture to another ([`EffectParams::transition`]): a transition
    /// between two clips, not an effect for one.
    fn is_transition(&self) -> bool {
        false
    }

    /// What it does to the colours under transparent pixels. Default: they are
    /// lost, and it reveals none.
    fn transparency(&self, _params: &EffectParams<'_>) -> Transparency {
        Transparency::default()
    }

    /// The effect is in the comp a viewer shows: get ready to render it in
    /// the background (an AE plug-in starts its helper process), so its
    /// first frame does not wait for that. Returns at once and may do
    /// nothing. Default: nothing to get ready.
    fn prepare(&self) {}

    /// Whether rendering it can wait on another process for as long as
    /// that works on the frame (an AE plug-in in its runner): viewers then
    /// never render it on the UI thread. Default: no.
    fn may_wait(&self) -> bool {
        false
    }

    /// Encodes the effect: reads `input`, returns an image covering at least
    /// `output_roi` (usually allocated with [`EncodeContext::allocate`]).
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError>;
}

impl fmt::Debug for dyn Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Effect")
            .field("match_name", &self.def().match_name)
            .finish_non_exhaustive()
    }
}

/// Whether the frame a thread renders is still wanted
/// ([`with_frame_wanted`]).
pub type FrameWanted = std::sync::Arc<dyn Fn() -> bool + Send + Sync>;

thread_local! {
    static FRAME_WANTED: std::cell::RefCell<Option<FrameWanted>> = const { std::cell::RefCell::new(None) };
}

/// Runs `render` with `wanted` telling whether its frame is still wanted (a
/// preview's frame stops being wanted when the parameters, the time or the
/// comp change, or playback stops). An effect that waits on another process
/// ([`Effect::may_wait`]) may give a frame nobody wants up
/// ([`frame_wanted`]); without it (an export) every frame is waited for.
pub fn with_frame_wanted<T>(wanted: FrameWanted, render: impl FnOnce() -> T) -> T {
    let before = FRAME_WANTED.with(|w| w.replace(Some(wanted)));
    let out = render();
    FRAME_WANTED.with(|w| *w.borrow_mut() = before);
    out
}

/// The test of whether the frame this thread renders is still wanted, while
/// [`with_frame_wanted`] runs.
pub fn frame_wanted() -> Option<FrameWanted> {
    FRAME_WANTED.with(|w| w.borrow().clone())
}

/// Counts the times an effect let go of what [`Effect::prepare`] got ready
/// (an AE plug-in's runner stopped after it went unused): a viewer the
/// user comes back to prepares its comp's effects again when it changed.
static READINESS_LOST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// An effect let go of what [`Effect::prepare`] got ready.
pub fn readiness_lost() {
    READINESS_LOST.fetch_add(1, std::sync::atomic::Ordering::Release);
}

/// How many times effects let go of what [`Effect::prepare`] got ready.
pub fn readiness_generation() -> u64 {
    READINESS_LOST.load(std::sync::atomic::Ordering::Acquire)
}

/// The effects that look at layers of their comp that none of their parameters names (AE
/// plug-ins, through AEGP), by registered name.
static LOOK_AROUND: std::sync::RwLock<std::collections::BTreeSet<String>> =
    std::sync::RwLock::new(std::collections::BTreeSet::new());
/// How many were found while frames were made ([`looks_around_from_now`]).
static FOUND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The effect `match_name` looks at other layers: frames of comps it is in leave nothing of
/// them out ([`bae_anim::OnlySeen`]). To be said before the effect is there for frames.
pub fn known_to_look_around(match_name: &str) -> bool {
    let name = bae_model::effect::registered_name(match_name).to_owned();
    let mut all = LOOK_AROUND.write().unwrap_or_else(|e| e.into_inner());
    all.insert(name)
}

/// As [`known_to_look_around`], for one that is there already and does it for the first time.
pub fn looks_around_from_now(match_name: &str) {
    if !looks_around(match_name) && known_to_look_around(match_name) {
        FOUND.fetch_add(1, std::sync::atomic::Ordering::Release);
    }
}

/// Whether it is known that the effect `match_name` looks at other layers.
pub fn looks_around(match_name: &str) -> bool {
    let all = LOOK_AROUND.read().unwrap_or_else(|e| e.into_inner());
    !all.is_empty() && all.contains(bae_model::effect::registered_name(match_name))
}

/// How many effects were found to look at other layers. Frames made while there were fewer do
/// not know all that they depend on.
pub fn lookers_found() -> u64 {
    FOUND.load(std::sync::atomic::Ordering::Acquire)
}

/// What frames leave out that are made to be looked at: what nobody sees in them. `solo`: what
/// only another layer's solo hides, too.
pub fn only_seen(solo: bool) -> bae_anim::OnlySeen {
    let known = || LOOK_AROUND.read().unwrap_or_else(|e| e.into_inner()).len();
    bae_anim::OnlySeen {
        solo,
        looks_around,
        known,
    }
}

/// An effect that could not render a frame and handed its input on
/// instead (an AE plug-in that failed or crashed): the frame shows the
/// layer without it ([`effect_failed`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EffectFailure {
    /// The effect's name.
    pub effect: String,
    /// What went wrong.
    pub message: String,
}

/// More failures than this in one frame are dropped (the same effect
/// failing again adds nothing).
const MAX_FAILURES: usize = 64;

thread_local! {
    static FAILURES: std::cell::RefCell<Vec<EffectFailure>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Effect `effect` could not render the frame this thread renders and
/// handed its input on (`message`: why): the renderer reports it with the
/// frame ([`crate::RenderedFrame::effect_failures`]), so an export says
/// which frames miss the effect instead of passing them as rendered.
pub fn effect_failed(effect: &str, message: &str) {
    FAILURES.with(|f| {
        let mut f = f.borrow_mut();
        let failure = EffectFailure {
            effect: effect.to_owned(),
            message: message.to_owned(),
        };
        if f.len() < MAX_FAILURES && !f.contains(&failure) {
            f.push(failure);
        }
    });
}

/// Effects shown without, [`no_pipeline`].
static WITHOUT: std::sync::Mutex<std::collections::BTreeSet<PrimPath>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
/// Whether there may be any: the lock is not worth taking for every effect drawn.
static ANY_WITHOUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The graphics driver took no shader of `effect`, `name`: the frame this thread
/// renders shows the layer without it ([`effect_failed`]), and so will every other with
/// settings that need this shader.
pub(crate) fn no_pipeline(effect: &PrimPath, name: &str, why: &str) {
    let mut without = WITHOUT.lock().unwrap_or_else(|e| e.into_inner());
    if without.insert(effect.clone()) {
        tracing::error!("{effect} is left out, its shader failed: {why}");
    }
    ANY_WITHOUT.store(true, std::sync::atomic::Ordering::Release);
    drop(without);
    effect_failed(name, why);
}

/// `effect` was drawn: with other settings its shader is another one.
pub(crate) fn drew(effect: &PrimPath) {
    if ANY_WITHOUT.load(std::sync::atomic::Ordering::Acquire) {
        let mut without = WITHOUT.lock().unwrap_or_else(|e| e.into_inner());
        without.remove(effect);
        ANY_WITHOUT.store(!without.is_empty(), std::sync::atomic::Ordering::Release);
    }
}

/// Whether the graphics driver took no shader of `effect` when it last rendered.
pub fn without_pipeline(effect: &PrimPath) -> bool {
    let without = WITHOUT.lock().unwrap_or_else(|e| e.into_inner());
    without.contains(effect)
}

/// The failures [`effect_failed`] noted on this thread since the last call.
pub fn take_effect_failures() -> Vec<EffectFailure> {
    FAILURES.with(|f| std::mem::take(&mut *f.borrow_mut()))
}

/// An effect that drew a frame with fewer pictures than its settings ask
/// for, as GPU memory has no room for more ([`effect_short`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectShortage {
    /// The effect.
    pub path: PrimPath,
    /// Its name.
    pub name: String,
    /// Pictures it drew with.
    pub used: usize,
    /// Pictures its settings ask for.
    pub asked: usize,
}

thread_local! {
    static SHORTAGES: std::cell::RefCell<Vec<EffectShortage>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// [`pictures_used`].
static USED: std::sync::Mutex<std::collections::BTreeMap<PrimPath, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The effect of `p`, `name`, draws the frame this thread renders with
/// `used` of the `asked` pictures its settings ask for
/// ([`EffectParams::pictures`]). An effect that may run short says it at
/// every frame: that it was not short ends the warning in Effect Controls.
pub fn effect_short(p: &EffectParams<'_>, name: &str, used: usize, asked: usize) {
    let mut last = USED.lock().unwrap_or_else(|e| e.into_inner());
    if used >= asked {
        last.remove(&p.effect.path);
        return;
    }
    last.insert(p.effect.path.clone(), used);
    SHORTAGES.with(|s| {
        s.borrow_mut().push(EffectShortage {
            path: p.effect.path.clone(),
            name: name.to_owned(),
            used,
            asked,
        });
    });
}

/// The shortages [`effect_short`] noted on this thread since the last call.
pub fn take_effect_shortages() -> Vec<EffectShortage> {
    SHORTAGES.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

/// The pictures `effect` made do with when it last rendered; `None` when it
/// had all it asked for.
pub fn pictures_used(effect: &PrimPath) -> Option<usize> {
    let last = USED.lock().unwrap_or_else(|e| e.into_inner());
    last.get(effect).copied()
}

/// [`most_drawn`].
static CROWDED: std::sync::Mutex<std::collections::BTreeMap<PrimPath, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The effect of `p` draws `most` things (particles, hairs) at once and no more; its settings
/// ask for `asked` in this frame. An effect that may leave some out says it at every frame:
/// that there was room for all ends the warning in Effect Controls.
pub fn draws_at_most(p: &EffectParams<'_>, most: u64, asked: u64) {
    let mut last = CROWDED.lock().unwrap_or_else(|e| e.into_inner());
    if asked > most {
        last.insert(p.effect.path.clone(), most);
    } else {
        last.remove(&p.effect.path);
    }
}

/// How many things `effect` drew when it last rendered, if it had to leave some out.
pub fn most_drawn(effect: &PrimPath) -> Option<u64> {
    let last = CROWDED.lock().unwrap_or_else(|e| e.into_inner());
    last.get(effect).copied()
}

/// How many pictures of `bytes` an effect may ask for at once: a quarter of
/// the GPU memory BAE may use, at least one.
pub(crate) fn pictures_that_fit(bytes: u64) -> usize {
    usize::try_from(pictures_room() / bytes.max(1)).map_or(usize::MAX, |n| n.max(1))
}

/// The GPU's own memory, not what the system would give now: that changes
/// with what else runs, and every frame of a render has to look the same.
fn pictures_room() -> u64 {
    const UNKNOWN: u64 = 1 << 30;
    #[cfg(feature = "media")]
    {
        static TOTAL: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        let total = TOTAL.get().copied().or_else(|| {
            let memory = bae_media::memory::gpu_memory()?;
            Some(*TOTAL.get_or_init(|| memory.total))
        });
        total.map_or(UNKNOWN, |total| {
            total / 400 * u64::from(bae_media::memory::max_percent())
        })
    }
    #[cfg(not(feature = "media"))]
    UNKNOWN
}

/// The memory of the machine's largest graphics card, where the system tells.
pub fn graphics_card_total() -> Option<u64> {
    #[cfg(feature = "media")]
    {
        static TOTAL: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
        *TOTAL.get_or_init(bae_media::memory::graphics_card_total)
    }
    #[cfg(not(feature = "media"))]
    None
}

/// The id of effect `match_name` in the app registries
/// (`Registry<bae_model::EffectDef>`, `Registry<dyn Effect>`): registry ids
/// have no whitespace, AE matchNames do (`ADBE Gaussian Blur 2`), so
/// whitespace becomes `%20` and `%` becomes `%25`. Names without either
/// (plugin effects, `<plugin-id>/<effect>`) are their own id. A longer name than AE
/// has room for is found by what AE knows it by ([`bae_model::effect::registered_name`]).
pub fn registry_id(match_name: &str) -> std::borrow::Cow<'_, str> {
    let match_name = bae_model::effect::registered_name(match_name);
    if !match_name.contains(|c: char| c == '%' || c.is_whitespace()) {
        return std::borrow::Cow::Borrowed(match_name);
    }
    let mut out = String::with_capacity(match_name.len() + 8);
    for c in match_name.chars() {
        match c {
            '%' => out.push_str("%25"),
            c if c.is_whitespace() => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            c => out.push(c),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// The id of the transition `match_name` in the app's `Registry<dyn Effect>`: an effect can be
/// called the same.
pub fn transition_id(match_name: &str) -> String {
    format!("transition/{}", registry_id(match_name))
}

/// Implementation-only registry entry for the two-frame Pixel Motion interpolator.
pub const FRAME_INTERPOLATOR_ID: &str = "bae.render/frame-interpolator";

/// Registry id of what BAE draws for Plugin Everything's Deep Glow and Deep Glow 2
/// where one is installed ([`Effect::stand_in`]); not an effect of its own.
pub const DEEP_GLOW_ID: &str = "bae.effects/deep-glow";

/// The same for LaForge's Crates Long Shadow.
pub const LONG_SHADOW_ID: &str = "bae.effects/long-shadow";

/// Effect implementations by effect ID (match name).
#[derive(Default)]
pub struct EffectLibrary {
    effects: FxHashMap<String, Arc<dyn Effect>>,
    /// [`Effect::is_transition`]: by name too, but an effect can be called the same.
    transitions: FxHashMap<String, Arc<dyn Effect>>,
    /// Frame interpolation for Pixel Motion frame blending (not a listed
    /// effect): params 1 = phase 0–1, 2 = the next frame's comp time (flicks,
    /// read through [`LayerDependency::source`] of the layer).
    interpolator: Option<Arc<dyn Effect>>,
    /// Generation of the app registry last synced from ([`Self::sync`]).
    synced: Option<u64>,
}

impl EffectLibrary {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers (or replaces) an implementation; returns the previous one.
    pub fn register(&mut self, effect: Arc<dyn Effect>) -> Option<Arc<dyn Effect>> {
        let name = bae_model::effect::registered_name(&effect.def().match_name).to_owned();
        match effect.is_transition() {
            true => self.transitions.insert(name, effect),
            false => self.effects.insert(name, effect),
        }
    }

    /// Removes an implementation.
    pub fn unregister(&mut self, match_name: &str) -> Option<Arc<dyn Effect>> {
        self.effects
            .remove(bae_model::effect::registered_name(match_name))
    }

    /// Sets the frame interpolator for a manually built library.
    pub fn set_frame_interpolator(&mut self, effect: Arc<dyn Effect>) {
        self.interpolator = Some(effect);
    }

    /// The frame interpolator, when one is registered.
    pub fn frame_interpolator(&self) -> Option<&Arc<dyn Effect>> {
        self.interpolator.as_ref()
    }

    /// The implementation of `match_name`.
    pub fn get(&self, match_name: &str) -> Option<&Arc<dyn Effect>> {
        self.effects
            .get(bae_model::effect::registered_name(match_name))
    }

    /// The transition `match_name`.
    pub fn transition(&self, match_name: &str) -> Option<&Arc<dyn Effect>> {
        self.transitions
            .get(bae_model::effect::registered_name(match_name))
    }

    /// Number of registered effects.
    pub fn len(&self) -> usize {
        self.effects.len()
    }

    /// True when no effect is registered.
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    /// Makes the library hold exactly the effects of the app's
    /// `Registry<dyn Effect>` (built-in and plugin effects; keyed by their
    /// match names), dropping effects registered by hand. Cheap when the
    /// registry has not changed since the last call; returns whether the
    /// library changed (callers drop cached frames then).
    pub fn sync(&mut self, registry: &bae_app::Registry<dyn Effect>) -> bool {
        let generation = registry.generation();
        if self.synced == Some(generation) {
            return false;
        }
        self.synced = Some(generation);
        self.effects.clear();
        self.transitions.clear();
        self.interpolator = None;
        for entry in registry.snapshot().iter() {
            let effect = entry.item().clone();
            if entry.id().as_ref() == FRAME_INTERPOLATOR_ID {
                self.interpolator = Some(effect);
            } else {
                self.register(effect);
            }
        }
        true
    }
}

impl fmt::Debug for EffectLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.effects.keys()).finish()
    }
}

#[cfg(test)]
mod tests {

    /// Failures noted while a frame renders come back once, each once.
    #[test]
    fn effect_failures_are_taken_once_each() {
        let _ = take_effect_failures();
        effect_failed("Swarm", "SMART_RENDER failed (515)");
        effect_failed("Swarm", "SMART_RENDER failed (515)");
        effect_failed("Paint", "SMART_PRE_RENDER failed (517)");
        let failures = take_effect_failures();
        assert_eq!(failures.len(), 2);
        assert_eq!(failures[0].effect, "Swarm");
        assert!(take_effect_failures().is_empty());
    }

    /// While a frame renders, its thread tells whether it is still wanted;
    /// before and after, it tells nothing (an export's frames).
    #[test]
    fn a_frame_tells_whether_it_is_still_wanted_while_it_renders() {
        assert!(frame_wanted().is_none());
        let wanted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let w = wanted.clone();
        let seen = with_frame_wanted(
            std::sync::Arc::new(move || w.load(std::sync::atomic::Ordering::Relaxed)),
            || {
                let f = frame_wanted().unwrap();
                let first = f();
                wanted.store(false, std::sync::atomic::Ordering::Relaxed);
                // Nested: the inner frame's, then the outer's again.
                let inner =
                    with_frame_wanted(std::sync::Arc::new(|| true), || frame_wanted().unwrap()());
                (first, inner, frame_wanted().unwrap()())
            },
        );
        assert_eq!(seen, (true, true, false));
        assert!(frame_wanted().is_none());
    }

    use super::*;

    #[test]
    fn registry_ids_have_no_whitespace() {
        assert_eq!(
            registry_id("bae.posterize/posterize"),
            "bae.posterize/posterize"
        );
        assert_eq!(
            registry_id("ADBE Gaussian Blur 2"),
            "ADBE%20Gaussian%20Blur%202"
        );
        assert_eq!(registry_id("a%b c"), "a%25b%20c");
        assert_ne!(registry_id("a b"), registry_id("a%20b"));
        // AE's room for a name; `<plug-in>/<effect>` is nobody's match name.
        let long = "Universe_Transitions_Inside_Cube";
        assert_eq!(registry_id(long), &long[..31]);
        let ours = "com.example.a-rather-long-plugin/effect";
        assert_eq!(registry_id(ours), ours);
    }
}

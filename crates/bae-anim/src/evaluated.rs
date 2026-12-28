//! The evaluation result handed to the renderer (04), the UI and agents.
//!
//! An [`EvaluatedComp`] is one comp at one comp time, flattened: every layer's final
//! transform (local and world matrices), opacity, visibility, source time, masks,
//! effect parameter values and shape/text contents, with keyframes and (later)
//! expressions already applied. Consumers never evaluate animation themselves.
//!
//! Units follow AE except where a field says otherwise: [`EvaluatedLayer::opacity`]
//! and [`EvaluatedMask::opacity`] are normalised to 0–1 for the renderer, while
//! [`Transform::opacity`] keeps AE's percent.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use bae_model::{BezierPath, FrameRate, LayerKind, PrimPath, PrimType, TextDocument, Time, Value};
use glam::{DMat4, DVec3};
use serde::Serialize;

use crate::time::{LayerTiming, MotionBlur};
use crate::transform::Transform;

/// How what a layer or a comp draws goes along with time, as far as that is sure. For
/// deciding what of it is worth keeping from frame to frame, not what it looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    /// The same picture at every time.
    Still,
    /// Another picture in every frame: a film, and what has one in it.
    Playing,
    #[default]
    Unknown,
}

/// One comp evaluated at one time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvaluatedComp {
    /// Of all it shows.
    #[serde(skip)]
    pub pace: Pace,
    pub path: PrimPath,
    /// The comp time that was evaluated.
    pub time: Time,
    pub width: u32,
    pub height: u32,
    pub pixel_aspect: f64,
    pub frame_rate: FrameRate,
    pub duration: Time,
    pub bg_color: [f64; 4],
    pub motion_blur: MotionBlur,
    /// The comp's Enable Frame Blending switch.
    pub frame_blending: bool,
    /// The comp renders 3D with Advanced 3D (models, extrusion …).
    pub advanced_3d: bool,
    /// Layers in AE stacking order: `layers[0]` is the top layer (AE index 1). The
    /// renderer composites from the last to the first. Every layer is listed, including
    /// invisible ones (track mattes, parents, cameras), so indices are stable.
    pub layers: Vec<EvaluatedLayer>,
    /// Index of the active camera: the topmost camera layer that is visible (switched
    /// on, active at this time, not hidden by another camera's solo). `None` = AE's default comp camera.
    pub camera: Option<usize>,
    /// The default camera the comp keeps, for when there is none; `None`: AE's
    /// own for its size ([`crate::default_camera`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_camera: Option<CameraState>,
    /// Attribute evaluation problems (expression errors, type mismatches), shown on the
    /// offending property in the UI like AE's expression error bar.
    pub errors: Vec<AttrError>,
    /// Around the pre-comp layer showing it: those that give a property of a comp
    /// further in than theirs a value. Motion blur's samples have it too.
    #[serde(skip)]
    pub outer: Vec<OuterLayer>,
    /// It was left out, as nobody sees it and nothing uses it ([`crate::OnlySeen`]): it has
    /// its settings and no layers.
    #[serde(skip)]
    pub unseen: bool,
}

/// A pre-comp layer some comps further out, with values for properties its comp
/// publishes of the comps in it (Essential Properties); the outermost's count.
#[derive(Clone, Debug, PartialEq)]
pub struct OuterLayer {
    pub layer: PrimPath,
    /// The layer's time.
    pub time: Time,
    /// The comp it shows.
    pub shows: PrimPath,
}

impl EvaluatedComp {
    /// Layer by prim path.
    pub fn layer(&self, path: &PrimPath) -> Option<&EvaluatedLayer> {
        self.layers.iter().find(|l| &l.path == path)
    }

    /// What `layer`'s Position is measured in → comp space: its parent's space,
    /// as a 2D layer sees it for one that is 2D (AE-ANI-016).
    pub fn parent_space(&self, layer: &EvaluatedLayer) -> DMat4 {
        let eye = matches!(layer.kind, LayerKind::Camera | LayerKind::Light);
        let parent = layer.parent.and_then(|i| self.layers.get(i));
        parent.map_or(DMat4::IDENTITY, |p| match layer.switches.three_d || eye {
            true => p.world_matrix,
            false => p.flat_matrix,
        })
    }

    /// [`EvaluatedLayer::paced_as`] of all its layers.
    fn paced_as(&mut self, other: &Self) {
        self.pace = other.pace;
        for (layer, other) in self.layers.iter_mut().zip(&other.layers) {
            layer.paced_as(other);
        }
    }
}

/// One layer at one time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvaluatedLayer {
    /// Of its source, masks, effects, styles, contents and text; not of where it is and how
    /// strongly it shows.
    #[serde(skip)]
    pub pace: Pace,
    /// Whether what it draws itself, and whether where it is and how strongly it shows, is
    /// the same at every time. Goes with the layer where a later evaluation takes it as it is:
    /// its expressions are not evaluated again then, and could not tell.
    #[serde(skip)]
    pub(crate) stays: Option<(bool, bool)>,
    pub path: PrimPath,
    /// Display name (`name` attribute, falling back to the prim name).
    pub name: Arc<str>,
    pub kind: LayerKind,
    /// Its place in the comp, 0 on top.
    pub index: usize,
    pub timing: LayerTiming,
    /// The layer time that was evaluated (keyframe time base, see [`crate::time`]).
    pub layer_time: Time,
    /// Between its in and out points at this time.
    pub active: bool,
    /// Would be drawn as normal content (a light: lights, a camera: may be looked
    /// through): video switch on, active, and not hidden by the solo of another layer
    /// of its [`bae_model::SoloGroup`]. Track mattes are still used when invisible; guide layers
    /// are visible here and skipped by the renderer when rendering for output.
    pub visible: bool,
    pub switches: LayerSwitches,
    /// Where the layer's pixels come from, with the time to sample them at.
    pub source: LayerSource,
    /// Comp times at which to sample this layer for motion blur (AE-ANI-103), in
    /// shutter order. Empty when motion blur is off for the comp or the layer.
    pub motion_blur_times: Vec<Time>,
    /// Frame blending (AE-CMP-065): the source time one comp frame spans around
    /// now (remapped or stretched speed × frame duration) when the layer switch
    /// is on and the layer shows footage; `None` otherwise. It blends when its
    /// comp enables frame blending: [`EvaluatedComp::frame_blending`] for the
    /// comp drawn; nested, the comps and pre-comp layers above (the renderer).
    pub frame_blend_span: Option<Time>,
    /// Index of the parent layer in [`EvaluatedComp::layers`].
    pub parent: Option<usize>,
    pub transform: Transform,
    /// Layer space → parent space (or comp space without a parent).
    pub local_matrix: DMat4,
    /// Layer space → comp space, parents applied (AE-ANI-015/016).
    pub world_matrix: DMat4,
    /// The same as 2D layers see it: the position's x and y, the Z rotation,
    /// and the scale and anchor point in x and y of the layer and its parents,
    /// 3D ones too (`world_matrix` for a 2D layer). Its 2D children lie by it,
    /// and so do the 2D layers of a collapsed 3D pre-comp (AE 26.2.1).
    #[serde(skip)]
    pub flat_matrix: DMat4,
    /// 0–1, not inherited from parents.
    pub opacity: f64,
    /// Blend mode token (`bae_model::schema::BLEND_MODES`).
    pub blend_mode: Arc<str>,
    pub track_matte: TrackMatte,
    /// Index of the matte layer (the layer above when the attribute is unset).
    pub track_matte_layer: Option<usize>,
    pub masks: Vec<EvaluatedMask>,
    /// The masks cut what the effects made of the picture (a clip of a
    /// sequence, as in Premiere), not what they are given.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub masks_last: bool,
    pub effects: Vec<EvaluatedEffect>,
    /// A clip of a sequence that comes or goes: what is seen in its place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transition: Option<Box<Transition>>,
    /// The animated Photoshop styles on the transformed layer.
    pub layer_styles: Option<EvaluatedEffect>,
    /// Shape layer contents (groups, paths, fills, operators …), in order.
    pub contents: Arc<[EvaluatedPrim]>,
    /// Text layers: the source text at this time (`text:source`).
    pub text: Option<Box<TextDocument>>,
    /// Text layers: animators with their selectors (`animators` folder), evaluated.
    pub text_animators: Arc<[EvaluatedPrim]>,
    /// Text layers on a path (AE: Text > Path Options with a mask chosen).
    pub text_path: Option<TextPathOptions>,
    /// Text layers: More Options > Fill & Stroke.
    pub text_fill_and_stroke: bae_model::FillAndStroke,
    /// Text layers: More Options > Inter-Character Blending
    /// (`text:character_blend`); `None`: Normal.
    pub text_character_blend: Option<Arc<str>>,
    /// Text layers: what the animators turn characters around.
    pub text_anchor: TextAnchor,
    pub camera: Option<CameraState>,
    pub light: Option<LightState>,
    /// 3D layers' Material Options.
    pub material: Option<MaterialState>,
    /// Text and shape layers' Geometry Options (Advanced 3D).
    pub geometry: Option<GeometryState>,
    /// Parametric mesh layers' Mesh Options (AE 26's 3D shapes).
    pub mesh: Option<MeshState>,
    /// Other layers this layer's expressions read at this time (`thisComp.layer(…)`,
    /// `parent`, `comp(…)`), so caches can invalidate it when they change.
    pub depends_on: Vec<PrimPath>,
    /// Pre-comp layers this layer's effects read (layer parameters) that they
    /// see otherwise than the layers show themselves ([`ReadPrecomp`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub read_precomps: Vec<ReadPrecomp>,
}

impl EvaluatedLayer {
    /// With what is said of `other` for those who keep pictures ([`Pace`]), also in the comps
    /// it shows and reads: for telling whether the two look the same, of which that says
    /// nothing.
    pub fn paced_as(&mut self, other: &Self) {
        self.pace = other.pace;
        self.stays = other.stays;
        if let LayerSource::Comp {
            nested: Some(a), ..
        } = &mut self.source
            && let LayerSource::Comp {
                nested: Some(b), ..
            } = &other.source
        {
            a.paced_as(b);
        }
        for (a, b) in self.read_precomps.iter_mut().zip(&other.read_precomps) {
            a.nested.paced_as(&b.nested);
        }
    }

    /// Whether the layer's effects work in composition pixels.
    pub fn effects_in_comp_space(&self) -> bool {
        let collapsed = self.switches.collapse_transformation
            && match &self.source {
                LayerSource::Comp { .. } => true,
                LayerSource::Asset { info, .. } => info.kind == "vector",
                LayerSource::None => false,
            };
        bae_model::effect::effects_in_comp_space(self.kind.as_str(), collapsed)
    }

    /// Effect points to composition pixels. A shape or text raster has
    /// already been placed, including its parents and camera projection.
    pub fn effect_to_comp(&self) -> DMat4 {
        if self.effects_in_comp_space() {
            DMat4::IDENTITY
        } else {
            self.world_matrix
        }
    }
}

/// A pre-comp layer as an effect of another pre-comp layer of the same comp
/// reads it (a layer parameter, such as Set Matte's): when both show the same
/// comp, AE renders the read layer's comp with its Essential Properties and
/// the reading layer's own values over them (AE 26.2.1: a Set Matte on an
/// instance overriding a color with 25% grey, taking the luminance of an
/// instance overriding it with white, gets 25% coverage; with the color left
/// at the comp's value it gets the white). A layer showing another comp, or
/// none, reads the layer as it shows itself (also measured: an instance of
/// another comp whose own Essential Property is 25% grey gets the white).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadPrecomp {
    /// The layer read.
    pub layer: PrimPath,
    /// Its comp at its time, with both layers' values.
    pub nested: Box<EvaluatedComp>,
}

/// Layer switches that matter for rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LayerSwitches {
    /// Video switch (eye).
    pub enabled: bool,
    /// Sampling quality of this layer.
    pub quality: LayerQuality,
    /// Layer > Quality > Sampling > Bicubic (`false`: Bilinear).
    pub bicubic: bool,
    /// Effect switch (fx): the layer's effects render (AE default on).
    pub effects: bool,
    pub solo: bool,
    pub shy: bool,
    pub guide: bool,
    pub adjustment: bool,
    pub three_d: bool,
    /// A 3D text layer with Per-character 3D (AE threeDPerChar): each
    /// character is its own 3D plane.
    pub per_char_3d: bool,
    pub motion_blur: bool,
    pub collapse_transformation: bool,
    /// AE "Preserve Underlying Transparency" (T switch).
    pub preserve_transparency: bool,
    /// The layer's Frame Blending switch (AE-CMP-065).
    pub frame_blending: FrameBlending,
}

/// Quality in increasing sampling order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerQuality {
    Wireframe,
    Draft,
    #[default]
    Best,
}

impl LayerQuality {
    pub fn from_token(token: Option<&str>) -> Self {
        match token {
            Some("wireframe") => Self::Wireframe,
            Some("draft") => Self::Draft,
            _ => Self::Best,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wireframe => "wireframe",
            Self::Draft => "draft",
            Self::Best => "best",
        }
    }
}

/// A layer's Frame Blending switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameBlending {
    #[default]
    Off,
    /// Weighted mix of the neighbouring source frames.
    FrameMix,
    /// Optical-flow interpolation (AE Pixel Motion).
    PixelMotion,
}

/// Where a layer's pixels come from.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LayerSource {
    /// Generated content or no pixels: shape, text, null, camera, light, adjustment
    /// layers without a source.
    None,
    /// Footage or solid (`Asset` prim). `time` is the source time after start time,
    /// stretch and time remap (AE-ANI-090); choosing the frame for footage of a given
    /// frame rate is the media layer's job (AE-ANI-095).
    Asset {
        asset: PrimPath,
        time: Time,
        info: AssetInfo,
    },
    /// Pre-comp. `time` is the inner comp time (AE-ANI-093/094: already snapped when
    /// the inner comp preserves its frame rate). `nested` is the inner comp evaluated
    /// at that time (recursively); `None` when the comp is missing or nesting is cyclic.
    Comp {
        comp: PrimPath,
        time: Time,
        nested: Option<Box<EvaluatedComp>>,
    },
}

/// What a layer needs to know about its `Asset` source. Resolving the file on disk is
/// `bae_model::AssetResolver`'s job.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AssetInfo {
    /// `footage` / `solid` / `placeholder` / `sequence`.
    pub kind: String,
    pub width: u32,
    pub height: u32,
    pub pixel_aspect: f64,
    pub frame_rate: Option<FrameRate>,
    /// `None` for stills and solids.
    pub duration: Option<Time>,
    /// Solids: the fill colour.
    pub solid_color: Option<[f64; 4]>,
    /// The footage has pictures (AE's `hasVideo`).
    pub has_video: bool,
    /// The footage has sound (AE's `hasAudio`).
    pub has_audio: bool,
    /// Data footage (JSON, CSV, TSV, mgJSON): its text and parsed data.
    #[serde(skip)]
    pub data: Option<DataRef>,
    /// The drawing this is, or is a part of ([`bae_model::document`]); its `kind` is `vector`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing: Option<PrimPath>,
}

/// The data of a data footage item, parsed once (`bae_model::data`).
#[derive(Clone, Debug)]
pub struct DataRef {
    pub text: std::sync::Arc<str>,
    pub source: std::sync::Arc<bae_model::data::DataSource>,
}

impl PartialEq for DataRef {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.source, &other.source) || self.text == other.text
    }
}

/// Track matte mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackMatte {
    #[default]
    None,
    Alpha,
    AlphaInverted,
    Luma,
    LumaInverted,
}

impl TrackMatte {
    pub fn from_token(s: &str) -> TrackMatte {
        match s {
            "alpha" => TrackMatte::Alpha,
            "alpha_inverted" => TrackMatte::AlphaInverted,
            "luma" => TrackMatte::Luma,
            "luma_inverted" => TrackMatte::LumaInverted,
            _ => TrackMatte::None,
        }
    }
}

/// A mask at one time, in layer space.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvaluatedMask {
    pub path: PrimPath,
    /// `none` / `add` / `subtract` / `intersect` / `lighten` / `darken` / `difference`.
    pub mode: String,
    pub inverted: bool,
    pub shape: BezierPath,
    /// Pixels, x and y.
    pub feather: [f64; 2],
    /// 0–1.
    pub opacity: f64,
    /// Pixels.
    pub expansion: f64,
    /// Feather Falloff Linear (AE-CMP-042); `false`: Smooth.
    pub linear_falloff: bool,
    /// Layer > Mask > Motion Blur (AE-CMP-046).
    pub motion_blur: MaskMotionBlur,
}

/// Whether a mask's own animation is motion-blurred (AE-CMP-046).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum MaskMotionBlur {
    /// With the layer's Motion Blur switch (AE's default).
    #[default]
    SameAsLayer,
    /// Whenever the comp's Enable Motion Blur is on, whatever the layer's switch.
    On,
    /// Never: the mask at the frame time.
    Off,
}

/// AE's Path Options of a text layer at one time: the mask the text runs along
/// (one of [`EvaluatedLayer::masks`]) and how.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TextPathOptions {
    pub mask: PrimPath,
    pub reverse: bool,
    /// Characters turn with the path (AE default on).
    pub perpendicular: bool,
    /// The characters spread between the margins.
    pub force_alignment: bool,
    /// Pixels along the path.
    pub first_margin: f64,
    pub last_margin: f64,
}

/// The transition between two clips at one time: an effect that makes one
/// picture of two, each as it would show alone.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Transition {
    pub effect: EvaluatedEffect,
    /// 0: all of `from`, 1: all of `to`.
    pub progress: f64,
    /// How much further it is a frame later.
    pub step: f64,
    /// Layers of the same comp; `None`: nothing is there.
    pub from: Option<usize>,
    pub to: Option<usize>,
}

/// An effect instance at one time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvaluatedEffect {
    pub path: PrimPath,
    pub match_name: String,
    pub enabled: bool,
    /// Every `param:NNNN` attribute, evaluated, keyed by its numeric ID
    /// (`"0001"`). Shared between frames when no parameter animates.
    pub params: Arc<BTreeMap<String, Value>>,
    /// Child prims, generically evaluated (the Paint effect's strokes).
    pub children: Vec<EvaluatedPrim>,
    /// The mask of its layer it is limited to (Compositing Options > Masks,
    /// [`bae_model::effect::MASK_ATTR`]).
    pub mask: Option<PrimPath>,
}

impl EvaluatedEffect {
    /// Parameter by numeric ID (`1` → `param:0001`).
    pub fn param(&self, id: u32) -> Option<&Value> {
        self.params.get(&format!("{id:04}"))
    }
}

/// Any prim below a layer, generically evaluated: every attribute at this time.
/// Used for shape contents (and later text animators), whose interpretation belongs
/// to 05.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvaluatedPrim {
    pub path: PrimPath,
    pub prim_type: Option<PrimType>,
    /// Shared between frames when nothing in the prim animates.
    pub attrs: Attrs,
    pub children: Arc<[EvaluatedPrim]>,
}

/// Attributes by name. Clones share them. A large drawing has thousands of prims with a handful
/// each: these take what they need and no more, and a name is there once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attrs(Arc<[(Arc<str>, Value)]>);

impl Attrs {
    /// Of two with a name the later counts.
    pub(crate) fn new(mut attrs: Vec<(Arc<str>, Value)>) -> Self {
        attrs.reverse();
        attrs.sort_by(|(a, _), (b, _)| a.cmp(b));
        attrs.dedup_by(|(a, _), (b, _)| a == b);
        Self(attrs.into())
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        let at = self.0.binary_search_by(|(n, _)| (**n).cmp(name)).ok()?;
        Some(&self.0[at].1)
    }

    /// In the order of the names.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Value)> {
        self.0.iter().map(|(name, value)| (&**name, value))
    }

    pub fn keys(&self) -> impl ExactSizeIterator<Item = &str> {
        self.iter().map(|(name, _)| name)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn insert(&mut self, name: impl AsRef<str>, value: Value) {
        let mut all = self.0.to_vec();
        all.push((shared_name(name.as_ref()), value));
        *self = Self::new(all);
    }
}

impl<N: AsRef<str>> FromIterator<(N, Value)> for Attrs {
    fn from_iter<T: IntoIterator<Item = (N, Value)>>(attrs: T) -> Self {
        let attrs = attrs.into_iter();
        Self::new(attrs.map(|(n, v)| (shared_name(n.as_ref()), v)).collect())
    }
}

impl Serialize for Attrs {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

/// `name` as every prim has it that has an attribute of that name.
pub(crate) fn shared_name(name: &str) -> Arc<str> {
    thread_local! {
        static NAMES: RefCell<HashSet<Arc<str>>> = RefCell::default();
    }
    NAMES.with_borrow_mut(|names| match names.get(name) {
        Some(known) => known.clone(),
        None => {
            let new: Arc<str> = name.into();
            names.insert(new.clone());
            new
        }
    })
}

impl EvaluatedPrim {
    pub fn get(&self, attr: &str) -> Option<&Value> {
        self.attrs.get(attr)
    }

    pub fn f64(&self, attr: &str) -> Option<f64> {
        self.attrs.get(attr).and_then(Value::as_f64)
    }
}

/// A 3D layer's Material Options, evaluated (keyframe easing and expressions
/// apply).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct MaterialState {
    /// AE's 0 Off, 1 On, 2 Only.
    pub casts_shadows: u8,
    /// Percent.
    pub light_transmission: f64,
    /// AE's 0 Off, 1 On, 2 Only.
    pub accepts_shadows: u8,
    pub accepts_lights: bool,
    /// Percent.
    pub ambient: f64,
    /// Percent.
    pub diffuse: f64,
    /// Percent.
    pub specular_intensity: f64,
    /// Percent.
    pub specular_shininess: f64,
    /// Percent.
    pub metal: f64,
    /// Advanced 3D: the colour of the shadows it casts.
    pub shadow_color: [f64; 4],
    /// Advanced 3D: 0 Off, 1 On, 2 Only.
    pub appears_in_reflections: u8,
    /// Percent.
    pub reflection_intensity: f64,
    /// Percent.
    pub reflection_sharpness: f64,
    /// Percent.
    pub reflection_rolloff: f64,
    /// Percent.
    pub transparency: f64,
    /// Percent.
    pub transparency_rolloff: f64,
    pub index_of_refraction: f64,
}

/// Geometry Options of a text or shape layer (Advanced 3D).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct GeometryState {
    /// 1 None, 2 Angular, 3 Concave, 4 Convex.
    pub bevel_style: u8,
    pub bevel_direction: u8,
    pub bevel_depth: f64,
    /// Percent.
    pub hole_bevel_depth: f64,
    /// Pixels.
    pub extrusion_depth: f64,
}

/// A parametric mesh layer's shape (AE 26 Layer > New > 3D Shape), in comp
/// pixels around the layer's origin; the y axis is the shapes' axis.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeshState {
    /// `cube`, `sphere`, `plane`, `torus`, `cone` or `cylinder`.
    pub shape: String,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub length: f64,
    pub radius: f64,
    pub sides: f64,
    pub ring_radius: f64,
    pub pipe_radius: f64,
    pub ring_sides: f64,
    pub pipe_sides: f64,
    pub top_radius: f64,
    pub bottom_radius: f64,
    pub top_cap: bool,
    pub bottom_cap: bool,
    /// Degrees around the axis (sphere, torus, cone, cylinder).
    pub slice_start: f64,
    pub slice_end: f64,
    pub invert_slice: bool,
    /// Degrees: faces meeting at a sharper angle are not smoothed.
    pub smoothing_angle: f64,
    /// Fill the cut faces of a sliced sphere, cone or cylinder (Slice Caps)
    /// and a sliced torus' ends (Caps).
    pub slice_caps: bool,
    pub caps: bool,
    /// Bevel Options: the cube's edges and the cylinder's rims (radius,
    /// sides), the cone's top and bottom rims.
    pub bevel_radius: f64,
    pub bevel_sides: f64,
    pub bevel_top_radius: f64,
    pub bevel_top_sides: f64,
    pub bevel_bottom_radius: f64,
    pub bevel_bottom_sides: f64,
    /// The plane's rounded corners.
    pub corner_radius: f64,
    pub corner_sides: f64,
    /// Straight RGBA.
    pub base_color: [f64; 4],
    /// Percent.
    pub roughness: f64,
    pub metallic: f64,
    /// Straight RGBA, and its strength in percent.
    pub emission_color: [f64; 4],
    pub emission_intensity: f64,
}

/// Camera layer state (AE-ANI-009/022).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CameraState {
    /// Two-node cameras aim at their point of interest.
    pub two_node: bool,
    /// Pixels: the distance from the camera at which a z = 0 layer appears at 100 %.
    pub zoom: f64,
    pub depth_of_field: bool,
    pub focus_distance: f64,
    pub aperture: f64,
    /// Percent.
    pub blur_level: f64,
    /// The lens's iris and highlights (the depth-of-field blur's shape).
    pub iris: Iris,
    /// In the camera's parent space.
    pub point_of_interest: DVec3,
    /// Camera space → comp space. The camera looks along local +z, local +y is
    /// screen-down. The view matrix is its inverse.
    pub world_matrix: DMat4,
}

/// A camera's iris and highlight options (AE's Camera Options): the shape and
/// brightness of the depth-of-field blur.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Iris {
    /// 1 Fast Rectangle, 3–10 the polygon's blade count (AE's menu values).
    pub shape: u32,
    /// Degrees.
    pub rotation: f64,
    /// Percent: 0 the polygon, 100 a circle.
    pub roundness: f64,
    pub aspect_ratio: f64,
    /// Percent: brighter rim of the blur's disc.
    pub diffraction_fringe: f64,
    /// 0–100.
    pub highlight_gain: f64,
    /// 0–1: brightness above which highlights are boosted.
    pub highlight_threshold: f64,
    /// 0–100.
    pub highlight_saturation: f64,
}

impl Default for Iris {
    fn default() -> Self {
        Self {
            shape: 1,
            rotation: 0.0,
            roundness: 0.0,
            aspect_ratio: 1.0,
            diffraction_fringe: 0.0,
            highlight_gain: 0.0,
            highlight_threshold: 1.0,
            highlight_saturation: 0.0,
        }
    }
}

/// Light layer state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LightState {
    pub light_type: LightType,
    /// Percent.
    pub intensity: f64,
    pub color: [f64; 4],
    pub cone_angle: f64,
    pub cone_feather: f64,
    pub falloff: LightFalloff,
    pub radius: f64,
    pub falloff_distance: f64,
    pub casts_shadows: bool,
    pub shadow_darkness: f64,
    pub shadow_diffusion: f64,
    pub point_of_interest: DVec3,
    /// Light space → comp space; spot/parallel lights shine along local +z.
    pub world_matrix: DMat4,
    /// Environment lights: the layer (index in the comp) whose image lights
    /// the scene (AE's Source).
    pub source: Option<usize>,
    /// Environment lights: the image shows behind the layers.
    pub background_visible: bool,
    /// Percent.
    pub background_opacity: f64,
    /// Percent.
    pub background_blur: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LightType {
    Parallel,
    #[default]
    Spot,
    Point,
    Ambient,
    Environment,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LightFalloff {
    #[default]
    None,
    Smooth,
    InverseSquareClamped,
}

/// A problem evaluating one attribute. Evaluation continues with the attribute's
/// value before the failing step (AE shows the pre-expression value when an
/// expression fails).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AttrError {
    pub prim: PrimPath,
    pub attr: String,
    /// AE's message, e.g. "ReferenceError: x is not defined".
    pub message: String,
    /// The expression line it happened on (AE names it in the error banner).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// A text layer's More Options > Anchor Point Grouping and Grouping Alignment
/// (percent) at one time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct TextAnchor {
    pub grouping: bae_model::AnchorGrouping,
    pub alignment: [f64; 2],
}

//! Prim schemas (first version): the attributes of every built-in prim type, with
//! value types, defaults and whether they can be animated.
//!
//! Conventions (see `docs/spec/data-model.md` §10):
//! - Units follow AE: percent for scale/opacity, degrees for angles, pixels for
//!   positions, flicks for times. Values import 1:1 from AE.
//! - Layer attributes (and those of its masks, effects, shape contents, markers) that
//!   carry keyframes use **layer time**; comp attributes use comp time.
//! - The first child under a comp's `layers` folder is the topmost layer (AE index 1).
//! - A layer's content comes from `source` (a comp, an `Asset` or an edit's `Sequence`); `references` are for
//!   instancing prims from other projects.
//! - Attributes BAE does not know are kept as-is; AE-only ones use the `ae:` prefix.
//!   Effect parameters are `param:NNNN` (see [`crate::effect`]).

use serde::Serialize;

use crate::error::{ModelError, Result};
use crate::path::PrimPath;
use crate::prim::PrimType;
use crate::time::{FrameRate, Time};
use crate::value::{BezierPath, Value, ValueType};

pub mod draw;
pub mod photo;

/// A constant default value (schemas are static tables).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DefaultValue {
    None,
    Float(f64),
    Int(i64),
    Bool(bool),
    Str(&'static str),
    Enum(&'static str),
    Vec2([f64; 2]),
    Vec3([f64; 3]),
    Color([f64; 4]),
    Time(i64),
    FrameRate(u32, u32),
    EmptyPath,
}

impl DefaultValue {
    pub fn to_value(self) -> Option<Value> {
        Some(match self {
            DefaultValue::None => return None,
            DefaultValue::Float(v) => Value::Float(v),
            DefaultValue::Int(v) => Value::Int(v),
            DefaultValue::Bool(v) => Value::Bool(v),
            DefaultValue::Str(v) => Value::String(v.to_owned()),
            DefaultValue::Enum(v) => Value::Enum(v.to_owned()),
            DefaultValue::Vec2(v) => Value::Vec2(v),
            DefaultValue::Vec3(v) => Value::Vec3(v),
            DefaultValue::Color(v) => Value::Color(v),
            DefaultValue::Time(v) => Value::Time(Time(v)),
            DefaultValue::FrameRate(n, d) => Value::FrameRate(FrameRate::new(n, d)),
            DefaultValue::EmptyPath => Value::Bezier(BezierPath::default().into()),
        })
    }
}

/// One attribute of a prim type.
#[derive(Clone, Copy, Debug)]
pub struct AttrDef {
    pub name: &'static str,
    pub value_type: ValueType,
    pub default: DefaultValue,
    /// Can carry keyframes / expressions.
    pub animatable: bool,
    /// For `enum` attributes: the allowed tokens.
    pub options: &'static [&'static str],
    /// For `Layer` attributes: only these layer kinds have it (empty = all kinds).
    pub kinds: &'static [&'static str],
    /// The least and greatest number (seconds for a time) AE lets its values
    /// be, infinite where it has no such limit (`None`: any number, or no
    /// number at all). Keyframes that ease past it and expressions are brought
    /// back into it.
    pub range: Option<[f64; 2]>,
    pub doc: &'static str,
}

impl AttrDef {
    const fn new(
        name: &'static str,
        value_type: ValueType,
        default: DefaultValue,
        animatable: bool,
    ) -> Self {
        AttrDef {
            name,
            value_type,
            default,
            animatable,
            options: &[],
            kinds: &[],
            range: None,
            doc: "",
        }
    }
    const fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }
    const fn kinds(mut self, kinds: &'static [&'static str]) -> Self {
        self.kinds = kinds;
        self
    }
    const fn within(mut self, min: f64, max: f64) -> Self {
        self.range = Some([min, max]);
        self
    }
    const fn at_least(self, min: f64) -> Self {
        self.within(min, f64::INFINITY)
    }
    /// A switch, menu or whole number AE animates too, with keys that hold.
    const fn animated(mut self) -> Self {
        self.animatable = true;
        self
    }
    const fn fixed(mut self) -> Self {
        self.animatable = false;
        self
    }
}

const fn float(n: &'static str, v: f64) -> AttrDef {
    AttrDef::new(n, ValueType::Float, DefaultValue::Float(v), true)
}
const fn int(n: &'static str, v: i64) -> AttrDef {
    AttrDef::new(n, ValueType::Int, DefaultValue::Int(v), false)
}
const fn boolean(n: &'static str, v: bool) -> AttrDef {
    AttrDef::new(n, ValueType::Bool, DefaultValue::Bool(v), false)
}
const fn string(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::String, DefaultValue::None, false)
}
const fn vec2(n: &'static str, v: [f64; 2]) -> AttrDef {
    AttrDef::new(n, ValueType::Vec2, DefaultValue::Vec2(v), true)
}
const fn vec3(n: &'static str, v: [f64; 3]) -> AttrDef {
    AttrDef::new(n, ValueType::Vec3, DefaultValue::Vec3(v), true)
}
const fn color(n: &'static str, v: [f64; 4]) -> AttrDef {
    AttrDef::new(n, ValueType::Color, DefaultValue::Color(v), true)
}
const fn time(n: &'static str, flicks: i64) -> AttrDef {
    AttrDef::new(n, ValueType::Time, DefaultValue::Time(flicks), false)
}
const fn time_none(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::Time, DefaultValue::None, false)
}
const fn rate(n: &'static str, num: u32, den: u32) -> AttrDef {
    AttrDef::new(
        n,
        ValueType::FrameRate,
        DefaultValue::FrameRate(num, den),
        false,
    )
}
const fn prim_ref(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::PrimRef, DefaultValue::None, false)
}
const fn bezier(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::Bezier, DefaultValue::EmptyPath, true)
}
/// A list of number pairs, not animated.
const fn pairs(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::FloatList, DefaultValue::None, false)
}
const fn choice(
    n: &'static str,
    default: &'static str,
    options: &'static [&'static str],
) -> AttrDef {
    let mut a = AttrDef::new(n, ValueType::Enum, DefaultValue::Enum(default), false);
    a.options = options;
    a
}

const SECOND: i64 = Time::FLICKS_PER_SECOND;
/// The loudest a clip or track of a sequence goes, dB (Premiere).
const CLIP_DB: f64 = 15.0;
/// Text > More Options > Inter-Character Blending, in AE's order.
const CHARACTER_BLEND: &[&str] = &[
    "normal",
    "dissolve",
    "darken",
    "multiply",
    "linear_burn",
    "color_burn",
    "add",
    "lighten",
    "screen",
    "linear_dodge",
    "color_dodge",
    "overlay",
    "soft_light",
    "hard_light",
    "linear_light",
    "vivid_light",
    "pin_light",
    "hard_mix",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];
const WHITE: [f64; 4] = [1.0, 1.0, 1.0, 1.0];
const BLACK: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

/// AE blend modes, in AE menu order.
pub const BLEND_MODES: &[&str] = &[
    "normal",
    "dissolve",
    "dancing_dissolve",
    "darken",
    "multiply",
    "color_burn",
    "classic_color_burn",
    "linear_burn",
    "darker_color",
    "add",
    "lighten",
    "screen",
    "color_dodge",
    "classic_color_dodge",
    "linear_dodge",
    "lighter_color",
    "overlay",
    "soft_light",
    "hard_light",
    "linear_light",
    "vivid_light",
    "pin_light",
    "hard_mix",
    "difference",
    "classic_difference",
    "exclusion",
    "subtract",
    "divide",
    "hue",
    "saturation",
    "color",
    "luminosity",
    "stencil_alpha",
    "stencil_luma",
    "silhouette_alpha",
    "silhouette_luma",
    "alpha_add",
    "luminescent_premul",
];
pub const LAYER_KINDS: &[&str] = &[
    "shape",
    "text",
    "solid",
    "footage",
    "null",
    "camera",
    "light",
    "adjustment",
    "pre_comp",
    "audio",
    "mesh",
];
const VISUAL: &[&str] = &[
    "shape",
    "text",
    "solid",
    "footage",
    "adjustment",
    "pre_comp",
    "mesh",
];
const DIRECTION: &[&str] = &["normal", "reversed"];
const SHAPE_BLEND: &[&str] = BLEND_MODES;
const COMPOSITE: &[&str] = &["above", "below"];

/// The attributes of a stroke (solid or gradient): `$own`, then its dashes,
/// taper and wave, then `$last`.
macro_rules! stroke_attrs {
    ([$($own:expr),* $(,)?], [$($last:expr),* $(,)?]) => {
        &[
            $($own,)*
            dash("dash_1", "Dash"),
            dash("gap_1", "Gap"),
            dash("dash_2", "Dash 2"),
            dash("gap_2", "Gap 2"),
            dash("dash_3", "Dash 3"),
            dash("gap_3", "Gap 3"),
            float("dash_offset", 0.0),
            choice("taper:units", "percent", &["percent", "pixels"])
                .doc("Which start and end lengths the taper has: percent of the path, or pixels."),
            float("taper:start_length", 0.0).within(0.0, 100.0),
            float("taper:end_length", 0.0).within(0.0, 100.0),
            float("taper:start_length_px", 0.0).at_least(0.0),
            float("taper:end_length_px", 0.0).at_least(0.0),
            float("taper:start_width", 0.0)
                .within(0.0, 100.0)
                .doc("Percent of the stroke's width at the start."),
            float("taper:end_width", 0.0)
                .within(0.0, 100.0)
                .doc("Percent of the stroke's width at the end."),
            float("taper:start_ease", 0.0)
                .within(-100.0, 100.0)
                .doc("-100 to 100: pointier to rounder."),
            float("taper:end_ease", 0.0)
                .within(-100.0, 100.0)
                .doc("-100 to 100: pointier to rounder."),
            float("wave:amount", 0.0)
                .within(0.0, 100.0)
                .doc("Percent of the width the wave takes off."),
            choice("wave:units", "pixels", &["pixels", "cycles"])
                .doc("Whether the wave has a length (wavelength) or a number (cycles)."),
            float("wave:wavelength", 100.0).at_least(0.0),
            float("wave:cycles", 10.0)
                .at_least(0.0)
                .doc("Waves along the path."),
            float("wave:phase", 0.0).doc("Degrees; 360 moves the wave by the whole path."),
            $($last,)*
        ]
    };
}

/// One entry of a stroke's dash pattern: absent until it is added.
const fn dash(n: &'static str, doc: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::Float, DefaultValue::None, true)
        .at_least(0.0)
        .doc(doc)
}

/// Attributes of a built-in prim type.
#[derive(Debug)]
pub struct PrimSchema {
    pub prim_type: PrimType,
    pub doc: &'static str,
    pub attrs: &'static [AttrDef],
}

// The defaults of layer attributes (here and in `LAYER`) are After Effects'
// defaults, and they are part of every project's data: an attribute at its
// default is left unset, both by `layer.create` and by the .aep import (which
// does not write AE's properties at their default), and reading an unset
// attribute gives the default. Changing a default here changes those layers
// in every saved and imported project; the .aep export writes unset
// attributes with these values.
const LAYER_TRANSFORM: &[AttrDef] = &[
    vec3("transform:anchor_point", [0.0, 0.0, 0.0]),
    vec3("transform:position", [0.0, 0.0, 0.0])
        .doc("Pixels in comp space; importers set the comp center like AE."),
    boolean("transform:separate_dimensions", false),
    float("transform:position_x", 0.0).doc("Used when separate_dimensions is on."),
    float("transform:position_y", 0.0),
    float("transform:position_z", 0.0),
    vec3("transform:scale", [100.0, 100.0, 100.0]).doc("Percent."),
    boolean("transform:scale_unlinked", false).doc(
        "AE Constrain Proportions off (the chain beside Scale): each dimension changes on its own.",
    ),
    vec3("transform:orientation", [0.0, 0.0, 0.0]).doc("Degrees, 3D layers."),
    float("transform:rotation_x", 0.0),
    float("transform:rotation_y", 0.0),
    float("transform:rotation", 0.0).doc("Degrees (Z rotation for 3D layers)."),
    float("transform:opacity", 100.0)
        .within(0.0, 100.0)
        .doc("Percent."),
    vec3("transform:point_of_interest", [0.0, 0.0, 0.0]).kinds(&["camera", "light"]),
];

/// How captions look: a track says it for all of them, a caption for itself.
const CAPTION_STYLE: AttrDef = AttrDef::new(
    "caption:style",
    ValueType::TextDocument,
    DefaultValue::None,
    false,
)
.doc("Its text is not looked at. None: a caption has its track's, a track the usual one.");
const CAPTION_AREA: AttrDef = choice(
    "caption:area",
    "bottom",
    &[
        "top_left",
        "top",
        "top_right",
        "left",
        "center",
        "right",
        "bottom_left",
        "bottom",
        "bottom_right",
    ],
);
const CAPTION_OFFSET: AttrDef =
    AttrDef::new("caption:offset", ValueType::Vec2, DefaultValue::None, false)
        .doc("From there, in pixels.");
const CAPTION_SHADOW: [AttrDef; 6] = [
    boolean("caption:shadow", true),
    color("caption:shadow_color", BLACK),
    float("caption:shadow_opacity", 100.0)
        .fixed()
        .within(0.0, 100.0),
    float("caption:shadow_angle", 135.0).fixed(),
    float("caption:shadow_distance", 3.0).fixed(),
    float("caption:shadow_blur", 12.0).fixed(),
];

const LAYER: &[AttrDef] = &[
    string("name").doc("Display name (may repeat or contain any character)."),
    choice("kind", "solid", LAYER_KINDS).doc("Layer kind; required."),
    prim_ref("source").doc("Comp (pre-comp) or Asset (footage, solid) providing the pixels/audio; or a drawing, artboard or art layer."),
    prim_ref(crate::document::BOARD).doc("Of a drawing or an art layer: which artboard; none: the first."),
    int("label", 1),
    string("comment"),
    time("start_time", 0).doc("Comp time of layer time 0."),
    time("in_point", 0).doc("Comp time."),
    time_none("out_point").doc("Comp time; none = end of the comp."),
    float("stretch", 100.0)
        .fixed()
        .doc("Time stretch in percent."),
    boolean("enabled", true).doc("Video switch."),
    boolean("effects_enabled", true)
        .kinds(VISUAL)
        .doc("Effect switch (fx): off renders the layer without its effects; projects without it read true."),
    boolean("audio_enabled", true),
    boolean("solo", false),
    boolean("locked", false),
    boolean("shy", false),
    // Layer ▸ Markers ▸ Lock Markers: the layer's markers cannot be moved,
    // edited or deleted.
    boolean("markers_locked", false),
    // Layer ▸ Mask ▸ Hide Locked Masks: the viewer leaves out the outlines of
    // the layer's locked masks.
    boolean("hide_locked_masks", false),
    prim_ref("parent"),
    choice("blend_mode", "normal", BLEND_MODES),
    choice(
        "track_matte",
        "none",
        &["none", "alpha", "alpha_inverted", "luma", "luma_inverted"],
    ),
    prim_ref("track_matte_layer").doc("AE 2023+: the matte layer; none = the layer above."),
    boolean("three_d", false),
    boolean("adjustment_layer", false),
    boolean("preserve_transparency", false)
        .kinds(VISUAL)
        .doc("AE 'Preserve Underlying Transparency' (T switch): draw only where layers below are opaque."),
    boolean("collapse_transformation", false).doc("Continuous rasterization for vectors."),
    boolean("motion_blur", false),
    choice("frame_blending", "off", &["off", "frame_mix", "pixel_motion"])
        .doc("AE Frame Blending switch; renders only when the comp switch is on too."),
    choice("quality", "best", &["best", "draft", "wireframe"]),
    choice("sampling", "bilinear", &["bilinear", "bicubic"]),
    boolean("guide", false),
    boolean("environment_layer", false).doc(
        "AE Layer > Environment Layer: with the Cinema 4D renderer the layer shows only in reflections; Advanced 3D leaves it as it is.",
    ),
    choice(
        "auto_orient",
        "off",
        &["off", "along_path", "towards_point_of_interest"],
    ),
    boolean("time_remap_enabled", false),
    AttrDef::new("time_remap", ValueType::Time, DefaultValue::None, true)
        .at_least(0.0)
        .doc("Source time; animatable."),
    string("model:clip")
        .kinds(&["footage"])
        .doc("3D model layers: the animation of the file that plays, by name (AE Animation Options > Name), or `#2` for the second; empty: none, as AE begins."),
    choice("model:after_end", "hold", &["hold", "loop"])
        .kinds(&["footage"])
        .doc("What a model's animation does at its end: its last picture stays, or it starts over."),
    vec2("audio:levels", [0.0, 0.0]).within(-192.0, 24.0)
        .kinds(&["audio", "footage", "pre_comp"])
        .doc("dB, left/right."),
    AttrDef::new(
        "text:source",
        ValueType::TextDocument,
        DefaultValue::None,
        true,
    )
    .kinds(&["text"]),
    boolean("text:per_char_3d", false)
        .kinds(&["text"])
        .doc("Per-character 3D (AE threeDPerChar): each character is its own 3D plane."),
    prim_ref("text:path")
        .kinds(&["text"])
        .doc("Mask used as the text path."),
    // AE's Path Options (Text > Path Options) of text on a path.
    boolean("text:reverse_path", false).kinds(&["text"]).animated(),
    boolean("text:perpendicular_to_path", true).kinds(&["text"]).animated(),
    boolean("text:force_alignment", false).kinds(&["text"]).animated(),
    float("text:first_margin", 0.0)
        .kinds(&["text"])
        .doc("Pixels along the path before the text."),
    float("text:last_margin", 0.0)
        .kinds(&["text"])
        .doc("Pixels along the path after the text."),
    choice(
        "text:anchor_grouping",
        "character",
        crate::AnchorGrouping::TOKENS,
    )
    .kinds(&["text"])
    .doc("Text > More Options > Anchor Point Grouping: what an animator's rotation, scale and skew turn around."),
    vec2("text:grouping_alignment", [0.0; 2])
        .kinds(&["text"])
        .doc("Text > More Options > Grouping Alignment, in percent: 100 is the group's right edge, and as far below the baseline as half the font size and half its capitals' height (All: the edges of the drawn text)."),
    choice(
        "text:fill_and_stroke",
        "per_character",
        crate::FillAndStroke::TOKENS,
    )
    .kinds(&["text"])
    .doc("Text > More Options > Fill & Stroke: each character's own order, or every fill over every stroke (or under)."),
    choice("text:character_blend", "normal", CHARACTER_BLEND)
        .kinds(&["text"])
        .doc("Text > More Options > Inter-Character Blending: how each character blends with those drawn before it (Fill & Stroke per character, not in per-character 3D)."),
    choice("camera:type", "two_node", &["one_node", "two_node"]).kinds(&["camera"]),
    float("camera:zoom", 1777.8).at_least(1.0)
        .kinds(&["camera"])
        .doc("Pixels."),
    boolean("camera:depth_of_field", false).kinds(&["camera"]).animated(),
    float("camera:focus_distance", 1777.8).at_least(0.0).kinds(&["camera"]),
    float("camera:aperture", 25.3).at_least(0.0).kinds(&["camera"]),
    float("camera:blur_level", 100.0).at_least(0.0).kinds(&["camera"]),
    int("camera:iris_shape", 1).within(1.0, 10.0)
        .kinds(&["camera"])
        .animated()
        .doc("AE's Iris Shape: 1 Fast Rectangle, 3–10 the polygon's blade count."),
    float("camera:iris_rotation", 0.0)
        .kinds(&["camera"])
        .doc("Degrees."),
    float("camera:iris_roundness", 0.0).within(0.0, 100.0)
        .kinds(&["camera"])
        .doc("Percent."),
    float("camera:iris_aspect_ratio", 1.0).within(0.01, 100.0).kinds(&["camera"]),
    float("camera:iris_diffraction_fringe", 0.0).within(0.0, 500.0).kinds(&["camera"]),
    float("camera:highlight_gain", 0.0).within(0.0, 100.0).kinds(&["camera"]),
    float("camera:highlight_threshold", 1.0).within(0.0, 1.0)
        .kinds(&["camera"])
        .doc("0–1."),
    float("camera:highlight_saturation", 0.0).within(0.0, 100.0).kinds(&["camera"]),
    choice(
        "light:type",
        "spot",
        &["parallel", "spot", "point", "ambient", "environment"],
    )
    .kinds(&["light"]),
    float("light:intensity", 100.0).kinds(&["light"]),
    color("light:color", WHITE).kinds(&["light"]),
    float("light:cone_angle", 90.0).within(0.0, 180.0).kinds(&["light"]),
    float("light:cone_feather", 50.0).within(0.0, 100.0).kinds(&["light"]),
    choice(
        "light:falloff",
        "none",
        &["none", "smooth", "inverse_square_clamped"],
    )
    .kinds(&["light"])
    .animated(),
    float("light:radius", 500.0).at_least(0.0).kinds(&["light"]),
    float("light:falloff_distance", 500.0).at_least(0.0).kinds(&["light"]),
    boolean("light:casts_shadows", false).kinds(&["light"]),
    float("light:shadow_darkness", 100.0).at_least(0.0).kinds(&["light"]),
    float("light:shadow_diffusion", 0.0).at_least(0.0).kinds(&["light"]),
    prim_ref("light:source")
        .kinds(&["light"])
        .doc("Environment light: the layer whose image (an HDRI, equirectangular) lights the scene."),
    boolean("light:background_visible", false).kinds(&["light"]),
    float("light:background_opacity", 100.0).within(0.0, 100.0).kinds(&["light"]),
    float("light:background_blur", 0.0).within(0.0, 100.0).kinds(&["light"]),
    // AE 26 parametric mesh layers' Mesh Options (defaults as AE 26.2 creates
    // them; comp pixels, the shape centred on the layer's origin).
    choice(
        "mesh:shape",
        "cube",
        &["cube", "sphere", "plane", "torus", "cone", "cylinder"],
    )
    .kinds(&["mesh"]),
    float("mesh:width", 200.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:height", 200.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:depth", 200.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:length", 200.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:radius", 100.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:sides", 48.0).within(3.0, 100.0).kinds(&["mesh"]),
    float("mesh:ring_radius", 100.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:pipe_radius", 20.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:ring_sides", 48.0).within(3.0, 100.0).kinds(&["mesh"]),
    float("mesh:pipe_sides", 48.0).within(3.0, 100.0).kinds(&["mesh"]),
    float("mesh:top_radius", 0.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:bottom_radius", 100.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:slice_start", 0.0)
        .kinds(&["mesh"])
        .doc("Degrees around the shape's axis."),
    float("mesh:slice_end", 360.0).kinds(&["mesh"]),
    boolean("mesh:invert_slice", false).kinds(&["mesh"]),
    float("mesh:smoothing_angle", 40.0).within(0.0, 180.0)
        .kinds(&["mesh"])
        .doc("Degrees: edges sharper than this are drawn hard."),
    boolean("mesh:slice_caps", true).kinds(&["mesh"]),
    boolean("mesh:caps", true)
        .kinds(&["mesh"])
        .doc("The torus' ends when it is sliced."),
    // Bevel Options: the cube's edges, the cylinder's and cone's rims.
    float("mesh:bevel_radius", 0.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:bevel_sides", 20.0).within(1.0, 100.0).kinds(&["mesh"]),
    float("mesh:bevel_top_radius", 0.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:bevel_top_sides", 20.0).within(1.0, 100.0).kinds(&["mesh"]),
    float("mesh:bevel_bottom_radius", 0.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:bevel_bottom_sides", 20.0).within(1.0, 100.0).kinds(&["mesh"]),
    float("mesh:corner_radius", 1.0).at_least(0.0).kinds(&["mesh"]),
    float("mesh:corner_sides", 20.0).within(1.0, 100.0).kinds(&["mesh"]),
    boolean("mesh:top_cap", true).kinds(&["mesh"]),
    boolean("mesh:bottom_cap", true).kinds(&["mesh"]),
    color("mesh:base_color", [0.8, 0.8, 0.8, 1.0])
        .kinds(&["mesh"])
        .doc("Material Assignment > Base Color."),
    float("mesh:roughness", 30.0).within(0.0, 100.0)
        .kinds(&["mesh"])
        .doc("Material Assignment > Roughness, percent."),
    float("mesh:metallic", 30.0).within(0.0, 100.0)
        .kinds(&["mesh"])
        .doc("Material Assignment > Metallic, percent."),
    color("mesh:emission_color", [0.996_078_431_372_55, 0.996_078_431_372_55, 0.996_078_431_372_55, 1.0])
        .kinds(&["mesh"]),
    float("mesh:emission_intensity", 0.0).within(0.0, 100.0)
        .kinds(&["mesh"])
        .doc("Material Assignment > Emission Intensity, percent."),
    int("material:casts_shadows", 0)
        .kinds(VISUAL)
        .doc("AE's Casts Shadows: 0 Off, 1 On, 2 Only (casts, not drawn)."),
    int("material:accepts_shadows", 1)
        .kinds(VISUAL)
        .doc("AE's Accepts Shadows: 0 Off, 1 On, 2 Only (shows only the shadows on it)."),
    boolean("material:accepts_lights", true).kinds(VISUAL),
    // Material Options reflectance (AE-CMP-441), percent.
    float("material:ambient", 100.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:diffuse", 50.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:specular_intensity", 50.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:specular_shininess", 5.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:metal", 100.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:light_transmission", 0.0).within(0.0, 100.0).kinds(VISUAL),
    // Advanced 3D's extra Material Options (AE shows them with that renderer).
    color("material:shadow_color", [0.0, 0.0, 0.0, 1.0]).kinds(VISUAL),
    int("material:appears_in_reflections", 1)
        .kinds(VISUAL)
        .doc("AE's Appears in Reflections: 0 Off, 1 On, 2 Only."),
    float("material:reflection_intensity", 0.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:reflection_sharpness", 100.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:reflection_rolloff", 0.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:transparency", 0.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:transparency_rolloff", 0.0).within(0.0, 100.0).kinds(VISUAL),
    float("material:index_of_refraction", 1.0).within(1.0, 5.0).kinds(VISUAL),
    // Advanced 3D Geometry Options of text and shape layers.
    int("geometry:bevel_style", 1)
        .within(1.0, 4.0)
        .kinds(&["text", "shape"])
        .doc("AE's Bevel Style: 1 None, 2 Angular, 3 Concave, 4 Convex."),
    int("geometry:bevel_direction", 1).within(1.0, 2.0).kinds(&["text", "shape"]),
    float("geometry:bevel_depth", 2.0).within(0.0, 100.0).kinds(&["text", "shape"]),
    float("geometry:hole_bevel_depth", 100.0).within(0.0, 100.0).kinds(&["text", "shape"]),
    float("geometry:extrusion_depth", 0.0).within(0.0, 10000.0)
        .kinds(&["text", "shape"])
        .doc("Pixels (0–10000) the layer is extruded behind its plane."),
];

const SHAPE_GROUP: &[AttrDef] = &[
    vec2("transform:anchor_point", [0.0, 0.0]),
    vec2("transform:position", [0.0, 0.0]),
    vec2("transform:scale", [100.0, 100.0]),
    boolean("transform:scale_unlinked", false),
    float("transform:skew", 0.0).within(-85.0, 85.0),
    float("transform:skew_axis", 0.0),
    float("transform:rotation", 0.0),
    float("transform:opacity", 100.0).within(0.0, 100.0),
    choice("blend_mode", "normal", SHAPE_BLEND)
        .doc("How the group blends with the items below it in the layer."),
];

/// Every built-in schema.
pub static SCHEMAS: &[PrimSchema] = &[
    PrimSchema {
        prim_type: PrimType::PROJECT,
        doc: "Project settings (one per project, /project).",
        attrs: &[
            choice("bit_depth", "16", &["8", "16", "32"]),
            string("working_space").doc("Working color space name; empty = none (AE default)."),
            boolean("linearize", false),
            boolean("blend_colors_using_gamma_1", false),
            choice("time_display", "timecode", &["timecode", "frames"]),
            choice(
                "expression_engine",
                "javascript",
                &["javascript", "extendscript"],
            ),
        ],
    },
    PrimSchema {
        prim_type: PrimType::FOLDER,
        doc: "Project panel folder; also groups a comp's layers (`layers`).",
        attrs: &[string("name"), int("label", 2)],
    },
    PrimSchema {
        prim_type: PrimType::COMP,
        doc: "Composition. Layers live under its `layers` child, topmost first.",
        attrs: &[
            string("name"),
            // Essential Graphics: the template's name (AE motionGraphicsTemplateName).
            string("essential_name"),
            int("width", 1920),
            int("height", 1080),
            AttrDef::new(
                "pixel_aspect",
                ValueType::Float,
                DefaultValue::Float(1.0),
                false,
            ),
            rate("frame_rate", 30, 1),
            boolean("drop_frame", false)
                .doc("Drop-frame timecode (29.97 and 59.94 fps), AE Composition Settings."),
            vec2("resolution", [1.0, 1.0]).fixed().doc(
                "Resolution: every n-th pixel across and down (Full 1, 1; Half 2, 2), AE Composition Settings.",
            ),
            time("duration", 10 * SECOND),
            color("bg_color", BLACK).fixed(),
            time("work_area_start", 0),
            time_none("work_area_duration").doc("None = to the end."),
            time("display_start_time", 0),
            time("poster_time", 0)
                .doc("Composition ▸ Set Poster Time: the frame (comp time) the comp's thumbnail shows."),
            AttrDef::new("guides", ValueType::FloatList, DefaultValue::None, false)
                .doc("Viewer guides: pairs of (0 horizontal / 1 vertical, comp pixels)."),
            boolean("motion_blur", false),
            boolean("frame_blending", false).doc("AE Enable Frame Blending (comp switch)."),
            AttrDef::new(
                "shutter_angle",
                ValueType::Float,
                DefaultValue::Float(180.0),
                false,
            ),
            AttrDef::new(
                "shutter_phase",
                ValueType::Float,
                DefaultValue::Float(-90.0),
                false,
            ),
            int("motion_blur_samples", 16),
            int("motion_blur_adaptive_limit", 128).doc("16–256 (AE-ANI-104)."),
            choice(
                "renderer",
                "classic_3d",
                &["classic_3d", "cinema_4d", "advanced_3d"],
            ),
            boolean("preserve_frame_rate", false),
            boolean("preserve_resolution", false),
            // The comp's own markers locked (the marker menu's Lock Markers).
            boolean("markers_locked", false),
            boolean("hide_shy_layers", false)
                .doc("Timeline: hide layers whose Shy switch is on (AE Hide Shy Layers)."),
            boolean("draft_3d", false).doc("AE Draft 3D: fast 3D previews."),
            int("label", 15),
        ],
    },
    PrimSchema {
        prim_type: PrimType::LAYER,
        doc: "A layer of a comp. Kind-specific attributes list their kinds.",
        attrs: LAYER,
    },
    PrimSchema {
        prim_type: PrimType::SHAPE_GROUP,
        doc: "Shape group (contents of a shape layer or of another group).",
        attrs: SHAPE_GROUP,
    },
    PrimSchema {
        prim_type: PrimType::PATH,
        doc: "Free-form shape path.",
        attrs: &[
            bezier("path"),
            choice("direction", "normal", DIRECTION),
            boolean("roto_bezier", false)
                .fixed()
                .doc("RotoBezier: the tangents follow the vertices."),
        ],
    },
    PrimSchema {
        prim_type: PrimType::RECT,
        doc: "Rectangle path.",
        attrs: &[
            vec2("size", [100.0, 100.0]).at_least(0.0),
            boolean("size_unlinked", false),
            vec2("position", [0.0, 0.0]),
            float("roundness", 0.0).at_least(0.0),
            choice("direction", "normal", DIRECTION),
        ],
    },
    PrimSchema {
        prim_type: PrimType::ELLIPSE,
        doc: "Ellipse path.",
        attrs: &[
            vec2("size", [100.0, 100.0]).at_least(0.0),
            boolean("size_unlinked", false),
            vec2("position", [0.0, 0.0]),
            choice("direction", "normal", DIRECTION),
        ],
    },
    PrimSchema {
        prim_type: PrimType::STAR,
        doc: "Polystar path.",
        attrs: &[
            choice("star_type", "star", &["star", "polygon"]),
            float("points", 5.0).at_least(3.0),
            vec2("position", [0.0, 0.0]),
            float("rotation", 0.0),
            float("inner_radius", 50.0).at_least(0.0),
            float("outer_radius", 100.0).at_least(0.0),
            float("inner_roundness", 0.0),
            float("outer_roundness", 0.0),
            choice("direction", "normal", DIRECTION),
        ],
    },
    PrimSchema {
        prim_type: PrimType::FILL,
        doc: "Solid fill of the paths above it in the group.",
        attrs: &[
            color("color", [1.0, 0.0, 0.0, 1.0]),
            float("opacity", 100.0).within(0.0, 100.0),
            choice("fill_rule", "non_zero", &["non_zero", "even_odd"]),
            choice("blend_mode", "normal", SHAPE_BLEND),
            choice("composite", "below", COMPOSITE),
        ],
    },
    PrimSchema {
        prim_type: PrimType::STROKE,
        doc: "Stroke of the paths above it in the group.",
        attrs: stroke_attrs!(
            [
                color("color", WHITE),
                float("opacity", 100.0).within(0.0, 100.0),
                float("width", 2.0).at_least(0.0),
                choice("line_cap", "butt", &["butt", "round", "projecting"]),
                choice("line_join", "miter", &["miter", "round", "bevel"]),
                float("miter_limit", 4.0).at_least(1.0),
                AttrDef::new("dashes", ValueType::FloatList, DefaultValue::None, true).doc(
                    "dash, gap, dash, gap …: a pattern longer than dash_1 to gap_3 hold; those \
                     win when set."
                ),
            ],
            [
                choice("blend_mode", "normal", SHAPE_BLEND),
                choice("composite", "below", COMPOSITE),
            ]
        ),
    },
    PrimSchema {
        prim_type: PrimType::GRADIENT_FILL,
        doc: "Gradient fill.",
        attrs: &[
            choice("gradient_type", "linear", &["linear", "radial"]),
            vec2("start_point", [0.0, 0.0]),
            vec2("end_point", [100.0, 0.0]),
            float("highlight_length", 0.0).within(-100.0, 100.0),
            float("highlight_angle", 0.0),
            vec2("gradient_scale", [100.0, 100.0])
                .doc("Percent, about the group's origin; after it the rotation."),
            float("gradient_rotation", 0.0).doc("Degrees, about the group's origin."),
            AttrDef::new("colors", ValueType::FloatList, DefaultValue::None, true).doc(
                "AE layout: [pos, r, g, b] per color stop, then [pos, alpha] per opacity stop; \
                 with opacity_stops set, then the midpoint (0–1 of the gap, 0.5 even) of each \
                 pair of neighbouring color stops and opacity stops (bae_model::gradient).",
            ),
            int("color_stops", 2),
            int("opacity_stops", 0).doc(
                "Opacity stops in colors when midpoints follow them; 0: all the rest, no midpoints.",
            ),
            float("opacity", 100.0).within(0.0, 100.0),
            choice("fill_rule", "non_zero", &["non_zero", "even_odd"]),
            choice("blend_mode", "normal", SHAPE_BLEND),
            choice("composite", "below", COMPOSITE),
        ],
    },
    PrimSchema {
        prim_type: PrimType::GRADIENT_STROKE,
        doc: "Gradient stroke.",
        attrs: stroke_attrs!(
            [
                choice("gradient_type", "linear", &["linear", "radial"]),
                vec2("start_point", [0.0, 0.0]),
                vec2("end_point", [100.0, 0.0]),
                float("highlight_length", 0.0).within(-100.0, 100.0),
                float("highlight_angle", 0.0),
                vec2("gradient_scale", [100.0, 100.0]),
                float("gradient_rotation", 0.0),
                AttrDef::new("colors", ValueType::FloatList, DefaultValue::None, true),
                int("color_stops", 2),
                int("opacity_stops", 0),
                float("opacity", 100.0).within(0.0, 100.0),
                float("width", 2.0).at_least(0.0),
                choice("line_cap", "butt", &["butt", "round", "projecting"]),
                choice("line_join", "miter", &["miter", "round", "bevel"]),
                float("miter_limit", 4.0).at_least(1.0),
            ],
            [
                choice("blend_mode", "normal", SHAPE_BLEND),
                choice("composite", "below", COMPOSITE),
            ]
        ),
    },
    PrimSchema {
        prim_type: PrimType::SHAPE_OPERATOR,
        doc: "Path operator applied to the paths above it in the group.",
        attrs: &[
            choice(
                "operator",
                "trim",
                &[
                    "merge",
                    "trim",
                    "repeater",
                    "offset",
                    "round_corners",
                    "twist",
                    "pucker_bloat",
                    "wiggle_paths",
                    "zig_zag",
                    "wiggle_transform",
                ],
            ),
            choice(
                "merge:mode",
                "merge",
                &["merge", "add", "subtract", "intersect", "exclude"],
            ),
            float("trim:start", 0.0).within(0.0, 100.0),
            float("trim:end", 100.0).within(0.0, 100.0),
            float("trim:offset", 0.0),
            choice(
                "trim:mode",
                "simultaneously",
                &["simultaneously", "individually"],
            ),
            float("repeater:copies", 1.0).at_least(0.0),
            float("repeater:offset", 0.0),
            choice("repeater:composite", "below", COMPOSITE),
            vec2("repeater:position", [0.0, 0.0]),
            vec2("repeater:scale", [100.0, 100.0]),
            boolean("repeater:scale_unlinked", false),
            float("repeater:rotation", 0.0),
            float("repeater:start_opacity", 100.0).within(0.0, 100.0),
            float("repeater:end_opacity", 100.0).within(0.0, 100.0),
            float("offset:amount", 10.0),
            float("round_corners:radius", 10.0).at_least(0.0),
            float("twist:angle", 10.0),
            float("pucker_bloat:amount", 10.0),
            float("offset:line_join", 1.0).within(1.0, 3.0),
            float("offset:miter_limit", 4.0).at_least(1.0),
            float("offset:copies", 1.0).at_least(0.0),
            float("offset:copy_offset", 1.0),
            float("wiggle_paths:size", 10.0).at_least(0.0),
            float("wiggle_paths:detail", 10.0).within(0.0, 100.0),
            float("wiggle_paths:points", 1.0).within(1.0, 2.0),
            float("wiggle_paths:frequency", 2.0),
            float("wiggle_paths:correlation", 50.0).within(0.0, 100.0),
            float("wiggle_paths:temporal_phase", 0.0),
            float("wiggle_paths:spatial_phase", 0.0),
            float("wiggle_paths:seed", 0.0).within(0.0, 10000.0),
            float("wiggle_transform:frequency", 2.0),
            float("wiggle_transform:correlation", 50.0).within(0.0, 100.0),
            float("wiggle_transform:temporal_phase", 0.0),
            float("wiggle_transform:spatial_phase", 0.0),
            float("wiggle_transform:seed", 0.0).within(0.0, 10000.0),
            // How far each goes at the noise's 1 (AE-SHP-039).
            vec2("wiggle_transform:anchor_point", [0.0; 2]),
            vec2("wiggle_transform:position", [0.0; 2]),
            vec2("wiggle_transform:scale", [0.0; 2]),
            float("wiggle_transform:rotation", 0.0),
            float("zig_zag:size", 5.0).at_least(0.0),
            float("zig_zag:detail", 10.0).within(0.0, 100.0),
            float("zig_zag:points", 1.0).within(1.0, 2.0),
            vec2("twist:center", [0.0; 2]),
            vec2("repeater:anchor_point", [0.0; 2]),
        ],
    },
    PrimSchema {
        prim_type: PrimType::MASK,
        doc: "Layer mask, in layer space.",
        attrs: &[
            string("name"),
            bezier("path"),
            choice(
                "mode",
                "add",
                &[
                    "none",
                    "add",
                    "subtract",
                    "intersect",
                    "lighten",
                    "darken",
                    "difference",
                ],
            ),
            boolean("inverted", false),
            vec2("feather", [0.0, 0.0]).within(0.0, 32000.0),
            choice("motion_blur", "same_as_layer", &["same_as_layer", "on", "off"])
                .fixed()
                .doc("Layer > Mask > Motion Blur: blur the mask's own animation with the layer's switch, always (with the comp's), or never."),
            choice("feather_falloff", "smooth", &["smooth", "linear"])
                .fixed()
                .doc("Layer > Mask > Feather Falloff: the ramp of variable-width feather points."),
            float("opacity", 100.0).within(0.0, 100.0),
            float("expansion", 0.0).within(-32000.0, 32000.0),
            color("color", [1.0, 1.0, 0.0, 1.0]).fixed(),
            boolean("locked", false),
            boolean("roto_bezier", false)
                .fixed()
                .doc("RotoBezier: the tangents follow the vertices."),
        ],
    },
    PrimSchema {
        prim_type: PrimType::EFFECT,
        doc: "Effect instance. Parameters are `param:NNNN` (see bae_model::effect).",
        attrs: &[
            string("match_name").doc("Effect identity, e.g. ADBE Gaussian Blur 2; required."),
            string("name"),
            boolean("enabled", true),
            prim_ref(crate::effect::MASK_ATTR).doc(
                "Compositing Options > Masks: a mask of the layer the effect is limited to (AE's Mask Reference 1). The effect's result shows inside it and the layer as it was outside; the mask no longer masks the layer, even with the effect switched off.",
            ),
            string("plugin:id").doc("Plugin that provides the effect (none = built-in)."),
            string("plugin:version"),
            AttrDef::new(crate::effect::STATE_ATTR, ValueType::Bytes, DefaultValue::None, false)
                .doc("Opaque per-instance plugin state (AE sequence data)."),
            string(crate::effect::DEFINITION_ATTR)
                .fixed()
                .doc("A pseudo effect's own definition (EffectDef as JSON), from the project or preset that brought it."),
            string("sound:part")
                .doc("On a clip's sound: which switch of Essential Sound it belongs to; it goes with that."),
            float("sound:amount", 5.0).fixed().doc("How much of it, 0 to 10."),
            string("sound:preset"),
        ],
    },
    PrimSchema {
        prim_type: PrimType::MOTION_TRACKER,
        doc: "A motion tracker in a layer's trackers folder.",
        attrs: &[
            string("name"),
            choice(
                "track_type",
                "transform",
                &["transform", "stabilize", "parallel", "perspective", "raw"],
            ),
            boolean("position", true).fixed(),
            boolean("rotation", false).fixed(),
            boolean("scale", false).fixed(),
            choice("channel", "luminance", &["rgb", "luminance", "saturation"]),
            float("enhance_radius", 2.0).fixed(),
            boolean("track_fields", false).fixed(),
            boolean("subpixel", true).fixed(),
            boolean("adapt", false).fixed(),
            choice("enhance", "none", &["none", "blur", "sharpen"]),
            choice(
                "low_confidence",
                "continue",
                &["continue", "stop", "extrapolate", "adapt"],
            ),
            float("threshold", 80.0).fixed(),
            prim_ref("target"),
            string("target_property"),
            vec2("origin", [0.0; 2]).fixed(),
        ],
    },
    PrimSchema {
        prim_type: PrimType::TRACK_POINT,
        doc: "A feature and its search window in source-layer pixels.",
        attrs: &[
            string("name"),
            vec2("feature_center", [0.0; 2]),
            vec2("feature_size", [16.0; 2]),
            vec2("search_offset", [0.0; 2]),
            vec2("search_size", [64.0; 2]),
            float("confidence", 100.0).within(0.0, 100.0),
            vec2("attach_point", [0.0; 2]),
            vec2("attach_offset", [0.0; 2]),
        ],
    },
    PrimSchema {
        prim_type: PrimType::PAINT_STROKE,
        doc: "A paint stroke under a Paint effect (AE's Brush / Clone / Eraser strokes), \
              in effect input pixels, shown from `in_point` to `out_point` (layer time).",
        attrs: &[
            string("name"),
            boolean("enabled", true).fixed(),
            choice("tool", "brush", &["brush", "clone", "eraser"]).fixed(),
            bezier("path").doc("The stroke's path in composition pixels for shapes and text, layer pixels otherwise."),
            float("start", 0.0).within(0.0, 100.0).doc("Percent of the path drawn from."),
            float("end", 100.0).within(0.0, 100.0).doc("Percent of the path drawn to (Write On animates it)."),
            color("color", [1.0, 1.0, 1.0, 1.0]),
            float("diameter", 10.0).within(1.0, 2500.0),
            float("angle", 0.0),
            float("hardness", 100.0).within(0.0, 100.0),
            float("roundness", 100.0).within(0.0, 100.0),
            float("spacing", 25.0).within(1.0, 1000.0),
            choice("channels", "rgba", &["rgba", "rgb", "alpha"]),
            float("opacity", 100.0).within(0.0, 100.0),
            float("flow", 100.0).within(0.0, 100.0),
            choice("mode", "normal", BLEND_MODES),
            choice(
                "erase",
                "layer_and_paint",
                &["layer_and_paint", "paint", "last_stroke"],
            )
            .fixed(),
            prim_ref("clone:source").doc("Clone Stamp: the source layer (none = this layer)."),
            vec2("clone:offset", [0.0, 0.0]).doc("Clone Stamp: where the source is sampled, relative to the path (AE's Clone Position)."),
            time("clone:time", 0).within(-10_800.0, 10_800.0).doc("Clone Stamp: the source time (Lock Source Time)."),
            time("clone:time_shift", 0).within(-10_800.0, 10_800.0).doc("Clone Stamp: source time offset."),
            boolean("clone:lock_time", false).fixed(),
            vec2("transform:anchor_point", [0.0, 0.0]),
            vec2("transform:position", [0.0, 0.0]),
            vec2("transform:scale", [100.0, 100.0]),
            float("transform:rotation", 0.0),
            time("in_point", 0).fixed(),
            time("out_point", 0).fixed(),
            pairs("timing").doc("When the brush passed each vertex of the path: pairs of the time (0 to 1 over the drawing) and the vertex's number (none: at an even speed). Start and End are percent of this time."),
            pairs("pressure:diameter").doc("What the pen made of the diameter: pairs of the time (as `timing`) and a factor (none: 1)."),
            pairs("pressure:opacity").doc("What the pen made of the opacity, as `pressure:diameter`."),
            pairs("pressure:flow").doc("What the pen made of the flow, as `pressure:diameter`."),
            pairs("pressure:angle").doc("What the pen made of the angle, as `pressure:diameter`."),
            pairs("pressure:roundness").doc("What the pen made of the roundness, as `pressure:diameter`."),
        ],
    },
    PrimSchema {
        prim_type: PrimType::PUPPET_PIN,
        doc: "A pin under a Puppet effect (AE's Puppet Position / Starch / Overlap \
              pins), in effect input pixels. Records where it was placed on the mesh (`rest`) and \
              where it pulls that point (`position`).",
        attrs: &[
            string("name"),
            choice(
                "pin_type",
                "position",
                &["position", "starch", "bend", "advanced", "overlap"],
            )
            .fixed(),
            vec2("rest", [0.0, 0.0])
                .fixed()
                .doc("Where the pin was placed in composition pixels for shapes and text, layer pixels otherwise."),
            vec2("position", [0.0, 0.0]).doc("Where the pin pulls its point, in the same coordinates as rest."),
            float("scale", 100.0).within(-10_000.0, 10_000.0),
            float("rotation", 0.0),
            float("amount", 0.3).doc("Starch: how stiff the mesh is around the pin."),
            float("extent", 15.0).at_least(0.0).doc("Starch and Overlap: reach in pixels."),
            float("in_front", 0.0).doc("Overlap: higher draws in front."),
            string("mesh").fixed().doc("The name of the mesh the pin is on in the After Effects project it is from (none: Mesh 1)."),
        ],
    },
    PrimSchema {
        prim_type: PrimType::ESSENTIAL_PROPERTY,
        doc: "A property of a prim inside the comp, published in its Essential Graphics list under `name` (a pre-comp layer showing the comp overrides it with `essential:<this prim's name>`).",
        attrs: &[
            prim_ref("target"),
            string("target_attr"),
            string("name"),
        ],
    },
    PrimSchema {
        prim_type: PrimType::ESSENTIAL_GROUP,
        doc: "A named group of essential properties and comments.",
        attrs: &[string("name")],
    },
    PrimSchema {
        prim_type: PrimType::ESSENTIAL_COMMENT,
        doc: "A comment in the Essential Graphics list (`name` is its text).",
        attrs: &[string("name")],
    },
    PrimSchema {
        prim_type: PrimType::MARKER,
        doc: "Marker of a comp, layer, sequence or source (a layer's in layer time, a source's in source time).",
        attrs: &[
            string("name").doc("Sequences and sources; the others have a comment only."),
            time("time", 0),
            time("duration", 0),
            string("comment"),
            string("chapter"),
            string("url"),
            string("frame_target"),
            string("cue_point_name"),
            int("label", 0),
            boolean("protected_region", false),
            // Layer markers: Segmentation Marker instead of Comment Marker (AE 26).
            boolean("segment", false),
            // Of sequences and sources.
            choice(
                "marker:type",
                "comment",
                &["comment", "chapter", "segmentation", "web_link", "flash_cue"],
            ),
            string("marker:cue_points").doc("Names and values of a Flash cue point, a JSON object."),
        ],
    },
    PrimSchema {
        prim_type: PrimType::TEXT_ANIMATOR,
        doc: "Text animator: properties applied through its selectors.",
        attrs: &[
            string("name"),
            vec3("animator:anchor_point", [0.0, 0.0, 0.0]),
            vec3("animator:position", [0.0, 0.0, 0.0]),
            vec3("animator:scale", [100.0, 100.0, 100.0]),
            boolean("animator:scale_unlinked", false),
            float("animator:skew", 0.0).within(-70.0, 70.0),
            float("animator:skew_axis", 0.0),
            // Per-character 3D: X and Y Rotation; Rotation is then Z (AE).
            float("animator:rotation_x", 0.0),
            float("animator:rotation_y", 0.0),
            float("animator:rotation", 0.0),
            float("animator:opacity", 100.0).within(0.0, 100.0),
            color("animator:fill_color", WHITE),
            // Degrees; saturation and brightness in percent (AE-TXT-062).
            float("animator:fill_hue", 0.0),
            float("animator:fill_saturation", 0.0).within(-100.0, 100.0),
            float("animator:fill_brightness", 0.0).within(-100.0, 100.0),
            float("animator:fill_opacity", 100.0).within(0.0, 100.0),
            color("animator:stroke_color", WHITE),
            float("animator:stroke_hue", 0.0),
            float("animator:stroke_saturation", 0.0).within(-100.0, 100.0),
            float("animator:stroke_brightness", 0.0).within(-100.0, 100.0),
            float("animator:stroke_opacity", 100.0).within(0.0, 100.0),
            float("animator:stroke_width", 0.0).within(-1000.0, 1000.0),
            // On which sides of a character its tracking goes (AE-TXT-064).
            choice(
                "animator:tracking_type",
                "before_and_after",
                &["before_and_after", "before", "after"],
            )
            .animated(),
            float("animator:tracking", 0.0),
            // Percent of the line kept in place as tracking grows (AE-TXT-064).
            // Unset, the side the text is aligned to stays.
            float("animator:line_anchor", 0.0).within(0.0, 100.0),
            // Pixels in x and y (AE-TXT-065).
            vec2("animator:line_spacing", [0.0, 0.0]),
            // AE-TXT-066: wrap within letters / digits, or across Unicode.
            choice(
                "animator:character_range",
                "preserve_case_digits",
                &["preserve_case_digits", "full_unicode"],
            ),
            // AE-TXT-066: where a replaced character sits in the room of the
            // one it stands for; `adjust_kerning` gives it its own.
            choice(
                "animator:character_alignment",
                "left_or_top",
                &["left_or_top", "center", "right_or_bottom", "adjust_kerning"],
            ),
            float("animator:character_value", 0.0).within(0.0, 65535.0),
            float("animator:character_offset", 0.0).within(-65535.0, 65535.0),
            // Horizontal and vertical blur radius, pixels (AE: Blur).
            vec2("animator:blur", [0.0, 0.0]).within(0.0, 10000.0),
        ],
    },
    PrimSchema {
        prim_type: PrimType::TEXT_SELECTOR,
        doc: "Text selector of an animator.",
        attrs: &[
            choice("selector_type", "range", &["range", "wiggly", "expression"]),
            float("start", 0.0).within(-100.0, 100.0),
            float("end", 100.0).within(-100.0, 100.0),
            float("offset", 0.0).within(-100.0, 100.0),
            choice("units", "percentage", &["percentage", "index"]),
            choice(
                "based_on",
                "characters",
                &[
                    "characters",
                    "characters_excluding_spaces",
                    "words",
                    "lines",
                ],
            ),
            choice(
                "mode",
                "add",
                &["add", "subtract", "intersect", "min", "max", "difference"],
            )
            .animated(),
            float("amount", 100.0).within(-100.0, 100.0),
            // Expression Selector: the Amount its expression drives, per axis
            // (AE's three values; `amount` holds it in older projects).
            vec3("expression_amount", [100.0, 100.0, 100.0]).within(-100.0, 100.0),
            choice(
                "shape",
                "square",
                &[
                    "square",
                    "ramp_up",
                    "ramp_down",
                    "triangle",
                    "round",
                    "smooth",
                ],
            ),
            float("smoothness", 100.0).within(0.0, 100.0),
            float("ease_high", 0.0).within(-100.0, 100.0),
            float("ease_low", 0.0).within(-100.0, 100.0),
            boolean("randomize_order", false),
            int("random_seed", 0).within(0.0, 10000.0).animated(),
            // Wiggly Selector (AE-TXT-075); percent, Hz, degrees.
            float("max_amount", 100.0).within(-100.0, 100.0),
            float("min_amount", -100.0).within(-100.0, 100.0),
            float("wiggles_per_second", 2.0),
            float("correlation", 50.0).within(0.0, 100.0),
            float("temporal_phase", 0.0),
            float("spatial_phase", 0.0),
            boolean("lock_dimensions", false).animated(),
        ],
    },
    PrimSchema {
        prim_type: PrimType::ASSET,
        doc: "Footage, solid or placeholder item of the project panel.",
        attrs: &[
            string("name"),
            choice(
                "kind",
                "footage",
                &[
                    "footage",
                    "solid",
                    "placeholder",
                    "sequence",
                    "model",
                    "vector",
                    "data",
                    "adjustment",
                    "generator",
                    "subclip",
                ],
            )
            .doc("sequence: a picture sequence. An edit is a Sequence prim."),
            string("generator:type").doc("generator: which picture (bars, black, countdown …)."),
            prim_ref("subclip:of").doc("subclip: the asset it is a part of."),
            time_none("subclip:in"),
            time_none("subclip:out").doc("Exclusive."),
            boolean("subclip:restrict", false)
                .doc("subclip: clips of it cannot be made longer than it is."),
            string("offline:original").doc("Its file was taken from it (Make Offline): where that was."),
            string("file:relative"),
            string("file:original"),
            int("file:size", 0),
            int("file:mtime", 0),
            string("file:hash"),
            time_none("file:trim_start").doc(
                "Packaged trimmed clip: time of the item at the file's first frame (bae-package video trimming).",
            ),
            int("width", 0),
            int("height", 0),
            rate("frame_rate", 30, 1),
            time_none("duration"),
            AttrDef::new(
                "pixel_aspect",
                ValueType::Float,
                DefaultValue::Float(1.0),
                false,
            ),
            choice(
                "alpha_mode",
                "straight",
                &["straight", "premultiplied", "ignore"],
            ),
            color("premultiply_color", BLACK).fixed(),
            boolean("invert_alpha", false).doc("Interpret Footage: Invert Alpha."),
            choice("linear_light", "on_32bpc", &["on_32bpc", "off", "on"]).doc(
                "Interpret Footage: Interpret As Linear Light. On for 32 bpc: files of float pixels (EXR, float TIFF).",
            ),
            string("color_space"),
            boolean("has_video", true),
            boolean("has_audio", false),
            color("solid_color", [0.5, 0.5, 0.5, 1.0]).fixed(),
            int("loop", 1),
            int("sequence:first_frame", 0),
            string("sequence:pattern").doc("e.g. name_####.png"),
            boolean("sequence:part", false).doc(
                "Only the frames from the first one on, as many as the item is long, were asked for: read again it stays that part.",
            ),
            int("label", 4),
            AttrDef::new("guides", ValueType::FloatList, DefaultValue::None, false).doc(
                "Footage and Layer viewer guides: pairs of (0 horizontal / 1 vertical, item pixels).",
            ),
            string("model:clips").doc(
                "3D model items: the animations in the file, a JSON list of [name, seconds]; a layer plays one by its model:clip.",
            ),
            string("model:pictures").doc(
                "3D model items: a folder its pictures are looked for in, by name, when they are not where the file says.",
            ),
            AttrDef::new("model:anchor", ValueType::Vec3, DefaultValue::None, false).doc(
                "3D model items: the Anchor Point AE gives a new layer of the model, the centre of its box (512 comp pixels per model unit), or the origin of the file's only top node.",
            ),
            boolean("model:top_in_layer", false).doc(
                "3D model items: a file with one top node goes without that node's transform, which its layers have as their own (AE). Off in projects from before 0.2.4.",
            ),
            AttrDef::new("model:position", ValueType::Vec3, DefaultValue::None, false).doc(
                "3D model items: where the file's only top node puts a new layer, in pixels from the middle of the comp.",
            ),
            AttrDef::new("model:scale", ValueType::Vec3, DefaultValue::None, false)
                .doc("3D model items: the scale of the file's only top node, in percent."),
            AttrDef::new("model:orientation", ValueType::Vec3, DefaultValue::None, false)
                .doc("3D model items: how the file's only top node is turned, in degrees."),
        ],
    },
    PrimSchema {
        prim_type: PrimType::ARTBOARD,
        doc: "Artboard of a drawing. The artwork is in the drawing's layers, not in it.",
        attrs: &[
            string("name"),
            vec2("size", [1920.0, 1080.0]).doc("Points."),
            vec2("origin", [0.0, 0.0]).doc("Its top left corner in the drawing."),
        ],
    },
    draw::DRAWING,
    draw::ART_LAYER,
    draw::ART_GROUP,
    draw::ART_PATH,
    draw::ART_TEXT,
    draw::ART_IMAGE,
    draw::ART_INSTANCE,
    draw::ART_MESH,
    draw::ART_MASK,
    draw::SYMBOL,
    draw::SWATCH,
    draw::PATTERN,
    draw::BRUSH,
    draw::GRAPHIC_STYLE,
    draw::TEXT_STYLE,
    photo::PHOTO,
    photo::PHOTO_LAYER,
    photo::PHOTO_MASK,
    photo::PHOTO_PATH,
    photo::PHOTO_CHANNEL,
    photo::PHOTO_COMP,
    photo::PHOTO_GUIDE,
    photo::PHOTO_SLICE,
    photo::PHOTO_NOTE,
    PrimSchema {
        prim_type: PrimType::BOARD,
        doc: "Storyboard (framework only).",
        attrs: &[string("name")],
    },
    PrimSchema {
        prim_type: PrimType::PANEL,
        doc: "Storyboard panel (framework only).",
        attrs: &[
            string("name"),
            prim_ref("image"),
            time("duration", 2 * SECOND),
            string("dialogue"),
            string("action"),
            string("camera_notes"),
            prim_ref("shot"),
        ],
    },
    PrimSchema {
        prim_type: PrimType::SHOT,
        doc: "Shot ID linking panels, motion comps and edit clips (framework only).",
        attrs: &[string("name"), string("code"), prim_ref("comp")],
    },
    PrimSchema {
        prim_type: PrimType::SEQUENCE,
        doc: "An edit. Its tracks are its children, from the bottom up: V1, V2 …, then A1, A2 …; sequence markers live under `markers`.",
        attrs: &[
            string("name"),
            int("label", 6),
            rate("frame_rate", 24, 1),
            int("width", 1920),
            int("height", 1080),
            float("pixel_aspect", 1.0).fixed(),
            time("start_timecode", 0).doc("The timecode of its first frame, as time."),
            time_none("mark_in"),
            time_none("mark_out").doc("Exclusive."),
            time_none("work_in").doc("Work area of the timeline; none = all of it."),
            time_none("work_out"),
            int("audio_sample_rate", 48_000),
            choice(
                "audio:master_format",
                "stereo",
                &["mono", "stereo", "5.1", "multichannel"],
            ),
            int("audio:master_channels", 2).doc("For multichannel."),
            boolean("multicam", false)
                .doc("Its video tracks are cameras: new clips of it show one at a time."),
            boolean("multicam:switches_audio", false)
                .doc("Each camera has its own sound, which changes with the picture."),
            AttrDef::new("guides", ValueType::FloatList, DefaultValue::None, false)
                .doc("Monitor guides: pairs of (0 horizontal / 1 vertical, sequence pixels)."),
        ],
    },
    PrimSchema {
        prim_type: PrimType::TRACK,
        doc: "A track of a sequence. Clips are its children; their order counts only where two overlap: the later one shows.",
        attrs: &[
            string("name").doc("None: V1, A1 … by its place."),
            choice(
                "track_kind",
                "video",
                &["video", "audio", "caption", "submix", "master"],
            ),
            boolean("enabled", true).doc("Video: Toggle Track Output."),
            boolean("muted", false),
            boolean("solo", false),
            boolean("locked", false),
            boolean("sync_lock", true),
            choice(
                "audio:channel_format",
                "standard",
                &["standard", "mono", "stereo", "5.1", "adaptive"],
            ),
            // Keyframes in sequence time.
            float("audio:level", 0.0).within(f64::NEG_INFINITY, CLIP_DB),
            float("audio:pan", 0.0).within(-100.0, 100.0),
            choice(
                "caption:format",
                "subtitle",
                &["subtitle", "cea608", "cea708", "teletext", "op42", "op47"],
            ),
            string("caption:language").doc("Such as zh-CN."),
            CAPTION_STYLE,
            CAPTION_AREA,
            CAPTION_OFFSET,
            CAPTION_SHADOW[0],
            CAPTION_SHADOW[1],
            CAPTION_SHADOW[2],
            CAPTION_SHADOW[3],
            CAPTION_SHADOW[4],
            CAPTION_SHADOW[5],
        ],
    },
    PrimSchema {
        prim_type: PrimType::CLIP,
        doc: "A piece of a source on a track. It begins at `anchor` + `head`, ends at `anchor` + `tail` and shows `anchor_source` + (t - `anchor`) * speed at sequence time t, backwards when `reverse`d. Everything an editor does changes one of these: moving `anchor`, slipping `anchor_source`, trimming `head` or `tail`. Keyframes are in source time. Only bae_edit::query computes with them.",
        attrs: &[
            string("name"),
            prim_ref("source").doc("An asset, a comp, a sequence, a storyboard panel, or a drawing, artboard or art layer."),
            prim_ref(crate::document::BOARD).doc("Of a drawing or an art layer: which artboard; none: the first."),
            time("anchor", 0).doc("Sequence time."),
            time("anchor_source", 0).doc("The source time shown at the anchor; may be negative."),
            time("head", 0).doc("From the anchor to where the clip begins."),
            time("tail", SECOND).doc("From the anchor to where the clip ends (exclusive)."),
            float("speed", 100.0).fixed().doc("Percent, more than 0."),
            boolean("reverse", false),
            boolean("enabled", true),
            string("link").doc("Clips with the same one are linked."),
            string("group").doc("Clips with the same one are grouped."),
            AttrDef::new("label", ValueType::Int, DefaultValue::None, false)
                .doc("None: the source's."),
            pairs("source_channels").doc("Audio: which channels of the source, from 0. None: all."),
            prim_ref("shot"),
            prim_ref("rendered:original").doc("Render and Replace: what it showed before."),
            time("rendered:from", 0).doc("The time of that with which its film begins."),
            boolean("multicam", false).doc("Shows one video track of the sequence it is of."),
            prim_ref("multicam:angle").doc("That track; none = the lowest."),
            prim_ref("multicam:audio_angle").doc("None: the sound of the whole sequence."),
            // Motion, in the sequence's pixels.
            AttrDef::new("transform:position", ValueType::Vec2, DefaultValue::None, true)
                .doc("None: the middle of the sequence."),
            vec2("transform:scale", [100.0, 100.0]),
            boolean("transform:uniform_scale", true),
            float("transform:rotation", 0.0),
            AttrDef::new("transform:anchor_point", ValueType::Vec2, DefaultValue::None, true)
                .doc("In the source's pixels. None: its middle."),
            float("transform:anti_flicker", 0.0).within(0.0, 1.0),
            float("crop:left", 0.0).within(0.0, 100.0),
            float("crop:top", 0.0).within(0.0, 100.0),
            float("crop:right", 0.0).within(0.0, 100.0),
            float("crop:bottom", 0.0).within(0.0, 100.0),
            float("transform:opacity", 100.0).within(0.0, 100.0),
            choice("blend_mode", "normal", BLEND_MODES),
            choice("fit", "none", &["none", "scale_to_frame"]),
            float("audio:gain", 0.0).fixed().doc("dB, before the level."),
            choice(
                "audio:kind",
                "none",
                &["none", "dialogue", "music", "sfx", "ambience"],
            )
            .doc("What a sound is, for Essential Sound."),
            float("audio:level", 0.0)
                .within(f64::NEG_INFINITY, CLIP_DB)
                .doc("dB."),
            float("audio:pan", 0.0).within(-100.0, 100.0),
            choice(
                "frame_interp",
                "frame_sampling",
                &["frame_sampling", "frame_blend", "optical_flow"],
            ),
            boolean("maintain_pitch", false),
            choice("frame_hold", "none", &["none", "in", "out", "time"])
                .doc("One frame all along: the first the clip has, its last, or the one at `frame_hold:time`."),
            time("frame_hold:time", 0).doc("Source time."),
            boolean("time:remap_enabled", false),
            AttrDef::new("time:remap", ValueType::Time, DefaultValue::None, true)
                .doc("The source time shown where the clip would show the key's time."),
            string("caption:text").doc("On a caption track: what it says. It has no source then."),
            CAPTION_STYLE,
            CAPTION_AREA,
            CAPTION_OFFSET,
            CAPTION_SHADOW[0],
            CAPTION_SHADOW[1],
            CAPTION_SHADOW[2],
            CAPTION_SHADOW[3],
            CAPTION_SHADOW[4],
            CAPTION_SHADOW[5],
        ],
    },
    PrimSchema {
        prim_type: PrimType::TRANSITION,
        doc: "How a clip comes (`transition_in`, with the clip before it where one ends there) or goes (`transition_out`, by itself).",
        attrs: &[
            string("match_name").doc("Which one, in the effect registry."),
            time("before", 0).doc("How long before the cut it begins."),
            time("after", 0).doc("How long after the cut it ends."),
            choice("sides", "both", &["both", "own"])
                .doc("own: the clip on the other side of the cut is not part of it."),
            float("start_percent", 0.0).fixed().within(0.0, 100.0),
            float("end_percent", 100.0).fixed().within(0.0, 100.0),
            boolean("reverse", false),
            string("plugin:id"),
            string("plugin:version"),
            AttrDef::new(crate::effect::STATE_ATTR, ValueType::Bytes, DefaultValue::None, false),
        ],
    },
];

/// Text animator attributes of variable font axes: `animator:axis:<tag>`
/// (`animator:axis:wght`), each an offset in the axis's units (AE's Font
/// Axis properties, at most 8 axes per layer).
pub const TEXT_AXIS_PREFIX: &str = "animator:axis:";

/// How a layer turns by itself: what its `auto_orient` says or, without one,
/// what AE has a new layer of its kind do: a light or a camera (not a one-node
/// one) looks at its point of interest. (Only spot and parallel lights turn for
/// it.) `value`: what the layer says of an attribute itself. The picture, AE
/// projects and scripts all go by it.
pub fn auto_orient<'a>(value: impl Fn(&str) -> Option<&'a str>) -> &'a str {
    let looks = || match value("kind") {
        Some("camera") => value("camera:type") != Some("one_node"),
        Some("light") => true,
        _ => false,
    };
    value("auto_orient").unwrap_or_else(|| match looks() {
        true => "towards_point_of_interest",
        false => "off",
    })
}

/// Schema of a built-in prim type.
pub fn prim_schema(prim_type: &PrimType) -> Option<&'static PrimSchema> {
    SCHEMAS.iter().find(|s| &s.prim_type == prim_type)
}

/// Definition of one attribute of a prim type (layer transforms included).
pub fn attr_def(prim_type: &PrimType, attr: &str) -> Option<&'static AttrDef> {
    let own = prim_schema(prim_type)?.attrs;
    let all = shared(prim_type).into_iter().chain([own]).flatten();
    all.into_iter()
        .find(|a| a.name == attr)
        .or_else(|| draw::more(prim_type, attr))
}

/// Attributes that prims of a few types have in common, beside those in their schema.
fn shared(prim_type: &PrimType) -> [&'static [AttrDef]; 2] {
    if *prim_type == PrimType::LAYER {
        return [LAYER_TRANSFORM, &[]];
    }
    let of_artwork = draw::shared(prim_type);
    match photo::shared(prim_type) {
        [] => of_artwork,
        more => [more, of_artwork[1]],
    }
}

/// All attributes of a prim type (for layers: transform first, then the rest; of artwork those
/// of its first fill and stroke).
pub fn attr_defs(prim_type: &PrimType) -> Vec<&'static AttrDef> {
    let mut out: Vec<&'static AttrDef> = shared(prim_type).into_iter().flatten().collect();
    if let Some(s) = prim_schema(prim_type) {
        out.extend(s.attrs.iter());
    }
    out
}

/// Check a value against the schema. Unknown types and attributes (plugin types,
/// `ae:` / `param:` / custom attributes) are accepted. An `int` is accepted where a
/// `float` is expected; enum tokens must be one of the options.
pub fn check_value(
    path: &PrimPath,
    prim_type: Option<&PrimType>,
    attr: &str,
    value: &Value,
) -> Result<()> {
    let Some(def) = prim_type.and_then(|t| attr_def(t, attr)) else {
        return Ok(());
    };
    let got = value.value_type();
    let ok = got == def.value_type
        || (def.value_type == ValueType::Float && got == ValueType::Int)
        || (def.value_type == ValueType::PrimRef && got == ValueType::AssetRef);
    if !ok {
        return Err(ModelError::TypeMismatch {
            path: path.clone(),
            attr: attr.to_owned(),
            expected: format!("{:?}", def.value_type).to_lowercase(),
            got: format!("{got:?}").to_lowercase(),
        });
    }
    if let (Value::Enum(token), false) = (value, def.options.is_empty())
        && !def.options.contains(&token.as_str())
    {
        return Err(ModelError::TypeMismatch {
            path: path.clone(),
            attr: attr.to_owned(),
            expected: format!("one of {}", def.options.join(", ")),
            got: token.clone(),
        });
    }
    Ok(())
}

/// Whether keyframes/expressions are allowed (unknown attributes: yes).
pub fn is_animatable(prim_type: Option<&PrimType>, attr: &str) -> bool {
    prim_type
        .and_then(|t| attr_def(t, attr))
        .is_none_or(|d| d.animatable)
}

#[derive(Serialize)]
struct AttrJson {
    name: &'static str,
    #[serde(rename = "type")]
    value_type: ValueType,
    #[serde(skip_serializing_if = "Option::is_none")]
    default: Option<Value>,
    animatable: bool,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    options: &'static [&'static str],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    kinds: &'static [&'static str],
    /// `null`: no limit on that side.
    #[serde(skip_serializing_if = "Option::is_none")]
    range: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "str::is_empty")]
    doc: &'static str,
}

/// All schemas as JSON (for agents, the UI property panel and docs).
pub fn to_json() -> serde_json::Value {
    let types: Vec<serde_json::Value> = SCHEMAS
        .iter()
        .map(|s| {
            let attrs: Vec<AttrJson> = attr_defs(&s.prim_type)
                .into_iter()
                .map(|a| AttrJson {
                    name: a.name,
                    value_type: a.value_type,
                    default: a.default.to_value(),
                    animatable: a.animatable,
                    options: a.options,
                    kinds: a.kinds,
                    range: a.range,
                    doc: a.doc,
                })
                .collect();
            serde_json::json!({ "prim_type": s.prim_type, "doc": s.doc, "attrs": attrs })
        })
        .collect();
    serde_json::json!({ "version": 1, "prim_types": types })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_type_has_a_schema_and_defaults_match_types() {
        for t in PrimType::BUILTIN {
            let s = prim_schema(t).unwrap_or_else(|| panic!("no schema for {t}"));
            let mut seen = std::collections::HashSet::new();
            for a in attr_defs(&s.prim_type) {
                crate::error::validate_attr_name(a.name).unwrap();
                assert!(seen.insert(a.name), "{t}: duplicate {}", a.name);
                if let Some(v) = a.default.to_value() {
                    assert_eq!(v.value_type(), a.value_type, "{t}.{}", a.name);
                }
                if let DefaultValue::Enum(d) = a.default {
                    assert!(a.options.contains(&d), "{t}.{}", a.name);
                }
                for k in a.kinds {
                    assert!(LAYER_KINDS.contains(k));
                }
            }
        }
        let json = to_json();
        assert!(json["prim_types"].as_array().unwrap().len() >= PrimType::BUILTIN.len());
    }

    #[test]
    fn checks() {
        let p = PrimPath::new("/c/l").unwrap();
        let layer = Some(&PrimType::LAYER);
        check_value(&p, layer, "transform:opacity", &Value::Float(50.0)).unwrap();
        check_value(&p, layer, "transform:opacity", &Value::Int(50)).unwrap();
        assert!(check_value(&p, layer, "transform:opacity", &Value::String("50".into())).is_err());
        check_value(&p, layer, "blend_mode", &Value::Enum("multiply".into())).unwrap();
        assert!(check_value(&p, layer, "blend_mode", &Value::Enum("mutliply".into())).is_err());
        check_value(&p, layer, "ae:ADBE_Foo", &Value::Int(1)).unwrap();
        check_value(&p, layer, "custom_thing", &Value::Bool(true)).unwrap();
        check_value(&p, None, "transform:opacity", &Value::Bool(true)).unwrap();
        assert!(!is_animatable(layer, "blend_mode"));
        assert!(is_animatable(layer, "transform:position"));
    }
}

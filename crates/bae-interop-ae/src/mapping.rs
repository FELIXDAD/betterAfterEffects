//! AE properties ↔ BAE attributes, for the importer and the exporter alike.
//!
//! - [`PROPERTIES`]: AE property-tree properties (matchName paths, written as
//!   `ae:` names in the file) and the BAE attribute each one is, per prim type.
//! - [`SETTINGS`]: AE-only settings the file writes as `ae:<scripting name>`
//!   that BAE has an attribute for after all.
//!
//! Anything not in these tables stays an `ae:` attribute on import (BAE keeps
//! unknown attributes, so nothing is lost going back to AE). Popup menus use
//! AE's 1-based menu values ([`Conv::Menu`]).

use std::collections::BTreeMap;

pub mod mesh;

use bae_model::{AttrSpec, BezierPath, FeatherPoint, Time, Value};

/// How a value converts from the AE property to the BAE attribute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Conv {
    /// The same value type and units.
    Same,
    /// A checkbox AE reports as 0/1.
    Bool,
    /// A whole number AE reports as a float.
    Int,
    /// A popup: AE's menu value → BAE enum token.
    Menu(&'static [(i64, &'static str)]),
    /// Seconds (AE) → time (BAE): Time Remap.
    Seconds,
    /// A 2D value of an older AE → 3D, with this Z.
    Flat(f64),
    /// A mask's path. A variable-width feather radius of AE's is positive to
    /// the right of the path's direction: outside of a path that runs
    /// counterclockwise, inside of one that runs clockwise. BAE's feather
    /// points say which side of the shape they are on.
    MaskPath,
}

impl Conv {
    /// The BAE value for an AE value; `None` when it does not convert.
    pub fn import(self, v: &Value) -> Option<Value> {
        match self {
            Conv::Same => Some(v.clone()),
            Conv::Bool => number(v).map(|f| Value::Bool(f >= 0.5)),
            Conv::Int => number(v).map(|f| Value::Int(f.round() as i64)),
            Conv::Menu(menu) => {
                let n = number(v)?.round() as i64;
                menu.iter()
                    .find(|(k, _)| *k == n)
                    .map(|(_, t)| Value::Enum((*t).into()))
            }
            Conv::Seconds => number(v).map(|f| Value::Time(Time::from_seconds(f))),
            Conv::Flat(z) => match v {
                Value::Vec2([x, y]) | Value::Vec3([x, y, _]) => Some(Value::Vec3([*x, *y, z])),
                _ => None,
            },
            Conv::MaskPath => mask_path(v, |f, clockwise| {
                f.inner = (f.radius < 0.0 || f.inner) != clockwise;
                f.radius = f.radius.abs();
            }),
        }
    }

    /// The AE value for a BAE value (inverse of [`Conv::import`]).
    pub fn export(self, v: &Value) -> Option<Value> {
        match self {
            Conv::Same => Some(v.clone()),
            Conv::Bool => match v {
                Value::Bool(b) => Some(Value::Float(if *b { 1.0 } else { 0.0 })),
                _ => None,
            },
            Conv::Int => match v {
                Value::Int(i) => Some(Value::Float(*i as f64)),
                _ => None,
            },
            Conv::Menu(menu) => {
                let token = v.as_str()?;
                menu.iter()
                    .find(|(_, t)| *t == token)
                    .map(|(k, _)| Value::Float(*k as f64))
            }
            Conv::Seconds => match v {
                Value::Time(t) => Some(Value::Float(t.as_seconds())),
                _ => None,
            },
            Conv::Flat(_) => match v {
                Value::Vec3([x, y, _]) => Some(Value::Vec2([*x, *y])),
                _ => None,
            },
            Conv::MaskPath => mask_path(v, |f, clockwise| {
                f.inner = (f.radius < 0.0 || f.inner) != clockwise;
                f.radius = f.radius.abs() * if f.inner { -1.0 } else { 1.0 };
            }),
        }
    }

    /// Whether keyframes survive the conversion (discrete BAE attributes
    /// cannot be animated).
    pub fn keeps_keyframes(self) -> bool {
        matches!(
            self,
            Conv::Same | Conv::Seconds | Conv::Flat(_) | Conv::MaskPath
        )
    }
}

/// `v`, a path, with `turn` on each feather point (and whether the path runs
/// clockwise on the screen).
fn mask_path(v: &Value, turn: impl Fn(&mut FeatherPoint, bool)) -> Option<Value> {
    let Value::Bezier(path) = v else { return None };
    let mut path = BezierPath::clone(path);
    if !path.feather.is_empty() {
        let clockwise = area(&path) > 0.0;
        for f in &mut path.feather {
            turn(f, clockwise);
        }
    }
    Some(Value::Bezier(path.into()))
}

/// The area inside a path, closed if it is not: below 0 when it runs
/// counterclockwise (y points down).
fn area(p: &BezierPath) -> f64 {
    let n = p.vertices.len();
    let handle = |list: &[[f64; 2]], i: usize| list.get(i).copied().unwrap_or_default();
    let segment = |i: usize| {
        let j = (i + 1) % n;
        let ([x0, y0], [x3, y3]) = (p.vertices[i], p.vertices[j]);
        let (out, into) = (handle(&p.out_tangents, i), handle(&p.in_tangents, j));
        let ([x1, y1], [x2, y2]) = ([x0 + out[0], y0 + out[1]], [x3 + into[0], y3 + into[1]]);
        // Green's theorem on the cubic.
        3.0 / 20.0
            * ((y3 - y0) * (x1 + x2) - (x3 - x0) * (y1 + y2) + y1 * (x0 - x2) - x1 * (y0 - y2)
                + y3 * (x2 + x0 / 3.0)
                - x3 * (y2 + y0 / 3.0))
    };
    (0..n).map(segment).sum()
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// One AE property and its BAE attribute.
#[derive(Clone, Copy, Debug)]
pub struct PropertyMap {
    /// The prim type it belongs to (`Layer`, `Mask`, `Rect` …).
    pub prim: &'static str,
    /// matchName path from the prim (named groups, then the property).
    pub ae: &'static [&'static str],
    pub attr: &'static str,
    pub conv: Conv,
}

const fn p(
    prim: &'static str,
    ae: &'static [&'static str],
    attr: &'static str,
    conv: Conv,
) -> PropertyMap {
    PropertyMap {
        prim,
        ae,
        attr,
        conv,
    }
}

use Conv::{Bool, Int, MaskPath, Menu, Same, Seconds};

const TRANSFORM: &str = "ADBE Transform Group";
const CAMERA: &str = "ADBE Camera Options Group";
const LIGHT: &str = "ADBE Light Options Group";
const MATERIAL: &str = "ADBE Material Options Group";
const EXTRUSION: &str = "ADBE Extrsn Options Group";
const TEXT: &str = "ADBE Text Properties";
const TEXT_PATH: &str = "ADBE Text Path Options";
const SHAPE_TRANSFORM: &str = "ADBE Vector Transform Group";
const ANIMATOR: &str = "ADBE Text Animator Properties";
const SELECTOR_ADVANCED: &str = "ADBE Text Range Advanced";
const REPEATER: &str = "ADBE Vector Repeater Transform";
const WIGGLER: &str = "ADBE Vector Wiggler Transform";
const DASHES: &str = "ADBE Vector Stroke Dashes";
const TAPER: &str = "ADBE Vector Stroke Taper";
const WAVE: &str = "ADBE Vector Stroke Wave";
const PAINT: &str = "ADBE Paint Properties";
const PAINT_TRANSFORM: &str = "ADBE Paint Transform";

// AE popup menus (1-based menu values).
const LIGHT_FALLOFF: &[(i64, &str)] = &[(1, "none"), (2, "smooth"), (3, "inverse_square_clamped")];
/// Shape Direction (AE-SHP-014). AE 26.2.1 draws 2 exactly like 1 (a free
/// path drawn counter-clockwise stays so), so 2 reads as normal; normal is
/// written as 1, the first entry.
const DIRECTION: &[(i64, &str)] = &[(1, "normal"), (3, "reversed"), (2, "normal")];
const FILL_RULE: &[(i64, &str)] = &[(1, "non_zero"), (2, "even_odd")];
/// Blend Mode of shape groups and paints (AE 26.2.1, measured: 2, 8, 14, 22
/// and 25 are the menu's separators).
const SHAPE_BLEND: &[(i64, &str)] = &[
    (1, "normal"),
    (3, "darken"),
    (4, "multiply"),
    (5, "color_burn"),
    (6, "linear_burn"),
    (7, "darker_color"),
    (9, "lighten"),
    (10, "screen"),
    (11, "color_dodge"),
    (12, "add"),
    (13, "lighter_color"),
    (15, "overlay"),
    (16, "soft_light"),
    (17, "hard_light"),
    (18, "linear_light"),
    (19, "vivid_light"),
    (20, "pin_light"),
    (21, "hard_mix"),
    (23, "difference"),
    (24, "exclusion"),
    (26, "hue"),
    (27, "saturation"),
    (28, "color"),
    (29, "luminosity"),
];
const COMPOSITE: &[(i64, &str)] = &[(1, "below"), (2, "above")];
const LINE_CAP: &[(i64, &str)] = &[(1, "butt"), (2, "round"), (3, "projecting")];
const LINE_JOIN: &[(i64, &str)] = &[(1, "miter"), (2, "round"), (3, "bevel")];
/// Inter-Character Blending: AE's old menu, not the shapes' (measured from
/// two overlapping characters in every mode; 3, 8, 14, 22 and 25 are
/// separators).
const CHARACTER_BLEND: &[(i64, &str)] = &[
    (1, "normal"),
    (2, "dissolve"),
    (4, "darken"),
    (5, "multiply"),
    (6, "linear_burn"),
    (7, "color_burn"),
    (9, "add"),
    (10, "lighten"),
    (11, "screen"),
    (12, "linear_dodge"),
    (13, "color_dodge"),
    (15, "overlay"),
    (16, "soft_light"),
    (17, "hard_light"),
    (18, "linear_light"),
    (19, "vivid_light"),
    (20, "pin_light"),
    (21, "hard_mix"),
    (23, "difference"),
    (24, "exclusion"),
    (26, "hue"),
    (27, "saturation"),
    (28, "color"),
    (29, "luminosity"),
];
/// Blend Mode of paint strokes (AE 26.2.1, measured in every mode): the same
/// old menu, and 31, which takes the layer away where the stroke is bright.
const PAINT_BLEND: &[(i64, &str)] = &{
    let mut menu = [(31, "silhouette_luma"); CHARACTER_BLEND.len() + 1];
    let mut i = 0;
    while i < CHARACTER_BLEND.len() {
        menu[i] = CHARACTER_BLEND[i];
        i += 1;
    }
    menu
};
const PAINT_CHANNELS: &[(i64, &str)] = &[(1, "rgba"), (2, "rgb"), (3, "alpha")];
const FILL_AND_STROKE: &[(i64, &str)] = &[
    (1, "per_character"),
    (2, "all_fills_over_all_strokes"),
    (3, "all_strokes_over_all_fills"),
];
const ANCHOR_GROUPING: &[(i64, &str)] = &[(1, "character"), (2, "word"), (3, "line"), (4, "all")];
const TAPER_UNITS: &[(i64, &str)] = &[(1, "percent"), (2, "pixels")];
const WAVE_UNITS: &[(i64, &str)] = &[(1, "pixels"), (2, "cycles")];
const GRADIENT: &[(i64, &str)] = &[(1, "linear"), (2, "radial")];
const STAR: &[(i64, &str)] = &[(1, "star"), (2, "polygon")];
const TRIM: &[(i64, &str)] = &[(1, "simultaneously"), (2, "individually")];
const MERGE: &[(i64, &str)] = &[
    (1, "merge"),
    (2, "add"),
    (3, "subtract"),
    (4, "intersect"),
    (5, "exclude"),
];
const REPEATER_ORDER: &[(i64, &str)] = &[(1, "below"), (2, "above")];
const UNITS: &[(i64, &str)] = &[(1, "percentage"), (2, "index")];
const CHARACTER_RANGE: &[(i64, &str)] = &[(1, "preserve_case_digits"), (2, "full_unicode")];
const TRACKING_TYPE: &[(i64, &str)] = &[(1, "before_and_after"), (2, "before"), (3, "after")];
const CHARACTER_ALIGNMENT: &[(i64, &str)] = &[
    (1, "left_or_top"),
    (2, "center"),
    (3, "right_or_bottom"),
    (4, "adjust_kerning"),
];
const BASED_ON: &[(i64, &str)] = &[
    (1, "characters"),
    (2, "characters_excluding_spaces"),
    (3, "words"),
    (4, "lines"),
];
const SELECTOR_MODE: &[(i64, &str)] = &[
    (1, "add"),
    (2, "subtract"),
    (3, "intersect"),
    (4, "min"),
    (5, "max"),
    (6, "difference"),
];
const RANGE_SHAPE: &[(i64, &str)] = &[
    (1, "square"),
    (2, "ramp_up"),
    (3, "ramp_down"),
    (4, "triangle"),
    (5, "round"),
    (6, "smooth"),
];

/// AE property tree → BAE attributes.
pub static PROPERTIES: &[PropertyMap] = &[
    // Layer: Transform.
    p(
        "Layer",
        &[TRANSFORM, "ADBE Anchor Point"],
        "transform:anchor_point",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Position"],
        "transform:position",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Position_0"],
        "transform:position_x",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Position_1"],
        "transform:position_y",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Position_2"],
        "transform:position_z",
        Same,
    ),
    p("Layer", &[TRANSFORM, "ADBE Scale"], "transform:scale", Same),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Orientation"],
        "transform:orientation",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Rotate X"],
        "transform:rotation_x",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Rotate Y"],
        "transform:rotation_y",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Rotate Z"],
        "transform:rotation",
        Same,
    ),
    p(
        "Layer",
        &[TRANSFORM, "ADBE Opacity"],
        "transform:opacity",
        Same,
    ),
    // Layer: Time Remap, Audio.
    p("Layer", &["ADBE Time Remapping"], "time_remap", Seconds),
    p(
        "Layer",
        &["ADBE Audio Group", "ADBE Audio Levels"],
        "audio:levels",
        Same,
    ),
    // Layer: Text.
    p("Layer", &[TEXT, "ADBE Text Document"], "text:source", Same),
    p(
        "Layer",
        &[TEXT, TEXT_PATH, "ADBE Text Path"],
        "text:path",
        Same,
    ),
    p(
        "Layer",
        &[TEXT, TEXT_PATH, "ADBE Text Reverse Path"],
        "text:reverse_path",
        Bool,
    ),
    p(
        "Layer",
        &[TEXT, TEXT_PATH, "ADBE Text Perpendicular To Path"],
        "text:perpendicular_to_path",
        Bool,
    ),
    p(
        "Layer",
        &[TEXT, TEXT_PATH, "ADBE Text Force Align Path"],
        "text:force_alignment",
        Bool,
    ),
    p(
        "Layer",
        &[TEXT, TEXT_PATH, "ADBE Text First Margin"],
        "text:first_margin",
        Same,
    ),
    p(
        "Layer",
        &[TEXT, TEXT_PATH, "ADBE Text Last Margin"],
        "text:last_margin",
        Same,
    ),
    p(
        "Layer",
        &[
            TEXT,
            "ADBE Text More Options",
            "ADBE Text Anchor Point Option",
        ],
        "text:anchor_grouping",
        Menu(ANCHOR_GROUPING),
    ),
    p(
        "Layer",
        &[
            TEXT,
            "ADBE Text More Options",
            "ADBE Text Anchor Point Align",
        ],
        "text:grouping_alignment",
        Same,
    ),
    p(
        "Layer",
        &[TEXT, "ADBE Text More Options", "ADBE Text Render Order"],
        "text:fill_and_stroke",
        Menu(FILL_AND_STROKE),
    ),
    p(
        "Layer",
        &[
            TEXT,
            "ADBE Text More Options",
            "ADBE Text Character Blend Mode",
        ],
        "text:character_blend",
        Menu(CHARACTER_BLEND),
    ),
    // Layer: Camera Options.
    p("Layer", &[CAMERA, "ADBE Camera Zoom"], "camera:zoom", Same),
    p(
        "Layer",
        &[CAMERA, "ADBE Camera Depth of Field"],
        "camera:depth_of_field",
        Bool,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Camera Focus Distance"],
        "camera:focus_distance",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Camera Aperture"],
        "camera:aperture",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Camera Blur Level"],
        "camera:blur_level",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Shape"],
        "camera:iris_shape",
        Int,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Rotation"],
        "camera:iris_rotation",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Roundness"],
        "camera:iris_roundness",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Aspect Ratio"],
        "camera:iris_aspect_ratio",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Diffraction Fringe"],
        "camera:iris_diffraction_fringe",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Highlight Gain"],
        "camera:highlight_gain",
        Same,
    ),
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Highlight Threshold"],
        "camera:highlight_threshold",
        Same,
    ),
    // AE's own spelling.
    p(
        "Layer",
        &[CAMERA, "ADBE Iris Hightlight Saturation"],
        "camera:highlight_saturation",
        Same,
    ),
    // Layer: Light Options.
    p(
        "Layer",
        &[LIGHT, "ADBE Light Intensity"],
        "light:intensity",
        Same,
    ),
    p("Layer", &[LIGHT, "ADBE Light Color"], "light:color", Same),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Cone Angle"],
        "light:cone_angle",
        Same,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Cone Feather 2"],
        "light:cone_feather",
        Same,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Falloff Type"],
        "light:falloff",
        Menu(LIGHT_FALLOFF),
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Falloff Start"],
        "light:radius",
        Same,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Falloff Distance"],
        "light:falloff_distance",
        Same,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Casts Shadows"],
        "light:casts_shadows",
        Bool,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Shadow Darkness"],
        "light:shadow_darkness",
        Same,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Shadow Diffusion"],
        "light:shadow_diffusion",
        Same,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Backgd Visible"],
        "light:background_visible",
        Bool,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Backgd Opacity"],
        "light:background_opacity",
        Same,
    ),
    p(
        "Layer",
        &[LIGHT, "ADBE Light Backgd Blur"],
        "light:background_blur",
        Same,
    ),
    // Layer: Material Options.
    p(
        "Layer",
        &[MATERIAL, "ADBE Casts Shadows"],
        "material:casts_shadows",
        Int,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Light Transmission"],
        "material:light_transmission",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Accepts Shadows"],
        "material:accepts_shadows",
        Int,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Accepts Lights"],
        "material:accepts_lights",
        Bool,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Appears in Reflections"],
        "material:appears_in_reflections",
        Int,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Ambient Coefficient"],
        "material:ambient",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Diffuse Coefficient"],
        "material:diffuse",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Specular Coefficient"],
        "material:specular_intensity",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Shininess Coefficient"],
        "material:specular_shininess",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Metal Coefficient"],
        "material:metal",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Shadow Color"],
        "material:shadow_color",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Reflection Coefficient"],
        "material:reflection_intensity",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Glossiness Coefficient"],
        "material:reflection_sharpness",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Fresnel Coefficient"],
        "material:reflection_rolloff",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Transparency Coefficient"],
        "material:transparency",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Transp Rolloff"],
        "material:transparency_rolloff",
        Same,
    ),
    p(
        "Layer",
        &[MATERIAL, "ADBE Index of Refraction"],
        "material:index_of_refraction",
        Same,
    ),
    // Layer: Geometry Options (Advanced 3D extrusion).
    p(
        "Layer",
        &[EXTRUSION, "ADBE Bevel Styles"],
        "geometry:bevel_style",
        Int,
    ),
    p(
        "Layer",
        &[EXTRUSION, "ADBE Bevel Direction"],
        "geometry:bevel_direction",
        Int,
    ),
    p(
        "Layer",
        &[EXTRUSION, "ADBE Bevel Depth"],
        "geometry:bevel_depth",
        Same,
    ),
    p(
        "Layer",
        &[EXTRUSION, "ADBE Hole Bevel Depth"],
        "geometry:hole_bevel_depth",
        Same,
    ),
    p(
        "Layer",
        &[EXTRUSION, "ADBE Extrsn Depth"],
        "geometry:extrusion_depth",
        Same,
    ),
    // Mask.
    p("Mask", &["ADBE Mask Shape"], "path", MaskPath),
    p("Mask", &["ADBE Mask Feather"], "feather", Same),
    p("Mask", &["ADBE Mask Opacity"], "opacity", Same),
    p("Mask", &["ADBE Mask Offset"], "expansion", Same),
    p(
        "TrackPoint",
        &["ADBE MTracker Pt Feature Center"],
        "feature_center",
        Same,
    ),
    p(
        "TrackPoint",
        &["ADBE MTracker Pt Feature Size"],
        "feature_size",
        Same,
    ),
    p(
        "TrackPoint",
        &["ADBE MTracker Pt Search Ofst"],
        "search_offset",
        Same,
    ),
    p(
        "TrackPoint",
        &["ADBE MTracker Pt Search Size"],
        "search_size",
        Same,
    ),
    p(
        "TrackPoint",
        &["ADBE MTracker Pt Confidence"],
        "confidence",
        Same,
    ),
    p(
        "TrackPoint",
        &["ADBE MTracker Pt Attach Pt"],
        "attach_point",
        Same,
    ),
    p(
        "TrackPoint",
        &["ADBE MTracker Pt Attach Pt Ofst"],
        "attach_offset",
        Same,
    ),
    // Paint strokes.
    p(
        "PaintStroke",
        &["ADBE Paint Transfer Mode"],
        "mode",
        Menu(PAINT_BLEND),
    ),
    p("PaintStroke", &["ADBE Paint Shape"], "path", Same),
    p("PaintStroke", &[PAINT, "ADBE Paint Begin"], "start", Same),
    p("PaintStroke", &[PAINT, "ADBE Paint End"], "end", Same),
    p("PaintStroke", &[PAINT, "ADBE Paint Color"], "color", Same),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Diameter"],
        "diameter",
        Same,
    ),
    p("PaintStroke", &[PAINT, "ADBE Paint Angle"], "angle", Same),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Hardness"],
        "hardness",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Roundness"],
        "roundness",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Tip Spacing"],
        "spacing",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Target Channels"],
        "channels",
        Menu(PAINT_CHANNELS),
    ),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Opacity"],
        "opacity",
        Same,
    ),
    p("PaintStroke", &[PAINT, "ADBE Paint Flow"], "flow", Same),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Clone Layer"],
        "clone:source",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Clone Position"],
        "clone:offset",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Clone Time"],
        "clone:time",
        Seconds,
    ),
    p(
        "PaintStroke",
        &[PAINT, "ADBE Paint Clone Time Shift"],
        "clone:time_shift",
        Seconds,
    ),
    p(
        "PaintStroke",
        &[PAINT_TRANSFORM, "ADBE Paint Anchor Point"],
        "transform:anchor_point",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT_TRANSFORM, "ADBE Paint Position"],
        "transform:position",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT_TRANSFORM, "ADBE Paint Scale"],
        "transform:scale",
        Same,
    ),
    p(
        "PaintStroke",
        &[PAINT_TRANSFORM, "ADBE Paint Rotation"],
        "transform:rotation",
        Same,
    ),
    // Shape group transform.
    p(
        "ShapeGroup",
        &[SHAPE_TRANSFORM, "ADBE Vector Anchor"],
        "transform:anchor_point",
        Same,
    ),
    p(
        "ShapeGroup",
        &[SHAPE_TRANSFORM, "ADBE Vector Position"],
        "transform:position",
        Same,
    ),
    p(
        "ShapeGroup",
        &[SHAPE_TRANSFORM, "ADBE Vector Scale"],
        "transform:scale",
        Same,
    ),
    p(
        "ShapeGroup",
        &[SHAPE_TRANSFORM, "ADBE Vector Skew"],
        "transform:skew",
        Same,
    ),
    p(
        "ShapeGroup",
        &[SHAPE_TRANSFORM, "ADBE Vector Skew Axis"],
        "transform:skew_axis",
        Same,
    ),
    p(
        "ShapeGroup",
        &[SHAPE_TRANSFORM, "ADBE Vector Rotation"],
        "transform:rotation",
        Same,
    ),
    p(
        "ShapeGroup",
        &[SHAPE_TRANSFORM, "ADBE Vector Group Opacity"],
        "transform:opacity",
        Same,
    ),
    // Blend modes inside the layer.
    p(
        "ShapeGroup",
        &["ADBE Vector Blend Mode"],
        "blend_mode",
        Menu(SHAPE_BLEND),
    ),
    p(
        "Fill",
        &["ADBE Vector Blend Mode"],
        "blend_mode",
        Menu(SHAPE_BLEND),
    ),
    p(
        "Stroke",
        &["ADBE Vector Blend Mode"],
        "blend_mode",
        Menu(SHAPE_BLEND),
    ),
    p(
        "GradientFill",
        &["ADBE Vector Blend Mode"],
        "blend_mode",
        Menu(SHAPE_BLEND),
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Blend Mode"],
        "blend_mode",
        Menu(SHAPE_BLEND),
    ),
    // Paths.
    p("Path", &["ADBE Vector Shape"], "path", Same),
    p(
        "Path",
        &["ADBE Vector Shape Direction"],
        "direction",
        Menu(DIRECTION),
    ),
    p("Rect", &["ADBE Vector Rect Size"], "size", Same),
    p("Rect", &["ADBE Vector Rect Position"], "position", Same),
    p("Rect", &["ADBE Vector Rect Roundness"], "roundness", Same),
    p(
        "Rect",
        &["ADBE Vector Shape Direction"],
        "direction",
        Menu(DIRECTION),
    ),
    p("Ellipse", &["ADBE Vector Ellipse Size"], "size", Same),
    p(
        "Ellipse",
        &["ADBE Vector Ellipse Position"],
        "position",
        Same,
    ),
    p(
        "Ellipse",
        &["ADBE Vector Shape Direction"],
        "direction",
        Menu(DIRECTION),
    ),
    p("Star", &["ADBE Vector Star Type"], "star_type", Menu(STAR)),
    p("Star", &["ADBE Vector Star Points"], "points", Same),
    p("Star", &["ADBE Vector Star Position"], "position", Same),
    p("Star", &["ADBE Vector Star Rotation"], "rotation", Same),
    p(
        "Star",
        &["ADBE Vector Star Inner Radius"],
        "inner_radius",
        Same,
    ),
    p(
        "Star",
        &["ADBE Vector Star Outer Radius"],
        "outer_radius",
        Same,
    ),
    // AE's own spelling.
    p(
        "Star",
        &["ADBE Vector Star Inner Roundess"],
        "inner_roundness",
        Same,
    ),
    p(
        "Star",
        &["ADBE Vector Star Outer Roundess"],
        "outer_roundness",
        Same,
    ),
    p(
        "Star",
        &["ADBE Vector Shape Direction"],
        "direction",
        Menu(DIRECTION),
    ),
    // Paints.
    p("Fill", &["ADBE Vector Fill Color"], "color", Same),
    p("Fill", &["ADBE Vector Fill Opacity"], "opacity", Same),
    p(
        "Fill",
        &["ADBE Vector Fill Rule"],
        "fill_rule",
        Menu(FILL_RULE),
    ),
    p(
        "Fill",
        &["ADBE Vector Composite Order"],
        "composite",
        Menu(COMPOSITE),
    ),
    p("Stroke", &["ADBE Vector Stroke Color"], "color", Same),
    p("Stroke", &["ADBE Vector Stroke Opacity"], "opacity", Same),
    p("Stroke", &["ADBE Vector Stroke Width"], "width", Same),
    p(
        "Stroke",
        &["ADBE Vector Stroke Line Cap"],
        "line_cap",
        Menu(LINE_CAP),
    ),
    p(
        "Stroke",
        &["ADBE Vector Stroke Line Join"],
        "line_join",
        Menu(LINE_JOIN),
    ),
    p(
        "Stroke",
        &["ADBE Vector Stroke Miter Limit"],
        "miter_limit",
        Same,
    ),
    p(
        "Stroke",
        &["ADBE Vector Composite Order"],
        "composite",
        Menu(COMPOSITE),
    ),
    p(
        "GradientFill",
        &["ADBE Vector Grad Type"],
        "gradient_type",
        Menu(GRADIENT),
    ),
    // AE's flat layout, as BAE keeps it (AE scripts cannot read it; .aep
    // files and Lottie have it).
    p("GradientFill", &["ADBE Vector Grad Colors"], "colors", Same),
    p(
        "GradientStroke",
        &["ADBE Vector Grad Colors"],
        "colors",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Grad Start Pt"],
        "start_point",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Grad End Pt"],
        "end_point",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Grad HiLite Length"],
        "highlight_length",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Grad HiLite Angle"],
        "highlight_angle",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Fill Opacity"],
        "opacity",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Fill Rule"],
        "fill_rule",
        Menu(FILL_RULE),
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Grad Type"],
        "gradient_type",
        Menu(GRADIENT),
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Grad Start Pt"],
        "start_point",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Grad End Pt"],
        "end_point",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Grad HiLite Length"],
        "highlight_length",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Grad HiLite Angle"],
        "highlight_angle",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Stroke Opacity"],
        "opacity",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Stroke Width"],
        "width",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Stroke Line Cap"],
        "line_cap",
        Menu(LINE_CAP),
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Stroke Line Join"],
        "line_join",
        Menu(LINE_JOIN),
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Stroke Miter Limit"],
        "miter_limit",
        Same,
    ),
    // A stroke's dashes (absent until added), taper and wave. AE's own
    // spelling: "StartWidthPx" is the Start Length in pixels.
    p(
        "Stroke",
        &[DASHES, "ADBE Vector Stroke Dash 1"],
        "dash_1",
        Same,
    ),
    p(
        "Stroke",
        &[DASHES, "ADBE Vector Stroke Gap 1"],
        "gap_1",
        Same,
    ),
    p(
        "Stroke",
        &[DASHES, "ADBE Vector Stroke Dash 2"],
        "dash_2",
        Same,
    ),
    p(
        "Stroke",
        &[DASHES, "ADBE Vector Stroke Gap 2"],
        "gap_2",
        Same,
    ),
    p(
        "Stroke",
        &[DASHES, "ADBE Vector Stroke Dash 3"],
        "dash_3",
        Same,
    ),
    p(
        "Stroke",
        &[DASHES, "ADBE Vector Stroke Gap 3"],
        "gap_3",
        Same,
    ),
    p(
        "Stroke",
        &[DASHES, "ADBE Vector Stroke Offset"],
        "dash_offset",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper Length Units"],
        "taper:units",
        Menu(TAPER_UNITS),
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper Start Length"],
        "taper:start_length",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper End Length"],
        "taper:end_length",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper StartWidthPx"],
        "taper:start_length_px",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper EndWidthPx"],
        "taper:end_length_px",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper Start Width"],
        "taper:start_width",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper End Width"],
        "taper:end_width",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper Start Ease"],
        "taper:start_ease",
        Same,
    ),
    p(
        "Stroke",
        &[TAPER, "ADBE Vector Taper End Ease"],
        "taper:end_ease",
        Same,
    ),
    p(
        "Stroke",
        &[WAVE, "ADBE Vector Taper Wave Amount"],
        "wave:amount",
        Same,
    ),
    p(
        "Stroke",
        &[WAVE, "ADBE Vector Taper Wave Units"],
        "wave:units",
        Menu(WAVE_UNITS),
    ),
    p(
        "Stroke",
        &[WAVE, "ADBE Vector Taper Wavelength"],
        "wave:wavelength",
        Same,
    ),
    p(
        "Stroke",
        &[WAVE, "ADBE Vector Taper Wave Cycles"],
        "wave:cycles",
        Same,
    ),
    p(
        "Stroke",
        &[WAVE, "ADBE Vector Taper Wave Phase"],
        "wave:phase",
        Same,
    ),
    p(
        "GradientStroke",
        &[DASHES, "ADBE Vector Stroke Dash 1"],
        "dash_1",
        Same,
    ),
    p(
        "GradientStroke",
        &[DASHES, "ADBE Vector Stroke Gap 1"],
        "gap_1",
        Same,
    ),
    p(
        "GradientStroke",
        &[DASHES, "ADBE Vector Stroke Dash 2"],
        "dash_2",
        Same,
    ),
    p(
        "GradientStroke",
        &[DASHES, "ADBE Vector Stroke Gap 2"],
        "gap_2",
        Same,
    ),
    p(
        "GradientStroke",
        &[DASHES, "ADBE Vector Stroke Dash 3"],
        "dash_3",
        Same,
    ),
    p(
        "GradientStroke",
        &[DASHES, "ADBE Vector Stroke Gap 3"],
        "gap_3",
        Same,
    ),
    p(
        "GradientStroke",
        &[DASHES, "ADBE Vector Stroke Offset"],
        "dash_offset",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper Length Units"],
        "taper:units",
        Menu(TAPER_UNITS),
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper Start Length"],
        "taper:start_length",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper End Length"],
        "taper:end_length",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper StartWidthPx"],
        "taper:start_length_px",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper EndWidthPx"],
        "taper:end_length_px",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper Start Width"],
        "taper:start_width",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper End Width"],
        "taper:end_width",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper Start Ease"],
        "taper:start_ease",
        Same,
    ),
    p(
        "GradientStroke",
        &[TAPER, "ADBE Vector Taper End Ease"],
        "taper:end_ease",
        Same,
    ),
    p(
        "GradientStroke",
        &[WAVE, "ADBE Vector Taper Wave Amount"],
        "wave:amount",
        Same,
    ),
    p(
        "GradientStroke",
        &[WAVE, "ADBE Vector Taper Wave Units"],
        "wave:units",
        Menu(WAVE_UNITS),
    ),
    p(
        "GradientStroke",
        &[WAVE, "ADBE Vector Taper Wavelength"],
        "wave:wavelength",
        Same,
    ),
    p(
        "GradientStroke",
        &[WAVE, "ADBE Vector Taper Wave Cycles"],
        "wave:cycles",
        Same,
    ),
    p(
        "GradientStroke",
        &[WAVE, "ADBE Vector Taper Wave Phase"],
        "wave:phase",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Grad Scale"],
        "gradient_scale",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Grad Rotation"],
        "gradient_rotation",
        Same,
    ),
    p(
        "GradientFill",
        &["ADBE Vector Composite Order"],
        "composite",
        Menu(COMPOSITE),
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Grad Scale"],
        "gradient_scale",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Grad Rotation"],
        "gradient_rotation",
        Same,
    ),
    p(
        "GradientStroke",
        &["ADBE Vector Composite Order"],
        "composite",
        Menu(COMPOSITE),
    ),
    // Path operators.
    p(
        "ShapeOperator",
        &["ADBE Vector Trim Start"],
        "trim:start",
        Same,
    ),
    p("ShapeOperator", &["ADBE Vector Trim End"], "trim:end", Same),
    p(
        "ShapeOperator",
        &["ADBE Vector Trim Offset"],
        "trim:offset",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Trim Type"],
        "trim:mode",
        Menu(TRIM),
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Merge Type"],
        "merge:mode",
        Menu(MERGE),
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Repeater Copies"],
        "repeater:copies",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Repeater Offset"],
        "repeater:offset",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Repeater Order"],
        "repeater:composite",
        Menu(REPEATER_ORDER),
    ),
    p(
        "ShapeOperator",
        &[REPEATER, "ADBE Vector Repeater Anchor"],
        "repeater:anchor_point",
        Same,
    ),
    p(
        "ShapeOperator",
        &[REPEATER, "ADBE Vector Repeater Position"],
        "repeater:position",
        Same,
    ),
    p(
        "ShapeOperator",
        &[REPEATER, "ADBE Vector Repeater Scale"],
        "repeater:scale",
        Same,
    ),
    p(
        "ShapeOperator",
        &[REPEATER, "ADBE Vector Repeater Rotation"],
        "repeater:rotation",
        Same,
    ),
    p(
        "ShapeOperator",
        &[REPEATER, "ADBE Vector Repeater Opacity 1"],
        "repeater:start_opacity",
        Same,
    ),
    p(
        "ShapeOperator",
        &[REPEATER, "ADBE Vector Repeater Opacity 2"],
        "repeater:end_opacity",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Offset Amount"],
        "offset:amount",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Offset Line Join"],
        "offset:line_join",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Offset Miter Limit"],
        "offset:miter_limit",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Offset Copies"],
        "offset:copies",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Offset Copy Offset"],
        "offset:copy_offset",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector PuckerBloat Amount"],
        "pucker_bloat:amount",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector RoundCorner Radius"],
        "round_corners:radius",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Twist Angle"],
        "twist:angle",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Twist Center"],
        "twist:center",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Roughen Size"],
        "wiggle_paths:size",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Roughen Detail"],
        "wiggle_paths:detail",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Roughen Points"],
        "wiggle_paths:points",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Temporal Freq"],
        "wiggle_paths:frequency",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Correlation"],
        "wiggle_paths:correlation",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Temporal Phase"],
        "wiggle_paths:temporal_phase",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Spatial Phase"],
        "wiggle_paths:spatial_phase",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Random Seed"],
        "wiggle_paths:seed",
        Same,
    ),
    // Wiggle Transform; the names it shares with Wiggle Paths come in as
    // that one's (`wiggle_transform`).
    p(
        "ShapeOperator",
        &["ADBE Vector Xform Temporal Freq"],
        "wiggle_transform:frequency",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Correlation"],
        "wiggle_transform:correlation",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Temporal Phase"],
        "wiggle_transform:temporal_phase",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Spatial Phase"],
        "wiggle_transform:spatial_phase",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Random Seed"],
        "wiggle_transform:seed",
        Same,
    ),
    p(
        "ShapeOperator",
        &[WIGGLER, "ADBE Vector Wiggler Anchor"],
        "wiggle_transform:anchor_point",
        Same,
    ),
    p(
        "ShapeOperator",
        &[WIGGLER, "ADBE Vector Wiggler Position"],
        "wiggle_transform:position",
        Same,
    ),
    p(
        "ShapeOperator",
        &[WIGGLER, "ADBE Vector Wiggler Scale"],
        "wiggle_transform:scale",
        Same,
    ),
    p(
        "ShapeOperator",
        &[WIGGLER, "ADBE Vector Wiggler Rotation"],
        "wiggle_transform:rotation",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Zigzag Size"],
        "zig_zag:size",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Zigzag Detail"],
        "zig_zag:detail",
        Same,
    ),
    p(
        "ShapeOperator",
        &["ADBE Vector Zigzag Points"],
        "zig_zag:points",
        Same,
    ),
    // Text animator properties.
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Anchor Point 3D"],
        "animator:anchor_point",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Position 3D"],
        "animator:position",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Scale 3D"],
        "animator:scale",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Skew"],
        "animator:skew",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Rotation"],
        "animator:rotation",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Opacity"],
        "animator:opacity",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Fill Color"],
        "animator:fill_color",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Stroke Color"],
        "animator:stroke_color",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Stroke Width"],
        "animator:stroke_width",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Track Type"],
        "animator:tracking_type",
        Menu(TRACKING_TYPE),
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Tracking Amount"],
        "animator:tracking",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Skew Axis"],
        "animator:skew_axis",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Rotation X"],
        "animator:rotation_x",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Rotation Y"],
        "animator:rotation_y",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Fill Hue"],
        "animator:fill_hue",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Fill Saturation"],
        "animator:fill_saturation",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Fill Brightness"],
        "animator:fill_brightness",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Fill Opacity"],
        "animator:fill_opacity",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Stroke Hue"],
        "animator:stroke_hue",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Stroke Saturation"],
        "animator:stroke_saturation",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Stroke Brightness"],
        "animator:stroke_brightness",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Stroke Opacity"],
        "animator:stroke_opacity",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Line Anchor"],
        "animator:line_anchor",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Line Spacing"],
        "animator:line_spacing",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Character Range"],
        "animator:character_range",
        Menu(CHARACTER_RANGE),
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Character Change Type"],
        "animator:character_alignment",
        Menu(CHARACTER_ALIGNMENT),
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Character Replace"],
        "animator:character_value",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Character Offset"],
        "animator:character_offset",
        Same,
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Blur"],
        "animator:blur",
        Same,
    ),
    // Text selector.
    p("TextSelector", &["ADBE Text Percent Start"], "start", Same),
    p("TextSelector", &["ADBE Text Percent End"], "end", Same),
    p(
        "TextSelector",
        &["ADBE Text Percent Offset"],
        "offset",
        Same,
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Range Units"],
        "units",
        Menu(UNITS),
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Range Type2"],
        "based_on",
        Menu(BASED_ON),
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Selector Mode"],
        "mode",
        Menu(SELECTOR_MODE),
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Selector Max Amount"],
        "amount",
        Same,
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Range Shape"],
        "shape",
        Menu(RANGE_SHAPE),
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Selector Smoothness"],
        "smoothness",
        Same,
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Levels Max Ease"],
        "ease_high",
        Same,
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Levels Min Ease"],
        "ease_low",
        Same,
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Randomize Order"],
        "randomize_order",
        Bool,
    ),
    p(
        "TextSelector",
        &[SELECTOR_ADVANCED, "ADBE Text Random Seed"],
        "random_seed",
        Int,
    ),
    // Wiggly and Expression Selectors keep theirs at the selector's top
    // level (AE 26.2.1).
    p(
        "TextSelector",
        &["ADBE Text Selector Mode"],
        "mode",
        Menu(SELECTOR_MODE),
    ),
    p(
        "TextSelector",
        &["ADBE Text Range Type2"],
        "based_on",
        Menu(BASED_ON),
    ),
    p(
        "TextSelector",
        &["ADBE Text Wiggly Max Amount"],
        "max_amount",
        Same,
    ),
    p(
        "TextSelector",
        &["ADBE Text Wiggly Min Amount"],
        "min_amount",
        Same,
    ),
    p(
        "TextSelector",
        &["ADBE Text Temporal Freq"],
        "wiggles_per_second",
        Same,
    ),
    p(
        "TextSelector",
        &["ADBE Text Character Correlation"],
        "correlation",
        Same,
    ),
    p(
        "TextSelector",
        &["ADBE Text Temporal Phase"],
        "temporal_phase",
        Same,
    ),
    p(
        "TextSelector",
        &["ADBE Text Spatial Phase"],
        "spatial_phase",
        Same,
    ),
    p(
        "TextSelector",
        &["ADBE Text Wiggly Lock Dim"],
        "lock_dimensions",
        Bool,
    ),
    p(
        "TextSelector",
        &["ADBE Text Wiggly Random Seed"],
        "random_seed",
        Int,
    ),
    p(
        "TextSelector",
        &["ADBE Text Expressible Amount"],
        "expression_amount",
        Same,
    ),
];

/// A Range Selector counting in Units: Index has its range in AE's Index
/// Start / End / Offset; BAE keeps one range, in the selector's units (as
/// its scripting does).
const INDEX_RANGE: [PropertyMap; 3] = [
    p("TextSelector", &["ADBE Text Index Start"], "start", Same),
    p("TextSelector", &["ADBE Text Index End"], "end", Same),
    p("TextSelector", &["ADBE Text Index Offset"], "offset", Same),
];

/// Whether an AE property of a text selector is one of Index Start, End and
/// Offset: [`index_range`] takes them (AE keeps them in Units: Percentage too,
/// where they do nothing).
pub(crate) fn is_index_range(prim_type: &str, path: &[crate::names::Segment]) -> bool {
    prim_type == "TextSelector"
        && matches!(path, [only] if INDEX_RANGE.iter().any(|m| m.ae == [only.match_name.as_str()]))
}

/// A shape operator's attributes and token by its AE matchName. Wiggle Paths
/// (AE: Roughen) and Wiggle Transform (Wiggler) share the names of their
/// Correlation, phases and seed; interchange files of older export scripts
/// name both otherwise.
pub(crate) fn shape_operator(attrs: &mut BTreeMap<String, AttrSpec>) {
    let name = attrs.get("match_name").and_then(|a| a.value.as_ref());
    let token = match name.and_then(Value::as_str) {
        Some("ADBE Vector Filter - Roughen") => "wiggle_paths",
        Some("ADBE Vector Filter - Wiggler") => "wiggle_transform",
        _ => return,
    };
    attrs.insert(
        "operator".into(),
        AttrSpec::with_value(Value::Enum(token.into())),
    );
    if token == "wiggle_transform" {
        for shared in ["correlation", "temporal_phase", "spatial_phase", "seed"] {
            if let Some(a) = attrs.remove(&format!("wiggle_paths:{shared}")) {
                attrs.insert(format!("wiggle_transform:{shared}"), a);
            }
        }
    }
}

/// Where AE keeps a prim's properties, for the prims whose attributes do not
/// say it alone: text selectors and mesh layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A Range Selector in Units: Percentage.
    Range,
    /// A Range Selector in Units: Index.
    RangeIndex,
    /// A Wiggly or Expression Selector: everything at its top level.
    Flat,
    /// A mesh layer of this shape ([`mesh::SHAPES`]).
    Mesh(usize),
}

impl Layout {
    /// The layout of a text selector with these attributes.
    pub fn of(selector_type: Option<&str>, units: Option<&str>) -> Layout {
        match (selector_type, units) {
            (Some("wiggly" | "expression"), _) => Layout::Flat,
            (_, Some("index")) => Layout::RangeIndex,
            _ => Layout::Range,
        }
    }
}

/// An imported Range Selector in Units: Index takes its range from AE's
/// Index Start / End / Offset.
pub fn index_range(attrs: &mut BTreeMap<String, AttrSpec>) {
    let units = attrs.get("units").and_then(|a| a.value.as_ref());
    if units.and_then(Value::as_str) != Some("index") {
        return;
    }
    for m in &INDEX_RANGE {
        if let Some(a) = attrs.remove(&crate::names::encode_names(m.ae)) {
            attrs.insert(m.attr.to_owned(), a);
        }
    }
}

/// A text selector's `selector_type` by its AE matchName, as an attribute
/// (a Range Selector's is the default).
pub fn selector_type(attrs: &BTreeMap<String, AttrSpec>) -> Option<AttrSpec> {
    let kind = match attrs.get("match_name")?.value.as_ref()?.as_str()? {
        "ADBE Text Wiggly Selector" => "wiggly",
        "ADBE Text Expressible Selector" => "expression",
        _ => return None,
    };
    Some(AttrSpec::with_value(Value::Enum(kind.into())))
}

/// Text animator properties under the names they had before per-character
/// 3D, in older projects and presets: AE 26.2.1 reads them as the 3D ones.
/// Never written.
static BEFORE_3D: &[PropertyMap] = &[
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Anchor Point"],
        "animator:anchor_point",
        Conv::Flat(0.0),
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Position"],
        "animator:position",
        Conv::Flat(0.0),
    ),
    p(
        "TextAnimator",
        &[ANIMATOR, "ADBE Text Scale"],
        "animator:scale",
        Conv::Flat(100.0),
    ),
];

/// The BAE attribute of an AE property of a `prim_type` prim, by matchName path
/// (first occurrences only: repeats stay `ae:` attributes).
pub fn property(prim_type: &str, path: &[crate::names::Segment]) -> Option<&'static PropertyMap> {
    if path.iter().any(|s| s.occurrence != 1) {
        return None;
    }
    // The entries of each (prim, property matchName), in table order: an
    // import looks up every attribute of every layer.
    static BY_PROPERTY: std::sync::LazyLock<
        std::collections::HashMap<(&'static str, &'static str), Vec<&'static PropertyMap>>,
    > = std::sync::LazyLock::new(|| {
        let mut map: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
        for m in PROPERTIES.iter().chain(BEFORE_3D).chain(mesh::all()) {
            if let Some(last) = m.ae.last() {
                map.entry((m.prim, *last)).or_default().push(m);
            }
        }
        map
    });
    let last = path.last()?;
    BY_PROPERTY
        .get(&(prim_type, last.match_name.as_str()))?
        .iter()
        .copied()
        .find(|m| {
            m.ae.len() == path.len() && m.ae.iter().zip(path).all(|(a, s)| *a == s.match_name)
        })
}

/// The AE property of a BAE attribute of a `prim_type` prim (for exporters).
pub fn property_of_attr(prim_type: &str, attr: &str) -> Option<&'static PropertyMap> {
    PROPERTIES
        .iter()
        .find(|m| m.prim == prim_type && m.attr == attr)
}

/// The AE property of a text selector's attribute: a Range Selector's
/// shared ones (mode, based on, seed) sit under Advanced, a Wiggly or
/// Expression Selector's at its top level.
pub fn selector_property_of_attr(attr: &str, layout: Layout) -> Option<&'static PropertyMap> {
    let index = INDEX_RANGE.iter().filter(|_| layout == Layout::RangeIndex);
    index.chain(PROPERTIES.iter()).find(|m| {
        m.prim == "TextSelector" && m.attr == attr && (layout != Layout::Flat || m.ae.len() == 1)
    })
}

/// An AE-only setting (`ae:<scripting name>`) BAE has an attribute for.
#[derive(Clone, Copy, Debug)]
pub struct SettingMap {
    pub prim: &'static str,
    /// The attribute name in the file (`ae:rotoBezier`).
    pub ae: &'static str,
    pub attr: &'static str,
    /// AE token → BAE token for enums (empty: the value as is).
    pub tokens: &'static [(&'static str, &'static str)],
}

const fn s(prim: &'static str, ae: &'static str, attr: &'static str) -> SettingMap {
    SettingMap {
        prim,
        ae,
        attr,
        tokens: &[],
    }
}

/// AE-only settings → BAE attributes.
pub static SETTINGS: &[SettingMap] = &[
    // How many of the gradient colors are color stops (`crate::export::GRAD_STOPS`).
    s("GradientFill", "ae:gradientColorStops", "color_stops"),
    s("GradientStroke", "ae:gradientColorStops", "color_stops"),
    // How many opacity stops come before the midpoints (`GRAD_OPACITY_STOPS`).
    s("GradientFill", "ae:gradientOpacityStops", "opacity_stops"),
    s("GradientStroke", "ae:gradientOpacityStops", "opacity_stops"),
    s("Comp", "ae:frameBlending", "frame_blending"),
    s("Comp", "ae:draft3d", "draft_3d"),
    s("Comp", "ae:hideShyLayers", "hide_shy_layers"),
    // Drop-frame timecode, and the comp's resolution (Full: 1, 1; Half:
    // 2, 2; custom steps), as Composition Settings sets them.
    s("Comp", "ae:dropFrame", "drop_frame"),
    s("Comp", "ae:resolutionFactor", "resolution"),
    s(
        "Comp",
        "ae:motionBlurAdaptiveSampleLimit",
        "motion_blur_adaptive_limit",
    ),
    s("Layer", "ae:comment", "comment"),
    s("Asset", "ae:invertAlpha", "invert_alpha"),
    s("Layer", "ae:preserveTransparency", "preserve_transparency"),
    s("Layer", "ae:effectsActive", "effects_enabled"),
    SettingMap {
        prim: "Layer",
        ae: "ae:frameBlendingType",
        attr: "frame_blending",
        tokens: &[
            ("no_frame_blend", "off"),
            ("frame_mix", "frame_mix"),
            ("pixel_motion", "pixel_motion"),
        ],
    },
    s("Mask", "ae:rotoBezier", "roto_bezier"),
    s("Path", "ae:rotoBezier", "roto_bezier"),
    // Layer › Mask › Motion Blur and Feather Falloff (the same tokens).
    s("Mask", "ae:maskMotionBlur", "motion_blur"),
    s("Mask", "ae:maskFeatherFalloff", "feather_falloff"),
];

/// The BAE attribute of an AE-only setting.
pub fn setting(prim_type: &str, ae: &str) -> Option<&'static SettingMap> {
    SETTINGS.iter().find(|m| m.prim == prim_type && m.ae == ae)
}

/// The AE-only setting of a BAE attribute (for exporters).
pub fn setting_of_attr(prim_type: &str, attr: &str) -> Option<&'static SettingMap> {
    SETTINGS
        .iter()
        .find(|m| m.prim == prim_type && m.attr == attr)
}

impl SettingMap {
    /// The BAE value of the file's value.
    pub fn import(&self, v: &Value) -> Option<Value> {
        if self.tokens.is_empty() {
            return Some(v.clone());
        }
        let t = v.as_str()?;
        self.tokens
            .iter()
            .find(|(a, _)| *a == t)
            .map(|(_, b)| Value::Enum((*b).into()))
    }

    /// The file's value for a BAE value.
    pub fn export(&self, v: &Value) -> Option<Value> {
        if self.tokens.is_empty() {
            return Some(v.clone());
        }
        let t = v.as_str()?;
        self.tokens
            .iter()
            .find(|(_, b)| *b == t)
            .map(|(a, _)| Value::Enum((*a).into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::{Segment, decode};

    /// The area of a path of straight and of curved segments: positive when it
    /// runs clockwise on the screen.
    #[test]
    fn area_tells_which_way_a_path_runs() {
        let square = BezierPath {
            vertices: vec![[100.0, 80.0], [300.0, 80.0], [300.0, 220.0], [100.0, 220.0]],
            in_tangents: vec![[0.0; 2]; 4],
            out_tangents: vec![[0.0; 2]; 4],
            ..Default::default()
        };
        assert!((area(&square) - 28_000.0).abs() < 1e-6);
        let mut back = square.clone();
        back.vertices.reverse();
        assert!((area(&back) + 28_000.0).abs() < 1e-6);
        // Two vertices, 100 apart: there below, back above.
        let lens = BezierPath {
            vertices: vec![[0.0, 0.0], [100.0, 0.0]],
            out_tangents: vec![[0.0, 40.0], [0.0, -40.0]],
            in_tangents: vec![[0.0, -40.0], [0.0, 40.0]],
            ..Default::default()
        };
        assert!(area(&lens) < -1000.0, "{}", area(&lens));
    }

    /// The schema has AE's least and greatest value of every number
    /// (`tests/ranges.txt`: "matchName|min|max" as AE 26.2.1 says them to
    /// scripts; what it gives was measured to stay within them).
    #[test]
    fn ranges_are_those_of_after_effects() {
        let ae: BTreeMap<&str, [Option<f64>; 2]> = include_str!("../tests/ranges.txt")
            .lines()
            .map(|line| {
                let mut parts = line.split('|');
                let name = parts.next().unwrap();
                let mut end = || match parts.next().unwrap() {
                    "" => None,
                    n => Some(n.parse().unwrap()),
                };
                (name, [end(), end()])
            })
            .collect();
        let mut wrong = Vec::new();
        for m in PROPERTIES.iter().chain(mesh::all()) {
            use bae_model::ValueType::{Float, Int, Time, Vec2, Vec3};
            let ty = bae_model::PrimType::new(m.prim);
            let def = bae_model::schema::attr_def(&ty, m.attr).unwrap();
            let name = *m.ae.last().unwrap();
            // Index Start … share an attribute with Percent Start …
            // (`bae_anim::value_range`).
            if !matches!(def.value_type, Float | Int | Time | Vec2 | Vec3)
                || name.starts_with("ADBE Text Index ")
                || matches!(m.conv, Conv::Flat(_))
            {
                continue;
            }
            let Some(want) = ae.get(name) else {
                wrong.push(format!("{name}: not measured"));
                continue;
            };
            let got = def
                .range
                .map_or([None; 2], |r| r.map(|n| n.is_finite().then_some(n)));
            if got != *want {
                wrong.push(format!(
                    "{} {} ({name}): {got:?}, AE {want:?}",
                    m.prim, m.attr
                ));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Every BAE attribute in the tables is in the bae-model schema of its
    /// prim type, with a value type the conversion can produce.
    #[test]
    fn targets_are_schema_attributes() {
        for m in PROPERTIES.iter().chain(mesh::all()) {
            let ty = bae_model::PrimType::new(m.prim);
            let def = bae_model::schema::attr_def(&ty, m.attr)
                .unwrap_or_else(|| panic!("{} has no {}", m.prim, m.attr));
            if let Conv::Menu(menu) = m.conv {
                for (_, token) in menu {
                    assert!(
                        def.options.contains(token),
                        "{} {}: {token}",
                        m.prim,
                        m.attr
                    );
                }
            }
        }
        for m in SETTINGS {
            let ty = bae_model::PrimType::new(m.prim);
            assert!(
                bae_model::schema::attr_def(&ty, m.attr).is_some(),
                "{} has no {}",
                m.prim,
                m.attr
            );
        }
    }

    /// A mask's motion blur and feather falloff reach the attributes the
    /// renderer reads (they stayed AE data, so a linear falloff drew smooth).
    #[test]
    fn mask_motion_blur_and_falloff_are_settings() {
        let falloff = setting("Mask", "ae:maskFeatherFalloff").unwrap();
        assert_eq!(falloff.attr, "feather_falloff");
        assert_eq!(
            falloff.import(&Value::Enum("linear".into())),
            Some(Value::Enum("linear".into()))
        );
        assert_eq!(
            setting("Mask", "ae:maskMotionBlur").unwrap().attr,
            "motion_blur"
        );
        assert_eq!(
            setting_of_attr("Mask", "feather_falloff").unwrap().ae,
            "ae:maskFeatherFalloff"
        );
    }

    #[test]
    fn lookups_both_ways() {
        let path = decode("ae:ADBE_Transform_Group:ADBE_Position-5F0").unwrap();
        let m = property("Layer", &path).unwrap();
        assert_eq!(m.attr, "transform:position_x");
        assert!(property("Mask", &path).is_none());
        assert_eq!(
            property_of_attr("Layer", "transform:position_x")
                .unwrap()
                .ae,
            m.ae
        );
        let repeat = [Segment {
            match_name: "ADBE Mask Shape".into(),
            occurrence: 2,
        }];
        assert!(property("Mask", &repeat).is_none());
    }

    /// AE's Blend Mode menu of shape groups and paints, with its separators.
    #[test]
    fn shape_blend_modes_follow_ae_menu() {
        let path = [Segment {
            match_name: "ADBE Vector Blend Mode".into(),
            occurrence: 1,
        }];
        for prim in [
            "ShapeGroup",
            "Fill",
            "Stroke",
            "GradientFill",
            "GradientStroke",
        ] {
            let m = property(prim, &path).unwrap_or_else(|| panic!("{prim}"));
            assert_eq!(m.attr, "blend_mode");
            for (ae, token) in [
                (1.0, "normal"),
                (10.0, "screen"),
                (15.0, "overlay"),
                (29.0, "luminosity"),
            ] {
                assert_eq!(
                    m.conv.import(&Value::Float(ae)),
                    Some(Value::Enum(token.into()))
                );
            }
            for separator in [2.0, 8.0, 14.0, 22.0, 25.0] {
                assert_eq!(m.conv.import(&Value::Float(separator)), None);
            }
        }
    }

    /// AE's Shape Direction 2 draws like 1 (AE-SHP-014): it reads as
    /// normal, and normal is written as 1.
    #[test]
    fn shape_direction_two_reads_as_normal() {
        let menu = Conv::Menu(DIRECTION);
        for (ae, token) in [(1.0, "normal"), (2.0, "normal"), (3.0, "reversed")] {
            assert_eq!(
                menu.import(&Value::Float(ae)),
                Some(Value::Enum(token.into()))
            );
        }
        let out = |t: &str| menu.export(&Value::Enum(t.into()));
        assert_eq!(out("normal"), Some(Value::Float(1.0)));
        assert_eq!(out("reversed"), Some(Value::Float(3.0)));
    }

    #[test]
    fn conversions_round_trip() {
        let menu = Conv::Menu(LINE_JOIN);
        let v = menu.import(&Value::Float(2.0)).unwrap();
        assert_eq!(v, Value::Enum("round".into()));
        assert_eq!(menu.export(&v), Some(Value::Float(2.0)));
        assert_eq!(menu.import(&Value::Float(9.0)), None);
        let t = Conv::Seconds.import(&Value::Float(1.5)).unwrap();
        assert_eq!(t, Value::Time(Time::from_seconds(1.5)));
        assert_eq!(Conv::Seconds.export(&t), Some(Value::Float(1.5)));
        let b = Conv::Bool.import(&Value::Float(1.0)).unwrap();
        assert_eq!(Conv::Bool.export(&b), Some(Value::Float(1.0)));
        let fb = setting("Layer", "ae:frameBlendingType").unwrap();
        let v = fb.import(&Value::Enum("no_frame_blend".into())).unwrap();
        assert_eq!(v, Value::Enum("off".into()));
        assert_eq!(fb.export(&v), Some(Value::Enum("no_frame_blend".into())));
    }
}

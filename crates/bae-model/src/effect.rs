//! Effect definitions and parameters (ARCHITECTURE §15).
//!
//! Parameter types are a superset of AE's (`PF_Param_*`), every parameter has a stable
//! numeric ID that matches AE's parameter index — the number at the end of a parameter
//! matchName (`ADBE Gaussian Blur 2-0001` → 1) — so AE projects and plugins map 1:1.
//! Parameter values are ordinary attributes named `param:NNNN` on the `Effect` prim, so
//! they animate, compose, sync and undo like everything else; an effect instance also
//! has an opaque `state` slot (AE sequence data).
//!
//! Effects of plugins that are not installed keep every attribute untouched and are
//! reported as placeholders ([`EffectStatus`]) until the plugin comes back or the
//! project goes back to AE.

pub mod camera_tracks;
pub mod exr;
pub mod stabilizer;
use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compose::PrimView;
use crate::prim::PrimType;
use crate::value::{Value, ValueType};

/// Attribute name of parameter `id` (`param:0001`).
pub fn param_attr(id: u32) -> String {
    format!("param:{id:04}")
}

/// Parameter ID of a `param:NNNN` attribute.
pub fn param_id(attr: &str) -> Option<u32> {
    attr.strip_prefix("param:")?.parse().ok()
}

/// How much of its layer a layer parameter reads, as AE's menu beside it says
/// ([`layer_stage_id`]): its source, with its masks, with its masks and effects.
pub const LAYER_STAGES: [&str; 3] = ["Source", "Masks", "Effects & Masks"];

/// The id of the source menu ([`LAYER_STAGES`]: 1, 2, 3; unset: Source) of
/// layer parameter `layer_id`. AE keeps it with the layer, not as a parameter:
/// definitions need not have it.
pub const fn layer_stage_id(layer_id: u32) -> u32 {
    layer_id.wrapping_add(0x10000)
}

/// Attribute of an effect instance naming the mask of its layer it is
/// limited to (Compositing Options > Masks): a reference to a `Mask` prim.
pub const MASK_ATTR: &str = "compositing:mask";

/// Attribute of an effect instance holding a pseudo effect's definition
/// (an [`EffectDef`] as JSON), from the project or preset that brought it.
pub const DEFINITION_ATTR: &str = "definition";

/// Attribute of an effect instance holding what its plug-in keeps besides the
/// parameters (AE's sequence data: an Element 3D scene, which mocha project is
/// its own), as an AE project has it. Only the plug-in knows what it is.
pub const STATE_ATTR: &str = "state";

/// The parameter ID evaluation gives a plug-in's effect its [`STATE_ATTR`] with:
/// no parameter has it.
pub const STATE_PARAM: u32 = u32::MAX;

/// Per-instance AE control labels, popup choices and UI flags by parameter ID.
pub const AEX_CONTROLS_ATTR: &str = "aex:controls";

/// Whether `match_name` names a pseudo effect: one AE users define in XML
/// (`Pseudo/…`; Dropdown Menu Controls among them). It draws nothing; its
/// definition travels with its instances ([`DEFINITION_ATTR`]).
pub fn is_pseudo(match_name: &str) -> bool {
    match_name.starts_with("Pseudo/")
}

/// The category of effects no menu or list shows, as AE has it: their makers took them out
/// of use, and they are there for the projects that have them.
pub const UNLISTED: &str = "_Obsolete";

/// The product whose effect `match_name` names, if BAE leaves it out on
/// purpose. Its plug-in is not read, and nothing warns that it is missing:
/// only Effect Controls says so. An instance keeps its data like any effect
/// BAE does not have.
///
/// Cineware renders Cinema 4D files with Maxon's own programs. mocha shape
/// needs a suite Adobe does not publish (PF AE Private Effect Suite).
pub fn left_out(match_name: &str) -> Option<&'static str> {
    match match_name {
        "CINEMA 4D Effect" => Some("Cineware"),
        "ISL MochaShapeImporter" => Some("mocha shape"),
        _ => None,
    }
}

/// Parameter kinds (AE `PF_Param_*` superset).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ParamKind {
    /// Numeric slider (AE slider and float slider). `valid_*` bound accepted values,
    /// `slider_*` the visible slider range.
    Slider {
        valid_min: f64,
        valid_max: f64,
        slider_min: f64,
        slider_max: f64,
        #[serde(default)]
        precision: u8,
        /// Integer slider (AE `PF_Param_SLIDER`).
        #[serde(default)]
        integer: bool,
        /// `none`, `percent`, `fraction` (the value's share of the valid
        /// range, shown as a percentage: AE's fixed sliders with the percent
        /// flag), `pixels`, `degrees` (display only).
        #[serde(default = "none_str")]
        display: String,
    },
    Angle,
    Checkbox,
    Color,
    Point,
    Point3d,
    /// Popup menu; the value is the 1-based index, as in AE.
    Popup {
        options: Vec<String>,
    },
    /// A layer of the same comp (value: prim_ref; an empty string: None;
    /// no value: where the parameter starts, [`ParamFlags::default_ref`]).
    Layer,
    /// Start of a twirly group; parameters until the matching `GroupEnd` belong to it.
    GroupStart,
    GroupEnd,
    /// Curves as a flat list of (channel, x, y) control points.
    CurvePoints,
    /// Opaque plugin-defined data (value: bytes), or numeric data kept as a
    /// list of numbers so that it animates element by element (AE's Levels
    /// and Hue/Saturation interpolate their data that way).
    ArbitraryData,
    /// Editable Unicode text.
    Text,
    /// A mask of the layer (value: prim_ref to a Mask prim).
    Path,
    /// A button (no value; clicking triggers the plugin).
    Button,
    /// A read-only visualization derived from other parameters. Stores no value.
    Display,
}

fn none_str() -> String {
    "none".to_owned()
}

impl ParamKind {
    /// The least and the greatest number a value has, as AE says them
    /// (`minValue`, `maxValue`): what an expression's result is brought into.
    /// Angles and points have no range.
    pub fn range(&self) -> Option<[f64; 2]> {
        const COLOR: f64 = 3_921_568.627_450_98;
        match self {
            ParamKind::Slider {
                valid_min,
                valid_max,
                ..
            } => Some([*valid_min, *valid_max]),
            ParamKind::Checkbox => Some([0.0, 1.0]),
            ParamKind::Popup { options } => Some([1.0, options.len() as f64]),
            ParamKind::Color => Some([-COLOR, COLOR]),
            _ => None,
        }
    }

    /// Value type stored in the `param:NNNN` attribute, if this control owns one.
    pub fn value_type(&self) -> Option<ValueType> {
        Some(match self {
            ParamKind::Slider { integer: true, .. } => ValueType::Int,
            ParamKind::Slider { .. } | ParamKind::Angle => ValueType::Float,
            ParamKind::Checkbox => ValueType::Bool,
            ParamKind::Color => ValueType::Color,
            ParamKind::Point => ValueType::Vec2,
            ParamKind::Point3d => ValueType::Vec3,
            ParamKind::Popup { .. } => ValueType::Int,
            ParamKind::Layer | ParamKind::Path => ValueType::PrimRef,
            ParamKind::CurvePoints => ValueType::FloatList,
            ParamKind::Text => ValueType::String,
            ParamKind::ArbitraryData => ValueType::Bytes,
            ParamKind::GroupStart
            | ParamKind::GroupEnd
            | ParamKind::Button
            | ParamKind::Display => return None,
        })
    }
}

/// Parameter flags (AE `PF_ParamFlag_*` / `PF_PUI_*` subset).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ParamFlags {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// The plugin wants to be told when the value changes (AE "supervise").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub supervise: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_animate: bool,
    /// The value never depends on time even if keyframed (AE `CANNOT_TIME_VARY`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_time_vary: bool,
    /// The row starts twirled closed in Effect Controls (AE
    /// `COLLAPSE_TWIRLY` / `START_COLLAPSED`): a group's contents, a
    /// slider's slider, an angle's dial.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// Parameter has a custom-drawn UI (control panel or comp viewer).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom_ui: bool,
    /// The default (a point) is a fraction of the layer size, as AE's
    /// `PF_ADD_POINT` percentages: an instance starts at `default × layer
    /// size`. A 3D point's z stays absolute.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub relative_default: bool,
    /// The default is in AE reference-layer pixels (640 × 360), rather than layer pixels.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reference_point_default: bool,
    /// How AE stores the parameter (the SDK's `PF_Param_*`: 1 integer
    /// slider, 2 fixed-point slider, 10 float slider, 9 no data …), for an
    /// AE plug-in's parameter or one read from an .aep: what an .aep written
    /// again must say, which [`ParamKind`] alone does not tell (a fixed
    /// slider is not a float one). `None` for BAE's own effects (AE's
    /// table of its built-in effects has theirs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ae_type: Option<u8>,
    /// What a layer or path parameter starts on: a layer parameter on the
    /// effect's own layer ([`OWN_LAYER`]), a path parameter on the layer's
    /// n-th mask (n from 1: Stroke's Path on the first). 0: on nothing.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub default_ref: i32,
    /// The id BAE knew the parameter by before it had the one AE gives it:
    /// an old project's effect has its value there until
    /// `effect.renumber_params` has moved it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub former_id: Option<u32>,
    /// A checkbox that AE has no name for: what is called its name is the text beside
    /// its box, and the name column is empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nameless: bool,
}

/// [`ParamFlags::default_ref`] of a layer parameter that starts on the
/// effect's own layer (AE's `PF_LayerDefault_MYSELF`).
pub const OWN_LAYER: i32 = -1;

fn is_zero(n: &i32) -> bool {
    *n == 0
}

/// Whether effects on a layer of this kind see a composition-sized image
/// after placement. This also determines the space of authored point values,
/// for 2D and 3D layers alike. Mask vertices themselves stay layer-local.
/// Text and shape layers, and `collapsed` ones: pre-comps with Collapse
/// Transformations and vector footage with Continuously Rasterize on. AE keeps
/// the points as fractions of that image's size, so its numbers change when
/// the switch does (AE 26.2.1).
pub fn effects_in_comp_space(kind: &str, collapsed: bool) -> bool {
    matches!(kind, "shape" | "text") || collapsed
}

/// [`effects_in_comp_space`] for the layer `layer` of `stage`.
pub fn layer_effects_in_comp_space(stage: &crate::Stage, layer: &crate::PrimView<'_>) -> bool {
    let vector = || {
        layer
            .value("source")
            .and_then(Value::as_prim_ref)
            .and_then(|s| stage.prim(s))
            .is_some_and(|s| s.value("kind").and_then(Value::as_str) == Some("vector"))
    };
    let on = layer
        .value("collapse_transformation")
        .and_then(Value::as_bool)
        == Some(true);
    layer
        .value("kind")
        .and_then(Value::as_str)
        .is_some_and(|kind| effects_in_comp_space(kind, on && (kind == "pre_comp" || vector())))
}

/// Coordinate system of point controls for a layer or one of its children.
/// The names are also returned to scripts and MCP clients.
pub fn point_space(stage: &crate::Stage, path: &crate::PrimPath) -> &'static str {
    let in_comp = std::iter::once(path.clone())
        .chain(path.ancestors())
        .find_map(|p| {
            let layer = stage.prim(&p)?;
            layer
                .is_a(&PrimType::LAYER)
                .then(|| layer_effects_in_comp_space(stage, &layer))
        });
    if in_comp == Some(true) {
        "composition"
    } else {
        "layer"
    }
}

/// Coordinate units of an unauthored effect point. Authored points use
/// full-resolution effect input pixels (see [`effects_in_comp_space`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointDefaultSpace {
    Pixels,
    LayerFraction,
    AeReference,
}

impl ParamFlags {
    pub fn point_default_space(self) -> PointDefaultSpace {
        if self.relative_default {
            PointDefaultSpace::LayerFraction
        } else if self.reference_point_default {
            PointDefaultSpace::AeReference
        } else {
            PointDefaultSpace::Pixels
        }
    }
}

impl PointDefaultSpace {
    /// Resolve the default in pixels relative to the effect input's origin.
    pub fn layer_pixels(self, [x, y]: [f64; 2], [w, h]: [f64; 2]) -> [f64; 2] {
        match self {
            Self::Pixels => [x, y],
            Self::LayerFraction => [x * w, y * h],
            Self::AeReference => [x * w * (1. / 640.), y * h * (1. / 360.)],
        }
    }
}

/// One parameter of an effect definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectParamDef {
    /// Stable numeric ID (AE parameter index / disk ID).
    pub id: u32,
    pub name: String,
    /// AE parameter matchName if it has one (e.g. `ADBE Gaussian Blur 2-0001`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_name: Option<String>,
    #[serde(flatten)]
    pub kind: ParamKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "is_default_flags")]
    pub flags: ParamFlags,
}

fn is_default_flags(f: &ParamFlags) -> bool {
    *f == ParamFlags::default()
}

/// The plugin an effect comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginRef {
    pub id: String,
    pub version: String,
}

/// An effect type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectDef {
    /// Identity, e.g. `ADBE Gaussian Blur 2` or `com.example.glow`.
    pub match_name: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    /// `None` for built-in effects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginRef>,
    pub params: Vec<EffectParamDef>,
    /// Safe to render on several threads at once (AE multi-frame rendering).
    #[serde(default)]
    pub thread_safe: bool,
    #[serde(default)]
    pub gpu: bool,
}

impl EffectDef {
    pub fn param(&self, id: u32) -> Option<&EffectParamDef> {
        self.params.iter().find(|p| p.id == id)
    }
}

/// What After Effects knows an effect by: the first 31 bytes of its plug-in's match
/// name (AE 26.3; many of Red Giant Universe's are longer). An AE project has these,
/// and AE does not open one with a longer name.
pub fn ae_name(match_name: &str) -> &str {
    let mut end = match_name.len().min(31);
    while !match_name.is_char_boundary(end) {
        end -= 1;
    }
    &match_name[..end]
}

/// What `match_name` is registered as: [`ae_name`], so that an effect is found by its
/// plug-in's whole name too, as BAE's projects had it before. (`<plug-in>/<effect>`,
/// BAE's own kind of plug-ins and AE's pseudo effects, stays whole.)
pub fn registered_name(match_name: &str) -> &str {
    if match_name.contains('/') {
        match_name
    } else {
        ae_name(match_name)
    }
}

/// What the app knows about an `Effect` prim.
#[derive(Clone, Debug, PartialEq)]
pub enum EffectStatus<'a> {
    Known(&'a EffectDef),
    /// Provided by a plugin that is not installed: shown as a placeholder, data kept.
    MissingPlugin {
        match_name: String,
        plugin: Option<PluginRef>,
    },
}

/// Effect definitions by match name (built-in effects and plugins register here).
#[derive(Debug, Default)]
pub struct EffectRegistry {
    defs: IndexMap<String, EffectDef>,
}

impl EffectRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register or replace a definition.
    pub fn register(&mut self, def: EffectDef) {
        let name = registered_name(&def.match_name).to_owned();
        self.defs.insert(name, def);
    }

    pub fn get(&self, match_name: &str) -> Option<&EffectDef> {
        self.defs.get(registered_name(match_name))
    }

    pub fn iter(&self) -> impl Iterator<Item = &EffectDef> {
        self.defs.values()
    }

    /// Remove every effect of a plugin (plugin unloaded).
    pub fn unregister_plugin(&mut self, plugin_id: &str) -> usize {
        let before = self.defs.len();
        self.defs
            .retain(|_, d| d.plugin.as_ref().is_none_or(|p| p.id != plugin_id));
        before - self.defs.len()
    }

    /// Status of an `Effect` prim; `None` if the prim is not an effect.
    pub fn status<'a>(&'a self, prim: &PrimView<'_>) -> Option<EffectStatus<'a>> {
        if !prim.is_a(&PrimType::EFFECT) {
            return None;
        }
        let match_name = prim.value("match_name")?.as_str()?.to_owned();
        Some(match self.get(&match_name) {
            Some(def) => EffectStatus::Known(def),
            None => {
                let s = |n| prim.value(n).and_then(Value::as_str).map(str::to_owned);
                EffectStatus::MissingPlugin {
                    match_name,
                    plugin: s("plugin:id").map(|id| PluginRef {
                        id,
                        version: s("plugin:version").unwrap_or_default(),
                    }),
                }
            }
        })
    }

    /// Check a parameter value against a known effect definition. Unknown effects and
    /// parameters are accepted (placeholders keep whatever they hold).
    pub fn check_param(&self, match_name: &str, attr: &str, value: &Value) -> Result<(), String> {
        let (Some(def), Some(id)) = (self.get(match_name), param_id(attr)) else {
            return Ok(());
        };
        let Some(p) = def.param(id) else {
            return Ok(());
        };
        let Some(want) = p.kind.value_type() else {
            return Err(format!("parameter {id} ({}) has no value", p.name));
        };
        let got = value.value_type();
        let numeric_data = want == ValueType::Bytes && got == ValueType::FloatList;
        if got != want && !(want == ValueType::Float && got == ValueType::Int) && !numeric_data {
            return Err(format!(
                "parameter {id} ({}) expects {want:?}, got {got:?}",
                p.name
            ));
        }
        if let (ParamKind::Popup { options }, Value::Int(i)) = (&p.kind, value)
            && (*i < 1 || *i as usize > options.len())
        {
            return Err(format!(
                "parameter {id} ({}): popup index {i} out of 1..={}",
                p.name,
                options.len()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {

    /// An AE parameter type is kept when there is one and left out of the
    /// JSON when not, so files from before read the same.
    /// AE has room for 31 bytes; an effect is found by its plug-in's whole name too.
    #[test]
    fn a_long_match_name_is_known_by_what_ae_keeps_of_it() {
        let whole = "Universe_Stylize_Error_Diffuse_Dither";
        let known = "Universe_Stylize_Error_Diffuse_";
        assert_eq!(ae_name(whole), known);
        assert_eq!(ae_name("CC Glass"), "CC Glass");
        assert_eq!(
            ae_name("012345678901234567890123456789\u{e9}"),
            "012345678901234567890123456789"
        );
        let mut all = EffectRegistry::new();
        let def = |name: &str| EffectDef {
            match_name: name.into(),
            name: "Dither".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: false,
        };
        all.register(def(known));
        assert_eq!(all.get(whole).unwrap().match_name, known);
        assert!(all.get("Universe_Stylize_Error").is_none());
        let ours = "com.example.a-rather-long-plugin/effect";
        all.register(def(ours));
        assert_eq!(all.get(ours).unwrap().match_name, ours);
        assert!(all.get(&ours[..31]).is_none());
    }

    #[test]
    fn the_ae_parameter_type_is_kept_when_there_is_one() {
        let none = ParamFlags::default();
        assert!(!serde_json::to_string(&none).unwrap().contains("ae_type"));
        let fixed = ParamFlags {
            ae_type: Some(2),
            ..ParamFlags::default()
        };
        let json = serde_json::to_string(&fixed).unwrap();
        assert_eq!(json, r#"{"ae_type":2}"#);
        assert_eq!(serde_json::from_str::<ParamFlags>(&json).unwrap(), fixed);
        assert_eq!(serde_json::from_str::<ParamFlags>("{}").unwrap(), none);
    }

    use super::*;

    #[test]
    fn param_names() {
        assert_eq!(param_attr(1), "param:0001");
        assert_eq!(param_id("param:0012"), Some(12));
        assert_eq!(param_id("opacity"), None);
        crate::error::validate_attr_name(&param_attr(9999)).unwrap();
    }

    #[test]
    fn definition_json_and_checks() {
        let def: EffectDef = serde_json::from_value(serde_json::json!({
            "match_name": "ADBE Gaussian Blur 2",
            "name": "Gaussian Blur",
            "category": "Blur & Sharpen",
            "params": [
                {"id": 1, "name": "Blurriness", "kind": "slider", "valid_min": 0.0, "valid_max": 3000.0,
                 "slider_min": 0.0, "slider_max": 50.0, "default": {"type": "float", "value": 0.0}},
                {"id": 2, "name": "Blur Dimensions", "kind": "popup",
                 "options": ["Horizontal and Vertical", "Horizontal", "Vertical"],
                 "default": {"type": "int", "value": 1}},
                {"id": 3, "name": "Repeat Edge Pixels", "kind": "checkbox"}
            ]
        }))
        .unwrap();
        let mut reg = EffectRegistry::new();
        reg.register(def);
        let m = "ADBE Gaussian Blur 2";
        reg.check_param(m, "param:0001", &Value::Float(12.0))
            .unwrap();
        reg.check_param(m, "param:0001", &Value::Int(12)).unwrap();
        assert!(
            reg.check_param(m, "param:0001", &Value::Bool(true))
                .is_err()
        );
        assert!(reg.check_param(m, "param:0002", &Value::Int(4)).is_err());
        reg.check_param(m, "param:0002", &Value::Int(3)).unwrap();
        reg.check_param(
            "com.missing.fx",
            "param:0001",
            &Value::String("kept".into()),
        )
        .unwrap();
        let json = serde_json::to_value(reg.get(m).unwrap()).unwrap();
        assert_eq!(json["params"][1]["kind"], "popup");
        assert_eq!(reg.unregister_plugin("none"), 0);
    }

    /// Arbitrary data holds bytes, or numbers that animate element-wise.
    #[test]
    fn arbitrary_data_may_hold_numbers() {
        let def: EffectDef = serde_json::from_value(serde_json::json!({
            "match_name": "ADBE Easy Levels2",
            "name": "Levels",
            "category": "Color Correction",
            "params": [{"id": 2, "name": "Histogram", "kind": "arbitrary_data"}]
        }))
        .unwrap();
        let mut reg = EffectRegistry::new();
        reg.register(def);
        let m = "ADBE Easy Levels2";
        reg.check_param(m, "param:0002", &Value::Bytes(vec![0; 8].into()))
            .unwrap();
        reg.check_param(m, "param:0002", &Value::FloatList(vec![0.0; 25]))
            .unwrap();
        assert!(
            reg.check_param(m, "param:0002", &Value::Float(1.0))
                .is_err()
        );
    }
}

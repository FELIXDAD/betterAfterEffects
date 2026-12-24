//! A layer's Photoshop layer styles (BAE's `layer_styles` prim) as AE's
//! Layer Styles group, laid out as AE 26.2.1 writes it (tests/aep/t27):
//! Blending Options (and its Advanced group), then every style AE has in
//! its order, each marked added and on, added and off, or not added; a
//! stream only for a property away from AE's default.
use super::property::{BLEND_SWITCH, FILL_OPACITY, GLOBAL_LIGHT};
use super::*;
use bae_model::effect::param_attr;
use bae_model::layer_styles::{self as styles, Control, Field, GROUPS, Group};

/// AE's styles in the order AE keeps them.
const AE_STYLES: [&str; 10] = [
    "dropShadow",
    "innerShadow",
    "outerGlow",
    "innerGlow",
    "bevelEmboss",
    "chromeFX",
    "solidFill",
    "gradientFill",
    "patternFill",
    "frameFX",
];

/// `tdsb` of a group AE shows and has on; bit 0 is on, bit 1 hidden (a
/// style not added, or the whole group when no style is).
const ON: u8 = 1;
const HIDDEN: u8 = 2;

/// The layer's own styles (export gives a layer that shows its source's
/// styles a copy of them, `crate::export`).
pub(super) fn of(layer: &PrimTree) -> Option<&PrimTree> {
    layer.children.iter().find(|c| c.name == styles::PRIM)
}

/// Whether `layer` has a Layer Styles group in AE (cameras and lights have
/// none).
pub(super) fn has_group(kind: &str) -> bool {
    !matches!(kind, "camera" | "light")
}

/// A style's state in `t`: `None` when not added, else whether it is on.
pub(super) fn added(t: &PrimTree, g: &Group) -> Option<bool> {
    let a = t.spec.attrs.get(&param_attr(g.enabled))?;
    let v = a
        .value
        .as_ref()
        .or_else(|| a.keyframes.values().next().map(|k| &k.value));
    Some(v.is_none_or(on))
}

/// A switch's value: BAE keeps a boolean, an exported project AE's number.
fn on(v: &Value) -> bool {
    v.as_bool().or_else(|| v.as_f64().map(|n| n != 0.)) != Some(false)
}

/// A stream's kind and a slider's range.
type Kind = (u8, Option<(f64, f64)>);

/// How AE lays out `f`'s stream: its kind (`super::effects` or
/// `super::property`) and a slider's range. The ranges are AE's slider
/// ranges: the valid range up to 100, but Bevel and Emboss' Depth and
/// Size and the overlays' Scale go to their maximum.
pub(super) fn kind(f: &Field) -> Kind {
    let blending = f.id < 100;
    match f.kind {
        Control::Number(_, min, max) => {
            let max = match f.match_name {
                "bevelEmboss/strengthRatio"
                | "bevelEmboss/blur"
                | "gradientFill/scale"
                | "patternFill/scale" => max,
                _ => max.min(100.),
            };
            let kind = if f.match_name == "ADBE Layer Fill Opacity2" {
                FILL_OPACITY
            } else {
                effects::FLOAT_SLIDER
            };
            (kind, Some((min, max)))
        }
        Control::Angle(_) if blending => (GLOBAL_LIGHT, None),
        Control::Angle(_) => (effects::ANGLE, None),
        Control::Switch(_) | Control::Menu(..) if blending => (BLEND_SWITCH, None),
        Control::Switch(_) | Control::Menu(..) => (effects::POPUP, None),
        Control::Color(_) => (effects::COLOR, None),
        Control::Point => (effects::POINT, None),
        // Laid out as a shape's (`Chunks::style_gradient`).
        Control::Gradient => (effects::NO_DATA, None),
    }
}

/// The style property `attr` (of a `layer_styles` prim) and its place under
/// the layer; `None` for a gradient, which AE does not publish.
pub(super) fn place(attr: &str) -> Option<(&'static Field, Vec<String>)> {
    let id = bae_model::effect::param_id(attr)?;
    let (group, f) = GROUPS
        .iter()
        .find_map(|g| Some((g, g.fields.iter().find(|f| f.id == id)?)))?;
    if matches!(f.kind, Control::Gradient) {
        return None;
    }
    let mut place = vec!["ADBE Layer Styles".to_owned()];
    if std::ptr::eq(group, &GROUPS[0]) {
        place.push("ADBE Blend Options Group".to_owned());
        if !matches!(f.kind, Control::Angle(_)) {
            place.push("ADBE Adv Blend Group".to_owned());
        }
    } else {
        place.push(format!("{}/enabled", group.token));
    }
    place.push(f.match_name.to_owned());
    Some((f, place))
}

/// Whether `a` (of field `f`) is at AE's default, which BAE's style
/// fields share (checked against AE 26.2.1): AE writes no stream then.
pub(super) fn at_default(f: &Field, a: &AttrSpec) -> bool {
    a.keyframes.is_empty()
        && a.expression.is_none()
        && a.value.as_ref().is_none_or(|v| same(v, &f.initial()))
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::FloatList(x), Value::FloatList(y)) => x == y,
        _ => match (property::components(a), property::components(b)) {
            (Ok(x), Ok(y)) => {
                x.len() == y.len() && x.iter().zip(&y).all(|(x, y)| (x - y).abs() < 1e-6)
            }
            _ => false,
        },
    }
}

/// What in `t` (a `layer_styles` prim) the writer leaves out or cannot lay
/// out as AE's: Blend If ranges in use (Use Source's Blend Ranges on) on a layer
/// that does not show the PSD layer they are of (`of_psd`: it does, and AE takes
/// them from that file itself), a style turned on and off by keys (AE cannot),
/// and parameters BAE's styles do not have or of a type their field does not
/// take. Each with the style's English name and the parameter's id.
pub(super) fn not_written(t: &PrimTree, of_psd: bool) -> Vec<(Problem, &'static str, u32)> {
    let mut out = Vec::new();
    let value = |id: u32| {
        t.spec
            .attrs
            .get(&param_attr(id))
            .and_then(|a| a.value.as_ref())
    };
    for (k, a) in &t.spec.attrs {
        let Some(id) = k.strip_prefix("param:").and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        if id == styles::SOURCE_BLEND_RANGES {
            // "Use Source's Blend Ranges" (on by default).
            let ranges = GROUPS[0]
                .fields
                .iter()
                .find(|f| f.match_name == "ADBE Blend Ranges");
            if !of_psd && ranges.is_none_or(|f| value(f.id).is_none_or(on)) {
                out.push((Problem::BlendIf, GROUPS[0].name, id));
            }
            continue;
        }
        // (As Blend If: AE takes it from the file.)
        if of_psd && [styles::STROKE_GRADIENT, styles::PATTERN_TILE].contains(&id) {
            continue;
        }
        let group = GROUPS.get((id / 100) as usize);
        if let Some(g) = group.filter(|g| g.enabled == id) {
            if !a.keyframes.is_empty() {
                out.push((Problem::Parameter, g.name, id));
            }
            continue;
        }
        let Some(field) = styles::field_by_id(id) else {
            out.push((Problem::Parameter, group.map_or("", |g| g.name), id));
            continue;
        };
        let g = &GROUPS[(id / 100) as usize];
        let values = a.value.iter().chain(a.keyframes.values().map(|k| &k.value));
        let typed = values.into_iter().all(|v| match (field.kind, v) {
            (Control::Gradient, Value::FloatList(_)) => true,
            (Control::Gradient, _) => false,
            (Control::Color(_), v) => matches!(v, Value::Color(_)),
            (Control::Point, v) => matches!(v, Value::Vec2(_)),
            (_, Value::Float(_) | Value::Int(_) | Value::Bool(_)) => true,
            _ => false,
        });
        if !typed {
            out.push((Problem::Parameter, g.name, id));
        }
    }
    out
}

const PATTERN: &str = "patternFill";
/// Pattern Overlay's properties, in AE's order, as [`kind`] has the others'.
/// (The pattern itself is not in a project: AE takes it from the PSD file.)
const PATTERN_FIELDS: [(&str, Kind); 5] = [
    ("patternFill/mode2", (effects::POPUP, None)),
    (
        "patternFill/opacity",
        (effects::FLOAT_SLIDER, Some((0., 100.))),
    ),
    ("patternFill/align", (effects::POPUP, None)),
    (
        "patternFill/scale",
        (effects::FLOAT_SLIDER, Some((1., 1000.))),
    ),
    ("patternFill/phase", (effects::POINT, None)),
];

/// A layer's Pattern Overlay as BAE kept it before 0.2.4: read from an AE
/// project, as AE's properties.
struct Pattern<'a> {
    layer: &'a PrimTree,
    on: bool,
}

impl<'a> Pattern<'a> {
    fn of(layer: &'a PrimTree) -> Option<Self> {
        let mut names = layer.spec.attrs.keys();
        names.any(|k| check::pattern_overlay(k)).then_some(())?;
        let group = names::encode_names(&["ADBE Layer Styles", "patternFill/enabled"]);
        let on = value(layer, &group).is_none_or(on);
        Some(Pattern { layer, on })
    }

    fn value(&self, mn: &str) -> Option<&'a AttrSpec> {
        let path = ["ADBE Layer Styles", "patternFill/enabled", mn];
        self.layer.spec.attrs.get(&names::encode_names(&path))
    }
}

/// What `not_written` finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Problem {
    BlendIf,
    Parameter,
}

impl Chunks {
    /// AE's Layer Styles group for a layer with `styles` (BAE's prim), or
    /// none (the group AE keeps hidden on every layer without styles).
    /// `aspect`: the layer's width / height (kept with a point); `of_psd`: see
    /// [`not_written`].
    pub(super) fn layer_styles(
        &mut self,
        layer: &PrimTree,
        timing: Timing,
        aspect: f64,
        of_psd: bool,
    ) -> Result<()> {
        let styles = of(layer);
        if let Some(t) = styles
            && let Some((problem, style, _)) = not_written(t, of_psd).first()
        {
            return Err(format_error(format!(
                "layer style {style}: {problem:?} cannot be written"
            )));
        }
        let shown = |t: &&PrimTree| {
            GROUPS[1..].iter().any(|g| added(t, g).is_some())
                // (Hidden, AE does not look for them in the PSD either.)
                || t.spec.attrs.contains_key(&param_attr(styles::SOURCE_BLEND_RANGES))
                || GROUPS[0].fields.iter().any(|f| {
                    t.spec
                        .attrs
                        .get(&param_attr(f.id))
                        .is_some_and(|a| !at_default(f, a))
                })
        };
        let pattern = Pattern::of(layer);
        let styles = styles.filter(|t| pattern.is_some() || shown(t));
        let hidden = if styles.is_some() { 0 } else { HIDDEN };
        let mut root = Self::group("-_0_/-");
        root.0[11] = hidden | u8::from(styles.is_none_or(|t| flag(t, "enabled", true)));
        let written = |f: &Field| {
            styles
                .and_then(|t| t.spec.attrs.get(&param_attr(f.id)))
                .filter(|a| !at_default(f, a))
        };
        // Blending Options: Global Light, then the Advanced group.
        let mut options = Self::group("-_0_/-");
        options.0[11] = hidden | ON;
        let mut advanced = Self::group("-_0_/-");
        for f in GROUPS[0].fields {
            if let Some(a) = written(f) {
                let into = if matches!(f.kind, Control::Angle(_)) {
                    &mut options
                } else {
                    &mut advanced
                };
                into.style_value(f.match_name, a, timing, kind(f), aspect)?;
            }
        }
        options.subgroup("ADBE Adv Blend Group", advanced);
        root.subgroup("ADBE Blend Options Group", options);
        for token in AE_STYLES {
            let mut group = Self::group("-_0_/-");
            let style =
                styles::group(token).and_then(|g| Some((g, styles.and_then(|t| added(t, g))?)));
            group.0[11] = match style {
                None => HIDDEN,
                Some((_, on)) => u8::from(on),
            };
            if let Some(pattern) = pattern.as_ref().filter(|_| token == PATTERN) {
                group.0[11] = u8::from(pattern.on);
                for (mn, kind) in PATTERN_FIELDS {
                    if let Some(a) = pattern.value(mn) {
                        group.style_value(mn, a, timing, kind, aspect)?;
                    }
                }
            }
            if let Some((g, _)) = style {
                for f in g.fields {
                    let Some(a) = written(f) else { continue };
                    if matches!(f.kind, Control::Gradient) {
                        group.style_gradient(f.match_name, a, timing)?;
                    } else {
                        group.style_value(f.match_name, a, timing, kind(f), aspect)?;
                    }
                }
            }
            root.subgroup(&format!("{token}/enabled"), group);
        }
        self.subgroup("ADBE Layer Styles", root);
        Ok(())
    }
}

//! What a project holds that a new `.aep` cannot carry yet, found before a
//! byte is written ([`unwritable`]): each with the comp and layer (or the
//! footage item) it is on, for "Save as AE project" to say so.

use super::definitions::{Definition, Definitions};
use super::effects::{self, EffectDefs};
use super::layer_styles::{self, Problem};
use super::{children, name, string};
use crate::Interchange;
use crate::aep::profiles;
use bae_model::effect::{param_attr, param_id};
use bae_model::{AttrSpec, EffectDef, PrimTree, Value};

/// Something a new `.aep` cannot carry yet, and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotWritable {
    /// The comp and layer (`Comp › Layer`), or the footage item's name.
    pub place: String,
    pub what: Unwritable,
}

/// The kinds of content a new `.aep` cannot carry yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unwritable {
    /// A layer of a kind AE files have no place for here.
    LayerKind(String),
    /// A parameter of an effect: of a kind this writer does not know, one
    /// BAE's definition of one of AE's effects lacks, one only BAE has (set
    /// away from its default), or data out of AE's range (more than 16 curve
    /// points, 32 in Lumetri).
    EffectParameter {
        /// The effect's name.
        effect: String,
        match_name: String,
        id: u32,
        /// The parameter's name in English; its number where it has none.
        name: String,
    },
    /// One of AE's own effects BAE has no definition of (its parameters'
    /// defaults and ranges are not known).
    UnknownEffect(String),
    /// One of AE's effects whose parameters nobody has seen AE write.
    UnknownLayout(String),
    /// A plug-in's effect whose list of parameters is not at hand: the
    /// plug-in is not installed, and the effect is not from an AE project.
    NoPlugIn(String),
    /// A working gamma other than 2.2 and 2.4.
    WorkingGamma,
    /// A working space (its name) BAE has no profile of.
    WorkingSpace(String),
    /// A property the comp publishes (Essential Graphics) that AE has not.
    EssentialGraphics,
    /// A layer's layer styles as read from an AE file (AE's properties, kept
    /// as they were): BAE does not take them over as its own yet, so they
    /// are not written back.
    LayerStyles,
    /// Blend If ranges a layer's styles took from a PSD file the layer does not
    /// show any more: AE has them from the file only.
    BlendIf,
    /// A layer style parameter BAE's styles do not have, or of a type its
    /// field does not take (the style's English name).
    StyleParameter(String),
    /// Content under a layer of a kind this writer does not know (the
    /// group's name).
    LayerContent(String),
    /// Something of a comp or a layer that was not read from the `.aep` it is
    /// from (its name; [`unread`]).
    NotRead(String),
}

impl std::fmt::Display for NotWritable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match &self.what {
            Unwritable::LayerKind(k) => format!("a layer of kind {k}"),
            Unwritable::EffectParameter { effect, name, .. } => {
                format!("{name} of the effect {effect}")
            }
            Unwritable::UnknownEffect(e) => format!("the effect {e}, which BAE does not know"),
            Unwritable::UnknownLayout(e) => format!("the effect {e}, which AE keeps its own way"),
            Unwritable::NoPlugIn(e) => format!("the effect {e}, whose plug-in is not installed"),
            Unwritable::WorkingGamma => "the working gamma".to_owned(),
            Unwritable::WorkingSpace(s) => format!("the working space {s}"),
            Unwritable::EssentialGraphics => "its Essential Graphics".to_owned(),
            Unwritable::LayerStyles => "its layer styles, read from an AE project".to_owned(),
            Unwritable::BlendIf => "the Blend If ranges of its layer styles".to_owned(),
            Unwritable::StyleParameter(s) => format!("a parameter of its {s} layer style"),
            Unwritable::LayerContent(g) => format!("its content of kind {g}"),
            Unwritable::NotRead(p) => format!("{p}, not read from its AE project"),
        };
        write!(f, "{}: {what}", self.place)
    }
}

/// Everything in `doc` a new `.aep` cannot carry yet (empty: it can be
/// written).
pub fn unwritable(doc: &Interchange, defs: &dyn EffectDefs) -> Vec<NotWritable> {
    let defs = Definitions::new(doc, defs);
    let mut out = Vec::new();
    let comps = doc.root("comps").map_or(&[][..], |c| &c.children);
    for t in &doc.prims {
        walk(t, "", &mut out, comps, &defs);
    }
    out
}

/// What was not read of the `.aep` files the comps of `doc` are from
/// ([`crate::aep::UNREAD`]): a project written anew does not have it.
pub fn unread(doc: &Interchange) -> Vec<NotWritable> {
    let comps = doc.root("comps").map_or(&[][..], |c| &c.children);
    let mut out = Vec::new();
    let mut add = |t: &PrimTree, place: String| {
        for what in string(t, crate::aep::UNREAD).unwrap_or_default().lines() {
            out.push(NotWritable {
                place: place.clone(),
                what: Unwritable::NotRead(what.to_owned()),
            });
        }
    };
    for comp in comps {
        add(comp, name(comp).to_owned());
        for layer in children(&comp.children, "layers") {
            add(layer, format!("{} › {}", name(comp), name(layer)));
        }
    }
    out
}

/// The group of a layer's layer styles.
const LAYER_STYLES: &str = "ADBE Layer Styles";
/// What a layer holds that the writer knows (`Index::layer`).
pub(super) const LAYER_GROUPS: [&str; 6] = [
    "masks",
    "effects",
    "markers",
    "contents",
    "animators",
    crate::aep::trackers::FOLDER,
];

/// A prim under a layer the writer does not write: not one of
/// `LAYER_GROUPS` nor the layer's styles, holding something (an empty
/// untyped folder holds nothing).
pub(super) fn unknown_content(g: &PrimTree) -> bool {
    !LAYER_GROUPS.contains(&g.name.as_str())
        && g.name != bae_model::layer_styles::PRIM
        && (!g.children.is_empty() || g.spec.prim_type.is_some())
}

/// Whether AE has layers of `kind`.
pub(super) fn known_kind(kind: &str) -> bool {
    matches!(kind, "text" | "shape" | "camera" | "light" | "mesh") || super::needs_source(kind)
}

fn is_odd(gamma: f64) -> bool {
    gamma != 2.4 && gamma != 2.2
}

/// Whether the project has a working gamma AE has not.
pub(super) fn odd_gamma(doc: &Interchange) -> bool {
    let project = doc.root("project");
    project.is_some_and(|p| is_odd(super::number(p, "ae:workingGamma", 2.4)))
}

/// AE's styles BAE has taken over as its own are in its styles prim; what is
/// left as AE's properties (`attr`) is Pattern Overlay's, or from an
/// interchange that does not say which styles are added.
pub(super) fn kept_styles(attr: &str) -> bool {
    let path = crate::names::decode(attr).unwrap_or_default();
    path.first().is_some_and(|s| s.match_name == LAYER_STYLES)
}

/// A property of the Pattern Overlay a layer has from an AE project.
pub(super) fn pattern_overlay(attr: &str) -> bool {
    let path = crate::names::decode(attr).unwrap_or_default();
    let pattern = path.get(1);
    kept_styles(attr) && pattern.is_some_and(|s| s.match_name == "patternFill/enabled")
}

/// Whether attribute `k` of effect `mn` (its definition `def`) is a parameter
/// with a value that cannot be written.
fn no_value_of_aes(mn: &str, def: Option<&EffectDef>, k: &str, a: &AttrSpec) -> bool {
    let Some(id) = k.strip_prefix("param:") else {
        return false;
    };
    // Its outlines and meshes, in whichever form: the effect's group has them
    // (`super::puppet`).
    if mn == crate::aep::puppet::EFFECT && matches!(id, "0006" | "0007") {
        return false;
    }
    // Maps that go into the effect's own data.
    if param_id(k).is_some_and(|id| crate::aep::arbitrary_map::is_own(mn, id)) {
        return !a.keyframes.is_empty() || !matches!(a.value, None | Some(Value::FloatList(_)));
    }
    let mut values = a.value.iter().chain(a.keyframes.values().map(|k| &k.value));
    match values.clone().next() {
        None => false,
        Some(Value::FloatList(_) | Value::Bytes(_)) => {
            // Each key's data, or the static value's.
            let param = format!("{mn}-{id}");
            let bad = values.any(|v| super::streams::custom_data(&param, v).is_err());
            let p = param_id(k).and_then(|id| def?.param(id));
            bad && !effects::no_data_yet(&param, a, p)
        }
        Some(
            Value::Bool(_)
            | Value::Color(_)
            | Value::Vec2(_)
            | Value::Vec3(_)
            | Value::Float(_)
            | Value::Int(_)
            | Value::PrimRef(_),
        ) => false,
        // A layer or path parameter set to None.
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// The parameters of `effect` that cannot be written, by number; an error when
/// the effect cannot be without them either.
pub(super) fn parameters_left_out(
    effect: &PrimTree,
    definition: &Definition<'_>,
) -> Result<Vec<u32>, effects::Problem> {
    let effect = &*effects::as_ae_keeps(effect, definition.def.as_deref());
    let mn = string(effect, "match_name").unwrap_or("");
    if effects::unknown_layout(mn, definition) {
        return Err(effects::Problem::Layout);
    }
    let def = definition.def.as_deref();
    let mut out: Vec<u32> = (effect.spec.attrs.iter())
        .filter(|(k, a)| {
            let p = param_id(k).and_then(|id| def?.param(id));
            crate::aep::shown::animated(mn, &effect.spec, k)
                || p.is_some_and(|p| {
                    effects::own_choice(mn, p, a)
                        && profiles::choice(&effect.spec.attrs, mn, p).is_none()
                })
                || no_value_of_aes(mn, def, k, a)
        })
        .filter_map(|(k, _)| param_id(k))
        .collect();
    let mut rest = std::borrow::Cow::Borrowed(effect);
    for id in &out {
        rest.to_mut().spec.attrs.remove(&param_attr(*id));
    }
    loop {
        let id = match effects::plan(&rest, mn, def) {
            Ok(_) => break,
            Err(effects::Problem::Parameter(id)) => id,
            Err(e) => return Err(e),
        };
        let attrs = &mut rest.to_mut().spec.attrs;
        if attrs.remove(&param_attr(id)).is_none() {
            return Err(effects::Problem::Parameter(id));
        }
        out.push(id);
    }
    out.sort_unstable();
    Ok(out)
}

fn ty(t: &PrimTree) -> &str {
    t.spec.prim_type.as_ref().map_or("", |p| p.as_str())
}

fn walk(
    t: &PrimTree,
    place: &str,
    out: &mut Vec<NotWritable>,
    comps: &[PrimTree],
    defs: &Definitions<'_>,
) {
    let mut push = |place: &str, what| {
        out.push(NotWritable {
            place: place.to_owned(),
            what,
        })
    };
    let here = match ty(t) {
        "Comp" => name(t).to_owned(),
        "Layer" => format!("{place} › {}", name(t)),
        _ => place.to_owned(),
    };
    match ty(t) {
        "Comp" if super::essential::unknown_entry(t, comps, defs) => {
            push(&here, Unwritable::EssentialGraphics);
        }
        _ => {}
    }
    match ty(t) {
        "Project" => {
            if is_odd(super::number(t, "ae:workingGamma", 2.4)) {
                push(&here, Unwritable::WorkingGamma);
            }
            if crate::aep::color::written(Some(t)).is_none() {
                let name = string(t, "working_space").unwrap_or_default();
                push(&here, Unwritable::WorkingSpace(name.to_owned()));
            }
        }
        "Layer" => {
            let kind = string(t, "kind").unwrap_or("solid");
            if !known_kind(kind) {
                push(&here, Unwritable::LayerKind(kind.to_owned()));
            }
            // AE's styles BAE has taken over as its own are in its styles prim;
            // what is left as AE's properties is Pattern Overlay's, or from an
            // interchange that does not say which styles are added.
            if t.spec
                .attrs
                .keys()
                .any(|k| kept_styles(k) && !pattern_overlay(k))
            {
                push(&here, Unwritable::LayerStyles);
            }
            if let Some(styles) = layer_styles::of(t) {
                let mut seen = Vec::new();
                for (problem, style, _) in layer_styles::not_written(styles, defs.is_of_psd(t)) {
                    let what = match problem {
                        Problem::BlendIf => Unwritable::BlendIf,
                        Problem::Parameter => Unwritable::StyleParameter(style.to_owned()),
                    };
                    if !seen.contains(&what) {
                        seen.push(what.clone());
                        push(&here, what);
                    }
                }
            }
            for g in &t.children {
                if unknown_content(g) {
                    push(&here, Unwritable::LayerContent(g.name.clone()));
                }
            }
            for effect in children(&t.children, "effects") {
                let mn = string(effect, "match_name").unwrap_or("");
                let label = name(effect);
                let definition = defs.of(effect);
                let ids = match parameters_left_out(effect, &definition) {
                    Ok(ids) => ids,
                    Err(effects::Problem::Parameter(id)) => vec![id],
                    Err(effects::Problem::Layout) => {
                        push(&here, Unwritable::UnknownLayout(label.to_owned()));
                        continue;
                    }
                    Err(effects::Problem::NoDefinition) => {
                        let what = match effects::ae_params(mn) {
                            Some(_) => Unwritable::UnknownEffect,
                            None => Unwritable::NoPlugIn,
                        };
                        push(&here, what(label.to_owned()));
                        continue;
                    }
                };
                for id in ids {
                    let p = definition.def.as_deref().and_then(|d| d.param(id));
                    let name = p.map(|p| p.name.trim()).filter(|n| !n.is_empty());
                    push(
                        &here,
                        Unwritable::EffectParameter {
                            effect: label.to_owned(),
                            match_name: mn.to_owned(),
                            id,
                            name: name.map_or_else(|| format!("{id:04}"), str::to_owned),
                        },
                    );
                }
            }
        }
        _ => {}
    }
    for c in &t.children {
        walk(c, &here, out, comps, defs);
    }
}

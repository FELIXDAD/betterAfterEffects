//! What a project holds that a new `.aep` cannot carry yet, found before a
//! byte is written ([`unwritable`]): each with the comp and layer (or the
//! footage item) it is on, for "Save as AE project" to say so.

use super::effects::{self, EffectDefs};
use super::{Importer, children, extension, name, split_path, string};
use crate::Interchange;
use bae_model::{PrimTree, Value};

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
    /// Footage in a format this writer does not know (its extension).
    FootageFormat(String),
    /// An effect whose own data BAE keeps in its own form and does not lay
    /// out as AE's yet (Mesh Warp's grid, Cryptomatte's and EXtractoR's
    /// settings), or data out of AE's range (more than 16 curve points).
    EffectData(String),
    /// An effect defined in the project itself (a pseudo effect, such as a
    /// Dropdown Menu Control).
    PseudoEffect(String),
    /// An effect parameter of a kind this writer does not know, one BAE's
    /// definition of one of AE's effects lacks, or one only BAE has (set
    /// away from its default).
    EffectParameter(String),
    /// One of AE's own effects BAE has no definition of (its parameters'
    /// defaults and ranges are not known).
    UnknownEffect(String),
    /// An expression that is turned off.
    DisabledExpression(String),
    /// A mask with variable-width feather.
    MaskFeather(String),
    /// A working gamma other than 2.2 and 2.4.
    WorkingGamma,
    /// Essential Graphics: the comp's published properties and the values
    /// its instances set.
    EssentialGraphics,
    /// A layer's layer styles (Drop Shadow, Stroke and the rest): read from
    /// AE files where they differ from AE's defaults, not written back.
    LayerStyles,
    /// Content under a layer of a kind this writer does not know (the
    /// group's name).
    LayerContent(String),
}

impl std::fmt::Display for NotWritable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match &self.what {
            Unwritable::LayerKind(k) => format!("a layer of kind {k}"),
            Unwritable::FootageFormat(e) => format!("footage in .{e} format"),
            Unwritable::EffectData(e) => format!("the data of the effect {e}"),
            Unwritable::PseudoEffect(e) => format!("the effect {e}, defined in the project"),
            Unwritable::EffectParameter(e) => format!("a parameter of the effect {e}"),
            Unwritable::UnknownEffect(e) => format!("the effect {e}, which BAE does not know"),
            Unwritable::DisabledExpression(p) => format!("the disabled expression on {p}"),
            Unwritable::MaskFeather(m) => format!("the variable-width feather of {m}"),
            Unwritable::WorkingGamma => "the working gamma".to_owned(),
            Unwritable::EssentialGraphics => "its Essential Graphics".to_owned(),
            Unwritable::LayerStyles => "its layer styles".to_owned(),
            Unwritable::LayerContent(g) => format!("its content of kind {g}"),
        };
        write!(f, "{}: {what}", self.place)
    }
}

/// Everything in `doc` a new `.aep` cannot carry yet (empty: it can be
/// written).
pub fn unwritable(doc: &Interchange, defs: &dyn EffectDefs) -> Vec<NotWritable> {
    let mut out = Vec::new();
    for t in &doc.prims {
        walk(t, "", &mut out, defs);
    }
    out
}

/// The group of a layer's layer styles.
const LAYER_STYLES: &str = "ADBE Layer Styles";
/// What a layer holds that the writer knows (`Index::layer`).
pub(super) const LAYER_GROUPS: [&str; 5] = ["masks", "effects", "markers", "contents", "animators"];

fn ty(t: &PrimTree) -> &str {
    t.spec.prim_type.as_ref().map_or("", |p| p.as_str())
}

fn walk(t: &PrimTree, place: &str, out: &mut Vec<NotWritable>, defs: &dyn EffectDefs) {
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
        "Comp"
            if string(t, "essential_name").is_some()
                || !children(&t.children, "essential").is_empty() =>
        {
            push(&here, Unwritable::EssentialGraphics);
        }
        "Layer"
            if t.spec
                .attrs
                .keys()
                .any(|k| k.starts_with(bae_model::essential::OVERRIDE_PREFIX)) =>
        {
            push(&here, Unwritable::EssentialGraphics);
        }
        _ => {}
    }
    match ty(t) {
        "Project" => {
            let gamma = super::number(t, "ae:workingGamma", 2.4);
            if gamma != 2.4 && gamma != 2.2 {
                push(&here, Unwritable::WorkingGamma);
            }
        }
        "Asset" => {
            let solid = matches!(super::value(t, "solid_color"), Some(Value::Color(_)));
            let placeholder = string(t, "kind") == Some("placeholder");
            if let Some(path) = string(t, "file:original")
                && !solid
                && !placeholder
            {
                let ext = extension(split_path(path).1)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if Importer::of(&ext).is_none() {
                    push(name(t), Unwritable::FootageFormat(ext));
                }
            }
        }
        "Layer" => {
            let kind = string(t, "kind").unwrap_or("solid");
            if !matches!(
                kind,
                "text"
                    | "shape"
                    | "camera"
                    | "light"
                    | "solid"
                    | "footage"
                    | "audio"
                    | "null"
                    | "adjustment"
                    | "pre_comp"
            ) {
                push(&here, Unwritable::LayerKind(kind.to_owned()));
            }
            let styled = |k: &String| {
                crate::names::decode(k)
                    .is_some_and(|p| p.first().is_some_and(|s| s.match_name == LAYER_STYLES))
            };
            if t.spec.attrs.keys().any(styled) {
                push(&here, Unwritable::LayerStyles);
            }
            for g in &t.children {
                if !g.children.is_empty() && !LAYER_GROUPS.contains(&g.name.as_str()) {
                    push(&here, Unwritable::LayerContent(g.name.clone()));
                }
            }
            for effect in children(&t.children, "effects") {
                let mn = string(effect, "match_name").unwrap_or("");
                let label = name(effect);
                if crate::aep::is_pseudo(mn) {
                    push(&here, Unwritable::PseudoEffect(label.to_owned()));
                    continue;
                }
                let def: Option<bae_model::EffectDef> =
                    string(effect, bae_model::effect::DEFINITION_ATTR)
                        .and_then(|j| serde_json::from_str(j).ok())
                        .or_else(|| defs.def(mn));
                match effects::plan(effect, mn, def.as_ref()) {
                    Ok(_) => {}
                    Err(effects::Problem::NoDefinition) => {
                        push(&here, Unwritable::UnknownEffect(label.to_owned()));
                        continue;
                    }
                    Err(effects::Problem::Parameter(_)) => {
                        push(&here, Unwritable::EffectParameter(label.to_owned()));
                        continue;
                    }
                }
                for (k, a) in &effect.spec.attrs {
                    let Some(id) = k.strip_prefix("param:") else {
                        continue;
                    };
                    let param = format!("{mn}-{id}");
                    let v = a
                        .value
                        .as_ref()
                        .or_else(|| a.keyframes.values().next().map(|k| &k.value));
                    match v {
                        Some(Value::FloatList(_) | Value::Bytes(_)) => {
                            // Each key's data, or the static value's.
                            let values =
                                a.value.iter().chain(a.keyframes.values().map(|k| &k.value));
                            if values
                                .into_iter()
                                .any(|v| super::streams::custom_data(&param, v).is_err())
                            {
                                push(&here, Unwritable::EffectData(label.to_owned()));
                            }
                        }
                        Some(
                            Value::Bool(_)
                            | Value::Color(_)
                            | Value::Vec2(_)
                            | Value::Vec3(_)
                            | Value::Float(_)
                            | Value::Int(_)
                            | Value::PrimRef(_),
                        )
                        | None => {}
                        Some(_) => push(&here, Unwritable::EffectParameter(label.to_owned())),
                    }
                }
            }
        }
        "Mask" => {
            let feathered = t.spec.attrs.values().any(|a| {
                let has = |v: &Value| matches!(v, Value::Bezier(p) if !p.feather.is_empty());
                a.value.as_ref().is_some_and(has) || a.keyframes.values().any(|k| has(&k.value))
            });
            if feathered {
                push(place, Unwritable::MaskFeather(name(t).to_owned()));
            }
        }
        _ => {}
    }
    for (k, a) in &t.spec.attrs {
        if a.expression.as_ref().is_some_and(|e| !e.enabled) {
            push(&here, Unwritable::DisabledExpression(k.clone()));
        }
    }
    for c in &t.children {
        walk(c, &here, out, defs);
    }
}

//! Animation preset files as what `effect.apply_preset` applies: BAE's
//! (`.baepreset`, JSON) and AE's (`.ffx`: effects, pseudo effects with their
//! definitions, keys, expressions and the layer properties BAE has).

use std::sync::Arc;

use bae_model::{AttrSpec, EffectDef, Keyframe, ParamKind, Time, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::effect::{PresetEffect, PresetLayerContent, PresetProperty, PresetStyle};

/// What a preset file adds to a layer.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct PresetContent {
    #[serde(default)]
    pub effects: Vec<PresetEffect>,
    /// Layer properties the preset sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PresetProperty>,
    /// Layer styles the preset adds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<PresetStyle>,
    /// Layer contents the preset adds (masks, shape items, text animators).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contents: Vec<PresetLayerContent>,
    /// The layer's folders whose place the preset's take: `effects`, `masks`,
    /// `contents`, `animators`, `layer_styles` (AE: a preset saved with the
    /// whole group selected).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
    /// Parts of an AE preset BAE cannot apply yet, by their names.
    #[serde(skip)]
    pub skipped: Vec<String>,
    /// Layer properties of an AE preset BAE keeps but does not use yet, by
    /// their AE matchNames.
    #[serde(skip)]
    pub unused: Vec<String>,
}

impl PresetContent {
    /// Nothing to apply.
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
            && self.properties.is_empty()
            && self.styles.is_empty()
            && self.contents.is_empty()
    }
}

/// Reads a preset file; `defs` looks up the app's effect definitions (an AE
/// preset's values are typed by them).
pub fn read_preset(
    bytes: &[u8],
    defs: &dyn Fn(&str) -> Option<Arc<EffectDef>>,
) -> Result<PresetContent, String> {
    if bae_interop_ae::aep::is_ffx(bytes) {
        let ffx = bae_interop_ae::aep::read_ffx(bytes).map_err(|e| e.to_string())?;
        return Ok(from_ffx(ffx, defs));
    }
    #[derive(Deserialize)]
    struct File {
        format: String,
        #[serde(flatten)]
        content: PresetContent,
    }
    let file: File = bae_model::read_json(bytes)
        .map_err(|_| "the file is not an animation preset".to_owned())?;
    if file.format != "bae-animation-preset" {
        return Err("the file is not an animation preset".into());
    }
    Ok(file.content)
}

/// An AE preset as BAE's: its effects, values typed by their definitions
/// (points in pixels of the layer it was saved from, as AE applies them; one
/// with an expression as a fraction of the layer it goes on), and the layer
/// properties BAE has; keys start at the first one (AE puts it at the
/// playhead). Effects BAE does not have are left out, by name.
fn from_ffx(
    ffx: bae_interop_ae::aep::Ffx,
    defs: &dyn Fn(&str) -> Option<Arc<EffectDef>>,
) -> PresetContent {
    let expressions = expressions(&ffx);
    let mut skipped = ffx.skipped;
    let mut effects = Vec::new();
    for e in ffx.effects {
        let def = defs(&e.match_name)
            .map(|d| (*d).clone())
            .or_else(|| e.definition.clone());
        let Some(def) = def else {
            skipped.push(e.name);
            continue;
        };
        // An effect nobody renamed is named like any new one: in the language
        // of the app, after those the layer has. Unless an expression of the
        // preset asks for it by its name.
        let own = e.name == e.default_name && !expressions.iter().any(|x| x.contains(&e.name));
        let mut out = PresetEffect {
            match_name: e.match_name,
            name: (!own).then_some(e.name),
            children_size: (!e.children.is_empty()).then_some(ffx.size),
            children: e.children,
            disabled: !e.enabled,
            definition: e.definition,
            pixel_aspect: Some(ffx.aspect[0]),
            ..Default::default()
        };
        for (attr, spec) in e.params {
            let attr = String::from(attr);
            // Compositing Options (Effect Opacity, the mask) stay as AE has
            // them, and what the plug-in keeps besides its parameters.
            if bae_interop_ae::aep::is_compositing_attr(&attr)
                || attr == bae_model::effect::MASK_ATTR
                || attr == bae_model::effect::STATE_ATTR
            {
                if let Some(v) = spec.value {
                    out.values.insert(attr.clone(), v);
                }
                if !spec.keyframes.is_empty() {
                    out.keys
                        .insert(attr.clone(), spec.keyframes.into_iter().collect());
                }
                if let Some(x) = spec.expression {
                    out.expressions.insert(attr, x.source);
                }
                continue;
            }
            let Some(kind) = bae_model::effect::param_id(&attr)
                .and_then(|id| def.param(id))
                .map(|p| p.kind.clone())
            else {
                continue;
            };
            let typed = |v: &Value| bae_interop_ae::param_value(&kind, v);
            // Points are fractions of the size (z and speeds of the height).
            let point = matches!(kind, ParamKind::Point | ParamKind::Point3d);
            if spec.keyframes.is_empty() {
                if let Some(mut v) = spec.value.as_ref().and_then(typed) {
                    if point && spec.expression.is_some() {
                        out.fractions.push(attr.clone());
                    } else if point {
                        v.scale_points(ffx.size);
                    }
                    out.values.insert(attr.clone(), v);
                }
            } else {
                let keys = spec
                    .keyframes
                    .iter()
                    .filter_map(|(t, k)| {
                        let mut k = k.clone();
                        k.value = typed(&k.value)?;
                        if point {
                            k.scale_points(ffx.size);
                        }
                        Some((*t, k))
                    })
                    .collect();
                out.keys.insert(attr.clone(), keys);
            }
            if let Some(x) = spec.expression {
                out.expressions.insert(attr, x.source);
            }
        }
        effects.push(out);
    }
    let mut properties: Vec<PresetProperty> = ffx
        .properties
        .into_iter()
        .map(|p| PresetProperty {
            // The anchor point is in the layer's pixels, positions in the
            // comp's.
            pixel_aspect: match p.attr.as_str() {
                "transform:anchor_point" => Some(ffx.aspect[0]),
                "transform:position" | "transform:position_x" => Some(ffx.aspect[1]),
                _ => None,
            },
            // (One pixel: the layer had none.)
            source_size: (ffx.anchor_in_picture && p.attr == "transform:anchor_point")
                .then_some(ffx.source)
                .filter(|size| *size != [1.0; 2]),
            attr: p.attr,
            // With an expression and no keys, the layer keeps its own value
            // (AE 26.2.1).
            value: p
                .spec
                .value
                .filter(|_| p.spec.keyframes.is_empty() && p.spec.expression.is_none()),
            keys: p.spec.keyframes.into_iter().collect(),
            expression: p.spec.expression.map(|x| x.source),
        })
        .collect();
    let mut contents: Vec<PresetLayerContent> = ffx
        .contents
        .into_iter()
        .map(|c| PresetLayerContent {
            container: c.container.to_owned(),
            tree: c.tree,
        })
        .collect();
    let mut styles: Vec<PresetStyle> = ffx
        .styles
        .into_iter()
        .map(|s| {
            let mut out = PresetStyle {
                style: s.token,
                disabled: !s.enabled,
                ..Default::default()
            };
            for (attr, spec) in s.values {
                let attr = String::from(attr);
                let keyed = !spec.keyframes.is_empty();
                if let Some(v) = spec.value.filter(|_| !keyed) {
                    out.values.insert(attr.clone(), v);
                }
                if keyed {
                    let keys = spec.keyframes.into_iter().collect();
                    out.keys.insert(attr.clone(), keys);
                }
                if let Some(x) = spec.expression {
                    out.expressions.insert(attr, x.source);
                }
            }
            out
        })
        .collect();
    // The first key at the playhead, whatever it is a key of.
    let first = effects
        .iter()
        .flat_map(|e| e.keys.values().flatten().map(|(t, _)| *t))
        .chain(
            properties
                .iter()
                .flat_map(|p| p.keys.iter().map(|(t, _)| *t)),
        )
        .chain(
            styles
                .iter()
                .flat_map(|s| s.keys.values().flatten().map(|(t, _)| *t)),
        )
        .chain(contents.iter().filter_map(|c| first_key(&c.tree)))
        .chain(
            effects
                .iter()
                .flat_map(|e| e.children.iter().filter_map(first_key)),
        )
        .min();
    if let Some(first) = first.filter(|t| *t != Time::ZERO) {
        let shift = |keys: &mut Vec<(Time, Keyframe)>| {
            for (t, _) in keys {
                *t = Time(t.0 - first.0);
            }
        };
        effects
            .iter_mut()
            .flat_map(|e| e.keys.values_mut())
            .for_each(shift);
        properties.iter_mut().map(|p| &mut p.keys).for_each(shift);
        styles
            .iter_mut()
            .flat_map(|s| s.keys.values_mut())
            .for_each(shift);
        let trees = contents.iter_mut().map(|c| &mut c.tree);
        let children = effects.iter_mut().flat_map(|e| &mut e.children);
        trees
            .chain(children)
            .for_each(|t| retime(t, &|t| Time(t.0 - first.0)));
    }
    PresetContent {
        effects,
        properties,
        styles,
        contents,
        replaces: ffx.replaces.into_iter().map(str::to_owned).collect(),
        skipped,
        unused: ffx.unused,
    }
}

/// The time of a tree's first key.
fn first_key(tree: &bae_model::PrimTree) -> Option<Time> {
    let own = tree.spec.attrs.values();
    own.filter_map(|a| a.keyframes.keys().next().copied())
        .chain(tree.children.iter().filter_map(first_key))
        .min()
}

/// Every expression of the preset.
fn expressions(ffx: &bae_interop_ae::aep::Ffx) -> Vec<String> {
    fn tree(t: &bae_model::PrimTree, out: &mut Vec<String>) {
        out.extend(t.spec.attrs.values().filter_map(source));
        t.children.iter().for_each(|c| tree(c, out));
    }
    fn source(a: &AttrSpec) -> Option<String> {
        a.expression.as_ref().map(|x| x.source.clone())
    }
    let effects = ffx.effects.iter().flat_map(|e| e.params.values());
    let styles = ffx.styles.iter().flat_map(|s| s.values.values());
    let properties = ffx.properties.iter().map(|p| &p.spec);
    let mut out: Vec<String> = (effects.chain(styles).chain(properties))
        .filter_map(source)
        .collect();
    ffx.contents.iter().for_each(|c| tree(&c.tree, &mut out));
    out
}

/// Moves the keys of a tree and its children to where `to` puts their times.
pub(crate) fn retime(tree: &mut bae_model::PrimTree, to: &dyn Fn(Time) -> Time) {
    for a in tree.spec.attrs.values_mut() {
        a.keyframes = std::mem::take(&mut a.keyframes)
            .into_iter()
            .map(|(t, k)| (to(t), k))
            .collect();
    }
    tree.children.iter_mut().for_each(|c| retime(c, to));
}

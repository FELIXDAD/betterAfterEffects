//! Animation preset files as what `effect.apply_preset` applies: BAE's
//! (`.baepreset`, JSON) and AE's (`.ffx`: effects, pseudo effects with their
//! definitions, keys, expressions and the layer properties BAE has).

use std::sync::Arc;

use bae_model::{EffectDef, Keyframe, ParamKind, Time, Value};
use serde::Deserialize;

use crate::effect::{Placed, PresetEffect, PresetLayerContent, PresetProperty, PresetStyle};

/// What a preset file adds to a layer.
#[derive(Clone, Debug, Default)]
pub struct PresetContent {
    pub effects: Vec<PresetEffect>,
    pub properties: Vec<PresetProperty>,
    pub styles: Vec<PresetStyle>,
    pub contents: Vec<PresetLayerContent>,
    /// It was saved from a clip.
    pub placed: Option<Placed>,
    /// Parts of an AE preset BAE cannot apply yet, by their names.
    pub skipped: Vec<String>,
    /// Layer properties of an AE preset BAE keeps but does not use yet, by
    /// their AE matchNames.
    pub unused: Vec<String>,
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
        #[serde(default)]
        effects: Vec<PresetEffect>,
        #[serde(default)]
        properties: Vec<PresetProperty>,
        #[serde(default)]
        styles: Vec<PresetStyle>,
        #[serde(default)]
        contents: Vec<PresetLayerContent>,
        #[serde(default)]
        placed: Option<Placed>,
    }
    let file: File = bae_model::read_json(bytes)
        .map_err(|_| "the file is not an animation preset".to_owned())?;
    if file.format != "bae-animation-preset" {
        return Err("the file is not an animation preset".into());
    }
    Ok(PresetContent {
        effects: file.effects,
        properties: file.properties,
        styles: file.styles,
        contents: file.contents,
        placed: file.placed,
        skipped: Vec::new(),
        unused: Vec::new(),
    })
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
        let mut out = PresetEffect {
            match_name: e.match_name,
            name: Some(e.name),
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
            pixel_aspect: (p.attr == "transform:position").then_some(ffx.aspect[1]),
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
    // The first key at the playhead, whatever it is a key of.
    let first = effects
        .iter()
        .flat_map(|e| e.keys.values().flatten().map(|(t, _)| *t))
        .chain(
            properties
                .iter()
                .flat_map(|p| p.keys.iter().map(|(t, _)| *t)),
        )
        .chain(contents.iter().filter_map(|c| first_key(&c.tree)))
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
        for c in &mut contents {
            earlier(&mut c.tree, first);
        }
    }
    PresetContent {
        effects,
        properties,
        placed: None,
        styles: ffx
            .styles
            .into_iter()
            .map(|s| PresetStyle {
                style: s.token,
                values: s.values,
            })
            .collect(),
        contents,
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

/// Moves a tree's keys `by` earlier.
fn earlier(tree: &mut bae_model::PrimTree, by: Time) {
    for a in tree.spec.attrs.values_mut() {
        a.keyframes = std::mem::take(&mut a.keyframes)
            .into_iter()
            .map(|(t, k)| (Time(t.0 - by.0), k))
            .collect();
    }
    tree.children.iter_mut().for_each(|c| earlier(c, by));
}

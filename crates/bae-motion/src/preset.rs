//! Animation preset files as what `effect.apply_preset` applies: BAE's
//! (`.baepreset`, JSON) and AE's (`.ffx`: effects, pseudo effects with their
//! definitions, keys, expressions and the layer properties BAE has).

use std::sync::Arc;

use bae_model::{EffectDef, Keyframe, ParamKind, Time, Value};
use serde::Deserialize;

use crate::effect::{PresetEffect, PresetLayerContent, PresetProperty, PresetStyle};

/// What a preset file adds to a layer.
#[derive(Clone, Debug, Default)]
pub struct PresetContent {
    pub effects: Vec<PresetEffect>,
    pub properties: Vec<PresetProperty>,
    pub styles: Vec<PresetStyle>,
    pub contents: Vec<PresetLayerContent>,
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
    }
    let file: File = serde_json::from_slice(bytes)
        .map_err(|_| "the file is not an animation preset".to_owned())?;
    if file.format != "bae-animation-preset" {
        return Err("the file is not an animation preset".into());
    }
    Ok(PresetContent {
        effects: file.effects,
        properties: file.properties,
        styles: file.styles,
        contents: file.contents,
        skipped: Vec::new(),
        unused: Vec::new(),
    })
}

/// An AE preset as BAE's: its effects, values typed by their definitions
/// (points in pixels of the layer it was saved from, as AE applies them),
/// and the layer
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
            definition: e.definition,
            ..Default::default()
        };
        let [w, h] = ffx.size;
        for (attr, spec) in e.params {
            // Compositing Options (Effect Opacity) stay as AE has them.
            if bae_interop_ae::aep::is_compositing_attr(&attr) {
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
            let typed = |v: &Value| {
                let v = bae_interop_ae::param_value(&kind, v)?;
                Some(match (&kind, v) {
                    (ParamKind::Point | ParamKind::Point3d, Value::Vec2([x, y])) => {
                        Value::Vec2([x * w, y * h])
                    }
                    (ParamKind::Point | ParamKind::Point3d, Value::Vec3([x, y, z])) => {
                        Value::Vec3([x * w, y * h, z])
                    }
                    (_, v) => v,
                })
            };
            if spec.keyframes.is_empty() {
                if let Some(v) = spec.value.as_ref().and_then(typed) {
                    out.values.insert(attr.clone(), v);
                }
            } else {
                let keys = spec
                    .keyframes
                    .iter()
                    .filter_map(|(t, k)| {
                        let mut k = k.clone();
                        k.value = typed(&k.value)?;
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
            attr: p.attr,
            value: p.spec.value.filter(|_| p.spec.keyframes.is_empty()),
            keys: p.spec.keyframes.into_iter().collect(),
            expression: p.spec.expression.map(|x| x.source),
        })
        .collect();
    // The first key at the playhead.
    let first = effects
        .iter()
        .flat_map(|e| e.keys.values().flatten().map(|(t, _)| *t))
        .chain(
            properties
                .iter()
                .flat_map(|p| p.keys.iter().map(|(t, _)| *t)),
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
    }
    PresetContent {
        effects,
        properties,
        styles: ffx
            .styles
            .into_iter()
            .map(|s| PresetStyle {
                style: s.token,
                values: s.values,
            })
            .collect(),
        contents: ffx
            .contents
            .into_iter()
            .map(|c| PresetLayerContent {
                container: c.container.to_owned(),
                tree: c.tree,
            })
            .collect(),
        skipped,
        unused: ffx.unused,
    }
}

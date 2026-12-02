//! Replace a layer's source (`layer.replace_source`), one undo step: AE's
//! Alt/Option-drag of a project item onto a layer and Replace Selected Layers
//! with Selected Project Item (Cmd/Ctrl+Alt+/). The layer keeps its timing,
//! switches, transform, masks and effects; a layer still named after its
//! source takes the new source's name, a renamed one keeps its name.

use bae_model::{Command, CommandError, LayerKind, PrimPath, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::layer::LayersOutput;
use crate::query;
use crate::util::{ensure_unlocked, fail, set};

/// The layer kind a project item makes: a comp a pre-comp layer, a solid a
/// solid layer, audio-only footage an audio layer, other footage a footage
/// layer; `None` for anything else (folders, layers).
pub fn kind_for_item(stage: &Stage, item: &PrimPath) -> Option<LayerKind> {
    if query::comp_info(stage, item).is_some() {
        return Some(LayerKind::PreComp);
    }
    let view = stage.prim(item)?;
    if !view.is_a(&bae_model::PrimType::ASSET) {
        return None;
    }
    let flag = |a: &str| view.value(a).and_then(Value::as_bool);
    Some(match query::static_value(&view, "kind") {
        Some(Value::Enum(k)) if k == "solid" => LayerKind::Solid,
        _ if flag("has_audio") == Some(true) && flag("has_video") == Some(false) => {
            LayerKind::Audio
        }
        _ => LayerKind::Footage,
    })
}

/// The layers of `layers` that have a source to replace (footage, solid,
/// adjustment, pre-comp and audio layers).
pub fn replaceable(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| source_of(stage, l).is_some())
        .cloned()
        .collect()
}

fn source_of(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    stage
        .prim(layer)?
        .value("source")
        .and_then(Value::as_prim_ref)
        .cloned()
}

pub struct ReplaceSource;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceSourceParams {
    /// Layers with a source (footage, solid, adjustment, pre-comp, audio).
    pub layers: Vec<PrimPath>,
    /// The new source: a comp, footage or a solid.
    pub source: PrimPath,
}

impl Command for ReplaceSource {
    type Params = ReplaceSourceParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.replace_source";
    const TITLE: &'static str = "Replace Layer Source";
    const DESCRIPTION: &'static str = "AE's Alt/Option-drag of a project item onto a layer (Replace Selected Layers with Selected Project Item): each layer shows `source` (a comp, footage or a solid) instead, keeping its timing, switches, transform, masks and effects; a layer still named after its old source takes the new source's name. Returns the layers changed.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        if p.layers.is_empty() {
            return Err(fail("no layers to replace"));
        }
        let kind = kind_for_item(tx.stage(), &p.source)
            .ok_or_else(|| fail(format!("{} is not a comp, footage or a solid", p.source)))?;
        ensure_unlocked(tx.stage(), p.layers.iter())?;
        let mut changed = Vec::new();
        for layer in &p.layers {
            let old = source_of(tx.stage(), layer)
                .ok_or_else(|| fail(format!("{layer} has no source to replace")))?;
            if old == p.source {
                continue;
            }
            if kind == LayerKind::PreComp {
                let comp = query::owning_comp(tx.stage(), layer)
                    .ok_or_else(|| fail(format!("{layer} is not in a comp")))?;
                if query::would_nest_recursively(tx.stage(), &comp, &p.source) {
                    return Err(fail("a composition cannot contain itself"));
                }
            }
            let named_after_source = query::display_name_of(tx.stage(), layer)
                == query::display_name_of(tx.stage(), &old);
            set(tx, layer, "source", Value::PrimRef(p.source.clone()))?;
            // An adjustment layer stays one (AE keeps the switch).
            if query::layer_kind(tx.stage(), layer).as_deref() != Some("adjustment") {
                set(tx, layer, "kind", Value::Enum(kind.as_str().to_owned()))?;
            }
            if named_after_source {
                let name = query::display_name_of(tx.stage(), &p.source);
                set(tx, layer, "name", Value::String(name))?;
            }
            crate::data::add_streams(tx, layer, &p.source)?;
            changed.push(layer.clone());
        }
        Ok(LayersOutput { paths: changed })
    }
}

/// `item.import_replace_usage`: AE's Post-Render Action ▸ Import & Replace
/// Usage (Composition ▸ Pre-render…): the rendered file becomes a footage
/// item and every layer that used `comp` shows it instead, one undo step.
pub struct ImportReplaceUsage;

#[derive(Deserialize, JsonSchema)]
pub struct ImportReplaceUsageParams {
    /// The rendered file, as `item.import` takes it.
    pub file: crate::import::ImportFile,
    /// The comp that was rendered.
    pub comp: PrimPath,
}

impl Command for ImportReplaceUsage {
    type Params = ImportReplaceUsageParams;
    type Output = crate::import::ImportOutput;
    const ID: &'static str = "item.import_replace_usage";
    const TITLE: &'static str = "Import & Replace Usage";
    const DESCRIPTION: &'static str = "Post-Render Action Import & Replace Usage (Composition > Pre-render): import the rendered `file` and make every layer whose source is `comp` use the new footage item instead, in one step. Returns the new item.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<crate::import::ImportOutput, CommandError> {
        let users: Vec<PrimPath> = query::comps(tx.stage())
            .iter()
            .flat_map(|c| query::comp_layers(tx.stage(), c))
            .filter(|l| source_of(tx.stage(), l).as_ref() == Some(&p.comp))
            .filter(|l| !query::is_locked(tx.stage(), l))
            .collect();
        let imported = crate::import::ImportItems.run(
            tx,
            crate::import::ImportParams {
                files: vec![p.file],
                folder_label: None,
                parent: None,
                comp: None,
                precompose: false,
                create_comp: false,
            },
        )?;
        if let Some(item) = imported.items.first()
            && !users.is_empty()
        {
            ReplaceSource.run(
                tx,
                ReplaceSourceParams {
                    layers: users,
                    source: item.clone(),
                },
            )?;
        }
        Ok(imported)
    }
}

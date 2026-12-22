//! Replace a layer's source (`layer.replace_source`), one undo step: AE's
//! Alt/Option-drag of a project item onto a layer and Replace Selected Layers
//! with Selected Project Item (Cmd/Ctrl+Alt+/). The layer keeps its timing,
//! switches, transform, masks and effects; a layer still named after its
//! source takes the new source's name, a renamed one keeps its name.

use bae_model::{Command, CommandError, LayerKind, PrimPath, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
        let kind = source_kind(tx.stage(), &p.source)?;
        ensure_unlocked(tx.stage(), p.layers.iter())?;
        let paths = replace_sources(tx, &p.layers, &p.source, kind)?;
        Ok(LayersOutput { paths })
    }
}

/// The layer kind `source` makes, or why it cannot be a layer's source.
fn source_kind(stage: &Stage, source: &PrimPath) -> Result<LayerKind, CommandError> {
    kind_for_item(stage, source)
        .ok_or_else(|| fail(format!("{source} is not a comp, footage or a solid")))
}

/// Each of `layers` shows `source` (of layer kind `kind`) instead, as
/// [`ReplaceSource`] describes; returns the layers changed. Locks are the
/// caller's to check.
fn replace_sources(
    tx: &mut Transaction<'_>,
    layers: &[PrimPath],
    source: &PrimPath,
    kind: LayerKind,
) -> Result<Vec<PrimPath>, CommandError> {
    let mut changed = Vec::new();
    for layer in layers {
        let old = source_of(tx.stage(), layer)
            .ok_or_else(|| fail(format!("{layer} has no source to replace")))?;
        if old == *source {
            continue;
        }
        if kind == LayerKind::PreComp {
            let comp = query::owning_comp(tx.stage(), layer)
                .ok_or_else(|| fail(format!("{layer} is not in a comp")))?;
            if query::would_nest_recursively(tx.stage(), &comp, source) {
                return Err(fail("a composition cannot contain itself"));
            }
        }
        let named_after_source =
            query::display_name_of(tx.stage(), layer) == query::display_name_of(tx.stage(), &old);
        let old_size = crate::source_size::size_of(tx.stage(), &old);
        set(tx, layer, "source", Value::PrimRef(source.clone()))?;
        crate::source_size::replaced(tx, layer, old_size)?;
        // An adjustment layer stays one (AE keeps the switch).
        if query::layer_kind(tx.stage(), layer).as_deref() != Some("adjustment") {
            set(tx, layer, "kind", Value::Enum(kind.as_str().to_owned()))?;
        }
        if named_after_source {
            let name = query::display_name_of(tx.stage(), source);
            set(tx, layer, "name", Value::String(name))?;
        }
        crate::data::add_streams(tx, layer, source)?;
        changed.push(layer.clone());
    }
    Ok(changed)
}

/// The layers whose usage of `item` Import & Replace Usage replaces: every
/// layer whose source is `item`, in every comp of the project, whatever its
/// folder, locked ones too (they stay locked). Checked against AE 26.2.1.
fn usages(stage: &Stage, item: &PrimPath) -> Vec<PrimPath> {
    query::comps(stage)
        .iter()
        .flat_map(|c| query::comp_layers(stage, c))
        .filter(|l| source_of(stage, l).as_ref() == Some(item))
        .collect()
}

/// A layer that now shows a shorter source ends where the source ends, its
/// start time kept: a pre-render of the work area only starts at the
/// layer's start, not offset (AE 26.2.1). Time-remapped layers keep their
/// out point.
fn end_at_source(tx: &mut Transaction<'_>, layer: &PrimPath) -> Result<(), CommandError> {
    let remapped = tx
        .stage()
        .prim(layer)
        .and_then(|v| query::static_value(&v, "time_remap_enabled"))
        .and_then(|v| v.as_bool())
        == Some(true);
    let Some((_, end)) = query::source_span(tx.stage(), layer).filter(|_| !remapped) else {
        return Ok(());
    };
    let timing = query::layer_timing(tx.stage(), layer);
    if end < timing.out_point && end > timing.in_point {
        set(tx, layer, "out_point", Value::Time(end))?;
    }
    Ok(())
}

/// `item.import_replace_usage`: the Render Queue's Post-Render Action ▸
/// Import & Replace Usage (what Composition ▸ Pre-render… sets): the rendered
/// file becomes a footage item and the layers using `item` (the rendered
/// comp by default) show it instead, in one undo step.
pub struct ImportReplaceUsage;

#[derive(Deserialize, JsonSchema)]
pub struct ImportReplaceUsageParams {
    /// The rendered file (an image sequence: one of its frames, with the
    /// sequence attributes), probed as `item.import` takes it.
    pub file: crate::import::ImportFile,
    /// The project item whose usage is replaced (a comp, footage or a
    /// solid): AE's default is the rendered comp.
    pub item: PrimPath,
    /// Project folder to import into (default: the Project panel's root).
    #[serde(default)]
    pub parent: Option<PrimPath>,
}

#[derive(Serialize, JsonSchema)]
pub struct ImportReplaceUsageOutput {
    /// The new footage item.
    pub item: PrimPath,
    /// The layers that now use it.
    pub layers: Vec<PrimPath>,
}

impl Command for ImportReplaceUsage {
    type Params = ImportReplaceUsageParams;
    type Output = ImportReplaceUsageOutput;
    const ID: &'static str = "item.import_replace_usage";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Import & Replace Usage";
    const DESCRIPTION: &'static str = "Render Queue Post-Render Action Import & Replace Usage (AE Composition > Pre-render): import the rendered `file` (as item.import takes it) as a footage item and make every layer whose source is `item`, in any comp and locked ones too, use it instead; a layer longer than the new footage ends where it ends. One undo step. Returns the new item and the layers changed.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ImportReplaceUsageOutput, CommandError> {
        tx.stage().require_prim(&p.item)?;
        let users = usages(tx.stage(), &p.item);
        let imported = crate::import::ImportItems.run(
            tx,
            crate::import::ImportParams {
                files: vec![p.file],
                folder_label: None,
                parent: p.parent,
                comp: None,
                precompose: false,
                create_comp: false,
                footage_markers: None,
            },
        )?;
        let item = imported
            .items
            .into_iter()
            .next()
            .ok_or_else(|| fail("nothing imported"))?;
        let kind = source_kind(tx.stage(), &item)?;
        // AE replaces the usage on locked layers as well.
        let layers = tx.allow_locked(|tx| -> Result<_, CommandError> {
            let layers = replace_sources(tx, &users, &item, kind)?;
            for layer in &layers {
                end_at_source(tx, layer)?;
            }
            Ok(layers)
        })?;
        Ok(ImportReplaceUsageOutput { item, layers })
    }
}

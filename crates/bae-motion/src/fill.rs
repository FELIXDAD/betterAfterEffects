//! Insert the completed layer-space fill and its footage as one document edit.
use crate::{
    import::{ImportFile, ImportItems, ImportParams},
    layer::{CreateLayer, CreateLayerParams, LayerOutput},
    query,
    util::{fail, set},
};
use bae_model::{Command, CommandError, LayerKind, PrimPath, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

pub struct AddFillLayer;
#[derive(Deserialize, JsonSchema)]
pub struct Params {
    layer: PrimPath,
    file: ImportFile,
    start: Time,
    duration: Time,
    origin: [f64; 2],
}
impl Command for AddFillLayer {
    type Params = Params;
    type Output = LayerOutput;
    const ID: &'static str = "vision.fill_layer";
    const TITLE: &'static str = "Generate Fill Layer";
    const DESCRIPTION: &'static str = "Add the generated image sequence above its source layer.";
    const FILESYSTEM: bool = true;
    fn run(&self, tx: &mut Transaction<'_>, p: Params) -> Result<LayerOutput, CommandError> {
        add(tx, p, false)
    }
}

/// Content-Aware Fill > Create Reference Frame: the one-frame fill of the
/// whole layer, as a layer above it that later fills follow (AE names it
/// "Reference Frame", zh 引用帧; undo 创建参照帧).
pub struct AddReferenceFrame;
impl Command for AddReferenceFrame {
    type Params = Params;
    type Output = LayerOutput;
    const ID: &'static str = "vision.reference_frame";
    const TITLE: &'static str = "Create Reference Frame";
    const DESCRIPTION: &'static str =
        "Add a generated still of the filled layer above it, as a reference for its fills.";
    const FILESYSTEM: bool = true;
    fn run(&self, tx: &mut Transaction<'_>, p: Params) -> Result<LayerOutput, CommandError> {
        add(tx, p, true)
    }
}

/// Marks the footage items Content-Aware Fill made (fills and reference
/// frames), which Delete Unused Fill Footage may remove with their files.
pub const FILL_FOOTAGE: &str = "vision:fill_footage";

/// The fill footage no layer uses.
pub fn unused_fills(stage: &Stage) -> Vec<PrimPath> {
    crate::cleanup::unused_footage(stage)
        .into_iter()
        .filter(|item| {
            stage.prim(item).is_some_and(|v| {
                query::static_value(&v, FILL_FOOTAGE).and_then(|v| v.as_bool()) == Some(true)
            })
        })
        .collect()
}

/// Content-Aware Fill panel menu > Delete Unused Fill Footage: the fill
/// footage items no layer uses leave the project (the panel then deletes
/// their files, as AE does).
pub struct DeleteUnusedFills;
impl Command for DeleteUnusedFills {
    type Params = crate::cleanup::NoParams;
    type Output = crate::cleanup::CleanUpOutput;
    const ID: &'static str = "vision.delete_unused_fills";
    const TITLE: &'static str = "Delete Unused Fill Footage";
    const DESCRIPTION: &'static str =
        "Remove the Content-Aware Fill footage (fills and reference frames) no layer uses.";
    fn run(
        &self,
        tx: &mut Transaction<'_>,
        _: crate::cleanup::NoParams,
    ) -> Result<crate::cleanup::CleanUpOutput, CommandError> {
        let unused = unused_fills(tx.stage());
        if unused.is_empty() {
            return Err(fail("No unused fill footage"));
        }
        Ok(crate::cleanup::CleanUpOutput {
            removed: crate::cleanup::delete(tx, unused)?,
        })
    }
}

fn add(tx: &mut Transaction<'_>, p: Params, reference: bool) -> Result<LayerOutput, CommandError> {
    let comp =
        query::owning_comp(tx.stage(), &p.layer).ok_or_else(|| fail("Select a source layer"))?;
    let index = query::comp_layers(tx.stage(), &comp)
        .iter()
        .position(|l| l == &p.layer)
        .ok_or_else(|| fail("Missing source layer"))?;
    if p.duration <= Time::ZERO || !p.origin.iter().all(|v| v.is_finite()) {
        return Err(fail("Invalid sequence range or origin"));
    }
    let result = ImportItems.run(
        tx,
        ImportParams {
            files: vec![p.file],
            folder_label: None,
            precompose: false,
            create_comp: false,
            footage_markers: None,
            parent: None,
            comp: None,
        },
    )?;
    set(tx, &result.items[0], FILL_FOOTAGE, Value::Bool(true))?;
    let mut create =
        CreateLayerParams::with_source(&comp, LayerKind::Footage, &result.items[0], p.start);
    create.index = Some(index);
    let layer = CreateLayer.run(tx, create)?;
    for (k, v) in [
        ("parent", Value::PrimRef(p.layer)),
        ("transform:anchor_point", Value::Vec3([0.; 3])),
        (
            "transform:position",
            Value::Vec3([p.origin[0], p.origin[1], 0.]),
        ),
        ("in_point", Value::Time(p.start)),
        ("out_point", Value::Time(p.start + p.duration)),
    ] {
        set(tx, &layer.path, k, v)?;
    }
    if reference {
        set(
            tx,
            &layer.path,
            bae_vision::REFERENCE_FRAME,
            Value::Bool(true),
        )?;
    }
    Ok(layer)
}

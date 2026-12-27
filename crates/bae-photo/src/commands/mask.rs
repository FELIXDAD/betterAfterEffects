//! Layer masks: made, set, deleted. What is painted on them is `pixels` of theirs.

use super::*;
use crate::MASK;
use bae_model::commands::{DeletePrim, DeletePrimParams};

/// What a mask has beside its pixels; what is left out stays.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct MaskChanges {
    /// `false`: Disable Layer Mask.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// It moves with the layer.
    #[serde(default)]
    pub linked: Option<bool>,
    /// Percent.
    #[serde(default)]
    pub density: Option<f64>,
    /// Pixels.
    #[serde(default)]
    pub feather: Option<f64>,
}

fn change(tx: &mut Transaction<'_>, mask: &PrimPath, c: &MaskChanges) -> Result<(), CommandError> {
    for (attr, value) in [("enabled", c.enabled), ("linked", c.linked)] {
        if let Some(value) = value {
            set(tx, mask, attr, Value::Bool(value))?;
        }
    }
    for (attr, value, most) in [
        ("density", c.density, 100.0),
        ("feather", c.feather, 1000.0),
    ] {
        if let Some(v) = value {
            if !(0.0..=most).contains(&v) {
                return Err(fail(format!("the {attr} of a mask is from 0 to {most}")));
            }
            set(tx, mask, attr, Value::Float(v))?;
        }
    }
    Ok(())
}

pub struct CreateMask;

#[derive(Deserialize, JsonSchema)]
pub struct CreateMaskParams {
    pub layer: PrimPath,
    /// Hide All: nothing of the layer is seen until something is painted on the mask. (Default
    /// Reveal All.)
    #[serde(default)]
    pub hide: bool,
    #[serde(flatten)]
    pub changes: MaskChanges,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MaskOutput {
    pub path: PrimPath,
}

impl Command for CreateMask {
    type Params = CreateMaskParams;
    type Output = MaskOutput;
    const ID: &'static str = "photo.create_mask";
    const TITLE: &'static str = "Add Layer Mask";
    const DESCRIPTION: &'static str = "Give a layer or group of a photo document a mask that shows all of it, or nothing. The Background becomes a layer like others.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<MaskOutput, CommandError> {
        let layer = require_layer(tx.stage(), &p.layer)?;
        if layer.mask.is_some() {
            return Err(fail(format!("{} has a mask", p.layer)));
        }
        free_background(tx, &layer, None)?;
        let path = child(&p.layer, MASK)?;
        create(tx, &path, PrimType::PHOTO_MASK, Some(0))?;
        set(tx, &path, "outside", Value::Bool(!p.hide))?;
        change(tx, &path, &p.changes)?;
        Ok(MaskOutput { path })
    }
}

fn mask_of(stage: &Stage, path: &PrimPath) -> Result<PrimPath, CommandError> {
    let mask = require_layer(stage, path)?.mask;
    mask.ok_or_else(|| fail(format!("{path} has no mask")))
}

pub struct UpdateMask;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateMaskParams {
    pub layers: Vec<PrimPath>,
    #[serde(flatten)]
    pub changes: MaskChanges,
}

impl Command for UpdateMask {
    type Params = UpdateMaskParams;
    type Output = ();
    const ID: &'static str = "photo.update_mask";
    const TITLE: &'static str = "Layer Mask Properties";
    const DESCRIPTION: &'static str = "Enable, disable, link or unlink the masks of layers, or set their density and feather. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for path in &p.layers {
            let mask = mask_of(tx.stage(), path)?;
            change(tx, &mask, &p.changes)?;
        }
        Ok(())
    }
}

pub struct DeleteMask;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteMaskParams {
    pub layers: Vec<PrimPath>,
}

impl Command for DeleteMask {
    type Params = DeleteMaskParams;
    type Output = ();
    const ID: &'static str = "photo.delete_mask";
    const TITLE: &'static str = "Delete Layer Mask";
    const DESCRIPTION: &'static str =
        "Take the masks away from layers. The layers are as they are without them.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for path in &p.layers {
            let path = mask_of(tx.stage(), path)?;
            DeletePrim.run(tx, DeletePrimParams { path })?;
        }
        Ok(())
    }
}

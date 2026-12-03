//! Layer ▸ Create ▸ Create 3D Layer Instance (`layer.create_3d_instance`),
//! one undo step. AE 26 runs a bundled script for it (`create3DEffectLayer`,
//! read for behaviour): for each selected 3D layer a white comp-size solid
//! "Instance: <name>" on top of the stack, whose CC Composite shows the layer
//! (Top Layer = it, Transfer Mode Copy, RGB Only off), so effects can be
//! applied to a copy of a 3D model; the layer's video is switched off.

use std::sync::Arc;

use bae_app::Registry;
use bae_model::effect::param_attr;
use bae_model::{Command, CommandError, EffectDef, PrimPath, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::layer::{CreateLayer, CreateLayerParams, LayersOutput};
use crate::query;
use crate::util::{ensure_unlocked, fail, set};

const COMPOSITE: &str = "CS Composite";

/// Why a layer gets no instance (AE's script alerts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoInstance {
    NoLayers,
    Not3d,
    CameraOrLight,
}

impl NoInstance {
    /// AE's alert text (`Script/EffectInstance3D/Error*`).
    pub fn message(self) -> &'static str {
        match self {
            NoInstance::NoLayers => "Error: No layers selected.",
            NoInstance::Not3d => "Error: Please select a 3D layer to copy.",
            NoInstance::CameraOrLight => "Error: Cameras and Lights are not supported.",
        }
    }
}

/// Whether every one of `layers` can be instanced (AE checks them all first).
pub fn check(stage: &Stage, layers: &[PrimPath]) -> Result<(), NoInstance> {
    if layers.is_empty() {
        return Err(NoInstance::NoLayers);
    }
    for layer in layers {
        let kind = query::layer_kind(stage, layer).ok_or(NoInstance::Not3d)?;
        if kind == "camera" || kind == "light" {
            return Err(NoInstance::CameraOrLight);
        }
        let three_d = stage
            .prim(layer)
            .and_then(|v| query::static_value(&v, "three_d"))
            .and_then(|v| v.as_bool());
        if three_d != Some(true) {
            return Err(NoInstance::Not3d);
        }
    }
    Ok(())
}

pub struct Create3dInstance {
    pub defs: Arc<Registry<EffectDef>>,
}

#[derive(Deserialize, JsonSchema)]
pub struct Create3dInstanceParams {
    /// 3D layers (not cameras or lights) of one comp.
    pub layers: Vec<PrimPath>,
}

impl Command for Create3dInstance {
    type Params = Create3dInstanceParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.create_3d_instance";
    const TITLE: &'static str = "Create 3D Layer Instance";
    const DESCRIPTION: &'static str = "AE Layer > Create > Create 3D Layer Instance: for each 3D layer (not cameras or lights) a white comp-size solid 'Instance: <name>' on top of the stack, with CC Composite showing the layer (Top Layer, Transfer Mode Copy, RGB Only off) so effects apply to a copy of it; the layer's video is switched off. Returns the solids.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        check(tx.stage(), &p.layers).map_err(|e| fail(e.message()))?;
        ensure_unlocked(tx.stage(), p.layers.iter())?;
        let def = crate::effect::find_def(&self.defs, COMPOSITE)
            .ok_or_else(|| fail(format!("{COMPOSITE} missing")))?;
        let mut solids = Vec::new();
        for layer in &p.layers {
            let comp = query::owning_comp(tx.stage(), layer)
                .ok_or_else(|| fail(format!("{layer} is not in a comp")))?;
            let info = query::comp_info(tx.stage(), &comp).ok_or_else(|| fail("not in a comp"))?;
            let name = format!("Instance: {}", query::display_name_of(tx.stage(), layer));
            let params: CreateLayerParams = serde_json::from_value(serde_json::json!({
                "comp": comp, "kind": "solid", "name": name, "index": 0,
                "color": [1.0, 1.0, 1.0, 1.0], "size": [info.width, info.height],
                "pixel_aspect": 1.0,
            }))
            .map_err(|e| fail(e.to_string()))?;
            let solid = CreateLayer.run(tx, params)?.path;
            let fx = crate::effect::add_instance(tx, &solid, &def, None)?;
            set(tx, &fx, &param_attr(4), Value::PrimRef(layer.clone()))?;
            set(tx, &fx, &param_attr(2), Value::Int(1))?;
            set(tx, &fx, &param_attr(3), Value::Bool(false))?;
            set(tx, layer, "enabled", Value::Bool(false))?;
            solids.push(solid);
        }
        Ok(LayersOutput { paths: solids })
    }
}

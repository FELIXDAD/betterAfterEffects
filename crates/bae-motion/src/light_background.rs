//! Layer > Light > Create Environment Light Background Layer
//! (`light.create_environment_background`), one undo step. AE 26 runs a
//! bundled script for it (checked in AE 26.2): for the one selected
//! environment light with a Source, a white comp-size solid
//! "3D Environment Background: <source>" at the bottom of the stack, with
//! CC Environment showing the source (Lens Distortion 250, Horizontal Pan
//! following the light's Y Rotation) and a 5 px Fast Box Blur.

use std::sync::Arc;

use bae_app::Registry;
use bae_model::commands::{SetExpression, SetExpressionParams};
use bae_model::effect::param_attr;
use bae_model::{Command, CommandError, EffectDef, PrimPath, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::layer::{CreateLayer, CreateLayerParams, LayersOutput};
use crate::names::chinese;
use crate::query;
use crate::util::{fail, set};

const ENVIRONMENT: &str = "CC Environment";
const FAST_BOX_BLUR: &str = "ADBE Box Blur2";

/// Why a layer gets no environment background (AE's script alerts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoBackground {
    /// Not an environment light.
    NotEnvironmentLight,
    /// An environment light on AE's default map (no Source layer).
    DefaultSource,
}

impl NoBackground {
    /// AE's alert text (`Script/Create3DEnvironment/Error*`).
    pub fn message(self) -> &'static str {
        match self {
            NoBackground::NotEnvironmentLight => "Error: Please select an Environment light.",
            NoBackground::DefaultSource => {
                "Error: Environment light set to Default. Please choose a light source to create a background layer."
            }
        }
    }
}

/// The Source layer of environment light `light`.
pub fn environment_source(stage: &Stage, light: &PrimPath) -> Result<PrimPath, NoBackground> {
    let view = stage.prim(light).ok_or(NoBackground::NotEnvironmentLight)?;
    let is = |attr: &str, want: &str| {
        query::static_value(&view, attr)
            .as_ref()
            .and_then(|v| v.as_str())
            == Some(want)
    };
    if !is("kind", "light") || !is("light:type", "environment") {
        return Err(NoBackground::NotEnvironmentLight);
    }
    query::static_value(&view, "light:source")
        .and_then(|v| v.as_prim_ref().cloned())
        .filter(|s| stage.has_prim(s))
        .ok_or(NoBackground::DefaultSource)
}

/// AE's name of the background layer for source layer `source`.
pub fn background_name(source: &str) -> String {
    if chinese() {
        format!("3D 环境背景:{source}")
    } else {
        format!("3D Environment Background: {source}")
    }
}

/// An expression's string literal (single quotes, as AE writes).
fn quoted(name: &str) -> String {
    format!("'{}'", name.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub struct CreateEnvironmentBackground {
    pub defs: Arc<Registry<EffectDef>>,
}

#[derive(Deserialize, JsonSchema)]
pub struct CreateEnvironmentBackgroundParams {
    /// An environment light with a Source layer.
    pub light: PrimPath,
}

impl Command for CreateEnvironmentBackground {
    type Params = CreateEnvironmentBackgroundParams;
    type Output = LayersOutput;
    const ID: &'static str = "light.create_environment_background";
    const TITLE: &'static str = "Create Environment Light Background Layer";
    const DESCRIPTION: &'static str = "AE Layer > Light > Create Environment Light Background Layer: for an environment light with a Source layer, a white comp-size solid '3D Environment Background: <source>' at the bottom of the stack with CC Environment showing the source (Lens Distortion 250, Horizontal Pan following the light's Y Rotation) and a 5 px Fast Box Blur, so the environment shows behind the scene.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        let source = environment_source(tx.stage(), &p.light).map_err(|e| fail(e.message()))?;
        let comp = query::owning_comp(tx.stage(), &p.light)
            .ok_or_else(|| fail(format!("{} is not in a comp", p.light)))?;
        let info = query::comp_info(tx.stage(), &comp).ok_or_else(|| fail("not in a comp"))?;
        let find = |id: &str| {
            crate::effect::find_def(&self.defs, id).ok_or_else(|| fail(format!("{id} missing")))
        };
        let (environment, blur) = (find(ENVIRONMENT)?, find(FAST_BOX_BLUR)?);
        let name = background_name(&query::display_name_of(tx.stage(), &source));
        let bottom = query::comp_layers(tx.stage(), &comp).len();
        let params: CreateLayerParams = serde_json::from_value(serde_json::json!({
            "comp": comp, "kind": "solid", "name": name, "index": bottom,
            "color": [1.0, 1.0, 1.0, 1.0], "size": [info.width, info.height],
            "pixel_aspect": 1.0,
        }))
        .map_err(|e| fail(e.to_string()))?;
        let solid = CreateLayer.run(tx, params)?.path;
        let env = crate::effect::add_instance(tx, &solid, &environment, None)?;
        set(tx, &env, &param_attr(1), Value::PrimRef(source))?;
        set(tx, &env, &param_attr(5), Value::Float(250.0))?;
        let light = quoted(&query::display_name_of(tx.stage(), &p.light));
        SetExpression.run(
            tx,
            SetExpressionParams {
                path: env,
                attr: param_attr(2),
                source: Some(format!(
                    "(90 - thisComp.layer({light}).transform.yRotation)/3.6"
                )),
                enabled: true,
            },
        )?;
        let blur = crate::effect::add_instance(tx, &solid, &blur, None)?;
        set(tx, &blur, &param_attr(1), Value::Float(5.0))?;
        Ok(LayersOutput { paths: vec![solid] })
    }
}

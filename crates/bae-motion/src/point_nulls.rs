//! `layer.null_controllers`: Layer ▸ Create / Animation ▸ Keyframe Assistant ▸
//! Null Controllers for Positional Points. As in AE 26, each selected point
//! (a layer's Position, an effect's point) gets a null above its layer, where
//! the point is now, with the layer's label, named
//! `<layer>: <group> > <property>`; the layer gets a Layer Control effect
//! named `<group> > <property>` pointing at the null, and the point an
//! expression that follows the null through it. A null of that name already
//! in the comp is reused, and so is the Layer Control. One undo step.

use std::sync::Arc;

use bae_app::Registry;
use bae_model::{
    Command, CommandError, EffectDef, LayerKind, PrimPath, PrimType, Transaction, Value,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::query;
use crate::util::{ensure_unlocked, fail, set};

const LAYER_CONTROL: &str = "ADBE Layer Control";

pub struct NullControllers {
    pub(crate) defs: Arc<Registry<EffectDef>>,
}

/// One point of [`NullControllers`].
#[derive(Deserialize, JsonSchema)]
pub struct PointNull {
    /// The point: a layer (`transform:position`) or an effect (a 2D point
    /// parameter `param:NNNN`).
    pub path: PrimPath,
    pub attr: String,
    /// The null's name (AE: "<layer>: <group> > <property>").
    pub null_name: String,
    /// The Layer Control's name on the point's layer (AE: "<group> >
    /// <property>").
    pub control_name: String,
    /// Where the point is in the comp now.
    pub position: [f64; 3],
    /// A 3D null (the point's layer is 3D).
    #[serde(default)]
    pub three_d: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct NullControllersParams {
    pub points: Vec<PointNull>,
}

/// Paths of the nulls, one per point (a reused one repeats).
#[derive(Clone, Debug, serde::Serialize, JsonSchema)]
pub struct NullControllersOutput {
    pub nulls: Vec<PrimPath>,
}

/// The expression that makes the point follow the null its layer's
/// `control` Layer Control points at.
pub fn link_expression(transform: bool, control: &str) -> String {
    let control = serde_json::to_string(control).unwrap_or_default();
    if transform {
        format!(
            "var n = effect({control})(1);\nvar p = n.toWorld(n.anchorPoint);\nhasParent ? parent.fromWorld(p) : p"
        )
    } else {
        format!(
            "var n = effect({control})(1);\nvar p = fromComp(n.toComp(n.anchorPoint));\n[p[0], p[1]]"
        )
    }
}

impl Command for NullControllers {
    type Params = NullControllersParams;
    type Output = NullControllersOutput;
    const ID: &'static str = "layer.null_controllers";
    const TITLE: &'static str = "Create Control Nulls For Position Points";
    const DESCRIPTION: &'static str = "Null Controllers for Positional Points: a null per point (layer Position or effect point) where the point is, a Layer Control on the point's layer pointing at it, and an expression making the point follow the null.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<Self::Output, CommandError> {
        if p.points.is_empty() {
            return Err(fail("no points given"));
        }
        let def = crate::effect::find_def(&self.defs, LAYER_CONTROL)
            .ok_or_else(|| fail("Layer Control missing"))?;
        let mut nulls = Vec::new();
        for point in p.points {
            let layer = query::owning_layer(tx.stage(), &point.path)
                .ok_or_else(|| fail(format!("{} is not in a layer", point.path)))?;
            ensure_unlocked(tx.stage(), [&layer])?;
            let transform = point.path == layer;
            if transform && point.attr != "transform:position"
                || !transform
                    && !(point.attr.starts_with("param:")
                        && tx
                            .stage()
                            .prim(&point.path)
                            .is_some_and(|v| v.is_a(&PrimType::EFFECT)))
            {
                return Err(fail(format!(
                    "{}.{} is not a positional point",
                    point.path, point.attr
                )));
            }
            let comp = query::owning_comp(tx.stage(), &layer)
                .ok_or_else(|| fail("the layer is not in a comp"))?;
            let layers = query::comp_layers(tx.stage(), &comp);
            let existing = layers
                .iter()
                .find(|l| query::display_name_of(tx.stage(), l) == point.null_name)
                .cloned();
            let null = match existing {
                Some(n) => n,
                None => {
                    let index = layers.iter().position(|l| *l == layer);
                    let params = crate::layer::CreateLayerParams {
                        comp: comp.clone(),
                        kind: LayerKind::Null,
                        name: Some(point.null_name.clone()),
                        source: None,
                        index,
                        color: None,
                        solids_folder_name: None,
                        solids_folder_label: None,
                        size: None,
                        pixel_aspect: None,
                        text: None,
                        font_size: None,
                        shape: None,
                        position: None,
                        defaults: crate::layer::NewLayerDefaults::default(),
                        camera: None,
                        light: None,
                        position_3d: None,
                        point_of_interest: None,
                    };
                    let null = crate::CreateLayer.run(tx, params)?.path;
                    let label = tx
                        .stage()
                        .prim(&layer)
                        .and_then(|v| query::static_value(&v, "label"));
                    if let Some(label) = label {
                        set(tx, &null, "label", label)?;
                    }
                    set(tx, &null, "three_d", Value::Bool(point.three_d))?;
                    // AE centers the 100×100 null's anchor on the point.
                    set(
                        tx,
                        &null,
                        "transform:anchor_point",
                        Value::Vec3([50.0, 50.0, 0.0]),
                    )?;
                    let [x, y, z] = point.position;
                    let z = if point.three_d { z } else { 0.0 };
                    set(tx, &null, "transform:position", Value::Vec3([x, y, z]))?;
                    null
                }
            };
            let control = crate::effect::effects_of(tx.stage(), &layer)
                .into_iter()
                .find(|e| {
                    query::display_name_of(tx.stage(), e) == point.control_name
                        && tx
                            .stage()
                            .prim(e)
                            .and_then(|v| query::static_value(&v, "match_name"))
                            .and_then(|v| v.as_str().map(|s| s == LAYER_CONTROL))
                            .unwrap_or(false)
                });
            let control = match control {
                Some(c) => c,
                None => {
                    let c = crate::effect::add_instance(tx, &layer, &def, None)?;
                    set(tx, &c, "name", Value::String(point.control_name.clone()))?;
                    c
                }
            };
            set(
                tx,
                &control,
                &bae_model::effect::param_attr(1),
                Value::PrimRef(null.clone()),
            )?;
            bae_model::commands::SetExpression.run(
                tx,
                bae_model::commands::SetExpressionParams {
                    path: point.path,
                    attr: point.attr,
                    source: Some(link_expression(transform, &point.control_name)),
                    enabled: true,
                },
            )?;
            nulls.push(null);
        }
        Ok(NullControllersOutput { nulls })
    }
}

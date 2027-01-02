//! Cross-composition scene links. A rig consists of ordinary AE layers and
//! editable expressions. No sampled motion or second copy of the scene.
use crate::layer::{CreateLayer, LayerOutput};
use crate::query;
use crate::util::{ensure_unlocked, fail, set};
use bae_model::commands::{SetExpression, SetExpressionParams};
use bae_model::{Command, CommandError, PrimPath, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

const POSITION: &str = "transform:position";
const ANCHOR: &str = "transform:anchor_point";
const PIN: &str = "scene:pin";

fn reference(stage: &Stage, path: &PrimPath, key: &str) -> Option<PrimPath> {
    stage.prim(path)?.value(key)?.as_prim_ref().cloned()
}

fn flag(stage: &Stage, path: &PrimPath, key: &str) -> bool {
    stage
        .prim(path)
        .and_then(|v| v.value(key)?.as_bool())
        .unwrap_or(false)
}

pub fn is_pin(stage: &Stage, path: &PrimPath) -> bool {
    flag(stage, path, PIN)
}

fn owner(stage: &Stage, path: &PrimPath) -> Result<PrimPath, CommandError> {
    query::owning_comp(stage, path)
        .filter(|_| query::is_layer(stage, path))
        .ok_or_else(|| fail(format!("{path} is not a layer")))
}

fn create(
    tx: &mut Transaction<'_>,
    comp: &PrimPath,
    kind: &str,
    name: &str,
) -> Result<PrimPath, CommandError> {
    let params = serde_json::from_value(serde_json::json!({"comp":comp,"name":name,"kind":kind}))
        .map_err(|e| fail(e.to_string()))?;
    Ok(CreateLayer.run(tx, params)?.path)
}

fn expression(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    source: String,
) -> Result<(), CommandError> {
    SetExpression.run(
        tx,
        SetExpressionParams {
            path: path.clone(),
            attr: attr.into(),
            source: Some(source),
            enabled: true,
        },
    )
}

// Use names so reordering survives. Resolve an ambiguous name by index,
// counting from one as in the expression language.
fn layer_arg(stage: &Stage, layer: &PrimPath) -> Result<String, CommandError> {
    let name = query::display_name_of(stage, layer);
    let layers = query::comp_layers(stage, &owner(stage, layer)?);
    if layers
        .iter()
        .any(|p| p != layer && query::display_name_of(stage, p) == name)
    {
        return layers
            .iter()
            .position(|p| p == layer)
            .map(|i| (i + 1).to_string())
            .ok_or_else(|| fail("missing layer"));
    }
    Ok(serde_json::Value::String(name).to_string())
}

fn source(stage: &Stage, scene: &PrimPath, layer: &PrimPath) -> Result<String, CommandError> {
    let comp = owner(stage, layer)?;
    if query::precomp_source(stage, scene).as_ref() != Some(&comp) {
        return Err(fail("the selected layer does not belong to this scene"));
    }
    let scene_arg = layer_arg(stage, scene)?;
    let name = query::display_name_of(stage, &comp);
    let group = if query::comps(stage)
        .iter()
        .any(|p| p != &comp && query::display_name_of(stage, p) == name)
    {
        "scene.source".to_string()
    } else {
        format!("comp({})", serde_json::Value::String(name))
    };
    Ok(format!(
        "var scene = thisComp.layer({scene_arg});\nvar t = scene.sourceTime(time);\nvar src = {group}.layer({});\n",
        layer_arg(stage, layer)?
    ))
}

pub struct LinkCamera;
#[derive(Deserialize, JsonSchema)]
pub struct LinkCameraParams {
    /// Pre-composition layer containing the scene.
    pub scene: PrimPath,
    /// Optional explicit source camera. Defaults to the active one.
    #[serde(default)]
    pub camera: Option<PrimPath>,
    /// Outer composition time for choosing the active camera.
    #[serde(default)]
    pub time: Time,
}

impl Command for LinkCamera {
    type Params = LinkCameraParams;
    type Output = LayerOutput;
    const ID: &'static str = "scene.link_camera";
    const TITLE: &'static str = "Bring in Scene Camera";
    const DESCRIPTION: &'static str = "Create an editable camera linked to the camera inside a pre-comp layer. Uses the scene layer's source time.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayerOutput, CommandError> {
        let outer = owner(tx.stage(), &p.scene)?;
        let inner = query::precomp_source(tx.stage(), &p.scene)
            .ok_or_else(|| fail("expected a scene layer"))?;
        let camera = if let Some(camera) = p.camera {
            camera
        } else {
            let frame = bae_anim::evaluate_comp(tx.stage(), &outer, p.time)
                .map_err(|e| fail(e.to_string()))?;
            let time = match frame.layer(&p.scene).map(|l| &l.source) {
                Some(bae_anim::LayerSource::Comp { time, .. }) => *time,
                _ => return Err(fail("expected a scene layer")),
            };
            query::comp_layers(tx.stage(), &inner)
                .into_iter()
                .find(|l| {
                    query::layer_kind(tx.stage(), l).as_deref() == Some("camera")
                        && query::is_on(tx.stage(), l)
                        && query::layer_timing(tx.stage(), l).is_active(time)
                })
                .ok_or_else(|| fail("the scene has no active camera"))?
        };
        if query::layer_kind(tx.stage(), &camera).as_deref() != Some("camera")
            || owner(tx.stage(), &camera)? != inner
        {
            return Err(fail("expected a camera in the selected scene"));
        }
        let mut chain = vec![camera.clone()];
        while let Some(parent) = reference(tx.stage(), chain.last().unwrap(), "parent") {
            if chain.contains(&parent) || owner(tx.stage(), &parent)? != inner {
                return Err(fail("invalid camera parent chain"));
            }
            chain.push(parent);
        }
        let mut parent = None;
        for original in chain.into_iter().rev() {
            let is_camera = original == camera;
            let name = format!(
                "{} · {}",
                query::display_name_of(tx.stage(), &p.scene),
                query::display_name_of(tx.stage(), &original)
            );
            let path = create(tx, &outer, if is_camera { "camera" } else { "null" }, &name)?;
            if let Some(parent) = parent {
                set(tx, &path, "parent", Value::PrimRef(parent))?;
            }
            let is_3d = is_camera || flag(tx.stage(), &original, "three_d");
            if is_3d {
                set(tx, &path, "three_d", Value::Bool(true))?;
            }
            for key in ["camera:type", "auto_orient"] {
                if let Some(value) = tx
                    .stage()
                    .prim(&original)
                    .and_then(|v| v.value(key).cloned())
                {
                    set(tx, &path, key, value)?;
                }
            }
            let prefix = source(tx.stage(), &p.scene, &original)?;
            let mut props = vec![
                (POSITION, "transform.position"),
                ("transform:rotation", "transform.rotation"),
            ];
            if is_3d {
                props.extend([
                    ("transform:orientation", "transform.orientation"),
                    ("transform:rotation_x", "transform.xRotation"),
                    ("transform:rotation_y", "transform.yRotation"),
                ]);
            }
            if is_camera {
                props.extend([
                    ("transform:point_of_interest", "transform.pointOfInterest"),
                    ("camera:zoom", "cameraOption.zoom"),
                ]);
            } else {
                props.extend([
                    (ANCHOR, "transform.anchorPoint"),
                    ("transform:scale", "transform.scale"),
                ]);
            }
            for (key, prop) in props {
                expression(tx, &path, key, format!("{prefix}src.{prop}.valueAtTime(t)"))?;
            }
            parent = Some(path);
        }
        Ok(LayerOutput {
            path: parent.unwrap(),
        })
    }
}

pub struct PlacePoint;
#[derive(Deserialize, JsonSchema)]
pub struct PlacePointParams {
    /// The moving mesh or model layer.
    pub parent: PrimPath,
    /// Hit in layer coordinates, before its transform and its parents.
    pub position: [f64; 3],
    #[serde(default)]
    pub name: Option<String>,
}

impl Command for PlacePoint {
    type Params = PlacePointParams;
    type Output = LayerOutput;
    const ID: &'static str = "scene.place_point";
    const TITLE: &'static str = "Place Tracking Point";
    const DESCRIPTION: &'static str =
        "Place a 3D null at a local position on the specified layer and parent it to that layer.";
    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayerOutput, CommandError> {
        let comp = owner(tx.stage(), &p.parent)?;
        if !flag(tx.stage(), &p.parent, "three_d") || !p.position.iter().all(|v| v.is_finite()) {
            return Err(fail("expected a 3D parent and a finite local position"));
        }
        let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            query::next_numbered_name(
                tx.stage(),
                &query::layers_folder(&comp),
                crate::names::localized("Tracking Point"),
            )
        });
        let path = create(tx, &comp, "null", &name)?;
        set(tx, &path, "three_d", Value::Bool(true))?;
        set(tx, &path, "parent", Value::PrimRef(p.parent))?;
        set(tx, &path, ANCHOR, Value::Vec3([0.; 3]))?;
        set(tx, &path, POSITION, Value::Vec3(p.position))?;
        set(tx, &path, PIN, Value::Bool(true))?;
        Ok(LayerOutput { path })
    }
}

pub struct FollowPoint;
#[derive(Deserialize, JsonSchema)]
pub struct FollowPointParams {
    /// The 2D layer in the containing comp.
    pub layer: PrimPath,
    pub scene: PrimPath,
    pub point: PrimPath,
    /// Optional offset in screen pixels.
    #[serde(default)]
    pub offset: [f64; 2],
}

impl Command for FollowPoint {
    type Params = FollowPointParams;
    type Output = ();
    const ID: &'static str = "scene.follow_point";
    const TITLE: &'static str = "Follow This Point";
    const DESCRIPTION: &'static str = "Link a 2D layer's position to a projected 3D point in a scene layer, preserving size and orientation.";
    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), [&p.layer])?;
        if owner(tx.stage(), &p.layer)? != owner(tx.stage(), &p.scene)?
            || p.layer == p.scene
            || flag(tx.stage(), &p.layer, "three_d")
            || !is_pin(tx.stage(), &p.point)
        {
            return Err(fail("select a 2D layer and a scene tracking point"));
        }
        let prefix = source(tx.stage(), &p.scene, &p.point)?;
        let [dx, dy] = p.offset;
        let mut body = format!(
            "{prefix}var q = src.toComp([0,0,0], t);\nvar xy = scene.toComp([q[0], q[1]], time);\nvar screen = [xy[0] + {dx}, xy[1] + {dy}];\n"
        );
        if reference(tx.stage(), &p.layer, "parent").is_some() {
            body.push_str("parent.fromComp(screen)");
        } else {
            body.push_str("screen");
        }
        expression(tx, &p.layer, POSITION, body)?;
        set(tx, &p.layer, "scene:point", Value::PrimRef(p.point))?;
        set(tx, &p.layer, "scene:layer", Value::PrimRef(p.scene))
    }
}

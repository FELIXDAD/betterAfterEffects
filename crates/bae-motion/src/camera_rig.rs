//! Rigs AE builds from a camera or a light, each one undo step:
//! `camera.create_orbit_null` (Layer > Camera > Create Orbit Null) and
//! `light.control_with_camera` (Layer > Light > Control Light with Camera).
//! What they make was checked in AE 26.2.

use bae_anim::glam::DVec3;
use bae_model::{AttrSpec, Command, CommandError, ModelError, PrimPath, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::layer::{CreateLayer, CreateLayerParams, LayersOutput};
use crate::query;
use crate::util::{ensure_unlocked, fail, set, write_attr};

const POSITION: &str = "transform:position";
const POINT_OF_INTEREST: &str = "transform:point_of_interest";

fn require_kind(tx: &Transaction<'_>, layer: &PrimPath, kind: &str) -> Result<(), CommandError> {
    if query::layer_kind(tx.stage(), layer).as_deref() == Some(kind) {
        Ok(())
    } else {
        Err(fail(format!("{layer} is not a {kind} layer")))
    }
}

/// A 3D property's value at comp time `time`.
fn vec3_at(tx: &Transaction<'_>, layer: &PrimPath, attr: &str, time: Time) -> DVec3 {
    match bae_anim::evaluate_attribute(tx.stage(), layer, attr, time) {
        Ok(Value::Vec3(v)) => DVec3::from_array(v),
        Ok(Value::Vec2(v)) => DVec3::new(v[0], v[1], 0.0),
        _ => DVec3::ZERO,
    }
}

/// The layer's own opinion about `attr` (its static default when it has none).
fn spec_of(tx: &Transaction<'_>, layer: &PrimPath, attr: &str) -> Result<AttrSpec, CommandError> {
    let view = tx
        .stage()
        .prim(layer)
        .ok_or_else(|| ModelError::NoSuchPrim(layer.clone()))?;
    Ok(view.attr(attr).cloned().unwrap_or_else(|| AttrSpec {
        value: query::static_value(&view, attr),
        ..Default::default()
    }))
}

/// Move a 3D property (value and keyframes) by `d`.
fn shift(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    attr: &str,
    d: DVec3,
) -> Result<(), CommandError> {
    let mut spec = spec_of(tx, layer, attr)?;
    let moved = |v: &Value| match v {
        Value::Vec3(p) => Some(Value::Vec3((DVec3::from_array(*p) + d).to_array())),
        _ => None,
    };
    if let Some(v) = spec.value.as_ref().and_then(moved) {
        spec.value = Some(v);
    }
    for k in spec.keyframes.values_mut() {
        if let Some(v) = moved(&k.value) {
            k.value = v;
        }
    }
    write_attr(tx, layer, attr, spec)
}

fn parent_of(tx: &Transaction<'_>, layer: &PrimPath) -> Option<PrimPath> {
    tx.stage()
        .prim(layer)?
        .value("parent")?
        .as_prim_ref()
        .cloned()
}

/// A new layer of `kind` named `name` at stack `index` of `comp`.
fn new_layer(
    tx: &mut Transaction<'_>,
    comp: &PrimPath,
    kind: &str,
    name: &str,
    index: usize,
    extra: serde_json::Value,
) -> Result<PrimPath, CommandError> {
    let mut params = serde_json::json!({
        "comp": comp, "kind": kind, "name": name, "index": index,
    });
    if let (Some(p), serde_json::Value::Object(extra)) = (params.as_object_mut(), extra) {
        p.extend(extra);
    }
    let params: CreateLayerParams =
        serde_json::from_value(params).map_err(|e| fail(e.to_string()))?;
    Ok(CreateLayer.run(tx, params)?.path)
}

fn place(tx: &Transaction<'_>, layer: &PrimPath) -> Result<(PrimPath, usize), CommandError> {
    let comp = query::owning_comp(tx.stage(), layer)
        .ok_or_else(|| fail(format!("{layer} is not in a comp")))?;
    let index = query::comp_layers(tx.stage(), &comp)
        .iter()
        .position(|l| l == layer)
        .unwrap_or(0);
    Ok((comp, index))
}

/// AE's name of the null Create Orbit Null makes for `camera` (in the UI
/// language: AE zh_CN calls it 空轨道).
pub fn orbit_null_name(camera: &str) -> String {
    format!("{camera} {}", crate::names::localized("Orbit Null"))
}

pub struct CreateOrbitNull;

#[derive(Deserialize, JsonSchema)]
pub struct CreateOrbitNullParams {
    /// Camera layers; each gets its own null.
    pub cameras: Vec<PrimPath>,
    /// Comp time (flicks) whose point of interest the null is placed at (default 0).
    #[serde(default)]
    pub time: Time,
}

impl Command for CreateOrbitNull {
    type Params = CreateOrbitNullParams;
    type Output = LayersOutput;
    const ID: &'static str = "camera.create_orbit_null";
    const TITLE: &'static str = "Create Orbit Null";
    const DESCRIPTION: &'static str = "AE Layer > Camera > Create Orbit Null: for each camera, a 3D null named '<camera> Orbit Null' just above it at the camera's point of interest, and the camera parented to it (its position and point of interest become relative to the null, so the view does not change). Rotating the null orbits the camera around that point.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        if p.cameras.is_empty() {
            return Err(fail("select a camera"));
        }
        ensure_unlocked(tx.stage(), &p.cameras)?;
        let mut paths = Vec::new();
        for camera in &p.cameras {
            require_kind(tx, camera, "camera")?;
            let (comp, index) = place(tx, camera)?;
            let poi = vec3_at(tx, camera, POINT_OF_INTEREST, p.time);
            let name = orbit_null_name(&query::display_name_of(tx.stage(), camera));
            let null = new_layer(tx, &comp, "null", &name, index, serde_json::json!({}))?;
            set(tx, &null, "three_d", Value::Bool(true))?;
            set(tx, &null, "transform:anchor_point", Value::Vec3([0.0; 3]))?;
            set(tx, &null, POSITION, Value::Vec3(poi.to_array()))?;
            if let Some(parent) = parent_of(tx, camera) {
                set(tx, &null, "parent", Value::PrimRef(parent))?;
            }
            // The camera keeps its place: both of its points move into the
            // null's space (a pure offset, the null is not rotated or scaled).
            shift(tx, camera, POSITION, -poi)?;
            shift(tx, camera, POINT_OF_INTEREST, -poi)?;
            set(tx, camera, "parent", Value::PrimRef(null.clone()))?;
            paths.push(null);
        }
        Ok(LayersOutput { paths })
    }
}

/// AE's names for Control Light with Camera: the new camera and the light
/// after it is renamed (AE marks a controlled light with `[  ]<  `).
pub fn control_camera_names(light: &str) -> (String, String) {
    (format!("{light} Control Camera"), format!("[  ]<  {light}"))
}

/// Whether `light` can be controlled with a camera: a spot or parallel light
/// whose position is not driven by an expression already (AE's checks).
pub fn can_control_light(stage: &bae_model::Stage, light: &PrimPath) -> bool {
    let Some(view) = stage.prim(light) else {
        return false;
    };
    let kind = query::static_value(&view, "kind");
    let ty = query::static_value(&view, "light:type");
    let controlled = view.attr(POSITION).is_some_and(|a| a.expression.is_some());
    kind.as_ref().and_then(|k| k.as_str()) == Some("light")
        && matches!(
            ty.as_ref().and_then(|t| t.as_str()),
            Some("spot" | "parallel")
        )
        && !controlled
}

/// An expression's string literal of a layer name (single quotes, as AE writes).
fn quoted(name: &str) -> String {
    format!("'{}'", name.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub struct ControlLightWithCamera;

#[derive(Deserialize, JsonSchema)]
pub struct ControlLightParams {
    /// Spot or parallel light layers; each gets its own camera.
    pub lights: Vec<PrimPath>,
    /// Comp time (flicks) whose light position the camera starts at (default 0).
    #[serde(default)]
    pub time: Time,
}

impl Command for ControlLightWithCamera {
    type Params = ControlLightParams;
    type Output = LayersOutput;
    const ID: &'static str = "light.control_with_camera";
    const TITLE: &'static str = "Control Light with Camera";
    const DESCRIPTION: &'static str = "AE Layer > Light > Control Light with Camera: for each spot or parallel light, a camera named '<light> Control Camera' above it, at the light's position and point of interest; the light (renamed '[  ]<  <light>') follows the camera by expressions, and a spot light's cone angle drives the camera's zoom, so looking through the camera shows what the light lights.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        if p.lights.is_empty() {
            return Err(fail("select a spot or parallel light"));
        }
        ensure_unlocked(tx.stage(), &p.lights)?;
        let mut paths = Vec::new();
        for light in &p.lights {
            if !can_control_light(tx.stage(), light) {
                return Err(fail(format!(
                    "{light}: only spot and parallel lights not already controlled by expressions"
                )));
            }
            let (comp, index) = place(tx, light)?;
            let info = query::comp_info(tx.stage(), &comp).ok_or_else(|| fail("not in a comp"))?;
            let name = query::display_name_of(tx.stage(), light);
            let (camera_name, light_name) = control_camera_names(&name);
            let position = vec3_at(tx, light, POSITION, p.time);
            let poi = vec3_at(tx, light, POINT_OF_INTEREST, p.time);
            let label = tx
                .stage()
                .prim(light)
                .and_then(|v| query::static_value(&v, "label"))
                .and_then(|v| v.as_f64())
                .map(|v| v as i64);
            let spot = tx
                .stage()
                .prim(light)
                .and_then(|v| query::static_value(&v, "light:type"))
                .and_then(|v| v.as_str().map(|s| s == "spot"))
                .unwrap_or(false);
            let mut extra = serde_json::json!({
                "position_3d": position.to_array(),
                "point_of_interest": poi.to_array(),
            });
            if let Some(label) = label {
                extra["label"] = label.into();
            }
            let camera = new_layer(tx, &comp, "camera", &camera_name, index, extra)?;
            if let Some(parent) = parent_of(tx, light) {
                set(tx, &camera, "parent", Value::PrimRef(parent))?;
            }
            set(tx, light, "name", Value::String(light_name.clone()))?;
            let cam = quoted(&camera_name);
            let mut edits = vec![
                (
                    light.clone(),
                    POSITION,
                    format!("thisComp.layer({cam}).transform.position"),
                ),
                (
                    light.clone(),
                    POINT_OF_INTEREST,
                    format!("thisComp.layer({cam}).transform.pointOfInterest"),
                ),
            ];
            if spot {
                // The camera sees the cone: its angle of view across the comp
                // width is the cone angle.
                let cone = tx
                    .stage()
                    .prim(light)
                    .and_then(|v| query::static_value(&v, "light:cone_angle"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(90.0);
                let zoom = f64::from(info.width) / (2.0 * (cone.to_radians() / 2.0).tan());
                set(tx, &camera, "camera:zoom", Value::Float(zoom))?;
                edits.push((
                    camera.clone(),
                    "camera:zoom",
                    format!(
                        "var cone = thisComp.layer({}).lightOption.coneAngle;\nthisComp.width / (2 * Math.tan(degreesToRadians(cone / 2)));",
                        quoted(&light_name)
                    ),
                ));
            }
            for (path, attr, source) in edits {
                bae_model::commands::SetExpression.run(
                    tx,
                    bae_model::commands::SetExpressionParams {
                        path,
                        attr: attr.to_owned(),
                        source: Some(source),
                        enabled: true,
                    },
                )?;
            }
            paths.push(camera);
        }
        Ok(LayersOutput { paths })
    }
}

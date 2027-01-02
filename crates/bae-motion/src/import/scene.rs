//! Place a model and its evaluated rig as a single, reversible scene import.
//! Coordinates in the request have already been converted to the layer axes.
use super::{ImportFile, ImportItems, ImportParams};
use crate::comp::CreateComp;
use crate::layer::CreateLayer;
use crate::query;
use crate::util::{fail, set, write_attr};
use bae_model::{
    AttrSpec, Command, CommandError, Keyframe, PrimPath, Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

pub struct ImportScene;

#[derive(Deserialize, JsonSchema)]
pub struct Params {
    file: ImportFile,
    comp: Option<PrimPath>,
    centre: [f64; 3],
    size: f64,
    unit_pixels: f64,
    scene: Option<Scene>,
}

#[derive(Deserialize, JsonSchema)]
struct Scene {
    fps: f64,
    duration: f64,
    rig: Vec<Object>,
}

#[derive(Deserialize, JsonSchema)]
struct Object {
    name: String,
    kind: String,
    samples: Vec<Sample>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default)]
struct Sample {
    seconds: f64,
    position: [f64; 3],
    forward: [f64; 3],
    lens: f64,
    sensor_width: f64,
    sensor_height: f64,
    fit: String,
    energy: f64,
    color: [f64; 3],
    cone: f64,
    feather: f64,
}

fn is_scene(stage: &Stage, comp: &PrimPath) -> bool {
    query::comp_info(stage, comp).is_some()
        && query::comp_layers(stage, comp).iter().any(|layer| {
            if query::layer_kind(stage, layer).as_deref() == Some("mesh") {
                return true;
            }
            let source = stage
                .prim(layer)
                .and_then(|v| v.value("source")?.as_prim_ref().cloned());
            source
                .and_then(|s| stage.prim(&s))
                .is_some_and(|s| s.value("kind").and_then(|v| v.as_str()) == Some("model"))
        })
}

impl Command for ImportScene {
    type Params = Params;
    type Output = PrimPath;
    const ID: &'static str = "item.import_scene";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Import 3D Scene";
    const DESCRIPTION: &'static str =
        "Import a model and its rig into a 3D scene, returning the model layer.";

    fn run(&self, tx: &mut Transaction<'_>, mut p: Params) -> Result<PrimPath, CommandError> {
        if !(p.size > 0. && p.unit_pixels > 0.)
            || p.file.attrs.get("kind").and_then(Value::as_str) != Some("model")
        {
            return Err(fail("expected a model with a non-empty bounding box"));
        }
        let clips = p
            .file
            .attrs
            .get(bae_model::asset::MODEL_CLIPS)
            .and_then(Value::as_str)
            .map(bae_model::asset::parse_model_clips)
            .unwrap_or_default();
        let comp = if let Some(comp) = p.comp.filter(|c| is_scene(tx.stage(), c)) {
            comp
        } else {
            let duration = p
                .scene
                .as_ref()
                .map(|s| s.duration)
                .or_else(|| clips.first().map(|c| c.1))
                .filter(|n| *n > 0.)
                .unwrap_or(10.);
            let fps = p.scene.as_ref().map_or(30., |s| s.fps).clamp(1., 999.);
            let settings = json!({"name": p.file.name,"fps":fps,"duration":Time::from_seconds(duration.max(1./fps))});
            CreateComp
                .run(
                    tx,
                    serde_json::from_value(settings).map_err(|e| fail(e.to_string()))?,
                )?
                .path
        };
        // One scale for all meshes, lights and cameras. Do not apply a single
        // top-level glTF transform twice or recenter the individual meshes.
        let pixels = 200. / p.size;
        let attrs = &mut p.file.attrs;
        attrs.remove("model:orientation");
        attrs.insert("model:top_in_layer".into(), Value::Bool(false));
        attrs.insert(
            "model:anchor".into(),
            Value::Vec3(p.centre.map(|v| v * p.unit_pixels)),
        );
        attrs.insert("model:position".into(), Value::Vec3([0.; 3]));
        attrs.insert(
            "model:scale".into(),
            Value::Vec3([100. * pixels / p.unit_pixels; 3]),
        );
        if attrs.get("cycles:package").and_then(Value::as_bool) == Some(true) {
            set(tx, &comp, "cycles:enabled", Value::Bool(true))?;
        }
        let result = ImportItems.run(
            tx,
            ImportParams {
                files: vec![p.file],
                comp: Some(comp.clone()),
                parent: None,
                create_comp: false,
                precompose: false,
                folder_label: None,
                footage_markers: None,
            },
        )?;
        let layer = result
            .layers
            .into_iter()
            .next()
            .ok_or_else(|| fail("missing model layer"))?;
        if let Some((name, _)) = clips.first() {
            set(
                tx,
                &layer,
                "model:clip",
                Value::String(if name.is_empty() {
                    "#1".into()
                } else {
                    name.clone()
                }),
            )?;
        }
        let info = query::comp_info(tx.stage(), &comp).ok_or_else(|| fail("missing scene"))?;
        if let Some(scene) = p.scene {
            for object in scene.rig {
                object.place(tx, &info, p.centre, pixels)?;
            }
        }
        set(tx, &comp, "preview:subject", Value::PrimRef(layer.clone()))?;
        Ok(layer)
    }
}

impl Object {
    fn place(
        &self,
        tx: &mut Transaction<'_>,
        comp: &query::CompInfo,
        centre: [f64; 3],
        pixels: f64,
    ) -> Result<(), CommandError> {
        let kind = match self.kind.as_str() {
            "PERSP" => "camera",
            "SUN" | "SPOT" | "POINT" => "light",
            _ => return Ok(()),
        };
        let mut settings = json!({"comp":comp.path,"name":self.name,"kind":kind,"index":0});
        if kind == "light" {
            let ty = match self.kind.as_str() {
                "SUN" => "parallel",
                "SPOT" => "spot",
                _ => "point",
            };
            settings["light"] = json!({"light_type":ty,"casts_shadows":true});
        }
        let path = CreateLayer
            .run(
                tx,
                serde_json::from_value(settings).map_err(|e| fail(e.to_string()))?,
            )?
            .path;
        let (w, h) = (f64::from(comp.width), f64::from(comp.height));
        let position = |s: &Sample| -> [f64; 3] {
            std::array::from_fn(|i| [w / 2., h / 2., 0.][i] + (s.position[i] - centre[i]) * pixels)
        };
        let mut channel =
            |name: &str, eval: &dyn Fn(&Sample) -> Value| -> Result<(), CommandError> {
                let first = self
                    .samples
                    .first()
                    .ok_or_else(|| fail("missing rig sample"))?;
                let start = eval(first);
                if self.samples.iter().skip(1).all(|s| eval(s) == start) {
                    return set(tx, &path, name, start);
                }
                let mut spec = AttrSpec::default();
                for s in &self.samples {
                    spec.keyframes
                        .insert(Time::from_seconds(s.seconds), Keyframe::linear(eval(s)));
                }
                write_attr(tx, &path, name, spec)
            };
        channel("transform:position", &|s| Value::Vec3(position(s)))?;
        channel("transform:point_of_interest", &|s| {
            let at = position(s);
            Value::Vec3(std::array::from_fn(|i| at[i] + 1000. * s.forward[i]))
        })?;
        if kind == "camera" {
            channel("camera:zoom", &|s| {
                let vertical = s.fit == "VERTICAL" || (s.fit == "AUTO" && h > w);
                let sensor = if s.fit == "VERTICAL" {
                    s.sensor_height
                } else {
                    s.sensor_width
                };
                Value::Float(s.lens * (if vertical { h } else { w }) / sensor.max(0.001))
            })?;
            channel("blend:lens_mm", &|s| Value::Float(s.lens))?;
        } else {
            channel("light:color", &|s| {
                Value::Color([s.color[0], s.color[1], s.color[2], 1.])
            })?;
            channel("light:intensity", &|s| Value::Float(s.energy))?;
            if self.kind == "SPOT" {
                channel("light:cone_angle", &|s| {
                    Value::Float(s.cone.to_degrees().clamp(0., 180.))
                })?;
                channel("light:cone_feather", &|s| Value::Float(100. * s.feather))?;
            }
        }
        Ok(())
    }
}

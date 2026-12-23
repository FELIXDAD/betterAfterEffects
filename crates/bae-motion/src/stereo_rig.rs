//! Layer > Camera > Create Stereo 3D Rig (`camera.create_stereo_rig`), one
//! undo step. What it builds follows AE 26.2: for camera "Camera 1" in comp
//! "Main" it makes the comps "Main Left Eye" and "Main Right Eye" (Main
//! collapsed inside, seen by "Left Cam" / "Right Cam") and "Main Stereo 3D"
//! (the "Stereo 3D Controls" solid with the Stereo 3D Controls and 3D Glasses
//! effects above both eye comps), and adds "Left Preview Cam" / "Right
//! Preview Cam" under the camera in Main. Every eye camera follows the master
//! camera and the controls by expressions (BAE's own).

use std::sync::Arc;

use bae_app::Registry;
use bae_model::{
    Command, CommandError, EffectDef, LayerKind, PrimPath, PrimType, Time, Transaction, Value,
    commands::{SetExpression, SetExpressionParams},
    effect::param_attr,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::comp::{CreateComp, CreateCompParams};
use crate::layer::{CreateLayer, CreateLayerParams};
use crate::names::{chinese, localized};
use crate::query;
use crate::util::{ensure_unlocked, fail, set};

const CONTROLS: &str = "ADBE Stereo 3D Controls";
const GLASSES: &str = "ADBE 3D Glasses2";

/// The camera properties every eye camera copies from the master camera.
const COPIED: &[(&str, &str)] = &[
    ("transform:orientation", "transform.orientation"),
    ("transform:rotation_x", "transform.xRotation"),
    ("transform:rotation_y", "transform.yRotation"),
    ("transform:rotation", "transform.zRotation"),
    ("camera:zoom", "cameraOption.zoom"),
    ("camera:depth_of_field", "cameraOption.depthOfField"),
    ("camera:focus_distance", "cameraOption.focusDistance"),
    ("camera:aperture", "cameraOption.aperture"),
    ("camera:blur_level", "cameraOption.blurLevel"),
    ("camera:iris_shape", "cameraOption.irisShape"),
    ("camera:iris_rotation", "cameraOption.irisRotation"),
    ("camera:iris_roundness", "cameraOption.irisRoundness"),
    ("camera:iris_aspect_ratio", "cameraOption.irisAspectRatio"),
    (
        "camera:iris_diffraction_fringe",
        "cameraOption.irisDiffractionFringe",
    ),
    ("camera:highlight_gain", "cameraOption.highlightGain"),
    (
        "camera:highlight_threshold",
        "cameraOption.highlightThreshold",
    ),
    (
        "camera:highlight_saturation",
        "cameraOption.highlightSaturation",
    ),
];

/// AE's names (zh_CN `Layer/Camera/Stereo3D/*`) of the comps the rig makes
/// for comp `comp`: left eye, right eye, stereo 3D.
pub fn comp_names(comp: &str) -> [String; 3] {
    if chinese() {
        [
            format!("{comp} 左眼"),
            format!("{comp} 右眼"),
            format!("{comp} 立体 3D"),
        ]
    } else {
        [
            format!("{comp} Left Eye"),
            format!("{comp} Right Eye"),
            format!("{comp} Stereo 3D"),
        ]
    }
}

/// An expression's string literal (single quotes, as AE writes).
fn quoted(name: &str) -> String {
    format!("'{}'", name.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The expression lines every eye camera starts with: the master camera `m`,
/// the controls `c` and the eye's offset `off` along the master's x axis
/// (Stereo Scene Depth is the interaxial distance in percent of the comp
/// width; the hero eye stays on the master camera).
fn preamble(main: &str, camera: &str, stereo: &str, controls: &str, left: bool) -> String {
    let (center, left_hero, right_hero) = if left {
        ("-sep / 2", "0", "-sep")
    } else {
        ("sep / 2", "sep", "0")
    };
    format!(
        "var m = comp({main}).layer({camera});\n\
         var c = comp({stereo}).layer({controls}).effect('{CONTROLS}');\n\
         var sep = c(3).value / 100 * comp({main}).width;\n\
         var cfg = Math.round(c(2).value);\n\
         var off = cfg == 2 ? {left_hero} : cfg == 3 ? {right_hero} : {center};\n\
         var x = normalize(m.toWorldVec([1, 0, 0]));\n",
        main = quoted(main),
        camera = quoted(camera),
        stereo = quoted(stereo),
        controls = quoted(controls),
    )
}

/// Expressions of one eye camera: (attribute, source).
fn eye_expressions(
    main: &str,
    camera: &str,
    stereo: &str,
    controls: &str,
    left: bool,
) -> Vec<(&'static str, String)> {
    let pre = preamble(main, camera, stereo, controls, left);
    let position = format!("{pre}add(m.toWorld([0, 0, 0]), mul(x, off));");
    // Parallel: the master's point of interest moved like the eye. Converged:
    // both eyes look at one point on the master's line of sight.
    let point_of_interest = format!(
        "{pre}var p = m.toWorld([0, 0, 0]);\n\
         var poi = m.hasParent ? m.parent.toWorld(m.transform.pointOfInterest) : m.transform.pointOfInterest.value;\n\
         var r;\n\
         if (c(6).value) {{\n\
         \x20 var to = Math.round(c(7).value);\n\
         \x20 var d = to == 1 ? 0 : to == 3 ? m.cameraOption.focusDistance.value : length(poi, p);\n\
         \x20 r = add(p, mul(normalize(sub(poi, p)), d + c(8).value));\n\
         }} else {{\n\
         \x20 r = add(poi, mul(x, off));\n\
         }}\n\
         r;"
    );
    let master = format!("comp({}).layer({})", quoted(main), quoted(camera));
    let mut out = vec![
        ("transform:position", position),
        ("transform:point_of_interest", point_of_interest),
    ];
    out.extend(
        COPIED
            .iter()
            .map(|(attr, prop)| (*attr, format!("{master}.{prop}"))),
    );
    out
}

pub struct CreateStereoRig {
    pub defs: Arc<Registry<EffectDef>>,
}

#[derive(Deserialize, JsonSchema)]
pub struct CreateStereoRigParams {
    /// The master camera (a one-node camera becomes two-node, as AE offers).
    pub camera: PrimPath,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StereoRigOutput {
    pub left_comp: PrimPath,
    pub right_comp: PrimPath,
    pub stereo_comp: PrimPath,
    /// The Stereo 3D Controls layer in the stereo comp.
    pub controls: PrimPath,
    /// Left Cam, Right Cam, Left Preview Cam, Right Preview Cam.
    pub cameras: Vec<PrimPath>,
}

fn layer(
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

/// A 3D pre-comp layer of `source` with Collapse Transformations, so `comp`'s
/// camera sees `source`'s 3D layers.
fn collapsed(
    tx: &mut Transaction<'_>,
    comp: &PrimPath,
    source: &PrimPath,
    index: usize,
) -> Result<PrimPath, CommandError> {
    let mut params = CreateLayerParams::with_source(comp, LayerKind::PreComp, source, Time::ZERO);
    params.index = Some(index);
    let l = CreateLayer.run(tx, params)?.path;
    set(tx, &l, "three_d", Value::Bool(true))?;
    set(tx, &l, "collapse_transformation", Value::Bool(true))?;
    Ok(l)
}

impl Command for CreateStereoRig {
    type Params = CreateStereoRigParams;
    type Output = StereoRigOutput;
    const ID: &'static str = "camera.create_stereo_rig";
    const TITLE: &'static str = "Create Stereo 3D Rig";
    const DESCRIPTION: &'static str = "AE Layer > Camera > Create Stereo 3D Rig: for a camera in comp 'Main', comps 'Main Left Eye' and 'Main Right Eye' (Main as a collapsed 3D pre-comp seen by 'Left Cam' / 'Right Cam') and 'Main Stereo 3D' (a 'Stereo 3D Controls' solid with the Stereo 3D Controls and 3D Glasses effects over both eye comps), plus 'Left Preview Cam' / 'Right Preview Cam' under the camera. The eye cameras follow the master camera by expressions; Stereo Scene Depth (percent of the comp width), Configuration and the convergence options set them apart.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<StereoRigOutput, CommandError> {
        let camera = p.camera;
        if query::layer_kind(tx.stage(), &camera).as_deref() != Some("camera") {
            return Err(fail(format!("{camera} is not a camera layer")));
        }
        ensure_unlocked(tx.stage(), [&camera])?;
        let main = query::owning_comp(tx.stage(), &camera)
            .ok_or_else(|| fail(format!("{camera} is not in a comp")))?;
        let info = query::comp_info(tx.stage(), &main).ok_or_else(|| fail("not in a comp"))?;
        let find = |id: &str| {
            crate::effect::find_def(&self.defs, id).ok_or_else(|| fail(format!("{id} missing")))
        };
        let (controls_def, glasses_def) = (find(CONTROLS)?, find(GLASSES)?);
        let view = tx.stage().prim(&camera);
        let one_node = view
            .as_ref()
            .and_then(|v| query::static_value(v, "camera:type"))
            .is_some_and(|t| t.as_str() == Some("one_node"));
        if one_node {
            set(tx, &camera, "camera:type", Value::Enum("two_node".into()))?;
        }
        let renderer = tx
            .stage()
            .prim(&main)
            .and_then(|v| query::static_value(&v, "renderer"))
            .and_then(|v| v.as_str().map(str::to_owned));

        let [left_name, right_name, stereo_name] = comp_names(&info.name);
        let new_comp = |tx: &mut Transaction<'_>, name: &str| {
            Ok::<_, CommandError>(
                CreateComp
                    .run(
                        tx,
                        CreateCompParams {
                            name: Some(name.to_owned()),
                            parent: main.parent(),
                            folder: None,
                            width: info.width,
                            height: info.height,
                            fps: info.frame_rate.as_f64(),
                            duration: Some(info.duration),
                            bg_color: Some(info.bg_color),
                            pixel_aspect: Some(info.pixel_aspect),
                            drop_frame: None,
                            resolution: None,
                            start_timecode: Some(info.display_start),
                            shutter_angle: None,
                            shutter_phase: None,
                            samples_per_frame: None,
                            adaptive_sample_limit: None,
                            preserve_frame_rate: None,
                            preserve_resolution: None,
                            renderer: renderer.clone(),
                            label: None,
                        },
                    )?
                    .path,
            )
        };
        let left_comp = new_comp(tx, &left_name)?;
        let right_comp = new_comp(tx, &right_name)?;
        let stereo_comp = new_comp(tx, &stereo_name)?;

        // The stereo comp: controls over the left and right eye.
        let right_layer = eye_layer(tx, &stereo_comp, &right_comp)?;
        let left_layer = eye_layer(tx, &stereo_comp, &left_comp)?;
        let controls_name = localized("Stereo 3D Controls");
        let controls = layer(
            tx,
            &stereo_comp,
            "solid",
            controls_name,
            0,
            serde_json::json!({"color": [0.0, 0.0, 0.0, 1.0]}),
        )?;
        crate::effect::add_instance(tx, &controls, &controls_def, None)?;
        let glasses = crate::effect::add_instance(tx, &controls, &glasses_def, None)?;
        set(tx, &glasses, &param_attr(1), Value::PrimRef(left_layer))?;
        set(tx, &glasses, &param_attr(2), Value::PrimRef(right_layer))?;

        // The eye comps: the master comp seen by each eye's camera.
        collapsed(tx, &left_comp, &main, 0)?;
        collapsed(tx, &right_comp, &main, 0)?;
        let master_name = query::display_name_of(tx.stage(), &camera);
        let index = query::comp_layers(tx.stage(), &main)
            .iter()
            .position(|l| *l == camera)
            .unwrap_or(0);
        let eyes = [
            (&left_comp, localized("Left Cam"), 0, true, None),
            (&right_comp, localized("Right Cam"), 0, false, None),
            (
                &main,
                localized("Left Preview Cam"),
                index + 1,
                true,
                Some(true),
            ),
            (
                &main,
                localized("Right Preview Cam"),
                index + 2,
                false,
                Some(false),
            ),
        ];
        let mut cameras = Vec::new();
        for (comp, name, at, left, preview) in eyes {
            let cam = layer(tx, comp, "camera", name, at, serde_json::json!({}))?;
            if let Some(left) = preview {
                let comment = match (chinese(), left) {
                    (true, true) => {
                        "此左通道摄像机仅用于预览和指导目的。您可以删除它，而不会影响立体 3D 场景。"
                    }
                    (true, false) => {
                        "此右通道摄像机仅用于预览和指导目的。您可以删除它，而不会影响立体 3D 场景。"
                    }
                    (false, true) => {
                        "This left camera is for preview and guidance only. You can delete it without affecting the stereo 3D scene."
                    }
                    (false, false) => {
                        "This right camera is for preview and guidance only. You can delete it without affecting the stereo 3D scene."
                    }
                };
                set(tx, &cam, "comment", Value::String(comment.into()))?;
            }
            for (attr, source) in
                eye_expressions(&info.name, &master_name, &stereo_name, controls_name, left)
            {
                if !bae_model::schema::is_animatable(Some(&PrimType::LAYER), attr) {
                    // Static in BAE (AE drives them by expression too): copied.
                    let value = tx
                        .stage()
                        .prim(&camera)
                        .and_then(|v| query::static_value(&v, attr));
                    if let Some(value) = value {
                        set(tx, &cam, attr, value)?;
                    }
                    continue;
                }
                SetExpression.run(
                    tx,
                    SetExpressionParams {
                        path: cam.clone(),
                        attr: attr.to_owned(),
                        source: Some(source),
                        enabled: true,
                    },
                )?;
            }
            cameras.push(cam);
        }
        Ok(StereoRigOutput {
            left_comp,
            right_comp,
            stereo_comp,
            controls,
            cameras,
        })
    }
}

/// An eye comp's layer in the stereo comp (2D, as AE places it), on top.
fn eye_layer(
    tx: &mut Transaction<'_>,
    comp: &PrimPath,
    source: &PrimPath,
) -> Result<PrimPath, CommandError> {
    let params = CreateLayerParams::with_source(comp, LayerKind::PreComp, source, Time::ZERO);
    Ok(CreateLayer.run(tx, params)?.path)
}

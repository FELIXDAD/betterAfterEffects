//! Layer ▸ Auto-trace… (自动追踪): masks from the outlines the UI traced in a
//! layer's pixels (`bae_vector::trace`). The command writes what the dialog's
//! options produced: one mask per outline ("Mask 1" …, largest first, mode
//! Difference so holes stay open), on the layer or, with Apply to New Layer, on
//! a white comp-size solid "Auto-traced <name>" (zh_CN "自动追踪的 <name>")
//! at the top of the comp with the masks in comp space (the source layer
//! stays as it is). Every traced frame gets a Mask Path keyframe, the current
//! frame too. One undo step named "Auto-trace". Checked in AE 26.2.1
//! (aectl, 2026-12-02): mode Difference, not inverted, "Mask 1" …, the new
//! solid on top, one key at the current time.

use std::collections::BTreeMap;

use bae_model::{
    AttrSpec, BezierPath, Command, CommandError, Keyframe, LayerKind, Op, Place, PrimPath,
    PrimSpec, PrimTree, PrimType, Specifier, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::layer::{CreateLayer, CreateLayerParams, NewLayerDefaults};
use crate::query;
use crate::util::{child, ensure_unlocked, fail, write_attr};

/// The outlines traced on one frame.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct TracedFrame {
    /// Comp time of the frame.
    pub time: Time,
    /// Closed paths in the layer's space (with `new_layer`: comp space), largest
    /// first.
    pub paths: Vec<BezierPath>,
}

pub struct AutoTrace;

#[derive(Deserialize, JsonSchema)]
pub struct AutoTraceParams {
    /// The traced layer.
    pub layer: PrimPath,
    /// One frame (Time Span: Current Frame) or every frame of the work area;
    /// each gets a Mask Path keyframe.
    pub frames: Vec<TracedFrame>,
    /// Apply to New Layer: the masks go on a new comp-size solid at the top
    /// of the comp (paths in comp space).
    #[serde(default)]
    pub new_layer: bool,
    /// Label of the new solid (the UI passes Preferences > Labels).
    #[serde(default)]
    pub label: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AutoTraceOutput {
    /// The layer the masks are on.
    pub layer: PrimPath,
    pub masks: Vec<PrimPath>,
}

/// "Auto-traced <name>" in the naming language.
fn traced_name(name: &str) -> String {
    if crate::names::chinese() {
        format!("自动追踪的 {name}")
    } else {
        format!("Auto-traced {name}")
    }
}

impl Command for AutoTrace {
    type Params = AutoTraceParams;
    type Output = AutoTraceOutput;
    const ID: &'static str = "mask.auto_trace";
    const TITLE: &'static str = "Auto-trace";
    const DESCRIPTION: &'static str = "Layer > Auto-trace: masks from traced outlines (largest first, mode Difference) on the layer, or on a new comp-size solid \"Auto-traced <name>\" above it; several frames give Mask Path keyframes.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<AutoTraceOutput, CommandError> {
        let kind = query::layer_kind(tx.stage(), &p.layer)
            .ok_or_else(|| fail(format!("{} is not a layer", p.layer)))?;
        let count = p.frames.iter().map(|f| f.paths.len()).max().unwrap_or(0);
        if count == 0 {
            return Err(fail("Auto-trace found no outlines."));
        }
        let target = if p.new_layer {
            let comp = query::owning_comp(tx.stage(), &p.layer)
                .ok_or_else(|| fail(format!("{} is not in a composition", p.layer)))?;
            let name = traced_name(&query::display_name_of(tx.stage(), &p.layer));
            CreateLayer
                .run(
                    tx,
                    CreateLayerParams {
                        comp,
                        kind: LayerKind::Solid,
                        name: Some(name),
                        source: None,
                        // AE puts it at the top of the comp.
                        index: Some(0),
                        color: Some([1.0; 4]),
                        size: None,
                        solids_folder_name: None,
                        solids_folder_label: None,
                        pixel_aspect: None,
                        text: None,
                        font_size: None,
                        shape: None,
                        position: None,
                        defaults: NewLayerDefaults {
                            label: p.label,
                            ..NewLayerDefaults::default()
                        },
                        camera: None,
                        light: None,
                        position_3d: None,
                        point_of_interest: None,
                    },
                )?
                .path
        } else {
            if !crate::shape::takes_masks(&kind) {
                return Err(fail(format!("{kind} layers cannot have masks")));
            }
            ensure_unlocked(tx.stage(), [&p.layer])?;
            p.layer.clone()
        };
        let folder = child(&target, "masks")?;
        if !tx.stage().has_prim(&folder) {
            tx.ensure_spec(&target)?;
            tx.apply(Op::CreatePrim {
                path: folder.clone(),
                specifier: Specifier::Def,
                prim_type: Some(PrimType::FOLDER),
                index: None,
            })?;
        }
        let existing = tx.stage().children(&folder).len();
        let mut masks = Vec::new();
        for i in 0..count {
            let n = existing + i;
            let name = format!("{} {}", crate::names::localized("Mask"), n + 1);
            let path = child(
                &folder,
                &query::unique_child_name(tx.stage(), &folder, &name),
            )?;
            let mut shape = AttrSpec::default();
            for f in &p.frames {
                if let Some(b) = f.paths.get(i) {
                    let t = query::to_key_time(tx.stage(), &target, f.time);
                    shape
                        .keyframes
                        .insert(t, Keyframe::linear(Value::Bezier(b.clone().into())));
                }
            }
            let attrs: BTreeMap<String, AttrSpec> = [
                ("name", AttrSpec::with_value(Value::String(name))),
                (
                    "mode",
                    AttrSpec::with_value(Value::Enum("difference".into())),
                ),
                (
                    "color",
                    AttrSpec::with_value(Value::Color(crate::shape::mask_color(n, true))),
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
            tx.ensure_spec(&folder)?;
            tx.apply(Op::RestorePrim {
                path: path.clone(),
                tree: PrimTree {
                    name: path.name().to_owned(),
                    spec: PrimSpec {
                        specifier: Specifier::Def,
                        prim_type: Some(PrimType::MASK),
                        attrs,
                        references: Vec::new(),
                    },
                    children: Vec::new(),
                },
                index: None,
            })?;
            tx.place_child(&path, Place::Last);
            write_attr(tx, &path, "path", shape)?;
            masks.push(path);
        }
        Ok(AutoTraceOutput {
            layer: target,
            masks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Stage};
    use serde_json::json;

    fn square(x: f64) -> BezierPath {
        BezierPath {
            vertices: vec![[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]],
            in_tangents: vec![[0.0; 2]; 4],
            out_tangents: vec![[0.0; 2]; 4],
            closed: true,
            feather: Vec::new(),
        }
    }

    /// Work area: a mask per outline with a key on every traced frame; on a
    /// new layer, an "Auto-traced" solid at the top of the comp.
    #[test]
    fn traced_frames_become_keyed_difference_masks() {
        let mut reg = CommandRegistry::with_builtins();
        crate::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params)
                .unwrap_or_else(|e| panic!("{id}: {e}"))
                .output
        };
        let comp = run(
            &mut stage,
            "comp.create",
            json!({"width": 100, "height": 100, "fps": 25}),
        );
        let layer = run(
            &mut stage,
            "layer.create",
            json!({"comp": comp["path"], "kind": "solid", "name": "Ink"}),
        );
        let frame = Time::FLICKS_PER_SECOND / 25;
        let frames = json!([
            {"time": Time(0), "paths": [square(0.0), square(50.0)]},
            {"time": Time(frame), "paths": [square(5.0), square(55.0)]},
        ]);
        let out = run(
            &mut stage,
            "mask.auto_trace",
            json!({"layer": layer["path"], "frames": frames}),
        );
        let masks: Vec<PrimPath> = serde_json::from_value(out["masks"].clone()).unwrap();
        assert_eq!(masks.len(), 2);
        let view = stage.prim(&masks[1]).unwrap();
        assert_eq!(query::display_name_of(&stage, &masks[1]), "Mask 2");
        assert_eq!(
            query::static_value(&view, "mode"),
            Some(Value::Enum("difference".into()))
        );
        let keys = query::attr_spec(&stage, &masks[0], "path").unwrap();
        assert_eq!(keys.keyframes.len(), 2);
        // Apply to New Layer: a solid above the source.
        let out = run(
            &mut stage,
            "mask.auto_trace",
            json!({"layer": layer["path"], "frames": [{"time": Time(0), "paths": [square(0.0)]}], "new_layer": true}),
        );
        let solid = PrimPath::new(out["layer"].as_str().unwrap()).unwrap();
        assert_eq!(query::display_name_of(&stage, &solid), "Auto-traced Ink");
        let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
        assert_eq!(query::comp_layers(&stage, &comp)[0], solid);
        // One frame: one key at its time (AE keys the current frame too).
        let mask = &stage.children(&solid.child("masks").unwrap())[0];
        let keys = &query::attr_spec(&stage, mask, "path").unwrap().keyframes;
        assert_eq!(keys.len(), 1);
        assert_eq!(
            keys.values().next().unwrap().value,
            Value::Bezier(square(0.0).into())
        );
    }
}

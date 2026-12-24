//! Data layers in the motion UI (AE's data-driven animation): Animation ▸
//! Keyframe Assistant ▸ Create Keyframes from Data and Layer ▸ Create ▸
//! Create Keyframes from Data run `data.create_keyframes` on the selected
//! Data properties, or on every changing value of the selected data layers.
//! The Data group itself is drawn by the Timeline (`props::data_node`), the
//! file's contents by the Footage panel.

use bae_model::{PrimPath, Stage};
use bae_ui::{ActionHandler, Invocation, PanelContext};
use serde_json::json;

use crate::common;
use crate::menus::WORKSPACE;
use crate::why;

pub(crate) const CREATE_KEYFRAMES: &str = "motion.anim.create_keyframes_from_data";

/// AE 26 zh_CN (`$$$/AE/BEE/DataGroup/Name`, `$$$/AE/BEE/LStr/0941`).
pub(crate) const ZH: &[(&str, &str)] = &[("Data", "数据"), ("Number of Rows", "行数")];

/// The selected layers that are data layers.
pub(crate) fn data_layers(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| bae_motion::data::layer_data(stage, l).is_some())
        .cloned()
        .collect()
}

pub(crate) struct Actions;

impl ActionHandler for Actions {
    fn actions(&self) -> Vec<String> {
        vec![CREATE_KEYFRAMES.to_owned()]
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if inv.id != CREATE_KEYFRAMES {
            return false;
        }
        let session = common::session(cx.resources);
        let (layers, props) = {
            let s = session.lock();
            (s.selected_layers.clone(), s.selected_props.clone())
        };
        // Selected Data properties first (AE keys only those), else every
        // changing value of the selected data layers.
        let properties: Vec<_> = props
            .iter()
            .filter(|(_, a)| a.starts_with("data:") && a != bae_motion::data::ROWS)
            .map(|(p, a)| json!({"path": p, "attr": a}))
            .collect();
        if !properties.is_empty() {
            cx.invoke_with("data.create_keyframes", json!({ "properties": properties }));
            return true;
        }
        let layers = data_layers(cx.stage, &layers);
        if !layers.is_empty() {
            cx.invoke_with("data.create_keyframes", json!({ "layers": layers }));
        } else {
            why::say(cx, CREATE_KEYFRAMES, why::NO_DATA);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Value};

    /// File ▸ Import of a CSV makes a data item; in a comp it is a data layer
    /// whose Timeline Data group is AE's: Number of Rows, Outline ▸ one group
    /// per column, one value per row; the values come from the file.
    #[test]
    fn imported_csv_becomes_a_data_layer_with_aes_data_group() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scores.csv");
        std::fs::write(&file, "Name,Value\nAlpha,10\nBeta,25.5\n").unwrap();
        let probed = crate::import::probe(&[file], &crate::import::ImportDefaults::default());
        assert!(probed.failed.is_empty(), "{:?}", probed.failed);
        let f = &probed.files[0];
        assert_eq!(f.attrs.get("kind"), Some(&Value::Enum("data".into())));
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let comp = reg
            .execute(
                &mut stage,
                &author,
                "comp.create",
                json!({"width": 64, "height": 64, "fps": 30}),
            )
            .unwrap()
            .output["path"]
            .clone();
        let out = reg
            .execute(
                &mut stage,
                &author,
                "item.import",
                json!({"comp": comp, "files": [f]}),
            )
            .unwrap()
            .output;
        let layer = PrimPath::new(out["layers"][0].as_str().unwrap()).unwrap();
        let Some(crate::props::Node::Group {
            label, children, ..
        }) = crate::props::data_node(&stage, &layer)
        else {
            panic!("no Data group");
        };
        assert_eq!(label, "Data");
        let labels: Vec<String> = children
            .iter()
            .map(|n| match n {
                crate::props::Node::Group { label, .. }
                | crate::props::Node::Prop { label, .. } => label.clone(),
            })
            .collect();
        assert_eq!(labels, ["Number of Rows", "Outline"]);
        let v = bae_anim::evaluate_attribute(&stage, &layer, "data:1_1", bae_model::Time::ZERO)
            .unwrap();
        assert_eq!(v, Value::Float(25.5));
        let rows = bae_anim::evaluate_attribute(&stage, &layer, "data:rows", bae_model::Time::ZERO)
            .unwrap();
        assert_eq!(rows, Value::Float(2.0));
    }
}

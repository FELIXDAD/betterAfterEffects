//! New layers of a 3D model whose file has one top node, and models of
//! projects from before that node was the layers'.

use bae_model::{PrimPath, Value};
use serde_json::json;

use super::*;

fn file(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bae-render/tests/models")
        .join(name)
}

#[test]
fn a_new_model_layer_stands_as_in_after_effects() {
    let mut h = Harness::new();
    let comp = h.run("comp.create", json!({"width": 1920, "height": 1080}));
    let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    let probed = crate::import::probe(&[file("parent_uneven.glb")], &Default::default());
    let out = h.run("item.import", json!({"comp": comp, "files": probed.files}));
    let layer = PrimPath::new(out["layers"][0].as_str().unwrap()).unwrap();
    // (Read from AE 26.2.1's layer of the same file.)
    for (attr, want) in [
        ("transform:anchor_point", [0.0, 0.0, 0.0]),
        ("transform:position", [1472.0, 540.0, 0.0]),
        ("transform:scale", [100.0, 200.0, 100.0]),
        ("transform:orientation", [0.0, 0.0, 30.0]),
    ] {
        let got = bae_anim::evaluate_attribute(&h.stage, &layer, attr, Time::ZERO);
        let Ok(Value::Vec3(got)) = got else {
            panic!("{attr}: {got:?}");
        };
        for k in 0..3 {
            assert!((got[k] - want[k]).abs() < 1e-3, "{attr}: {got:?}");
        }
    }
}

/// A model of an older project has the node's transform in it and its layers
/// have not: read again, or replaced, that stays.
#[test]
fn models_of_older_projects_stay_as_they_were() {
    let mut h = Harness::new();
    let probed = crate::import::probe(&[file("parent_even.glb")], &Default::default());
    let mut old = probed.files.clone();
    let new = [
        "model:top_in_layer",
        "model:position",
        "model:scale",
        "model:orientation",
    ];
    for attr in new {
        assert!(old[0].attrs.remove(attr).is_some(), "{attr}");
    }
    let anchor = Value::Vec3([1.0, 2.0, 3.0]);
    old[0].attrs.insert("model:anchor".into(), anchor.clone());
    let out = h.run("item.import", json!({"files": old}));
    let item = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
    h.run(
        "item.reload_files",
        json!({"items": [{"item": item, "file": probed.files[0]}]}),
    );
    let view = h.stage.prim(&item).unwrap();
    for attr in new {
        assert_eq!(view.value(attr), None, "{attr}");
    }
    assert_eq!(view.value("model:anchor"), Some(&anchor));
}

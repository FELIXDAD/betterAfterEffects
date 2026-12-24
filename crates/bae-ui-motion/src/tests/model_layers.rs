//! 3D models with animations: imported, one chosen, played in layer time; and
//! pictures of a model that are not where its file says.

use bae_model::{PrimPath, Time, Value};
use bae_render::{CompEvaluator, LayerContent, model};
use serde_json::json;

use super::*;
use crate::actions::ids;

/// The models of the renderer's tests (made by a script there).
fn file(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bae-render/tests/models")
        .join(name)
}

fn import(h: &mut Harness, file: &std::path::Path) -> (PrimPath, PrimPath) {
    let comp = h.run("comp.create", json!({"width": 640, "height": 480}));
    let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    let probed = crate::import::probe(&[file.to_owned()], &Default::default());
    assert!(probed.failed.is_empty(), "{:?}", probed.failed);
    let out = h.run("item.import", json!({"comp": comp, "files": probed.files}));
    (
        comp,
        PrimPath::new(out["layers"][0].as_str().unwrap()).unwrap(),
    )
}

fn labels(nodes: &[crate::props::Node]) -> Vec<String> {
    (nodes.iter())
        .map(|n| match n {
            crate::props::Node::Group { label, .. } | crate::props::Node::Prop { label, .. } => {
                label.clone()
            }
        })
        .collect()
}

#[test]
fn a_model_plays_the_animation_chosen_in_layer_time() {
    for name in ["skin.fbx", "skin.glb"] {
        let mut h = Harness::new();
        let (comp, layer) = import(&mut h, &file(name));
        let clips = crate::model_layers::clips(&h.stage, &layer);
        assert_eq!(clips, Some(vec!["Bend".to_owned()]), "{name}");
        let groups = labels(&crate::props::layer_tree(&h.stage, &layer));
        assert_eq!(
            groups.last().map(String::as_str),
            Some("Animation Options"),
            "{name}: {groups:?}"
        );
        let playing = |h: &Harness, seconds: f64| {
            let mut evaluator = bae_render::AnimEvaluator::new(None);
            let at = Time::from_seconds(seconds);
            let comp = evaluator.evaluate(&h.stage, &comp, at).unwrap();
            let LayerContent::Model(m) = &comp.layers[0].content else {
                panic!("{name}: not a model");
            };
            m.playing.as_ref().map(|p| (p.seconds, p.repeats))
        };
        assert_eq!(
            playing(&h, 1.0),
            None,
            "{name}: none plays at first, as in AE"
        );
        let set = |h: &mut Harness, attr: &str, kind: &str, value: &str| {
            h.run(
                "attr.set",
                json!({"path": layer, "attr": attr, "value": {"type": kind, "value": value}}),
            );
        };
        // Chosen, the layer is as long as the animation (AE).
        h.run(
            "layer.set_model_clip",
            json!({"layers": [layer], "clip": "Bend"}),
        );
        let end = bae_motion::query::layer_timing(&h.stage, &layer).out_point;
        assert!((end.as_seconds() - 2.0).abs() < 1e-6, "{end}");
        assert_eq!(
            crate::model_layers::playing(&h.stage, &layer).as_deref(),
            Some("Bend")
        );
        // AE's file has its number.
        set(&mut h, "model:clip", "string", "#1");
        assert_eq!(
            crate::model_layers::playing(&h.stage, &layer).as_deref(),
            Some("Bend")
        );
        assert_eq!(playing(&h, 1.0), Some((1.0, false)));
        set(&mut h, "model:after_end", "enum", "loop");
        assert_eq!(playing(&h, 1.0), Some((1.0, true)));
        // Time Remapping maps the length of the animation.
        h.run(
            "layer.time_remap",
            json!({"layers": [layer], "enabled": true}),
        );
        assert_eq!(playing(&h, 1.5), Some((1.5, true)));
        let keys = (h.stage.prim(&layer).unwrap().attr("time_remap").unwrap())
            .keyframes
            .len();
        assert_eq!(keys, 2);
        // Made longer, it stays at its last key.
        let out = json!({"type": "time", "value": Time::from_seconds(4.0)});
        h.run(
            "attr.set",
            json!({"path": layer, "attr": "out_point", "value": out}),
        );
        assert_eq!(playing(&h, 2.5), Some((2.0, true)), "past its last key");
    }
}

#[test]
fn cameras_and_missing_pictures_of_a_model_are_told() {
    let left = |name: &str| model::probe(&file(name), None).unwrap().left_out;
    let said = crate::model_layers::notice("a.fbx", &left("colors_camera_light.fbx")).unwrap();
    assert_eq!(said, "a.fbx — Not imported: 1 camera(s), 1 light(s).");
    let said = crate::model_layers::notice("b.fbx", &left("picture_missing.fbx")).unwrap();
    assert_eq!(said, "b.fbx — Pictures not found: gone.png.");
    assert!(crate::model_layers::notice("c.fbx", &left("box_cm.fbx")).is_none());
}

/// A file that cannot be read does not become an item: the import says why.
#[test]
fn a_broken_model_is_not_imported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.fbx");
    let whole = std::fs::read(file("skin.fbx")).unwrap();
    std::fs::write(&path, &whole[..whole.len() / 3]).unwrap();
    let probed = crate::import::probe(&[path], &Default::default());
    assert!(probed.files.is_empty());
    assert!(
        probed.failed[0].starts_with("broken.fbx — FBX: "),
        "{:?}",
        probed.failed
    );
}

struct Folder(std::path::PathBuf);

impl bae_ui::files::FilePicker for Folder {
    fn open(&self, _: &bae_ui::files::OpenRequest) -> Vec<std::path::PathBuf> {
        Vec::new()
    }

    fn pick_folder(&self, _: &str) -> Option<std::path::PathBuf> {
        Some(self.0.clone())
    }
}

#[test]
fn missing_pictures_of_a_model_are_found_in_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let model_file = dir.path().join("card.fbx");
    std::fs::copy(file("picture_missing.fbx"), &model_file).unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::copy(file("quarters.png"), elsewhere.join("gone.png")).unwrap();
    let mut h = Harness::new();
    let (_, layer) = import(&mut h, &model_file);
    let item = (h.stage.prim(&layer).unwrap().value("source").unwrap())
        .as_prim_ref()
        .unwrap()
        .clone();
    let textures = |h: &Harness| {
        let view = h.stage.prim(&item).unwrap();
        let file = model::ModelFile::of(&view, model_file.clone());
        match model::get_file(&file, true) {
            model::State::Ready(m) => m.textures.len(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(textures(&h), 0);
    h.resources
        .insert(bae_ui::files::SharedFilePicker::new(Folder(elsewhere)));
    h.session().lock().selected_items = vec![item.clone()];
    let mut project = ProjectPanel::default();
    let r = h.action(&mut project, Invocation::new(ids::FIND_MODEL_PICTURES));
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(r);
    assert_eq!(textures(&h), 1);
    // Reloaded, it still knows where they are.
    let probed = crate::import::probe(std::slice::from_ref(&model_file), &Default::default());
    h.run(
        "item.reload_files",
        json!({"items": [{"item": item, "file": probed.files[0]}]}),
    );
    assert_eq!(textures(&h), 1);
    let folder = h
        .stage
        .prim(&item)
        .unwrap()
        .value("model:pictures")
        .cloned();
    assert!(matches!(folder, Some(Value::String(_))));
}

/// An Alembic file plays as soon as it is in a comp; a file of the old kind
/// says what to do.
#[test]
fn alembic_plays_at_once() {
    let mut h = Harness::new();
    let (comp, layer) = import(&mut h, &file("moves.abc"));
    let clips = crate::model_layers::clips(&h.stage, &layer);
    assert_eq!(clips, Some(vec![model::abc::CLIP.to_owned()]));
    // The layer ends with the file, as with a chosen animation.
    let timing = bae_motion::query::layer_timing(&h.stage, &layer);
    assert_eq!(timing.out_point - timing.in_point, Time::from_seconds(1.0));
    let mut evaluator = bae_render::AnimEvaluator::new(None);
    let at = Time::from_seconds(0.5);
    let drawn = evaluator.evaluate(&h.stage, &comp, at).unwrap();
    let LayerContent::Model(m) = &drawn.layers[0].content else {
        panic!("not a model");
    };
    assert_eq!(m.playing.as_ref().map(|p| p.seconds), Some(0.5));
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.abc");
    std::fs::write(&old, b"\x89HDF\r\n\x1a\n and more of the old kind").unwrap();
    let probed = crate::import::probe(&[old], &Default::default());
    assert!(probed.files.is_empty());
    assert!(probed.failed[0].contains("Ogawa"), "{:?}", probed.failed);
}

//! A linked scene must survive edits and a save/load without baking either track.
use bae_anim::{LayerSource, evaluate_comp};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Project, Stage, Time};
use serde_json::{Value as Json, json};

#[test]
fn camera_and_label_sample_the_same_remapped_frame() {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let mut stage = Stage::new();
    let author = AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, params: Json| {
        reg.execute(&mut stage, &author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    };
    let path = |v: Json| PrimPath::new(v["path"].as_str().unwrap()).unwrap();
    let outer = path(run(
        "comp.create",
        json!({"name":"Overlay","width":1920,"height":1080,"fps":30}),
    ));
    let inner = path(run(
        "comp.create",
        json!({"name":"Scene","width":1920,"height":1080,"fps":30}),
    ));
    let mesh = path(run(
        "layer.create_mesh",
        json!({"comp":inner,"name":"Box","shape":"cube"}),
    ));
    let camera = path(run(
        "layer.create",
        json!({"kind":"camera","comp":inner,"name":"Camera","position_3d":[1100,400,-1800],"point_of_interest":[960,540,0]}),
    ));
    let scene = path(run(
        "layer.create",
        json!({"name":"Studio","comp":outer,"kind":"pre_comp","source":inner}),
    ));
    let pin = path(run(
        "scene.place_point",
        json!({"parent":mesh,"position":[55,-20,-100]}),
    ));
    let linked = path(run("scene.link_camera", json!({"scene":scene})));
    let label = path(run(
        "layer.create",
        json!({"comp":outer,"name":"Pin","kind":"solid","size":[18,18],"color":[1.0,0.2,0.1,1.0]}),
    ));
    run(
        "scene.follow_point",
        json!({"scene":scene,"layer":label,"point":pin}),
    );
    // Edit both the subject and the camera after linking.
    run("layer.time_remap", json!({"layers":[scene],"enabled":true}));
    for (layer, attr, source) in [
        (&scene, "time_remap", "time * 0.5 + 0.25"),
        (
            &camera,
            "transform:position",
            "[960 + time * 300, 410, -1800]",
        ),
        (&camera, "camera:zoom", "1800 + time * 100"),
        (&mesh, "transform:rotation_y", "time * 25"),
    ] {
        run(
            "attr.set_expression",
            json!({"path":layer,"attr":attr,"source":source,"enabled":true}),
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Box.bae");
    Project::from_stage(stage).save_as(&file).unwrap();
    let stage = Project::open(&file).unwrap().stage;
    for frame in [0, 3, 10, 23, 45] {
        let t = Time::from_seconds(frame as f64 / 30.);
        let overlay = evaluate_comp(&stage, &outer, t).unwrap();
        assert!(overlay.errors.is_empty(), "{:?}", overlay.errors);
        let LayerSource::Comp { time, .. } = overlay.layer(&scene).unwrap().source else {
            panic!()
        };
        assert!((time.as_seconds() - (t.as_seconds() * 0.5 + 0.25)).abs() < 1e-6);
        let world = evaluate_comp(&stage, &inner, time).unwrap();
        assert!(world.errors.is_empty(), "{:?}", world.errors);
        let src = world.layer(&camera).unwrap().camera.as_ref().unwrap();
        let dst = overlay.layer(&linked).unwrap().camera.as_ref().unwrap();
        assert!(
            src.world_matrix.abs_diff_eq(dst.world_matrix, 1e-5),
            "{src:?} vs {dst:?}"
        );
        assert!((src.zoom - dst.zoom).abs() < 1e-5);
        let pt = world.layer(&pin).unwrap().world_matrix.w_axis.truncate();
        let view = src.world_matrix.inverse().transform_point3(pt);
        let pos = overlay.layer(&label).unwrap().transform.position;
        assert!(
            (pos.x - (960. + view.x * src.zoom / view.z)).abs() < 0.01,
            "{pos:?} vs {view:?}"
        );
        assert!((pos.y - (540. + view.y * src.zoom / view.z)).abs() < 0.01);
    }
}

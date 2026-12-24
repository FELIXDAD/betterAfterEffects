use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, Value};
use serde_json::{Value as Json, json};

/// AE 26.2: the names, places and sizes of the layers made at track points.
#[test]
fn layers_at_track_points_are_ae_s() {
    use bae_motion::camera_track::{Frame, Landmark, Pose, Recording, Sample, Settings, Solution};
    let mut registry = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut registry);
    let author = AuthorId::new("user:tracker").unwrap();
    let mut stage = Stage::new();
    let run = |s: &mut Stage, id, p| registry.execute(s, &author, id, p).unwrap().output;
    let comp = run(
        &mut stage,
        "comp.create",
        json!({"width":1920,"height":1080,"fps":30}),
    )["path"]
        .clone();
    let plate = run(
        &mut stage,
        "layer.create",
        json!({"comp":comp,"kind":"solid"}),
    )["path"]
        .clone();
    let effects = PrimPath::new(plate.as_str().unwrap()).unwrap();
    let effects = effects.child("effects").unwrap();
    let effect = effects.child("tracker").unwrap();
    for (path, kind) in [(&effects, "Scope"), (&effect, "Effect")] {
        run(
            &mut stage,
            "prim.create",
            json!({"path":path,"prim_type":kind}),
        );
    }
    run(
        &mut stage,
        "attr.set",
        json!({"path":effect,"attr":"match_name","value":Value::String("ADBE 3D Tracker".into())}),
    );
    // The camera moves right by a tenth of the points' distance.
    let places = [[-1., -1., 10.], [1., -1., 10.], [0., 2., 10.]];
    let frames = (0..3).map(|i| Frame {
        time: Time(i),
        layer_from_comp: [1., 0., 0., 1., 0., 0.],
        camera: Pose {
            center: [0.5 * i as f64, 0., 0.],
            rotation: [0., 0., 0., 1.],
            zoom: 1500.,
        },
        samples: (0..3).map(|id| Sample { id, pixel: [0.; 2] }).collect(),
    });
    let solution = Solution {
        settings: Settings::read(&stage, &effect),
        size: [1920, 1080],
        frames: frames.collect(),
        points: (0..3)
            .zip(places.map(|world| Landmark { world, error: 0. }))
            .collect(),
        error: 0.,
        method: Default::default(),
        kept: None,
    };
    let record = Recording::prepare(&stage, &effect, &solution).unwrap();
    let record = serde_json::to_value(record).unwrap();
    run(&mut stage, "camera_tracker.record", record);
    let make = |s: &mut Stage, action: &str| -> Vec<Vec<Json>> {
        let made = run(
            s,
            "camera_tracker.attach",
            json!({"effect":effect,"time":0,"points":[0,1,2],"action":action}),
        );
        let made = made["paths"].as_array().unwrap().iter();
        made.map(|path| {
            let path = PrimPath::new(path.as_str().unwrap()).unwrap();
            let prim = s.prim(&path).unwrap();
            let read = |attr: &str| match prim.value(attr) {
                Some(Value::Vec3(v)) => json!(v.map(|v| v.round())),
                Some(Value::String(v)) => json!(v),
                _ => Json::Null,
            };
            ["name", "transform:position", "transform:scale"]
                .map(read)
                .to_vec()
        })
        .collect()
    };
    // The move is one comp height long: a unit is 1080 pixels.
    let center = json!([960., 540., 9300.]);
    let solid = make(&mut stage, "solid");
    assert_eq!(solid[0][0], json!("3D Tracker Camera"));
    let scale = |s: f64| json!([s, s, s]);
    assert_eq!(
        solid[1],
        [json!("Track Solid 1"), center.clone(), scale(100.)]
    );
    let text = make(&mut stage, "text");
    assert_eq!(text, [[json!("Text"), center.clone(), scale(3000.)]]);
    let shadow = make(&mut stage, "shadow");
    assert_eq!(shadow[0], [json!("Shadow Catcher 1"), center, scale(200.)]);
    // Beside the camera by the size of the picture.
    let light = [json!("Light 1"), json!([2880., -540., -1500.]), Json::Null];
    assert_eq!(shadow[1], light);
    let nulls = make(&mut stage, "nulls");
    let first = json!([960. - 1080., 540. - 1080., 9300.]);
    assert_eq!(nulls[0], [json!("Track Null 1"), first, scale(100.)]);
    assert_eq!(nulls[2][0], json!("Track Null 3"));

    // The layer moved, then turned around, since it was analyzed: the camera
    // moves with it.
    let mut camera = |timing: &[(&str, Value)]| {
        for (attr, value) in timing {
            let to = json!({"path":plate,"attr":attr,"value":value});
            run(&mut stage, "attr.set", to);
        }
        let forget =
            json!({"path":effect,"attr":"tracker:camera","value":Value::PrimRef(PrimPath::root())});
        run(&mut stage, "attr.set", forget);
        make(&mut stage, "camera");
        let comp = PrimPath::new(comp.as_str().unwrap()).unwrap();
        let first = &bae_motion::query::comp_layers(&stage, &comp)[0];
        let position = bae_motion::query::attr_spec(&stage, first, "transform:position").unwrap();
        let keys = position.keyframes.iter();
        keys.map(|(t, k)| match k.value {
            Value::Vec3([x, ..]) => (t.0, x.round()),
            _ => panic!("a position"),
        })
        .collect::<Vec<_>>()
    };
    let moved = camera(&[("start_time", Value::Time(Time(100)))]);
    assert_eq!(moved, [(100, 960.), (101, 1500.), (102, 2040.)]);
    let turned = camera(&[("stretch", Value::Float(-100.))]);
    assert_eq!(turned, [(98, 2040.), (99, 1500.), (100, 960.)]);
}

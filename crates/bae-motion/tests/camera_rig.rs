//! Layer > Camera > Create Orbit Null and Layer > Light > Control Light with
//! Camera, as AE 26.2 builds them.

use bae_anim::glam::DVec3;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, Value};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
    comp: PrimPath,
}

impl Fx {
    fn new() -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut f = Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
            comp: PrimPath::new("/x").unwrap(),
        };
        let out = f.run("comp.create", json!({"width": 1920, "height": 1080}));
        f.comp = PrimPath::new(out["path"].as_str().unwrap()).unwrap();
        f
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    fn layer(&mut self, kind: &str, extra: Json) -> PrimPath {
        let mut params = json!({"comp": self.comp, "kind": kind});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let out = self.run("layer.create", params);
        PrimPath::new(out["path"].as_str().unwrap()).unwrap()
    }

    fn v3(&self, layer: &PrimPath, attr: &str) -> DVec3 {
        match bae_anim::evaluate_attribute(&self.stage, layer, attr, Time::ZERO).unwrap() {
            Value::Vec3(v) => DVec3::from_array(v),
            v => panic!("{attr}: {v:?}"),
        }
    }

    /// Where the camera stands and looks at, in comp space.
    fn camera_world(&self, camera: &PrimPath) -> (DVec3, DVec3) {
        let comp = bae_anim::evaluate_comp(&self.stage, &self.comp, Time::ZERO).unwrap();
        let l = comp.layer(camera).unwrap();
        let c = l.camera.as_ref().unwrap();
        let parent = l.parent.map_or(bae_anim::glam::DMat4::IDENTITY, |i| {
            comp.layers[i].world_matrix
        });
        (
            c.world_matrix.w_axis.truncate(),
            parent.transform_point3(c.point_of_interest),
        )
    }

    fn names(&self) -> Vec<String> {
        query::comp_layers(&self.stage, &self.comp)
            .iter()
            .map(|l| query::display_name_of(&self.stage, l))
            .collect()
    }
}

fn close(a: DVec3, b: DVec3) -> bool {
    (a - b).length() < 1e-6
}

/// AE: a 3D null "Camera 1 Orbit Null" just above the camera, at its point of
/// interest; the camera becomes its child with relative position and point of
/// interest, so the view does not change; turning the null orbits the camera.
#[test]
fn orbit_null_parents_the_camera_at_its_point_of_interest() {
    let mut f = Fx::new();
    f.layer("null", json!({}));
    let camera = f.layer(
        "camera",
        json!({"position_3d": [1100.0, 400.0, -1800.0], "point_of_interest": [900.0, 500.0, 100.0]}),
    );
    let before = f.camera_world(&camera);
    let out = f.run(
        "camera.create_orbit_null",
        json!({"cameras": [camera], "time": 0}),
    );
    let orbit = PrimPath::new(out["paths"][0].as_str().unwrap()).unwrap();
    assert_eq!(f.names(), ["Camera 1 Orbit Null", "Camera 1", "Null 1"]);
    assert_eq!(query::layer_kind(&f.stage, &orbit).as_deref(), Some("null"));
    assert!(close(
        f.v3(&orbit, "transform:position"),
        DVec3::new(900.0, 500.0, 100.0)
    ));
    assert!(close(
        f.v3(&camera, "transform:position"),
        DVec3::new(200.0, -100.0, -1900.0)
    ));
    assert!(close(
        f.v3(&camera, "transform:point_of_interest"),
        DVec3::ZERO
    ));
    let after = f.camera_world(&camera);
    assert!(
        close(before.0, after.0) && close(before.1, after.1),
        "{before:?} {after:?}"
    );
    // Turning the null swings the camera around the point of interest.
    f.run(
        "attr.set",
        json!({"path": orbit, "attr": "transform:rotation_y", "value": {"type": "float", "value": 90.0}}),
    );
    let (eye, target) = f.camera_world(&camera);
    assert!(close(target, before.1));
    assert!(((eye - target).length() - (before.0 - before.1).length()).abs() < 1e-6);
    assert!(!close(eye, before.0));
    // One undo step.
    f.stage.undo(&f.author).unwrap();
    f.stage.undo(&f.author).unwrap();
    assert_eq!(f.names(), ["Camera 1", "Null 1"]);
    assert!(close(
        f.v3(&camera, "transform:position"),
        DVec3::new(1100.0, 400.0, -1800.0)
    ));
}

/// AE: "Light 1 Control Camera" above the light at its place; the light is
/// renamed "[  ]<  Light 1" and follows the camera; a spot light's cone angle
/// gives the camera's zoom. Point lights cannot be controlled.
#[test]
fn control_light_with_camera_makes_the_light_follow_a_camera() {
    let mut f = Fx::new();
    let light = f.layer(
        "light",
        json!({"light": {"light_type": "spot", "cone_angle": 60.0},
               "position_3d": [700.0, 300.0, -500.0], "point_of_interest": [960.0, 540.0, 0.0]}),
    );
    let out = f.run(
        "light.control_with_camera",
        json!({"lights": [light], "time": 0}),
    );
    let camera = PrimPath::new(out["paths"][0].as_str().unwrap()).unwrap();
    assert_eq!(f.names(), ["Light 1 Control Camera", "[  ]<  Light 1"]);
    assert!(close(
        f.v3(&camera, "transform:position"),
        DVec3::new(700.0, 300.0, -500.0)
    ));
    let zoom = 960.0 / 30f64.to_radians().tan();
    let comp = bae_anim::evaluate_comp(&f.stage, &f.comp, Time::ZERO).unwrap();
    let cam = comp.layer(&camera).unwrap().camera.as_ref().unwrap();
    assert!((cam.zoom - zoom).abs() < 1e-6, "{}", cam.zoom);
    // Moving the camera moves the light.
    f.run(
        "attr.set",
        json!({"path": camera, "attr": "transform:position", "value": {"type": "vec3", "value": [100.0, 200.0, -900.0]}}),
    );
    f.run(
        "attr.set",
        json!({"path": camera, "attr": "transform:point_of_interest", "value": {"type": "vec3", "value": [300.0, 200.0, 50.0]}}),
    );
    assert!(close(
        f.v3(&light, "transform:position"),
        DVec3::new(100.0, 200.0, -900.0)
    ));
    assert!(close(
        f.v3(&light, "transform:point_of_interest"),
        DVec3::new(300.0, 200.0, 50.0)
    ));
    // Already controlled, or a point light: refused.
    assert!(
        f.reg
            .execute(
                &mut f.stage,
                &f.author,
                "light.control_with_camera",
                json!({"lights": [light]})
            )
            .is_err()
    );
    let point = f.layer("light", json!({"light": {"light_type": "point"}}));
    assert!(!bae_motion::camera_rig::can_control_light(&f.stage, &point));
}

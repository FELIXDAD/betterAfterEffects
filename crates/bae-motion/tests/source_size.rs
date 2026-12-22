//! Effect points and the size they are kept relative to. Numbers are AE
//! 26.2.1's.

use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
    dir: tempfile::TempDir,
}

const ANCHOR: &str = "transform:anchor_point";
/// A point parameter.
const POINT: &str = "param:0001";

impl Fx {
    fn new() -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    fn set(&mut self, prim: &PrimPath, attr: &str, value: Value) {
        self.run(
            "attr.set",
            json!({"path": prim, "attr": attr, "value": value}),
        );
    }

    fn comp(&mut self, (w, h): (u32, u32)) -> PrimPath {
        path(&self.run("comp.create", json!({"width": w, "height": h, "fps": 25}))["path"])
    }

    fn layer(&mut self, comp: &PrimPath, kind: &str, extra: Json) -> PrimPath {
        let mut params = json!({"comp": comp, "kind": kind});
        let extra = extra.as_object().unwrap().clone();
        params.as_object_mut().unwrap().extend(extra);
        path(&self.run("layer.create", params)["path"])
    }

    /// A picture file and what probing it says.
    fn file(&self, name: &str, (w, h): (u32, u32)) -> Json {
        let file = self.dir.path().join(name);
        std::fs::write(&file, name).unwrap();
        json!({"path": file, "attrs": {
            "kind": Value::Enum("footage".into()),
            "width": Value::Int(w.into()),
            "height": Value::Int(h.into()),
        }})
    }

    fn footage(&mut self, name: &str, size: (u32, u32)) -> PrimPath {
        let file = self.file(name, size);
        path(&self.run("item.import", json!({"files": [file]}))["items"][0])
    }

    /// An effect with a point at [60, 50].
    fn point(&mut self, layer: &PrimPath) -> PrimPath {
        let folder = layer.child("effects").unwrap();
        self.run(
            "prim.create",
            json!({"path": folder, "prim_type": "Folder"}),
        );
        let fx = folder.child("point").unwrap();
        self.run("prim.create", json!({"path": fx, "prim_type": "Effect"}));
        self.set(&fx, "match_name", Value::String("ADBE Ramp".into()));
        self.set(&fx, POINT, Value::Vec2([60.0, 50.0]));
        fx
    }

    fn attr(&self, prim: &PrimPath, attr: &str) -> bae_model::AttrSpec {
        query::attr_spec(&self.stage, prim, attr).cloned().unwrap()
    }
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

/// Turning Collapse Transformations on or off keeps effect points at the same
/// place of the image they are in, the comp's or the pre-comp's: AE's numbers
/// change (a 500 × 300 pre-comp in a 1920 × 1080 comp). Continuously
/// Rasterize on vector footage does the same.
#[test]
fn collapsing_a_layer_converts_its_effect_points() {
    let mut fx = Fx::new();
    let comp = fx.comp((1920, 1080));
    let inner = fx.comp((500, 300));
    let picture = fx.footage("picture.png", (500, 300));
    let vector = fx.footage("drawing.ai", (500, 300));
    fx.set(&vector, "kind", Value::Enum("vector".into()));
    let ae = Value::Vec2([230.4, 180.0]);
    for (kind, source, on) in [
        ("pre_comp", inner, ae.clone()),
        ("footage", vector, ae),
        // Pixels are not rasterized again.
        ("footage", picture, Value::Vec2([60.0, 50.0])),
    ] {
        let l = fx.layer(&comp, kind, json!({"source": source}));
        fx.set(&l, ANCHOR, Value::Vec3([40.0, 30.0, 0.0]));
        let point = fx.point(&l);
        for (value, want) in [(true, on), (false, Value::Vec2([60.0, 50.0]))] {
            fx.run(
                "layer.set_attr",
                json!({"layers": [l], "attr": "collapse_transformation", "value": Value::Bool(value)}),
            );
            let got = fx.attr(&point, POINT).value;
            assert_eq!(got, Some(want), "{source}: {value}");
            let anchor = fx.attr(&l, ANCHOR).value;
            assert_eq!(anchor, Some(Value::Vec3([40.0, 30.0, 0.0])));
        }
    }
}

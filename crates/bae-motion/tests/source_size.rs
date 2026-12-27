//! A source's new size and what its layers keep relative to it: anchor
//! points, mask paths and effect points. Every number is AE 26.2.1's, from a
//! source 300 × 200 that becomes 900 × 400.

use bae_model::{AuthorId, CommandRegistry, Keyframe, PrimPath, Stage, Time, Value};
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
const SMALL: (u32, u32) = (300, 200);
const LARGE: (u32, u32) = (900, 400);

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

    /// An effect with a point, still or moving.
    fn point(&mut self, layer: &PrimPath, name: &str, keys: bool) -> PrimPath {
        let folder = layer.child("effects").unwrap();
        if !self.stage.has_prim(&folder) {
            self.run(
                "prim.create",
                json!({"path": folder, "prim_type": "Folder"}),
            );
        }
        let fx = folder.child(name).unwrap();
        self.run("prim.create", json!({"path": fx, "prim_type": "Effect"}));
        self.set(&fx, "match_name", Value::String("ADBE Ramp".into()));
        self.set(&fx, "param:0002", Value::Color([0.5, 0.5, 0.5, 1.0]));
        self.set(&fx, POINT, Value::Vec2([60.0, 50.0]));
        for (t, at) in [(0.0, [60.0, 50.0]), (1.0, [90.0, 100.0])] {
            if keys {
                let mut key = Keyframe::linear(Value::Vec2(at));
                key.spatial_out = Some([10.0, 20.0, 0.0]);
                self.run(
                    "key.set",
                    json!({"path": fx, "attr": POINT, "time": Time::from_seconds(t).flicks(), "keyframe": key}),
                );
            }
        }
        fx
    }

    /// Gives `layer` an anchor point off its centre, a mask and effect points.
    fn dress(&mut self, layer: &PrimPath) {
        self.set(layer, ANCHOR, Value::Vec3([40.0, 30.0, 20.0]));
        let mut path = bae_model::BezierPath {
            vertices: vec![[30.0, 20.0], [150.0, 20.0], [150.0, 100.0]],
            in_tangents: vec![[0.0; 2]; 3],
            out_tangents: vec![[0.0; 2]; 3],
            closed: true,
            feather: Vec::new(),
        };
        path.in_tangents[1] = [-10.0, -5.0];
        self.run(
            "mask.create",
            json!({"layer": layer, "kind": "path", "path": path}),
        );
        self.point(layer, "still", false);
        self.point(layer, "moving", true);
    }

    fn attr(&self, prim: &PrimPath, attr: &str) -> bae_model::AttrSpec {
        query::attr_spec(&self.stage, prim, attr).cloned().unwrap()
    }

    /// `layer` has what [`Fx::dress`] gave it at the larger size.
    #[track_caller]
    fn scaled(&self, layer: &PrimPath, what: &str) {
        let anchor = self.attr(layer, ANCHOR).value;
        assert_eq!(anchor, Some(Value::Vec3([120.0, 60.0, 40.0])), "{what}");
        let masks = self.stage.children(&layer.child("masks").unwrap());
        let Some(Value::Bezier(path)) = self.attr(&masks[0], "path").value else {
            panic!("{what}: no path")
        };
        let ae = [[90.0, 40.0], [450.0, 40.0], [450.0, 200.0]];
        assert_eq!(path.vertices, ae, "{what}");
        assert_eq!(path.in_tangents[1], [-30.0, -10.0], "{what}");
        let effects = layer.child("effects").unwrap();
        let still = self.attr(&effects.child("still").unwrap(), POINT).value;
        assert_eq!(still, Some(Value::Vec2([180.0, 100.0])), "{what}");
        let moving = self.attr(&effects.child("moving").unwrap(), POINT);
        let keys: Vec<_> = moving.keyframes.values().collect();
        assert_eq!(keys[0].value, Value::Vec2([180.0, 100.0]), "{what}");
        assert_eq!(keys[1].value, Value::Vec2([270.0, 200.0]), "{what}");
        assert_eq!(keys[0].spatial_out, Some([30.0, 40.0, 0.0]), "{what}");
    }
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

/// Every way a layer's source gets another size.
#[test]
fn layers_follow_the_size_of_their_source() {
    let mut fx = Fx::new();
    let comp = fx.comp((1000, 600));
    let (w, h) = LARGE;

    let item = fx.footage("small.png", SMALL);
    let l = fx.layer(&comp, "footage", json!({"source": item}));
    fx.dress(&l);
    // Also a locked layer (AE changes the source, not the layer).
    fx.set(&l, "locked", Value::Bool(true));
    let large = fx.file("large.png", LARGE);
    fx.run("item.replace_file", json!({"item": item, "file": large}));
    fx.scaled(&l, "replaced file");
    let undone = fx.stage.undo(&fx.author);
    assert!(undone.is_some());
    let anchor = fx.attr(&l, ANCHOR).value;
    assert_eq!(
        anchor,
        Some(Value::Vec3([40.0, 30.0, 20.0])),
        "one undo step"
    );

    let small = fx.footage("small2.png", SMALL);
    let large = fx.footage("large2.png", LARGE);
    let l = fx.layer(&comp, "footage", json!({"source": small}));
    fx.dress(&l);
    fx.run(
        "layer.replace_source",
        json!({"layers": [l], "source": large}),
    );
    fx.scaled(&l, "replaced source");

    let inner = fx.comp(SMALL);
    let l = fx.layer(&comp, "pre_comp", json!({"source": inner}));
    fx.dress(&l);
    fx.run(
        "comp.set_settings",
        json!({"comp": inner, "width": w, "height": h}),
    );
    fx.scaled(&l, "resized comp");

    let l = fx.layer(&comp, "solid", json!({"size": SMALL}));
    fx.dress(&l);
    fx.run(
        "solid.set_settings",
        json!({"target": l, "width": w, "height": h}),
    );
    fx.scaled(&l, "resized solid");
}

/// Effect points in the comp's pixels follow the comp's size: those of text and
/// shape layers, whose anchor points stay, and of a collapsed pre-comp, whose
/// anchor point follows its source.
#[test]
fn effect_points_in_comp_space_follow_the_comp() {
    let mut fx = Fx::new();
    let comp = fx.comp(SMALL);
    let shape = fx.layer(&comp, "shape", json!({}));
    fx.set(&shape, ANCHOR, Value::Vec3([10.0, 20.0, 0.0]));
    let point = fx.point(&shape, "still", false);
    fx.run(
        "comp.set_settings",
        json!({"comp": comp, "width": 600, "height": 600}),
    );
    assert_eq!(
        fx.attr(&point, POINT).value,
        Some(Value::Vec2([120.0, 150.0]))
    );
    let anchor = fx.attr(&shape, ANCHOR).value;
    assert_eq!(anchor, Some(Value::Vec3([10.0, 20.0, 0.0])));

    let inner = fx.comp(SMALL);
    let pre = fx.layer(&comp, "pre_comp", json!({"source": inner}));
    fx.set(&pre, "collapse_transformation", Value::Bool(true));
    fx.set(&pre, ANCHOR, Value::Vec3([40.0, 30.0, 0.0]));
    let point = fx.point(&pre, "still", false);
    let (w, h) = LARGE;
    fx.run(
        "comp.set_settings",
        json!({"comp": inner, "width": w, "height": h}),
    );
    let anchor = fx.attr(&pre, ANCHOR).value;
    assert_eq!(anchor, Some(Value::Vec3([120.0, 60.0, 0.0])));
    assert_eq!(
        fx.attr(&point, POINT).value,
        Some(Value::Vec2([60.0, 50.0]))
    );
    fx.run(
        "comp.set_settings",
        json!({"comp": comp, "width": 1200, "height": 300}),
    );
    let anchor = fx.attr(&pre, ANCHOR).value;
    assert_eq!(anchor, Some(Value::Vec3([120.0, 60.0, 0.0])));
    assert_eq!(
        fx.attr(&point, POINT).value,
        Some(Value::Vec2([120.0, 25.0]))
    );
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
        let point = fx.point(&l, "still", false);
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

/// A drawing of the project, one of its artboards or layers: a still as large as the artboard.
#[test]
fn a_layer_of_a_drawing_is_as_large_as_its_artboard() {
    use bae_model::{Op, PrimType};
    let mut fx = Fx::new();
    let p = |at: &str| PrimPath::new(at).unwrap();
    let kinds = [
        ("/drawings", PrimType::FOLDER),
        ("/drawings/logo", PrimType::DRAWING),
        ("/drawings/logo/artboards", PrimType::FOLDER),
        ("/drawings/logo/artboards/page", PrimType::ARTBOARD),
        ("/drawings/logo/layers", PrimType::FOLDER),
        ("/drawings/logo/layers/ink", PrimType::ART_LAYER),
    ];
    let mut ops: Vec<Op> = kinds
        .into_iter()
        .map(|(path, kind)| Op::CreatePrim {
            path: p(path),
            specifier: Default::default(),
            prim_type: Some(kind),
            index: None,
        })
        .collect();
    for (path, attr, value) in [
        ("/drawings/logo", "name", Value::String("Logo".into())),
        (
            "/drawings/logo/artboards/page",
            "size",
            Value::Vec2([300.0, 200.0]),
        ),
        (
            "/drawings/logo/layers/ink",
            "name",
            Value::String("Ink".into()),
        ),
    ] {
        ops.push(Op::SetValue {
            path: p(path),
            attr: attr.into(),
            value: Some(value),
        });
    }
    let author = fx.author.clone();
    fx.stage
        .transact::<_, bae_model::ModelError>(&author, "Draw", |tx| {
            ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
        })
        .unwrap();
    let comp = fx.comp(LARGE);
    let drawing = json!({"source": "/drawings/logo"});
    let layer = fx.layer(&comp, "footage", drawing);
    let of = |fx: &Fx, attr: &str| fx.stage.prim(&layer).unwrap().value(attr).cloned();
    let anchor = of(&fx, ANCHOR);
    let at = |v: Option<Value>| match v {
        Some(Value::Vec3([x, y, _])) => [x, y],
        Some(Value::Vec2(v)) => v,
        other => panic!("{other:?}"),
    };
    assert_eq!(at(anchor), [150.0, 100.0]);
    assert_eq!(of(&fx, "name"), Some(Value::String("Logo".into())));
    let ink = json!({"layers": [layer], "source": "/drawings/logo/layers/ink"});
    fx.run("layer.replace_source", ink);
    let source = Value::PrimRef(p("/drawings/logo/layers/ink"));
    assert_eq!(of(&fx, "source"), Some(source));
    assert_eq!(of(&fx, "name"), Some(Value::String("Ink".into())));
}

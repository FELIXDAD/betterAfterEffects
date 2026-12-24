//! The layer switches as After Effects 26.2.1 has them: what one takes with it, what refuses it.

use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, Value};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

impl Fx {
    fn new() -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
        }
    }

    fn try_run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .map(|o| o.output)
            .map_err(|e| e.to_string())
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.try_run(id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    fn comp(&mut self) -> PrimPath {
        path(
            &self.run(
                "comp.create",
                json!({"width": 100, "height": 100, "fps": 25}),
            )["path"],
        )
    }

    fn layer(&mut self, comp: &PrimPath, kind: &str, source: Option<&PrimPath>) -> PrimPath {
        let params = json!({"comp": comp, "kind": kind, "source": source});
        path(&self.run("layer.create", params)["path"])
    }

    /// Footage with sound, and with a picture if `video`.
    fn sound(&mut self, video: bool) -> PrimPath {
        let attrs = json!({"kind": Value::Enum("footage".into()), "has_audio": Value::Bool(true),
            "has_video": Value::Bool(video), "width": Value::Int(10), "height": Value::Int(10),
            "duration": Value::Time(Time::from_seconds(1.0))});
        let file =
            json!({"path": concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"), "attrs": attrs});
        path(&self.run("item.import", json!({"files": [file]}))["items"][0])
    }

    fn try_set(&mut self, layers: &[&PrimPath], attr: &str, value: Value) -> Result<Json, String> {
        self.try_run(
            "layer.set_attr",
            json!({"layers": layers, "attr": attr, "value": value}),
        )
    }

    fn set(&mut self, layer: &PrimPath, attr: &str, on: bool) {
        self.try_set(&[layer], attr, Value::Bool(on)).unwrap();
    }

    fn value(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        query::static_value(&self.stage.prim(path).unwrap(), attr)
    }

    fn on(&self, path: &PrimPath, attr: &str) -> bool {
        self.value(path, attr) == Some(Value::Bool(true))
    }
}

/// Nothing hides a layer from the person who just made it.
#[test]
fn a_new_layer_joins_the_solo_of_its_kind() {
    let kinds = ["solid", "null", "text", "camera", "light", "audio"];
    for soloed in [None, Some(0), Some(1), Some(3), Some(4), Some(5)] {
        let mut fx = Fx::new();
        let (comp, tone) = (fx.comp(), fx.sound(false));
        let source = |kind: &str| (kind == "audio").then_some(&tone);
        if let Some(i) = soloed {
            let first = fx.layer(&comp, kinds[i], source(kinds[i]));
            fx.set(&first, "solo", true);
        }
        let group = |i: usize| i.max(2);
        for (i, kind) in kinds.into_iter().enumerate() {
            let layer = fx.layer(&comp, kind, source(kind));
            let joins = soloed.is_some_and(|s| group(s) == group(i));
            assert_eq!(
                fx.on(&layer, "solo"),
                joins,
                "{kind} with {soloed:?} soloed"
            );
            fx.run("layer.delete", json!({"layers": [layer]}));
        }
    }
}

#[test]
fn copies_and_pre_comps_with_a_solo_about() {
    let mut fx = Fx::new();
    let (comp, other) = (fx.comp(), fx.comp());
    let [a, b, c] = [0; 3].map(|_| fx.layer(&comp, "solid", None));
    fx.set(&a, "solo", true);
    let copy = fx.run("layer.duplicate", json!({"layers": [b]}));
    assert!(!fx.on(&path(&copy["paths"][0]), "solo"), "as the original");
    // Into a comp with a soloed layer.
    let there = fx.layer(&other, "solid", None);
    fx.set(&there, "solo", true);
    let copied = bae_motion::copy_layers(&fx.stage, std::slice::from_ref(&b), Time::ZERO);
    let pasted = fx.run("layer.paste", json!({"layers": copied, "comp": other}));
    assert!(fx.on(&path(&pasted["paths"][0]), "solo"));
    // The pre-comp layer is soloed, whichever layers go in, and they keep theirs.
    let made = fx.run("layer.precompose", json!({"layers": [b, c]}));
    assert!(fx.on(&path(&made["layer"]), "solo"));
    let inside = query::comp_layers(&fx.stage, &path(&made["comp"]));
    assert!(inside.iter().all(|l| !fx.on(l, "solo")));
    fx.set(&path(&made["layer"]), "solo", false);
    let made = fx.run("layer.precompose", json!({"layers": [a]}));
    assert!(fx.on(&path(&made["layer"]), "solo"));
    let inside = query::comp_layers(&fx.stage, &path(&made["comp"]));
    assert!(fx.on(&inside[0], "solo"));
}

#[test]
fn a_layer_with_nothing_on_has_no_solo() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let (solid, matte) = (
        fx.layer(&comp, "solid", None),
        fx.layer(&comp, "solid", None),
    );
    fx.set(&solid, "solo", true);
    let before = fx.stage.revision();
    fx.set(&solid, "enabled", false);
    assert!(!fx.on(&solid, "solo"));
    // One step takes both back.
    fx.stage.undo(&fx.author.clone()).unwrap();
    assert!(
        fx.on(&solid, "solo") && fx.on(&solid, "enabled"),
        "{before}"
    );
    fx.set(&solid, "enabled", false);
    fx.set(&solid, "enabled", true);
    assert!(!fx.on(&solid, "solo"), "it does not come back");
    fx.set(&matte, "enabled", false);
    for run in ["layer.set_attr", "layer.solo_only"] {
        let params = match run {
            "layer.solo_only" => json!({"layer": matte}),
            _ => json!({"layers": [matte], "attr": "solo", "value": Value::Bool(true)}),
        };
        assert!(fx.try_run(run, params).is_err(), "{run}");
    }
    // Down a column those that can are.
    fx.try_set(&[&solid, &matte], "solo", Value::Bool(true))
        .unwrap();
    assert!(fx.on(&solid, "solo") && !fx.on(&matte, "solo"));
    // A track matte's eye goes off, its solo with it.
    fx.set(&matte, "enabled", true);
    fx.set(&matte, "solo", true);
    fx.run(
        "layer.set_track_matte",
        json!({"layers": [solid], "matte": "alpha", "source": matte}),
    );
    assert!(!fx.on(&matte, "enabled") && !fx.on(&matte, "solo"));

    // With a picture and a sound it stays while one of them is on.
    let film = fx.sound(true);
    let film = fx.layer(&comp, "footage", Some(&film));
    fx.set(&film, "solo", true);
    fx.set(&film, "enabled", false);
    assert!(fx.on(&film, "solo"));
    fx.set(&film, "audio_enabled", false);
    assert!(!fx.on(&film, "solo"));
}

#[test]
fn the_quality_of_a_pre_comp_layer_goes_inside_with_the_preference_on() {
    let mut fx = Fx::new();
    let [outer, middle, inner] = [0; 3].map(|_| fx.comp());
    let p = fx.layer(&outer, "pre_comp", Some(&middle));
    let q = fx.layer(&middle, "pre_comp", Some(&inner));
    let (deep, light) = (
        fx.layer(&inner, "solid", None),
        fx.layer(&inner, "light", None),
    );
    fx.set(&deep, "locked", true);
    fx.try_set(&[&deep], "sampling", Value::Enum("bicubic".into()))
        .unwrap();
    let quality = |fx: &Fx, l: &PrimPath| {
        let v = fx.value(l, "quality").unwrap();
        v.as_str().unwrap().to_owned()
    };
    for (nested, inside) in [(false, "best"), (true, "draft")] {
        fx.run(
            "layer.set_attr",
            json!({"layers": [p], "attr": "quality", "value": Value::Enum("draft".into()),
                "nested": nested}),
        );
        assert_eq!(
            [&p, &q, &deep].map(|l| quality(&fx, l)),
            ["draft", inside, inside]
        );
        assert!(fx.stage.prim(&light).unwrap().value("quality").is_none());
        fx.stage.undo(&fx.author.clone()).unwrap();
        assert_eq!([&p, &q, &deep].map(|l| quality(&fx, l)), ["best"; 3]);
    }
    // The other switches stay the layer's own, and the sampling a click brings.
    for attr in ["effects_enabled", "motion_blur"] {
        fx.run(
            "layer.set_attr",
            json!({"layers": [p], "attr": attr, "value": Value::Bool(attr == "motion_blur"),
                "nested": true}),
        );
        assert_ne!(fx.value(&p, attr), fx.value(&q, attr), "{attr}");
    }
    fx.run(
        "layer.set_attr",
        json!({"layers": [p], "attr": "quality", "value": Value::Enum("best".into()),
            "sampling": "bilinear", "nested": true}),
    );
    assert_eq!(
        fx.value(&deep, "sampling"),
        Some(Value::Enum("bicubic".into()))
    );
}

#[test]
fn the_comp_switch_follows_the_layers() {
    let mut fx = Fx::new();
    let [outer, inner] = [0; 2].map(|_| fx.comp());
    let p = fx.layer(&outer, "pre_comp", Some(&inner));
    let s = fx.layer(&outer, "solid", None);
    let comps = |fx: &Fx, attr: &str| [&outer, &inner].map(|c| fx.on(c, attr));
    for (attr, on, off) in [
        ("motion_blur", Value::Bool(true), Value::Bool(false)),
        (
            "frame_blending",
            Value::Enum("frame_mix".into()),
            Value::Enum("off".into()),
        ),
    ] {
        let click = |fx: &mut Fx, layer: &PrimPath, value: &Value, comp: bool, nested: bool| {
            fx.run(
                "layer.set_attr",
                json!({"layers": [layer], "attr": attr, "value": value,
                    "enable_comp_switch": comp, "nested": nested}),
            );
            comps(fx, attr)
        };
        assert_eq!(click(&mut fx, &s, &on, false, true), [false; 2], "{attr}");
        assert_eq!(click(&mut fx, &s, &off, false, true), [false; 2], "{attr}");
        assert_eq!(click(&mut fx, &s, &on, true, true), [true; 2], "{attr}");
        assert_eq!(click(&mut fx, &p, &on, true, true), [true; 2], "{attr}");
        assert_eq!(click(&mut fx, &s, &off, true, true), [true; 2], "{attr}");
        // With the comp's switched off by hand, one of them says nothing.
        assert_eq!(click(&mut fx, &s, &on, true, true), [true; 2], "{attr}");
        fx.run(
            "comp.set_switch",
            json!({"comp": outer, "switch": attr, "on": false, "nested": true}),
        );
        assert_eq!(click(&mut fx, &s, &off, true, true), [false; 2], "{attr}");
        assert_eq!(click(&mut fx, &p, &on, true, true), [true; 2], "{attr}");
        // The last one.
        assert_eq!(click(&mut fx, &p, &off, true, true), [false; 2], "{attr}");
        assert_eq!(
            click(&mut fx, &p, &on, true, false),
            [true, false],
            "{attr}"
        );
        assert_eq!(click(&mut fx, &p, &off, true, false), [false; 2], "{attr}");
    }
}

/// What says how it is drawn still changes; what makes the layer does not.
#[test]
fn a_locked_layers_switches() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.layer(&comp, "solid", None);
    fx.set(&layer, "locked", true);
    for (attr, value) in [
        ("enabled", Value::Bool(true)),
        ("solo", Value::Bool(true)),
        ("shy", Value::Bool(true)),
        ("quality", Value::Enum("draft".into())),
        ("effects_enabled", Value::Bool(false)),
        ("motion_blur", Value::Bool(true)),
        ("label", Value::Int(3)),
    ] {
        fx.try_set(&[&layer], attr, value.clone())
            .unwrap_or_else(|e| panic!("{attr}: {e}"));
        assert_eq!(fx.value(&layer, attr), Some(value), "{attr}");
    }
    for attr in [
        "adjustment_layer",
        "three_d",
        "collapse_transformation",
        "guide",
        "preserve_transparency",
    ] {
        let refused = fx.try_set(&[&layer], attr, Value::Bool(true));
        assert!(refused.unwrap_err().contains("locked"), "{attr}");
    }
}

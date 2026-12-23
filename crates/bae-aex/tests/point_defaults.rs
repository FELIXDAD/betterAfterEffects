//! AE plug-ins give point defaults in percent of the layer size
//! (`PF_ADD_POINT`). A new instance of their effect starts with its points at
//! that fraction of the layer it is added to, in layer pixels (as AE places
//! them), and the plug-in gets them in its downsampled pixels.

use std::sync::Arc;

use bae_aex_host::caps::EffectCaps;
use bae_aex_host::model::effect_def;
use bae_aex_host::params::{
    DiskId, ParamDescriptor, ParamFlags, ParamKind, ParamName, ParamUiFlags, ParamValue,
};
use bae_aex_host::pipl::{
    CodeArch, DescriptorSource, EffectVersion, EntryPoint, MatchName, PluginDescriptor, PluginKind,
    RawOutFlags, SpecVersion, VersionStage,
};
use bae_app::{Owner, Registry};
use bae_model::{AuthorId, CommandRegistry, EffectDef, PrimPath, Stage, Value};
use bae_motion::query;
use serde_json::json;

const MATCH_NAME: &str = "VENDOR Point Test";

fn param(index: u32, kind: ParamKind) -> ParamDescriptor {
    ParamDescriptor {
        index,
        disk_id: DiskId(index + 1),
        former_id: None,
        name: ParamName::new(format!("Point {index}")).unwrap(),
        kind,
        flags: ParamFlags::default(),
        ui: ParamUiFlags::default(),
        custom_ui_size: None,
    }
}

/// Center (50 %, 50 %), a point at (25 %, 75 %) and a 3D point.
fn params() -> Vec<ParamDescriptor> {
    vec![
        param(
            1,
            ParamKind::Point {
                default_percent: (50.0, 50.0),
                restrict_bounds: false,
            },
        ),
        param(
            2,
            ParamKind::Point {
                default_percent: (25.0, 75.0),
                restrict_bounds: false,
            },
        ),
        param(
            3,
            ParamKind::Point3D {
                default: [50.0, 50.0, 10.0],
            },
        ),
    ]
}

fn definition() -> EffectDef {
    let desc = PluginDescriptor {
        kind: PluginKind::Effect,
        name: "Point Test".into(),
        category: "Vendor".into(),
        match_name: MatchName::new(MATCH_NAME).unwrap(),
        version: EffectVersion {
            major: 1,
            minor: 0,
            bug: 0,
            stage: VersionStage::Release,
            build: 1,
        },
        spec_version: SpecVersion {
            major: 13,
            minor: 28,
        },
        entry_points: vec![EntryPoint {
            arch: CodeArch::MacArm64,
            symbol: "EffectMain".into(),
        }],
        declared_flags: RawOutFlags::default(),
        support_url: None,
        search_keywords_json: None,
        description: None,
        source: DescriptorSource::Pipl,
    };
    effect_def(&desc, &EffectCaps::default(), &params())
        .unwrap()
        .def
}

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
    comp: PrimPath,
}

impl Fx {
    fn new() -> Fx {
        let defs = Arc::new(Registry::<EffectDef>::default());
        let id = bae_render::effect::registry_id(MATCH_NAME).into_owned();
        defs.replace(Owner::plugin("test"), id.as_str(), Arc::new(definition()))
            .unwrap();
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        bae_motion::effect::register_effect_commands(&mut reg, defs);
        let mut fx = Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
            comp: PrimPath::root(),
        };
        let comp = fx.run("comp.create", json!({"width": 1920, "height": 1080}));
        fx.comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
        fx
    }

    fn run(&mut self, id: &str, params: serde_json::Value) -> serde_json::Value {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    fn layer(&mut self, params: serde_json::Value) -> PrimPath {
        let mut p = params;
        p["comp"] = json!(self.comp);
        let out = self.run("layer.create", p);
        PrimPath::new(out["path"].as_str().unwrap()).unwrap()
    }

    /// The effect added to `layer`: its points as stored.
    fn add(&mut self, layer: &PrimPath) -> (PrimPath, [Value; 3]) {
        let out = self.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": MATCH_NAME}),
        );
        let effect = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
        (effect.clone(), self.points(&effect))
    }

    fn points(&self, effect: &PrimPath) -> [Value; 3] {
        let prim = self.stage.prim(effect).unwrap();
        [2, 3, 4].map(|id| {
            query::static_value(&prim, &bae_model::effect::param_attr(id))
                .unwrap_or_else(|| panic!("no value for param {id}"))
        })
    }
}

/// A 1000 × 500 solid in a 1920 × 1080 comp: its center, not the comp's.
#[test]
fn points_start_at_their_fraction_of_the_layer() {
    let mut fx = Fx::new();
    let solid = fx.layer(json!({"kind": "solid", "size": [1000, 500]}));
    let (effect, [center, other, three_d]) = fx.add(&solid);
    assert_eq!(center, Value::Vec2([500.0, 250.0]));
    assert_eq!(other, Value::Vec2([250.0, 375.0]));
    // A 3D point's z is a fraction of the height (AE 26.2.1).
    assert_eq!(three_d, Value::Vec3([500.0, 250.0, 50.0]));
    // Reset Effect puts them back there.
    fx.run(
        "attr.set",
        json!({"path": effect, "attr": "param:0002", "value": {"type": "vec2", "value": [1.0, 2.0]}}),
    );
    fx.run("effect.reset", json!({"effects": [effect]}));
    assert_eq!(fx.points(&effect)[0], Value::Vec2([500.0, 250.0]));
}

/// The layer's scale and pixel aspect do not move them: points are in the
/// layer's own pixels. A layer without a source (text) is comp-sized.
#[test]
fn layer_scale_pixel_aspect_and_sourceless_layers() {
    let mut fx = Fx::new();
    let scaled = fx.layer(json!({"kind": "solid", "size": [1000, 500]}));
    fx.run(
        "attr.set",
        json!({"path": scaled, "attr": "transform:scale", "value": {"type": "vec3", "value": [50.0, 50.0, 100.0]}}),
    );
    assert_eq!(fx.add(&scaled).1[0], Value::Vec2([500.0, 250.0]));
    let wide = fx.layer(json!({"kind": "solid", "size": [1000, 500], "pixel_aspect": 2.0}));
    assert_eq!(fx.add(&wide).1[0], Value::Vec2([500.0, 250.0]));
    let text = fx.layer(json!({"kind": "text", "text": "Hi"}));
    assert_eq!(fx.add(&text).1[0], Value::Vec2([960.0, 540.0]));
}

/// The plug-in gets the stored point in its downsampled pixels: halved at
/// half resolution, quartered at quarter resolution (AE's downsample).
#[test]
fn the_plugin_gets_points_at_the_render_resolution() {
    let mut fx = Fx::new();
    let solid = fx.layer(json!({"kind": "solid", "size": [1000, 500]}));
    let (_, [center, ..]) = fx.add(&solid);
    let kind = &params()[0].kind;
    for (s, want) in [
        (1.0, [500.0, 250.0]),
        (2.0, [250.0, 125.0]),
        (4.0, [125.0, 62.5]),
    ] {
        assert_eq!(
            ParamValue::of(kind, &center, s),
            Some(ParamValue::Point(want))
        );
    }
}

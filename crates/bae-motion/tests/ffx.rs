//! Animation presets After Effects saved (`bae-interop-ae/tests/ffx`), applied:
//! what a layer gets is what AE 26.2.1 gives it from the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bae_model::effect::{EffectParamDef, ParamKind};
use bae_model::{
    AttrSpec, AuthorId, CommandRegistry, EffectDef, PrimPath, PrimTree, Stage, Time, Value,
};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
    comp: PrimPath,
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// Some effects as the app defines them.
fn definitions() -> Vec<EffectDef> {
    let param = |id, kind, default| EffectParamDef {
        id,
        name: format!("Parameter {id}"),
        match_name: None,
        kind,
        default: Some(default),
        flags: Default::default(),
    };
    let def = |match_name: &str, name: &str, params| EffectDef {
        match_name: match_name.into(),
        name: name.into(),
        category: String::new(),
        plugin: None,
        params,
        thread_safe: true,
        gpu: false,
    };
    let number = || param(1, ParamKind::Angle, Value::Float(0.0));
    let options = ["Both", "Horizontal", "Vertical"]
        .map(String::from)
        .to_vec();
    let on = param(1, ParamKind::Checkbox, Value::Bool(false));
    let blur = vec![
        number(),
        param(2, ParamKind::Popup { options }, Value::Int(1)),
        param(3, ParamKind::Checkbox, Value::Bool(false)),
    ];
    vec![
        def("ADBE Slider Control", "Slider Control", vec![number()]),
        def("ADBE Gaussian Blur 2", "Gaussian Blur", blur),
        def("ADBE Paint", "Paint", vec![on]),
    ]
}

impl Fx {
    fn new() -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let defs = Arc::new(bae_app::Registry::<EffectDef>::new());
        for (i, def) in definitions().into_iter().enumerate() {
            let owner = bae_app::Owner::plugin("test");
            defs.register(owner, format!("effect-{i}"), def).unwrap();
        }
        bae_motion::effect::register_effect_commands(&mut reg, defs);
        let mut fx = Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
            comp: p("/"),
        };
        let out = fx.run(
            "comp.create",
            json!({"width": 1920, "height": 1080, "fps": 25}),
        );
        fx.comp = p(out["path"].as_str().unwrap());
        fx
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let out = self.reg.execute(&mut self.stage, &self.author, id, params);
        out.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn layer(&mut self, kind: &str, extra: Json) -> PrimPath {
        let mut params = json!({"comp": self.comp, "kind": kind});
        if let Json::Object(m) = extra {
            params.as_object_mut().unwrap().extend(m);
        }
        p(self.run("layer.create", params)["path"].as_str().unwrap())
    }

    /// A 640 × 480 solid.
    fn solid(&mut self) -> PrimPath {
        self.layer("solid", json!({"size": [640, 480]}))
    }

    /// Applies the preset `name` to `layers` with the playhead at 2 s.
    fn apply(&mut self, name: &str, layers: &[&PrimPath]) -> Json {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../bae-interop-ae/tests/ffx");
        let bytes = std::fs::read(format!("{folder}/{name}.ffx")).unwrap();
        self.apply_bytes(name, &bytes, layers)
    }

    fn apply_bytes(&mut self, name: &str, bytes: &[u8], layers: &[&PrimPath]) -> Json {
        let defs = |m: &str| {
            let mut all = definitions().into_iter();
            all.find(|d| d.match_name == m).map(Arc::new)
        };
        let preset = bae_motion::preset::read_preset(bytes, &defs).unwrap();
        assert!(preset.skipped.is_empty(), "{name}: {:?}", preset.skipped);
        let mut params = serde_json::to_value(&preset).unwrap();
        params["layers"] = json!(layers);
        params["time"] = json!(Time::from_seconds(2.0));
        if layers.is_empty() {
            params["new_layer"] = json!({"comp": self.comp});
        }
        self.run("effect.apply_preset", params)
    }

    fn value(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        query::static_value(&self.stage.prim(path)?, attr)
    }

    /// Key times in seconds and what they hold.
    fn keys(&self, path: &PrimPath, attr: &str) -> Vec<(f64, Value)> {
        let spec = query::attr_spec(&self.stage, path, attr);
        let keys = spec.into_iter().flat_map(|s| &s.keyframes);
        keys.map(|(t, k)| (t.as_seconds(), k.value.clone()))
            .collect()
    }

    fn expression(&self, path: &PrimPath, attr: &str) -> Option<String> {
        let spec = query::attr_spec(&self.stage, path, attr)?;
        Some(spec.expression.as_ref()?.source.clone())
    }

    /// The names of what is in the layer's `folder`, in order.
    fn names(&self, layer: &PrimPath, folder: &str) -> Vec<String> {
        let all = self.stage.children(&layer.child(folder).unwrap());
        let name = |c| query::display_name_of(&self.stage, c);
        all.iter().map(name).collect()
    }
}

/// The anchor point is in the file as a part of the layer's size, and comes in
/// the pixels it had there, on a layer of any size.
#[test]
fn an_anchor_point_comes_in_pixels_and_with_its_group_in_the_picture() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    fx.apply("transform", &[&solid]);
    // The middle of 1920 × 1080 is the middle of 640 × 480.
    let anchor = fx.value(&solid, "transform:anchor_point");
    assert_eq!(anchor, Some(Value::Vec3([320.0, 240.0, 0.0])));
    let positions = [
        (2.0, Value::Vec3([100.0, 200.0, 0.0])),
        (3.0, Value::Vec3([700.0, 500.0, 0.0])),
    ];
    assert_eq!(fx.keys(&solid, "transform:position"), positions);
    let opacity = fx.value(&solid, "transform:opacity");
    assert_eq!(opacity, Some(Value::Float(70.0)));
    // Its dimensions are not separated: X Position in it is hidden.
    let separate = fx.value(&solid, "transform:separate_dimensions");
    assert_ne!(separate, Some(Value::Bool(true)));
    // Saved alone it is 480, 270 on any layer.
    fx.apply("anchor", &[&solid]);
    let anchor = fx.value(&solid, "transform:anchor_point");
    assert_eq!(anchor, Some(Value::Vec3([480.0, 270.0, 0.0])));
}

/// A preset that says its layer had no size: the anchor point is in pixels.
#[test]
fn an_anchor_point_of_a_layer_without_size_is_not_scaled() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    let point = Value::Vec3([30.0, 40.0, 0.0]);
    for size in [[0.0, 480.0], [-640.0, 480.0]] {
        let property =
            json!({"attr": "transform:anchor_point", "value": point, "source_size": size});
        let params = json!({"layers": [solid], "properties": [property]});
        fx.run("effect.apply_preset", params);
        let anchor = fx.value(&solid, "transform:anchor_point");
        assert_eq!(anchor, Some(point.clone()));
    }
}

/// A paint stroke keeps its path in pixels and its place around the middle of
/// the layer: this one is of a layer of 100 × 50, its anchor point at 50, 25
/// and its position at 50, 15.
#[test]
fn paint_strokes_stay_around_the_middle() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    let out = fx.apply("paint", &[&solid]);
    let paint = p(out["effects"][0].as_str().unwrap());
    let [stroke] = &fx.stage.children(&paint)[..] else {
        panic!("one stroke")
    };
    let path = match fx.value(stroke, "path") {
        Some(Value::Bezier(path)) => path.vertices.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(path, [[10.0, 25.0], [90.0, 25.0]]);
    let position = fx.value(stroke, "transform:position");
    assert_eq!(position, Some(Value::Vec2([320.0, 230.0])));
}

/// With no layer a preset of a text animator makes a text layer without text.
#[test]
fn a_text_animator_alone_makes_an_empty_text_layer() {
    let mut fx = Fx::new();
    let property = json!({"attr": "text:reverse_path", "value": Value::Bool(true)});
    let new = json!({"comp": fx.comp});
    let params = json!({"layers": [], "properties": [property], "new_layer": new});
    let out = fx.run("effect.apply_preset", params);
    let layer = p(out["layers"][0].as_str().unwrap());
    let Some(Value::TextDocument(text)) = fx.value(&layer, "text:source") else {
        panic!("no text")
    };
    assert_eq!(text.text, "");
}

/// A property with keys gets one more, at the playhead; one with an expression
/// keeps it; separated dimensions are joined again by a whole Position.
#[test]
fn values_go_to_the_playhead_of_an_animated_property() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    for (t, v) in [(0.0, 0.0), (5.0, 100.0)] {
        let time = Time::from_seconds(t);
        let value = Value::Float(v);
        let params = json!({"path": solid, "attr": "transform:opacity", "time": time, "value": value, "auto_key": true});
        fx.run("attr.set_at", params);
    }
    fx.run(
        "transform.separate_dimensions",
        json!({"layers": [solid], "separated": true}),
    );
    fx.apply("transform", &[&solid]);
    let opacity = [
        (0.0, Value::Float(0.0)),
        (2.0, Value::Float(70.0)),
        (5.0, Value::Float(100.0)),
    ];
    assert_eq!(fx.keys(&solid, "transform:opacity"), opacity);
    let separate = fx.value(&solid, "transform:separate_dimensions");
    assert_eq!(separate, Some(Value::Bool(false)));
}

/// X Position alone separates the dimensions; Y stays where the layer is.
#[test]
fn x_position_alone_leaves_the_layer_at_its_height() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    fx.apply("x-position", &[&solid]);
    let separate = fx.value(&solid, "transform:separate_dimensions");
    assert_eq!(separate, Some(Value::Bool(true)));
    let x = [(2.0, Value::Float(5.0)), (3.0, Value::Float(50.0))];
    assert_eq!(fx.keys(&solid, "transform:position_x"), x);
    let y = fx.value(&solid, "transform:position_y");
    assert_eq!(y, Some(Value::Float(540.0)));
}

/// Material Options go on 3D layers alone, their color too.
#[test]
fn material_options_are_for_3d_layers() {
    let mut fx = Fx::new();
    let (flat, deep) = (fx.solid(), fx.solid());
    fx.run(
        "layer.set_attr",
        json!({"layers": [deep], "attr": "three_d", "value": Value::Bool(true)}),
    );
    fx.apply("material", &[&flat, &deep]);
    let transmission = |l| fx.value(l, "material:light_transmission");
    assert_eq!(transmission(&deep), Some(Value::Float(40.0)));
    assert_ne!(transmission(&flat), Some(Value::Float(40.0)));
    let color = fx.value(&deep, "material:shadow_color");
    assert!(matches!(color, Some(Value::Color(_))), "{color:?}");
}

/// Masks come after the layer's own with their keys from the playhead on; a
/// mask's properties saved without it come in a new one around the layer.
#[test]
fn masks_and_parts_of_them_come_in_new_ones() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    fx.apply("two-masks", &[&solid]);
    let masks = fx.stage.children(&solid.child("masks").unwrap());
    assert_eq!(fx.names(&solid, "masks")[0], "First");
    let times = |keys: Vec<(f64, Value)>| keys.into_iter().map(|k| k.0).collect::<Vec<_>>();
    assert_eq!(times(fx.keys(&masks[0], "path")), [2.0, 3.0]);
    assert_eq!(times(fx.keys(&masks[1], "opacity")), [2.0, 4.0]);

    let other = fx.solid();
    fx.apply("mask-opacity", &[&other]);
    let [mask] = &fx.stage.children(&other.child("masks").unwrap())[..] else {
        panic!("{:?}", fx.names(&other, "masks"));
    };
    let opacity = [(2.0, Value::Float(20.0)), (4.0, Value::Float(90.0))];
    assert_eq!(fx.keys(mask, "opacity"), opacity);
    assert_eq!(
        fx.expression(mask, "expansion").as_deref(),
        Some("time * 3")
    );
    let Some(Value::Bezier(path)) = fx.value(mask, "path") else {
        panic!("no path")
    };
    assert_eq!(path.vertices[2], [640.0, 480.0]);
}

/// A shape's property comes in new shapes and a new group, after the layer's;
/// the whole Contents take the place of the layer's, in their order. With no
/// layer selected they make a shape layer.
#[test]
fn shape_parts_make_their_group_and_whole_contents_replace() {
    let mut fx = Fx::new();
    fx.apply("trim-end", &[]);
    let layer = query::comp_layers(&fx.stage, &fx.comp)[0].clone();
    let kind = query::layer_kind(&fx.stage, &layer);
    assert_eq!(kind.as_deref(), Some("shape"));
    assert_eq!(fx.names(&layer, "contents"), ["Group 1"]);
    let group = fx.stage.children(&layer.child("contents").unwrap())[0].clone();
    assert_eq!(fx.names(&group, "contents"), ["Trim Paths 1"]);
    let trim = fx.stage.children(&group.child("contents").unwrap())[0].clone();
    let end = [(2.0, Value::Float(0.0)), (3.0, Value::Float(100.0))];
    assert_eq!(fx.keys(&trim, "trim:end"), end);

    fx.apply("trim-end", &[&layer]);
    assert_eq!(fx.names(&layer, "contents"), ["Group 1", "Group 2"]);
    fx.apply("contents", &[&layer]);
    let kinds = |stage: &Stage| -> Vec<String> {
        let all = stage.children(&layer.child("contents").unwrap());
        let kind = |c| stage.prim(c)?.prim_type().map(|t| t.as_str().to_owned());
        all.iter().filter_map(kind).collect()
    };
    let reads = kinds(&fx.stage);
    assert_eq!(reads, ["ShapeGroup", "Rect"]);
}

/// The whole Effects group takes the place of the layer's effects. Effects
/// nobody renamed are named as the app names new ones; cameras take none.
#[test]
fn a_whole_effects_group_replaces_the_layers_effects() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    let camera = fx.layer("camera", json!({}));
    fx.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let out = fx.apply("effects", &[&solid, &camera]);
    assert_eq!(fx.names(&solid, "effects"), ["Amount", "Gaussian Blur"]);
    assert_eq!(out["effects"].as_array().unwrap().len(), 2);
    let blur = &fx.stage.children(&solid.child("effects").unwrap())[1];
    let expression = fx.expression(blur, "param:0001");
    assert_eq!(expression.as_deref(), Some("effect(\"Amount\")(1) * 2"));
}

/// From the menu above an effect in Effect Controls: that effect gets what the
/// preset has of its kind; no other is added.
#[test]
fn a_preset_can_be_put_onto_an_effect() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    let applied = json!({"layers": [solid], "match_name": "ADBE Gaussian Blur 2"});
    let out = fx.run("effect.apply", applied);
    let blur = p(out["effects"][0].as_str().unwrap());
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../bae-interop-ae/tests/ffx");
    let bytes = std::fs::read(format!("{folder}/effects.ffx")).unwrap();
    let defs = |m: &str| {
        let mut all = definitions().into_iter();
        all.find(|d| d.match_name == m).map(Arc::new)
    };
    let preset = bae_motion::preset::read_preset(&bytes, &defs).unwrap();
    let mut params = serde_json::to_value(&preset).unwrap();
    params["layers"] = json!([]);
    params["onto"] = json!(blur);
    fx.run("effect.apply_preset", params);
    assert_eq!(fx.names(&solid, "effects"), ["Gaussian Blur"]);
    let expression = fx.expression(&blur, "param:0001");
    assert_eq!(expression.as_deref(), Some("effect(\"Amount\")(1) * 2"));
}

/// A layer style with keys, an expression and a color.
#[test]
fn layer_styles_come_with_keys_and_expressions() {
    let mut fx = Fx::new();
    let solid = fx.solid();
    fx.apply("style", &[&solid]);
    let styles = solid.child(bae_model::layer_styles::PRIM).unwrap();
    let stroke = bae_model::layer_styles::group("frameFX").unwrap();
    let attr = |mn: &str| {
        let field = stroke.fields.iter().find(|f| f.match_name == mn).unwrap();
        bae_model::effect::param_attr(field.id)
    };
    let size = [(2.0, Value::Float(3.0)), (3.0, Value::Float(10.0))];
    assert_eq!(fx.keys(&styles, &attr("frameFX/size")), size);
    let opacity = fx.expression(&styles, &attr("frameFX/opacity"));
    assert_eq!(opacity.as_deref(), Some("50 + 50 * Math.sin(time)"));
    let Some(Value::Color([r, g, b, a])) = fx.value(&styles, &attr("frameFX/color")) else {
        panic!("no color")
    };
    assert!(r == 0.0 && (g - 0.6).abs() < 1e-6 && (b - 0.3).abs() < 1e-6 && a == 1.0);
}

/// A preset saved from a layer gives another layer all the first one has:
/// what AE's own file gave it, written again.
#[test]
fn saved_presets_bring_what_the_layer_had() {
    use bae_motion::preset_save::{Selected, What, style_group, to_write};
    let mut fx = Fx::new();
    let group = |of: &PrimPath, ae: &[&str]| What::Group {
        of: of.clone(),
        ae: ae.iter().map(|s| (*s).to_owned()).collect(),
    };
    let property = |path: &PrimPath, attr: &str| What::Property {
        path: path.clone(),
        attr: attr.to_owned(),
        keys: Vec::new(),
    };
    let stroke = style_group(bae_model::layer_styles::group("frameFX").unwrap());
    let stroke: Vec<&str> = stroke.iter().map(String::as_str).collect();
    let mut wrong = Vec::new();
    for name in [
        "transform",
        "anchor",
        "x-position",
        "material",
        "two-masks",
        "mask-opacity",
        "trim-end",
        "contents",
        "effects",
        "paint",
        "style",
    ] {
        let shape = matches!(name, "trim-end" | "contents");
        let mut layer = || match shape {
            true => fx.layer("shape", json!({})),
            false => fx.solid(),
        };
        let (first, second) = (layer(), layer());
        if name == "material" {
            let params =
                json!({"layers": [first, second], "attr": "three_d", "value": Value::Bool(true)});
            fx.run("layer.set_attr", params);
        }
        fx.apply(name, &[&first]);
        let items = |folder: &str| -> Vec<What> {
            let all = fx.stage.children(&first.child(folder).unwrap());
            all.into_iter().map(What::Item).collect()
        };
        let what = match name {
            "transform" => vec![group(&first, &["ADBE Transform Group"])],
            "anchor" => vec![property(&first, "transform:anchor_point")],
            "x-position" => vec![property(&first, "transform:position_x")],
            "material" => vec![group(&first, &["ADBE Material Options Group"])],
            "two-masks" => items("masks"),
            "mask-opacity" => {
                let mask = &fx.stage.children(&first.child("masks").unwrap())[0];
                vec![property(mask, "opacity"), property(mask, "expansion")]
            }
            "trim-end" => {
                let inside =
                    |of: &PrimPath| fx.stage.children(&of.child("contents").unwrap())[0].clone();
                vec![property(&inside(&inside(&first)), "trim:end")]
            }
            "contents" => vec![group(&first, &["ADBE Root Vectors Group"])],
            "effects" | "paint" => items("effects"),
            _ => vec![group(&first, &stroke)],
        };
        let selected: Vec<_> = what
            .into_iter()
            .map(|what| Selected {
                name: match &what {
                    What::Item(item) => query::display_name_of(&fx.stage, item),
                    _ => name.to_owned(),
                },
                what,
            })
            .collect();
        let saved = to_write(&fx.stage, &first, &selected).unwrap();
        assert!(saved.left_out.is_empty(), "{name}: {:?}", saved.left_out);
        let defs = |m: &str| definitions().into_iter().find(|d| d.match_name == m);
        let place = (saved.comp.as_str(), saved.layer.as_str());
        let bytes = bae_interop_ae::aep::write_ffx(&saved.doc, place, &saved.parts, &defs);
        let bytes = bytes.unwrap_or_else(|e| panic!("{name}: {e}"));
        // AE takes no path that is a share of the layer's size.
        let mut words = bytes.windows(4);
        assert!(!words.any(|w| w[..3] == [0xb3, 0xde, 2] && w[3] & 1 == 1));
        // (To try them in After Effects.)
        if let Some(folder) = std::env::var_os("BAE_FFX_OUT") {
            let folder = std::path::PathBuf::from(folder);
            std::fs::write(folder.join(format!("{name}.ffx")), &bytes).unwrap();
        }
        fx.apply_bytes(name, &bytes, &[&second]);
        let of = |layer: &PrimPath| {
            let mut trees = fx.stage.flatten();
            let mut steps = layer.as_str()[1..].split('/').peekable();
            while let Some(step) = steps.next() {
                let mut tree = trees.into_iter().find(|t| t.name == step).unwrap();
                if steps.peek().is_none() {
                    for own in ["name", "source"] {
                        tree.spec.attrs.remove(own);
                    }
                    let mut all = BTreeMap::new();
                    values("", &tree, &mut all);
                    return all;
                }
                trees = tree.children;
            }
            unreachable!()
        };
        let (had, has) = (of(&first), of(&second));
        for key in had.keys().chain(has.keys()).collect::<BTreeSet<_>>() {
            let (had, has) = (had.get(key), has.get(key));
            // (A group has all of its properties, those at their defaults too.)
            if had != has && (had.is_some() || name != "material") {
                wrong.push(format!("{name} {key}\n  had {had:?}\n  has {has:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What `tree` and all in it have, but for the ids they go by in an AE project.
fn values(at: &str, tree: &PrimTree, out: &mut BTreeMap<String, AttrSpec>) {
    for (attr, spec) in tree.spec.attrs.iter().filter(|(k, _)| *k != "ae_id") {
        out.insert(format!("{at} {attr}"), spec.clone());
    }
    for child in &tree.children {
        out.insert(format!("{at}/{}", child.name), AttrSpec::default());
        values(&format!("{at}/{}", child.name), child, out);
    }
}

/// Of a property with some of its keyframes selected these alone are saved; of
/// a group and what is in it, what is in it; a parameter takes its effect.
#[test]
fn what_is_selected_is_what_is_saved() {
    use bae_motion::preset_save::{Selected, What, to_write};
    let mut fx = Fx::new();
    let solid = fx.solid();
    fx.apply("two-masks", &[&solid]);
    fx.apply("effects", &[&solid]);
    let masks = fx.stage.children(&solid.child("masks").unwrap());
    let effects = fx.stage.children(&solid.child("effects").unwrap());
    let save = |what: Vec<What>| {
        let name = String::from("Part");
        let selected: Vec<_> = what
            .into_iter()
            .map(|what| Selected {
                what,
                name: name.clone(),
            })
            .collect();
        let saved = to_write(&fx.stage, &solid, &selected).unwrap();
        let defs = |m: &str| definitions().into_iter().find(|d| d.match_name == m);
        let place = (saved.comp.as_str(), saved.layer.as_str());
        let bytes = bae_interop_ae::aep::write_ffx(&saved.doc, place, &saved.parts, &defs);
        bae_motion::preset::read_preset(&bytes.unwrap(), &|m| defs(m).map(Arc::new)).unwrap()
    };
    let property = |path: &PrimPath, attr: &str, keys| What::Property {
        path: path.clone(),
        attr: attr.to_owned(),
        keys,
    };
    let second = query::attr_spec(&fx.stage, &masks[1], "opacity").unwrap();
    let last = *second.keyframes.keys().next_back().unwrap();
    let one = save(vec![
        What::Item(masks[1].clone()),
        property(&masks[1], "opacity", vec![last]),
        property(&effects[1], "param:0001", Vec::new()),
    ]);
    let [mask] = &one.contents[..] else {
        panic!("{one:?}")
    };
    let opacity = &mask.tree.spec.attrs["opacity"].keyframes;
    let keys: Vec<_> = opacity.iter().map(|(t, k)| (*t, &k.value)).collect();
    assert_eq!(keys, [(Time::ZERO, &Value::Float(90.0))]);
    assert!(!mask.tree.spec.attrs.contains_key("path"));
    let [effect] = &one.effects[..] else {
        panic!("{one:?}")
    };
    assert_eq!(effect.match_name, "ADBE Gaussian Blur 2");
}

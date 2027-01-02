//! The effects UI with the real built-in effects: the Effect menu's entries,
//! the apply actions, the Effect Controls panel and drag payloads.

use bae_app::{AppBuilder, Resources};
use bae_effects::EffectInfo;
use bae_effects::registries::ParamNames;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use bae_ui::menu::MenuContext;
use bae_ui::{ActionHandler, Invocation, Panel, PanelContext, PanelId, PanelRequests};
use egui::{Pos2, RawInput, Rect, pos2, vec2};
use serde_json::json;

use super::*;
use crate::session::SharedSession;

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
    resources: Resources,
    ctx: egui::Context,
}

impl Fx {
    fn new() -> Self {
        let mut app = AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let mut app = app.build();
        let registries = EffectRegistries {
            defs: app.registry::<bae_model::EffectDef>(),
            infos: app.registry::<EffectInfo>(),
        };
        bae_effects::registries::publish(registries.clone());
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        bae_motion::effect::register_effect_commands(&mut reg, registries.defs.clone());
        let mut resources = Resources::new();
        resources.insert(SharedSession::default());
        resources.insert(registries);
        Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
            resources,
            ctx: bae_ui::testing::ctx_with_fonts(),
        }
    }

    fn run(&mut self, id: &str, params: serde_json::Value) -> serde_json::Value {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    /// Runs the model commands of `r` (shell actions such as bringing Effect
    /// Controls to the front are the workbench's).
    fn exec_all(&mut self, r: PanelRequests) {
        for inv in commands(r) {
            self.run(&inv.id, inv.params);
        }
    }

    /// A comp with one selected solid layer, active in the session.
    fn comp_with_layer(&mut self) -> PrimPath {
        let comp = self.run("comp.create", json!({"width": 64, "height": 32, "fps": 30}));
        let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
        let out = self.run("layer.create", json!({"comp": comp, "kind": "solid"}));
        let layer = PrimPath::new(out["path"].as_str().unwrap()).unwrap();
        let session = self.resources.get::<SharedSession>().unwrap().clone();
        let mut s = session.lock();
        s.active_comp = Some(comp);
        s.selected_layers = vec![layer.clone()];
        layer
    }

    fn handle(&self, inv: Invocation) -> PanelRequests {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("timeline");
        let mut cx = PanelContext::new(
            &id,
            "Timeline",
            &self.stage,
            &self.author,
            &self.resources,
            &mut requests,
        );
        assert!(EffectActions.handle(&inv, &mut cx));
        requests
    }

    fn frame(&self, kind: &str, panel: &mut dyn Panel) -> PanelRequests {
        self.frame_with_input(kind, panel, Vec::new()).0
    }

    fn frame_with_input(
        &self,
        kind: &str,
        panel: &mut dyn Panel,
        events: Vec<egui::Event>,
    ) -> (PanelRequests, egui::FullOutput) {
        let mut requests = PanelRequests::default();
        let id = PanelId::new(kind);
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                kind,
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        (requests, out)
    }
}

#[test]
fn menu_follows_the_effect_registry() {
    let mut fx = Fx::new();
    let category = "Blur & Sharpen";
    let path = ["Effect", category];
    let items = menu_items(&path, &[], category, "motion");
    assert_eq!(items.len(), 16, "AE 26 lists 16 Blur & Sharpen effects");
    let reg = registries(&fx.resources).unwrap();
    let enabled_titles = |fx: &Fx| -> Vec<&'static str> {
        let cx = MenuContext::new(&fx.stage, &fx.resources, "motion");
        items
            .iter()
            .filter(|(_, spec)| spec.is_enabled(&cx))
            .map(|(t, _)| *t)
            .collect()
    };
    // No layer selected: nothing to apply to.
    assert!(enabled_titles(&fx).is_empty());
    fx.comp_with_layer();
    // With a layer: exactly the effects the registry implements (whatever
    // other workstreams have added by now), the rest greyed like AE.
    let implemented: Vec<&'static str> = directory()
        .iter()
        .filter(|e| e.category == category && reg.def(e.match_name).is_some())
        .map(|e| e.name)
        .collect();
    assert!(implemented.contains(&"Gaussian Blur"));
    assert_eq!(enabled_titles(&fx), implemented);
    // Unregistering an effect greys its entry at once (plugins unload). On
    // registries of their own: other tests share the process-wide ones.
    let mut app = AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let own = EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<EffectInfo>(),
    };
    own.defs
        .unregister(&bae_render::effect::registry_id("ADBE Gaussian Blur 2"))
        .expect("registered");
    let mut resources = Resources::new();
    resources.insert(fx.resources.get::<SharedSession>().unwrap().clone());
    resources.insert(own);
    let cx = MenuContext::new(&fx.stage, &resources, "motion");
    let greyed = items.iter().find(|(t, _)| *t == "Gaussian Blur").unwrap();
    assert!(!greyed.1.is_enabled(&cx));
}

/// The model commands among `r`'s invocations.
fn commands(r: PanelRequests) -> Vec<Invocation> {
    r.invocations
        .into_iter()
        .filter(|i| i.id != bae_ui::action::ids::OPEN_PANEL)
        .collect()
}

/// Effect ▸ Last Effect is process-wide: tests applying effects through the
/// Effect menu take turns (in parallel one would change the other's).
static LAST_EFFECT_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn last_effect() -> std::sync::MutexGuard<'static, ()> {
    LAST_EFFECT_TURN.lock().unwrap()
}

/// AE: an effect applied with no layer selected does nothing (no command,
/// Effect Controls stays where it is).
/// `effect("Fractal Noise")(24)` counts parameters as AE's Effect Controls
/// list them, group ends too (AE 26.2.1: Evolution, Magnify's 6 Feather).
#[test]
fn expressions_number_effect_parameters_as_ae() {
    let fx = Fx::new();
    let names = ParamNames(fx.resources.get::<EffectRegistries>().unwrap().clone());
    use bae_anim::EffectParams as _;
    assert_eq!(names.id_at("ADBE Fractal Noise", 24), Some(23));
    assert_eq!(names.id_at("ADBE Fractal Noise", 15), Some(14));
    assert_eq!(names.id_at("ADBE Magnify", 6), Some(4));
    assert_eq!(names.id_at("ADBE Magnify", 0), None);
    assert_eq!(names.position("ADBE Magnify", 4), Some(6));
    // The Input Stage menu beside a layer menu is not a row of its own: AE
    // does not count it (Displacement Map's 3 is Max Horizontal
    // Displacement, of 8).
    assert_eq!(names.id_at("ADBE Displacement Map", 3), Some(3));
    assert_eq!(names.count("ADBE Displacement Map"), Some(8));
    assert_eq!(
        names.position("ADBE Displacement Map", bae_effects::layer_stage_id(1)),
        None
    );
    // Lumetri's own helper parameters neither (AE lists 130).
    assert_eq!(names.count("ADBE Lumetri"), Some(130));
}

/// AE 26's parameter lists (`docs/reference/ae/effects/*.json`): each
/// effect's matchName and what AE says of its properties in AE order, without
/// the trailing Compositing Options group. Effects the dump lists without
/// properties are left out.
fn ae_reference() -> std::collections::BTreeMap<String, Vec<serde_json::Value>> {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/reference/ae/effects"
    );
    let mut ae = std::collections::BTreeMap::new();
    for f in std::fs::read_dir(root).unwrap() {
        let path = f.unwrap().path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let d: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for e in d["effects"].as_array().into_iter().flatten() {
            let Some(props) = e["properties"].as_array() else {
                continue;
            };
            let props = props
                .iter()
                .filter(|p| p["matchName"].is_string())
                .filter(|p| p["matchName"] != "ADBE Effect Built In Params")
                .cloned()
                .collect();
            ae.entry(e["matchName"].as_str().unwrap().to_owned())
                .or_insert(props);
        }
    }
    ae
}

/// An expression's result is brought into the range of the parameter it is on:
/// it is the one AE has, whatever the parameter.
#[test]
fn parameters_have_the_ranges_of_after_effects() {
    let fx = Fx::new();
    let defs = fx.resources.get::<EffectRegistries>().unwrap().defs.clone();
    let ae = ae_reference();
    let (mut compared, mut differ) = (0, Vec::new());
    for entry in defs.snapshot().iter() {
        let def = entry.item();
        let Some(theirs) = ae.get(&def.match_name).filter(|_| def.plugin.is_none()) else {
            continue;
        };
        for (param, name) in ae_params(def).zip(listed_match_names(def)) {
            let Some(p) = theirs.iter().find(|p| p["matchName"] == *name) else {
                continue;
            };
            if p["canSetExpression"] != true {
                continue;
            }
            compared += 1;
            let want = [p["minValue"].as_f64(), p["maxValue"].as_f64()];
            let got = param.kind.range().map_or([None; 2], |r| r.map(Some));
            let same = |a: Option<f64>, b: Option<f64>| match (a, b) {
                (Some(a), Some(b)) => (a - b).abs() <= 1e-4 * b.abs().max(1.0),
                (a, b) => a == b,
            };
            if !(same(got[0], want[0]) && same(got[1], want[1])) {
                let zh = &p["name"];
                differ.push(format!("{name} {zh}: AE {want:?}, BAE {got:?}"));
            }
        }
    }
    assert!(compared > 1500, "{compared}");
    assert!(
        differ.is_empty(),
        "{}:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

/// AE 26.2.1: sliders, menus, checkboxes and colours take no more from an
/// expression than their range, and that is what other expressions read;
/// angles and points take anything.
#[test]
fn what_an_expression_gives_stays_within_the_parameters_range() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let mut effects = std::collections::HashMap::new();
    for name in [
        "ADBE Gaussian Blur 2",
        "ADBE Color Control",
        "ADBE Angle Control",
        "ADBE Point Control",
        "ADBE Slider Control",
    ] {
        effects.insert(name, fx.apply(&layer, name));
    }
    let reader = effects["ADBE Slider Control"].clone();
    // An effect's parameter, its expression, the value, and what an expression
    // reading its first number gets.
    let color = 3_921_568.627_450_98;
    let cases = [
        (
            "ADBE Gaussian Blur 2",
            1,
            "1e30",
            Value::Float(30000.0),
            30000.0,
        ),
        ("ADBE Gaussian Blur 2", 1, "-50", Value::Float(0.0), 0.0),
        ("ADBE Gaussian Blur 2", 1, "12.5", Value::Float(12.5), 12.5),
        (
            "ADBE Gaussian Blur 2",
            1,
            "'1e30'",
            Value::Float(30000.0),
            30000.0,
        ),
        ("ADBE Gaussian Blur 2", 2, "9", Value::Int(3), 3.0),
        ("ADBE Gaussian Blur 2", 2, "-4", Value::Int(1), 1.0),
        ("ADBE Gaussian Blur 2", 2, "2.6", Value::Int(3), 3.0),
        ("ADBE Gaussian Blur 2", 3, "7", Value::Bool(true), 1.0),
        ("ADBE Gaussian Blur 2", 3, "-1", Value::Bool(false), 0.0),
        ("ADBE Gaussian Blur 2", 3, "0.4", Value::Bool(false), 0.0),
        ("ADBE Gaussian Blur 2", 3, "0.5", Value::Bool(true), 1.0),
        (
            "ADBE Color Control",
            1,
            "[1e30, -3, 0.5, 9]",
            Value::Color([color, -3.0, 0.5, 1.0]),
            color,
        ),
        ("ADBE Angle Control", 1, "1e30", Value::Float(1e30), 1e30),
        (
            "ADBE Point Control",
            1,
            "[1e30, -5]",
            Value::Vec2([1e30, -5.0]),
            1e30,
        ),
    ];
    for compiled in [true, false] {
        bae_anim::set_compiled_expressions(compiled);
        for (name, id, source, want, read) in &cases {
            let attr = bae_model::effect::param_attr(*id);
            let path = &effects[name];
            let set = |fx: &mut Fx, path: &PrimPath, attr: &str, source: &str| {
                let params = json!({"path": path, "attr": attr, "source": source});
                fx.run("attr.set_expression", params);
            };
            set(&mut fx, path, &attr, source);
            let shown = fx.stage.prim(path).unwrap();
            let shown = shown.value("name").and_then(Value::as_str).unwrap();
            let first = if matches!(want, Value::Color(_) | Value::Vec2(_)) {
                "[0]"
            } else {
                "+0"
            };
            let reading =
                format!("var v = effect(\"{shown}\")({id}){first}; v == {read:?} ? 1 : 2");
            set(&mut fx, &reader, "param:0001", &reading);
            let value = |path: &PrimPath, attr: &str| {
                bae_anim::evaluate_attribute(&fx.stage, path, attr, bae_model::Time::ZERO).unwrap()
            };
            assert_eq!(
                value(path, &attr),
                *want,
                "{name} {id} {source}, {compiled}"
            );
            let got = value(&reader, "param:0001");
            assert_eq!(
                got,
                Value::Float(1.0),
                "reading {name} {id} {source}, {compiled}"
            );
        }
    }
    bae_anim::set_compiled_expressions(true);
}

/// AE 26.2.1: where an ease carries the value past a parameter's range it
/// stays at the end of it, for the effect, `value` and other expressions;
/// an angle goes as far as the ease does.
#[test]
fn keyframes_stay_within_the_parameters_range() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let fill = fx.apply(&layer, "ADBE Fill");
    let angle = fx.apply(&layer, "ADBE Angle Control");
    let reader = fx.apply(&layer, "ADBE Slider Control");
    let attr = bae_model::effect::param_attr;
    let keys = |fx: &mut Fx, path: &PrimPath, id: u32, to: f64, speed: f64| {
        let ease = json!([{"speed": speed, "influence": 33.0}]);
        for (time, value) in [(0.0, 0.0), (1.0, to)] {
            let time = bae_model::Time::from_seconds(time).flicks();
            let key = json!({
                "value": Value::Float(value),
                "interp_in": "bezier", "interp_out": "bezier",
                "ease_in": ease, "ease_out": ease,
            });
            let params = json!({"path": path, "attr": attr(id), "time": time, "keyframe": key});
            fx.run("key.set", params);
        }
    };
    keys(&mut fx, &blur, 1, 10.0, -300.0);
    keys(&mut fx, &angle, 1, 10.0, -300.0);
    // Fill's Opacity: 0 to 1, percent in expressions.
    keys(&mut fx, &fill, 5, 0.1, -3.0);
    let sampled = |fx: &Fx, path: &PrimPath, id: u32| -> Vec<f64> {
        let value = |i: i32| {
            let time = bae_model::Time::from_seconds(f64::from(i) / 10.0);
            let value = bae_anim::evaluate_attribute(&fx.stage, path, &attr(id), time);
            let value = value.unwrap().as_f64().unwrap();
            // What the panel shows before an expression.
            let shown = bae_motion::query::sample_attr(&fx.stage, path, &attr(id), time);
            let spec = fx.stage.prim(path).unwrap().attr(&attr(id)).unwrap();
            if spec.expression.is_none() {
                assert_eq!(shown, Some(Value::Float(value)));
            }
            value
        };
        (0..=10).map(value).collect()
    };
    let close = |got: Vec<f64>, want: [f64; 11]| {
        assert!(
            got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.006),
            "{got:?}, AE {want:?}"
        );
    };
    let ae = [
        0.0, 0.0, 0.0, 0.0, 0.0, 5.0, 20.67, 32.71, 37.47, 31.2, 10.0,
    ];
    close(sampled(&fx, &blur, 1), ae);
    close(sampled(&fx, &fill, 5), ae.map(|v| v / 100.0));
    assert!(sampled(&fx, &angle, 1)[2] < -20.0);
    let expression = |fx: &mut Fx, path: &PrimPath, id: u32, source: &str| {
        let params = json!({"path": path, "attr": attr(id), "source": source});
        fx.run("attr.set_expression", params);
    };
    for compiled in [true, false] {
        bae_anim::set_compiled_expressions(compiled);
        for (path, param) in [(&blur, "Blurriness"), (&fill, "Opacity")] {
            let name = fx.stage.prim(path).unwrap();
            let name = name.value("name").and_then(Value::as_str).unwrap();
            let source = format!("effect(\"{name}\")(\"{param}\").value");
            expression(&mut fx, &reader, 1, &source);
            close(sampled(&fx, &reader, 1), ae);
        }
    }
    bae_anim::set_compiled_expressions(true);
    // `value` is in the range before the expression counts on.
    expression(&mut fx, &blur, 1, "value + 1");
    close(sampled(&fx, &blur, 1), ae.map(|v| v + 1.0));
    expression(&mut fx, &fill, 5, "value + 1");
    close(sampled(&fx, &fill, 5), ae.map(|v| (v + 1.0) / 100.0));
}

/// The matchName AE gives each parameter BAE lists for `def`, in order.
fn listed_match_names(def: &bae_model::EffectDef) -> Vec<String> {
    ae_params(def)
        .map(|p| {
            p.match_name
                .clone()
                .unwrap_or_else(|| format!("{}-{:04}", def.match_name, p.id))
        })
        .collect()
}

/// Every built-in AE lists numbers its parameters as AE 26 does: what
/// `effect("X")(n)`, `numProperties`, `propertyIndex` and the pick whip
/// count. The exceptions, by the first position that differs, and why.
#[test]
fn built_in_parameters_sit_at_ae_positions() {
    let fx = Fx::new();
    let defs = fx.resources.get::<EffectRegistries>().unwrap().defs.clone();
    let ae = ae_reference();
    let exceptions = [
        // AE's 4 is the ARAP group holding the pins and each mesh's Expansion
        // and Density; BAE's pins are PuppetPin prims and the mesh settings
        // are parameters 4 and 5.
        ("ADBE FreePin3", 4),
        // BAE's 3 is the map, which is in the effect's own data in AE and in a .aep
        // (`MAP_PARAM`); AE's two come before it.
        ("ADBE PS Arbitrary Map", 3),
        // AE's 2 is the Strokes group; BAE's strokes are PaintStroke prims.
        ("ADBE Paint", 2),
    ];
    let (mut compared, mut differ, mut details) = (0, Vec::new(), Vec::new());
    for entry in defs.snapshot().iter() {
        let def = entry.item();
        let Some(theirs) = ae.get(&def.match_name) else {
            continue;
        };
        if def.plugin.is_some() {
            continue;
        }
        compared += 1;
        let ours = listed_match_names(def);
        let theirs: Vec<&str> = (theirs.iter())
            .filter_map(|p| p["matchName"].as_str())
            .collect();
        if ours != theirs {
            let at = ours.iter().zip(&theirs).position(|(a, b)| a != b);
            let at = at.unwrap_or(ours.len().min(theirs.len())) + 1;
            differ.push((def.match_name.clone(), at));
            details.push(format!(
                "{} at {at}: AE {:?} ({} parameters), BAE {:?} ({})",
                def.match_name,
                theirs.get(at - 1),
                theirs.len(),
                ours.get(at - 1),
                ours.len()
            ));
        }
    }
    differ.sort();
    let exceptions: Vec<(String, usize)> = exceptions
        .iter()
        .map(|(m, at)| (m.to_string(), *at))
        .collect();
    assert_eq!(differ, exceptions, "{details:#?}");
    assert!(compared > 360, "compared {compared}");
}

/// Every visible parameter of every built-in: the pick whip's reference reads
/// that parameter, on the compiled path and in QuickJS, and
/// `effect(name)(p.propertyIndex)` reads it back.
#[test]
fn pick_whip_references_read_their_parameter() {
    use bae_anim::{ExprRead, ReadKind};
    let mut fx = Fx::new();
    let defs = fx.resources.get::<EffectRegistries>().unwrap().defs.clone();
    // The parameters of `effect` an expression on the layer's rotation reads.
    let reads = |fx: &mut Fx, layer: &PrimPath, effect: &PrimPath, src: &str| {
        fx.run(
            "attr.set_expressions",
            json!({"items": [{"path": layer, "attr": "transform:rotation", "source": src}]}),
        );
        let (_, reads) = bae_anim::Evaluator::new()
            .evaluate_attribute_traced(
                &fx.stage,
                layer,
                "transform:rotation",
                bae_model::Time::ZERO,
            )
            .map_err(|e| format!("{src}: {e}"))?;
        let mut params: Vec<String> = reads
            .into_iter()
            .filter_map(|ExprRead { prim, kind, .. }| match kind {
                ReadKind::Attr(a) if &prim == effect && a.starts_with("param:") => Some(a),
                _ => None,
            })
            .collect();
        params.sort();
        params.dedup();
        Ok::<_, String>(params)
    };
    // Which path ran each source (no other test here counts).
    bae_anim::count_expressions(true);
    let (mut effects, mut params, mut wrong) = (0, 0, Vec::new());
    // The references that run on both paths: all but those the compiled path
    // hands to QuickJS whatever their position (parameters that are a layer in
    // expressions, as a Layer Control's, and text parameters).
    let mut both = std::collections::HashSet::new();
    for compiled in [true, false] {
        bae_anim::set_compiled_expressions(compiled);
        for entry in defs.snapshot().iter() {
            let def = entry.item();
            if def.plugin.is_some() || bae_model::effect::is_pseudo(&def.match_name) {
                continue;
            }
            fx.stage = Stage::new();
            let layer = fx.comp_with_layer();
            let effect = fx.apply(&layer, &def.match_name);
            let name = crate::expr::reference(&fx.stage, &layer, &effect, None).unwrap();
            effects += usize::from(compiled);
            for p in ae_params(def).filter(|p| !p.flags.hidden && p.kind.value_type().is_some()) {
                params += usize::from(compiled);
                let attr = format!("param:{:04}", p.id);
                let what = format!("{} {:?} ({attr})", def.match_name, p.name);
                // A layer, mask or data parameter holds nothing until one is
                // chosen; nothing to read then.
                let unset = fx.stage.prim(&effect).unwrap().attr(&attr).is_none();
                let value = match p.kind.value_type() {
                    _ if !unset => None,
                    Some(bae_model::ValueType::PrimRef) => Some(Value::PrimRef(layer.clone())),
                    Some(bae_model::ValueType::Bytes) => Some(Value::Bytes(vec![0].into())),
                    _ => {
                        wrong.push(format!("{what}: no value"));
                        continue;
                    }
                };
                if let Some(value) = value {
                    fx.run(
                        "attr.set",
                        json!({"path": effect, "attr": attr, "value": value}),
                    );
                }
                let Some(r) = crate::expr::reference(&fx.stage, &layer, &effect, Some(&attr))
                else {
                    wrong.push(format!("{what}: no pick-whip reference"));
                    continue;
                };
                // `.value`: what the reference gives as a property's
                // expression (a property object is read when used).
                let whip = format!("{r}.value; 0");
                let back = format!("{name}({r}.propertyIndex).value; 0");
                use bae_model::ParamKind;
                if !matches!(p.kind, ParamKind::Layer | ParamKind::Text) {
                    both.insert(whip.clone());
                }
                if compiled && !bae_anim::expression_compiles(&whip) {
                    wrong.push(format!("{what}: {whip} does not compile"));
                }
                for src in [&whip, &back] {
                    match reads(&mut fx, &layer, &effect, src) {
                        Ok(read) if read == [attr.as_str()] => {}
                        Ok(read) => wrong.push(format!("{what}: {src} reads {read:?}")),
                        Err(e) => wrong.push(format!("{what}: {e}")),
                    }
                }
            }
        }
    }
    bae_anim::set_compiled_expressions(true);
    let counts = bae_anim::expression_counts();
    bae_anim::count_expressions(false);
    // They ran compiled, and in QuickJS when that was off (`propertyIndex`
    // runs in QuickJS).
    let ran: std::collections::HashMap<String, (u32, u32)> = counts
        .into_iter()
        .map(|(src, compiled, js, _)| (src.to_string(), (compiled, js)))
        .collect();
    for src in &both {
        let (compiled, js) = ran.get(src).copied().unwrap_or_default();
        if compiled == 0 || js == 0 {
            wrong.push(format!("{src}: {compiled} compiled, {js} QuickJS"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
    assert!(
        effects > 300 && params > 2000,
        "{effects} effects, {params} parameters"
    );
}

/// AE's preset controls are effects BAE knows (AE defines them; presets
/// name them by matchName only), with AE's names and defaults.
#[test]
fn preset_controls_are_known_effects() {
    let fx = Fx::new();
    let throw = fx
        .resources
        .get::<EffectRegistries>()
        .unwrap()
        .def("ADBE CM Throw")
        .unwrap();
    assert_eq!(throw.name, "Drift Over Time");
    let names: Vec<&str> = throw.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Direction", "Speed (pixels/second)"]);
    assert_eq!(throw.params[0].default, Some(Value::Float(135.0)));
}

#[test]
fn an_effect_with_no_selected_layer_does_nothing() {
    let _last = last_effect();
    let mut fx = Fx::new();
    fx.comp_with_layer();
    fx.resources
        .get::<SharedSession>()
        .unwrap()
        .lock()
        .selected_layers
        .clear();
    let r = fx.handle(Invocation::with_params(
        APPLY,
        json!({"match_name": "ADBE Gaussian Blur 2"}),
    ));
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
}

/// Effects & Presets double-click (APPLY): AE brings Effect Controls to
/// the front with the new effect selected; the layer stays selected.
#[test]
fn an_applied_effect_is_selected_in_effect_controls() {
    let _last = last_effect();
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let r = fx.handle(Invocation::with_params(
        APPLY,
        json!({"match_name": "ADBE Gaussian Blur 2"}),
    ));
    assert!(r.invocations.iter().any(
        |i| i.id == bae_ui::action::ids::OPEN_PANEL && i.id_param() == Some("effect_controls")
    ));
    fx.exec_all(r);
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().sync(&fx.stage);
    let s = session.lock();
    assert_eq!(s.selected_layers, vec![layer.clone()]);
    assert_eq!(
        s.selected_effects,
        bae_motion::effect::effects_of(&fx.stage, &layer)
    );
}

#[test]
fn apply_last_effect_and_remove_all() {
    let _last = last_effect();
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let r = fx.handle(Invocation::with_params(
        APPLY,
        json!({"match_name": "ADBE Tint"}),
    ));
    // One undo step; AE also brings Effect Controls to the front.
    assert!(r.invocations.iter().any(
        |i| i.id == bae_ui::action::ids::OPEN_PANEL && i.id_param() == Some("effect_controls")
    ));
    assert_eq!(
        r.invocations
            .iter()
            .filter(|i| i.id != bae_ui::action::ids::OPEN_PANEL)
            .count(),
        1,
        "one undo step"
    );
    fx.exec_all(r);
    let r = fx.handle(Invocation::new(LAST_EFFECT));
    fx.exec_all(r);
    let effects = bae_motion::effect::effects_of(&fx.stage, &layer);
    assert_eq!(effects.len(), 2);
    let names: Vec<String> = effects
        .iter()
        .map(|e| bae_motion::query::display_name_of(&fx.stage, e))
        .collect();
    assert_eq!(names, ["Tint", "Tint 2"]);
    let r = fx.handle(Invocation::new(REMOVE_ALL));
    fx.exec_all(r);
    assert!(bae_motion::effect::effects_of(&fx.stage, &layer).is_empty());
}

/// AE: the values of all effects are in one column. A row that does not fit in a narrow panel
/// moves none of those below it.
#[test]
fn a_row_too_wide_leaves_the_columns_where_they_are() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    for name in ["ADBE Fill", "ADBE Brightness & Contrast 2", "ADBE Fill"] {
        fx.apply(&layer, name);
    }
    let mut panel = crate::EffectControlsPanel::default();
    let id = PanelId::new("effect_controls");
    for width in [320.0, 200.0] {
        let mut resets = Vec::new();
        for _ in 0..3 {
            let mut requests = PanelRequests::default();
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 700.0))),
                ..Default::default()
            };
            let mut out = fx.ctx.run_ui(raw, |ui| {
                let mut cx = PanelContext::new(
                    &id,
                    "effect_controls",
                    &fx.stage,
                    &fx.author,
                    &fx.resources,
                    &mut requests,
                );
                panel.ui(ui, &mut cx);
            });
            out.textures_delta.clear();
            resets = (out.shapes.iter())
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == bae_ui::tr("Reset") => Some(t.pos.x),
                    _ => None,
                })
                .collect();
        }
        assert_eq!(resets.len(), 3, "{width}");
        assert_eq!(resets[0], width * 0.5 + 15.0, "wide panel {width}");
        assert!(
            resets.iter().all(|x| *x == resets[0]),
            "{width}: {resets:?}"
        );
    }
}

#[test]
fn narrow_effect_titles_leave_space_before_reset() {
    let mut fx = Fx::new();
    // Use BAE's body style for the effect label, just as the real shell
    // does. Installing only the fonts leaves egui's larger default label
    // paired with BAE's smaller Reset link.
    bae_ui::theme::apply(&fx.ctx);
    let layer = fx.comp_with_layer();
    for name in ["ADBE Fill", "ADBE Tint", "ADBE Gaussian Blur 2"] {
        fx.apply(&layer, name);
    }
    let mut panel = crate::EffectControlsPanel::default();
    let id = PanelId::new("effect_controls");
    for ppp in [1.0, 1.5] {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(116., 1200.))),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(ppp);
        let mut output = fx.ctx.run_ui(input, |ui| {
            let mut requests = PanelRequests::default();
            let mut cx = PanelContext::new(
                &id,
                "effect_controls",
                &fx.stage,
                &fx.author,
                &fx.resources,
                &mut requests,
            );
            panel.ui(ui, &mut cx);
        });
        output.textures_delta.clear();
        let mut previous = None;
        let mut reset = None;
        let mut count = 0;
        for shape in &output.shapes {
            if let egui::Shape::Text(t) = &shape.shape {
                if t.galley.text() == bae_ui::tr("Reset") {
                    let (end, name) = previous.expect("missing effect title");
                    assert_ne!(
                        name, "…",
                        "no visible name for effect {count} at {ppp}x, end {end}, Reset {:?}",
                        t.pos
                    );
                    assert_eq!(
                        *reset.get_or_insert(t.pos.x),
                        t.pos.x,
                        "uneven Reset column"
                    );
                    assert!(
                        t.pos.x - end >= 6.0 - 0.01,
                        "end {end}, reset {:?}, {ppp}x",
                        t.pos
                    );
                    count += 1;
                }
                previous = Some((t.pos.x + t.galley.size().x, t.galley.text()));
            }
        }
        assert_eq!(count, 3, "{ppp}x");
    }
}

#[test]
fn long_effect_header_keeps_both_ends_on_one_line() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "ADBE Fill");
    let name = "Long Effect Name ".repeat(10) + "结尾 17";
    fx.run(
        "attr.set",
        json!({"path":effect,"attr":"name","value": Value::String(name)}),
    );
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    let (_, out) = fx.frame_with_input("effect_controls", &mut panel, vec![]);
    let title = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("Long Effect") => Some(&t.galley),
            _ => None,
        })
        .expect("effect name");
    assert_eq!(title.rows.len(), 1);
    assert!(
        !title.elided && title.text().contains('…') && title.text().ends_with("结尾 17"),
        "missing effect suffix: {}",
        title.text()
    );
}

#[test]
fn effect_controls_show_definition_controls() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    for m in ["ADBE Gaussian Blur 2", "ADBE Easy Levels2", "ADBE Tint"] {
        fx.run("effect.apply", json!({"layers": [layer], "match_name": m}));
    }
    let mut panel = crate::EffectControlsPanel::default();
    // Draw twice (layout settles); drawing alone changes nothing.
    assert!(fx.frame("effect_controls", &mut panel).is_empty());
    assert!(fx.frame("effect_controls", &mut panel).is_empty());
    // Labels and options come from the definitions.
    let reg = registries(&fx.resources).unwrap();
    let blur = reg.def("ADBE Gaussian Blur 2").unwrap();
    let dims = blur.param(2).unwrap();
    // Other tests switch the global UI language: accept either.
    let label = param_label("ADBE Gaussian Blur 2", dims);
    assert!(
        matches!(label.as_str(), "Blur Dimensions" | "模糊方向"),
        "{label}"
    );
    let options = option_labels("ADBE Gaussian Blur 2", dims);
    assert!(
        options == ["Horizontal and Vertical", "Horizontal", "Vertical"]
            || options == ["水平和垂直", "水平", "垂直"],
        "{options:?}"
    );
    let info = reg.info("ADBE Gaussian Blur 2").unwrap();
    assert_eq!(
        info.param_options_zh,
        vec![(
            2,
            vec!["水平和垂直".to_owned(), "水平".into(), "垂直".into()]
        )]
    );
    let levels = reg.info("ADBE Easy Levels2").unwrap();
    assert!(
        levels
            .param_options_zh
            .iter()
            .any(|(id, o)| *id == 8 && o.len() == 3)
    );
    // The timeline's property names use the definitions too.
    let blurriness = param_label_of("ADBE Gaussian Blur 2", 1);
    assert!(
        matches!(blurriness.as_deref(), Some("Blurriness" | "模糊度")),
        "{blurriness:?}"
    );
}

#[test]
fn effects_panel_lists_ae_categories() {
    let mut fx = Fx::new();
    fx.comp_with_layer();
    let mut panel = browser::EffectsPanel::default();
    assert!(fx.frame("effects", &mut panel).is_empty());
    assert!(same_in_chinese("CC Radial Blur"));
    assert!(!same_in_chinese("Gaussian Blur"));
    let name = effect_name("ADBE Gaussian Blur 2", None);
    assert!(
        matches!(name.as_str(), "Gaussian Blur" | "高斯模糊"),
        "{name}"
    );
}

/// Every text the panel drew.
fn drawn_texts(fx: &Fx, panel: &mut dyn Panel) -> Vec<String> {
    fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let (_, out) = fx.frame_with_input("effect_controls", panel, Vec::new());
    let mut texts = Vec::new();
    for s in &out.shapes {
        collect(&s.shape, &mut texts);
    }
    texts
}

/// CC Color Neutralizer, drawn by BAE: a color picked sets the region's sliders
/// as in AE, at the time it was picked; other edits and effects set nothing.
#[test]
fn a_color_picked_for_color_neutralizer_sets_its_sliders() {
    use bae_model::Time;
    use bae_model::effect::param_attr;
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "CS Color Neutralizer");
    let at = Time::from_seconds(0.5);
    // What the app adds to the user's edit.
    let follow = |fx: &mut Fx, id: u32, value: Value| {
        let before = bae_aex::effect::dialog::before(&fx.stage);
        let edit = json!({"path": effect, "attr": param_attr(id), "time": at, "value": value});
        fx.run("attr.set_at", edit);
        let edits = super::picked_colors(&fx.stage, before, &|_| at);
        let count = edits.len();
        if count > 0 {
            fx.run("attr.set_many", json!({"edits": edits}));
        }
        count
    };
    let number = |fx: &Fx, id: u32, at: Time| {
        let v = bae_motion::query::sample_attr(&fx.stage, &effect, &param_attr(id), at);
        v.and_then(|v| v.as_f64()).unwrap_or(0.0)
    };
    let picked = Value::Color([0.2, 0.4, 0.8, 1.0]);
    assert_eq!(follow(&mut fx, 7, picked.clone()), 3);
    for (id, want) in [(9, 40.0), (10, 10.0), (11, -50.0), (3, 0.0)] {
        let got = number(&fx, id, Time::ZERO);
        assert!((got - want).abs() < 1e-9, "{id}: {got}");
    }
    assert_eq!(follow(&mut fx, 9, Value::Float(5.0)), 0);
    // A slider with keyframes gets another where the color was picked.
    let keyed = json!({"path": effect, "attr": param_attr(3), "animated": true, "time": 0});
    fx.run("attr.set_animated", keyed);
    assert_eq!(follow(&mut fx, 1, picked), 3);
    let slider = [Time::ZERO, at].map(|t| number(&fx, 3, t));
    assert!(
        slider[0] == 0.0 && (slider[1] - 40.0).abs() < 1e-9,
        "{slider:?}"
    );
    let tint = fx.apply(&layer, "ADBE Tint");
    let before = bae_aex::effect::dialog::before(&fx.stage);
    let black = json!({"path": tint, "attr": param_attr(1), "value": Value::Color([1.0; 4])});
    fx.run("attr.set", black);
    assert!(super::picked_colors(&fx.stage, before, &|_| at).is_empty());
}

/// A parameter's own value as an earlier version left it in a project: nothing goes along.
fn set_itself(fx: &mut Fx, effect: &PrimPath, id: u32, value: Value) {
    let op = bae_model::Op::SetValue {
        path: effect.clone(),
        attr: bae_model::effect::param_attr(id),
        value: Some(value),
    };
    let author = fx.author.clone();
    fx.stage
        .transact(&author, "old", |tx| tx.apply(op))
        .unwrap();
}

/// Selective Color's four sliders show and edit the colour group its menu
/// selects, as in AE: choosing another group, or setting a slider back to 0,
/// loses nothing of any. What the sliders hold themselves (projects of 0.2.2)
/// goes to their group first; a group's keyframes stay.
#[test]
fn selective_colors_sliders_are_the_selected_groups() {
    use bae_model::Time;
    use bae_model::effect::param_attr;
    const NAME: &str = "ADBE SelectiveColor";
    const MENU: u32 = 2;
    const CYAN: u32 = 3;
    const YELLOW: u32 = 5;
    let number = |fx: &Fx, effect: &PrimPath, id: u32| {
        let v = bae_motion::query::sample_attr(&fx.stage, effect, &param_attr(id), Time::ZERO);
        let default = if id == MENU { 1.0 } else { 0.0 };
        v.and_then(|v| v.as_f64()).unwrap_or(default)
    };
    // An edit in Effect Controls.
    let def = bae_effects::get(NAME).unwrap().registered_def();
    let set = |fx: &mut Fx, effect: &PrimPath, id: u32, value: Value| {
        let mut eval = crate::common::EvalCache::default();
        let of = super::controls::row_param(&mut eval, &fx.stage, effect, &def, id, Time::ZERO);
        let edit =
            json!({"path": effect, "attr": param_attr(of), "time": Time::ZERO, "value": value});
        fx.run("attr.set_at", edit);
    };
    let drawn = |fx: &Fx, text: &str| {
        let mut panel = crate::EffectControlsPanel::default();
        fx.frame("effect_controls", &mut panel);
        drawn_texts(fx, &mut panel)
            .iter()
            .any(|t| t.starts_with(text))
    };
    let menu = |group: i64| Value::Int(group);
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, NAME);
    assert!(!drawn(&fx, "41"));
    set(&mut fx, &effect, CYAN, Value::Float(41.0));
    assert_eq!(number(&fx, &effect, 9), 41.0);
    assert_eq!(number(&fx, &effect, CYAN), 0.0);
    assert!(drawn(&fx, "41"), "the slider shows its group's");
    set(&mut fx, &effect, MENU, menu(2));
    assert!(!drawn(&fx, "41"), "the yellows' is 0");
    set(&mut fx, &effect, YELLOW, Value::Float(-23.0));
    let kept = [9, 17].map(|id| number(&fx, &effect, id));
    assert_eq!(kept, [41.0, -23.0]);
    set(&mut fx, &effect, MENU, menu(1));
    assert!(drawn(&fx, "41"));
    set(&mut fx, &effect, CYAN, Value::Float(0.0));
    let kept = [9, 17].map(|id| number(&fx, &effect, id));
    assert_eq!(kept, [0.0, -23.0]);

    // As 0.2.2 kept them: the sliders' own.
    let old = |fx: &mut Fx, effect: &PrimPath| {
        for (id, v) in [
            (MENU, menu(3)),
            (CYAN, Value::Float(31.0)),
            (YELLOW, Value::Float(-12.0)),
        ] {
            set_itself(fx, effect, id, v);
        }
    };
    let state =
        |fx: &Fx, effect: &PrimPath| [CYAN, YELLOW, 21, 23, MENU].map(|id| number(fx, effect, id));
    for (id, to, want) in [
        (MENU, menu(1), [0.0, 0.0, 31.0, -12.0, 1.0]),
        (YELLOW, Value::Float(0.0), [0.0, 0.0, 31.0, 0.0, 3.0]),
        (21, Value::Float(7.0), [0.0, 0.0, 7.0, -12.0, 3.0]),
    ] {
        let effect = fx.apply(&layer, NAME);
        old(&mut fx, &effect);
        assert_eq!(state(&fx, &effect), [31.0, -12.0, 0.0, 0.0, 3.0]);
        set(&mut fx, &effect, id, to);
        assert_eq!(state(&fx, &effect), want, "{id}");
    }
    let effect = fx.apply(&layer, NAME);
    old(&mut fx, &effect);
    let attr = param_attr(21);
    let animated = json!({"path": effect, "attr": attr, "animated": true, "time": Time::ZERO});
    fx.run("attr.set_animated", animated);
    set(&mut fx, &effect, MENU, menu(1));
    assert_eq!(state(&fx, &effect), [0.0, 0.0, 0.0, -12.0, 1.0]);

    // Keyframes on a slider itself: nothing is moved, all of them stay.
    let effect = fx.apply(&layer, NAME);
    old(&mut fx, &effect);
    let attr = param_attr(CYAN);
    let animated = json!({"path": effect, "attr": attr, "animated": true, "time": Time::ZERO});
    fx.run("attr.set_animated", animated);
    let second = Time::from_seconds(1.0);
    let key = json!({"path": effect, "attr": attr, "time": second, "value": Value::Float(5.0)});
    fx.run("attr.set_at", key);
    let keys = |fx: &Fx| {
        let spec = bae_motion::query::attr_spec(&fx.stage, &effect, &attr).unwrap();
        spec.keyframes.clone()
    };
    let before = keys(&fx);
    assert_eq!(before.len(), 2);
    set(&mut fx, &effect, MENU, menu(1));
    assert_eq!(state(&fx, &effect), [31.0, -12.0, 0.0, 0.0, 1.0]);
    set(&mut fx, &effect, YELLOW, Value::Float(3.0));
    assert_eq!(state(&fx, &effect), [31.0, 3.0, 0.0, 0.0, 1.0]);
    assert_eq!(keys(&fx), before);
}

/// The rows of those sliders are the selected group's: value, menu (Reset, Add
/// Keyframe) and marks. As in AE they have no stopwatch; the group in Details
/// has, and its keyframes are edited from the slider too.
#[test]
fn selective_colors_slider_rows_are_the_selected_groups() {
    use super::controls::row_param;
    use bae_model::Time;
    use bae_model::effect::param_attr;
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "ADBE SelectiveColor");
    let def = bae_effects::get("ADBE SelectiveColor")
        .unwrap()
        .registered_def();
    let rows = |fx: &Fx, at: Time| {
        let mut eval = crate::common::EvalCache::default();
        [2, 3, 6, 9, 30].map(|id| row_param(&mut eval, &fx.stage, &effect, &def, id, at))
    };
    let set = |fx: &mut Fx, id: u32, v: Value| {
        let attr = param_attr(id);
        fx.run(
            "attr.set",
            json!({"path": effect, "attr": attr, "value": v}),
        );
    };
    assert_eq!(rows(&fx, Time::ZERO), [2, 9, 12, 9, 30]);
    set(&mut fx, 2, Value::Int(4));
    assert_eq!(rows(&fx, Time::ZERO), [2, 27, 30, 9, 30]);
    for id in 3..=6 {
        assert!(def.param(id).unwrap().flags.cannot_animate, "{id}");
    }
    assert!(!def.param(27).unwrap().flags.cannot_animate);
    // What the sliders hold themselves is what their rows show.
    set_itself(&mut fx, &effect, 5, Value::Float(8.0));
    assert_eq!(rows(&fx, Time::ZERO), [2, 3, 6, 9, 30]);
    set(&mut fx, 5, Value::Float(0.0));
    assert_eq!(rows(&fx, Time::ZERO), [2, 27, 30, 9, 30]);
    // What a script or an AI sets goes to the group.
    set(&mut fx, 5, Value::Float(8.0));
    assert_eq!(rows(&fx, Time::ZERO), [2, 27, 30, 9, 30]);
    // Also where keyframes of theirs pass 0.
    let attr = param_attr(3);
    let animated = json!({"path": effect, "attr": attr, "animated": true, "time": Time::ZERO});
    fx.run("attr.set_animated", animated);
    assert_eq!(rows(&fx, Time::ZERO), [2, 3, 6, 9, 30]);
}

/// Levels and Hue/Saturation with keyframes on their data (AE's Histogram and
/// Channel Range): the controls show the data. Drawing them once waited for
/// ever, on a session this very frame had locked. (On a thread of its own, so
/// that it fails and does not hang.)
#[test]
fn effects_whose_data_is_keyframed_are_drawn() {
    for (match_name, data) in [("ADBE Easy Levels2", 2), ("ADBE HUE SATURATION", 3)] {
        let (done, drawn) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut fx = Fx::new();
            let layer = fx.comp_with_layer();
            let effect = fx.apply(&layer, match_name);
            let attr = bae_model::effect::param_attr(data);
            fx.run(
                "attr.set_animated",
                json!({"path": effect, "attr": attr, "animated": true, "time": 0}),
            );
            let spec = bae_motion::query::attr_spec(&fx.stage, &effect, &attr);
            assert!(spec.is_some_and(|s| s.is_animated()), "{match_name}");
            let mut panel = crate::EffectControlsPanel::default();
            fx.frame("effect_controls", &mut panel);
            let texts = drawn_texts(&fx, &mut panel).len();
            done.send(texts).unwrap();
        });
        let texts = drawn.recv_timeout(std::time::Duration::from_secs(120));
        assert!(texts.is_ok_and(|n| n > 5), "{match_name}: {texts:?}");
    }
}

#[test]
fn colorize_disables_the_expanded_hue_dial_and_saturation_slider() {
    use egui::Event::{PointerButton, PointerMoved};
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "ADBE HUE SATURATION");
    let mut panel = crate::EffectControlsPanel::default();
    let kind = "effect_controls";
    fx.frame(kind, &mut panel);
    let (_, out) = fx.frame_with_input(kind, &mut panel, Vec::new());
    // Locate the dial and first slider by their painted rings, independent of row positions.
    let center = |radius| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Circle(c) if c.radius == radius => Some(c.center),
                _ => None,
            })
            .unwrap()
    };
    let dial = center(19.0);
    let slider = center(5.5);
    for colorize in [true, false] {
        fx.run(
            "attr.set",
            json!({"path": effect, "attr": bae_model::effect::param_attr(7), "value": Value::Bool(colorize)}),
        );
        fx.frame(kind, &mut panel);
        for (start, offset) in [(dial, 14.0), (slider, 80.0)] {
            let end = start + vec2(offset, 0.0);
            let button = |pos, pressed| PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let mut edits = Vec::new();
            for event in [
                PointerMoved(start),
                button(start, true),
                PointerMoved(end),
                button(end, false),
            ] {
                let (requests, _) = fx.frame_with_input(kind, &mut panel, vec![event]);
                edits.extend(commands(requests));
                if colorize {
                    assert!(
                        fx.resources
                            .get::<SharedSession>()
                            .unwrap()
                            .lock()
                            .scrub
                            .is_none()
                    );
                }
            }
            assert_eq!(edits.len(), usize::from(!colorize), "drag at {start:?}");
        }
    }
}

#[test]
fn mask_params_pick_a_mask_of_the_layer() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let mask = |fx: &mut Fx| {
        let out = fx.run(
            "mask.create",
            json!({"layer": layer, "kind": "rect", "position": [32.0, 16.0], "size": [20.0, 10.0]}),
        );
        PrimPath::new(out["mask"].as_str().unwrap()).unwrap()
    };
    let (m1, m2) = (mask(&mut fx), mask(&mut fx));
    let out = fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Fill"}),
    );
    let effect = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
    assert_eq!(layer_masks(&fx.stage, &effect), [m1.clone(), m2.clone()]);

    // Fill's Fill Mask as it is once the renderer feeds it (on registries of
    // this test's own: other tests share the process-wide ones).
    let mut app = AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let own = EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<EffectInfo>(),
    };
    let id = bae_render::effect::registry_id("ADBE Fill");
    let mut fill = (*own.defs.get(&id).unwrap()).clone();
    fill.params[0].flags.disabled = false;
    own.defs
        .replace(bae_app::Owner::Core, id, std::sync::Arc::new(fill))
        .unwrap();
    fx.resources.insert(own);

    let mut panel = crate::EffectControlsPanel::default();
    let name = bae_motion::query::display_name_of(&fx.stage, &m2);
    let none = |t: &[String]| t.iter().any(|t| t == "None" || t == "无") && !t.contains(&name);
    let texts = drawn_texts(&fx, &mut panel);
    assert!(none(&texts), "{texts:?}");
    // Choosing a mask writes the parameter: one undo step.
    let attr = bae_model::effect::param_attr(1);
    fx.run(
        "attr.set_at",
        json!({"path": effect, "attr": attr, "time": 0, "value": Value::PrimRef(m2.clone())}),
    );
    let texts = drawn_texts(&fx, &mut panel);
    assert!(texts.contains(&name), "{name} in {texts:?}");
    fx.stage.undo(&fx.author).unwrap();
    assert!(none(&drawn_texts(&fx, &mut panel)));
    // "None" writes an empty reference; a deleted mask also shows "None".
    fx.run(
        "attr.set_at",
        json!({"path": effect, "attr": attr, "time": 0, "value": Value::String(String::new())}),
    );
    fx.run(
        "attr.set_at",
        json!({"path": effect, "attr": attr, "time": 0, "value": Value::PrimRef(m1.clone())}),
    );
    fx.run("prim.delete", json!({"path": m1}));
    assert!(none(&drawn_texts(&fx, &mut panel)));
}

/// With Liquify shown in the Layer panel, a drag warps its Distortion Mesh:
/// previewed live, one `attr.set_at` on release.
#[test]
fn liquify_brush_in_the_layer_panel_warps_the_mesh() {
    let mut fx = Fx::new();
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    fx.resources.insert(gpu);
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE LIQUIFY"}),
    );
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().layer_panel = Some(layer.clone());
    session.lock().auto_key = true;
    let mut panel = crate::layer_panel::LayerPanel::new(None);
    panel.show = crate::layer_panel::Show::Effect(0);
    let frame = |fx: &Fx, panel: &mut crate::layer_panel::LayerPanel, events: Vec<egui::Event>| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("layer");
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut out = fx.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "layer",
                &fx.stage,
                &fx.author,
                &fx.resources,
                &mut requests,
            );
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        requests
    };
    frame(&fx, &mut panel, Vec::new());
    // The 64 × 32 solid at 100 % in the middle of the 900 × 650 picture.
    let at = |x: f32| egui::pos2(418.0 + x, 325.0);
    let button = |x: f32, pressed: bool| egui::Event::PointerButton {
        pos: at(x),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    for events in [
        vec![egui::Event::PointerMoved(at(20.0))],
        vec![button(20.0, true)],
        vec![egui::Event::PointerMoved(at(30.0))],
        vec![egui::Event::PointerMoved(at(40.0))],
    ] {
        assert!(frame(&fx, &mut panel, events).invocations.is_empty());
    }
    let start = std::time::Instant::now();
    loop {
        if session.lock().scrub.as_ref().is_some_and(|s| {
            s.attr == "param:0014"
                && matches!(s.value, Value::Vec2([surface,rev]) if surface>0. && rev>0.)
        }) {
            break;
        }
        assert!(
            start.elapsed().as_secs() < 10,
            "no live deformation during drag"
        );
        assert!(frame(&fx, &mut panel, vec![]).invocations.is_empty());
    }
    let mut last = frame(&fx, &mut panel, vec![button(40.0, false)]);
    // Shown as committed from the release on: the viewers keep the stroke
    // while the mesh is read back (no flash of the old mesh).
    assert!(
        session
            .lock()
            .scrub
            .as_ref()
            .is_some_and(|s| s.committed.is_some())
    );
    let start = std::time::Instant::now();
    while !last.invocations.iter().any(|v| v.id == "attr.set_at") && start.elapsed().as_secs() < 10
    {
        last = frame(&fx, &mut panel, Vec::new());
    }
    let set = last
        .invocations
        .iter()
        .find(|i| i.id == "attr.set_at")
        .expect("the mesh is set");
    assert_eq!(set.params["attr"], "param:0014");
    // Until the command runs, the read-back mesh is what the viewers show.
    assert!(
        session
            .lock()
            .scrub
            .as_ref()
            .is_some_and(|s| s.committed.is_some()
                && matches!(s.value, Value::FloatList(ref v) if !v.is_empty()))
    );
    fx.exec_all(last);
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer)[0].clone();
    let spec = bae_motion::query::attr_spec(&fx.stage, &effect, "param:0014").unwrap();
    assert_eq!(spec.keyframes.len(), 1);
    let mesh = bae_effects::effects::liquify::Mesh::from_value(
        &spec.keyframes[&bae_model::Time::ZERO].value,
    )
    .expect("a keyed mesh");
    assert!(mesh.reach() > 1.0, "warped");
    fx.stage.undo(&fx.author).unwrap();
    assert!(
        bae_motion::query::attr_spec(&fx.stage, &effect, "param:0014")
            .unwrap()
            .keyframes
            .is_empty()
    );
    assert_eq!(
        bae_motion::query::static_value(&fx.stage.prim(&effect).unwrap(), "param:0014"),
        Some(Value::FloatList(vec![]))
    );
}

#[test]
fn browse_lumetri_look_commits_both_ae_selectors_and_owned_cube_in_one_edit() {
    use bae_ui::files::{FilePicker, OpenRequest, SharedFilePicker};
    use std::{
        path::PathBuf,
        time::{Duration, Instant},
    };
    struct Picker(PathBuf);
    impl FilePicker for Picker {
        fn open(&self, req: &OpenRequest) -> Vec<PathBuf> {
            assert_eq!(req.filters[0].1, ["cube"]);
            vec![self.0.clone()]
        }
    }
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"match_name":"ADBE Lumetri","layers":[layer]}),
    );
    let target = bae_motion::effect::effects_of(&fx.stage, &layer)
        .pop()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("user.cube");
    std::fs::write(&file, "LUT_1D_SIZE 2\n0 0 0\n1 1 1\n").unwrap();
    fx.resources.insert(SharedFilePicker::new(Picker(file)));
    let r = fx.handle(Invocation::with_params(
        lut::BROWSE,
        json!({"path":target,"menu":25}),
    ));
    assert!(r.invocations.is_empty());
    let start = Instant::now();
    let mut requests = PanelRequests::default();
    while requests.invocations.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5));
        let id = PanelId::new("effects");
        let mut cx = PanelContext::new(
            &id,
            "Effects",
            &fx.stage,
            &fx.author,
            &fx.resources,
            &mut requests,
        );
        let mut output = fx.ctx.run_ui(RawInput::default(), |ui| {
            lut::poll(ui.ctx(), &mut cx);
        });
        output.textures_delta.clear();
        std::thread::yield_now();
    }
    assert_eq!(requests.invocations.len(), 1);
    assert_eq!(requests.invocations[0].id, "attr.set_many");
    fx.exec_all(requests);
    let effect = fx.stage.prim(&target).unwrap();
    for id in [25, 128] {
        assert_eq!(
            effect.value(&bae_model::effect::param_attr(id)),
            Some(&Value::Int(2))
        );
    }
    assert!(
        matches!(effect.value("param:0126"),Some(Value::Bytes(data)) if data.starts_with(b"user.cube\0"))
    );
}

/// PS Arbitrary Map's Options… takes Photoshop's curves too, as the maps it keeps.
#[test]
fn a_curve_file_becomes_the_maps_of_ps_arbitrary_map() {
    use bae_ui::files::{FilePicker, OpenRequest, SharedFilePicker};
    use std::path::PathBuf;
    struct Picker(PathBuf);
    impl FilePicker for Picker {
        fn open(&self, _: &OpenRequest) -> Vec<PathBuf> {
            vec![self.0.clone()]
        }
    }
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"match_name":"ADBE PS Arbitrary Map","layers":[layer]}),
    );
    let target = bae_motion::effect::effects_of(&fx.stage, &layer)
        .pop()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("darker.acv");
    // Of all three colours: from white to half.
    let curve = bae_effects::CurveSettings::from_value(Some(&Value::FloatList(vec![
        0.0, 0.0, 0.0, 0.0, 1.0, 0.5,
    ])));
    std::fs::write(&file, curve.to_acv()).unwrap();
    fx.resources.insert(SharedFilePicker::new(Picker(file)));
    let attr = bae_model::effect::param_attr(3);
    let mut requests = PanelRequests::default();
    let id = PanelId::new("effects");
    let mut cx = PanelContext::new(
        &id,
        "Effects",
        &fx.stage,
        &fx.author,
        &fx.resources,
        &mut requests,
    );
    let open = Invocation::with_params(
        "motion.effect.curves_open",
        json!({"path": target, "attr": attr, "time": 0, "maps": true}),
    );
    let session = crate::common::session(&fx.resources);
    assert!(crate::actions::handle(&open, &mut cx, &session));
    fx.exec_all(requests);
    let value = fx.stage.prim(&target).unwrap().value(&attr).cloned();
    let maps = bae_effects::CurveSettings::from_value(value.as_ref());
    assert!(maps.is_pencil());
    assert_eq!(maps.to_amp()[255], 128);
}

/// What Save Animation Preset saves with `effects` selected, read back.
fn saved(fx: &Fx, effects: &[PrimPath]) -> crate::presets::Preset {
    use crate::presets::save::to_save;
    let session = fx.resources.get::<SharedSession>().unwrap();
    session.lock().select_effects(effects.to_vec());
    let what = to_save(&fx.stage, session).unwrap();
    let what = bae_motion::preset_save::to_write(&fx.stage, &what.layer, &what.selected).unwrap();
    assert!(what.left_out.is_empty(), "{:?}", what.left_out);
    let defs = |m: &str| crate::effects::definition(m).map(|d| (*d).clone());
    let place = (what.comp.as_str(), what.layer.as_str());
    let bytes = bae_interop_ae::aep::write_ffx(&what.doc, place, &what.parts, &defs).unwrap();
    let read = bae_motion::preset::read_preset(&bytes, &|m| crate::effects::definition(m));
    read.unwrap().into()
}

#[test]
fn animation_presets_save_and_apply_effects_with_their_values() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let out = fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let blur = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
    fx.run(
        "attr.set",
        json!({"path": blur, "attr": "param:0001", "value": {"type": "float", "value": 25.0}}),
    );
    // Save: the layer's effects and their values.
    let preset = saved(&fx, &[blur]);
    assert_eq!(preset.content.effects[0].match_name, "ADBE Gaussian Blur 2");
    assert_eq!(
        preset.content.effects[0].values.get("param:0001"),
        Some(&Value::Float(25.0))
    );
    // Apply to another layer: the effect with the stored value, one step.
    let comp = bae_motion::query::owning_comp(&fx.stage, &layer).unwrap();
    let other = fx.run("layer.create", json!({"comp": comp, "kind": "solid"}));
    let other = PrimPath::new(other["path"].as_str().unwrap()).unwrap();
    let out = fx.run(
        "effect.apply_preset",
        json!({"layers": [other], "effects": preset.content.effects}),
    );
    let applied = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
    let v = fx.stage.prim(&applied).unwrap();
    assert_eq!(
        bae_motion::query::static_value(&v, "param:0001"),
        Some(Value::Float(25.0))
    );
    // Applied from a preset file, then Cmd+Opt+Shift+F on a third layer:
    // the same preset again (AE: Apply Recently Used Animation Preset), and
    // Animation ▸ Recent Animation Presets lists it by name, kept on disk.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Blur 25.baepreset");
    std::fs::write(&file, serde_json::to_vec(&preset).unwrap()).unwrap();
    let recent_file = dir.path().join("recent-presets.json");
    let recent = std::sync::Arc::new(crate::presets::RecentPresets::load(recent_file.clone()));
    fx.resources.insert(recent.clone());
    let mut requests = PanelRequests::default();
    let id = PanelId::new("effects");
    let mut cx = PanelContext::new(
        &id,
        "Effects & Presets",
        &fx.stage,
        &fx.author,
        &fx.resources,
        &mut requests,
    );
    let source = crate::presets::PresetSource::File(file.clone());
    crate::presets::put_on_layers(
        &mut cx,
        std::slice::from_ref(&other),
        &source,
        &preset.content.effects.clone().into(),
    );
    fx.exec_all(requests);
    assert_eq!(recent.names(), ["Blur 25"]);
    let third = fx.run("layer.create", json!({"comp": comp, "kind": "solid"}));
    let third = PrimPath::new(third["path"].as_str().unwrap()).unwrap();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().selected_layers = vec![third.clone()];
    let r = fx.handle(Invocation::new(LAST_PRESET));
    fx.exec_all(r);
    let applied = bae_motion::effect::effects_of(&fx.stage, &third);
    assert_eq!(applied.len(), 1, "one effect on the third layer");
    let v = fx.stage.prim(&applied[0]).unwrap();
    assert_eq!(
        bae_motion::query::static_value(&v, "param:0001"),
        Some(Value::Float(25.0))
    );
    // It is selected now: applied again, the preset takes its place (AE).
    session.lock().sync(&fx.stage);
    assert_eq!(session.lock().selected_effects, applied);
    let r = fx.handle(Invocation::new(LAST_PRESET));
    fx.exec_all(r);
    let again = bae_motion::effect::effects_of(&fx.stage, &third);
    assert_eq!(again.len(), 1);
    assert_ne!(again, applied);
    session.lock().sync(&fx.stage);
    assert_eq!(session.lock().selected_effects, again);
    assert_eq!(
        crate::presets::RecentPresets::load(recent_file).names(),
        ["Blur 25"]
    );
}

/// The text and enabled state users get from the actual panel menu.
fn menu_states(fx: &Fx, panel: &mut dyn Panel) -> Vec<(String, bool, bool)> {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let id = PanelId::new("menu-test");
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700.0, 900.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &id,
            "Panel",
            &fx.stage,
            &fx.author,
            &fx.resources,
            &mut requests,
        );
        panel.menu(ui, &mut cx);
    });
    output.textures_delta.clear();
    let mut nodes = output.platform_output.accesskit_update.unwrap().nodes;
    nodes.sort_by(|(_, a), (_, b)| {
        let y = |node: &egui::accesskit::Node| node.bounds().map_or(0.0, |r| r.y0);
        y(a).total_cmp(&y(b))
    });
    nodes
        .into_iter()
        .filter_map(|(_, n)| {
            let label = n.label()?;
            let zh = if label == "Save Animation Preset..." {
                format!(
                    "{}...",
                    bae_ui::i18n::translation("Save Animation Preset").unwrap()
                )
            } else {
                bae_ui::i18n::translation(label).unwrap_or(label).to_owned()
            };
            Some((
                zh,
                !n.is_disabled(),
                n.toggled() == Some(egui::accesskit::Toggled::True),
            ))
        })
        .collect()
}

#[test]
fn panel_menus_match_chinese_and_selection() {
    let _app = {
        let mut builder = AppBuilder::new();
        builder.add_module(crate::MotionUiModule);
        builder.build()
    };
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let mut browser = browser::EffectsPanel::default();
    fx.run("project.set_settings", json!({"bit_depth": "8"}));
    fx.run(
        "effect.apply",
        json!({"layers":[layer],"match_name":"ADBE Gaussian Blur 2"}),
    );
    // AE 26.2: Save Animation Preset needs selected properties of one layer.
    let save = |fx: &Fx, browser: &mut browser::EffectsPanel| menu_states(fx, browser)[0].1;
    assert!(!save(&fx, &mut browser), "the layer alone");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let other = fx.solid();
    let blur = bae_motion::effect::effects_of(&fx.stage, &layer);
    let tint = fx.apply(&other, "ADBE Tint");
    session
        .lock()
        .select_effects([blur.clone(), vec![tint]].concat());
    assert!(!save(&fx, &mut browser), "effects of two layers");
    session.lock().select_effects(blur);
    let before = menu_states(&fx, &mut browser);
    let expected = [
        ("保存动画预设...", true, false),
        ("浏览预设...", true, false),
        ("类别", true, true),
        (
            if cfg!(target_os = "macos") {
                "查找程序文件夹"
            } else if cfg!(windows) {
                "资源管理器文件夹"
            } else {
                "文件夹"
            },
            true,
            false,
        ),
        ("按字母顺序", true, false),
        ("显示所有颜色深度的效果", false, true),
        ("仅显示 GPU 能够实现的效果", true, false),
        ("显示效果", true, true),
        ("显示动画预设", true, true),
        (
            if cfg!(target_os = "macos") {
                "在 Finder 中显示"
            } else if cfg!(windows) {
                "在资源管理器中显示"
            } else {
                "在文件夹中显示"
            },
            false,
            false,
        ),
        ("添加预设文件夹…", true, false),
        ("刷新列表", true, false),
        ("管理效果...", true, false),
        // BAE's own.
        ("在插件市场里找更多...", true, false),
    ];
    let observed: Vec<_> = before
        .iter()
        .map(|(label, enabled, checked)| (label.as_str(), *enabled, *checked))
        .collect();
    assert_eq!(observed, expected);
    fx.run("project.set_settings", json!({"bit_depth": "32"}));
    assert!(menu_states(&fx, &mut browser).contains(&(
        "显示所有颜色深度的效果".into(),
        true,
        true
    )));
    let tools = crate::tools::SharedTools::default();
    fx.resources.insert(tools.clone());
    let mut brushes = crate::paint_panels::BrushesPanel::default();
    let brush = menu_states(&fx, &mut brushes);
    assert_eq!(brush.len(), 9);
    assert!(
        brush
            .iter()
            .all(|(name, enabled, checked)| !enabled && *checked == (name == "小缩览图"))
    );
    tools.lock().set(crate::tools::Tool::Brush);
    let brush = menu_states(&fx, &mut brushes);
    for (label, enabled) in [
        ("新建画笔...", true),
        ("重命名画笔...", false),
        ("删除画笔", false),
        ("大列表", true),
        ("重置画笔笔尖...", true),
    ] {
        assert!(brush.contains(&(label.into(), enabled, false)), "{label}");
    }
    assert!(menu_states(&fx, &mut crate::paint_panels::PaintPanel::default()).is_empty());
    assert!(
        menu_states(&fx, &mut crate::EffectControlsPanel::default())
            .iter()
            .any(|(label, enabled, _)| label == "显示动画预设" && *enabled)
    );
}

#[test]
fn effect_controls_flyout_uses_only_the_measured_panel_commands() {
    let fx = Fx::new();
    let mut panel = crate::panels::EffectControlsPanel::default();
    let id = PanelId::new("effect_controls");
    let mut requests = PanelRequests::default();
    let mut cx = PanelContext::new(
        &id,
        "Effect Controls",
        &fx.stage,
        &fx.author,
        &fx.resources,
        &mut requests,
    );
    let mut app = AppBuilder::new();
    app.add_module(crate::MotionUiModule);
    let _app = app.build();
    fx.ctx.enable_accesskit();
    let mut out = fx
        .ctx
        .run_ui(Default::default(), |ui| panel.menu(ui, &mut cx));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.unwrap();
    let rows: Vec<_> = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| {
            let label = n.label()?;
            Some((label, !n.is_disabled()))
        })
        .collect();
    assert_eq!(
        rows,
        [
            (bae_ui::tr("Show Animation Presets"), true),
            (bae_ui::tr("Manage Effects..."), true)
        ]
    );
    assert_eq!(
        bae_ui::i18n::translation("Show Animation Presets"),
        Some("显示动画预设")
    );
    assert_eq!(
        bae_ui::i18n::translation("Manage Effects..."),
        Some("管理效果...")
    );
}

/// Effects go only onto layers that take them: a light or camera alone gets
/// AE's message, mixed with others it is left out.
#[test]
fn effects_skip_lights_and_cameras() {
    let _last = last_effect();
    let mut fx = Fx::new();
    let solid = fx.comp_with_layer();
    let comp = fx
        .resources
        .get::<SharedSession>()
        .unwrap()
        .lock()
        .active_comp
        .clone()
        .unwrap();
    let out = fx.run("layer.create", json!({"comp": comp, "kind": "camera"}));
    let camera = PrimPath::new(out["path"].as_str().unwrap()).unwrap();
    let apply = |fx: &Fx, layers: Vec<PrimPath>| {
        fx.resources
            .get::<SharedSession>()
            .unwrap()
            .lock()
            .selected_layers = layers;
        let inv = Invocation::with_params(APPLY, json!({"match_name": "ADBE Gaussian Blur 2"}));
        fx.handle(inv)
            .invocations
            .into_iter()
            .find(|i| i.id == "effect.apply")
            .map(|i| i.params["layers"].clone())
    };
    assert_eq!(apply(&fx, vec![camera.clone()]), None);
    let dialogs = crate::dialogs::shared(&fx.resources);
    assert!(dialogs.lock().open.is_some(), "AE's message");
    dialogs.lock().open = None;
    assert_eq!(
        apply(&fx, vec![camera, solid.clone()]),
        Some(json!([solid]))
    );
}

#[test]
fn delete_removes_the_effect_selected_in_effect_controls() {
    // AE: with an effect selected (its layer too), Edit > Clear removes the
    // effect, not the layer.
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    for _ in 0..2 {
        fx.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": "ADBE Tint"}),
        );
    }
    let effects = bae_motion::effect::effects_of(&fx.stage, &layer);
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().select_effects(vec![effects[0].clone()]);
    assert_eq!(session.lock().selected_layers, std::slice::from_ref(&layer));
    let mut requests = PanelRequests::default();
    {
        let id = PanelId::new("effect_controls");
        let mut cx = PanelContext::new(
            &id,
            "Effect Controls",
            &fx.stage,
            &fx.author,
            &fx.resources,
            &mut requests,
        );
        let delete = Invocation::new(crate::actions::ids::DELETE);
        assert!(crate::actions::handle(&delete, &mut cx, &session));
    }
    fx.exec_all(requests);
    assert!(fx.stage.has_prim(&layer));
    assert_eq!(
        bae_motion::effect::effects_of(&fx.stage, &layer),
        [effects[1].clone()]
    );
}

/// Animation ▸ Browse Presets… (AE opens Bridge on the presets): the Effects
/// & Presets panel comes up with * Animation Presets open and unfiltered.
#[test]
fn browse_presets_opens_the_animation_presets() {
    let fx = Fx::new();
    let mut panel = browser::EffectsPanel::default();
    let user_presets = |fx: &Fx, panel: &mut browser::EffectsPanel| {
        drawn_texts(fx, panel)
            .iter()
            .any(|t| t == bae_ui::tr("User Presets"))
    };
    assert!(!user_presets(&fx, &mut panel), "closed at first");
    let mut requests = PanelRequests::default();
    let id = PanelId::new("timeline");
    let mut cx = PanelContext::new(
        &id,
        "Timeline",
        &fx.stage,
        &fx.author,
        &fx.resources,
        &mut requests,
    );
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    assert!(crate::actions::handle(
        &Invocation::new(crate::actions::ids::BROWSE_PRESETS),
        &mut cx,
        &session,
    ));
    assert_eq!(requests.open, vec![PanelId::new("effects")]);
    assert!(user_presets(&fx, &mut panel));
}

/// The presets that come with the After Effects installed here are listed in
/// its folders, before anything is read; without After Effects there is no
/// such group. The user's own folders are listed too. Double-clicked, a
/// preset goes on the selected layer.
#[test]
fn after_effects_presets_are_listed_in_their_folders() {
    use crate::presets::PresetIndex;
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let preset = saved(&fx, &[blur]);
    let preset = serde_json::to_vec(&preset).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (ae, user) = (dir.path().join("ae"), dir.path().join("user"));
    for (file, bytes) in [
        (ae.join("Text/Animate In/Blur In.baepreset"), &preset[..]),
        (ae.join("Text/Text Loose.ffx"), b"not read yet"),
        (ae.join("(Off)/Hidden.ffx"), b""),
        (user.join("Mine/Deep.baepreset"), &preset[..]),
        (user.join("Top.baepreset"), &preset[..]),
    ] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    // The user's own in After Effects' documents, one of them in both places;
    // an older version that has one preset the newer does not.
    let (own, older) = (dir.path().join("documents"), dir.path().join("older"));
    for file in [
        own.join("自己的.ffx"),
        own.join("Top.baepreset"),
        older.join("Text/Text Loose.ffx"),
        older.join("Gone.ffx"),
    ] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"not read yet").unwrap();
    }
    let index = |ae: Option<std::path::PathBuf>| {
        let folder = |app: &str, path: &std::path::Path, own| bae_aex::PresetFolder {
            app: app.to_owned(),
            path: path.to_owned(),
            own,
        };
        let folders: Vec<_> = ae
            .into_iter()
            .flat_map(|ae| {
                [
                    folder("After Effects 2026", &own, true),
                    folder("After Effects 2026", &ae, false),
                    folder("After Effects 2025", &older, false),
                ]
            })
            .collect();
        let find = Box::new(move || folders.clone());
        let index = std::sync::Arc::new(PresetIndex::new(user.clone(), find));
        index.scan();
        index
    };
    let session = fx.resources.get::<SharedSession>().unwrap().clone();

    // Without After Effects.
    fx.resources.insert(index(None));
    let mut panel = browser::EffectsPanel::default();
    session.lock().browse_presets = true;
    let texts = drawn_texts(&fx, &mut panel);
    assert!(!texts.iter().any(|t| t.starts_with("After Effects")));

    fx.resources.insert(index(Some(ae)));
    let find = |fx: &Fx, panel: &mut browser::EffectsPanel, label: &str| -> Option<Pos2> {
        let (_, out) = fx.frame_with_input("effects", panel, Vec::new());
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
    };
    let click = |fx: &mut Fx, panel: &mut browser::EffectsPanel, label: &str| {
        let pos = find(fx, panel, label).unwrap_or_else(|| panic!("{label} is not shown"));
        for pressed in [true, false] {
            let event = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let events = vec![egui::Event::PointerMoved(pos), event];
            let (requests, _) = fx.frame_with_input("effects", panel, events);
            fx.exec_all(requests);
        }
    };
    click(&mut fx, &mut panel, "After Effects 2026");
    assert!(find(&fx, &mut panel, "(Off)").is_none());
    click(&mut fx, &mut panel, "Text");
    assert!(find(&fx, &mut panel, "Text Loose").is_some());
    assert!(find(&fx, &mut panel, "Blur In").is_none());
    click(&mut fx, &mut panel, "Animate In");
    // (`saved` selected the blur: the preset's would take its place.)
    session.lock().selected_effects.clear();
    for _ in 0..2 {
        click(&mut fx, &mut panel, "Blur In");
    }
    assert_eq!(bae_motion::effect::effects_of(&fx.stage, &layer).len(), 2);

    click(&mut fx, &mut panel, "User Presets");
    let tops = drawn_texts(&fx, &mut panel);
    assert_eq!(tops.iter().filter(|t| *t == "Top").count(), 1);
    assert!(find(&fx, &mut panel, "自己的").is_some());
    click(&mut fx, &mut panel, "Mine");
    assert!(find(&fx, &mut panel, "Deep").is_some());

    click(&mut fx, &mut panel, "After Effects 2025");
    assert!(find(&fx, &mut panel, "Gone").is_some());
    // (The newer one's folder and the effects' category.)
    let texts = drawn_texts(&fx, &mut panel);
    assert_eq!(texts.iter().filter(|t| *t == "Text").count(), 2);
}

/// The presets of plug-ins are among the user's own, in a folder with the plug-in's name, and
/// they come and go with it.
#[test]
fn presets_of_plug_ins_are_listed_in_a_folder_with_their_name() {
    use crate::presets::PresetIndex;
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("Presets");
    let plug_in = dir.path().join("org.example.moves/in.baepreset");
    for file in [&user.join("Top.baepreset"), &plug_in] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "{}").unwrap();
    }
    let loaded = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let plugged = loaded.clone();
    let index = PresetIndex::with_plugged(
        user,
        Box::new(Vec::new),
        Box::new(move || plugged.lock().unwrap().clone()),
    );
    let listed = || -> Vec<(String, String)> {
        index.scan();
        let entries = index.entries();
        let named = entries.iter().map(|e| (e.folder.clone(), e.name.clone()));
        named.collect()
    };
    let top = (String::new(), "Top".to_owned());
    assert_eq!(listed(), std::slice::from_ref(&top));
    let moves = ("Moves".to_owned(), "Slide In".to_owned());
    let slide = |name: &str, also: &str| crate::presets::PluggedPreset {
        plugin: moves.0.clone(),
        name: name.into(),
        also: also.into(),
        path: plug_in.clone(),
    };
    *loaded.lock().unwrap() = vec![slide(&moves.1, "")];
    assert_eq!(listed(), [top.clone(), moves.clone()]);
    // In Chinese it is called otherwise at once, and is found by its English name, too.
    *loaded.lock().unwrap() = vec![slide("滑入", "Slide In")];
    assert_eq!(listed(), [top.clone(), (moves.0.clone(), "滑入".into())]);
    let entries = index.entries();
    let finds = |text: &str| entries.iter().filter(|e| e.find.contains(text)).count();
    assert_eq!((finds("滑入"), finds("slide in")), (1, 1));
    loaded.lock().unwrap().clear();
    assert_eq!(listed(), [top]);
}

/// A search leaves the headings away that have nothing below them, as in AE.
#[test]
fn a_search_shows_no_empty_folders_of_presets() {
    use crate::presets::PresetIndex;
    let mut fx = Fx::new();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Qwxz.baepreset"), "{}").unwrap();
    let index = PresetIndex::with_plugged(
        dir.path().to_path_buf(),
        Box::new(Vec::new),
        Box::new(Vec::new),
    );
    index.scan();
    fx.resources.insert(std::sync::Arc::new(index));
    let mut panel = browser::EffectsPanel::default();
    let mut shown = |search: &str| {
        panel.search(search);
        let texts = drawn_texts(&fx, &mut panel);
        ["* Animation Presets", "User Presets"].map(|t| texts.iter().any(|s| s == bae_ui::tr(t)))
    };
    assert_eq!(shown(""), [true, false], "closed at first");
    assert_eq!(shown("qwxz"), [true, true]);
    assert_eq!(shown("soft focus entrance"), [true, false]);
    assert_eq!(shown("gaussian blur"), [false, false]);
}

/// What a search found can be folded all the same: its heading stays, until another search.
#[test]
fn a_folder_a_search_found_folds_and_keeps_its_heading() {
    use crate::presets::PresetIndex;
    let mut fx = Fx::new();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Qwxz.baepreset"), "{}").unwrap();
    let index = PresetIndex::with_plugged(
        dir.path().to_path_buf(),
        Box::new(Vec::new),
        Box::new(Vec::new),
    );
    index.scan();
    fx.resources.insert(std::sync::Arc::new(index));
    let mut panel = browser::EffectsPanel::default();
    let at = |fx: &Fx, panel: &mut browser::EffectsPanel, label: &str| -> Option<Pos2> {
        let (_, out) = fx.frame_with_input("effects", panel, Vec::new());
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
    };
    let heading = bae_ui::tr("User Presets");
    panel.search("qwx");
    assert!(at(&fx, &mut panel, "Qwxz").is_some());
    let pos = at(&fx, &mut panel, heading).unwrap();
    for pressed in [true, false] {
        let event = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let events = vec![egui::Event::PointerMoved(pos), event];
        fx.frame_with_input("effects", &mut panel, events);
    }
    assert!(at(&fx, &mut panel, "Qwxz").is_none());
    assert!(at(&fx, &mut panel, heading).is_some());
    panel.search("qwxz");
    assert!(at(&fx, &mut panel, "Qwxz").is_some());
    panel.search("gaussian blur");
    assert!(at(&fx, &mut panel, heading).is_none());
}

/// Somebody with a script tool types into the search field of a narrow panel, letter by letter.
/// The line that says where the script is was wider than the panel: the dock then scrolls it
/// sideways, what is in it has other ids, and the field lost the keyboard after one letter.
#[test]
fn who_searches_for_a_script_goes_on_typing() {
    const WIDTH: f32 = 260.0;
    // (So high that all is drawn: a single letter finds a good deal, and the scripts are below it.)
    const HEIGHT: f32 = 20_000.0;
    let mut fx = Fx::new();
    let tool = |name: &str, find: &str| browser::PluggedTool {
        name: name.into(),
        find: find.into(),
        place: "Script: Animation > Script Tools, and some more to be wider".into(),
        button: "Run".into(),
        does: Invocation::new("script.org.example.stagger.go"),
    };
    let tools = [
        tool("Stagger Down by One Frame, risen in", "Stagger, rise in"),
        tool("错开图层，一层比一层晚一帧，直到最后一层", "错开图层"),
    ];
    let tools = browser::PluggedTools(Box::new(move || tools.to_vec()));
    fx.resources.insert(tools);
    let mut panel = browser::EffectsPanel::default();
    // As the dock draws it: once the contents were too wide they scroll sideways, and go on so.
    let mut sideways = false;
    let mut draw = |events: Vec<egui::Event>, force: bool| -> (f32, Vec<String>) {
        sideways |= force;
        let mut requests = PanelRequests::default();
        let id = PanelId::new("effects");
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, HEIGHT))),
            events,
            ..Default::default()
        };
        let mut wide = 0.0;
        let mut out = fx.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "effects",
                &fx.stage,
                &fx.author,
                &fx.resources,
                &mut requests,
            );
            wide = if sideways {
                let area = egui::ScrollArea::horizontal().auto_shrink([false, false]);
                (area.show(ui, |ui| panel.ui(ui, &mut cx)).content_size).x
            } else {
                panel.ui(ui, &mut cx);
                ui.min_rect().width()
            };
        });
        out.textures_delta.clear();
        sideways |= wide > WIDTH + 0.5;
        let texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        });
        (wide, texts.collect())
    };
    let at = pos2(60.0, 12.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    draw(Vec::new(), false);
    draw(vec![egui::Event::PointerMoved(at), button(true)], false);
    draw(vec![button(false)], false);
    let has = |texts: &[String], start: &str| texts.iter().any(|t| t.starts_with(start));
    for (word, found) in [("Rise In", "Stagger"), ("错开图层", "错开图层，")] {
        let mut typed = String::new();
        for letter in word.chars() {
            typed.push(letter);
            draw(vec![egui::Event::Text(letter.into())], false);
            let (wide, texts) = draw(Vec::new(), false);
            assert!(texts.contains(&typed), "{typed} is not in {texts:?}");
            assert!(has(&texts, found) && has(&texts, "Script: "), "{texts:?}");
            assert!(texts.iter().any(|t| t == "Run"), "{texts:?}");
            assert!(wide <= WIDTH + 0.5, "{typed}: {wide} of {WIDTH}");
            assert!(fx.ctx.text_edit_focused(), "after {typed}");
        }
        for _ in word.chars() {
            let key = egui::Key::Backspace;
            draw(
                vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                false,
            );
        }
    }
    // Something else can be too wide: it is the same field all the same.
    draw(vec![egui::Event::Text("R".into())], false);
    draw(Vec::new(), true);
    draw(vec![egui::Event::Text("ise".into())], true);
    let (_, texts) = draw(Vec::new(), true);
    assert!(texts.contains(&"Rise".to_owned()), "{texts:?}");
}

/// Scripts of plug-ins are no effects: a search for one says where it is and runs it. The way to
/// the market takes the word along.
#[test]
fn a_search_says_where_scripts_are_and_goes_on_in_the_market() {
    let mut fx = Fx::new();
    fx.comp_with_layer();
    let place = "Script: Animation > Script Tools";
    let tool = browser::PluggedTool {
        name: "Stagger Layers".into(),
        find: "Stagger Layers\n错开图层".into(),
        place: place.into(),
        button: "Run".into(),
        does: Invocation::new("script.org.example.stagger.go"),
    };
    let tools = browser::PluggedTools(Box::new(move || vec![tool.clone()]));
    fx.resources.insert(tools);
    let mut panel = browser::EffectsPanel::default();
    let has = |texts: &[String], text: &str| texts.iter().any(|t| t == text);
    assert!(!has(&drawn_texts(&fx, &mut panel), "Stagger Layers"));
    panel.search("错开");
    let texts = drawn_texts(&fx, &mut panel);
    assert!(
        has(&texts, "Stagger Layers") && has(&texts, place),
        "{texts:?}"
    );
    let mut click = |text: &str| -> Vec<Invocation> {
        let (_, out) = fx.frame_with_input("effects", &mut panel, Vec::new());
        let pos = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == text => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        });
        let pos = pos.unwrap_or_else(|| panic!("no {text}"));
        let mut asked = Vec::new();
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let events = vec![egui::Event::PointerMoved(pos), button];
            let (requests, _) = fx.frame_with_input("effects", &mut panel, events);
            asked.extend(requests.invocations);
        }
        asked
    };
    assert_eq!(click("Run")[0].id, "script.org.example.stagger.go");
    let market = click("Find More in the Plug-in Market...");
    assert_eq!(market[0].params["id"], bae_ui::PLUGIN_MARKET);
    assert_eq!(market[0].params["search"], "错开");
}

/// There can be thousands of presets: the panel lays out the ones in sight, and those further
/// down are there when it is scrolled.
#[test]
fn presets_out_of_sight_are_not_laid_out() {
    use crate::presets::PresetIndex;
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let preset = saved(&fx, &[blur]);
    let preset = serde_json::to_vec(&preset).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for n in 0..600 {
        std::fs::write(dir.path().join(format!("Preset {n:03}.baepreset")), &preset).unwrap();
    }
    let index = PresetIndex::new(dir.path().to_owned(), Box::new(Vec::new));
    index.scan();
    fx.resources.insert(std::sync::Arc::new(index));
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().browse_presets = true;
    let mut panel = browser::EffectsPanel::default();
    let mut frames = |events: Vec<egui::Event>, more: usize| -> Vec<(String, Pos2)> {
        let (_, mut out) = fx.frame_with_input("effects", &mut panel, events);
        for _ in 0..more {
            (_, out) = fx.frame_with_input("effects", &mut panel, Vec::new());
        }
        let texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                t.visual_bounding_rect().center(),
            )),
            _ => None,
        });
        texts.collect()
    };
    // The group they are in is closed at first.
    let group = frames(Vec::new(), 1);
    let pos = group.iter().find(|(t, _)| t == "User Presets").unwrap().1;
    for pressed in [true, false] {
        // (At once: a button held for a second is no click.)
        let button = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frames(vec![egui::Event::PointerMoved(pos), button], 0);
    }
    let mut shown = |events| -> Vec<String> {
        let texts = frames(events, 60).into_iter().map(|(t, _)| t);
        texts.filter(|t| t.starts_with("Preset ")).collect()
    };
    let top = shown(Vec::new());
    assert!(top.contains(&"Preset 000".to_owned()), "{top:?}");
    assert!((3..100).contains(&top.len()), "{} rows", top.len());
    let end = shown(vec![
        egui::Event::PointerMoved(egui::pos2(100.0, 200.0)),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -100_000.0),
            phase: egui::TouchPhase::Move,
            modifiers: Default::default(),
        },
    ]);
    assert!(end.contains(&"Preset 599".to_owned()), "{end:?}");
    assert!((3..100).contains(&end.len()), "{} rows", end.len());
}

/// An effect found by typing and dragged away: the search field has the keys no more, so
/// Ctrl+Z takes back the effect and not the text.
#[test]
fn dragging_an_effect_ends_typing_in_the_search_field() {
    let mut fx = Fx::new();
    fx.comp_with_layer();
    let mut panel = browser::EffectsPanel::default();
    let place = |fx: &Fx, panel: &mut browser::EffectsPanel, label: &str| -> Pos2 {
        let (_, out) = fx.frame_with_input("effects", panel, Vec::new());
        let mut texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        });
        // The row is below the field, which may say the same.
        texts
            .next_back()
            .unwrap_or_else(|| panic!("{label} is not shown"))
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let field = place(&fx, &mut panel, "Search");
    fx.frame_with_input(
        "effects",
        &mut panel,
        vec![egui::Event::PointerMoved(field)],
    );
    fx.frame_with_input("effects", &mut panel, vec![button(field, true)]);
    fx.frame_with_input("effects", &mut panel, vec![button(field, false)]);
    let typed = vec![egui::Event::Text("Tint".into())];
    fx.frame_with_input("effects", &mut panel, typed);
    assert!(fx.ctx.text_edit_focused());

    let row = place(&fx, &mut panel, "Tint");
    assert!(row.y > field.y + 20.0);
    fx.frame_with_input("effects", &mut panel, vec![egui::Event::PointerMoved(row)]);
    fx.frame_with_input("effects", &mut panel, vec![button(row, true)]);
    for step in 1..4 {
        let to = row - vec2(20.0 * step as f32, 0.0);
        fx.frame_with_input("effects", &mut panel, vec![egui::Event::PointerMoved(to)]);
    }
    assert!(egui::DragAndDrop::has_any_payload(&fx.ctx), "it is dragged");
    assert!(!fx.ctx.text_edit_focused());
}

impl Fx {
    /// An edit action (Copy, Paste …) with Effect Controls in front, its
    /// commands run, the session caught up (the new effects selected).
    fn edit(&mut self, id: &str) {
        self.invoke(Invocation::new(id));
    }

    fn invoke(&mut self, inv: Invocation) {
        let session = self.resources.get::<SharedSession>().unwrap().clone();
        let mut requests = PanelRequests::default();
        {
            let pid = PanelId::new("effect_controls");
            let mut cx = PanelContext::new(
                &pid,
                "Effect Controls",
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            assert!(crate::actions::handle(&inv, &mut cx, &session));
        }
        self.exec_all(requests);
        session.lock().sync(&self.stage);
    }

    fn apply(&mut self, layer: &PrimPath, match_name: &str) -> PrimPath {
        let out = self.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": match_name}),
        );
        PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap()
    }

    /// The layer's effects as "name" (and "*" when selected).
    fn stack(&self, layer: &PrimPath) -> Vec<String> {
        let session = self.resources.get::<SharedSession>().unwrap().clone();
        let s = session.lock();
        bae_motion::effect::effects_of(&self.stage, layer)
            .iter()
            .map(|e| {
                let name = bae_motion::query::display_name_of(&self.stage, e);
                if s.selected_effects.contains(e) {
                    format!("{name}*")
                } else {
                    name
                }
            })
            .collect()
    }

    fn solid(&mut self) -> PrimPath {
        let comp = self
            .resources
            .get::<SharedSession>()
            .unwrap()
            .lock()
            .active_comp
            .clone()
            .unwrap();
        let out = self.run("layer.create", json!({"comp": comp, "kind": "solid"}));
        PrimPath::new(out["path"].as_str().unwrap()).unwrap()
    }
}

/// AE 26.2 (docs/reference/ae/interaction/effects-selection-clipboard.md):
/// a click selects one effect, Cmd toggles, Shift selects the range from the
/// last plain click (instead of the selection), a click on one of several
/// selected keeps them; the Timeline rows follow.
#[test]
fn effects_select_with_click_cmd_and_shift_like_ae() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let [blur, tint, fill, invert] = [
        "ADBE Gaussian Blur 2",
        "ADBE Tint",
        "ADBE Fill",
        "ADBE Invert",
    ]
    .map(|m| fx.apply(&layer, m));
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let click =
        |e: &PrimPath, mods: egui::Modifiers| session.lock().click_effect(&fx.stage, e, mods);
    let selected = || session.lock().selected_effects.clone();
    click(&blur, egui::Modifiers::NONE);
    assert_eq!(selected(), std::slice::from_ref(&blur));
    click(&fill, egui::Modifiers::SHIFT);
    assert_eq!(selected(), [blur.clone(), tint.clone(), fill.clone()]);
    click(&tint, egui::Modifiers::SHIFT);
    assert_eq!(
        selected(),
        [blur.clone(), tint.clone()],
        "the range from the anchor, not added"
    );
    click(&invert, egui::Modifiers::COMMAND);
    assert_eq!(selected(), [blur.clone(), tint.clone(), invert.clone()]);
    click(&tint, egui::Modifiers::NONE);
    assert_eq!(selected().len(), 3, "a click on one of several keeps them");
    click(&tint, egui::Modifiers::COMMAND);
    assert_eq!(selected(), [blur.clone(), invert.clone()]);
    // The Timeline's effect rows are the same selection; Delete removes the
    // effects, not the layer.
    let groups = session.lock().selected_groups.clone();
    assert_eq!(
        groups,
        [format!("{layer}#{blur}"), format!("{layer}#{invert}")]
    );
    fx.edit(crate::actions::ids::DELETE);
    assert!(fx.stage.has_prim(&layer));
    assert_eq!(fx.stack(&layer), ["Tint", "Fill"]);
}

/// AE 26 (docs/reference/ae/interaction/empty-places.md): a click below the
/// effects or left of what is in their rows deselects them, and the layer stays;
/// with Shift or Cmd/Ctrl nothing changes, and beside a value nothing either.
#[test]
fn right_click_in_effect_controls_adds_to_the_displayed_layer() {
    use egui::{Event, PointerButton};
    let _turn = last_effect();
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let other = fx.solid();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let read_only = bae_ui::read_only::ProjectReadOnly::default();
    fx.resources.insert(read_only.clone());
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    panel.set_locked(true);

    // First effect, another below it, and a disabled choice in a read-only project.
    for count in 0..=2 {
        read_only.set(count == 2);
        session.lock().selected_layers = vec![other.clone()];
        let mut frame = |events| fx.frame_with_input("effect_controls", &mut panel, events);
        let blank = pos2(150.0, 250.0);
        frame(vec![Event::PointerMoved(blank)]);
        for pressed in [true, false] {
            frame(vec![Event::PointerButton {
                pos: blank,
                button: PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        let mut requests = PanelRequests::default();
        for title in ["Blur & Sharpen", "Gaussian Blur"] {
            frame(vec![]);
            let (_, out) = frame(vec![]);
            let at = out.shapes.iter().rev().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == bae_ui::tr(title) => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            });
            let at = at.unwrap_or_else(|| panic!("no {title} with {count} effects"));
            frame(vec![Event::PointerMoved(at)]);
            for events in click(at) {
                requests = frame(events).0;
            }
        }
        if count == 2 {
            assert!(requests.invocations.is_empty());
        } else {
            assert_eq!(
                requests.invocations[0].params["match_name"],
                "ADBE Gaussian Blur 2"
            );
            fx.exec_all(requests);
        }
        assert_eq!(fx.stack(&layer).len(), (count + 1).min(2));
        assert!(fx.stack(&other).is_empty());
    }
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(fx.stack(&layer).len(), 1);
}

#[test]
fn an_empty_place_of_effect_controls_deselects_the_effects_alone() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let fill = fx.apply(&layer, "ADBE Fill");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let mut panel = crate::EffectControlsPanel::default();
    let id = PanelId::new("effect_controls");
    let mut time = 0.0;
    let mut frame = |fx: &Fx, events: Vec<egui::Event>, modifiers: egui::Modifiers| {
        let mut requests = PanelRequests::default();
        let mut all = vec![egui::Event::ModifiersChanged(modifiers)];
        all.extend(events);
        time += 1.0 / 60.0;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 700.0))),
            events: all,
            time: Some(time),
            ..Default::default()
        };
        let mut out = fx.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "effect_controls",
                &fx.stage,
                &fx.author,
                &fx.resources,
                &mut requests,
            );
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        assert!(
            requests.invocations.is_empty(),
            "{:?}",
            requests.invocations
        );
    };
    let none = egui::Modifiers::NONE;
    let row = pos2(5.0, 60.0);
    let below = pos2(150.0, 600.0);
    for (at, mods, left) in [
        (row, none, 0),
        (below, none, 0),
        (below, egui::Modifiers::SHIFT, 1),
        (below, egui::Modifiers::COMMAND, 1),
        (pos2(295.0, 60.0), none, 1),
    ] {
        session.lock().select_effects(vec![fill.clone()]);
        frame(&fx, Vec::new(), none);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: mods,
        };
        frame(&fx, vec![egui::Event::PointerMoved(at)], mods);
        frame(&fx, vec![button(true)], mods);
        frame(&fx, vec![button(false)], mods);
        let (effects, layers) = {
            let s = session.lock();
            (s.selected_effects.len(), s.selected_layers.clone())
        };
        assert_eq!(effects, left, "{at:?} {mods:?}");
        assert_eq!(layers, vec![layer.clone()], "{at:?}");
    }
}

#[test]
fn select_all_in_effect_controls_selects_the_layers_effects() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effects: Vec<PrimPath> = ["ADBE Tint", "ADBE Fill"]
        .iter()
        .map(|m| fx.apply(&layer, m))
        .collect();
    let mut panel = crate::panels::EffectControlsPanel::default();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let mut requests = PanelRequests::default();
    let id = PanelId::new("effect_controls");
    let mut cx = PanelContext::new(
        &id,
        "Effect Controls",
        &fx.stage,
        &fx.author,
        &fx.resources,
        &mut requests,
    );
    assert!(panel.on_action(&Invocation::new(crate::actions::ids::SELECT_ALL), &mut cx));
    assert_eq!(session.lock().selected_effects, effects);
}

#[test]
fn dragging_fx_changes_only_the_initial_effect_in_controls() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effects = ["ADBE Tint", "ADBE Fill", "ADBE Invert"].map(|name| fx.apply(&layer, name));
    let mut panel = crate::EffectControlsPanel::default();
    let kind = "effect_controls";
    fx.frame(kind, &mut panel);
    let (_, out) = fx.frame_with_input(kind, &mut panel, vec![]);
    let slots: Vec<_> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r)
                if r.rect.size() == vec2(14., 14.) && r.corner_radius == 2.0.into() =>
            {
                Some(r.rect.center())
            }
            _ => None,
        })
        .collect();
    assert_eq!(slots.len(), 3);
    let [press, release] = click(slots[0]);
    for events in [
        press,
        vec![egui::Event::PointerMoved(slots[2])],
        vec![egui::Event::PointerMoved(slots[0])],
        release,
    ] {
        let (requests, _) = fx.frame_with_input(kind, &mut panel, events);
        fx.exec_all(requests);
    }
    let read = |fx: &Fx| {
        effects.each_ref().map(|e| {
            bae_motion::query::static_value(&fx.stage.prim(e).unwrap(), "enabled")
                != Some(Value::Bool(false))
        })
    };
    assert_eq!(read(&fx), [false, true, true]);
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(read(&fx), [true; 3]);
}

#[test]
fn twirl_and_fx_switch_apply_to_every_selected_effect() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effects: Vec<PrimPath> = ["ADBE Tint", "ADBE Fill"]
        .iter()
        .map(|m| fx.apply(&layer, m))
        .collect();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().selected_effects = effects.clone();
    let mut panel = crate::EffectControlsPanel::default();
    let kind = "effect_controls";
    fx.frame(kind, &mut panel);
    let (_, out) = fx.frame_with_input(kind, &mut panel, Vec::new());
    let fx_box = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Rect(r)
                if r.rect.width() == 14.0
                    && r.rect.height() == 14.0
                    && r.corner_radius == 2.0.into() =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .expect("first effect's fx box");
    let click = |fx: &mut Fx, panel: &mut crate::EffectControlsPanel, pos: Pos2| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut last = PanelRequests::default();
        for event in [egui::Event::PointerMoved(pos), button(true), button(false)] {
            last = fx.frame_with_input(kind, panel, vec![event]).0;
        }
        fx.exec_all(last);
    };
    // The fx switch disables every selected effect in one command.
    click(&mut fx, &mut panel, fx_box.center());
    for e in &effects {
        assert_eq!(
            bae_motion::query::static_value(&fx.stage.prim(e).unwrap(), "enabled"),
            Some(Value::Bool(false)),
            "{e} disabled"
        );
    }
    // The disclosure arrow collapses every selected effect.
    click(&mut fx, &mut panel, Pos2::new(9.0, fx_box.center().y));
    for e in &effects {
        assert!(!panel.controls.is_open(e), "{e} collapsed");
    }
}

/// Copy two effects (values, keyframes, expressions), paste onto two layers:
/// at the bottom of each, renamed where the name is taken, the pasted ones
/// selected; the expression is not rewritten; one undo step.
#[test]
fn copied_effects_paste_at_the_bottom_of_every_selected_layer() {
    let mut fx = Fx::new();
    let a = fx.comp_with_layer();
    let blur = fx.apply(&a, "ADBE Gaussian Blur 2");
    let tint = fx.apply(&a, "ADBE Tint");
    let blurriness = bae_model::effect::param_attr(1);
    for (time, v) in [(0, 5.0), (705_600_000, 20.0)] {
        let key = serde_json::to_value(bae_model::Keyframe::linear(v)).unwrap();
        fx.run(
            "key.set",
            json!({"path": blur, "attr": blurriness, "time": time, "keyframe": key}),
        );
    }
    let expr = "effect(\"Gaussian Blur\")(\"Blurriness\")";
    fx.run(
        "attr.set_expression",
        json!({"path": tint, "attr": bae_model::effect::param_attr(3), "source": expr}),
    );
    let b = fx.solid();
    let c = fx.solid();
    fx.apply(&b, "ADBE Gaussian Blur 2");
    fx.apply(&b, "ADBE Fill");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session
        .lock()
        .select_effects(vec![blur.clone(), tint.clone()]);
    fx.edit(crate::actions::ids::COPY);
    {
        let mut s = session.lock();
        s.select_effects(Vec::new());
        s.selected_layers = vec![b.clone(), c.clone()];
    }
    let undo_depth = fx.stage.undo_label(&fx.author).map(str::to_owned);
    fx.edit(crate::actions::ids::PASTE);
    assert_eq!(
        fx.stack(&b),
        ["Gaussian Blur", "Fill", "Gaussian Blur 2*", "Tint*"]
    );
    assert_eq!(fx.stack(&c), ["Gaussian Blur*", "Tint*"]);
    let pasted = bae_motion::effect::effects_of(&fx.stage, &b);
    let keys = fx
        .stage
        .sublayer(&bae_model::SublayerId::root())
        .unwrap()
        .attr(&pasted[2], &blurriness)
        .unwrap()
        .keyframes
        .len();
    assert_eq!(keys, 2, "keyframes come along");
    let pasted_expr = fx
        .stage
        .sublayer(&bae_model::SublayerId::root())
        .unwrap()
        .attr(&pasted[3], &bae_model::effect::param_attr(3))
        .and_then(|a| a.expression.as_ref())
        .map(|e| e.source.clone());
    assert_eq!(
        pasted_expr.as_deref(),
        Some(expr),
        "the expression is not rewritten"
    );
    // One step takes it back from both layers.
    assert_eq!(fx.stage.undo_label(&fx.author), Some("Paste"));
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(fx.stack(&b).len(), 2);
    assert!(fx.stack(&c).is_empty());
    assert_eq!(
        fx.stage.undo_label(&fx.author).map(str::to_owned),
        undo_depth
    );
}

/// A selected effect of the same kind is replaced in place; a single copied
/// effect replaces the layer's only one of its kind, two or more get one
/// more.
#[test]
fn pasted_effects_replace_a_selected_or_only_effect_of_their_kind() {
    let mut fx = Fx::new();
    let a = fx.comp_with_layer();
    let blur = fx.apply(&a, "ADBE Gaussian Blur 2");
    let tint = fx.apply(&a, "ADBE Tint");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session
        .lock()
        .select_effects(vec![blur.clone(), tint.clone()]);
    fx.edit(crate::actions::ids::COPY);
    let b = fx.solid();
    fx.apply(&b, "ADBE Invert");
    let target = fx.apply(&b, "ADBE Gaussian Blur 2");
    fx.apply(&b, "ADBE Fill");
    session.lock().select_effects(vec![target]);
    fx.edit(crate::actions::ids::PASTE);
    assert_eq!(fx.stack(&b), ["Invert", "Gaussian Blur*", "Fill", "Tint*"]);

    // One copied effect.
    session.lock().select_effects(vec![blur.clone()]);
    fx.edit(crate::actions::ids::COPY);
    let one = fx.solid();
    fx.apply(&one, "ADBE Gaussian Blur 2");
    fx.apply(&one, "ADBE Fill");
    let two = fx.solid();
    fx.apply(&two, "ADBE Gaussian Blur 2");
    fx.apply(&two, "ADBE Gaussian Blur 2");
    {
        let mut s = session.lock();
        s.select_effects(Vec::new());
        s.selected_layers = vec![one.clone(), two.clone()];
    }
    fx.edit(crate::actions::ids::PASTE);
    assert_eq!(fx.stack(&one), ["Gaussian Blur*", "Fill"]);
    assert_eq!(
        fx.stack(&two),
        ["Gaussian Blur", "Gaussian Blur 2", "Gaussian Blur 3*"]
    );
}

#[test]
fn pasted_puppet_keeps_the_source_trace_even_if_copy_preceded_readback() {
    let mut fx = Fx::new();
    let a = fx.comp_with_layer();
    let out = fx.run("puppet.add_pin", json!({"layer":a,"at":[1.,1.]}));
    let source = PrimPath::new(out["effect"].as_str().unwrap()).unwrap();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().select_effects(vec![source.clone()]);
    fx.edit(crate::actions::ids::COPY);
    let outline = bae_anim::puppet::Mask::from_alpha(
        bae_anim::glam::DVec2::ZERO,
        1.,
        2,
        2,
        &[1., 0., 1., 1.],
    )
    .to_value();
    fx.run(
        "puppet.set_mesh",
        json!({"effect":source,"outlines":outline}),
    );
    for _ in 0..2 {
        let b = fx.solid();
        {
            let mut s = session.lock();
            s.select_effects(Vec::new());
            s.selected_layers = vec![b.clone()];
        }
        fx.edit(crate::actions::ids::PASTE);
        let target = bae_motion::puppet::effect_on(&fx.stage, &b).unwrap();
        let key = bae_model::effect::param_attr(6);
        assert_eq!(fx.stage.prim(&target).unwrap().value(&key), Some(&outline));
        // A later edit to the source must not replace the completed copy.
        fx.run(
            "puppet.set_mesh",
            json!({"effect":source,"outlines":Value::FloatList(vec![])}),
        );
    }
}

/// Duplicate: each copy right below its original, numbered, the copies
/// selected; Cut takes them away for a paste elsewhere.
#[test]
fn duplicate_and_cut_act_on_the_selected_effects() {
    let mut fx = Fx::new();
    let a = fx.comp_with_layer();
    let blur = fx.apply(&a, "ADBE Gaussian Blur 2");
    let tint = fx.apply(&a, "ADBE Tint");
    let fill = fx.apply(&a, "ADBE Fill");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session
        .lock()
        .select_effects(vec![blur.clone(), fill.clone()]);
    fx.edit(crate::actions::ids::DUPLICATE);
    assert_eq!(
        fx.stack(&a),
        [
            "Gaussian Blur",
            "Gaussian Blur 2*",
            "Tint",
            "Fill",
            "Fill 2*"
        ]
    );
    assert_eq!(fx.stage.undo_label(&fx.author), Some("Duplicate"));
    session.lock().select_effects(vec![tint]);
    fx.edit(crate::actions::ids::CUT);
    assert_eq!(
        fx.stack(&a),
        ["Gaussian Blur", "Gaussian Blur 2", "Fill", "Fill 2"]
    );
    let b = fx.solid();
    {
        let mut s = session.lock();
        s.select_effects(Vec::new());
        s.selected_layers = vec![b.clone()];
    }
    fx.edit(crate::actions::ids::PASTE);
    assert_eq!(fx.stack(&b), ["Tint*"]);

    // With the Timeline's Effects group selected, Duplicate makes a copy of
    // the layer (AE: as on Contents, Masks or Transform).
    let comp = b.parent().and_then(|p| p.parent()).unwrap();
    let count = bae_motion::query::comp_layers(&fx.stage, &comp).len();
    {
        let mut s = session.lock();
        s.select_effects(bae_motion::effect::effects_of(&fx.stage, &b));
        s.selected_groups.push(format!("{b}#effects"));
    }
    fx.edit(crate::actions::ids::DUPLICATE);
    assert_eq!(
        bae_motion::query::comp_layers(&fx.stage, &comp).len(),
        count + 1
    );
    assert_eq!(bae_motion::effect::effects_of(&fx.stage, &b).len(), 1);
}

/// Applying an effect selects it with its Timeline row: Delete then removes
/// the effect, not the layer (it used to delete the layer).
#[test]
fn a_new_effect_is_selected_so_delete_removes_it() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let before = bae_motion::effect::effects_of(&fx.stage, &layer);
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().expect(crate::session::Pending::NewEffects {
        layers: vec![layer.clone()],
        before,
    });
    fx.apply(&layer, "ADBE Tint");
    session.lock().sync(&fx.stage);
    fx.edit(crate::actions::ids::DELETE);
    assert!(fx.stage.has_prim(&layer));
    assert!(fx.stack(&layer).is_empty());
}

/// Dragging an effect takes the selected effects of its layer when it is one
/// of them (in stack order), else just it; dropped before an effect they go
/// above it, below the last at the bottom (effect.reorder's index counts the
/// others).
#[test]
fn dragged_effects_reorder_as_a_group() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let [blur, tint, fill, invert] = [
        "ADBE Gaussian Blur 2",
        "ADBE Tint",
        "ADBE Fill",
        "ADBE Invert",
    ]
    .map(|m| fx.apply(&layer, m));
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session
        .lock()
        .select_effects(vec![fill.clone(), blur.clone()]);
    let drag = EffectDrag::existing(&fx.stage, &session, &fill);
    let moved = drag.moved_within(&layer).unwrap().to_vec();
    assert_eq!(
        moved,
        [blur.clone(), fill.clone()],
        "the selected ones, in stack order"
    );
    let unselected = EffectDrag::existing(&fx.stage, &session, &tint);
    assert_eq!(
        unselected.moved_within(&layer).unwrap(),
        std::slice::from_ref(&tint)
    );
    // Before Invert: Tint, Gaussian Blur, Fill, Invert.
    let index = reorder_index(&fx.stage, &layer, &moved, Some(&invert));
    fx.run("effect.reorder", json!({"effects": moved, "index": index}));
    assert_eq!(
        fx.stack(&layer),
        ["Tint", "Gaussian Blur*", "Fill*", "Invert"]
    );
    // Below the last: Tint, Invert, Gaussian Blur, Fill.
    let index = reorder_index(&fx.stage, &layer, &moved, None);
    fx.run("effect.reorder", json!({"effects": moved, "index": index}));
    assert_eq!(
        fx.stack(&layer),
        ["Tint", "Invert", "Gaussian Blur*", "Fill*"]
    );
    // Dragged one step down: before the effect after it (the old line was
    // drawn above the target but the effect landed below it).
    let index = reorder_index(&fx.stage, &layer, std::slice::from_ref(&tint), Some(&blur));
    fx.run("effect.reorder", json!({"effects": [tint], "index": index}));
    assert_eq!(
        fx.stack(&layer),
        ["Invert", "Tint", "Gaussian Blur*", "Fill*"]
    );
}

/// AE: Cmd/Ctrl+Alt+Up/Down (Bring Forward / Send Backward, Shift: to the
/// end) move the selected effects within their stack.
#[test]
fn arrange_moves_the_selected_effects() {
    let mut fx = Fx::new();
    let a = fx.comp_with_layer();
    let blur = fx.apply(&a, "ADBE Gaussian Blur 2");
    fx.apply(&a, "ADBE Tint");
    let fill = fx.apply(&a, "ADBE Fill");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let order = |fx: &mut Fx, to: &str| {
        fx.invoke(Invocation::with_params(
            crate::actions::ids::ORDER,
            json!({ "to": to }),
        ));
    };
    session.lock().select_effects(vec![fill.clone()]);
    order(&mut fx, "forward");
    assert_eq!(fx.stack(&a), ["Gaussian Blur", "Fill*", "Tint"]);
    order(&mut fx, "front");
    assert_eq!(fx.stack(&a), ["Fill*", "Gaussian Blur", "Tint"]);
    session.lock().select_effects(vec![blur]);
    order(&mut fx, "back");
    assert_eq!(fx.stack(&a), ["Fill", "Tint", "Gaussian Blur*"]);
    assert_eq!(
        bae_motion::query::comp_layers(&fx.stage, &a.parent().unwrap().parent().unwrap()).len(),
        1,
        "the layer did not move"
    );
}

/// AE 26.2: Cmd+` opens the selected effects with all their groups and
/// slider rows when the top one is closed, and otherwise closes them all;
/// Cmd-clicking a group's twirl does the same for the group.
#[test]
fn cmd_grave_and_cmd_click_twirl_everything_under_them() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let sh = fx.apply(&layer, "ADBE ShadowHighlight");
    let invert = fx.apply(&layer, "ADBE Invert");
    let reg = registries(&fx.resources).unwrap();
    let sh_def = reg.def("ADBE ShadowHighlight").unwrap();
    let invert_def = reg.def("ADBE Invert").unwrap();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session
        .lock()
        .select_effects(vec![sh.clone(), invert.clone()]);
    let mut panel = crate::EffectControlsPanel::default();
    let twirl = |panel: &mut crate::EffectControlsPanel| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("effect_controls");
        let mut cx = PanelContext::new(
            &id,
            "Effect Controls",
            &fx.stage,
            &fx.author,
            &fx.resources,
            &mut requests,
        );
        let twirl = Invocation::new(crate::actions::ids::TWIRL);
        assert!(panel.on_action(&twirl, &mut cx));
    };
    let param = |def: &bae_model::EffectDef, id| def.param(id).unwrap().clone();
    let row = |panel: &crate::EffectControlsPanel, e, def: &bae_model::EffectDef, id| {
        panel.controls.row_open(e, def, &param(def, id))
    };
    let more_options = param(&sh_def, 6);
    // Shadow/Highlight is open with its rows closed: everything closes.
    twirl(&mut panel);
    assert!(!panel.controls.is_open(&sh) && !panel.controls.is_open(&invert));
    // Closed: the effects open with their groups and slider rows.
    twirl(&mut panel);
    assert!(panel.controls.is_open(&sh) && panel.controls.is_open(&invert));
    assert!(panel.controls.group_open(&sh, &more_options));
    for id in [2, 7, 14, 16] {
        assert!(row(&panel, &sh, &sh_def, id), "Shadow/Highlight {id}");
    }
    assert!(row(&panel, &invert, &invert_def, 2));
    // Cmd-click on More Options: it and its sliders close, the rest stays.
    let index = sh_def.params.iter().position(|p| p.id == 6).unwrap();
    panel.controls.twirl_group(&sh, &sh_def, index, false);
    assert!(!panel.controls.group_open(&sh, &more_options));
    assert!(!row(&panel, &sh, &sh_def, 7) && !row(&panel, &sh, &sh_def, 14));
    assert!(row(&panel, &sh, &sh_def, 2) && row(&panel, &sh, &sh_def, 16));
}

/// A Dropdown Menu Control shows its own items (`menu_items`, written by
/// scripts' setPropertyParameters and the .aep reader) instead of the
/// definition's Item 1–3.
#[test]
fn a_dropdown_control_shows_its_own_items() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let dropdown = fx.apply(&layer, "ADBE Dropdown Control");
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    assert!(drawn_texts(&fx, &mut panel).iter().any(|t| t == "Item 1"));
    fx.run(
        "attr.set",
        json!({"path": dropdown, "attr": "menu_items",
               "value": {"type": "string", "value": r#"["Small","(-","Large"]"#}}),
    );
    fx.run(
        "attr.set",
        json!({"path": dropdown, "attr": "param:0001", "value": {"type": "int", "value": 3}}),
    );
    fx.frame("effect_controls", &mut panel);
    let texts = drawn_texts(&fx, &mut panel);
    assert!(texts.iter().any(|t| t == "Large"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Item 3"), "{texts:?}");
    // The Timeline's Menu row: the same dropdown.
    let comp = bae_motion::query::owning_comp(&fx.stage, &layer).unwrap();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().open_comp(&comp);
    let mut timeline = crate::timeline::TimelinePanel::default();
    for row in [
        layer.to_string(),
        format!("{layer}#effects"),
        format!("{layer}#{dropdown}"),
    ] {
        timeline.expanded.insert(row);
    }
    fx.frame("timeline", &mut timeline);
    let texts = drawn_texts(&fx, &mut timeline);
    assert!(texts.iter().any(|t| t == "Large"), "{texts:?}");
}

/// AE 26.2: a preset keeps its keyframes; applied, its earliest keyframe
/// lands at the current time and the others keep their distance from it,
/// across all its parameters.
#[test]
fn animation_presets_keep_their_keyframes_from_the_current_time() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let secs = bae_model::Time::from_seconds;
    let key = |fx: &mut Fx, attr: &str, t: f64, v: serde_json::Value| {
        fx.run(
            "attr.set_at",
            json!({"path": blur, "attr": attr, "time": secs(t), "value": v}),
        );
    };
    // The stopwatch keys the value at its time.
    for (attr, t) in [("param:0001", 1.0), ("param:0002", 1.5)] {
        fx.run(
            "attr.set_animated",
            json!({"path": blur, "attr": attr, "animated": true, "time": secs(t)}),
        );
    }
    key(
        &mut fx,
        "param:0001",
        1.0,
        json!({"type": "float", "value": 10.0}),
    );
    key(
        &mut fx,
        "param:0001",
        2.0,
        json!({"type": "float", "value": 20.0}),
    );
    key(
        &mut fx,
        "param:0002",
        1.5,
        json!({"type": "int", "value": 2}),
    );
    let preset = saved(&fx, std::slice::from_ref(&blur));
    let other = fx.solid();
    let out = fx.run(
        "effect.apply_preset",
        json!({"layers": [other], "effects": preset.content.effects, "time": secs(3.0)}),
    );
    let applied = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
    let times = |attr: &str| -> Vec<f64> {
        let spec = bae_motion::query::attr_spec(&fx.stage, &applied, attr).unwrap();
        spec.keyframes.keys().map(|t| t.as_seconds()).collect()
    };
    assert_eq!(times("param:0001"), [3.0, 4.0]);
    assert_eq!(times("param:0002"), [3.5]);
}

/// AE 26.2: right-clicking an effect property in Effect Controls shows the
/// property menu (Edit Properties…, Reveal in Timeline, expression entries
/// only with an expression); Edit Value… on a slider sets the value and the
/// slider's range for this effect, which the twirled-open slider then uses.
#[test]
fn edit_value_sets_a_slider_and_its_range() {
    use crate::timeline::menus::{MenuPlace, property_menu_entries};
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let attr = bae_model::effect::param_attr(1);
    let entries = property_menu_entries(
        &fx.stage,
        &blur,
        &attr,
        bae_model::Time::ZERO,
        MenuPlace::EffectControls,
    );
    let enabled = |title: &str| {
        entries
            .iter()
            .find(|(t, _)| *t == Some(title))
            .unwrap_or_else(|| panic!("{title} missing: {entries:?}"))
            .1
    };
    assert!(enabled("Edit Value..."));
    assert!(!enabled("Edit Properties..."));
    assert!(enabled("Reveal in Timeline"));
    assert!(!enabled("Edit Expression") && !enabled("Copy Expression Only"));
    assert!(
        !entries
            .iter()
            .any(|(t, _)| *t == Some("Reveal in Effect Controls"))
    );
    let (_, param) = crate::effects::param_of(&fx.stage, &blur, &attr).unwrap();
    assert_eq!(
        crate::effects::slider_range(&fx.stage, &blur, &param),
        Some([0.0, 50.0])
    );
    let mut dialog = crate::dialogs::SliderValue::new(
        &fx.stage,
        &blur,
        &param,
        "Blurriness".into(),
        bae_model::Time::ZERO,
    )
    .unwrap();
    dialog.set_for_test(30.0, [0.0, 200.0]);
    fx.run("attr.set_many", json!({ "edits": dialog.edits() }));
    assert_eq!(
        crate::effects::slider_range(&fx.stage, &blur, &param),
        Some([0.0, 200.0])
    );
    let v = fx.stage.prim(&blur).unwrap();
    assert_eq!(
        bae_motion::query::static_value(&v, &attr),
        Some(Value::Float(30.0))
    );
}

/// AE 26.2: an 8-bpc effect (Lens Flare) in a 16 or 32 bpc project gets the
/// warning triangle by its name; in an 8 bpc project, and for effects that
/// work at the project's depth, none.
#[test]
fn eight_bpc_effects_are_marked_in_deeper_projects() {
    let mut fx = Fx::new();
    fx.comp_with_layer();
    fx.run("project.set_settings", json!({"bit_depth": "16"}));
    assert!(below_project_depth(&fx.stage, "ADBE Lens Flare"));
    assert!(!below_project_depth(&fx.stage, "ADBE Gaussian Blur 2"));
    fx.run("project.set_settings", json!({"bit_depth": "32"}));
    assert!(below_project_depth(&fx.stage, "ADBE Lens Flare"));
    fx.run("project.set_settings", json!({"bit_depth": "8"}));
    assert!(!below_project_depth(&fx.stage, "ADBE Lens Flare"));
}

/// Time Displacement with more frames than GPU memory has room for says so by its
/// name, until its settings ask for no more than it had. (Echo draws in parts: it
/// never makes do with fewer.)
#[test]
fn an_effect_short_of_memory_is_marked() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "ADBE Time Displacement");
    let param = bae_model::effect::param_attr;
    // A second either way, at so many frames each that it is `n` in all.
    let mut set = |n: i64| {
        for (id, value) in [(2, 1.0), (3, (n - 2) as f64 / 2.0)] {
            fx.run(
                "attr.set",
                json!({"path": effect, "attr": param(id), "value": {"type": "float", "value": value}}),
            );
        }
        let def = global().unwrap().def("ADBE Time Displacement").unwrap();
        let session = fx.resources.get::<SharedSession>().unwrap().clone();
        let mut eval = Default::default();
        controls::short_of_memory(
            &session,
            &mut eval,
            &fx.stage,
            &effect,
            &def,
            bae_model::Time::ZERO,
        )
    };
    assert_eq!(set(60), None);
    let instance = bae_render::RenderEffect {
        path: effect.clone(),
        effect: "ADBE Time Displacement".into(),
        enabled: true,
        params: Vec::new(),
    };
    let p = bae_render::EffectParams::new(&instance);
    bae_render::effect::effect_short(&p, "Time Displacement", 40, 60);
    assert!(set(60).unwrap().contains("40"));
    assert_eq!(set(40), None);
}

/// CC Particle World with more particles than are drawn at once says so by its name, until
/// its settings ask for fewer.
#[test]
fn an_effect_that_leaves_particles_out_is_marked() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "CC Particle World");
    let mut warning = |births: f64| {
        let attr = bae_model::effect::param_attr(4);
        let value = json!({"type": "float", "value": births});
        fx.run(
            "attr.set",
            json!({"path": effect, "attr": attr, "value": value}),
        );
        let def = global().unwrap().def("CC Particle World").unwrap();
        let session = fx.resources.get::<SharedSession>().unwrap().clone();
        let mut eval = Default::default();
        let now = bae_model::Time::ZERO;
        controls::short_of_memory(&session, &mut eval, &fx.stage, &effect, &def, now)
    };
    assert_eq!(warning(30_000.0), None);
    let instance = bae_render::RenderEffect {
        path: effect.clone(),
        effect: "CC Particle World".into(),
        enabled: true,
        params: Vec::new(),
    };
    let p = bae_render::EffectParams::new(&instance);
    bae_render::effect::draws_at_most(&p, 2_000_000, 5_000_000);
    assert!(warning(30_000.0).unwrap().contains("2,000,000"));
    assert_eq!(warning(0.1), None);
    bae_render::effect::draws_at_most(&p, 2_000_000, 1_000);
    assert_eq!(warning(30_000.0), None);
}

/// AE 26.2: an effect whose plug-in is not loaded shows as "Missing: <name>"
/// in Effect Controls and the Timeline; FF reveals the missing effects.
#[test]
fn missing_effects_are_named_and_revealed_by_ff() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.apply(&layer, "ADBE Gaussian Blur 2");
    let folder = layer.child("effects").unwrap();
    let missing = folder.child("glow").unwrap();
    fx.run(
        "prim.create",
        json!({"path": missing, "prim_type": "Effect"}),
    );
    for (attr, value) in [
        ("match_name", "VENDOR Unknown Glow"),
        ("name", "Unknown Glow"),
    ] {
        fx.run(
            "attr.set",
            json!({"path": missing, "attr": attr, "value": {"type": "string", "value": value}}),
        );
    }
    assert!(is_missing(&fx.stage, &missing));
    let shown = shown_name(&fx.stage, &missing);
    assert!(
        matches!(
            shown.as_str(),
            "Missing: Unknown Glow" | "缺失: Unknown Glow"
        ),
        "{shown}"
    );
    let blur = bae_motion::effect::effects_of(&fx.stage, &layer)[0].clone();
    assert!(!is_missing(&fx.stage, &blur));
    // Where to see why.
    let says_why = |fx: &Fx| {
        let texts = drawn_texts(fx, &mut crate::EffectControlsPanel::default());
        #[cfg(not(target_os = "linux"))]
        let hint = bae_ui::tr("Why: see Preferences > Plug-in & Script Folders");
        #[cfg(target_os = "linux")]
        let hint =
            bae_ui::tr("Linux cannot run AE plug-ins. The effect and its settings are preserved.");
        texts.iter().any(|t| t.contains(hint))
    };
    assert!(says_why(&fx));
    // Cineware and mocha shape are not missing: BAE does not support them, and
    // says so only here.
    for (match_name, name) in [
        ("CINEMA 4D Effect", "Cineware"),
        ("ISL MochaShapeImporter", "mocha shape"),
    ] {
        fx.run(
            "attr.set",
            json!({"path": missing, "attr": "match_name",
                "value": {"type": "string", "value": match_name}}),
        );
        assert!(!is_missing(&fx.stage, &missing));
        assert_eq!(shown_name(&fx.stage, &missing), "Unknown Glow");
        assert!(!says_why(&fx));
        let mut panel = crate::EffectControlsPanel::default();
        let texts = drawn_texts(&fx, &mut panel);
        assert!(
            texts.contains(&format!("BAE does not support {name}"))
                || texts.contains(&format!("BAE 不支持 {name}")),
            "{texts:?}"
        );
    }
    fx.run(
        "attr.set",
        json!({"path": missing, "attr": "match_name",
            "value": {"type": "string", "value": "VENDOR Unknown Glow"}}),
    );
    // F, then F again at once: the missing effects.
    let reveal =
        Invocation::with_params(crate::actions::ids::REVEAL, json!({"what": "mask_feather"}));
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    for _ in 0..2 {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("timeline");
        let mut cx = PanelContext::new(
            &id,
            "Timeline",
            &fx.stage,
            &fx.author,
            &fx.resources,
            &mut requests,
        );
        assert!(crate::actions::handle(&reveal, &mut cx, &session));
    }
    let s = session.lock();
    assert!(
        matches!(s.reveal.get(&layer), Some(crate::session::Reveal::Attrs(v)) if v == &["missing_effects"]),
        "{:?}",
        s.reveal.get(&layer)
    );
}

/// AE: Effect Controls is a viewer. Unlocked it follows the selection and
/// shows a new layer's effects itself; locked to a layer, effects applied to
/// another layer open another Effect Controls beside it.
#[test]
fn a_locked_effect_controls_opens_another_for_a_new_layer() {
    let mut fx = Fx::new();
    let red = fx.comp_with_layer();
    let blue = fx.solid();
    fx.apply(&red, "ADBE Gaussian Blur 2");
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    let opened = |fx: &Fx, layer: &PrimPath| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("effects");
        let mut cx = PanelContext::new(
            &id,
            "Effects & Presets",
            &fx.stage,
            &fx.author,
            &fx.resources,
            &mut requests,
        );
        open_controls(&mut cx, layer);
        requests
            .invocations
            .iter()
            .find(|i| i.id == bae_ui::action::ids::OPEN_PANEL)
            .and_then(|i| i.id_param().map(str::to_owned))
            .unwrap()
    };
    assert_eq!(
        opened(&fx, &blue),
        "effect_controls",
        "it follows the selection"
    );
    bae_ui::Panel::set_locked(&mut panel, true);
    assert_eq!(opened(&fx, &red), "effect_controls", "locked to that layer");
    let other = opened(&fx, &blue);
    assert!(other.starts_with("effect_controls:"), "{other}");
    drop(panel);
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    assert!(
        session.lock().controls_views.is_empty(),
        "a closed panel leaves the list"
    );
}

/// AE: an animation preset double-clicked with no layer selected goes on a
/// new layer: a comp-size solid named after the preset, selected (one undo
/// step).
#[test]
fn a_preset_with_no_layer_selected_goes_on_a_new_solid() {
    let mut fx = Fx::new();
    let first = fx.comp_with_layer();
    let comp = bae_motion::query::owning_comp(&fx.stage, &first).unwrap();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().selected_layers.clear();
    let recipe = &crate::presets::builtins::LIBRARY[0];
    let source = crate::presets::PresetSource::Builtin(recipe.name.into());
    let mut requests = PanelRequests::default();
    let id = PanelId::new("effects");
    let mut cx = PanelContext::new(
        &id,
        "Effects & Presets",
        &fx.stage,
        &fx.author,
        &fx.resources,
        &mut requests,
    );
    crate::presets::apply_to_new_layer(&mut cx, &source, &vec![recipe.build()].into(), false);
    let steps = commands(requests);
    assert_eq!(steps.len(), 1, "one undo step");
    for inv in steps {
        fx.run(&inv.id, inv.params);
    }
    let layers = bae_motion::query::comp_layers(&fx.stage, &comp);
    assert_eq!(layers.len(), 2);
    let new = layers.iter().find(|l| **l != first).unwrap().clone();
    assert_eq!(
        bae_motion::query::display_name_of(&fx.stage, &new),
        source.name()
    );
    assert_eq!(
        bae_motion::query::layer_kind(&fx.stage, &new).as_deref(),
        Some("solid")
    );
    assert_eq!(bae_motion::effect::effects_of(&fx.stage, &new).len(), 1);
    session.lock().sync(&fx.stage);
    assert_eq!(session.lock().selected_layers, [new]);
    // A preset with text properties goes on a new text layer instead (AE).
    let out = fx.run(
        "effect.apply_preset",
        json!({"layers": [], "effects": [recipe.build()],
               "new_layer": {"comp": comp, "name": "Typewriter", "text": true}}),
    );
    let text_fx = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
    let text = bae_motion::effect::layer_of_effect(&text_fx).unwrap();
    assert_eq!(
        bae_motion::query::layer_kind(&fx.stage, &text).as_deref(),
        Some("text")
    );
    assert_eq!(
        bae_motion::query::display_name_of(&fx.stage, &text),
        "Typewriter"
    );
}

/// A parameter that a sublayer stronger than the edit target decides has
/// the marker after its name in Effect Controls; the others have none.
#[test]
fn effect_controls_mark_parameters_decided_above_the_edit_target() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer)
        .into_iter()
        .next()
        .unwrap();
    let anim = bae_model::SublayerId::new("anim/shot").unwrap();
    fx.stage.create_sublayer(anim.clone(), 0).unwrap();
    fx.stage.set_edit_target(&anim).unwrap();
    fx.run(
        "attr.set",
        json!({"path": effect, "attr": bae_model::effect::param_attr(1), "value": {"type": "float", "value": 12.0}}),
    );
    fx.stage
        .set_edit_target(&bae_model::SublayerId::root())
        .unwrap();
    fx.ctx.enable_accesskit();
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    let (_, mut out) = fx.frame_with_input("effect_controls", &mut panel, Vec::new());
    out.textures_delta.clear();
    let update = out.platform_output.accesskit_update.unwrap();
    let tip = crate::origin::tip(&anim);
    let marked = update
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(tip.as_str()))
        .count();
    assert_eq!(marked, 1, "one marked parameter (Blurriness)");
}

/// A checkbox parameter's name is beside its box; its marker stays at the
/// end of the name column, like the other parameters'.
#[test]
fn effect_controls_mark_a_checkbox_decided_above_the_edit_target() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer)
        .into_iter()
        .next()
        .unwrap();
    let reg = registries(&fx.resources).unwrap();
    let def = reg.def("ADBE Gaussian Blur 2").unwrap();
    let checkbox = def
        .params
        .iter()
        .find(|p| matches!(p.kind, bae_model::ParamKind::Checkbox))
        .expect("Gaussian Blur has a checkbox")
        .id;
    let anim = bae_model::SublayerId::new("anim/shot").unwrap();
    fx.stage.create_sublayer(anim.clone(), 0).unwrap();
    fx.stage.set_edit_target(&anim).unwrap();
    fx.run(
        "attr.set",
        json!({"path": effect, "attr": bae_model::effect::param_attr(checkbox),
               "value": {"type": "bool", "value": true}}),
    );
    fx.stage
        .set_edit_target(&bae_model::SublayerId::root())
        .unwrap();
    fx.ctx.enable_accesskit();
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    let (_, mut out) = fx.frame_with_input("effect_controls", &mut panel, Vec::new());
    out.textures_delta.clear();
    let update = out.platform_output.accesskit_update.unwrap();
    let tip = crate::origin::tip(&anim);
    let marked = update
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(tip.as_str()))
        .count();
    assert_eq!(marked, 1, "the checkbox's marker");
}

/// Someone else changing a parameter right now: an editing mark at the end
/// of its name column.
#[test]
fn effect_controls_mark_a_parameter_someone_else_is_changing() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer)
        .into_iter()
        .next()
        .unwrap();
    let others = bae_ui::presence::Collaborators::default();
    others.set(vec![bae_ui::presence::Collaborator {
        id: "p1".into(),
        name: "Alex".into(),
        color: egui::Color32::from_rgb(40, 120, 220),
        editing: vec![(effect.clone(), bae_model::effect::param_attr(1))],
        ..Default::default()
    }]);
    fx.resources.insert(others);
    fx.ctx.enable_accesskit();
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    let (_, mut out) = fx.frame_with_input("effect_controls", &mut panel, Vec::new());
    out.textures_delta.clear();
    let update = out.platform_output.accesskit_update.unwrap();
    let tip = crate::presence::editing_tip("Alex");
    let marked = update
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(tip.as_str()))
        .count();
    assert_eq!(marked, 1, "Blurriness");
}

/// An agent changing an effect's parameter has its pointer on that
/// parameter's row in Effect Controls; this user's pointer over the row is
/// that parameter, for the others.
#[test]
fn effect_controls_show_pointers_on_parameter_rows() {
    use bae_ui::pointers::{Pointer, PointerAt, PointerKind, Pointers};
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer)
        .into_iter()
        .next()
        .unwrap();
    let attr = bae_model::effect::param_attr(1);
    let pointers = Pointers::default();
    fx.resources.insert(pointers.clone());
    pointers.set(
        "agents",
        vec![Pointer {
            id: "agent:claude#row".into(),
            name: "claude".into(),
            color: egui::Color32::from_rgb(0xd9, 0x4f, 0xc4),
            kind: PointerKind::Agent,
            at: PointerAt::Property {
                path: effect.clone(),
                attr: attr.clone(),
            },
            doing: Some("Set Value · Blurriness".into()),
        }],
    );
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    fx.frame("effect_controls", &mut panel);
    let drawn: Vec<(String, Pos2)> = fx
        .ctx
        .data(|d| d.get_temp(egui::Id::new(("pointer_drawn", "effect_controls"))))
        .unwrap_or_default();
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(drawn[0].0, "agent:claude#row");
    // Over that row: this user's pointer is on that parameter.
    let at = drawn[0].1;
    fx.frame_with_input(
        "effect_controls",
        &mut panel,
        vec![egui::Event::PointerMoved(at)],
    );
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    assert_eq!(
        session.lock().my_pointer(),
        Some(PointerAt::Property { path: effect, attr })
    );
}

/// A checkbox parameter's row has pointers too (its name is beside the box,
/// its row is the empty name column), and this user's pointer over it is
/// that parameter.
#[test]
fn effect_controls_show_pointers_on_a_checkbox_row() {
    use bae_ui::pointers::{Pointer, PointerAt, PointerKind, Pointers};
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer)
        .into_iter()
        .next()
        .unwrap();
    let reg = registries(&fx.resources).unwrap();
    let def = reg.def("ADBE Gaussian Blur 2").unwrap();
    let checkbox = def
        .params
        .iter()
        .find(|p| matches!(p.kind, bae_model::ParamKind::Checkbox))
        .expect("Gaussian Blur has a checkbox")
        .id;
    let attr = bae_model::effect::param_attr(checkbox);
    let pointers = Pointers::default();
    fx.resources.insert(pointers.clone());
    pointers.set(
        "agents",
        vec![Pointer {
            id: "agent:claude#row".into(),
            name: "claude".into(),
            color: egui::Color32::from_rgb(0xd9, 0x4f, 0xc4),
            kind: PointerKind::Agent,
            at: PointerAt::Property {
                path: effect.clone(),
                attr: attr.clone(),
            },
            doing: None,
        }],
    );
    let mut panel = crate::EffectControlsPanel::default();
    fx.frame("effect_controls", &mut panel);
    fx.frame("effect_controls", &mut panel);
    let drawn: Vec<(String, Pos2)> = fx
        .ctx
        .data(|d| d.get_temp(egui::Id::new(("pointer_drawn", "effect_controls"))))
        .unwrap_or_default();
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    fx.frame_with_input(
        "effect_controls",
        &mut panel,
        vec![egui::Event::PointerMoved(drawn[0].1)],
    );
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    assert_eq!(
        session.lock().my_pointer(),
        Some(PointerAt::Property { path: effect, attr })
    );
}

/// An expression names a parameter as AE shows it in Chinese: each effect's
/// own words, whatever the shared translations have (`对比度` had none).
#[test]
fn expressions_find_parameters_by_their_chinese_names() {
    use bae_anim::EffectParams as _;
    let fx = Fx::new();
    let registries = fx.resources.get::<EffectRegistries>().unwrap().clone();
    let names = ParamNames(registries.clone());
    assert_eq!(names.id("ADBE Fractal Noise", "对比度"), Some(4));
    assert_eq!(names.id("ADBE Fractal Noise", "Contrast"), Some(4));
    let mut lost = Vec::new();
    for info in registries.infos.snapshot().iter().map(|e| e.item()) {
        let def = registries.def(&info.match_name).unwrap();
        for (id, zh) in &info.param_names_zh {
            // Two parameters can have one name: AE takes the first.
            let first = names.id(&info.match_name, zh);
            let same = |n: u32| info.param_names_zh.iter().any(|(i, z)| *i == n && z == zh);
            let english = |n: u32| def.param(n).is_some_and(|p| p.name == *zh);
            if !first.is_some_and(|n| same(n) || english(n)) {
                lost.push(format!("{} {id} {zh}: {first:?}", info.match_name));
            }
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
}

/// What is in Effect Controls: each widget's role, label, value and place.
type Seen = Vec<(egui::accesskit::Role, String, String, Rect)>;

fn seen(fx: &Fx, panel: &mut dyn Panel, events: Vec<egui::Event>) -> (PanelRequests, Seen) {
    fx.ctx.enable_accesskit();
    let (requests, out) = fx.frame_with_input("effect_controls", panel, events);
    let update = out.platform_output.accesskit_update.unwrap();
    let nodes = update.nodes.iter().filter_map(|(_, n)| {
        let b = n.bounds()?;
        let at = |x: f64, y: f64| Pos2::new(x as f32, y as f32);
        let text = |t: Option<&str>| t.unwrap_or_default().to_owned();
        let place = Rect::from_min_max(at(b.x0, b.y0), at(b.x1, b.y1));
        Some((n.role(), text(n.label()), text(n.value()), place))
    });
    (requests, nodes.collect())
}

fn click(at: Pos2) -> [Vec<egui::Event>; 2] {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let down = vec![egui::Event::PointerMoved(at), press(true)];
    [down, vec![press(false)]]
}

// Exercise the writers, script API and pick whip while the display text changes.
fn external_names(fx: &Fx, layer: &PrimPath, effect: &PrimPath) -> Vec<String> {
    use bae_interop_ae::{aep, export};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("names.bae");
    let mut project = bae_model::Project::from_stage(fx.stage.snapshot_reader()().unwrap());
    project.save_as_folder(&path).unwrap();
    let mut stage = bae_model::Project::open(path).unwrap().stage;
    let doc = export::export(&stage, &Default::default());
    let defs = registries(&fx.resources).unwrap().defs;
    let bytes = aep::encode(&doc, &|mn: &str| {
        bae_script::find_effect(&defs, mn).as_deref().cloned()
    })
    .unwrap();
    let ae = aep::read_aep(&bytes, "names.aep").unwrap();
    let whip = crate::expr::reference(&stage, layer, effect, Some("param:0004")).unwrap();
    let env = bae_script::ScriptEnv {
        commands: &|id| fx.reg.get(id).cloned(),
        effects: &|mn| bae_script::find_effect(&defs, mn),
        active_comp: bae_motion::query::owning_comp(&stage, layer),
        selected_layers: vec![layer.clone()],
        time: bae_model::Time::ZERO,
        view: None,
        time_limit: None,
    };
    let report = bae_script::run(&mut stage, &fx.author, &env, "names.jsx",
        "app.project.activeItem.layer(1).property('ADBE Effect Parade').property(1).property(4).name").unwrap().0;
    let script = report.result.as_str().expect("script must read the name");
    let names = |d: &bae_interop_ae::Interchange| {
        let text = d.to_json(false);
        assert!(text.contains("CC Light Sweep"));
        assert!(!text.contains("个人宽度"));
        text.split('"')
            .filter(|s| s.contains("CC Light Sweep") || s.contains("Width"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    vec![names(&doc), names(&ae), whip, script.to_owned()]
}

// A marketplace plug-in owns its translations. No AEX defaults or general
// UI strings may replace those labels or fill in the missing ones.
fn marketplace_labels(fx: &Fx) {
    let regs = registries(&fx.resources).unwrap();
    let mut def = (*regs.def("ADBE Fill").unwrap()).clone();
    let mut info = (*regs.info("ADBE Fill").unwrap()).clone();
    let name = "Test Market";
    def.match_name = name.into();
    def.plugin = Some(serde_json::from_value(json!({"id":"test.market","version":"1.0"})).unwrap());
    def.params[0].name = "Opacity".into();
    def.params[1].name = "Flow".into();
    info.match_name = name.into();
    info.param_names_zh = vec![(def.params[0].id, "自带译文".into())];
    let key = bae_render::effect::registry_id(name);
    let owner = bae_app::Owner::plugin("test.market");
    regs.infos
        .register(owner.clone(), key.clone(), info)
        .unwrap();
    regs.defs.register(owner, key, def.clone()).unwrap();
    assert_eq!(param_label(name, &def.params[0]), "自带译文");
    assert_eq!(param_label(name, &def.params[1]), "Flow");
}

/// Isolate process-wide language and dictionary preferences from other tests.
#[test]
fn effect_translation_switch_and_tooltip() {
    use dictionary::Category;
    const CHILD: &str = "BAE_TEST_EFFECT_TRANSLATIONS";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "effects::tests::effect_translation_switch_and_tooltip",
                "--exact",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env_remove("BAE_AEX_PARAMETER_DICTIONARY")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "CC Light Sweep");
    let source = crate::expr::reference(&fx.stage, &layer, &effect, Some("param:0004")).unwrap();
    fx.run(
        "attr.set_expressions",
        json!({"items":[{"path":layer,"attr":"transform:rotation","source":source}]}),
    );
    let store = std::sync::Arc::new(bae_prefs::PrefsStore::default());
    fx.resources.insert(store.clone());
    let mut panel = crate::EffectControlsPanel::default();
    bae_ui::i18n::set_lang(bae_ui::Lang::Zh);
    dictionary::check_translation_defaults();
    marketplace_labels(&fx);
    assert!(dictionary::can_switch());
    let names = external_names(&fx, &layer, &effect);
    dictionary::set_enabled("cc", Category::ParameterName, true);
    let revision = fx.stage.revision();
    seen(&fx, &mut panel, Vec::new());
    let (_, widgets) = seen(&fx, &mut panel, Vec::new());
    let switch = widgets
        .iter()
        .find(|w| w.1 == bae_ui::tr("Use effect translations"))
        .expect("switch")
        .3
        .center();
    // Width's name is just to the right of its stopwatch.
    let watch = widgets
        .iter()
        .find(|w| w.1.contains("宽度") && w.1.contains(bae_ui::tr("Time-Vary Stopwatch")))
        .expect("width stopwatch")
        .3;
    let at = pos2(watch.right() + 10.0, watch.center().y);
    for (general, dictionary, expected) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
        (true, true, true),
    ] {
        let mut prefs = (*store.current()).clone();
        prefs.set("appearance.show_tool_tips", general);
        prefs.set(bae_prefs::keys::EFFECT_DICTIONARY_TIPS, dictionary);
        store.set(prefs).unwrap();
        seen(&fx, &mut panel, vec![egui::Event::PointerMoved(at)]);
        let mut tip = false;
        for _ in 0..60 {
            tip = drawn_texts(&fx, &mut panel)
                .iter()
                .any(|s| s.contains("Width\n") && s.contains("亮带"));
        }
        assert_eq!(tip, expected, "general {general}, dictionary {dictionary}");
        assert_eq!(param_label_of("CC Light Sweep", 4).as_deref(), Some("宽度"));
    }
    for (label, on) in [("Width", false), ("宽度", true)] {
        for events in click(switch) {
            seen(&fx, &mut panel, events);
        }
        assert_eq!(dictionary::showing_translations(), on);
        assert_eq!(param_label_of("CC Light Sweep", 4).as_deref(), Some(label));
        let texts = drawn_texts(&fx, &mut panel);
        assert!(texts.iter().any(|s| s == label), "{texts:?}");
        assert!(dictionary::enabled("cc", Category::ParameterName));
        assert!(!dictionary::enabled("cc", Category::EffectName));
        assert_eq!(fx.stage.revision(), revision);
    }
    // The entry is available through the normal property menu. A personal
    // translation must survive reload, but leave the effect and its keys alone.
    let dir = tempfile::tempdir().unwrap();
    let dirs = bae_platform::AppDirs::under_root(dir.path());
    dictionary::install(&dirs);
    fx.resources.insert(dirs);
    seen(&fx, &mut panel, vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        seen(
            &fx,
            &mut panel,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Default::default(),
            }],
        );
    }
    let (_, menu) = seen(&fx, &mut panel, vec![]);
    let edit = menu
        .iter()
        .find(|w| w.1 == bae_ui::tr("Edit Parameter Translation..."))
        .expect("Edit Parameter Translation")
        .3
        .center();
    for events in click(edit) {
        seen(&fx, &mut panel, events);
    }
    let dialogs = crate::dialogs::shared(&fx.resources);
    let Some(crate::dialogs::Dialog::ParameterTranslation(mut editor)) = dialogs.lock().open.take()
    else {
        panic!("editor did not open")
    };
    editor.test_edit_and_restore(fx.resources.get::<bae_platform::AppDirs>().unwrap(), || {
        assert_eq!(names, external_names(&fx, &layer, &effect));
    });
    dictionary::check_cached_labels(fx.resources.get::<bae_platform::AppDirs>().unwrap());
    assert_eq!(fx.stage.revision(), revision);
    bae_ui::i18n::set_lang(bae_ui::Lang::En);
    assert!(!dictionary::can_switch());
}

/// Alt+click on a stopwatch in Effect Controls: an expression, not a keyframe, and
/// the Timeline is open for it to be written (AE); again takes it away.
#[test]
fn alt_click_on_a_stopwatch_adds_an_expression() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer).remove(0);
    let mut panel = crate::EffectControlsPanel::default();
    seen(&fx, &mut panel, Vec::new());
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    for has in [true, false] {
        let (_, all) = seen(&fx, &mut panel, Vec::new());
        let watch = |w: &&(egui::accesskit::Role, String, String, Rect)| {
            w.1.contains("Blurriness") && w.1.contains(bae_ui::tr("Time-Vary Stopwatch"))
        };
        let at = all.iter().find(watch).expect("its stopwatch").3.center();
        let mut asked = PanelRequests::default();
        for mut events in click(at) {
            events.insert(0, egui::Event::ModifiersChanged(egui::Modifiers::ALT));
            asked
                .invocations
                .extend(seen(&fx, &mut panel, events).0.invocations);
        }
        fx.exec_all(asked);
        let spec = bae_motion::query::attr_spec(&fx.stage, &effect, "param:0001").unwrap();
        assert_eq!(spec.expression.is_some(), has);
        assert!(!spec.is_animated());
    }
    let open = session.lock().open_groups.clone();
    assert!(open.contains(&layer.to_string()), "{open:?}");
    assert!(open.contains(&format!("{layer}#{effect}")), "{open:?}");
}

/// AE 26.2.1: beside the menu of every layer parameter, whatever the effect and also on
/// None, is one for how much of the layer it reads. Choosing there is one step.
#[test]
fn every_layer_parameter_has_its_source_menu() {
    use egui::accesskit::Role;
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let of = |fx: &Fx, panel: &mut dyn Panel| -> Vec<String> {
        seen(fx, panel, Vec::new());
        let (_, all) = seen(fx, panel, Vec::new());
        let menus = all.into_iter().filter(|w| w.0 == Role::ComboBox);
        menus.map(|w| w.2).collect()
    };
    let mut panel = crate::EffectControlsPanel::default();
    let source = bae_ui::tr("Source").to_owned();
    let none = bae_ui::tr("None").to_owned();
    // An expression control, one that listens, one that reads it at other times: none has
    // the menu in its own definition.
    for (name, menus) in [("ADBE Layer Control", 1), ("ADBE Difference", 1)] {
        fx.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": name}),
        );
        let effect = bae_motion::effect::effects_of(&fx.stage, &layer).remove(0);
        fx.run(
            "attr.set",
            json!({"path": effect, "attr": "param:0001", "value": Value::String(String::new())}),
        );
        let shown = of(&fx, &mut panel);
        let pairs = shown.windows(2).filter(|w| w[0] == none && w[1] == source);
        assert_eq!(pairs.count(), menus, "{name}: {shown:?}");
        fx.run("effect.remove", json!({"effects": [effect]}));
    }
    // The layer by its number, and a real click on Masks.
    let name = bae_motion::query::display_name_of(&fx.stage, &layer);
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Layer Control"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer).remove(0);
    fx.run(
        "attr.set",
        json!({"path": effect, "attr": "param:0001", "value": Value::PrimRef(layer)}),
    );
    assert_eq!(of(&fx, &mut panel), [format!("1. {name}"), source.clone()]);
    let (_, all) = seen(&fx, &mut panel, Vec::new());
    let menu = all.iter().find(|w| w.2 == source).unwrap().3;
    for events in click(menu.center()) {
        seen(&fx, &mut panel, events);
    }
    seen(&fx, &mut panel, Vec::new());
    let (_, all) = seen(&fx, &mut panel, Vec::new());
    let masks = all.iter().find(|w| w.1 == bae_ui::tr("Masks"));
    let mut asked = PanelRequests::default();
    for events in click(masks.expect("the menu is open").3.center()) {
        let (requests, _) = seen(&fx, &mut panel, events);
        asked.invocations.extend(requests.invocations);
    }
    let asked = commands(asked);
    assert_eq!(asked.len(), 1, "one step to undo: {asked:?}");
    for inv in asked {
        fx.run(&inv.id, inv.params);
    }
    let set = fx.stage.prim(&effect).unwrap();
    let menu = bae_model::effect::param_attr(bae_effects::layer_stage_id(1));
    assert_eq!(set.value(&menu), Some(&Value::Int(2)));
    // It is no property of the Timeline.
    let layer = set.path().parent().unwrap().parent().unwrap();
    let rows = format!("{:?}", crate::props::effect_nodes(&fx.stage, &layer));
    assert!(
        rows.contains("param:0001") && !rows.contains(&menu),
        "{rows}"
    );
    // Reset takes it back.
    fx.run("effect.reset", json!({"effects": [effect]}));
    let set = fx.stage.prim(&effect).unwrap();
    assert_eq!(set.value(&menu), Some(&Value::Int(1)));
}

/// Cameras and lights are not in the menu of layers, and take their numbers with them
/// (AE 26.2.1).
#[test]
fn a_layer_menu_leaves_out_cameras_and_keeps_the_numbers() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let comp = bae_motion::query::owning_comp(&fx.stage, &layer).unwrap();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Layer Control"}),
    );
    fx.run("layer.create", json!({"comp": comp, "kind": "camera"}));
    fx.run(
        "layer.create",
        json!({"comp": comp, "kind": "null", "name": "Top"}),
    );
    let mut panel = crate::EffectControlsPanel::default();
    seen(&fx, &mut panel, Vec::new());
    let (_, all) = seen(&fx, &mut panel, Vec::new());
    // (It starts on its own layer.)
    let name = bae_motion::query::display_name_of(&fx.stage, &layer);
    let own = format!("3. {name}");
    let menu = all.iter().find(|w| w.2 == own).unwrap().3;
    for events in click(menu.center()) {
        seen(&fx, &mut panel, events);
    }
    seen(&fx, &mut panel, Vec::new());
    let (_, all) = seen(&fx, &mut panel, Vec::new());
    let numbered = |t: &&str| {
        t.split_once(". ")
            .is_some_and(|(n, _)| n.parse::<u32>().is_ok())
    };
    let mut lines: Vec<&str> = all.iter().map(|w| w.1.as_str()).filter(numbered).collect();
    lines.sort_unstable();
    lines.dedup();
    assert_eq!(lines, ["1. Top", own.as_str()]);
}

/// AE names a checkbox in the name column, beside its box or in both places, as its
/// effect has it.
#[test]
fn a_checkbox_says_what_it_is_where_ae_says_it() {
    use super::BoxText;
    let fx = Fx::new();
    let reg = registries(&fx.resources).unwrap();
    let of = |name: &str, id: u32| {
        let def = reg.def(name).unwrap();
        box_text(&def, def.param(id).unwrap(), None)
    };
    assert_eq!(of("ADBE Checkbox Control", 1), BoxText::Name);
    assert_eq!(of("ADBE Set Matte3", 3), BoxText::Beside);
    assert!(matches!(of("ADBE Set Matte3", 4), BoxText::Both(_)));
    // Every one that is not beside its box is a checkbox of an effect BAE has.
    let mut others = 0;
    for info in reg.infos.snapshot().iter().map(|e| e.item()) {
        let def = reg.def(&info.match_name).unwrap();
        for param in &def.params {
            let said = bae_effects::box_text(&def.match_name, param.id);
            if said != bae_effects::BoxText::Beside {
                let what = format!("{} {}", def.match_name, param.id);
                assert_eq!(param.kind, bae_model::ParamKind::Checkbox, "{what}");
                others += 1;
            }
        }
    }
    assert!(others > 60, "{others}");
    // A pseudo effect's says it itself.
    let mut pseudo = (*reg.def("ADBE Checkbox Control").unwrap()).clone();
    pseudo.match_name = "Pseudo/abc".into();
    let named = |def: &bae_model::EffectDef| box_text(def, &def.params[0], None);
    assert_eq!(named(&pseudo), BoxText::Name);
    pseudo.params[0].flags.nameless = true;
    assert_eq!(named(&pseudo), BoxText::Beside);
}

/// Save Animation Preset (AE 26.2): grey with nothing but a layer selected and
/// for a selection across layers; what is selected of one layer goes into an
/// `.ffx` in After Effects' folder of the user's presets, and the panel lists
/// it. Dragged onto the panel, a property is saved alone, or with all
/// that is selected when it is part of that.
#[test]
fn what_is_selected_or_dragged_onto_the_panel_is_saved() {
    use crate::presets::save::{Part, WritePreset, can_save};
    use bae_ui::files::{FilePicker, OpenRequest, SaveRequest, SharedFilePicker};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    struct Picker(Arc<Mutex<Vec<SaveRequest>>>);
    impl FilePicker for Picker {
        fn open(&self, _: &OpenRequest) -> Vec<PathBuf> {
            Vec::new()
        }
        fn save(&self, request: &SaveRequest) -> Option<PathBuf> {
            self.0.lock().unwrap().push(request.clone());
            Some(request.directory.as_ref()?.join(&request.file_name))
        }
    }
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let other = fx.solid();
    let tint = fx.apply(&other, "ADBE Tint");

    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let picker = SharedFilePicker::new(Picker(asked.clone()));
    fx.resources.insert(picker);
    let write: WritePreset = Arc::new(|what| {
        let defs = |m: &str| crate::effects::definition(m).map(|d| (*d).clone());
        let place = (what.comp.as_str(), what.layer.as_str());
        let bytes = bae_interop_ae::aep::write_ffx(&what.doc, place, &what.parts, &defs);
        Ok((bytes.map_err(|e| e.to_string())?, Vec::new()))
    });
    fx.resources.insert(crate::presets::save::Writer(write));
    let own = bae_aex::PresetFolder {
        app: "After Effects 2026".into(),
        path: dir.path().to_owned(),
        own: true,
    };
    let find = Box::new(move || vec![own.clone()]);
    let index = crate::presets::PresetIndex::new(dir.path().join("bae"), find);
    index.scan();
    let index = Arc::new(index);
    fx.resources.insert(index.clone());

    session.lock().select_effects(Vec::new());
    session.lock().selected_layers = vec![layer.clone()];
    assert!(!can_save(&fx.stage, &session), "a layer alone");
    session
        .lock()
        .select_effects(vec![blur.clone(), tint.clone()]);
    assert!(!can_save(&fx.stage, &session), "of two layers");

    // One effect and a property of the same layer, from the menu.
    let rotation = (layer.clone(), "transform:rotation".to_owned());
    session.lock().select_effects(vec![blur.clone()]);
    session.lock().selected_props = vec![rotation.clone()];
    assert!(can_save(&fx.stage, &session));
    session.lock().selected_layers.push(other.clone());
    assert!(!can_save(&fx.stage, &session), "another layer too");
    session.lock().selected_layers.pop();
    let mut panel = browser::EffectsPanel::default();
    let save = |fx: &Fx| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("effects");
        let resources = &fx.resources;
        let cx = PanelContext::new(&id, "", &fx.stage, &fx.author, resources, &mut requests);
        crate::presets::save(&cx, &session);
        let request = asked.lock().unwrap().pop().expect("a file is asked for");
        assert_eq!(request.file_name, "Untitled.ffx");
        let path = request.directory.unwrap().join(&request.file_name);
        crate::presets::read(&path).unwrap_or_else(|| panic!("{}", path.display()))
    };
    let both = save(&fx);
    assert_eq!(both.effects.len(), 1);
    assert_eq!(both.properties[0].attr, "transform:rotation");
    index.scan();
    let listed = index.entries();
    let listed: Vec<_> = listed
        .iter()
        .map(|e| (e.name.as_str(), &e.effect))
        .collect();
    assert_eq!(listed, [("Untitled", &None)]);

    // Dragged: the tint of the other layer is not selected, the rotation is.
    let drop_on_panel = |panel: &mut dyn Panel, pos: Pos2, part: Part| {
        fx.frame_with_input("effects", panel, vec![egui::Event::PointerMoved(pos)]);
        egui::DragAndDrop::set_payload(&fx.ctx, part);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        fx.frame_with_input("effects", panel, vec![button(true)]);
        let (requests, _) = fx.frame_with_input("effects", panel, vec![button(false)]);
        let ids: Vec<_> = requests.invocations.iter().map(|i| i.id.clone()).collect();
        assert_eq!(ids, [crate::actions::ids::SAVE_PRESET]);
        save(&fx)
    };
    let alone = drop_on_panel(&mut panel, pos2(200., 300.), Part::Effect(tint));
    assert_eq!(alone.effects[0].match_name, "ADBE Tint");
    assert!(alone.properties.is_empty());
    let selected = drop_on_panel(
        &mut panel,
        pos2(200., 300.),
        Part::Property(rotation.0, rotation.1),
    );
    assert_eq!((selected.effects.len(), selected.properties.len()), (1, 1));

    // Send the same payload through the dock, without drawing a panel body.
    use bae_ui::dock::{Dock, Frame, Node, PanelHost, TabInfo};
    struct Title(Dock);
    impl Panel for Title {
        fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
            struct Host<'a, 'b>(&'a mut PanelContext<'b>);
            impl PanelHost for Host<'_, '_> {
                fn tab(&mut self, _: &PanelId) -> TabInfo {
                    TabInfo::new("Effects & Presets")
                }
                fn tab_drop(&mut self, ui: &egui::Ui, _: &PanelId, rect: Rect) {
                    browser::EffectsPanel::default().tab_drop(ui, rect, self.0);
                }
                fn ui(&mut self, _: &mut egui::Ui, _: &PanelId) {}
            }
            self.0.show(ui, &mut Host(cx));
        }
    }
    for frame in [
        Frame::new(&["effects"]),
        Frame::new(&["effects"]).stacked(None).multi(&[]),
    ] {
        let mut title = Title(Dock::new(Node::Frame(frame)));
        let preset = drop_on_panel(
            &mut title,
            pos2(48., 12.),
            Part::Property(layer.clone(), "transform:rotation".to_owned()),
        );
        assert_eq!(preset.properties[0].attr, "transform:rotation");
    }
    index.scan();
    let texts = drawn_texts(&fx, &mut panel);
    assert!(texts.iter().any(|t| t == "Untitled"), "{texts:?}");
    assert!(
        index.saved_entry().is_none(),
        "the panel consumed the requested reveal"
    );
}

#[test]
fn effect_controls_reorder_drag_collapses_temporarily_previews_gap_and_auto_scrolls() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let tint = fx.apply(&layer, "ADBE Tint");
    let fill = fx.apply(&layer, "ADBE Fill");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session.lock().selected_layers = vec![layer.clone()];

    let mut panel = crate::panels::EffectControlsPanel::default();
    let run_sized = |fx: &Fx,
                     panel: &mut crate::panels::EffectControlsPanel,
                     height: f32,
                     events: Vec<egui::Event>| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("effect_controls");
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(360.0, height),
            )),
            predicted_dt: 1.0 / 60.0,
            events,
            ..Default::default()
        };
        let mut out = fx.ctx.run_ui(raw, |ui| {
            let mut cx =
                PanelContext::new(&id, "", &fx.stage, &fx.author, &fx.resources, &mut requests);
            cx.focused = true;
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        (requests, out.shapes)
    };

    // Expanded normally: all three effects are open.
    let (_, expanded_shapes) = run_sized(&fx, &mut panel, 400.0, Vec::new());
    assert!(panel.controls.is_open(&blur));
    assert!(panel.controls.is_open(&tint));
    assert!(panel.controls.is_open(&fill));

    // Start dragging `blur`: all effects collapse temporarily (far fewer shapes)
    // while preserving `is_open` state, and dropping below `fill` reorders it to
    // the bottom in one step.
    let drag = EffectDrag::Existing(std::sync::Arc::from([blur.clone()]));
    egui::DragAndDrop::set_payload(&fx.ctx, drag);
    // Layer header is ~20pt, 3 collapsed effect headers are 17pt each (~20..71pt).
    let below_fill = egui::pos2(120.0, 95.0);
    let (_, collapsed_shapes) = run_sized(
        &fx,
        &mut panel,
        400.0,
        vec![egui::Event::PointerMoved(below_fill)],
    );
    assert!(
        collapsed_shapes.len() < expanded_shapes.len(),
        "effects should temporarily collapse while dragging ({} vs {})",
        collapsed_shapes.len(),
        expanded_shapes.len()
    );
    assert!(panel.controls.is_open(&blur));
    assert!(panel.controls.is_open(&tint));
    assert!(panel.controls.is_open(&fill));

    let (requests, _) = run_sized(
        &fx,
        &mut panel,
        400.0,
        vec![
            egui::Event::PointerMoved(below_fill),
            egui::Event::PointerButton {
                pos: below_fill,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
        ],
    );
    assert_eq!(requests.invocations.len(), 1, "{:?}", requests.invocations);
    assert_eq!(requests.invocations[0].id, "effect.reorder");
    assert_eq!(requests.invocations[0].params["index"], json!(2));
    fx.run("effect.reorder", requests.invocations[0].params.clone());
    assert_eq!(fx.stack(&layer), ["Tint", "Fill", "Gaussian Blur"]);

    // After release, original expanded state is intact.
    assert!(panel.controls.is_open(&blur));
    assert!(panel.controls.is_open(&tint));
    assert!(panel.controls.is_open(&fill));

    // Add many effects and drag near the bottom edge of a short panel: scroll
    // offset advances automatically.
    for _ in 0..10 {
        fx.apply(&layer, "ADBE Invert");
    }
    let drag = EffectDrag::Existing(std::sync::Arc::from([tint.clone()]));
    egui::DragAndDrop::set_payload(&fx.ctx, drag);
    let near_bottom = egui::pos2(120.0, 128.0);
    run_sized(
        &fx,
        &mut panel,
        140.0,
        vec![egui::Event::PointerMoved(near_bottom)],
    );
    let before_scroll = panel.controls.last_scroll_y;
    for _ in 0..5 {
        run_sized(
            &fx,
            &mut panel,
            140.0,
            vec![egui::Event::PointerMoved(near_bottom)],
        );
    }
    assert!(
        panel.controls.last_scroll_y > before_scroll,
        "dragging near bottom edge should auto-scroll down (before={before_scroll}, after={})",
        panel.controls.last_scroll_y
    );
    egui::DragAndDrop::clear_payload(&fx.ctx);
}

#[test]
fn disclosure_toggles_all_selected_effects_together() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let blur = fx.apply(&layer, "ADBE Gaussian Blur 2");
    let tint = fx.apply(&layer, "ADBE Tint");
    let fill = fx.apply(&layer, "ADBE Fill");
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    session
        .lock()
        .select_effects(vec![blur.clone(), tint.clone()]);

    let mut panel = crate::panels::EffectControlsPanel::default();
    let click_at = |fx: &Fx, panel: &mut crate::panels::EffectControlsPanel, pos: Pos2| {
        let down = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let up = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        fx.frame_with_input(
            "effect_controls",
            panel,
            vec![egui::Event::PointerMoved(pos)],
        );
        fx.frame_with_input(
            "effect_controls",
            panel,
            vec![egui::Event::PointerMoved(pos), down],
        );
        fx.frame_with_input(
            "effect_controls",
            panel,
            vec![egui::Event::PointerMoved(pos), up],
        );
    };

    // Initial render: all three effects are expanded.
    let (_, out) = fx.frame_with_input("effect_controls", &mut panel, Vec::new());
    let _ = out;
    assert!(panel.controls.is_open(&blur));
    assert!(panel.controls.is_open(&tint));
    assert!(panel.controls.is_open(&fill));

    // Click the disclosure triangle of the first selected effect (Gaussian Blur):
    // both selected effects collapse together, while unselected Fill stays open.
    // Layer header is ~20pt tall; the first effect's disclosure sits at x≈9, y≈28.
    let first_disclosure = pos2(9.0, 28.0);
    click_at(&fx, &mut panel, first_disclosure);
    assert!(!panel.controls.is_open(&blur), "blur should collapse");
    assert!(
        !panel.controls.is_open(&tint),
        "selected tint should collapse with blur"
    );
    assert!(
        panel.controls.is_open(&fill),
        "unselected fill must stay open"
    );

    // Clicking the disclosure again expands both selected effects together.
    click_at(&fx, &mut panel, first_disclosure);
    assert!(panel.controls.is_open(&blur));
    assert!(panel.controls.is_open(&tint));
    assert!(panel.controls.is_open(&fill));

    // Clicking the disclosure of an unselected effect (Fill, collapsed row after
    // collapsing blur+tint first so its y is deterministic) only affects Fill.
    click_at(&fx, &mut panel, first_disclosure);
    assert!(!panel.controls.is_open(&blur) && !panel.controls.is_open(&tint));
    // Now blur is 18pt (y≈20..38), tint is 18pt (y≈38..56), fill starts at y≈56 (center≈64).
    let fill_disclosure = pos2(9.0, 64.0);
    click_at(&fx, &mut panel, fill_disclosure);
    assert!(
        !panel.controls.is_open(&fill),
        "fill itself should collapse"
    );
    assert!(!panel.controls.is_open(&blur) && !panel.controls.is_open(&tint));
    click_at(&fx, &mut panel, fill_disclosure);
    assert!(
        panel.controls.is_open(&fill),
        "clicking unselected fill only expands fill"
    );
    assert!(!panel.controls.is_open(&blur) && !panel.controls.is_open(&tint));
}

/// #2806: right-clicking a parameter's value in Effect Controls opens the
/// property menu and Reset restores that single parameter's default value
/// (including third-party plug-in definitions and relative-point defaults),
/// leaving other modified parameters on the same effect untouched.
#[test]
fn right_click_effect_value_resets_parameter_to_default() {
    use bae_model::effect::{
        EffectDef, EffectParamDef, ParamFlags, ParamKind, PluginRef, param_attr,
    };
    use bae_model::{Time, Value};

    let mut fx = Fx::new();
    // Register a custom plug-in-style effect with a slider and a layer-fraction point.
    let def = EffectDef {
        match_name: "TEST_CustomPlugin".into(),
        name: "Custom Plugin".into(),
        category: "Test".into(),
        plugin: Some(PluginRef {
            id: "test.custom".into(),
            version: "1.0.0".into(),
        }),
        params: vec![
            EffectParamDef {
                id: 1,
                name: "Strength".into(),
                match_name: None,
                kind: ParamKind::Slider {
                    valid_min: 0.0,
                    valid_max: 200.0,
                    slider_min: 0.0,
                    slider_max: 100.0,
                    precision: 1,
                    integer: false,
                    display: String::new(),
                },
                default: Some(Value::Float(25.0)),
                flags: ParamFlags::default(),
            },
            EffectParamDef {
                id: 2,
                name: "Center".into(),
                match_name: None,
                kind: ParamKind::Point,
                default: Some(Value::Vec2([0.5, 0.5])),
                flags: ParamFlags {
                    relative_default: true,
                    ..Default::default()
                },
            },
            EffectParamDef {
                id: 3,
                name: "Other".into(),
                match_name: None,
                kind: ParamKind::Slider {
                    valid_min: 0.0,
                    valid_max: 100.0,
                    slider_min: 0.0,
                    slider_max: 100.0,
                    precision: 1,
                    integer: false,
                    display: String::new(),
                },
                default: Some(Value::Float(10.0)),
                flags: ParamFlags::default(),
            },
        ],
        thread_safe: true,
        gpu: false,
    };
    let regs = registries(&fx.resources).expect("effect registries");
    regs.defs
        .register(
            bae_app::Owner::plugin("test.custom"),
            bae_render::effect::registry_id("TEST_CustomPlugin"),
            def,
        )
        .unwrap();

    let base_layer = fx.comp_with_layer();
    let comp = bae_motion::query::owning_comp(&fx.stage, &base_layer).unwrap();
    let layer = fx
        .run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "size": [1000, 500]}),
        )
        .get("path")
        .and_then(|v| v.as_str())
        .map(|s| PrimPath::new(s).unwrap())
        .unwrap();
    let session = common::session(&fx.resources);
    session.lock().selected_layers = vec![layer.clone()];

    let effect = fx.apply(&layer, "TEST_CustomPlugin");
    let attr1 = param_attr(1);
    let attr2 = param_attr(2);
    let attr3 = param_attr(3);
    fx.run(
        "attr.set_at",
        json!({"path": effect, "attr": attr1, "time": Time::ZERO, "value": Value::Float(87.5)}),
    );
    fx.run(
        "attr.set_at",
        json!({"path": effect, "attr": attr2, "time": Time::ZERO, "value": Value::Vec2([123.0, 45.0])}),
    );
    fx.run(
        "attr.set_at",
        json!({"path": effect, "attr": attr3, "time": Time::ZERO, "value": Value::Float(66.0)}),
    );

    let mut panel = crate::EffectControlsPanel::default();
    let id = PanelId::new("effect_controls");
    let run_panel = |fx: &Fx, panel: &mut crate::EffectControlsPanel, events: Vec<egui::Event>| {
        let mut requests = PanelRequests::default();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut out = fx.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "effect_controls",
                &fx.stage,
                &fx.author,
                &fx.resources,
                &mut requests,
            );
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((
                    t.galley.text().to_owned(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                )),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        for s in &out.shapes {
            collect(&s.shape, &mut texts);
        }
        (requests, texts)
    };

    let right_click_and_reset = |fx: &mut Fx,
                                 panel: &mut crate::EffectControlsPanel,
                                 value_text: &str| {
        let (_, texts) = run_panel(fx, panel, vec![]);
        let target = texts
            .iter()
            .find(|(t, _)| t == value_text)
            .unwrap_or_else(|| panic!("value {value_text:?} not found in {texts:?}"))
            .1
            .center();
        let btn = |pos, button, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        };
        run_panel(
            fx,
            panel,
            vec![
                egui::Event::PointerMoved(target),
                btn(target, egui::PointerButton::Secondary, true),
            ],
        );
        run_panel(
            fx,
            panel,
            vec![
                egui::Event::PointerMoved(target),
                btn(target, egui::PointerButton::Secondary, false),
            ],
        );
        let (_, menu_texts) = run_panel(fx, panel, vec![]);
        assert!(
            menu_texts
                .iter()
                .any(|(t, _)| t == bae_ui::tr("Reveal in Timeline")),
            "property context menu must open on {value_text:?} at {target:?}; got {menu_texts:?}"
        );
        // The popup menu's Reset button appears below the effect header's Reset link.
        let reset_label = bae_ui::tr("Reset");
        let resets: Vec<_> = menu_texts
            .iter()
            .filter(|(t, _)| t == reset_label)
            .collect();
        assert!(
            resets.len() >= 2,
            "expected effect header Reset + property menu Reset, got {resets:?}"
        );
        let reset_pos = resets
            .into_iter()
            .max_by(|(_, a), (_, b)| a.top().total_cmp(&b.top()))
            .unwrap()
            .1
            .center();
        run_panel(
            fx,
            panel,
            vec![
                egui::Event::PointerMoved(reset_pos),
                btn(reset_pos, egui::PointerButton::Primary, true),
            ],
        );
        let (reqs, _) = run_panel(
            fx,
            panel,
            vec![btn(reset_pos, egui::PointerButton::Primary, false)],
        );
        assert!(
            !reqs.invocations.is_empty(),
            "clicking Reset on {value_text:?} must invoke a command"
        );
        for inv in reqs.invocations {
            fx.run(&inv.id, inv.params);
        }
    };

    // Settle layout first, then right-click the slider's value "87.5" -> Reset -> 25.0.
    run_panel(&fx, &mut panel, vec![]);
    right_click_and_reset(&mut fx, &mut panel, "87.5");
    assert_eq!(
        bae_motion::query::sample_attr(&fx.stage, &effect, &attr1, Time::ZERO),
        Some(Value::Float(25.0))
    );
    assert_eq!(
        bae_motion::query::sample_attr(&fx.stage, &effect, &attr3, Time::ZERO),
        Some(Value::Float(66.0)),
        "other parameters must stay untouched"
    );

    // Right-click the relative Point X value "123.0" -> Reset -> [500.0, 250.0] (1000x500 layer).
    right_click_and_reset(&mut fx, &mut panel, "123.0");
    assert_eq!(
        bae_motion::query::sample_attr(&fx.stage, &effect, &attr2, Time::ZERO),
        Some(Value::Vec2([500.0, 250.0]))
    );

    // A window over the panel has the click, not the value under it.
    let (_, texts) = run_panel(&fx, &mut panel, vec![]);
    let at = (texts.iter().find(|(t, _)| t == "66.0")).expect("Other's value");
    let at = at.1.center();
    let mut covered = |events: Vec<egui::Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut requests = PanelRequests::default();
        let mut out = fx.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "effect_controls",
                &fx.stage,
                &fx.author,
                &fx.resources,
                &mut requests,
            );
            panel.ui(ui, &mut cx);
            egui::Area::new("over".into())
                .order(egui::Order::Foreground)
                .fixed_pos(at - vec2(60.0, 30.0))
                .show(ui.ctx(), |ui| {
                    ui.allocate_response(vec2(120.0, 60.0), egui::Sense::click());
                });
        });
        out.textures_delta.clear();
        fn says(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.text() == text,
                egui::Shape::Vec(v) => v.iter().any(|s| says(s, text)),
                _ => false,
            }
        }
        let menu = bae_ui::tr("Reveal in Timeline");
        out.shapes.iter().any(|s| says(&s.shape, menu))
    };
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    covered(vec![egui::Event::PointerMoved(at)]);
    covered(vec![button(true)]);
    covered(vec![button(false)]);
    assert!(!covered(vec![]), "the menu came through what is over it");
}

#[test]
fn unmult_white_background_menu_switches_the_level_in_one_undo_step() {
    use crate::common::{Edit, apply_edit};
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "ADBE Unmult");
    let select = |fx: &mut Fx, to| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("effects");
        let mut cx = PanelContext::new(
            &id,
            "Effects",
            &fx.stage,
            &fx.author,
            &fx.resources,
            &mut requests,
        );
        let session = fx.resources.get::<SharedSession>().unwrap();
        apply_edit(
            &mut cx,
            session,
            &effect,
            "param:0030",
            bae_model::Time::ZERO,
            Edit::Commit(Value::Int(to)),
        );
        assert_eq!(requests.invocations.len(), 1);
        fx.exec_all(requests);
    };
    let check = |fx: &Fx, background, level| {
        let prim = fx.stage.prim(&effect).unwrap();
        assert_eq!(prim.value("param:0030"), Some(&Value::Int(background)));
        assert_eq!(prim.value("param:0031"), Some(&Value::Float(level)));
    };
    select(&mut fx, 2);
    check(&fx, 2, 1.);
    select(&mut fx, 1);
    check(&fx, 1, 0.);
    fx.stage.undo(&fx.author).unwrap();
    check(&fx, 2, 1.);
    fx.stage.undo(&fx.author).unwrap();
    check(&fx, 1, 0.);
    // Direct commands, explicit levels and expressions are independent.
    fx.run(
        "attr.set",
        json!({"path": effect,"attr":"param:0030","value":Value::Int(2)}),
    );
    check(&fx, 2, 0.);
    fx.run(
        "attr.set",
        json!({"path": effect,"attr":"param:0031","value":Value::Float(0.25)}),
    );
    select(&mut fx, 1);
    check(&fx, 1, 0.25);
    fx.run(
        "attr.set",
        json!({"path": effect,"attr":"param:0031","value":Value::Float(0.)}),
    );
    fx.run(
        "attr.set_expression",
        json!({"path":effect, "attr":"param:0031", "source":"0"}),
    );
    select(&mut fx, 2);
    check(&fx, 2, 0.);
}

#[test]
fn lumetri_auto_waits_for_the_input_and_sets_six_sliders_together() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "ADBE Lumetri");
    let def = registries(&fx.resources)
        .unwrap()
        .def("ADBE Lumetri")
        .unwrap();
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let mut panel = crate::EffectControlsPanel::default();
    let basic = def.params.iter().position(|p| p.id == 2).unwrap();
    panel.controls.twirl_group(&effect, &def, basic, true);
    seen(&fx, &mut panel, Vec::new());
    let (_, all) = seen(&fx, &mut panel, Vec::new());
    let at = all
        .iter()
        .find(|(role, label, ..)| {
            *role == egui::accesskit::Role::Button && label == bae_ui::tr("Auto")
        })
        .expect("Auto button")
        .3
        .center();
    for events in click(at) {
        let r = seen(&fx, &mut panel, events).0;
        assert!(!r.invocations.iter().any(|i| i.id == "attr.set_many"));
    }
    assert_eq!(
        session.lock().histogram_wanted.as_ref().map(|(p, _)| p),
        Some(&effect)
    );
    let now = session.lock().active_time();
    let mut bins = Box::new([[0; 256]; 4]);
    for channel in &mut bins[..3] {
        channel[20..=80].fill(5);
    }
    let histogram = std::sync::Arc::new(bae_render::probe::Histogram {
        effect: effect.clone(),
        time: now,
        bins,
    });
    {
        let mut s = session.lock();
        s.histogram = Some(histogram.clone());
        s.histogram_stamp = Some((effect.clone(), now, fx.stage.revision().wrapping_sub(1)));
    }
    assert!(commands(seen(&fx, &mut panel, Vec::new()).0).is_empty());
    {
        let mut s = session.lock();
        s.histogram = Some(histogram);
        s.histogram_stamp = Some((effect.clone(), now, fx.stage.revision()));
    }
    let requests = seen(&fx, &mut panel, Vec::new()).0;
    let edits: Vec<_> = requests
        .invocations
        .iter()
        .filter(|i| i.id == "attr.set_many")
        .collect();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].params["edits"].as_array().unwrap().len(), 6);
    fx.exec_all(requests);
    assert!(
        fx.stage
            .prim(&effect)
            .unwrap()
            .value("param:0011")
            .and_then(Value::as_f64)
            .unwrap()
            > 0.
    );
    assert!(commands(seen(&fx, &mut panel, Vec::new()).0).is_empty());
}

#[test]
fn expression_diagnostic_names_the_effect_and_parameter() {
    let mut fx = Fx::new();
    let layer = fx.comp_with_layer();
    let effect = fx.apply(&layer, "ADBE Slider Control");
    let error = bae_anim::AttrError {
        prim: effect,
        attr: bae_model::effect::param_attr(1),
        message: "Bad argument".into(),
        line: Some(1),
    };
    let text = crate::viewer::errors::describe(&fx.stage, &error);
    assert!(text.contains("Slider Control ▸ Slider"), "{text}");
}

#[test]
fn feedback019_effect_category_and_effect_highlight_inside_their_rows() {
    let mut fx = Fx::new();
    fx.comp_with_layer();
    let mut panel = browser::EffectsPanel::default();
    panel.search("Gaussian Blur");
    let draw =
        |panel: &mut browser::EffectsPanel, events| fx.frame_with_input("effects", panel, events).1;
    let label = |out: &egui::FullOutput, name: &str| {
        out.shapes
            .iter()
            .rev()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == name => Some(t.visual_bounding_rect()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let before = draw(&mut panel, vec![]);
    let category = category_title("Blur & Sharpen");
    let name = effect_name("ADBE Gaussian Blur 2", None);
    for text in [category, name.as_str()] {
        let r = label(&before, text);
        let point = r.center();
        let out = draw(&mut panel, vec![egui::Event::PointerMoved(point)]);
        assert_eq!(label(&out, text), r);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(boxed)
            if boxed.rect.contains(point) && boxed.rect.height() <= 26. && boxed.fill != egui::Color32::TRANSPARENT)), "no hover on {text}");
    }
}

#[test]
fn leaving_number_commits_effect_parameter_once() {
    let mut fx = Fx::new();
    bae_ui::clicks::split_passes(&fx.ctx);
    let layer = fx.comp_with_layer();
    fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    );
    let effect = bae_motion::effect::effects_of(&fx.stage, &layer).remove(0);
    let blur = |fx: &Fx| {
        bae_motion::query::sample_attr(&fx.stage, &effect, "param:0001", bae_model::Time::ZERO)
            .unwrap()
            .as_f64()
            .unwrap()
    };
    let before = blur(&fx);
    let mut panel = crate::EffectControlsPanel::default();
    seen(&fx, &mut panel, Vec::new());
    let (_, widgets) = seen(&fx, &mut panel, Vec::new());
    let at = widgets
        .iter()
        .find(|w| w.0 == egui::accesskit::Role::SpinButton && w.1.contains("Blurriness"))
        .unwrap_or_else(|| panic!("{widgets:?}"))
        .3
        .center();
    for events in click(at) {
        seen(&fx, &mut panel, events);
    }
    seen(&fx, &mut panel, Vec::new());
    let tab = egui::Event::Key {
        key: egui::Key::Tab,
        pressed: true,
        repeat: false,
        physical_key: None,
        modifiers: egui::Modifiers::NONE,
    };
    let mut edits = 0;
    for events in [
        vec![egui::Event::Text("38".into()), tab],
        Vec::new(),
        Vec::new(),
    ] {
        let (r, _) = seen(&fx, &mut panel, events);
        edits += r.invocations.len();
        fx.exec_all(r);
    }
    assert_eq!(blur(&fx), 38.);
    assert_eq!(edits, 1);
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(blur(&fx), before);
}

//! AE-style scripts against a stage, through the same commands the app runs.

use std::sync::Arc;

use bae_app::{Owner, Registry};
use bae_model::effect::OWN_LAYER;
use bae_model::{AuthorId, CommandRegistry, EffectDef, ParamKind, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_script::{RUN_SCRIPT, RunScript, ScriptEnv, ScriptReport};
use serde_json::{Value as Json, json};

const SEC: i64 = Time::FLICKS_PER_SECOND;

#[test]
fn original_compatibility_scripts_run_as_files() {
    for (name, source) in [
        ("precompose", include_str!("compat/precompose.jsx")),
        ("ease", include_str!("compat/ease.jsx")),
        ("markers", include_str!("compat/markers.jsx")),
        ("mask-shape", include_str!("compat/mask-shape.jsx")),
    ] {
        let report = Fx::new().script(source, json!({}));
        assert_eq!(report.error, None, "{name}");
    }
}

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    defs: Arc<Registry<EffectDef>>,
    author: AuthorId,
}

/// Numbers as f64 (JavaScript prints `25.0` as `25`).
fn norm(j: Json) -> Json {
    match j {
        Json::Number(n) => json!(n.as_f64().unwrap()),
        Json::Array(a) => Json::Array(a.into_iter().map(norm).collect()),
        Json::Object(o) => Json::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

impl Fx {
    fn new() -> Self {
        let defs = Arc::new(Registry::<EffectDef>::new());
        let blur = EffectDef {
            match_name: "ADBE Gaussian Blur 2".into(),
            name: "Gaussian Blur".into(),
            category: "Blur & Sharpen".into(),
            plugin: None,
            params: vec![bae_model::EffectParamDef {
                id: 1,
                name: "Blurriness".into(),
                match_name: Some("ADBE Gaussian Blur 2-0001".into()),
                kind: bae_model::ParamKind::Slider {
                    valid_min: 0.0,
                    valid_max: 1000.0,
                    slider_min: 0.0,
                    slider_max: 50.0,
                    precision: 1,
                    integer: false,
                    display: "none".into(),
                },
                default: Some(Value::Float(0.0)),
                flags: Default::default(),
            }],
            thread_safe: true,
            gpu: true,
        };
        defs.register(Owner::Core, "ADBE%20Gaussian%20Blur%202", blur)
            .unwrap();
        let layer_control = EffectDef {
            match_name: "ADBE Layer Control".into(),
            name: "Layer Control".into(),
            category: "Expression Controls".into(),
            plugin: None,
            params: vec![bae_model::EffectParamDef {
                id: 1,
                name: "Layer".into(),
                match_name: Some("ADBE Layer Control-0001".into()),
                kind: bae_model::ParamKind::Layer,
                default: None,
                flags: Default::default(),
            }],
            thread_safe: true,
            gpu: true,
        };
        defs.register(Owner::Core, "ADBE%20Layer%20Control", layer_control)
            .unwrap();
        let mut reg = bae_script::standard_commands(defs.clone());
        reg.register(RunScript::standalone(defs.clone())).unwrap();
        Fx {
            stage: Stage::new(),
            reg,
            defs,
            author: AuthorId::new("user:test").unwrap(),
        }
    }

    /// Runs a script through `script.run` (one undo step), like the menu does.
    fn script(&mut self, source: &str, extra: Json) -> ScriptReport {
        let mut params = json!({ "source": source, "name": "test.jsx" });
        if let Json::Object(m) = extra {
            params.as_object_mut().unwrap().extend(m);
        }
        let out = self
            .reg
            .execute(&mut self.stage, &self.author, RUN_SCRIPT, params)
            .unwrap_or_else(|e| panic!("script.run: {e}"))
            .output;
        serde_json::from_value(out).unwrap()
    }

    fn ok(&mut self, source: &str) -> Json {
        let r = self.script(source, json!({}));
        assert_eq!(r.error, None, "log: {:?}", r.log);
        norm(r.result)
    }

    fn comps(&self) -> Vec<PrimPath> {
        query::comps(&self.stage)
    }
}

#[test]
fn collection_loops_ask_the_host_a_few_times_and_refresh_after_edits() {
    let mut fx = Fx::new();
    fx.ok(r#"
        var f = app.project.items.addFolder("Examples");
        var c = f.items.addComp("Loop", 100, 100, 1, 4, 24);
        for (var i = 0; i < 8; i++) c.layers.addNull();
        var p = c.layer(1).position;
        for (var k = 0; k < 8; k++) p.setValueAtTime(k / 4, [k, k]);
        0
    "#);
    let out = fx.ok(r#"
        var calls = {}, bridge = typeof __hostValue === "function" ? "__hostValue" : "__host";
        var host = $.global[bridge];
        $.global[bridge] = function(m, args) {
            calls[m] = (calls[m] || 0) + 1;
            return host(m, args);
        };
        var project = app.project, comp, folder;
        for (var i = 1; i <= project.numItems; i++) {
            var item = project.item(i);
            if (item.name === "Loop") comp = item;
            if (item.name === "Examples") folder = item;
        }
        var ids = [], roots = project.rootFolder.items;
        for (var i = 1; i <= roots.length; i++) ids.push(roots[i].id);
        var children = folder.items, layers = comp.layers, indices = 0;
        for (var i = 1; i <= layers.length; i++) indices += layers[i].index;
        var p = layers[1].position, total = 0;
        for (var k = 1; k <= p.numKeys; k++) total += p.keyTime(k) + p.keyValue(k)[0];
        p.keyValue(1)[0] = 99;
        var initial = [calls.items, calls.layers, calls.item || 0, calls.layer || 0, calls.prop,
                       children.length, children[1].id === comp.id, indices, total, p.keyValue(1)[0]];
        var held = layers[1], added = layers.addText("New");
        var afterAdd = [layers.length, layers[1] instanceof TextLayer, held.index];
        added.remove();
        p.removeKey(1);
        folder.items.addFolder("Nested");
        [initial, afterAdd, layers.length, held.index, p.numKeys, p.keyValue(1)[0], children.length]
    "#);
    assert_eq!(
        out,
        norm(json!([
            [2, 1, 0, 0, 1, 1, true, 36, 35, 0],
            [9, true, 2],
            8,
            1,
            7,
            1,
            2
        ]))
    );
}

/// A script asks where the controls of its window are and how large (AE 26.2.1): there is no size
/// before the first layout, one that is set holds, `notify` clicks as a user does.
#[test]
fn script_windows_have_sizes() {
    let out = Fx::new().ok(r#"
        var w = new Window("palette", "Sizes"), g = w.add("group"), ok = g.add("button", undefined, "OK"), check = g.add("checkbox", undefined, "Check me");
        var p = w.add("panel", undefined, "Panel"), wide = p.add("button", undefined, "x");
        wide.size = [200, 40];
        var r = [ok.size === undefined, p.bounds === undefined, String(wide.size)];
        w.layout.layout(true);
        r.push(String(ok.size), String(wide.size), String(p.size), String(p.location), String(w.size), ok.bounds.right, wide.windowBounds.left);
        p.size.height = Math.min(p.size.height, 30);
        r.push(String(p.size), p.bounds.bottom - p.bounds.top);
        w.layout.layout(true);
        r.push(String(p.size));
        ok.bounds = [1, 2, 51, 22];
        ok.size.width = 77;
        r.push(String(ok.bounds), ok.bounds[2], ok.size.length);
        check.onClick = function () { r.push("click " + this.value); };
        check.notify(); check.notify("onClick"); check.notify("onChange");
        var fill = new Window("palette", "Fill");
        fill.alignChildren = ["fill", "fill"];
        var a = fill.add("button", undefined, "a"), row = fill.add("group"), b = row.add("button", undefined, "b");
        b.alignment = ["fill", "bottom"];
        fill.layout.layout(true);
        fill.size = [400, 300];
        fill.layout.resize();
        r.push(String(a.size), String(b.location), String(b.size));
        var help = new Window("palette", "Help"), long = "";
        for (var i = 0; i < 30; i++) long += "The quick brown fox ";
        var text = help.add("statictext", undefined, long, {multiline: true}), given = help.add("statictext", [15, 15, 315, 95], long, {multiline: true});
        var two = help.add("statictext", undefined, "one\ntwo", {multiline: true}), one = help.add("statictext", undefined, "one\ntwo");
        help.layout.layout(true);
        r.push(text.size.width, text.size.height > 300, String(given.size), two.size.height, one.size.height);
        r
    "#);
    assert_eq!(
        out,
        norm(json!([
            true,
            true,
            "200,40",
            "80,31",
            "200,40",
            "230,60",
            "15,61",
            "260,136",
            80,
            30,
            "230,30",
            30,
            "230,60",
            "1,2,78,22",
            78,
            2,
            "click true",
            "click false",
            "370,128",
            "0,97",
            "370,31",
            200,
            true,
            "300,80",
            54,
            19
        ]))
    );
}

/// `list.selection == 1`, `layers[list.selection.index]`, `"use " + list.selection.text`: how a
/// script finds out what was chosen (AE 26.2.1).
#[test]
fn a_list_item_is_its_number_or_its_text() {
    let out = Fx::new().ok(r#"
        var w = new Window("palette", "Lists"), list = w.add("dropdownlist", undefined, ["zero", "one", "two"]);
        list.selection = 1;
        var s = list.selection, found = -1;
        for (var i = 0; i < 3; i++) if (list.selection == i) found = i;
        [found, Number(s), s.valueOf(), String(s), s == "one", s.index, list.find("two").index, list.items[1] === s]
    "#);
    assert_eq!(out, norm(json!([1, 1, 1, "one", false, 1, 2, true])));
}

/// A script that chooses in a list hears of it as when the user does, once and only when the
/// choice is another one; it does not for any other control (AE 26.2.1).
#[test]
fn a_choice_the_script_makes_is_told_to_it() {
    let out = Fx::new().ok(r#"
        var w = new Window("palette", "Told"), told = [], r = [];
        var list = w.add("dropdownlist", undefined, ["a", "b", "c"]), box = w.add("listbox", undefined, ["a", "b", "c"], {multiselect: true});
        var tree = w.add("treeview"), node = tree.add("node", "n"), check = w.add("checkbox"), slider = w.add("slider");
        list.onChange = function () { told.push("list " + (this.selection && this.selection.text)); };
        box.onChange = function () { told.push("box " + (this.selection ? this.selection.length : 0)); };
        tree.onChange = function () { told.push("tree"); };
        tree.onExpand = function (item) { told.push("open " + item.text); };
        check.onClick = check.onChange = slider.onChange = slider.onChanging = function () { told.push("not this"); };
        list.selection = 1; list.selection = 1; list.selection = list.items[2]; list.remove(2); list.items[0].selected = true;
        list.removeAll(); list.add("item", "z"); list.selection = 0;
        box.selection = [0, 2]; box.selection = [0, 2]; box.selection = null;
        tree.selection = node; node.expanded = true; node.expanded = true;
        check.value = true; slider.value = 30;
        told
    "#);
    assert_eq!(
        out,
        norm(json!([
            "list b",
            "list c",
            "list null",
            "list a",
            "list null",
            "list z",
            "box 2",
            "box 0",
            "tree",
            "open n"
        ]))
    );
}

#[test]
fn creates_comps_and_layers_like_ae() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        #target aftereffects
        app.beginUndoGroup("Make lower third");
        var comp = app.project.items.addComp("Lower Third", 1280, 720, 1, 5, 25);
        var bg = comp.layers.addSolid([0.1, 0.2, 0.8], "Bar", 1280, 120, 1);
        var title = comp.layers.addText("Hello BAE");
        var ctrl = comp.layers.addNull();
        ctrl.name = "Controller";
        title.parent = ctrl;
        app.endUndoGroup();
        [comp.name, comp.width, comp.frameRate, comp.duration, comp.numLayers,
         comp.layer(1).name, comp.layer(3).name, title.parent.name,
         bg instanceof AVLayer, title instanceof TextLayer, comp instanceof CompItem]
    "#);
    assert_eq!(
        out,
        norm(json!([
            "Lower Third",
            1280,
            25.0,
            5.0,
            3,
            "Controller",
            "Bar",
            "Controller",
            true,
            true,
            true
        ]))
    );
    let comp = fx.comps().pop().unwrap();
    let layers = query::comp_layers(&fx.stage, &comp);
    assert_eq!(layers.len(), 3);
    // Text layer kind and source text.
    let title = &layers[1];
    assert_eq!(query::layer_kind(&fx.stage, title).as_deref(), Some("text"));
    // The whole script is one undo step, named by beginUndoGroup… through
    // script.run the step carries the command title.
    assert!(fx.stage.undo(&fx.author).is_some());
    assert!(fx.comps().is_empty(), "one undo removes everything");
    assert!(!fx.stage.can_undo(&fx.author));
}

/// A layer that has no layer styles yet has AE's values all the same, at any time and unchanged; its
/// markers are changed when there are some (AE 26.2.1).
#[test]
fn unused_styles_and_markers_are_as_they_start() {
    let out = Fx::new().ok(r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 2, 25), l = c.layers.addSolid([1, 1, 1], "S", 10, 10, 1);
        var shadow = l.property("ADBE Layer Styles").property("dropShadow/enabled"), blur = shadow.property("dropShadow/blur");
        var r = [blur.isModified, blur.valueAtTime(1, false), blur.value, l.marker.isModified, l("opacity").value];
        blur.setValue(9);
        l.marker.setValueAtTime(0, new MarkerValue("m"));
        r.concat([blur.isModified, blur.valueAtTime(1, false), shadow.property("dropShadow/distance").isModified, l.marker.isModified])
    "#);
    assert_eq!(
        out,
        norm(json!([false, 5, 5, false, 100, true, 9, false, true]))
    );
}

/// A layer that is not 3D has no depth (AE 26.2.1): an expression's third number is dropped, a
/// script's too, and it is not there when the layer becomes 3D. A layer has its item's label.
#[test]
fn flat_layers_have_no_depth_and_layers_their_items_label() {
    let out = Fx::new().ok(r#"
        var c = app.project.items.addComp("C", 640, 360, 1, 4, 25), l = c.layers.addSolid([1, 1, 1], "S", 40, 40, 1);
        var r = [];
        l.position.expression = "[1, 2, 3]"; r.push(l.position.value, l.position.valueAtTime(1, false)); l.position.expression = "";
        l.scale.expression = "[50, 60, 70]"; r.push(l.scale.value); l.scale.expression = "";
        l.position.setValue([7, 8, 9]); l.threeDLayer = true; r.push(l.position.value);
        l.position.expression = "[1, 2, 3]"; r.push(l.position.value);
        r.push(l.label, l.source.label, c.layers.add(l.source).label, c.layers.addNull().source.label);
        l.source.label = 9; r.push(c.layers.add(l.source).label);
        r
    "#);
    assert_eq!(
        out,
        norm(json!([
            [1, 2, 0],
            [1, 2, 0],
            [50, 60, 100],
            [7, 8, 0],
            [1, 2, 3],
            1,
            1,
            1,
            1,
            9
        ]))
    );
}

/// The values and groups AE 26.2.1 has on a layer itself.
#[test]
fn layers_have_their_values_by_short_names() {
    let out = Fx::new().ok(r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 2, 25), l = c.layers.addSolid([1, 1, 1], "S", 10, 10, 1);
        var t = c.layers.addText("x"), s = c.layers.addShape(), cam = c.layers.addCamera("cam", [1, 1]);
        l.threeDLayer = true;
        l.zRotation.setValue(30);
        function of(layer, names) { for (var i = 0, o = []; i < names.length; i++) o.push(layer[names[i]] === undefined ? "none" : layer[names[i]].matchName.replace("ADBE ", "")); return o.join(","); }
        [l.rotation.value, of(l, ["zRotation", "xRotation", "orientation", "pointOfInterest", "Position", "Transform", "ambient", "castsShadows", "indexOfRefraction", "audioLevels", "Marker"]),
            of(cam, ["anchorPoint", "zRotation", "ambient", "audioLevels"]), of(t, ["Text", "Contents"]), of(s, ["Text", "Contents"])]
    "#);
    assert_eq!(
        out,
        norm(json!([
            30,
            "Rotate Z,Rotate X,Orientation,Anchor Point,Position,Transform Group,Ambient Coefficient,Casts Shadows,Index of Refraction,Audio Levels,Marker",
            "Anchor Point,Rotate Z,none,none",
            "Text Properties,none",
            "none,Root Vectors Group"
        ]))
    );
}

/// A script reads AE's small integer ids of what it just made, and they
/// stay those ids after the script (plug-ins and later scripts find them).
#[test]
fn ids_are_given_when_made() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("Ids", 100, 100, 1, 5, 25);
        var before = app.project.itemByID(c.id).numLayers;
        var l = c.layers.addNull();
        [c.id, l.id, app.project.layerByID(l.id).name, app.project.itemByID(c.id).name, before]
    "#);
    let comp = fx.comps().pop().unwrap();
    let layer = query::comp_layers(&fx.stage, &comp).remove(0);
    let (c, l) = (
        fx.stage.ae_id(&comp).unwrap(),
        fx.stage.ae_id(&layer).unwrap(),
    );
    assert_eq!(l, c + 1);
    assert_eq!(out, norm(json!([c, l, "Null 1", "Ids", 0])));
    let later = fx.ok(&format!("app.project.layerByID({l}).name"));
    assert_eq!(later, json!("Null 1"));
}

/// A camera and a light a script adds, their options and a layer's material: names, values
/// and order as AE 26.2.1 has them.
#[test]
fn cameras_lights_and_materials_like_ae() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("Stage", 320, 180, 1, 2, 25);
        var cam = c.layers.addCamera("Cam", [160, 90]), light = c.layers.addLight("Key", [60, 20]);
        function round(v) { var r = [], i; for (i = 0; i < v.length; i += 1) r.push(Math.round(v[i] * 1e4) / 1e4); return r; }
        var t = cam.property("ADBE Transform Group"), o = cam.property("ADBE Camera Options Group"), names = [], i;
        for (i = 1; i <= o.numProperties; i += 1) names.push(o.property(i).matchName);
        var stand = [round(t.property("ADBE Position").value), round(t.property("ADBE Anchor Point").value),
            t.property(1).name, round(light.transform.position.value), round(light.transform.pointOfInterest.value)];
        t.property("ADBE Anchor Point").setValue([10, 20, 30]);
        o.property("ADBE Camera Zoom").setValueAtTime(0, 200);
        o.property("ADBE Camera Zoom").setValueAtTime(1, 400);
        cam.cameraOption.depthOfField.setValue(true);
        cam.irisShape.setValue(6);
        var read = [cam.zoom.valueAtTime(0.5, false), Number(o.property("Depth of Field").value), cam.cameraOption.irisShape.value,
            round(cam.pointOfInterest.value)];
        var solid = c.layers.addSolid([1, 0, 0], "s", 10, 10, 1), m = solid.property("ADBE Material Options Group");
        solid.threeDLayer = true;
        m.property("ADBE Casts Shadows").setValue(1);
        solid.materialOption.specularShininess.setValue(80);
        [stand, names.length, names[0], names[12], read, m.numProperties, m.property(1).value,
            m.property("ADBE Shininess Coefficient").value, m.property("Ambient").value, cam.materialOption === undefined]
    "#);
    assert_eq!(
        out,
        norm(json!([
            [
                [0, 0, -444.4444],
                [160, 90, 0],
                "Point of Interest",
                [0, 0, -222.2222],
                [60, 20, 0]
            ],
            13,
            "ADBE Camera Zoom",
            "ADBE Iris Hightlight Saturation",
            [300, 1, 6, [10, 20, 30]],
            17,
            1,
            80,
            100,
            true
        ]))
    );
}

/// AE's comp render settings read and set as in AE (what AEGP's Comp suite
/// setters go through).
#[test]
fn comp_render_settings_like_ae() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("Settings", 640, 360, 1, 10, 25);
        var before = [c.resolutionFactor, c.shutterAngle, c.shutterPhase,
            c.motionBlurSamplesPerFrame, c.motionBlurAdaptiveSampleLimit, c.motionBlur,
            c.draft3d, c.hideShyLayers, c.workAreaStart, c.workAreaDuration];
        c.resolutionFactor = [2, 2];
        c.shutterAngle = 90;
        c.shutterPhase = -45;
        c.motionBlurSamplesPerFrame = 8;
        c.motionBlurAdaptiveSampleLimit = 64;
        c.motionBlur = true;
        c.frameBlending = true;
        c.draft3d = true;
        c.hideShyLayers = true;
        c.preserveNestedResolution = true;
        c.workAreaStart = 2;
        c.workAreaDuration = 4;
        c.displayStartTime = 1;
        [before, [c.resolutionFactor, c.shutterAngle, c.shutterPhase,
            c.motionBlurSamplesPerFrame, c.motionBlurAdaptiveSampleLimit, c.motionBlur,
            c.frameBlending, c.draft3d, c.hideShyLayers, c.preserveNestedResolution,
            c.workAreaStart, c.workAreaDuration, c.displayStartTime]]
    "#);
    assert_eq!(
        out,
        norm(json!([
            [[1, 1], 180, 0, 16, 128, false, false, false, 0, 10],
            [
                [2, 2],
                90,
                -45,
                8,
                64,
                true,
                true,
                true,
                true,
                true,
                2,
                4,
                1
            ]
        ]))
    );
}

#[test]
fn keyframes_and_values() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var comp = app.project.items.addComp("C", 1920, 1080, 1, 10, 30);
        var s = comp.layers.addSolid([1, 1, 1], "S", 100, 100, 1);
        var pos = s.property("Transform").property("Position");
        pos.setValue([100, 200]);
        var before = pos.value;
        s.transform.position.setValueAtTime(0, [0, 0]);
        s.position.setValueAtTime(1, [300, 400]);
        var o = s.property("Opacity");
        o.setValue(50);
        var mid = pos.valueAtTime(0.5);
        var k = pos.addKey(2);
        pos.removeKey(1);
        [before, pos.numKeys, pos.keyTime(1), pos.keyValue(1), mid, o.value, k,
         s.property("ADBE Transform Group").property("ADBE Opacity").value]
    "#);
    let a = out.as_array().unwrap();
    assert_eq!(a[0], json!([100.0, 200.0, 0.0]));
    assert_eq!(a[1], json!(2.0));
    assert_eq!(a[2], json!(1.0));
    assert_eq!(a[3], json!([300.0, 400.0, 0.0]));
    let mid = a[4].as_array().unwrap();
    assert!(mid[0].as_f64().unwrap() > 0.0 && mid[0].as_f64().unwrap() < 300.0);
    assert_eq!(a[5], json!(50.0));
    assert_eq!(a[6], json!(3.0), "the new key at 2 s is the third");
    assert_eq!(a[7], json!(50.0));

    let comp = fx.comps().pop().unwrap();
    let layer = query::comp_layers(&fx.stage, &comp).remove(0);
    let keys: Vec<i64> = query::attr_spec(&fx.stage, &layer, "transform:position")
        .unwrap()
        .keyframes
        .keys()
        .map(|t| t.0)
        .collect();
    assert_eq!(keys, vec![SEC, 2 * SEC]);
}

/// AE's keyframe options (continuous, auto-Bezier, roving, spatial tangents,
/// labels), value types, interpolation validity and separated dimensions.
#[test]
fn keyframe_options_value_types_and_separated_dimensions() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var comp = app.project.items.addComp("C", 400, 300, 1, 5, 25);
        var s = comp.layers.addSolid([1, 1, 1], "S", 100, 100, 1);
        var p = s.position, o = s.opacity, kit = KeyframeInterpolationType;
        p.setValueAtTime(0, [0, 0]); p.setValueAtTime(1, [100, 50]); p.setValueAtTime(2, [10, 10]);
        o.setValueAtTime(0, 0); o.setValueAtTime(1, 100);
        p.setTemporalContinuousAtKey(2, true);
        p.setSpatialAutoBezierAtKey(2, true);
        p.setRovingAtKey(2, true);
        p.setSpatialTangentsAtKey(1, [1, 2], [3, 4]);
        p.setLabelAtKey(1, 5);
        var separated = p.dimensionsSeparated;
        p.dimensionsSeparated = true;
        [p.keyTemporalContinuous(2), p.keySpatialAutoBezier(2), p.keyRoving(2),
         p.keyTemporalAutoBezier(2), p.keyInSpatialTangent(1).slice(0, 2),
         p.keyOutSpatialTangent(1).slice(0, 2), p.keyLabel(1),
         p.isSpatial, o.isSpatial,
         o.propertyValueType === PropertyValueType.OneD,
         o.isInterpolationTypeValid(kit.BEZIER), o.isInterpolationTypeValid(kit.HOLD),
         separated, s.position.dimensionsSeparated]
    "#);
    assert_eq!(
        out,
        norm(json!([
            true,
            true,
            true,
            false,
            [1, 2],
            [3, 4],
            5,
            true,
            false,
            true,
            true,
            true,
            false,
            true
        ]))
    );
}

/// A stroke's Dashes as scripts add them: `addProperty` gives 10 px and keeps
/// a dash the stroke has.
#[test]
fn stroke_dashes_are_added_by_scripts() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 400, 300, 1, 5, 25);
        var root = c.layers.addShape().property("ADBE Root Vectors Group");
        var stroke = root.addProperty("ADBE Vector Graphic - Stroke");
        var dashes = stroke.property("ADBE Vector Stroke Dashes");
        var added = dashes.addProperty("ADBE Vector Stroke Dash 1").value;
        dashes.property("ADBE Vector Stroke Dash 1").setValue(40);
        var kept = dashes.addProperty("ADBE Vector Stroke Dash 1").value;
        dashes.addProperty("ADBE Vector Stroke Gap 1").setValue(20);
        var offset = dashes.addProperty("ADBE Vector Stroke Offset");
        offset.setValueAtTime(0, 0);
        offset.setValueAtTime(1, 60);
        [added, kept, dashes.property("ADBE Vector Stroke Gap 1").value, offset.numKeys,
         offset.valueAtTime(0.5, false), dashes.canAddProperty("ADBE Vector Stroke Gap 3"),
         dashes.property("ADBE Vector Stroke Dash 1").name]
    "#);
    assert_eq!(out, norm(json!([10, 40, 20, 2, 30, true, "Dash"])));
}

/// AE's property trees for shape contents and text animators, added and
/// edited through `addProperty`, with AE's values (menu numbers); items and
/// layers are the same objects each time.
#[test]
fn shape_contents_text_animators_and_object_identity() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 400, 300, 1, 5, 25);
        var s = c.layers.addShape();
        var root = s.property("ADBE Root Vectors Group");
        var grp = root.addProperty("ADBE Vector Group");
        var contents = grp.property("ADBE Vectors Group");
        var rect = contents.addProperty("ADBE Vector Shape - Rect");
        rect.property("ADBE Vector Rect Size").setValue([200, 100]);
        var fill = contents.addProperty("ADBE Vector Graphic - Fill");
        fill.property("ADBE Vector Fill Color").setValue([0, 1, 0, 1]);
        var trim = contents.addProperty("ADBE Vector Filter - Trim");
        trim.property("ADBE Vector Trim End").setValue(50);
        trim.property("ADBE Vector Trim Type").setValue(2);
        var t = c.layers.addText("Hello");
        var anims = t.property("ADBE Text Properties").property("ADBE Text Animators");
        var an = anims.addProperty("ADBE Text Animator");
        var none = an.property("ADBE Text Selectors").numProperties;
        var sel = an.property("ADBE Text Selectors").addProperty("ADBE Text Selector");
        var op = an.property("ADBE Text Animator Properties").addProperty("ADBE Text Opacity");
        op.setValue(0);
        sel.property("ADBE Text Percent End").setValue(50);
        [root.numProperties, contents.numProperties, rect.property("Size").value,
         fill.property("Color").value, trim.property("End").value, trim.property("ADBE Vector Trim Type").value,
         grp.property("ADBE Vector Transform Group").property("ADBE Vector Position").value,
         anims.numProperties, none, an.property("ADBE Text Selectors").numProperties,
         an.property("ADBE Text Animator Properties").numProperties, op.value,
         sel.property("ADBE Text Percent End").value,
         c.layer(1) === c.layer(1), c.layer(1).containingComp === c, app.project.item(1) === c]
    "#);
    assert_eq!(
        out,
        norm(json!([
            1,
            3,
            [200, 100],
            [0, 1, 0, 1],
            50,
            2,
            [0, 0],
            1,
            0,
            1,
            1,
            0,
            50,
            true,
            true,
            true
        ]))
    );
}

/// CompItem.duplicate, moving items with `parentFolder`, `layer.stretch`,
/// sourcePointToComp / compPointToSource, `app.effects` and AE's text enums.
#[test]
fn duplicate_move_stretch_points_and_effects() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("Main 1", 400, 300, 1, 5, 25);
        var n = c.layers.addNull();
        n.position.setValue([100, 50]);
        var copy = c.duplicate();
        var f = app.project.items.addFolder("Kept");
        copy.parentFolder = f;
        n.stretch = 200;
        [copy.name, copy.numLayers, copy.parentFolder === f, n.stretch,
         n.sourcePointToComp([0, 0]), n.compPointToSource([100, 50]),
         ParagraphDirection.DIRECTION_RIGHT_TO_LEFT, app.effects.length, app.effects[0].matchName]
    "#);
    assert_eq!(
        out,
        norm(json!([
            "Main 2",
            1,
            true,
            200,
            [100, 50],
            [0, 0],
            10213,
            2,
            "ADBE Gaussian Blur 2"
        ]))
    );
}

/// `setPropertyParameters` stores a Dropdown Menu Control's own items on the
/// effect (`menu_items`, a JSON list), as AE keeps them per instance.
/// AE's Dropdown Menu Control, registered on `fx`.
fn register_dropdown(fx: &Fx) {
    let dropdown = EffectDef {
        match_name: "ADBE Dropdown Control".into(),
        name: "Dropdown Menu Control".into(),
        category: "Expression Controls".into(),
        plugin: None,
        params: vec![bae_model::EffectParamDef {
            id: 1,
            name: "Menu".into(),
            match_name: None,
            kind: bae_model::ParamKind::Popup {
                options: vec!["Item 1".into(), "Item 2".into()],
            },
            default: Some(Value::Int(1)),
            flags: Default::default(),
        }],
        thread_safe: true,
        gpu: false,
    };
    fx.defs
        .register(Owner::Core, "ADBE%20Dropdown%20Control", dropdown)
        .unwrap();
}

/// `property(n)` is AE's n-th parameter: the menu BAE has beside a layer
/// parameter is not among them.
#[test]
fn effect_parameters_are_numbered_as_in_ae() {
    let mut fx = Fx::new();
    let param = |id, name: &str, listed: bool, kind| bae_model::EffectParamDef {
        id,
        name: name.into(),
        match_name: listed.then(|| format!("CC Glass-{id:04}")),
        kind,
        default: None,
        flags: bae_model::ParamFlags {
            hidden: !listed,
            ..Default::default()
        },
    };
    let menu = |n: usize| bae_model::ParamKind::Popup {
        options: (1..=n).map(|i| format!("Item {i}")).collect(),
    };
    let glass = EffectDef {
        match_name: "CC Glass".into(),
        name: "CC Glass".into(),
        category: "Stylize".into(),
        plugin: None,
        params: vec![
            param(1, "Surface", true, bae_model::ParamKind::GroupStart),
            param(2, "Bump Map", true, bae_model::ParamKind::Layer),
            param(10002, "Input Stage", false, menu(3)),
            param(3, "Property", true, menu(6)),
        ],
        thread_safe: true,
        gpu: true,
    };
    fx.defs.register(Owner::Core, "CC%20Glass", glass).unwrap();
    let got = fx.ok(r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 1, 25);
        var e = c.layers.addNull().property("ADBE Effect Parade").addProperty("CC Glass");
        e.property(3).setValue(6);
        [e.numProperties, e.property(3).name, e.property("Property").value, e.property("Property").propertyIndex];
    "#);
    assert_eq!(got, norm(json!([3, "Property", 6, 3])));
}

#[test]
fn dropdown_menu_items_are_set_per_effect() {
    let mut fx = Fx::new();
    register_dropdown(&fx);
    fx.ok(r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 1, 25);
        var e = c.layers.addNull().property("ADBE Effect Parade").addProperty("ADBE Dropdown Control");
        e.property(1).setPropertyParameters(["Fast", "Slow", "(-", "Off"]);
    "#);
    // Its items and the one chosen, in words.
    let words = fx.ok(
        r#"var d = app.project.item(1).layer(1).property("ADBE Effect Parade").property(1).property(1), was = d.valueText;
           d.setValue(4); [was, d.valueText, d.propertyParameters]"#,
    );
    assert_eq!(words, json!(["Fast", "Off", ["Fast", "Slow", "(-", "Off"]]));
    let comp = fx.comps().pop().unwrap();
    let layer = query::comp_layers(&fx.stage, &comp).remove(0);
    let effect = fx.stage.children(&layer.child("effects").unwrap())[0].clone();
    let view = fx.stage.prim(&effect).unwrap();
    assert_eq!(
        query::static_value(&view, "menu_items"),
        Some(Value::String(r#"["Fast","Slow","(-","Off"]"#.into()))
    );
}

#[test]
fn errors_keep_earlier_changes_and_report_the_line() {
    let mut fx = Fx::new();
    let r = fx.script(
        "var c = app.project.items.addComp('Kept', 640, 360, 1, 2, 24);\n\
         c.layers.addNull();\n\
         undefinedThing.foo();\n\
         c.layers.addNull();",
        json!({}),
    );
    let err = r.error.expect("error");
    assert!(err.contains("line 3"), "{err}");
    let comp = fx.comps().pop().expect("the comp is kept");
    assert_eq!(query::comp_layers(&fx.stage, &comp).len(), 1);
    // setValue on keyframed properties fails like AE.
    let r = fx.script(
        "var kept;\n\
         for (var i = 1; i <= app.project.numItems; i++) if (app.project.item(i).name === 'Kept') kept = app.project.item(i);\n\
         var l = kept.layer(1);\n\
         l.opacity.setValueAtTime(0, 10);\n\
         l.opacity.setValue(20);",
        json!({}),
    );
    assert!(r.error.unwrap().contains("setValueAtTime"));
    // A script cannot run scripts.
    let r = fx.script(
        "bae.commands.invoke('script.run', {source: '1'})",
        json!({}),
    );
    assert!(r.error.unwrap().contains("cannot run another script"));
}

#[test]
fn active_comp_selection_alerts_and_commands() {
    let mut fx = Fx::new();
    fx.ok("var c = app.project.items.addComp('Main', 1920, 1080, 1, 10, 30); c.layers.addShape(); c.layers.addNull();");
    let comp = fx.comps().pop().unwrap();
    let layers = query::comp_layers(&fx.stage, &comp);
    let r = fx.script(
        r#"
        var comp = app.project.activeItem;
        if (!(comp instanceof CompItem)) alert("Select a composition");
        var sel = comp.selectedLayers;
        for (var i = 0; i < sel.length; i++) sel[i].name = "Picked " + (i + 1);
        $.writeln("renamed " + sel.length);
        alert("done");
        bae.commands.invoke("comp.set_settings", { comp: comp.primPath, width: 1280 });
        var classes = [app instanceof Application, app.project instanceof Project,
            comp instanceof AVItem, comp.layers[2] instanceof ShapeLayer,
            app.project.renderQueue instanceof RenderQueue];
        [sel.length, comp.width, comp.layers[2].name, comp.layers.length, classes]
        "#,
        json!({ "active_comp": comp, "selected_layers": [layers[1]] }),
    );
    assert_eq!(r.error, None);
    assert_eq!(r.alerts, vec!["done".to_owned()]);
    assert_eq!(r.log, vec!["renamed 1".to_owned()]);
    assert_eq!(
        norm(r.result),
        norm(json!([
            1,
            1280,
            "Picked 1",
            2,
            [true, true, true, true, true]
        ]))
    );
}

#[test]
fn layer_comment_survives_another_script_and_a_reorder() {
    let mut fx = Fx::new();
    let first = fx.ok(r#"
        var c = app.project.items.addComp("Main", 640, 360, 1, 4, 24);
        var layer = c.layers.addNull(), before = layer.comment;
        layer.comment = "Backdrop:42";
        c.layers.addNull();
        before
    "#);
    assert_eq!(first, json!(""));
    assert_eq!(
        fx.ok("app.project.item(1).layer(2).comment"),
        json!("Backdrop:42")
    );
}

#[test]
fn effects_text_and_expressions() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp('FX', 640, 360, 1, 4, 24);
        var t = c.layers.addText("one");
        t.property("Source Text").setValue("two");
        var doc = t.text.sourceText.value;
        var blur = t.property("Effects").addProperty("Gaussian Blur");
        blur.property("Blurriness").setValue(12);
        var again = t.effect("Gaussian Blur")("Blurriness").value;
        t.transform.rotation.expression = "time * 90";
        [doc.text, doc instanceof TextDocument, blur.matchName, blur.pointSpace, again,
         t.property("Effects").numProperties, t.rotation.expression, t.rotation.expressionEnabled]
    "#);
    assert_eq!(
        out,
        norm(json!([
            "two",
            true,
            "ADBE Gaussian Blur 2",
            "composition",
            12.0,
            1,
            "time * 90",
            true
        ]))
    );
    let _ = &fx.defs;
}

/// AE 26.2.1: an effect's checkbox is the number 1 or 0, whatever it was set with, at its
/// keys and with an expression too, and its keys are hold; the switches of layers and
/// effects are true and false.
#[test]
fn an_effects_checkbox_is_a_number_and_a_switch_is_not() {
    let mut fx = Fx::new();
    let checkbox = EffectDef {
        match_name: "ADBE Checkbox Control".into(),
        name: "Checkbox Control".into(),
        category: "Expression Controls".into(),
        plugin: None,
        params: vec![bae_model::EffectParamDef {
            id: 1,
            name: "Checkbox".into(),
            match_name: Some("ADBE Checkbox Control-0001".into()),
            kind: bae_model::ParamKind::Checkbox,
            default: Some(Value::Bool(false)),
            flags: Default::default(),
        }],
        thread_safe: true,
        gpu: true,
    };
    fx.defs
        .register(Owner::Core, "ADBE%20Checkbox%20Control", checkbox)
        .unwrap();
    let out = fx.ok(r#"
        var c = app.project.items.addComp('C', 100, 100, 1, 4, 25);
        var l = c.layers.addSolid([1, 0, 0], 's', 100, 100, 1, 4);
        var p = l.property("ADBE Effect Parade").addProperty("ADBE Checkbox Control").property(1);
        var out = [p.value === 0, p.valueAtTime(0, false) === 0], give = [true, false, 1, 0, 0.4, 0.6, "1", [1], null];
        for (var i = 0; i < give.length; i++) { p.setValue(0); p.setValue(give[i]); out.push(p.value); }
        var refused = [2, -1, "true", [true]];
        for (var i = 0; i < refused.length; i++) { try { p.setValue(refused[i]); out.push("taken"); } catch (e) { out.push("no"); } }
        p.setValueAtTime(0, true); p.setValueAtTime(1, 0);
        out.push(p.keyValue(1), p.keyValue(2), p.valueAtTime(0.5, false), p.value);
        out.push(p.keyOutInterpolationType(1) === KeyframeInterpolationType.HOLD, p.keyInInterpolationType(2) === KeyframeInterpolationType.HOLD);
        p.removeKey(1); p.removeKey(1);
        p.expression = "true"; out.push(p.valueAtTime(0, false)); p.expression = "0.4"; out.push(p.value); p.expression = "";
        out.concat([l.enabled, l.shy, l.motionBlur, l.effect(1).enabled]);
    "#);
    assert_eq!(
        out,
        norm(json!([
            true, true, 1, 0, 1, 0, 0, 1, 1, 1, 0, "no", "no", "no", "no", 1, 0, 1, 1, true, true,
            1, 0, true, false, false, true
        ]))
    );
}

#[test]
fn playheads_sample_expressions_and_expose_property_and_blend_enums() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var a = app.project.items.addComp("A", 20, 20, 1, 4, 24);
        var b = app.project.items.addComp("B", 20, 20, 1, 4, 24);
        var layer = a.layers.addNull(), p = layer.rotation;
        p.setValue(5);
        p.expression = "value + time * 10";
        a.time = 1.01;
        b.time = 2;
        layer.blendingMode = BlendingMode.MULTIPLY;
        [a.time, b.time, p.value, p.valueAtTime(2, false), p.valueAtTime(2, true),
         p.propertyType === PropertyType.PROPERTY, layer.blendingMode === BlendingMode.MULTIPLY]
    "#);
    assert_eq!(out, norm(json!([1, 2, 15, 25, 5, true, true])));
}

#[test]
fn logs_and_alerts_share_entry_and_utf8_byte_limits() {
    let mut fx = Fx::new();
    let r = fx.script(
        "for (var i=0;i<200;i++){alert('x');console.log('y')}",
        json!({}),
    );
    assert_eq!(r.error, None);
    assert_eq!((r.alerts.len(), r.log.len()), (128, 128));
    let r = fx.script(
        "console.log('x'); alert(new Array(40001).join('é')); console.log('z')",
        json!({}),
    );
    assert_eq!(r.error, None);
    assert_eq!(r.alerts[0].len(), 65534);
    assert_eq!(r.log, ["x", "z"]);
}

#[test]
fn run_api_labels_the_step_with_the_undo_group() {
    let mut fx = Fx::new();
    let reg = bae_script::standard_commands(fx.defs.clone());
    let commands = |id: &str| reg.get(id).cloned();
    let effects = |_: &str| None;
    let env = ScriptEnv {
        commands: &commands,
        effects: &effects,
        active_comp: None,
        selected_layers: Vec::new(),
        time: Time::ZERO,
        view: None,
        time_limit: None,
    };
    let (report, _) = bae_script::run(
        &mut fx.stage,
        &fx.author,
        &env,
        "named.jsx",
        "app.beginUndoGroup('Build Rig'); app.project.items.addFolder('Rig'); app.endUndoGroup(); 42",
    )
    .unwrap();
    assert_eq!(report.undo_group.as_deref(), Some("Build Rig"));
    assert_eq!(norm(report.result), json!(42.0));
    assert_eq!(fx.stage.undo_label(&fx.author), Some("Build Rig"));
}

#[test]
fn runaway_scripts_stop_at_the_time_limit() {
    let mut fx = Fx::new();
    let reg = bae_script::standard_commands(fx.defs.clone());
    let commands = |id: &str| reg.get(id).cloned();
    let effects = |_: &str| None;
    let env = ScriptEnv {
        commands: &commands,
        effects: &effects,
        active_comp: None,
        selected_layers: Vec::new(),
        time: Time::ZERO,
        view: None,
        time_limit: Some(std::time::Duration::from_millis(200)),
    };
    let (report, _) = bae_script::run(
        &mut fx.stage,
        &fx.author,
        &env,
        "loop.jsx",
        "app.project.items.addFolder('Before'); while (true) {}",
    )
    .unwrap();
    assert!(report.error.unwrap().contains("stopped after 0.2 seconds"));
    // Changes before the error are kept, as one undo step.
    assert_eq!(
        fx.stage.undo_label(&fx.author),
        Some("Run Script: loop.jsx")
    );
}

fn example(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/examples/scripts")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn example_scripts_run() {
    let mut fx = Fx::new();
    // Without an active comp the selection scripts only alert.
    let r = fx.script(&example("bounce-selected.jsx"), json!({}));
    assert_eq!(r.error, None);
    assert_eq!(r.alerts, vec!["Open a composition first.".to_owned()]);

    let r = fx.script(&example("lower-third.jsx"), json!({}));
    assert_eq!(r.error, None, "{:?}", r.log);
    assert_eq!(r.result, json!("Lower Third"));
    let comp = fx.comps().pop().unwrap();
    let layers = query::comp_layers(&fx.stage, &comp);
    assert_eq!(layers.len(), 3);
    let ctrl = &layers[0];
    let keys = query::attr_spec(&fx.stage, ctrl, "transform:position")
        .unwrap()
        .keyframes
        .clone();
    assert_eq!(keys.len(), 2);
    let last = keys.values().last().unwrap();
    assert_eq!(last.interp_in, bae_model::Interpolation::Bezier);
    // The step is named after the script's undo group, as in AE.
    assert_eq!(fx.stage.undo_label(&fx.author), Some("Create Lower Third"));

    let ctx =
        json!({ "active_comp": comp, "selected_layers": [layers[1], layers[2]], "time": 1.0 });
    let r = fx.script(&example("bounce-selected.jsx"), ctx.clone());
    assert_eq!(r.error, None);
    let scale = query::attr_spec(&fx.stage, &layers[1], "transform:scale").unwrap();
    assert_eq!(scale.keyframes.len(), 4);
    assert_eq!(
        query::to_comp_time(
            &fx.stage,
            &layers[1],
            *scale.keyframes.keys().next().unwrap()
        ),
        Time(SEC)
    );

    let r = fx.script(&example("rename-layers.jsx"), ctx.clone());
    assert_eq!(r.error, None);
    assert_eq!(r.log, vec!["Renamed 2 layer(s)".to_owned()]);
    let names: Vec<String> = layers
        .iter()
        .map(|l| query::display_name_of(&fx.stage, l))
        .collect();
    assert_eq!(names, ["Controller", "Shot 01", "Shot 02"]);

    let r = fx.script(
        &example("align-to-grid.jsx"),
        json!({ "active_comp": comp }),
    );
    assert_eq!(r.error, None);
    assert_eq!(norm(r.result), json!(1.0), "the title at 180, 915 moves");
}

#[test]
fn layer_attributes_and_order() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp('L', 640, 360, 1, 10, 30);
        var a = c.layers.addNull(4);
        a.name = "A";
        var b = c.layers.addShape();
        b.name = "B";
        a.inPoint = 1;
        a.outPoint = 3;
        b.startTime = 2;
        b.enabled = false;
        b.threeDLayer = true;
        var copy = a.duplicate();
        a.moveToBeginning();
        var order1 = [c.layer(1).name, c.layer(2).name, c.layer(3).name];
        a.moveAfter(b);
        var order2 = [c.layer(1).name, c.layer(2).name, c.layer(3).name];
        copy.remove();
        [a.inPoint, a.outPoint, b.startTime, b.inPoint, b.enabled, b.threeDLayer,
         order1, order2, c.numLayers, a.index]
    "#);
    assert_eq!(
        out,
        norm(json!([
            1,
            3,
            2,
            2,
            false,
            true,
            ["A", "B", "A 2"],
            ["B", "A", "A 2"],
            2,
            2
        ]))
    );
}

#[test]
fn effect_loops_read_each_snapshot_once() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp('FX', 64, 64, 1, 4, 24);
        var s = c.layers.addSolid([1, 0, 0], "S", 64, 64, 1);
        s.property("Effects").addProperty("Gaussian Blur");
        s.property("Effects").addProperty("Gaussian Blur");
        var calls = {}, bridge = typeof __hostValue === "function" ? "__hostValue" : "__host";
        var host = $.global[bridge];
        $.global[bridge] = function(m, args) {
            calls[m] = (calls[m] || 0) + 1;
            return host(m, args);
        };
        var params = 0, fxs = s.property("Effects");
        for (var pass = 0; pass < 3; pass++) {
            for (var i = 1; i <= fxs.numProperties; i++) {
                var e = fxs.property(i);
                params += e.numProperties + (e.enabled ? 1 : 0);
            }
        }
        [(calls.effects || 0) <= 1, calls.effect, params > 0]
    "#);
    assert_eq!(out, norm(json!([true, 2, true])));
}

/// What a script reads of the layers it has once they moved or are gone, and
/// what the lists answer to places and names that are not there.
#[test]
fn held_layers_and_missing_members_read_as_before() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var P = app.project, c = P.items.addComp("Film", 64, 64, 1, 4, 24), out = [];
        for (var i = 5; i > 0; i--) c.layers.addNull().name = "n" + i;
        c.layer(4).name = "n2";
        function told(f) { try { var v = f(); return v === undefined ? "undefined" : v; } catch (e) { return e.message; } }
        function all() { var names = []; for (var i = 1; i <= c.numLayers; i++) names.push(c.layer(i).name); return names.join(" "); }
        function of(l) { return [told(function () { return l.name; }), told(function () { return l.index; }), told(function () { return l.containingComp.name; })]; }
        var a = c.layer(1), b = c.layer("n2"), e = c.layer(5);
        out.push(all(), b.index, c.layer("n4"));
        out.push(told(function () { return c.layer(0); }), told(function () { return c.layer(6); }), told(function () { return c.layer(-1); }), told(function () { return c.layer(1.5); }), told(function () { return c.layer("1"); }), told(function () { return c.layer(); }), told(function () { return c.layers[6]; }), told(function () { return c.layers[0]; }));
        a.moveToEnd(); out.push(all(), of(a), of(b), of(e));
        e.moveBefore(b); out.push(all(), of(e), a.index);
        b.name = "n3"; out.push(all(), c.layer("n3") === b, c.layer("n2").index, of(b));
        a.remove(); out.push(all(), of(a), told(function () { a.moveToEnd(); }), told(function () { a.name = "x"; }), told(function () { a.duplicate(); }));
        var d = b.duplicate(); out.push(all(), d.index, b.index, c.layer(1) === d);
        var into = c.layers.precompose([b.index, e.index], "In", true); out.push(all(), of(b), of(e), into.numLayers, into.layer(1).name);
        c.name = "Other"; out.push(c.name, P.item(1).name, P.numItems);
        var f = P.items.addFolder("Folder"), g = P.items.addFolder("G"); c.parentFolder = f; f.parentFolder = g;
        out.push(c.primPath, c.numLayers, c.layer(1).primPath, of(d), f.numItems, g.numItems, P.rootFolder.numItems, told(function () { return P.item(99); }), told(function () { return P.item(0); }));
        f.remove(); out.push(of(d), told(function () { return c.numLayers; }), told(function () { return c.layer(1); }), told(function () { return c.layer("n1"); }), told(function () { return c.layers.length; }), told(function () { return c.name; }), told(function () { return f.numItems; }), told(function () { return f.name; }), g.numItems);
        out
    "#);
    // (Written down from the code that made every list anew.)
    let gone = "does not exist (it may have been deleted)";
    let expected = r#"
        "n1 n2 n3 n2 n5",2.0,null,null,null,null,null,null,null,"undefined","undefined",
        "n2 n3 n2 n5 n1",["n1",5.0,"Film"],["n2",1.0,"Film"],["n5",4.0,"Film"],"n5 n2 n3 n2 n1",
        ["n5",1.0,"Film"],5.0,"n5 n3 n3 n2 n1",true,4.0,["n3",2.0,"Film"],"n5 n3 n3 n2",
        ["/comps/Film/layers/Null_1_5 GONE","/comps/Film/layers/Null_1_5 GONE","/comps/Film/layers/Null_1_5 GONE"],
        "/comps/Film/layers/Null_1_5 GONE","/comps/Film/layers/Null_1_5 GONE",
        "/comps/Film/layers/Null_1_5 is not a layer","n5 n3 2 n3 n3 n2",2.0,3.0,false,
        "In n3 2 n3 n2",
        ["/comps/Film/layers/Null_1_4 GONE","/comps/Film/layers/Null_1_4 GONE","/comps/Film/layers/Null_1_4 GONE"],
        ["/comps/Film/layers/Null_1 GONE","/comps/Film/layers/Null_1 GONE","/comps/Film/layers/Null_1 GONE"],
        2.0,"n5","Other","Other",8.0,"/G/Folder/Film",4.0,"/G/Folder/Film/layers/In",
        ["n3 2",2.0,"Other"],1.0,1.0,3.0,"undefined","undefined",
        ["/G/Folder/Film/layers/n3_2 GONE","/G/Folder/Film/layers/n3_2 GONE","/G/Folder/Film/layers/n3_2 GONE"],
        "/G/Folder/Film GONE","/G/Folder/Film GONE","/G/Folder/Film GONE","/G/Folder/Film GONE",
        "/G/Folder/Film GONE",0.0,"/G/Folder GONE",0.0
    "#;
    let expected = expected.replace("\n        ", "").replace("GONE", gone);
    assert_eq!(out.to_string(), format!("[{}]", expected.trim()));
}

/// What is beyond AE's limits is an error in a script, in AE's words; the speed of a
/// position below nothing is nothing (AE 26.2.1 says none of that).
#[test]
fn numbers_beyond_what_ae_takes() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var comp = app.project.items.addComp("Comp", 1000, 1000, 1, 4, 30);
        var layer = comp.layers.addSolid([1, 0, 0], "s", 100, 100, 1);
        function no(set) { try { set(); return "taken"; } catch (e) { return e.message.replace("After Effects error: Unable to set ", ""); } }
        var place = layer.property("Position"), back = [new KeyframeEase(-300, 50)];
        place.setValueAtTime(0, [100, 500]); place.setValueAtTime(2, [900, 500]);
        place.setTemporalEaseAtKey(1, back, back);
        [no(function () { comp.shutterAngle = 900; }), no(function () { comp.shutterPhase = -400; }),
         no(function () { comp.motionBlurSamplesPerFrame = 100; }), no(function () { comp.motionBlurSamplesPerFrame = 3.5; }),
         no(function () { comp.motionBlurAdaptiveSampleLimit = 1; }), no(function () { layer.stretch = 99999; }),
         comp.shutterAngle, layer.stretch, place.keyOutTemporalEase(1)[0].speed];
        "#,
    );
    let quoted = |name: &str, why: &str| json!(format!("\u{201c}{name}\u{201d}. {why}"));
    assert_eq!(
        out,
        json!([
            quoted("shutterAngle", "Value 900 out of range 0 to 720."),
            quoted("shutterPhase", "Value -400 out of range -360 to 360."),
            quoted(
                "motionBlurSamplesPerFrame",
                "Value 100 out of range 2 to 64."
            ),
            quoted("motionBlurSamplesPerFrame", "3.5 is not an integer."),
            quoted(
                "motionBlurAdaptiveSampleLimit",
                "Value 1 out of range 16 to 256."
            ),
            quoted("stretch", "Value 99999 out of range -9900 to 9900."),
            180.0,
            100.0,
            0.0
        ])
    );
}

/// Generic attribute commands cannot write an Asset's file reference: a
/// script could otherwise point footage at any file outside the folder the
/// user granted it.
#[test]
fn commands_cannot_point_footage_at_a_file() {
    let mut fx = Fx::new();
    fx.ok(r#"bae.commands.invoke("prim.create", { path: "/clip", prim_type: "Asset" })"#);
    for call in [
        r#"bae.commands.invoke("attr.set", { path: "/clip", attr: "file:original", value: { type: "string", value: "/etc/hosts" } })"#,
        r#"bae.commands.invoke("attr.clear", { path: "/clip", attr: "file:relative" })"#,
    ] {
        let error = fx.script(call, json!({})).error.expect("refused");
        assert!(error.contains("file reference"), "{error}");
    }
    let clip: PrimPath = "/clip".parse().unwrap();
    assert!(
        fx.stage
            .prim(&clip)
            .is_some_and(|p| p.value("file:original").is_none())
    );
}

/// A session keeps what its runs define (CEP panels: the host script, then
/// each `evalScript`); other sessions do not see it; closing ends it. Each
/// run is its own undo step.
#[test]
fn sessions_keep_their_globals_between_runs() {
    let mut fx = Fx::new();
    let run = |fx: &mut Fx, session: &str, source: &str| {
        let r = fx.script(source, json!({ "session": session }));
        assert_eq!(r.error, None, "{source}: {:?}", r.log);
        norm(r.result)
    };
    run(
        &mut fx,
        "main",
        "var counter = 1; function bump() { return ++counter; }",
    );
    assert_eq!(run(&mut fx, "main", "bump()"), norm(json!(2)));
    assert_eq!(run(&mut fx, "main", "bump()"), norm(json!(3)));
    assert_eq!(run(&mut fx, "panel", "typeof counter"), json!("undefined"));
    // The project as it is now, each run one step.
    run(
        &mut fx,
        "main",
        "app.project.items.addComp('S', 64, 64, 1, 1, 24); 0",
    );
    assert_eq!(fx.comps().len(), 1);
    fx.stage.undo(&fx.author).unwrap();
    assert!(fx.comps().is_empty());
    assert_eq!(run(&mut fx, "main", "bump()"), norm(json!(4)));
    // An error ends that run, not the session.
    let r = fx.script("nosuch()", json!({ "session": "main" }));
    assert!(r.error.is_some());
    assert_eq!(run(&mut fx, "main", "bump()"), norm(json!(5)));
    // The caller sets the run's time limit (CEP's evalScript: none to speak
    // of); a run past it stops.
    let started = std::time::Instant::now();
    let r = fx.script(
        "var t = Date.now(); while (Date.now() - t < 5000) {} 1",
        json!({ "session": "limited", "time_limit": 0.2 }),
    );
    assert!(
        r.error.is_some() && started.elapsed().as_secs_f64() < 4.0,
        "{:?}",
        r.error
    );
    assert_eq!(
        bae_script::target_engine("#target aftereffects\n#targetengine \"myPanel\";\nfoo()"),
        Some("myPanel".to_owned())
    );
    assert_eq!(bae_script::target_engine("foo()"), None);
}

/// This thread's CPU time (µs): timings that other load on the machine
/// does not change much.
#[cfg(target_os = "macos")]
fn cpu_us() -> u64 {
    unsafe extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }
    // SAFETY: reads a clock; 16 is CLOCK_THREAD_CPUTIME_ID.
    unsafe { clock_gettime_nsec_np(16) / 1000 }
}

#[cfg(not(target_os = "macos"))]
fn cpu_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_micros() as u64
}

/// Engine timings for the PR (thread CPU time on macOS): run with
/// `--ignored --nocapture`, once per `BAE_SCRIPT_ENGINE` (quickjs,
/// extendscript), in release.
#[test]
#[ignore = "benchmark: run in release, compare engines"]
fn engine_speed() {
    let engine = std::env::var("BAE_SCRIPT_ENGINE").unwrap_or_else(|_| "extendscript".into());
    for (name, source) in [
        ("empty script (engine + host code start)", "1"),
        (
            "fib(24)",
            "function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2) } fib(24)",
        ),
        (
            "string building 100k",
            "var s = ''; for (var i = 0; i < 100000; i++) s += 'x'; s.length",
        ),
        (
            "comp with 100 nulls, positions set",
            "var c = app.project.items.addComp('B', 100, 100, 1, 4, 24); for (var i = 0; i < 100; i++) c.layers.addNull().position.setValue([i, i]); c.numLayers",
        ),
        (
            "read 100 layer names 10x",
            "var c = app.project.items.addComp('R', 100, 100, 1, 4, 24); for (var i = 0; i < 100; i++) c.layers.addNull(); var n = 0; for (var k = 0; k < 10; k++) for (var j = 1; j <= c.numLayers; j++) n += c.layer(j).name.length; n",
        ),
        (
            "50 comps of expressions, edit + valueAtTime 100x",
            "for (var k = 0; k < 50; k++) { var o = app.project.items.addComp('O' + k, 100, 100, 1, 4, 24); for (var j = 0; j < 5; j++) o.layers.addNull().position.expression = 'value + [time, 0]'; } var c = app.project.items.addComp('E', 100, 100, 1, 4, 24); var n = c.layers.addNull(); var t = c.layers.addText('x'); t.text.sourceText.expression = 'thisComp.layer(\"Null 1\").transform.position[0].toFixed(0)'; var s; for (var i = 0; i < 100; i++) { n.position.setValue([i, 0]); s = t.text.sourceText.valueAtTime(0, false).text; } if (s !== '99') throw Error(s); s",
        ),
    ] {
        let best = (0..7)
            .map(|_| {
                let mut fx = Fx::new();
                let t = cpu_us();
                let r = fx.script(source, json!({}));
                assert_eq!(r.error, None, "{name}");
                cpu_us() - t
            })
            .min()
            .unwrap();
        println!("{engine}: {name}: {best} µs");
    }
}

/// `Project.workingSpace`: a name After Effects 26.2.1 does not know is None there,
/// without a word; so it is here, and the log says which.
#[test]
fn working_spaces_are_set_by_name() {
    let mut fx = Fx::new();
    let report = fx.script(
        r#"
        var p = app.project, got = [];
        var names = ["Rec.709 Gamma 2.4", "Rec.2020 Gamma 2.4", "None", "", "Rec.709 gamma 2.4", null];
        for (var i = 0; i < names.length; i++) {
            p.workingSpace = "sRGB IEC61966-2.1"; p.workingSpace = names[i]; got.push(p.workingSpace);
        }
        try { p.workingSpace = undefined; } catch (e) { got.push(e.message); }
        var all = p.listColorProfiles();
        for (var i = 0; i < all.length; i++) { p.workingSpace = all[i]; if (p.workingSpace !== all[i]) got.push(all[i]); }
        got
    "#,
        json!({}),
    );
    assert_eq!(report.error, None);
    assert_eq!(
        report.result,
        json!([
            "Rec.709 Gamma 2.4",
            "Rec.2020 Gamma 2.4",
            "None",
            "None",
            "None",
            "None",
            "After Effects error: Unable to set “workingSpace”. Value is undefined."
        ])
    );
    let said = report.log.join("\n");
    assert!(
        said.contains("“Rec.709 gamma 2.4”; it is None now"),
        "{said}"
    );
    assert_eq!(report.log.len(), 2, "{said}");
}

#[test]
fn moved_items_track_mattes_selectors_indices_and_project_settings() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var folder = app.project.items.addFolder("Res");
        var c = app.project.items.addComp("FMT·CRT · 像素切换", 200, 100, 1, 2, 25);
        var tile = app.project.items.addComp("FMT·CRT · 像素单元", 20, 38, 1, 2, 25);
        var held = c.layers.add(tile);
        c.parentFolder = folder;
        held.name = "像素类型";
        var a = c.layers.addSolid([1, 0, 0], "A", 200, 100, 1);
        var b = c.layers.addSolid([0, 1, 0], "B", 200, 100, 1);
        var before = [a.trackMatteType, a.hasTrackMatte, b.isTrackMatte];
        a.trackMatteType = TrackMatteType.LUMA;
        var bad;
        try { a.trackMatteType = 1; } catch (e) { bad = e.message; }
        var s = c.layers.addShape();
        var root = s.property("ADBE Root Vectors Group");
        var g1 = root.addProperty("ADBE Vector Group");
        var g2 = root.addProperty("ADBE Vector Group");
        var indices = [g1.propertyIndex, g2.propertyIndex,
            g2.property("ADBE Vectors Group").addProperty("ADBE Vector Shape - Group").propertyIndex];
        g2.moveTo(1);
        var t = c.layers.addText("Hello World");
        var an = t.property("ADBE Text Properties").property("ADBE Text Animators").addProperty("ADBE Text Animator");
        var sel = an.property("ADBE Text Selectors").addProperty("ADBE Text Selector");
        var hidden;
        try { sel.property("ADBE Text Index End").setValue(3); } catch (e) { hidden = e.message; }
        var pct = sel.property("ADBE Text Index End").value;
        sel.property("ADBE Text Range Advanced").property("ADBE Text Range Units").setValue(2);
        sel.property("ADBE Text Index End").setValue(3);
        var ex = an.property("ADBE Text Selectors").addProperty("ADBE Text Expressible Selector");
        ex.property("ADBE Text Expressible Amount").expression = "textIndex * 10";
        tile.layers.addNull();
        tile.layer(1).copyToComp(c);
        var p = app.project;
        var depth;
        try { p.bitsPerChannel = 12; } catch (e) { depth = e.message; }
        p.bitsPerChannel = 32;
        p.linearBlending = 1;
        p.workingSpace = "Bogus";
        var bogus = p.workingSpace;
        p.workingSpace = "sRGB IEC61966-2.1";
        p.linearizeWorkingSpace = true;
        [held.name, c.layer(held.index) === held, before,
         [a.trackMatteType, a.hasTrackMatte, a.trackMatteLayer === b, b.isTrackMatte, b.enabled], bad,
         indices, root.property(1).propertyIndex, root.property(1) === g2 || root.property(1).name === g2.name,
         hidden, pct, sel.property("ADBE Text Index End").value,
         ex.numProperties, ex.property("ADBE Text Expressible Amount").expression,
         BaselineDirection.BASELINE_VERTICAL_ROTATED, t.text.sourceText.value.baselineDirection,
         c.layer(1).name,
         depth, [p.bitsPerChannel, p.linearBlending, bogus, p.workingSpace, p.linearizeWorkingSpace]]
    "#);
    assert_eq!(
        out,
        norm(json!([
            "像素类型",
            true,
            [5012, false, false],
            [5015, true, true, true, false],
            "After Effects error: Unable to set \u{201c}trackMatteType\u{201d}. The enum is of the incorrect type.",
            [1, 2, 1],
            1,
            true,
            "After Effects error: Can not \u{201c}set value\u{201d} with this property, because the property or a parent property is hidden.",
            0,
            3,
            2,
            "textIndex * 10",
            11613,
            11612,
            "Null 1",
            "After Effects error: Unable to set \u{201c}bitsPerChannel\u{201d}. Value is 12. It can only be 8, 16 or 32.",
            [32, true, "None", "sRGB IEC61966-2.1", true],
        ]))
    );
}

#[test]
fn renamed_effects_ids_dropdowns_3d_selector_amount_orient_and_line_join() {
    let mut fx = Fx::new();
    register_dropdown(&fx);
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 200, 100, 1, 2, 25);
        var s = c.layers.addSolid([1, 0, 0], "S", 200, 100, 1);
        var slider = s.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2");
        slider.name = "Speed";
        var dd = s.property("ADBE Effect Parade").addProperty("ADBE Dropdown Control");
        var ids = [typeof c.id, app.project.itemByID(c.id) === c, app.project.layerByID(s.id) === s, c.id !== s.id];
        var before = c.id;
        c.parentFolder = app.project.items.addFolder("F");
        var bad;
        try { app.project.itemByID(String(c.id)); } catch (e) { bad = e.message.indexOf("is not an unsigned integer") > 0; }
        var t = c.layers.addText("Hi");
        var sel = t.property("ADBE Text Properties").property("ADBE Text Animators")
            .addProperty("ADBE Text Animator").property("ADBE Text Selectors")
            .addProperty("ADBE Text Expressible Selector");
        var amt = sel.property("ADBE Text Expressible Amount");
        var initial = amt.value;
        amt.setValueAtTime(0, [0, 0, 0]);
        var doc = t.property("ADBE Text Properties").property("ADBE Text Document");
        var d = doc.value;
        d.lineJoinType = LineJoinType.LINE_JOIN_ROUND;
        doc.setValue(d);
        var orient = [s.autoOrient];
        s.autoOrient = AutoOrientType.ALONG_PATH;
        orient.push(s.autoOrient);
        [s.effect("Speed").matchName, s.property("ADBE Effect Parade").property("Speed") === null,
         dd.property(1).isDropdownEffect, slider.property(1).isDropdownEffect,
         ids, c.id === before, bad, amt.propertyValueType, initial, amt.valueAtTime(0, true),
         amt.expression !== "", doc.value.lineJoinType, orient]
    "#);
    assert_eq!(
        out,
        norm(json!([
            "ADBE Gaussian Blur 2",
            false,
            true,
            false,
            ["number", true, true, true],
            true,
            true,
            6414,
            [100, 100, 100],
            [0, 0, 0],
            true,
            11813,
            [4212, 4213],
        ]))
    );
}

/// `Layer.applyPreset(File)` as AE: the preset goes onto the selected layers
/// of the layer's comp (not the layer itself), or onto a new solid when none
/// is selected, which is then selected; effects and layer properties, keys
/// from the playhead. AE 26.2.1, the same script with a bundled preset: B is
/// selected by its `addSolid`, so the first preset goes onto A and B (one
/// effect each); after `a.selected = false` B alone takes the second (still
/// two layers, B on top); with none selected a new solid on top takes the
/// third and is the only one selected.
#[test]
fn apply_preset_goes_onto_the_selected_layers_or_a_new_solid() {
    let dir = std::env::temp_dir().join(format!("bae-script-preset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Soft.baepreset");
    let preset = json!({
        "format": "bae-animation-preset",
        "version": 1,
        "effects": [{"match_name": "ADBE Gaussian Blur 2", "values": {"param:0001": Value::Float(7.0)}}],
        "properties": [{"attr": "transform:rotation", "value": Value::Float(30.0)}],
    });
    std::fs::write(&file, serde_json::to_vec(&preset).unwrap()).unwrap();
    let mut fx = Fx::new();
    let out = fx.ok(&format!(
        r#"
        var c = app.project.items.addComp('P', 640, 360, 1, 4, 24);
        var a = c.layers.addSolid([1, 0, 0], 'A', 640, 360, 1);
        var b = c.layers.addSolid([0, 1, 0], 'B', 640, 360, 1);
        a.selected = true;
        b.applyPreset(new File({path:?}));
        var first = [a.property("Effects").numProperties, b.property("Effects").numProperties,
                     a.effect("Gaussian Blur")("Blurriness").value, a.rotation.value];
        a.selected = false;
        b.applyPreset(new File({path:?}));
        var second = [c.numLayers, c.layer(1).name, b.rotation.value];
        b.selected = false;
        b.applyPreset(new File({path:?}));
        var made = c.layer(1), last = [c.numLayers, made.property("Effects").numProperties, made.rotation.value,
                              c.selectedLayers.length, made.selected];
        made.selected = false;
        c.applyPreset(new File({path:?}));
        c.applyPreset(new File({path:?}));
        first.concat(second, last, [c.numLayers, c.layer(1).property("Effects").numProperties])
    "#,
        path = file.to_string_lossy()
    ));
    assert_eq!(
        out,
        norm(json!([
            1, 1, 7.0, 30.0, 2, "B", 30.0, 3, 1, 30.0, 1, true, 4, 2
        ]))
    );
    let missing = fx.script(
        "app.project.items.addComp('Q', 64, 64, 1, 1, 24).layers.addNull().applyPreset(new File('/nonexistent/x.ffx'))",
        json!({}),
    );
    assert!(missing.error.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// AE's Layer Styles group as FMT drives it: a preset turns Drop Shadow on
/// (scripts cannot add a style), then each value and switch is set.
#[test]
fn layer_styles_come_from_presets_and_switch_on_and_off() {
    let dir = std::env::temp_dir().join(format!("bae-script-styles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Shadow.baepreset");
    let preset = json!({
        "format": "bae-animation-preset",
        "version": 1,
        "styles": [{"style": "dropShadow", "values": {"param:0103": Value::Float(25.0)}}],
    });
    std::fs::write(&file, serde_json::to_vec(&preset).unwrap()).unwrap();
    let mut fx = Fx::new();
    let out = fx.ok(&format!(
        r#"
        var c = app.project.items.addComp('P', 200, 100, 1, 4, 24);
        var a = c.layers.addSolid([1, 0, 0], 'A', 200, 100, 1);
        var styles = a.property("ADBE Layer Styles");
        // FMT checks keys and expressions before the preset adds the styles.
        var opacity = styles.property("dropShadow/enabled").property("dropShadow/opacity");
        if (opacity.numKeys !== 0 || opacity.expression !== "" || opacity.propertyValueType !== PropertyValueType.OneD)
            throw Error("unstyled values");
        var before = [styles.enabled, styles.numProperties, styles.property(1).matchName,
                      styles.property("dropShadow/enabled").name, styles.property("dropShadow/enabled").enabled];
        var refused;
        try {{ styles.addProperty("dropShadow/enabled"); }} catch (e) {{ refused = e.message.indexOf("neither an INDEXED_GROUP") > 0; }}
        a.selected = true;
        a.applyPreset(new File({path:?}));
        var shadow = styles.property("dropShadow/enabled");
        var applied = [styles.enabled, shadow.enabled, shadow.property("dropShadow/opacity").value,
                       shadow.property("dropShadow/useGlobalAngle").value];
        shadow.property("dropShadow/distance").setValue(40);
        shadow.property("dropShadow/useGlobalAngle").setValue(1);
        var glow = styles.property("outerGlow/enabled");
        glow.property("outerGlow/opacity").setValue(60);
        var set = [shadow.property("dropShadow/distance").value, shadow.property("dropShadow/useGlobalAngle").value,
                   glow.enabled, glow.property("outerGlow/opacity").value];
        shadow.enabled = false;
        var off = [shadow.enabled, styles.enabled];
        shadow.enabled = true;
        styles.enabled = false;
        [before, refused, applied, set, off, [styles.enabled, shadow.enabled], a.layerStyle.matchName]
    "#,
        path = file.to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(
        out,
        norm(json!([
            [false, 11, "ADBE Blend Options Group", "Drop Shadow", false],
            true,
            [true, true, 25, 0],
            [40, 1, false, 60],
            [false, true],
            [false, false],
            "ADBE Layer Styles",
        ]))
    );
}

/// Kerning by hand and a text box's settings, read and written as in AE 26.2.1:
/// the last of `kerning` and `autoKernType` counts, and a text without a box has
/// none of the box's.
#[test]
fn kerning_and_box_settings_of_text_documents() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("c", 800, 450, 1, 4, 25);
        var b = c.layers.addBoxText([300, 200], "AVAVAV box text").text.sourceText, p = c.layers.addText("AVAVAV").text.sourceText;
        function write(s, name, v, other) { var d = s.value; d[name] = v; s.setValue(d); d = s.value; return other ? [d[name], d[other]] : d[name]; }
        function refused(s, name, v) { try { if (v === undefined) return s.value[name]; write(s, name, v); return "taken"; } catch (e) { return e.message; } }
        [
            [p.value.kerning, p.value.autoKernType === AutoKernType.METRIC_KERN],
            write(p, "kerning", 50, "autoKernType"), write(p, "kerning", 0, "autoKernType"), write(p, "kerning", -1000, "autoKernType"),
            write(p, "autoKernType", AutoKernType.METRIC_KERN, "kerning"), write(p, "kerning", 40), write(p, "autoKernType", AutoKernType.NO_AUTO_KERN, "kerning"),
            [b.value.boxInsetSpacing, b.value.boxVerticalAlignment === BoxVerticalAlignment.TOP, b.value.boxFirstBaselineAlignment === BoxFirstBaselineAlignment.ASCENT,
                b.value.boxFirstBaselineAlignmentMinimum, b.value.boxAutoFitPolicy === BoxAutoFitPolicy.NONE],
            write(b, "boxInsetSpacing", 12.5), write(b, "boxVerticalAlignment", BoxVerticalAlignment.JUSTIFY),
            write(b, "boxFirstBaselineAlignment", BoxFirstBaselineAlignment.X_HEIGHT), write(b, "boxFirstBaselineAlignmentMinimum", 30, "boxFirstBaselineAlignment"),
            [refused(p, "kerning", 33.6), refused(p, "boxInsetSpacing"), refused(p, "boxInsetSpacing", 5), refused(b, "boxVerticalAlignment", 5),
                refused(b, "boxAutoFitPolicy", BoxAutoFitPolicy.HEIGHT_CURSOR)],
            write(b, "boxInsetSpacing", -5)
        ]
    "#,
    );
    let no_box = "After Effects error: text document not of box type.";
    assert_eq!(
        out,
        json!([
            [0.0, true],
            [50.0, 11412.0],
            [0.0, 11412.0],
            [-1000.0, 11412.0],
            [11413.0, 0.0],
            40.0,
            [11412.0, 0.0],
            [0.0, true, true, 0.0, true],
            12.5,
            12815.0,
            13016.0,
            [30.0, 13016.0],
            [
                "After Effects error: Unable to set “kerning”. 33.6 is not an integer.",
                no_box,
                no_box,
                "After Effects error: Unable to set “boxVerticalAlignment”. The enum is of the incorrect type.",
                "TextDocument.boxAutoFitPolicy = 13413 is not supported by BAE scripting yet",
            ],
            -5.0
        ])
    );
}

/// AE scripts set any `autoKernType`: None turns kerning off, Optical is
/// kept (laid out as Metrics for now).
#[test]
fn auto_kern_types_are_kept() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 200, 100, 1, 2, 25);
        var p = c.layers.addText("AV").property("ADBE Text Properties").property("ADBE Text Document");
        var read = [p.value.autoKernType];
        var kinds = [AutoKernType.NO_AUTO_KERN, AutoKernType.OPTICAL_KERN];
        for (var i = 0; i < kinds.length; i++) {
            var d = p.value;
            d.autoKernType = kinds[i];
            p.setValue(d);
            read.push(p.value.autoKernType);
        }
        read
    "#);
    assert_eq!(out, norm(json!([11413, 11412, 11414])));
}

/// A Layer Control is set and read by layer index and keeps its layer when
/// layers move; expressions get that layer (FMT's Shape Blur renderer).
#[test]
fn layer_controls_take_layer_indices() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 200, 100, 1, 2, 25);
        var owner = c.layers.addNull(2);
        owner.property("ADBE Transform Group").property("ADBE Opacity").setValue(40);
        var s = c.layers.addSolid([1, 1, 1], "R", 200, 100, 1);
        var link = s.property("ADBE Effect Parade").addProperty("ADBE Layer Control");
        link.name = "Link";
        var before = link.property(1).value;
        link.property(1).setValue(owner.index);
        s.moveAfter(owner);
        var opacity = s.property("ADBE Transform Group").property("ADBE Opacity");
        opacity.expression = 'effect("Link")(1).transform.opacity;';
        var read = [before, link.property(1).value, owner.index,
            link.property(1).propertyValueType === PropertyValueType.LAYER_INDEX, opacity.value];
        link.property(1).setValue(0);
        read.push(link.property(1).value);
        read
    "#);
    assert_eq!(out, norm(json!([0, 1, 1, true, 40, 0])));
}

/// AE 26.2.1: a layer parameter that starts on the effect's own layer says so
/// (Deep Glow 2's Iris Layer), a path parameter is a mask by its index, 0 for
/// none (Sapphire's Mask from Path), and both take 0.
#[test]
fn layer_and_path_parameters_are_indices() {
    let mut fx = Fx::new();
    let param = |id: u32, name: &str, kind, default_ref| bae_model::EffectParamDef {
        id,
        name: name.into(),
        match_name: Some(format!("PEDG2-{id:04}")),
        kind,
        default: None,
        flags: bae_model::effect::ParamFlags {
            default_ref,
            ..Default::default()
        },
    };
    let glow = EffectDef {
        match_name: "PEDG2".into(),
        name: "Deep Glow 2".into(),
        category: "Plugin Everything".into(),
        plugin: None,
        params: vec![
            param(1, "Iris Layer", ParamKind::Layer, OWN_LAYER),
            param(2, "Dirt Layer", ParamKind::Layer, 0),
            param(3, "Mask from Path", ParamKind::Path, 0),
        ],
        thread_safe: true,
        gpu: true,
    };
    fx.defs.register(Owner::Core, "PEDG2", glow).unwrap();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 200, 100, 1, 2, 25);
        c.layers.addSolid([0, 0, 0], "Below", 200, 100, 1);
        var l = c.layers.addSolid([1, 1, 1], "R", 200, 100, 1); c.layers.addNull(2);
        var mask = new Shape(); mask.vertices = [[0, 0], [9, 0], [9, 9]]; mask.closed = true;
        for (var i = 0; i < 2; i++) l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom").property("ADBE Mask Shape").setValue(mask);
        var e = l.property("ADBE Effect Parade").addProperty("PEDG2");
        function all() { return [e.property(1).value, e.property(2).value, e.property(3).value]; }
        function set(a, b, c) { e.property(1).setValue(a); e.property(2).setValue(b); e.property(3).setValue(c); return all(); }
        var types = [e.property(1).propertyValueType === PropertyValueType.LAYER_INDEX, e.property(3).propertyValueType === PropertyValueType.MASK_INDEX];
        var wrong; try { e.property(3).setValue(3); wrong = "taken"; } catch (x) { wrong = x.message.indexOf("not a mask") >= 0; }
        [all(), set(0, 3, 2), set(3, 0, 0), set(2, 2, 1), types, wrong]
    "#);
    assert_eq!(
        out,
        norm(json!([
            [2, 0, 0],
            [0, 3, 2],
            [3, 0, 0],
            [2, 2, 1],
            [true, true],
            true
        ]))
    );
    // How much of the layer the effect reads (BAE's own: After Effects' scripts cannot say).
    let out = fx.ok(r#"
        var e = app.project.item(1).layer("R").property("ADBE Effect Parade").property(1), was = e.property(1).layerSource;
        e.property(1).layerSource = 3;
        var bad; try { e.property(1).layerSource = 4; } catch (x) { bad = true; }
        [was, e.property(1).layerSource, e.property(2).layerSource, e.property(3).layerSource === undefined, bad]
    "#);
    assert_eq!(out, norm(json!([1, 3, 1, true, true])));
}

/// Text ▸ Path Options and More Options as AE 26.2.1 has them: where they are,
/// what they start with, what they refuse and with which words.
#[test]
fn text_has_path_and_more_options() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("C", 400, 200, 1, 4, 25);
        var l = c.layers.addText("abc"), t = l.property("ADBE Text Properties"), q = t.property("ADBE Text Path Options");
        function no(f) { try { return f(); } catch (e) { return e.message.replace("After Effects error: ", ""); } }
        function names(g) { for (var o = [], i = 1; i <= g.numProperties; i++) o.push(g.property(i).matchName); return o; }
        function values() { for (var o = [], i = 1; i <= 6; i++) o.push(q.property(i).value); return o; }
        var tree = [names(t), names(q), names(t.moreOption), q.propertyIndex, q.propertyDepth, q.property(1).propertyDepth,
            q.parentProperty.matchName, q.property(1).propertyValueType === PropertyValueType.MASK_INDEX, l.text.pathOption.firstMargin.name];
        var start = [values(), q.property(1).isModified, q.property(5).canSetExpression,
            no(function () { q.path.setValue(1); }), no(function () { q.reversePath.setValue(1); })];
        var masks = l.property("ADBE Mask Parade"), arc = new Shape(); arc.vertices = [[-100, 0], [0, -40], [100, 0]]; arc.closed = false;
        masks.addProperty("ADBE Mask Atom"); masks.addProperty("ADBE Mask Atom");
        masks.property(1).name = "one"; masks.property(2).name = "two";
        masks.property(1).property("ADBE Mask Shape").setValue(arc); masks.property(2).property("ADBE Mask Shape").setValue(arc);
        var hidden = [no(function () { q.firstMargin.setValueAtTime(0, 1); }), no(function () { q.firstMargin.setValuesAtTimes([0], [1]); }),
            no(function () { q.firstMargin.addKey(0); }), no(function () { q.firstMargin.expression = "1"; })];
        var refused = [], wrong = [3, -1, 1.5, "two", true, undefined];
        for (var i = 0; i < wrong.length; i++) refused.push(no(function () { q.path.setValue(wrong[i]); }));
        refused.push(no(function () { q.path.setValueAtTime(0, 1); }), no(function () { q.path.expression = "1"; }));
        q.path.setValue(2);
        q.reversePath.setValue(true); q.perpendicularToPath.setValue(0); q.forceAlignment.setValue(1);
        q.firstMargin.setValue(-20.5); q.lastMargin.setValueAtTime(0, 0); q.lastMargin.setValueAtTime(2, 40);
        var set = [values(), q.lastMargin.valueAtTime(1, false), q.lastMargin.numKeys, q.path.isModified, q.firstMargin.canSetExpression];
        q.reversePath.setValue(0); q.reversePath.setValueAtTime(1, 0); q.reversePath.setValueAtTime(2, 1);
        q.firstMargin.expression = "time * 10";
        set.push(q.reversePath.valueAtTime(1.5, false), q.reversePath.keyOutInterpolationType(1) === KeyframeInterpolationType.HOLD,
            q.firstMargin.valueAtTime(2, false));
        masks.property("one").moveTo(2);
        var moved = [q.path.value, masks.property(q.path.value).name];
        q.path.setValue(2);
        var another = [q.path.value, q.lastMargin.numKeys];
        q.path.setValue(0);
        var off = [values(), q.lastMargin.numKeys, q.firstMargin.expression];
        q.path.setValue(1);
        var again = [values(), q.lastMargin.numKeys];
        q.lastMargin.setValue(7); masks.property(1).remove();
        var deleted = [values(), masks.numProperties];
        q.path.setValue(1);
        deleted.push(values());
        [tree, start, hidden, refused, set, moved, another, off, again, deleted]
    "#,
    );
    let hidden = |what: &str| {
        format!(
            "Can not “{what}” with this property, because the property or a parent property is hidden."
        )
    };
    let refused = |why: &str| format!("Unable to call “setValue” because of parameter 1. {why}");
    assert_eq!(
        out,
        norm(json!([
            [
                [
                    "ADBE Text Document",
                    "ADBE Text Path Options",
                    "ADBE Text More Options",
                    "ADBE Text Animators"
                ],
                [
                    "ADBE Text Path",
                    "ADBE Text Reverse Path",
                    "ADBE Text Perpendicular To Path",
                    "ADBE Text Force Align Path",
                    "ADBE Text First Margin",
                    "ADBE Text Last Margin"
                ],
                [
                    "ADBE Text Anchor Point Option",
                    "ADBE Text Anchor Point Align",
                    "ADBE Text Render Order",
                    "ADBE Text Character Blend Mode"
                ],
                2,
                2,
                3,
                "ADBE Text Properties",
                true,
                "First Margin"
            ],
            [
                [0, 0, 1, 0, 0, 0],
                false,
                false,
                refused("Value 1 out of range 0 to 0."),
                hidden("set value")
            ],
            [
                hidden("set value at time"),
                hidden("set value at times"),
                hidden("addKey"),
                hidden("set expression")
            ],
            [
                refused("Value 3 out of range 0 to 2."),
                refused("-1 is not an unsigned integer."),
                refused("1.5 is not an unsigned integer."),
                refused("two is not an unsigned integer."),
                refused("true is not an unsigned integer."),
                refused("Value is undefined."),
                "Can not perform any keyframe operations on this property, because canVaryOverTime is false.",
                "Can not set expression or expressionEnabled on this property."
            ],
            [[2, 1, 0, 1, -20.5, 0], 20, 2, true, true, 0, true, 20],
            [1, "two"],
            [2, 2],
            [[0, 0, 1, 0, 0, 0], 0, ""],
            [[1, 0, 1, 0, 0, 0], 0],
            [[0, 0, 1, 0, 0, 0], 1, [1, 0, 1, 0, 0, 0]]
        ]))
    );
}

/// The values a script gives Text ▸ Path Options and More Options are those the
/// text is drawn with.
#[test]
fn text_options_set_by_scripts_are_drawn() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("C", 400, 200, 1, 4, 25), l = c.layers.addText("abc");
        var arc = new Shape(); arc.vertices = [[-100, 0], [100, 0]]; arc.closed = false;
        l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom").property("ADBE Mask Shape").setValue(arc);
        var q = l.text.pathOption, m = l.text.moreOption;
        q.path.setValue(1); q.reversePath.setValue(1); q.lastMargin.setValue(30);
        m.anchorPointGrouping.setValue(4); m.groupingAlignment.setValueAtTime(0, [0, 0]); m.groupingAlignment.setValueAtTime(2, [100, 50]);
        m.fillANdStroke.setValue(2); m.interCharacterBlending.setValue(5);
        function no(f) { try { return f(); } catch (e) { return e.message.replace("After Effects error: ", ""); } }
        [m.anchorPointGrouping.value, m.groupingAlignment.valueAtTime(1, false), m.fillANdStroke.value, m.interCharacterBlending.value,
         no(function () { m.anchorPointGrouping.setValue(5); }), no(function () { m.anchorPointGrouping.setValueAtTime(0, 2); })]
    "#,
    );
    assert_eq!(
        out,
        norm(json!([
            4,
            [50, 25],
            2,
            5,
            "Unable to call “setValue” because of parameter 1. Value 5 out of range 1 to 4.",
            "Can not perform any keyframe operations on this property, because canVaryOverTime is false."
        ]))
    );
    let comp = fx.comps().remove(0);
    let drawn = |fx: &Fx| {
        let comp = bae_anim::evaluate_comp(&fx.stage, &comp, Time::ZERO).unwrap();
        comp.layers[0].text_path.clone()
    };
    let path = drawn(&fx).unwrap();
    assert!(path.mask.as_str().contains("/masks/"));
    assert!(path.reverse && path.perpendicular && !path.force_alignment);
    assert_eq!((path.first_margin, path.last_margin), (0.0, 30.0));

    // And they go into an AE project.
    fx.ok(r#"
        var q = app.project.item(1).layer(1).text.pathOption;
        q.forceAlignment.setValueAtTime(1, 0); q.forceAlignment.setValueAtTime(2, 1);
        q.firstMargin.expression = "time * 10";
    "#);
    let doc = bae_interop_ae::export::export(&fx.stage, &Default::default());
    let bytes = bae_interop_ae::aep::encode(&doc, &|_: &str| None).unwrap();
    // For After Effects to open.
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        let file = std::path::Path::new(&out).join("text_options_bae.aep");
        std::fs::write(file, &bytes).unwrap();
    }
    let read = bae_interop_ae::aep::read_aep(&bytes, "text.aep").unwrap();
    let mut back = Stage::new();
    let file = std::path::Path::new("text.aep");
    bae_interop_ae::open_document_into(&read, file, &mut back, &|_| None).unwrap();
    let comp = query::comps(&back).remove(0);
    let layer = query::comp_layers(&back, &comp).remove(0);
    let attr = |attr: &str| query::attr_spec(&back, &layer, attr).cloned().unwrap();
    assert!(matches!(attr("text:path").value, Some(Value::PrimRef(_))));
    assert_eq!(attr("text:reverse_path").value, Some(Value::Bool(true)));
    assert_eq!(attr("text:last_margin").value, Some(Value::Float(30.0)));
    assert_eq!(
        attr("text:first_margin").expression.unwrap().source,
        "time * 10"
    );
    let keys = attr("text:force_alignment").keyframes;
    let keys: Vec<_> = keys
        .values()
        .map(|k| (k.value.clone(), k.interp_out))
        .collect();
    let hold = bae_model::Interpolation::Hold;
    assert_eq!(
        keys,
        [(Value::Bool(false), hold), (Value::Bool(true), hold)]
    );
}

/// A solid's mainSource is a SolidSource (FMT's Glyph Flow tells solids
/// from footage by it).
#[test]
fn solids_have_solid_sources() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 200, 100, 1, 2, 25);
        var src = c.layers.addSolid([1, 0, 0], "S", 64, 64, 1).source.mainSource;
        [src instanceof SolidSource, src instanceof FootageSource, src instanceof FileSource, src.color[0]]
    "#);
    assert_eq!(out, norm(json!([true, true, false, 1])));
}

/// The parameters of a pseudo effect, which the project brings and the app has not heard of yet: a
/// script reads them by name at once, with their ranges.
#[test]
fn pseudo_effects_have_named_parameters() {
    let own = EffectDef {
        match_name: "Pseudo/Sway".into(),
        name: "Sway".into(),
        category: String::new(),
        plugin: None,
        params: vec![bae_model::EffectParamDef {
            id: 1,
            name: "Speed".into(),
            match_name: Some("Pseudo/Sway-0001".into()),
            kind: bae_model::ParamKind::Slider {
                valid_min: -5.0,
                valid_max: 5.0,
                slider_min: 0.0,
                slider_max: 1.0,
                precision: 1,
                integer: false,
                display: "none".into(),
            },
            default: Some(Value::Float(2.0)),
            flags: Default::default(),
        }],
        thread_safe: true,
        gpu: false,
    };
    let own = serde_json::to_string(&own).unwrap();
    // (Scripts have no JSON of their own.)
    let own = json!(own);
    let out = Fx::new().ok(&format!(
        r#"
        var l = app.project.items.addComp("C", 100, 100, 1, 2, 25).layers.addNull();
        l.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2");
        var path = l.primPath + "/effects/sway";
        bae.commands.invoke("prim.create", {{ path: path, prim_type: "Effect" }});
        function set(attr, value) {{ bae.commands.invoke("attr.set", {{ path: path, attr: attr, value: {{ type: "string", value: value }} }}); }}
        set("match_name", "Pseudo/Sway"); set("name", "Sway"); set("definition", {own});
        var p = l.effect("Sway")("Speed");
        p.setValue(4);
        [p.name, p.matchName, p.value, p.maxValue, l.effect("Sway")(1).name]
    "#
    ));
    assert_eq!(
        out,
        norm(json!(["Speed", "Pseudo/Sway-0001", 4, 5, "Speed"]))
    );
}

/// AE lists selected shape groups among a comp's and layer's
/// `selectedProperties` (FMT clears the selection through them between
/// Copy and Paste).
#[test]
fn selected_groups_are_selected_properties() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 200, 100, 1, 2, 25);
        var l = c.layers.addShape();
        var root = l.property("ADBE Root Vectors Group");
        var a = root.addProperty("ADBE Vector Group");
        var b = root.addProperty("ADBE Vector Group");
        b.selected = true;
        var before = [c.selectedProperties.length, c.selectedProperties[0].name, l.selectedProperties.length, a.selected, b.selected];
        for (var i = 0; i < c.selectedProperties.length; i++) c.selectedProperties[i].selected = false;
        before.concat([c.selectedProperties.length, b.selected])
    "#);
    assert_eq!(out, norm(json!([1, "Group 2", 1, false, true, 0, false])));
}

/// AE 26.2.1: an effect, a mask, a property or a keyframe selected by a script selects its layer
/// as well, and a value of an effect the effect; a layer that is deselected takes them along. (So
/// `effect.selected = true` and then Copy copies the effect.)
#[test]
fn what_is_selected_in_a_layer_selects_the_layer() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp("C", 200, 200, 1, 2, 25);
        var l = c.layers.addSolid([1, 0, 0], "S", 50, 50, 1), other = c.layers.addSolid([1, 0, 0], "T", 50, 50, 1);
        var fx = l.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2"), mask = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        var p = l.property("ADBE Transform Group").property("ADBE Position"); p.setValueAtTime(0, [1, 1]); p.setValueAtTime(1, [9, 9]);
        function none() { for (var i = 1; i <= c.numLayers; i++) c.layer(i).selected = false; }
        var r = [];
        function look() {
            var o = [], s = c.selectedLayers, i;
            for (i = 0; i < s.length; i++) o.push(s[i].name);
            s = c.selectedProperties;
            for (i = 0; i < s.length; i++) o.push(s[i].matchName);
            r.push(o.join(" "));
        }
        none(); fx.selected = true; look();
        none(); look();
        mask.selected = true; look();
        none(); p.selected = true; look();
        none(); fx.property(1).selected = true; look();
        none(); other.selected = true; fx.selected = true; look();
        l.selected = false; look();
        none(); p.setSelectedAtKey(1, true); r.push(l.selected + " " + p.keySelected(1)); none(); r.push(l.selected + " " + p.keySelected(1));
        r
    "#,
    );
    assert_eq!(
        out,
        json!([
            "S ADBE Gaussian Blur 2",
            "",
            "S ADBE Mask Atom",
            "S ADBE Position",
            "S ADBE Gaussian Blur 2 ADBE Gaussian Blur 2-0001",
            "T S ADBE Gaussian Blur 2",
            "T",
            "true true",
            "false false"
        ])
    );
}

/// The Puppet effect as After Effects' scripts have it (26.2.1): the effect, `arap`, Mesh, a mesh,
/// Deform or Overlap, a pin; what a script adds is on no mesh, so it moves nothing. What is
/// selected in a layer comes in the order of its property tree, whatever was selected first.
#[test]
fn puppet_pins_are_properties() {
    let mut fx = Fx::new();
    let number = |id: u32, name: &str, start: f64| bae_model::EffectParamDef {
        id,
        name: name.into(),
        match_name: Some(format!("ADBE FreePin3 {name}")),
        kind: bae_model::ParamKind::Slider {
            valid_min: 0.0,
            valid_max: 20.0,
            slider_min: 0.0,
            slider_max: 20.0,
            precision: 0,
            integer: false,
            display: "none".into(),
        },
        default: Some(Value::Float(start)),
        flags: Default::default(),
    };
    let params = vec![
        number(1, "Puppet Engine", 2.0),
        number(2, "Auto Rotate Pins", 20.0),
        number(3, "On Transparent", 0.0),
        number(4, "Mesh Expansion", 3.0),
        number(5, "Mesh Tri Density", 10.0),
    ];
    let puppet = EffectDef {
        match_name: "ADBE FreePin3".into(),
        name: "Puppet".into(),
        category: "Distort".into(),
        plugin: None,
        params,
        thread_safe: true,
        gpu: true,
    };
    fx.defs
        .register(Owner::Core, "ADBE%20FreePin3", puppet)
        .unwrap();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 640, 360, 1, 4, 25), l = c.layers.addSolid([1, 1, 1], "S", 40, 240, 1);
        var e = l.property("ADBE Effect Parade").addProperty("ADBE FreePin3"), r = [];
        function short(p) { return p.matchName.replace("ADBE FreePin3 ", ""); }
        function list(gr) { for (var o = [], i = 1; i <= gr.numProperties; i++) o.push(short(gr.property(i))); return o.join(","); }
        r.push(list(e), list(e.property("arap")));
        var meshes = e.property("ADBE FreePin3 ARAP Group").property("ADBE FreePin3 Mesh Group");
        r.push(meshes.numProperties, meshes.canAddProperty("ADBE FreePin3 PosPin Atom"));
        var m = meshes.addProperty("ADBE FreePin3 Mesh Atom");
        r.push(meshes.numProperties, m.name, list(m));
        r.push([m.property(2).value, m.property(3).value, m.property(4).value]);
        var pins = m.property("ADBE FreePin3 PosPins"), over = m.property("ADBE FreePin3 HghtPins");
        for (var i = 0; i < 3; i++) pins.addProperty("ADBE FreePin3 PosPin Atom").property("ADBE FreePin3 PosPin Position").setValue([20, 60 * i]);
        over.addProperty("ADBE FreePin3 HghtPin Atom");
        r.push(list(pins.property(1)), list(over.property(1)), over.property(1).property(2).value);
        var at = pins.property(2).property("ADBE FreePin3 PosPin Position"), type = pins.property(2).property("ADBE FreePin3 PosPin Type");
        r.push(at.value, at.numKeys, at.propertyDepth, pins.property(2).property(2).value);
        r.push(at.parentProperty.name, at.propertyGroup(3).name, at.propertyGroup(6).name);
        r.push(type.value, pins.property(2).property(5).canSetExpression);
        type.setValue(3);
        r.push(type.value, pins.property(2).property(5).canSetExpression);
        pins.property(1).name = "tip";
        r.push(pins.property("tip").propertyIndex, pins.property(1).duplicate().name, pins.numProperties);
        pins.property(1).moveTo(3);
        function names() { for (var o = [], i = 1; i <= pins.numProperties; i++) o.push(pins.property(i).name); return o.join(","); }
        r.push(names());
        pins.property(3).remove();
        m.name = "net";
        r.push(names(), meshes.property("net").property(5).numProperties, meshes.addProperty("ADBE FreePin3 Mesh Atom").name);
        try { pins.addProperty("ADBE FreePin3 HghtPin Atom"); } catch (x) { r.push("refused"); }
        r.push(e.arap.mesh("net").deform(2).position.value, e.arap.mesh(1).overlap(1).inFront.value, pins.property(1).pinType.value);
        r
    "#);
    assert_eq!(
        out,
        norm(json!([
            "Puppet Engine,Auto Rotate Pins,On Transparent,ARAP Group",
            "Outlines,Mesh Group",
            0,
            false,
            1,
            "Mesh 1",
            "Mesh,Mesh Tri Count,Mesh Tri Density,Mesh Expansion,PosPins,HghtPins,StarchPins",
            [350, 10, 3],
            "PosPin Vtx Offset,PosPin Vtx Index,PosPin Type,PosPin Position,PosPin Scale,PosPin Rotation",
            "HghtPin Position,HghtPin InFront,HghtPin Extent",
            50,
            [20, 60],
            0,
            8,
            -1,
            "Puppet Pin 2",
            "Mesh 1",
            "Puppet",
            1,
            false,
            3,
            true,
            1,
            "tip 2",
            4,
            "tip 2,Puppet Pin 2,tip,Puppet Pin 3",
            "tip 2,Puppet Pin 2,Puppet Pin 3",
            3,
            "Mesh 1",
            "refused",
            [20, 60],
            50,
            1
        ]))
    );
    let out = fx.ok(r#"
        var c = app.project.item(1), l = c.layer(1), t = l.property("ADBE Transform Group");
        for (var i = 1; i <= app.project.numItems; i++) if (app.project.item(i) instanceof CompItem) { c = app.project.item(i); l = c.layer(1); }
        t = l.property("ADBE Transform Group");
        function pins() { return l.property("ADBE Effect Parade").property(1).property("arap").property("Mesh").property(1).property("Deform"); }
        function show() { for (var o = [], s = c.selectedProperties, i = 0; i < s.length; i++) o.push(s[i].propertyType === PropertyType.PROPERTY ? s[i].parentProperty.name + "/" + s[i].name : s[i].name); return o.join(" "); }
        function none() { l.selected = false; }
        var r = [];
        none(); pins().property(3).selected = true; pins().property(1).selected = true; r.push(show());
        none(); pins().property(3).property("Position").selected = true; pins().property(1).property("Position").selected = true; r.push(show());
        none(); t.property("ADBE Opacity").selected = true; t.property("ADBE Position").selected = true; r.push(show());
        r.push(l.selected);
        r
    "#);
    assert_eq!(
        out,
        norm(json!([
            "Puppet tip 2 Puppet Pin 3",
            "Puppet tip 2/Position Puppet Pin 3/Position",
            "Transform/Position Transform/Opacity",
            true
        ]))
    );
}

/// Scripts select the layer they add, and only it (AE 26.2.1, each with A and
/// B selected first): `addSolid`, `addNull`, `addText`, `addBoxText`,
/// `addShape`, `addCamera`, `addLight`, `add` of a comp or a footage item, and
/// the pre-comp layer `precompose` leaves.
#[test]
fn scripts_select_the_layer_they_add() {
    let out = Fx::new().ok(r#"
        function sel(c) {
            var a = [];
            for (var i = 0; i < c.selectedLayers.length; i++) a.push(c.selectedLayers[i].name);
            return a;
        }
        function none(c) { for (var i = 1; i <= c.numLayers; i++) c.layer(i).selected = false; }
        var c = app.project.items.addComp('S', 640, 360, 1, 4, 24);
        var inner = app.project.items.addComp('Inner', 640, 360, 1, 6, 24);
        var a = c.layers.addSolid([1, 0, 0], 'A', 640, 360, 1);
        var r = [sel(c)];
        var b = c.layers.addSolid([0, 1, 0], 'B', 640, 360, 1);
        r.push(sel(c));
        a.selected = true;
        r.push(sel(c));
        var kinds = [
            function () { return c.layers.addNull(); },
            function () { return c.layers.addText('t'); },
            function () { return c.layers.addBoxText([100, 50], 't'); },
            function () { return c.layers.addShape(); },
            function () { return c.layers.addCamera('Cam', [320, 180]); },
            function () { return c.layers.addLight('Light', [320, 180]); },
            function () { return c.layers.add(inner); },
            function () { return c.layers.add(a.source); },
        ];
        for (var k = 0; k < kinds.length; k++) {
            none(c); a.selected = true; b.selected = true;
            kinds[k]().name = 'L' + k;
            r.push(sel(c));
        }
        none(c); a.selected = true;
        c.layers.precompose([a.index], 'PC', true);
        r.push(sel(c));
        r
    "#);
    assert_eq!(
        out,
        json!([
            ["A"],
            ["B"],
            ["B", "A"],
            ["L0"],
            ["L1"],
            ["L2"],
            ["L3"],
            ["L4"],
            ["L5"],
            ["L6"],
            ["L7"],
            ["PC"]
        ])
    );
}

/// `propertyGroup(countUp)` and `propertyDepth` as AE 26.2.1 answers them for
/// a Transform property, an effect parameter, a shape's rectangle size and a
/// layer: the matchNames up to the layer (`ADBE AV Layer`, `ADBE Vector
/// Layer`), null one level past it, and an error outside 1 to depth + 1.
#[test]
fn property_group_and_depth_count_up_to_the_layer() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp('G', 640, 360, 1, 4, 24);
        var l = c.layers.addSolid([1, 0, 0], 'L', 640, 360, 1);
        var blur = l.property('ADBE Effect Parade').addProperty('ADBE Gaussian Blur 2');
        var shape = c.layers.addShape();
        var grp = shape.property('ADBE Root Vectors Group').addProperty('ADBE Vector Group');
        var rect = grp.property('ADBE Vectors Group').addProperty('ADBE Vector Shape - Rect');
        var position = l.property('ADBE Transform Group').property('ADBE Position');
        function up(p) {
            var out = [p.propertyDepth];
            for (var n = 1; n <= p.propertyDepth + 1; n++) {
                var g = p.propertyGroup(n);
                out.push(g === null ? null : g.matchName);
            }
            return out;
        }
        function err(p, n) { try { p.propertyGroup(n); return 'ok'; } catch (e) { return e.message; } }
        [up(position), up(blur.property(1)), up(rect.property('ADBE Vector Rect Size')), up(l),
         position.propertyGroup().matchName, l.propertyGroup(),
         err(position, 0), err(position, 4), err(position, -1), err(l, 2), shape.matchName]
    "#,
    );
    let range = |n: i32, max: i32| {
        format!(
            "After Effects error: Unable to call \u{201c}propertyGroup\u{201d} because of parameter 1. Value {n} out of range 1 to {max}."
        )
    };
    assert_eq!(
        out,
        norm(json!([
            [2, "ADBE Transform Group", "ADBE AV Layer", null],
            [
                3,
                "ADBE Gaussian Blur 2",
                "ADBE Effect Parade",
                "ADBE AV Layer",
                null
            ],
            [
                5,
                "ADBE Vector Shape - Rect",
                "ADBE Vectors Group",
                "ADBE Vector Group",
                "ADBE Root Vectors Group",
                "ADBE Vector Layer",
                null
            ],
            [0, null],
            "ADBE Transform Group",
            null,
            range(0, 3),
            range(4, 3),
            "After Effects error: Unable to call \u{201c}propertyGroup\u{201d} because of parameter 1. -1 is not an unsigned integer.",
            range(2, 1),
            "ADBE Vector Layer"
        ]))
    );
}

/// `keyInTemporalEase` / `keyOutTemporalEase` of keys without an ease of
/// their own, as AE 26.2.1 reads them (each [speed, influence]): a linear
/// side has its segment's speed and 16.67 %, 0 at the ends and where the
/// segment holds (a hold on either facing side); a spatial value's speed runs
/// along the path; a side a script makes Bezier reads 0 and 0 %, and the
/// segment stays straight (AE: 0, 12.5 … 100 every 1/8 s).
#[test]
fn temporal_ease_of_keys_without_their_own() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp('E', 640, 360, 1, 6, 24);
        var t = c.layers.addSolid([1, 0, 0], 'L', 640, 360, 1).property('ADBE Transform Group');
        function r4(x) { return Math.round(x * 10000) / 10000; }
        function sides(list) {
            var o = [];
            for (var d = 0; d < list.length; d++) o.push([r4(list[d].speed), r4(list[d].influence)]);
            return o;
        }
        function ease(p) {
            var o = [];
            for (var i = 1; i <= p.numKeys; i++)
                o.push([sides(p.keyInTemporalEase(i)), sides(p.keyOutTemporalEase(i))]);
            return o;
        }
        var op = t.property('ADBE Opacity');
        op.setValueAtTime(0, 0); op.setValueAtTime(1, 50); op.setValueAtTime(2, 100);
        op.setValueAtTime(3, 20); op.setValueAtTime(5, 80);
        op.setInterpolationTypeAtKey(3, KeyframeInterpolationType.LINEAR, KeyframeInterpolationType.HOLD);
        var pos = t.property('ADBE Position');
        pos.setValueAtTime(0, [100, 100]); pos.setValueAtTime(1, [400, 500]); pos.setValueAtTime(3, [400, 100]);
        var rot = t.property('ADBE Rotate Z');
        rot.setValueAtTime(0, 0); rot.setValueAtTime(1, 90); rot.setValueAtTime(3, 30);
        rot.setInterpolationTypeAtKey(2, KeyframeInterpolationType.BEZIER, KeyframeInterpolationType.BEZIER);
        var anchor = t.property('ADBE Anchor Point');
        anchor.setValueAtTime(0, [0, 0]); anchor.setValueAtTime(1, [100, 0]); anchor.setValueAtTime(2, [100, 50]);
        anchor.setInterpolationTypeAtKey(2, KeyframeInterpolationType.HOLD, KeyframeInterpolationType.LINEAR);
        var straight = [];
        for (var s = 0; s <= 8; s++) straight.push(r4(rot.valueAtTime(s / 8, true)));
        [ease(op), ease(pos), ease(rot), ease(anchor), straight]
    "#,
    );
    let e = |speed: f64, influence: f64| json!([[speed, influence]]);
    let lin = 16.6667;
    assert_eq!(
        out,
        norm(json!([
            // Linear into linear; a hold after key 3; the ends.
            [
                [e(0., lin), e(50., lin)],
                [e(50., lin), e(50., lin)],
                [e(50., lin), e(0., lin)],
                [e(0., lin), e(30., lin)],
                [e(30., lin), e(0., lin)]
            ],
            // Spatial: one speed along the path.
            [
                [e(0., lin), e(500., lin)],
                [e(500., lin), e(200., lin)],
                [e(200., lin), e(0., lin)]
            ],
            // Bezier without an ease; the linear sides next to it keep theirs.
            [
                [e(0., lin), e(90., lin)],
                [e(0., 0.), e(0., 0.)],
                [e(-30., lin), e(0., lin)]
            ],
            // An incoming hold stops the segment before it too.
            [
                [json!([[0., lin]]), json!([[0., lin]])],
                [json!([[0., lin]]), json!([[50., lin]])],
                [json!([[50., lin]]), json!([[0., lin]])]
            ],
            [0, 11.25, 22.5, 33.75, 45, 56.25, 67.5, 78.75, 90]
        ]))
    );
}

#[test]
fn light_options_use_ae_names_and_animate() {
    let mut fx = Fx::new();
    let got = fx.ok(r#"
        var c = app.project.items.addComp("Lights", 320, 180, 1, 4, 24);
        var map = c.layers.addSolid([1,1,1], "Sky", 320, 180, 1);
        var l = c.layers.addLight("Key", [64, 50]);
        var opts = l.property("ADBE Light Options Group");
        var start = l.lightType === LightType.SPOT;
        l.lightType = LightType.POINT;
        opts("ADBE Light Intensity").setValueAtTime(0, 40);
        l.intensity.setValueAtTime(2, 140);
        opts.color.setValue([0.25,0.5,1]);
        l.coneAngle.setValue(27);
        l.coneFeather.setValue(30);
        l.falloff.setValue(2);
        l.radius.setValue(29);
        l.falloffDistance.setValue(77);
        l.castsShadows.setValue(true);
        l.shadowDarkness.setValue(65);
        l.shadowDiffusion.setValue(13);
        var point = l.lightType === LightType.POINT;
        l.lightType = LightType.ENVIRONMENT;
        l.lightSource = map;
        l.backgroundVisible.setValue(1);
        l.backgroundOpacity.setValue(75);
        l.backgroundBlur.setValue(15);
        var src = l.lightSource.name;
        l.lightSource = null;
        [start,point,l.lightType === LightType.ENVIRONMENT,src,l.lightSource === null,
         l.position.value.slice(0,2), l.property("Light Options").property("Intensity").valueAtTime(1,true),
         l.color.value,opts("Cone Angle").value,opts("ADBE Light Cone Feather 2").value,
         l.falloff.value,l.radius.value,l.falloffDistance.value,l.castsShadows.value,
         l.shadowDarkness.value,l.shadowDiffusion.value,l.backgroundVisible.value,
         l.backgroundOpacity.value,l.backgroundBlur.value]
    "#);
    assert_eq!(
        got,
        norm(json!([
            true,
            true,
            true,
            "Sky",
            true,
            [0, 0],
            90,
            [0.25, 0.5, 1, 1],
            27,
            30,
            2,
            29,
            77,
            1,
            65,
            13,
            1,
            75,
            15
        ]))
    );
}

/// AE 26.2.1's of a comp 320 wide: the point given is where a new camera or light
/// looks, from the comp's upper left corner; every one says so but a one-node camera.
#[test]
fn new_cameras_and_lights_look_at_the_point_given() {
    let got = Fx::new().ok(r#"
        var c = app.project.items.addComp("Aim", 320, 180, 1, 4, 24), out = [];
        function say(l) {
            var z = l.position.value[2];
            out.push([l.position.value.slice(0, 2), Math.round(z * 1000) / 1000, l.pointOfInterest.value,
                l.autoOrient === AutoOrientType.CAMERA_OR_POINT_OF_INTEREST]);
        }
        say(c.layers.addCamera("Cam", [160, 90]));
        say(c.layers.addLight("Key", [64, 50]));
        c.layer("Key").lightType = LightType.AMBIENT;
        out.push(c.layer("Key").autoOrient === AutoOrientType.CAMERA_OR_POINT_OF_INTEREST);
        c.layer("Cam").autoOrient = AutoOrientType.NO_AUTO_ORIENT;
        out.push(c.layer("Cam").autoOrient === AutoOrientType.NO_AUTO_ORIENT);
        out.push(c.layers.addSolid([1, 0, 0], "S", 9, 9, 1).autoOrient === AutoOrientType.NO_AUTO_ORIENT);
        out
    "#);
    assert_eq!(
        got,
        norm(json!([
            [[0, 0], -444.444, [160, 90, 0], true],
            [[0, 0], -222.222, [64, 50, 0], true],
            true,
            true,
            true
        ]))
    );
}

/// Separate Dimensions as AE's scripts see it: Position leads X, Y and Z
/// Position (FMT's anchor buttons write through them).
#[test]
fn separated_position_has_followers() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var c = app.project.items.addComp("C", 200, 100, 1, 4, 25);
        var t = c.layers.addSolid([1, 0, 0], "s", 50, 50, 1).property("ADBE Transform Group");
        var p = t.property("ADBE Position");
        p.setValue([30, 40]);
        p.dimensionsSeparated = true;
        var x = p.getSeparationFollower(0), y = p.getSeparationFollower(1);
        x.setValue(x.value + 5);
        var bad;
        try { x.getSeparationFollower(0); } catch (e) { bad = "not a leader"; }
        [x.matchName, y.value, t.xPosition.value, p.isSeparationLeader, x.isSeparationFollower,
         y.separationDimension, x.separationLeader.matchName, t.property("ADBE Scale").isSeparationLeader, bad]
    "#);
    assert_eq!(
        out,
        json!([
            "ADBE Position_0",
            40.0,
            35.0,
            true,
            true,
            1.0,
            "ADBE Position",
            false,
            "not a leader"
        ])
    );
}

/// Every comp has its own selection (AE 26.2.1): a layer added to another
/// comp, and that comp's removal, leave the active comp's selection. Scripts
/// that measure in a duplicate comp (FMT) run again and again without the
/// user selecting the layer anew.
#[test]
fn each_comp_keeps_its_selection() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        function names(comp) {
            var out = [];
            for (var i = 0; i < comp.selectedLayers.length; i += 1) out.push(comp.selectedLayers[i].name);
            return out.join(",");
        }
        var a = app.project.items.addComp("A", 100, 100, 1, 4, 25);
        var s = a.layers.addSolid([1, 0, 0], "s", 50, 50, 1), t = a.layers.addSolid([1, 0, 0], "t", 50, 50, 1);
        a.openInViewer();
        s.selected = true; t.selected = false;
        var out = [];
        for (var i = 0; i < 2; i += 1) {
            var other = a.duplicate();
            other.layers.addText("x");
            out.push(names(a) + "/" + names(other));
            other.remove();
            out.push(names(a));
        }
        t.selected = true;
        t.remove();
        out.push(names(a));
        out
    "#);
    assert_eq!(out, json!(["s/x", "s", "s/x", "s", "s"]));
}

/// `comp.width` and `comp.height` leave the comp's layers where they are,
/// unlike Composition Settings, and the layers showing the comp keep their
/// anchor point at the same place of it (AE 26.2.1).
#[test]
fn a_comps_new_size_leaves_its_layers() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var inner = app.project.items.addComp("Inner", 300, 200, 1, 4, 25);
        var s = inner.layers.addSolid([1, 0, 0], "s", 50, 50, 1);
        s.position.setValue([100, 80]);
        var l = app.project.items.addComp("C", 960, 540, 1, 4, 25).layers.add(inner);
        inner.width = 600;
        [s.position.value, l.anchorPoint.value]
    "#);
    assert_eq!(out, json!([[100.0, 80.0, 0.0], [300.0, 100.0, 0.0]]));
}

/// What scripts read and set to place anchor points: a pre-comp layer's own
/// size, the switches that change where its pixels are, and a text's
/// justification and box.
#[test]
fn layer_geometry_as_ae_reports_it() {
    let mut fx = Fx::new();
    let out = fx.ok(r#"
        var inner = app.project.items.addComp("Inner", 320, 180, 1, 4, 25);
        var c = app.project.items.addComp("C", 960, 540, 1, 4, 25);
        var l = c.layers.add(inner), r = l.sourceRectAtTime(0, false);
        var switches = [l.collapseTransformation, l.effectsActive, l.preserveTransparency, l.guideLayer];
        l.collapseTransformation = true; l.effectsActive = false;
        var box = c.layers.addBoxText([400, 200], "Hello").sourceText, d = box.value;
        d.justification = ParagraphJustification.CENTER_JUSTIFY;
        box.setValue(d);
        d = box.value;
        [[r.left, r.top, r.width, r.height], switches, [l.collapseTransformation, l.effectsActive],
         d.boxText, d.boxTextSize, d.boxTextPos, d.justification === ParagraphJustification.CENTER_JUSTIFY,
         c.layers.addText("x").sourceText.value.pointText]
    "#);
    assert_eq!(
        out,
        json!([
            [0.0, 0.0, 320.0, 180.0],
            [false, true, false, false],
            [true, false],
            true,
            [400.0, 200.0],
            [-200.0, -100.0],
            true,
            true
        ])
    );
}

/// A mask's own attributes: what a new mask has, every value AE takes, what
/// it refuses, and one undo step for the script (all measured in AE 26.2.1).
#[test]
fn masks_have_their_ae_attributes() {
    let mut fx = Fx::new();
    fx.ok(r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 4, 24);
        c.layers.addSolid([1, 0, 0], "S", 100, 100, 1).property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        0
    "#);
    let layer = query::comp_layers(&fx.stage, &fx.comps()[0])[0].clone();
    let mask = fx.stage.children(&layer.child("masks").unwrap())[0].clone();
    const ATTRS: [&str; 7] = [
        "mode",
        "inverted",
        "roto_bezier",
        "locked",
        "motion_blur",
        "color",
        "name",
    ];
    let attrs = |fx: &Fx| ATTRS.map(|a| query::sample_attr(&fx.stage, &mask, a, Time::ZERO));
    let new = attrs(&fx);
    let out = fx.ok(
        r#"
        var s = app.project.item(1).layer("S"), m = s.mask(1);
        function every(name, values) {
            var got = [];
            for (var i = 0; i < values.length; i++) { m[name] = values[i]; got.push(m[name] === values[i]); }
            return got;
        }
        function refused(name, value) {
            try { m[name] = value; return "taken"; } catch (e) { return e.message.replace("After Effects error: Unable to set ", ""); }
        }
        var fresh = [m.maskMode === MaskMode.ADD, m.inverted, m.rotoBezier, m.locked,
            m.maskMotionBlur === MaskMotionBlur.SAME_AS_LAYER, m.maskFeatherFalloff === MaskFeatherFalloff.FFO_SMOOTH, m.color.length];
        var modes = every("maskMode", [6812, 6813, 6814, 6815, 6816, 6817, 6818]);
        var blurs = every("maskMotionBlur", [7012, 7013, 7014]), falloffs = every("maskFeatherFalloff", [7212, 7213]);
        var no = [refused("maskMode", 5), refused("maskMode", "add"), refused("maskMotionBlur", 7015), refused("inverted", undefined),
            refused("color", 1), refused("color", [1, 0]), refused("color", [1, 0, "x"])];
        m.locked = true;
        m.maskMode = MaskMode.SUBTRACT; m.inverted = 1; m.rotoBezier = "x"; m.color = [0.5, 2, -1]; m.name = "Sky"; m.name = "";
        m.maskMotionBlur = MaskMotionBlur.OFF;
        [fresh, modes, blurs, falloffs, no,
         [s.mask("Sky").maskMode, m.inverted, m.rotoBezier, m.locked, m.maskMotionBlur, m.color[0] * 255, m.color[1], m.color[2], m.name]]
    "#,
    );
    let all = |n: usize| vec![true; n];
    assert_eq!(
        out,
        json!([
            [true, false, false, false, true, true, 3.0],
            all(7),
            all(3),
            all(2),
            [
                "“maskMode”. The enum is of the incorrect type.",
                "“maskMode”. add is not an unsigned integer.",
                "“maskMotionBlur”. The enum is of the incorrect type.",
                "“inverted”. Value is undefined.",
                "“color”. Value is not an array.",
                "“color”. The color array does not have 3 values.",
                "“color”. Value “x” of element 2 of the color array is not a valid floating point number."
            ],
            [6814.0, true, true, true, 7014.0, 127.0, 1.0, 0.0, "Sky"]
        ])
    );
    let color = |r, g, b| Some(Value::Color([r, g, b, 1.0]));
    assert_eq!(
        attrs(&fx),
        [
            Some(Value::Enum("subtract".into())),
            Some(Value::Bool(true)),
            Some(Value::Bool(true)),
            Some(Value::Bool(true)),
            Some(Value::Enum("off".into())),
            color(127.0 / 255.0, 1.0, 0.0),
            Some(Value::String("Sky".into())),
        ]
    );
    fx.stage.undo(&fx.author);
    assert_eq!(attrs(&fx), new, "one undo step");
    // A locked mask can be removed too.
    let left = fx.ok(
        "var s = app.project.item(1).layer('S'), m = s.mask(1); m.locked = true; m.remove(); s.mask.numProperties",
    );
    assert_eq!(left, json!(0.0));
}

/// Parts of a text: what each range says and changes, and what it refuses, as
/// measured in AE 26.2.1 with the same script.
#[test]
fn parts_of_a_text_are_read_and_written() {
    let mut fx = Fx::new();
    let start = r#"
        var c = app.project.items.addComp("C", 600, 400, 1, 1, 25), out = [];
        var s = c.layers.addText("Hello wide world\rSecond line\rThird").sourceText;
        function show(v) { return v instanceof Array ? "[" + v.join(",") + "]" : String(v).replace(/\r/g, "\\r"); }
        function say(f) { try { out.push(show(f())); } catch (e) { out.push("!" + e.message.replace("After Effects error: ", "")); } }
        function runs(d, n) {
            var all = [], last, v;
            for (var i = 0; i < d.text.length; i += 1) {
                v = show(d.characterRange(i, i + 1)[n]);
                if (v !== last) all.push(i + ":" + v);
                last = v;
            }
            return all.join(" ");
        }
        function at(r) { return r.characterStart + ".." + r.characterEnd; }
        function fresh() {
            var d = s.value; d.fontSize = 36; d.fillColor = [1, 1, 1];
            d.characterRange(0, 5).fontSize = 50; d.characterRange(3, 8).fillColor = [1, 0, 0]; d.characterRange(6, 10).kerning = 50;
            d.characterRange(0, 17).justification = 7415; d.characterRange(17, 20).startIndent = 12;
            return d;
        }
        var d = fresh();
    "#;
    let mut run = |script: &str| {
        let out = fx.ok(&format!(
            "(function () {{ {start}\n{script}\n return out; }}())"
        ));
        let out = out.as_array().unwrap().iter();
        out.map(|v| v.as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };

    // What is written on one is in the text at once; what a range or the
    // paragraphs of the text are not alike in is not said.
    let styles = run(r#"
        say(function () { return runs(d, "fontSize"); }); say(function () { return runs(d, "fillColor"); });
        say(function () { return runs(d, "kerning"); }); say(function () { return runs(d, "justification"); });
        say(function () { return runs(d, "startIndent"); });
        say(function () { return [d.fontSize, d.justification, d.startIndent, d.spaceBefore]; });
        say(function () { var r = d.characterRange(3, 8); return [r.fontSize, r.tracking, r.text, r.leading, r.strokeColor]; });
        say(function () { s.setValue(d); return runs(s.value, "fontSize"); });
        d.characterRange(15, 18).spaceBefore = 5; say(function () { return runs(d, "spaceBefore"); });
        d.characterRange(20, 20).spaceAfter = 5; say(function () { return runs(d, "spaceAfter"); });
        d.characterRange(34, 34).endIndent = 5; say(function () { return runs(d, "endIndent"); });
        d.characterRange(6, 10).autoLeading = false; say(function () { return runs(d, "leading"); });
        var r = d.characterRange(6, 10); r.strokeColor = [0, 1, 0]; say(function () { return [r.strokeColor, r.applyStroke]; });
        d.characterRange(6, 8).applyStroke = true; say(function () { return r.strokeColor + " " + r.applyStroke; });
        d.fontSize = 30; say(function () { return runs(d, "fontSize"); });
        d.characterRange(2, 7).resetCharStyle(); d.characterRange(2, 3).resetParagraphStyle();
        say(function () { return runs(d, "fillColor") + " " + runs(d, "justification"); });
    "#);
    let expected = [
        "0:50 5:36",
        "0:[1,1,1] 3:[1,0,0] 8:[1,1,1]",
        "0:undefined 5:50 10:undefined",
        "0:7415 17:7413",
        "0:0 17:12 29:0",
        "[50,7412,,0]",
        "[,0,lo wi,,]",
        "0:50 5:36",
        "0:5 29:0",
        "0:0 17:5 29:0",
        "0:0 29:5",
        "0:undefined 6:0.01 10:undefined",
        "[,false]",
        "0,1,0 undefined",
        "0:30",
        "0:[1,1,1] 7:[1,0,0] 8:[1,1,1] 0:7413",
    ];
    assert_eq!(styles, expected);

    // Text put in takes the style there; ranges stay where they are.
    let texts = run(r#"
        d = s.value; d.fontSize = 36; d.characterRange(6, 10).fontSize = 50;
        var r = d.characterRange(6, 10), all = d.characterRange(0, -1), second = d.paragraphRange(1, 2);
        r.text = "big big"; say(function () { return d.text; }); say(function () { return [at(r), at(all), at(second), r.text, r]; });
        say(function () { return runs(d, "fontSize"); });
        r.text = ""; say(function () { return d.text; }); d.characterRange(3, 3).text = "XY"; say(function () { return d.text; });
        d = fresh(); d.characterRange(20, 24).pasteFrom(d.characterRange(1, 7));
        say(function () { return d.text; }); say(function () { return runs(d, "fontSize"); }); say(function () { return runs(d, "fillColor"); });
        say(function () { return runs(d, "kerning"); });
        d = fresh(); d.characterRange(20, 20).pasteFrom(d.characterRange(10, 22));
        say(function () { return d.text; }); say(function () { return runs(d, "startIndent") + " " + runs(d, "justification"); });
        d = s.value; r = d.characterRange(20, 30); d.text = "short";
        say(function () { return r.isRangeValid + " " + r; }); say(function () { return r.fontSize; }); say(function () { r.fontSize = 3; });
        d.text = "much longer text than it was before, really"; say(function () { return r.isRangeValid + r.text; });
        d = c.layers.addText("a\uD83D\uDE00b").sourceText.value; d.fontSize = 36; d.characterRange(3, 4).fontSize = 9;
        say(function () { return [d.characterRange(0, -1).characterEnd, d.characterRange(3, 4).text, runs(d, "fontSize")]; });
        d.characterRange(1, 2).fontSize = 8; say(function () { return runs(d, "fontSize"); });
    "#);
    let expected = [
        "Hello big big world\\rSecond line\\rThird",
        "[6..10,0..37,20..32,big ,CharacterRange(6,10)]",
        "0:36 6:50 13:36",
        "Hello big world\\rSecond line\\rThird",
        "HelXYlo big world\\rSecond line\\rThird",
        "Hello wide world\\rSecello wline\\rThird",
        "0:50 5:36 20:50 24:36",
        "0:[1,1,1] 3:[1,0,0] 8:[1,1,1] 22:[1,0,0] 26:[1,1,1]",
        "0:undefined 5:50 10:undefined 24:50 26:undefined",
        "Hello wide world\\rSec world\\rSeconond line\\rThird",
        "0:0 17:12 41:0 0:7415 17:7413",
        "false CharacterRange(20,30)",
        "!The character index range is out of bounds of the TextDocument.",
        "!The character index range is out of bounds of the TextDocument.",
        "truen it was b",
        "[4,b,0:36 3:9]",
        "0:36 1:8 3:9",
    ];
    assert_eq!(texts, expected);

    // Paragraphs, the lines the text is set in, and calls it refuses.
    let places = run(r#"
        d = s.value;
        function every(kind, n) {
            var all = [];
            for (var i = 0; i < n; i += 1) for (var j = i; j < 5; j += 1)
                try { all.push(i + "," + j + "=" + at(d[kind](i, j))); } catch (e) {}
            return all.join(" ");
        }
        say(function () { return every("paragraphRange", 4); }); say(function () { return every("composedLineRange", 4); });
        say(function () { return [d.paragraphCount, d.composedLineCount, at(d.paragraphRange(1, -1)), at(d.composedLineRange(0, -1).characterRange())]; });
        var i, places = [0, 16, 17, 34], calls = [[], [-1, 2], [3, 0], [0, 35], [1.5, 3], ["1", 3], [0, null], [0, 1, 2]];
        for (i = 0; i < places.length; i += 1) {
            var p = d.paragraphCharacterIndexesAt(places[i]), l = d.composedLineCharacterIndexesAt(places[i]);
            out.push(p.start + ".." + p.end + " " + l.start + ".." + l.end);
        }
        for (i = 0; i < calls.length; i += 1) say(function () { return at(d.characterRange.apply(d, calls[i])); });
        say(function () { d.paragraphRange(2, 2); }); say(function () { d.paragraphCharacterIndexesAt(35); });
        var r = d.characterRange(0, 1); say(function () { r.characterStart = 4; }); say(function () { r.pasteFrom(d.paragraphRange(0, 1)); });
        say(function () { r.fontSize = 0; }); say(function () { r.allCaps = true; }); say(function () { return r instanceof CharacterRange; });
        say(function () { return new TextDocument("new").characterRange(0, 1); });
        d.text = "a\rb"; say(function () { return [d.composedLineCount, at(d.composedLineRange(0, 1))]; });
        var b = c.layers.addBoxText([120, 300], "Hello wide world of text").sourceText.value; b.fontSize = 36;
        say(function () { return b.composedLineCount > 1 && at(b.composedLineRange(0, 1)) !== at(b.paragraphRange(0, 1)); });
    "#);
    let range = "!The character index range is out of bounds of the TextDocument.";
    let call = |parameter, why: &str| {
        format!("!Unable to call “characterRange” because of parameter {parameter}. {why}")
    };
    let expected = [
        "0,1=0..17 0,2=0..29 0,3=0..34 1,2=17..29 1,3=17..34 2,3=29..34",
        "0,1=0..17 0,2=0..29 0,3=0..34 0,4=0..17 1,2=17..29 1,3=17..34 1,4=17..29 2,3=29..34 2,4=29..34",
        "[3,3,17..34,0..34]",
        "0..17 0..17",
        "0..17 0..17",
        "17..29 17..29",
        "29..34 29..34",
        "!Unable to call “characterRange” because the call requires between 1 and 2 parameters.",
        &call(1, "-1 is not an unsigned integer."),
        range,
        range,
        &call(1, "1.5 is not an unsigned integer."),
        &call(1, "1 is not an unsigned integer."),
        &call(2, "null is not an integer."),
        "!Unable to call “characterRange” because the call requires between 1 and 2 parameters.",
        "!The paragraph index range is out of bounds of the TextDocument.",
        "!The character index is out of bounds of the TextDocument.",
        "!Unable to set “characterStart”. It is a readOnly attribute.",
        "!Unable to call “pasteFrom” because of parameter 1. ParagraphRange(0,1) is not of the correct type.",
        "!Unable to set “fontSize”. Value 0 out of range 0.1 to 1296.",
        "!Unable to set “allCaps”. It is a readOnly attribute.",
        "true",
        "!Unable to set value as it is not associated with a layer.",
        "[3,0..3]",
        "true",
    ];
    assert_eq!(places, expected);
}

/// A text's settings: what each write changes, what else follows it, what is
/// kept of a text in several styles, and what is refused (all measured in AE
/// 26.2.1).
#[test]
fn text_documents_take_every_setting() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 4, 24), s = c.layers.addText("Hello").sourceText;
        function write(name, value) {
            var d = s.value; d[name] = value; s.setValue(d); return s.value[name];
        }
        function refused(name, value) {
            try { var d = s.value; d[name] = value; return "taken"; } catch (e) { return e.message; }
        }
        write("fontSize", 40);
        var fresh = s.value, was = [fresh.tracking, fresh.autoLeading, fresh.leading, fresh.horizontalScale, fresh.applyFill, fresh.strokeColor];
        var took = [write("tracking", 50), write("leading", 30), s.value.autoLeading, write("autoLeading", true), s.value.leading,
            write("baselineShift", 12.5), write("horizontalScale", 1.5), write("verticalScale", 0.5), write("tsume", 0.25),
            write("fauxBold", 1), write("fauxItalic", true), write("noBreak", true), write("ligature", true)];
        var numbers = [["fontCapsOption", 11014], ["fontCapsOption", 11013], ["fontBaselineOption", 11214], ["digitSet", 12014],
            ["leadingType", 10813], ["lineOrientation", 13213], ["autoKernType", 11412], ["lineJoinType", 11813],
            ["baselineDirection", 11614], ["justification", 7415], ["startIndent", 7], ["endIndent", 8], ["firstLineIndent", -9],
            ["spaceBefore", 4], ["spaceAfter", 5]], other = [];
        for (var i = 0; i < numbers.length; i++) if (write(numbers[i][0], numbers[i][1]) !== numbers[i][1]) other.push(numbers[i][0]);
        write("everyLineComposer", true); write("hangingRoman", true);
        var d = s.value, flags = [d.smallCaps, d.allCaps, d.subscript, d.everyLineComposer, d.hangingRoman];
        write("strokeColor", [1, 0, 0]);
        var stroke = [s.value.applyStroke, write("applyStroke", true), s.value.strokeColor, write("applyFill", false)];
        d = s.value; d.resetCharStyle(); d.resetParagraphStyle(); d.fontSize = 20; s.setValue(d); d = s.value;
        var reset = [d.text, d.tracking, d.fontSize, d.applyFill, d.applyStroke, d.justification === ParagraphJustification.LEFT_JUSTIFY, d.spaceAfter];
        var no = [refused("tracking", 50.5), refused("tracking", -2000), refused("fontSize", 0), refused("leading", 6000),
            refused("horizontalScale", 150), refused("fillColor", [2, 0, 0]), refused("fontCapsOption", 5), refused("fontCapsOption", 11015),
            refused("kerning", 1001), refused("kerning", 0), refused("direction", 10213), refused("boxTextSize", [9, 9]), refused("allCaps", true),
            refused("fontObject", 1)];
        [was, took, other, flags, stroke, reset, no]
    "#,
    );
    let no = [
        "After Effects error: Unable to set “tracking”. 50.5 is not an integer.",
        "After Effects error: Unable to set “tracking”. Value -2000 out of range -1000 to 1000.",
        "After Effects error: Unable to set “fontSize”. Value 0 out of range 0.1 to 1296.",
        "After Effects error: Unable to set “leading”. Value 6000 out of range 0 to 5000.",
        "After Effects error: Unable to set “horizontalScale”. Value 150 out of range 0 to 100.",
        "After Effects error: Unable to set “fillColor”. Value “2” of element 0 of the color array is not between 0 and 1.",
        "After Effects error: Unable to set “fontCapsOption”. The enum is of the incorrect type.",
        "TextDocument.fontCapsOption = 11015 is not supported by BAE scripting yet",
        "After Effects error: Unable to set “kerning”. Value 1001 out of range -1000 to 1000.",
        "taken",
        "TextDocument.direction = 10213 is not supported by BAE scripting yet",
        "After Effects error: Unable to set “boxTextSize”. The text is not box text.",
        "After Effects error: Unable to set “allCaps”. It is a readOnly attribute.",
        "After Effects error: Unable to set “fontObject”. 1 is not of the correct type.",
    ];
    assert_eq!(
        out,
        json!([
            [0.0, true, 48.0, 1.0, true, null],
            [
                50.0, 30.0, false, true, 48.0, 12.5, 1.5, 0.5, 0.25, true, true, true, true
            ],
            [],
            [true, false, true, true, true],
            [false, true, [1.0, 0.0, 0.0], false],
            ["Hello", 0.0, 20.0, true, false, true, 0.0],
            no
        ])
    );

    // One setting changes that alone, over a text in several styles; the same
    // value written again makes it the whole text's; new text takes the first
    // character's style; and a document read from one text is all of it.
    let layer = query::comp_layers(&fx.stage, &fx.comps()[0])[0].clone();
    let doc = |fx: &Fx, l: &PrimPath| {
        let Some(Value::TextDocument(d)) =
            query::sample_attr(&fx.stage, l, "text:source", Time::ZERO)
        else {
            panic!("no text");
        };
        d
    };
    let sizes = |d: &bae_model::TextDocument| [0, 4].map(|i| d.style_at(i).font_size);
    let mut mixed = doc(&fx, &layer);
    mixed.edit_styles(3..5, |s| s.font_size = 70.0);
    fx.reg
        .execute(
            &mut fx.stage,
            &fx.author,
            "attr.set",
            json!({ "path": layer, "attr": "text:source", "value": Value::TextDocument(mixed) }),
        )
        .unwrap();
    let start = "var s = app.project.item(1).layer('Hello').sourceText, d = s.value;";
    fx.ok(&format!("{start} d.tracking = 9; s.setValue(d); 0"));
    assert_eq!(sizes(&doc(&fx, &layer)), [20.0, 70.0]);
    assert_eq!(doc(&fx, &layer).style_at(4).tracking, 9.0);
    fx.ok(&format!(
        "{start} app.project.item(1).layers.addText('Other').sourceText.setValue(d); 0"
    ));
    let copy = query::comp_layers(&fx.stage, &fx.comps()[0])[0].clone();
    assert_eq!(doc(&fx, &copy), doc(&fx, &layer));
    fx.ok(&format!(
        "{start} d.fontSize = d.fontSize; s.setValue(d); 0"
    ));
    assert_eq!(sizes(&doc(&fx, &layer)), [20.0, 20.0]);
    fx.ok("var s = app.project.item(1).layer(1).sourceText, d = s.value; d.text = 'World'; s.setValue(d); 0");
    assert_eq!(sizes(&doc(&fx, &copy)), [20.0, 20.0]);
}

/// Nothing a script writes goes nowhere: what AE's objects have either takes
/// effect or says that it does not; AE's read-only members say so.
#[test]
fn settings_take_effect_or_say_so() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var p = app.project, inner = p.items.addComp("In", 50, 50, 1, 2, 24), c = p.items.addComp("C", 100, 100, 1, 4, 24);
        var solid = c.layers.addSolid([0, 1, 0], "S", 100, 100, 1), pre = c.layers.add(inner), text = c.layers.addText("Hi");
        function write(o, name, value) { o[name] = value; return o[name] === value; }
        function refused(o, name, value) {
            try { o[name] = value; return "taken"; } catch (e) { return e.message.replace("After Effects error: ", ""); }
        }
        var worked = [write(solid, "quality", LayerQuality.DRAFT), write(solid, "samplingQuality", LayerSamplingQuality.BICUBIC),
            write(solid, "frameBlendingType", FrameBlendingType.PIXEL_MOTION), solid.frameBlending, write(solid, "audioEnabled", false),
            write(text, "threeDPerChar", true), text.threeDLayer, write(pre, "timeRemapEnabled", true),
            pre.property("ADBE Time Remapping").numKeys === 2, pre.timeRemap.keyTime(2) === 2,
            write(c, "label", 3), write(solid.source, "label", 5), write(p.items.addFolder("F"), "label", 0),
            write(c, "comment", "tag"), write(c, "renderer", "ADBE Calder"), write(c, "preserveNestedFrameRate", true),
            write(c, "displayStartFrame", 48), c.displayStartTime === 2, write(c, "frameDuration", 0.1), c.frameRate === 10,
            write(p, "timeDisplayType", TimeDisplayType.FRAMES), write(p, "expressionEngine", "extendscript"),
            p.gpuAccelType === app.availableGPUAccelTypes[0], write(p, "gpuAccelType", GpuAccelType.SOFTWARE),
            write(p, "gpuAccelType", app.availableGPUAccelTypes[0]), write(c, "selected", true), p.selection.length === 1 && p.selection[0] === c,
            p.workingGamma === 2.4, write(p, "workingGamma", 2.2), write(p, "workingGamma", 2.4)];
        var no = [refused(c, "label", 17), refused(solid, "quality", 1), refused(solid, "timeRemapEnabled", true),
            refused(solid, "index", 2), refused(c, "id", 2), refused(solid.opacity, "value", 5), refused(solid.transform, "matchName", "x"),
            refused(solid.transform, "name", "x"), refused(solid.transform, "name", "Transform"), refused(solid.transform, "enabled", false),
            refused(solid.source, "duration", 7), refused(c, "duration", c.duration), refused(solid.source.mainSource, "loop", 2),
            refused(solid.source.mainSource, "removePulldown", 5), refused(c, "useProxy", true), refused(p, "displayStartFrame", 2),
            refused(app, "version", "1"), refused(p, "workingGamma", 2.3),
            refused(p, "workingGamma", "a")];
        [worked, no]
    "#,
    );
    let yet = |m: &str| format!("Setting {m} is not supported by BAE scripting yet");
    let fixed = |m: &str| format!("Unable to set “{m}”. It is a readOnly attribute.");
    assert_eq!(out[0], json!(vec![true; 30]));
    assert_eq!(
        out[1],
        json!([
            "Unable to set “label”. Value 17 out of range 0 to 16.",
            "Unable to set “quality”. The enum is of the incorrect type.",
            "Can not set timeRemapEnabled on layer “S”. Check layer.canSetTimeRemapEnabled before setting.",
            fixed("index"),
            fixed("id"),
            fixed("value"),
            fixed("matchName"),
            "Can not “set name” with this property, because the parent is not an INDEXED_GROUP (e.g. parentProperty.propertyType != PropertyType.INDEXED_GROUP).",
            "taken",
            "Can not set enabled on this property, because canSetEnabled is false.",
            "Unable to change the duration of item “S”, because it is not a CompItem.",
            "taken",
            yet("SolidSource.loop"),
            yet("SolidSource.removePulldown"),
            "Unable to set the item to use a proxy, because it has no proxy.",
            "Unable to set “displayStartFrame”. Value 2 out of range 0 to 1.",
            fixed("version"),
            "Unable to set “workingGamma”. Value is 2.30. It can only be 2.2 or 2.4.",
            "Unable to set “workingGamma”. a is not a number.",
        ])
    );
}

/// AE 26.2.1 (docs/reference/ae/interaction/layer-names-1224.md): a layer goes by its
/// source's name until it is given one, be it that very name.
#[test]
fn a_layer_keeps_the_name_it_was_given() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var p = app.project, a = p.items.addComp("Alpha", 9, 9, 1, 1, 24), b = p.items.addComp("Beta", 9, 9, 1, 1, 24);
        var c = p.items.addComp("C", 9, 9, 1, 1, 24), l = c.layers.add(a), said = [];
        function say() { said.push(l.name + (l.isNameSet ? " set" : "") + (l.isNameFromSource ? " source's" : "")); }
        say(); l.replaceSource(b, false); say();
        l.replaceSource(a, false); l.name = "Alpha"; say(); l.replaceSource(b, false); say();
        l.name = "Own"; l.replaceSource(a, false); say(); l.name = ""; say(); l.replaceSource(b, false); say();
        l.name = "Alpha"; l.replaceSource(a, false); say(); l.replaceSource(b, false); say();
        said
    "#,
    );
    assert_eq!(
        out,
        json!([
            "Alpha source's",
            "Beta source's",
            "Alpha set",
            "Alpha set",
            "Own set",
            "Alpha source's",
            "Beta source's",
            "Alpha set",
            "Alpha set"
        ])
    );
}

/// What only After Effects' own windows, logs and dialogs have does not stop a
/// script: the value reads back as written, and the report says once that it
/// changes nothing.
#[test]
fn settings_without_a_result_do_not_stop_a_script() {
    let mut fx = Fx::new();
    let r = fx.script(
        r#"
        var p = app.project, c = p.items.addComp("C", 100, 100, 1, 4, 24), s = c.layers.addSolid([0, 1, 0], "S", 10, 10, 1);
        var v = c.openInViewer(), q = p.renderQueue, bad = [];
        function write(name, get, member, value) {
            var before = get()[member];
            for (var i = 0; i < 2; i++) get()[member] = value;
            if (get()[member] !== value || before === value) bad.push(name);
        }
        var set = [
            ["app", function () { return app; }, { disableRendering: true, disableScriptingProgressDialog: true,
                exitAfterLaunchAndEval: false, exitCode: 2, reportErrorOnMissingFrame: true, saveProjectOnCrash: false }],
            ["project", function () { return app.project; }, { toolType: 9013, transparencyGridThumbnails: true,
                xmpPacket: "<x/>", feetFramesFilmType: 2412, framesUseFeetFrames: true, footageTimecodeDisplayStartType: 2213, displayStartFrame: 1 }],
            ["viewer", function () { return app.activeViewer; }, { activeViewIndex: 1, maximized: true }],
            ["queue", function () { return app.project.renderQueue; }, { queueNotify: true }],
            ["group", function () { return app.project.item(1).layer(1).transform; }, { selected: true }],
        ];
        for (var i = 0; i < set.length; i++) for (var k in set[i][2]) write(set[i][0] + "." + k, set[i][1], k, set[i][2][k]);
        if (s.property("ADBE Effect Parade").selected) bad.push("another group");
        c.draft3d = true;
        if (!c.draft3d) bad.push("draft3d");
        p.framesCountType = FramesCountType.FC_START_0; p.displayStartFrame = 0;
        bad
    "#,
        json!({}),
    );
    assert_eq!(r.error, None);
    assert_eq!(r.result, json!([]));
    let said: Vec<&str> = r
        .log
        .iter()
        .map(|l| l.split(": ").next().unwrap())
        .collect();
    assert_eq!(said.len(), 17, "once each: {said:?}");
    assert!(r.log[0].ends_with(
        "BAE has no such setting; the value is only kept for the script to read, the result is the same."
    ));
    // What would come out different stops it.
    let error = fx.script("app.project.lutInterpolationMethod = 1; 1", json!({}));
    assert!(
        error
            .error
            .is_some_and(|e| e.contains("is not supported by BAE scripting yet"))
    );
}

/// The color engine and its configuration from a script.
#[test]
fn a_script_gives_a_project_to_ocio() {
    let mut fx = Fx::new();
    let r = fx.script(
        r#"var p = app.project, got = [p.colorManagementSystem, p.ocioConfigurationFile];
           p.colorManagementSystem = 1; got.push(p.colorManagementSystem, p.workingSpace);
           p.ocioConfigurationFile = "ACES 1.3 CG v1.0"; got.push(p.ocioConfigurationFile, p.workingSpace);
           p.workingSpace = "ACES/ACEScct"; got.push(p.workingSpace);
           p.colorManagementSystem = 0; got.push(p.colorManagementSystem, p.workingSpace); got"#,
        json!({}),
    );
    assert_eq!(r.error, None);
    let expected = json!([
        0,
        "ACES 1.2",
        1,
        "ACES - ACEScg",
        "ACES 1.3 CG v1.0",
        "ACES - ACEScg",
        "ACES/ACEScct",
        0,
        "None"
    ]);
    assert_eq!(r.result, expected);
}

/// Interpret Footage from a script: an assumed frame rate (0 gives the file's
/// back), alpha and pixel aspect ratio.
/// `inPoint` and `outPoint` past a layer's source, as AE 26.2.1 reads them back.
#[test]
fn out_points_stop_at_the_source() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("C", 64, 64, 1, 10, 24), l = c.layers.add(app.project.items.addComp("in", 64, 64, 1, 2, 24));
        var s = c.layers.addSolid([1, 0, 0], "s", 10, 10, 1, 2), r = [];
        l.outPoint = 5; r.push(l.outPoint); l.outPoint = 1.5; r.push(l.outPoint); l.startTime = 1; l.outPoint = 9; r.push(l.outPoint);
        l.inPoint = 0; r.push(l.inPoint); s.outPoint = 9; r.push(s.outPoint); l.timeRemapEnabled = true; l.outPoint = 6; r.push(l.outPoint);
        r
    "#,
    );
    assert_eq!(out, json!([2.0, 1.5, 3.0, 1.0, 9.0, 6.0]));
}

/// Setting `inPoint` moves the out point along, by AE 26.2.1's own reckoning.
#[test]
fn an_in_point_takes_the_out_point_along() {
    // Start, stretch, in and out; the new in point; what AE reads then.
    let rows = [
        ([0.0, 100.0, 1.0, 4.0], 2.0, [2.0, 5.0]),
        ([1.0, 100.0, 1.0, 4.0], 2.0, [2.0, 6.0]),
        ([2.0, 100.0, 3.0, 5.0], 1.0, [1.0, 5.0]),
        ([-1.0, 100.0, 0.0, 3.0], 1.0, [1.0, 3.0]),
        ([-1.0, 100.0, 0.0, 3.0], -2.0, [-2.0, 0.0]),
        ([0.0, 200.0, 1.0, 4.0], 2.0, [2.0, 7.0]),
        ([1.0, 200.0, 1.0, 5.0], 2.0, [2.0, 9.0]),
        ([3.0, 200.0, 4.0, 8.0], 5.0, [5.0, 17.0]),
        ([0.0, 50.0, 1.0, 4.0], 2.0, [2.0, 4.0]),
        ([2.0, 50.0, 3.0, 5.0], 4.0, [4.0, 6.0]),
        ([0.5, 100.0, 1.0, 4.0], 1.3, [1.3, 4.8]),
    ];
    let mut fx = Fx::new();
    for (was, to, want) in rows {
        let out = fx.ok(&format!(
            r#"
            var c = app.project.items.addComp("C", 64, 64, 1, 20, 24), l = c.layers.addSolid([1, 0, 0], "s", 10, 10, 1, 3), w = {was:?};
            l.stretch = w[1]; l.startTime = w[0]; l.inPoint = w[2]; l.outPoint = w[3];
            l.inPoint = {to}; [l.startTime, l.inPoint, l.outPoint]
        "#
        ));
        for (got, want) in [out[1].clone(), out[2].clone()].iter().zip(want) {
            let got = got.as_f64().unwrap();
            assert!(
                (got - want).abs() < 1e-6,
                "{was:?} to {to}: {out}, not {want}"
            );
        }
    }
    // A pre-comp: no further than it lasts.
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("C", 64, 64, 1, 10, 24), l = c.layers.add(app.project.items.addComp("in", 64, 64, 1, 2, 24)), r = [];
        l.inPoint = 0.5; r.push([l.inPoint, l.outPoint]); l.outPoint = 1.5; l.inPoint = 1; r.push([l.inPoint, l.outPoint]);
        r
    "#,
    );
    assert_eq!(out, json!([[0.5, 2.0], [1.0, 2.0]]));
}

/// Values past a property's limits, as AE 26.2.1 takes them: one number is
/// refused with AE's words and nothing changes, those of a list are brought back
/// to the limit, and a refused `setValueAtTime` leaves the key AE has set by then.
#[test]
fn values_past_a_propertys_limits_are_refused() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 4, 25), s = c.layers.addSolid([1, 0, 0], "s", 100, 100, 1);
        var op = s.opacity, mask = s.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        var blur = s.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2").property(1);
        var feather = mask.property("ADBE Mask Feather");
        var items = c.layers.addShape().property("ADBE Root Vectors Group").addProperty("ADBE Vector Group").property("ADBE Vectors Group");
        var box = items.addProperty("ADBE Vector Shape - Rect"), points = items.addProperty("ADBE Vector Shape - Star").property("ADBE Vector Star Points");
        function keys(p) { var r = []; for (var i = 1; i <= p.numKeys; i++) r.push(p.keyTime(i) + "=" + p.keyValue(i)); return r.join(" "); }
        function said(p, f) {
            try { f(); return p.numKeys ? keys(p) : p.value; }
            catch (e) { return [e.message.replace("After Effects error: Unable to call ", ""), e.number, p.numKeys ? keys(p) : p.value]; }
        }
        function at(p) {
            var r = [];
            for (var i = 1; i < arguments.length; i++) { var v = arguments[i]; r.push(said(p, function () { p.setValue(v); })); }
            return r;
        }
        var r = { opacity: at(op, 0, 100, 40, 101, -5, 123.456, -0.001, 1e30, "60", "x", [70], [50, 60], true, NaN, undefined),
            // 32 bits: this is 100.
            nearly: at(op, 100.0000001),
            blur: at(blur, 1000, 1000.01, -1), feather: at(feather, [-5, 40000], [3, 4]),
            points: at(points, 3, 2.5), round: at(box.property("ADBE Vector Rect Roundness"), 5, -1), size: at(box.property("ADBE Vector Rect Size"), [-3, 9]),
            free: at(s.rotation, 1e6, -1e6) };
        op.setValue(50);
        r.time = [said(op, function () { op.setValueAtTime(1, 150); }), said(op, function () { op.setValueAtTime(1, 20); }),
            said(op, function () { op.setValuesAtTimes([2, 2.5, 3], [60, 150, 70]); }), said(op, function () { op.setValuesAtTimes([2, 3], [60]); }),
            said(op, function () { op.setValueAtKey(1, 101); }), said(op, function () { op.setValueAtKey(9, 10); }),
            said(op, function () { op.setValueAtKey(2, 80); }), said(op, function () { op.setValue(1000); }), said(op, function () { op.setValue(10); })];
        r
    "#,
    );
    let no = |call: &str, n: i32, why: &str, now: Json| {
        json!([
            format!("“{call}” because of parameter {n}. {why}"),
            1.0,
            now
        ])
    };
    let set = |why: &str, now: f64| no("setValue", 1, why, json!(now));
    assert_eq!(
        out["opacity"],
        json!([
            0.0,
            100.0,
            40.0,
            set("Value 101 out of range 0 to 100.", 40.0),
            set("Value -5 out of range 0 to 100.", 40.0),
            set("Value 123.46 out of range 0 to 100.", 40.0),
            set("Value -0 out of range 0 to 100.", 40.0),
            set("Value 1.000000e+30 out of range 0 to 100.", 40.0),
            60.0,
            set("x is not a number.", 60.0),
            70.0,
            set("Array is not a number.", 70.0),
            1.0,
            set("NaN is not a number.", 1.0),
            set("Value is undefined.", 1.0),
        ])
    );
    assert_eq!(out["nearly"], json!([100.0]));
    assert_eq!(
        out["blur"],
        json!([
            1000.0,
            set("Value 1000.01 out of range 0 to 1000.", 1000.0),
            set("Value -1 out of range 0 to 1000.", 1000.0),
        ])
    );
    assert_eq!(out["feather"], json!([[0.0, 32000.0], [3.0, 4.0]]));
    assert_eq!(
        out["points"],
        json!([3.0, set("The range has no values.", 3.0)])
    );
    assert_eq!(
        out["round"],
        json!([5.0, set("Value -1 is less-than-0.", 5.0)])
    );
    assert_eq!(out["size"], json!([[0.0, 9.0]]));
    assert_eq!(out["free"], json!([1e6, -1e6]));
    let keyed = "After Effects error: Can not call setValue() on a property with keyframes. \
                 Use setValueAtTime() or setValueAtKey() instead.";
    let time = out["time"].as_array().unwrap();
    assert_eq!(
        time[..7],
        [
            no(
                "setValueAtTime",
                2,
                "Value 150 out of range 0 to 100.",
                json!("1=50")
            ),
            json!("1=20"),
            no(
                "setValuesAtTimes",
                2,
                "Value 150 out of range 0 to 100.",
                json!("1=20 2=60")
            ),
            no(
                "setValuesAtTimes",
                2,
                "Value array does not have 2 elements.",
                json!("1=20 2=60")
            ),
            no(
                "setValueAtKey",
                2,
                "Value 101 out of range 0 to 100.",
                json!("1=20 2=60")
            ),
            no(
                "setValueAtKey",
                1,
                "Value 9 out of range 1 to 2.",
                json!("1=20 2=60")
            ),
            json!("1=20 2=80"),
        ]
    );
    for refused in &time[7..] {
        assert_eq!(refused[0].as_str(), Some(keyed));
        assert_eq!(refused[2], json!("1=20 2=80"));
    }
}

#[test]
fn footage_is_interpreted_from_scripts() {
    let mut fx = Fx::new();
    fx.ok(
        r#"
        bae.commands.invoke("prim.create", { path: "/clip", prim_type: "Asset" });
        bae.commands.invoke("attr.set", { path: "/clip", attr: "frame_rate", value: { type: "frame_rate", value: { num: 24, den: 1 } } });
        bae.commands.invoke("attr.set", { path: "/clip", attr: "duration", value: { type: "time", value: 2822400000 } });
        bae.commands.invoke("attr.set", { path: "/clip", attr: "alpha_mode", value: { type: "enum", value: "straight" } });
        0
    "#,
    );
    let out = fx.ok(
        r#"
        var item = app.project.item(1), s = item.mainSource, r = [];
        function rates() { return [s.conformFrameRate, s.nativeFrameRate, s.displayFrameRate, item.frameRate]; }
        r.push(rates()); s.conformFrameRate = 12; r.push(rates()); s.conformFrameRate = 0; r.push(rates());
        s.alphaMode = AlphaMode.PREMULTIPLIED; s.premulColor = [1, 0, 0]; s.invertAlpha = true; item.pixelAspect = 2;
        r.push([s.alphaMode === AlphaMode.PREMULTIPLIED, s.premulColor, s.invertAlpha, item.pixelAspect]);
        r.push([s.loop, item.duration]); s.loop = 3; r.push([s.loop, item.duration]);
        try { s.loop = 0; } catch (e) { r.push(/out of range 1 to 9999/.test(e.message)); }
        r
    "#,
    );
    assert_eq!(
        out,
        json!([
            [0.0, 24.0, 24.0, 24.0],
            [12.0, 24.0, 12.0, 12.0],
            [0.0, 24.0, 24.0, 24.0],
            [true, [1.0, 0.0, 0.0], true, 2.0],
            [1.0, 4.0],
            [3.0, 12.0],
            true
        ])
    );
}

/// A mask path read and written back keeps its feather points; a new Shape
/// has none.
#[test]
fn mask_paths_keep_their_feather_points() {
    let out = Fx::new().ok(
        r#"
        var s = app.project.items.addComp("C", 100, 100, 1, 4, 24).layers.addSolid([0, 1, 0], "S", 100, 100, 1);
        var p = s.property("ADBE Mask Parade").addProperty("ADBE Mask Atom").maskPath;
        function square() { var h = new Shape(); h.vertices = [[10, 10], [90, 10], [90, 90], [10, 90]]; return h; }
        function feather() {
            var h = p.value;
            return [h.featherSegLocs, h.featherRelSegLocs, h.featherRadii, h.featherInterps, h.featherTensions, h.featherTypes, h.featherRelCornerAngles];
        }
        var h = square();
        h.featherSegLocs = [0, 2]; h.featherRelSegLocs = [0.25]; h.featherRadii = [10, -5]; h.featherInterps = [0, 1];
        h.featherTensions = [0, 0.5]; h.featherTypes = [0, 1];
        p.setValue(h);
        h = p.value; h.vertices[0] = [5, 5]; p.setValue(h);
        var kept = feather(), moved = p.value.vertices[0], error = "";
        try { h = square(); h.featherSegLocs = [1]; h.featherRadii = [7]; h.featherTypes = [1]; p.setValue(h); } catch (e) { error = e.message; }
        p.setValue(square());
        [kept, moved, error, feather()[0]]
    "#,
    );
    assert_eq!(
        out,
        json!([
            [
                [0.0, 2.0],
                [0.25, 0.5],
                [10.0, -5.0],
                [0.0, 1.0],
                [0.0, 0.5],
                [0.0, 1.0],
                [0.0, 0.0]
            ],
            [5.0, 5.0],
            "featherRadii: 7 is not the radius of an inner feather point",
            []
        ])
    );
}

/// Members of lists (effects, masks, shape items, text animators) are copied,
/// moved, renamed and removed; a property that stays where it is says so.
/// The orders are AE 26.2.1's.
#[test]
fn list_members_are_copied_moved_and_removed() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp("C", 100, 100, 1, 4, 24);
        var s = c.layers.addSolid([1, 0, 0], "S", 100, 100, 1), t = c.layers.addText("Hi"), h = c.layers.addShape();
        function names(g) { var r = []; for (var i = 1; i <= g.numProperties; i++) r.push(g.property(i).name); return r; }
        function no(f) { try { f(); return "taken"; } catch (e) { return e.message.replace("After Effects error: ", ""); } }
        function list(g) {
            var first = g().property(1), copy = first.duplicate(), r = [names(g()), copy.propertyIndex];
            g().property(1).moveTo(g().numProperties); r.push(names(g()));
            r.push(no(function () { g().property(1).moveTo(0); }));
            g().property(1).name = "Renamed"; g().property(1).name = ""; r.push(g().property(1).name);
            g().property(1).remove(); r.push(names(g()));
            return r;
        }
        var fx = function () { return s.property("ADBE Effect Parade"); }, masks = function () { return s.property("ADBE Mask Parade"); };
        var contents = function () { return h.property("ADBE Root Vectors Group"); };
        var animators = function () { return t.property("ADBE Text Properties").property("ADBE Text Animators"); };
        fx().addProperty("ADBE Gaussian Blur 2"); fx().addProperty("ADBE Layer Control");
        masks().addProperty("ADBE Mask Atom"); masks().addProperty("ADBE Mask Atom");
        contents().addProperty("ADBE Vector Group"); contents().addProperty("ADBE Vector Graphic - Fill");
        animators().addProperty("ADBE Text Animator"); animators().property(1).property("ADBE Text Animator Properties").addProperty("ADBE Text Opacity");
        var lists = [list(fx), list(masks), list(contents)], fill = contents().property("Fill 1").duplicate();
        lists.push([names(contents()), fill.name, fill.propertyIndex]);
        var props = animators().property(1).duplicate().property("ADBE Text Animator Properties"), had = names(props);
        props.property(1).remove();
        [lists, [animators().numProperties, had, names(props)],
         [no(function () { s.transform.remove(); }), no(function () { s.opacity.duplicate(); }), no(function () { s.transform.moveTo(1); }),
          no(function () { s.moveTo(1); }), no(function () { s.transform.name = "x"; }), no(function () { s.opacity.enabled = false; }),
          no(function () { masks().property(1).enabled = false; })]]
    "#,
    );
    let fixed = |what: &str| {
        format!(
            "Can not “{what}” with this property, because the parent is not an INDEXED_GROUP (e.g. parentProperty.propertyType != PropertyType.INDEXED_GROUP)."
        )
    };
    let moved = |n: u32| {
        format!(
            "Can not move this property to index 0, because the parent property has only {n} child properties."
        )
    };
    let disabled = "Can not set enabled on this property, because canSetEnabled is false.";
    assert_eq!(
        out,
        json!([
            [
                [
                    ["Gaussian Blur", "Gaussian Blur 2", "Layer Control"],
                    2.0,
                    ["Gaussian Blur 2", "Layer Control", "Gaussian Blur"],
                    moved(3),
                    "Renamed",
                    ["Layer Control", "Gaussian Blur"]
                ],
                [
                    ["Mask 1", "Mask 3", "Mask 2"],
                    2.0,
                    ["Mask 3", "Mask 2", "Mask 1"],
                    moved(3),
                    "Renamed",
                    ["Mask 2", "Mask 1"]
                ],
                [
                    ["Group 2", "Group 1", "Fill 1"],
                    1.0,
                    ["Group 1", "Fill 1", "Group 2"],
                    moved(3),
                    "Renamed",
                    ["Fill 1", "Group 2"]
                ],
                [["Fill 1", "Fill 2", "Group 2"], "Fill 2", 2.0]
            ],
            [2.0, ["Opacity"], []],
            [
                fixed("remove"),
                fixed("duplicate"),
                fixed("moveTo"),
                fixed("moveTo"),
                fixed("set name"),
                disabled,
                disabled
            ]
        ])
    );
}

/// What a property says of itself: its range and unit, whether it was
/// changed, and what kind of member it is (AE 26.2.1).
#[test]
fn properties_know_their_range_and_state() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp("C", 100, 80, 1, 4, 24), s = c.layers.addSolid([1, 0, 0], "S", 100, 80, 1);
        var blur = s.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2"), mask = s.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        function range(p) {
            function end(name) { try { return p[name]; } catch (e) { return e.message.replace("After Effects error: ", ""); } }
            return [p.hasMin, p.hasMax, end("minValue"), end("maxValue"), p.unitsText];
        }
        var ranges = [range(s.opacity), range(s.position), range(mask.maskExpansion), range(blur.property(1))];
        var changed = [s.opacity.isModified, s.position.isModified, s.anchorPoint.isModified, blur.isModified];
        s.opacity.setValue(50); changed.push(s.opacity.isModified); s.opacity.setValue(100); changed.push(s.opacity.isModified);
        s.opacity.setValueAtTime(0, 100); s.rotation.expression = "0"; blur.property(1).setValue(3);
        changed.push(s.opacity.isModified, s.rotation.isModified, s.transform.isModified, blur.isModified, s.property("ADBE Mask Parade").isModified);
        blur.enabled = false;
        [ranges, changed, [blur.isEffect, blur.isMask, mask.isMask, blur.canSetEnabled, mask.canSetEnabled, s.canSetEnabled],
         [blur.active, blur.property(1).active, s.transform.active, s.opacity.elided, s.parentProperty, s.propertyType === PropertyType.NAMED_GROUP]]
    "#,
    );
    assert_eq!(
        out,
        json!([
            [
                [true, true, 0.0, 100.0, "percent"],
                [
                    false,
                    false,
                    "The property has no minimum value.",
                    "The property has no maximum value.",
                    "pixels"
                ],
                [true, true, -32000.0, 32000.0, "pixels"],
                [true, true, 0.0, 1000.0, ""]
            ],
            [
                false, false, false, false, true, false, true, true, true, true, true
            ],
            [true, false, true, true, false, true],
            [false, true, true, false, null, true]
        ])
    );
}

/// A layer with sound has audio levels; in one without they are hidden, as in AE.
#[test]
fn layers_with_sound_have_audio_levels() {
    let mut fx = Fx::new();
    let made = "var c = app.project.items.addComp('C', 100, 80, 1, 4, 24), \
                s = c.layers.addSolid([1, 0, 0], 'S', 100, 80, 1);";
    fx.ok(made);
    let look = "var s = app.project.item(1).layer(1) || app.project.item(2).layer(1);";
    assert_eq!(
        fx.ok(&format!(
            "{look} var p = s.audio.audioLevels, no = 'taken'; try {{ p.setValue([-6, -3]); }} catch (e) {{ no = e.message; }} \
             [s.property('ADBE Audio Group').name, p.value, p.numKeys, no, s.property('Audio Levels')]"
        )),
        json!([
            "Audio",
            [0.0, 0.0],
            0.0,
            "After Effects error: Can not \u{201c}set value\u{201d} with this property, because the property or a parent property is hidden.",
            null
        ])
    );
    let layer = query::comps(&fx.stage)[0].child("layers").unwrap();
    let layer = fx.stage.children(&layer)[0].clone();
    let source = fx.stage.prim(&layer).unwrap().value("source").cloned();
    let sound = bae_model::Op::SetValue {
        path: source.unwrap().as_prim_ref().unwrap().clone(),
        attr: "has_audio".into(),
        value: Some(Value::Bool(true)),
    };
    let author = fx.author.clone();
    fx.stage
        .transact(&author, "sound", |tx| tx.apply(sound))
        .unwrap();
    let set = "var g = s.property('ADBE Audio Group'), p = g.property('ADBE Audio Levels'); \
               p.setValue([-6, -3]); \
               [g.name, p.name, p.value, s.audio.audioLevels.value, s.property('Audio Levels').value]";
    assert_eq!(
        fx.ok(&format!("{look} {set}")),
        json!([
            "Audio",
            "Audio Levels",
            [-6.0, -3.0],
            [-6.0, -3.0],
            [-6.0, -3.0]
        ])
    );
}

/// What is on now: `active` follows the time, the eye and the solo switches,
/// and the top camera there is; a layer splits in two (AE 26.2.1).
#[test]
fn layers_and_comps_know_what_is_active() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp("C", 100, 80, 1, 4, 24), d = app.project.items.addComp("D", 50, 50, 1, 2, 24);
        var s = c.layers.addSolid([1, 0, 0], "S", 100, 80, 1), t = c.layers.addText("Hi"), n = c.layers.addNull(), p = c.layers.add(d);
        function cam() { var a = c.activeCamera; return a && a.name; }
        function no(f) { try { f(); return "taken"; } catch (e) { return e.message.replace("After Effects error: ", ""); } }
        var cams = [cam()], k = c.layers.addCamera("K", [1, 1]); cams.push(cam());
        var k2 = c.layers.addCamera("K2", [1, 1]); cams.push(cam()); k2.enabled = false; cams.push(cam());
        k2.enabled = true; k2.inPoint = 2; c.time = 1; cams.push(cam()); c.time = 3; cams.push(cam());
        k.solo = true; cams.push(cam()); k.solo = false; c.time = 0;
        var active = [s.active, n.active, n.hasVideo, s.time]; s.enabled = false; active.push(s.active, s.opacity.active); s.enabled = true;
        t.solo = true; active.push(s.active, t.active); t.solo = false;
        p.startTime = 1; c.time = 1; active.push(p.active, p.activeAtTime(3), p.activeAtTime(2.9)); c.time = 3; active.push(p.active, p.time);
        var kinds = [s.isNameFromSource, t.isNameFromSource, s.canSetCollapseTransformation, t.canSetCollapseTransformation, p.canSetCollapseTransformation];
        s.name = "Other"; kinds.push(s.isNameSet, s.hasAudio, s.audioActive, c.hasAudio);
        d.layers.add(app.project.items.addComp("E", 9, 9, 1, 1, 24));
        var used = [d.usedIn.length, d.usedIn[0] === c, s.source.usedIn[0] === c, c.usedIn.length];
        var x = c.layers.addSolid([0, 0, 1], "X", 10, 10, 1), y = x.splitLayer(1.5);
        var split = [x.name, x.index, x.outPoint, y.name, y.index, y.inPoint, y.outPoint, x.selected, y.selected, no(function () { y.splitLayer(1.5); })];
        var g = [c.guides.length, c.addGuide(0, 50.5), c.addGuide(1, 30)]; c.setGuide(60, 0); c.removeGuide(1);
        g.push(c.guides, no(function () { c.addGuide(0, "x"); }) !== "taken", no(function () { c.removeGuide(9); }) !== "taken");
        c.frameTime = 36; g.push(c.time, c.frameTime);
        [cams, active, kinds, used, split, g]
    "#,
    );
    assert_eq!(
        out,
        json!([
            [null, "K", "K2", "K", "K", "K2", "K"],
            [
                true, true, true, 0.0, false, true, false, true, true, false, true, false, 3.0
            ],
            [true, false, true, false, true, true, false, false, false],
            [1.0, true, true, 0.0],
            [
                "X",
                2.0,
                1.5,
                "X",
                1.0,
                1.5,
                4.0,
                false,
                true,
                "Unable to call “splitLayer” because of parameter 1. The layer is not active at 1.5. The value should be between 1.5 and 4."
            ],
            [
                0.0,
                0.0,
                1.0,
                [{"orientationType": 0.0, "positionType": 0.0, "position": 60.0}],
                true,
                true,
                1.5,
                36.0
            ]
        ])
    );
}

/// A layer on solo leaves out the others of its kind only, with several kinds on solo as well
/// (AE 26.2.1): pictures, lights and cameras each count for themselves.
#[test]
fn a_solo_leaves_out_its_own_kind_only() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp("C", 100, 80, 1, 4, 24);
        var a = c.layers.addSolid([1, 0, 0], "A", 10, 10, 1), b = c.layers.addSolid([1, 0, 0], "B", 10, 10, 1);
        var l = c.layers.addLight("L", [1, 1]), m = c.layers.addLight("M", [1, 1]), k = c.layers.addCamera("K", [1, 1]);
        function on() { var all = [a, b, l, m, k], s = ""; for (var i = 0; i < 5; i++) s += all[i].active ? all[i].name : "-"; return s; }
        var out = [on()];
        a.solo = true; out.push(on());
        l.solo = true; out.push(on());
        k.solo = true; out.push(on());
        a.solo = false; out.push(on());
        l.solo = false; out.push(on());
        out
    "#,
    );
    assert_eq!(
        out,
        json!(["ABLMK", "A-LMK", "A-L-K", "A-L-K", "ABL-K", "ABLMK"])
    );
}

/// A script edits a locked layer as in AE 26.2.1: its properties, effects,
/// masks, text, shapes, markers and some switches; its name, time, parent,
/// place and the others are refused. An assistant's script finds it locked.
#[test]
fn scripts_edit_locked_layers_as_ae_does() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var c = app.project.items.addComp("C", 100, 80, 1, 4, 24), d = app.project.items.addComp("D", 50, 50, 1, 2, 24);
        var b = c.layers.addSolid([0, 1, 0], "B", 100, 80, 1), s = c.layers.addSolid([1, 0, 0], "S", 100, 80, 1), t = c.layers.addText("Hi"), h = c.layers.addShape(), p = c.layers.add(d);
        s.locked = t.locked = h.locked = p.locked = true;
        function no(f) { try { f(); return "taken"; } catch (e) { return e.message.replace("After Effects error: ", ""); } }
        s.opacity.setValue(50); s.opacity.setValueAtTime(0, 10); s.opacity.setValueAtTime(1, 20); s.opacity.removeKey(1); s.rotation.expression = "5";
        var fxs = s.property("ADBE Effect Parade"); fxs.addProperty("ADBE Gaussian Blur 2"); fxs.property(1).property(1).setValue(3); fxs.property(1).duplicate(); fxs.property(2).enabled = false; fxs.property(1).remove();
        s.property("ADBE Mask Parade").addProperty("ADBE Mask Atom").maskMode = MaskMode.SUBTRACT;
        t.sourceText.setValue("New"); t.property("ADBE Text Properties").property("ADBE Text Animators").addProperty("ADBE Text Animator");
        h.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group");
        s.marker.setValueAtTime(2, new MarkerValue("m")); s.setTrackMatte(b, TrackMatteType.ALPHA); s.removeTrackMatte(); p.replaceSource(b.source, false); p.replaceSource(d, false);
        s.enabled = false; s.enabled = true; s.motionBlur = true; s.shy = true; s.quality = LayerQuality.DRAFT; s.label = 3; s.autoOrient = AutoOrientType.ALONG_PATH; s.selected = true;
        b.parent = t; var parent = b.parent === t; b.parent = null;
        var done = [s.opacity.numKeys, s.rotation.value, fxs.numProperties, s.property("ADBE Mask Parade").numProperties, t.sourceText.value.text,
            h.property("ADBE Root Vectors Group").numProperties, s.marker.numKeys, p.source.name, s.motionBlur, s.label, parent, s.locked];
        var set = { name: "x", comment: "x", startTime: 1, inPoint: 1, outPoint: 2, stretch: 50, parent: b, threeDLayer: true, adjustmentLayer: true, guideLayer: true,
            blendingMode: BlendingMode.ADD, preserveTransparency: true, effectsActive: false, collapseTransformation: true, trackMatteType: TrackMatteType.LUMA }, refused = 0;
        for (var k in set) if (no(function () { s[k] = set[k]; }).indexOf("Unable to set property \u201c" + k + "\u201d on layer \u201cS\u201d, because the layer is locked") === 0) refused++;
        var calls = [function () { s.remove(); }, function () { s.moveToEnd(); }, function () { s.moveBefore(b); }, function () { s.setParentWithJump(b); }], called = 0;
        for (var i = 0; i < calls.length; i++) if (no(calls[i]).indexOf("Unable to call method") === 0) called++;
        var copy = s.duplicate(), part = p.splitLayer(1); b.moveToBeginning();
        [done, refused, called, no(function () { p.timeRemapEnabled = true; }), [copy.locked, copy.name, part.locked, p.outPoint, b.index],
         no(function () { bae.commands.invoke("layer.set_attr", { layers: [s.primPath], attr: "blend_mode", value: { type: "enum", value: "add" } }); }).indexOf("is locked") > 0]
    "#,
    );
    assert_eq!(
        out,
        json!([
            [
                1.0, 5.0, 1.0, 1.0, "New", 1.0, 1.0, "D", true, 3.0, true, true
            ],
            15.0,
            4.0,
            "Unable to set property “timeRemapEnabled” on layer “D”, because the layer is locked.",
            [true, "S", true, 1.0, 1.0],
            true
        ])
    );
    fx.author = AuthorId::new("agent:helper").unwrap();
    let r = fx.script(
        "app.project.item(1).layer('S').opacity.setValueAtTime(3, 5); 1",
        json!({}),
    );
    assert!(r.error.is_some_and(|e| e.contains("is locked")));
}

/// The eye of a shape group or item, a text animator and a selector: off and
/// on again (AE 26.2.1), but a mask and a property have none.
#[test]
fn scripts_turn_shape_items_and_animators_off() {
    let out = Fx::new().ok(
        r#"
        var c = app.project.items.addComp("C", 100, 80, 1, 4, 24), h = c.layers.addShape(), t = c.layers.addText("Hi");
        var root = h.property("ADBE Root Vectors Group"), g = root.addProperty("ADBE Vector Group"), f = g.property("ADBE Vectors Group").addProperty("ADBE Vector Graphic - Fill");
        var a = t.property("ADBE Text Properties").property("ADBE Text Animators").addProperty("ADBE Text Animator"), s = a.property("ADBE Text Selectors").addProperty("ADBE Text Selector");
        var r = [], all = [g, f, a, s];
        for (var i = 0; i < all.length; i++) {
            var was = [all[i].enabled, all[i].canSetEnabled]; all[i].enabled = false; was.push(all[i].enabled, all[i].active); all[i].enabled = true; was.push(all[i].enabled); r.push(was);
        }
        f.enabled = false; [r, root.property(1).property("ADBE Vectors Group").property(1).enabled, root.canSetEnabled, a.property("ADBE Text Animator Properties").canSetEnabled]
    "#,
    );
    let each = json!([true, true, false, false, true]);
    assert_eq!(out, json!([[each, each, each, each], false, false, false]));
}

/// The installed fonts and the project's (AE 26.2.1): by their exact names,
/// one that is not installed as a substitute, and one for another in every
/// text and key.
#[test]
fn scripts_read_and_replace_fonts() {
    let out = Fx::new().ok(
        r#"
        var p = app.project, c = p.items.addComp("C", 100, 100, 1, 4, 24), t = c.layers.addText("Hi"), u = c.layers.addText("Ho");
        var all = app.fonts.allFonts, any = all[0][0], other = all[all.length - 1][0];
        function same(list, f) { return list.length === 1 && list[0] === f; }
        var found = [same(app.fonts.getFontsByPostScriptName(any.postScriptName), any),
            app.fonts.getFontsByFamilyNameAndStyleName(any.familyName, any.styleName)[0] === any,
            app.fonts.getFontsByPostScriptName("NoSuch-Bold").length, app.fonts.getFontsByFamilyNameAndStyleName("NoSuch", "Bold").length,
            app.fonts.getFontByID(any.fontID) === any, any instanceof Font, any.isSubstitute, any.location.length > 0, any.version.length > 0];
        var d = t.sourceText.value;
        d.fontObject = any;
        var names = [d.font === any.postScriptName, d.fontFamily === any.familyName, d.fontStyle === any.styleName, d.fontLocation === any.location];
        d.font = "NoSuch-Bold"; t.sourceText.setValueAtTime(0, d);
        d.fontObject = any; t.sourceText.setValueAtTime(1, d);
        u.sourceText.setValue(d);
        var missing = app.fonts.missingOrSubstitutedFonts, used = p.usedFonts;
        var m = [missing.length, missing[0].postScriptName, missing[0].familyName, missing[0].styleName, missing[0].isSubstitute];
        var at = []; for (var i = 0; i < used.length; i++) if (used[i].font === any)
            for (var j = 0; j < used[i].usedAt.length; j++) at.push([used[i].usedAt[j].layerID === t.id ? "t" : "u", used[i].usedAt[j].layerTimeD]);
        var done = [p.replaceFont(missing[0], other), t.sourceText.keyValue(1).font === other.postScriptName, t.sourceText.keyValue(2).font === any.postScriptName,
            p.replaceFont(missing[0], other), app.fonts.missingOrSubstitutedFonts.length];
        var wrong; try { p.replaceFont("x", other); } catch (e) { wrong = e.message; }
        [found, names, m, at.sort().join("|"), done, wrong]
    "#,
    );
    assert_eq!(
        out,
        json!([
            [true, true, 0.0, 0.0, true, true, false, true, true],
            [true, true, true, true],
            [1.0, "NoSuch-Bold", "NoSuch", "Bold", true],
            "t,1|u,0",
            [true, true, true, false, 0.0],
            "After Effects error: Unable to call “replaceFont” because of parameter 1. x is not of the correct type."
        ])
    );
}

/// A variable font's named styles, its axes, and a font with them set by hand
/// (AE 26.2.1). Only where the system has Skia (macOS).
#[test]
fn scripts_read_variable_fonts() {
    let out = Fx::new().ok(
        r#"
        function by(name) { return app.fonts.getFontsByPostScriptName(name)[0]; }
        var f = by("Skia-Black"), r = null;
        if (f) {
            var set = by("Skia_2.500wght_1.100wdth"), v = set.designVector;
            r = [f.familyName, f.styleName, f.fullName, f.hasDesignAxes, f.designVectorIsDefault, by("Skia-Regular").designVectorIsDefault,
                f.designAxesData.length, f.designAxesData[1].name, f.designAxesData[1].tag, f.designVector[1], Math.round(f.designVector[0] * 100),
                f.postScriptNameForDesignVector([2.5, 1.1]), f.postScriptNameForDesignVector([1, 1]), set.styleName, Math.round(v[0] * 100), Math.round(v[1] * 100),
                app.fonts.getFontsByFamilyNameAndStyleName("Skia", "Black Condensed")[0].postScriptName, f.hasSameDict(set), f.otherFontsWithSameDict.length];
        }
        r
    "#,
    );
    if out.is_null() {
        return;
    }
    assert_eq!(
        out,
        json!([
            "Skia",
            "Black",
            "Skia",
            true,
            false,
            true,
            2.0,
            "Width",
            "wdth",
            1.0,
            320.0,
            "Skia_2.500wght_1.100wdth",
            "Skia-Regular",
            "2.500wght_1.100wdth",
            250.0,
            110.0,
            "Skia-BlackCondensed",
            true,
            9.0
        ])
    );
}

/// Essential Graphics from a script (AE 26.2.1): what can be published, the
/// list, and another value and other media in one layer.
#[test]
fn scripts_publish_essential_properties() {
    let mut fx = Fx::new();
    let out = fx.ok(
        r#"
        var p = app.project, inner = p.items.addComp("In", 50, 50, 1, 2, 24), pic = p.items.addComp("Pic", 50, 50, 1, 2, 24), other = p.items.addComp("Other", 80, 80, 1, 2, 24);
        var s = inner.layers.addSolid([0, 1, 0], "S", 50, 50, 1), t = inner.layers.addText("Hi"), v = inner.layers.add(pic), out = p.items.addComp("Out", 100, 100, 1, 4, 24), l = out.layers.add(inner);
        s.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        var can = [s.opacity, t.sourceText, v, s, s.transform, s.mask(1).maskPath, l.opacity];
        for (var i = 0; i < can.length; i++) can[i] = can[i].canAddToMotionGraphicsTemplate(inner);
        var empty = [inner.motionGraphicsTemplateName, inner.motionGraphicsTemplateControllerCount, l.essentialProperty.numProperties];
        var add = [s.opacity.addToMotionGraphicsTemplate(inner), s.opacity.addToMotionGraphicsTemplate(inner), s.opacity.canAddToMotionGraphicsTemplate(inner),
            t.sourceText.addToMotionGraphicsTemplateAs(inner, "Title"), v.addToMotionGraphicsTemplate(inner)];
        inner.setMotionGraphicsControllerName(2, "Words"); inner.motionGraphicsTemplateName = "T";
        var names = []; for (var i = 0; i <= inner.motionGraphicsTemplateControllerCount + 1; i++) names.push(String(inner.getMotionGraphicsTemplateControllerName(i)));
        var g = l.essentialProperty, rows = []; for (var i = 1; i <= g.numProperties; i++) rows.push([g(i).name, g(i).matchName, g(i).canSetAlternateSource]);
        var from = [g(1).essentialPropertySource.name, g(3).essentialPropertySource.matchName, s.opacity.essentialPropertySource];
        g.property("S Opacity").setValue(30); g.property("ADBE EP Text Document").setValue("New");
        var media = [g(1).alternateSource]; g(1).setAlternateSource(other); media.push(g(1).alternateSource === other); try { g(1).setAlternateSource(null); } catch (e) { media.push(e.message); }
        var no; try { g(3).setAlternateSource(other); } catch (e) { no = e.message; }
        [can, empty, add, names, rows, from, [g(3).value, s.opacity.value, g(2).value.text, t.sourceText.value.text], media, no, inner.motionGraphicsTemplateName, l.property("ADBE Layer Overrides").numProperties]
    "#,
    );
    assert_eq!(
        out,
        json!([
            [true, true, true, false, false, false, false],
            ["Untitled", 0.0, 0.0],
            [true, null, false, true, true],
            ["undefined", "Pic", "Words", "S Opacity", "undefined"],
            [
                ["Pic", "ADBE Layer Source Alternate", true],
                ["Words", "ADBE EP Text Document", false],
                ["S Opacity", "ADBE Opacity", false]
            ],
            ["Pic", "ADBE Opacity", null],
            [30.0, 100.0, "New", "Hi"],
            [
                null,
                true,
                "After Effects error: Unable to call “setAlternateSource” because of parameter 1. null is not of the correct type."
            ],
            "After Effects error: Unable to replace the media of this layer.",
            "T",
            3.0
        ])
    );
}

/// Vertical text, a marker's cue point parameters, and the footage nothing
/// uses (AE 26.2.1).
#[test]
fn scripts_add_columns_and_cue_points_and_clean_up() {
    let out = Fx::new().ok(
        r#"
        var p = app.project, c = p.items.addComp("C", 100, 80, 1, 4, 24), v = c.layers.addVerticalText("Down"), b = c.layers.addVerticalBoxText([40, 20], "Box");
        var d = v.sourceText.value, e = b.sourceText.value;
        var text = [v.name, d.lineOrientation, d.boxText, d.baselineDirection, b.name, e.lineOrientation, e.boxTextSize, e.boxTextPos];
        var m = new MarkerValue("m"), start = [m.eventCuePoint, m.getParameters()];
        m.setParameters({ a: 1, "b c": true, "参数-1": null }); m.eventCuePoint = false;
        c.markerProperty.setValueAtTime(1, m);
        var k = c.markerProperty.keyValue(1), first = [k.getParameters(), k.eventCuePoint, k.comment];
        k.setParameters({ z: "9" }); c.markerProperty.setValueAtKey(1, k);
        var second = c.markerProperty.keyValue(1).getParameters(), given = new MarkerValue("m", "", "", "", "", { q: 5 }).getParameters().q;
        var s1 = c.layers.addSolid([1, 0, 0], "S", 10, 10, 1), s2 = c.layers.addSolid([1, 0, 0], "S", 10, 10, 1), s3 = c.layers.addSolid([0, 0, 1], "T", 10, 10, 1);
        p.items.addComp("Unused", 10, 10, 1, 1, 24);
        s3.remove();
        var gone = [p.consolidateFootage(), p.removeUnusedFootage(), p.reduceProject([c]), s1.source === s2.source];
        [text, start, first, second, gone, p.dirty, p.listColorProfiles().length > 3, app.availableGPUAccelTypes.length, given]
    "#,
    );
    assert_eq!(
        out,
        json!([
            [
                "Down",
                13213.0,
                false,
                11613.0,
                "Box",
                13213.0,
                [40.0, 20.0],
                [-20.0, -10.0]
            ],
            [true, {}],
            [{ "a": "1", "b c": "true", "参数-1": "null" }, false, "m"],
            { "z": "9" },
            [1.0, 1.0, 1.0, true],
            true,
            true,
            2.0,
            "5"
        ])
    );
}

/// What is wrong with an expression, names put right in all that are broken,
/// and what a layer and footage refuse (AE 26.2.1).
#[test]
fn scripts_find_and_fix_broken_expressions() {
    let out = Fx::new().ok(
        r#"
        var p = app.project, c = p.items.addComp("C", 100, 100, 1, 4, 24), s = c.layers.addSolid([1, 0, 0], "S", 10, 10, 1), t = c.layers.addText("Hi");
        function no(f) { try { f(); return "taken"; } catch (e) { return e.message.replace("After Effects error: ", ""); } }
        var start = [s.opacity.expressionError, (s.opacity.expression = "50", s.opacity.expressionError)];
        s.opacity.expression = 'thisComp.layer("Nope").opacity'; s.rotation.expression = "foo + 1"; t.opacity.expression = "thisComp.layer('Nope').opacity * 1";
        var broken = [s.opacity.expressionError.indexOf("Nope") >= 0, s.rotation.expressionError.indexOf("foo") >= 0, t.opacity.expressionError.length > 0];
        p.autoFixExpressions("Nope", "Hi"); p.autoFixExpressions("50", "60");
        t.opacity.expression = "";
        var fixed = [s.opacity.expression, s.opacity.expressionError, s.rotation.expressionError.length > 0, t.opacity.expressionError];
        var menu = [no(function () { s.opacity.valueText; }), no(function () { s.opacity.propertyParameters; }), no(function () { s.opacity.valueText = "One"; })];
        var hold = p.importPlaceholder("P", 64, 48, 25, 3);
        var refuse = [s.canAddProperty("ADBE Mask Atom"), no(function () { s.addProperty("ADBE Mask Atom"); }).indexOf("Can not add a property") === 0,
            no(function () { hold.duration = 5; }), no(function () { hold.duration = 20000; }), no(function () { hold.width = 10; }), no(function () { hold.frameRate = 30; }).indexOf("conformFrameRate") > 0];
        s.source.width = 20;
        [start, broken, fixed, menu, refuse, s.source.width]
    "#,
    );
    let menu = "This property has no menu options.";
    assert_eq!(
        out,
        json!([
            ["", ""],
            [true, true, true],
            ["thisComp.layer(\"Hi\").opacity", "", true, ""],
            [
                menu,
                menu,
                "Unable to set “valueText”. It is a readOnly attribute."
            ],
            [
                false,
                true,
                "Unable to change the duration of item “P”, because it is not a CompItem.",
                "Unable to set “duration”. Value 20000 out of range 0 to 10800.",
                "Unable to change “width” of item “P”, because the item is neither a composition nor a solid.",
                true
            ],
            20.0
        ])
    );
}

/// Where three points put a layer's corners: what After Effects 26.2.1 gives
/// for a solid 200 × 100 (rotations, then the scale).
#[test]
fn a_transform_comes_from_three_points() {
    let report = Fx::new().script(
        r#"var s = app.project.items.addComp("C", 400, 300, 1, 2, 25)
            .layers.addSolid([1, 0, 0], "S", 200, 100, 1), wrong = [], i, k;
        var cases = [
            [[[0,0,0],[60,80,0],[-80,60,0]], [0, 0, 53.1301, 50, 100, 100]],
            [[[0,0,0],[60,0,80],[0,100,0]], [0, -53.1301, 0, 50, 100, 100]],
            [[[0,0,0],[100,0,0],[50,100,0]], [0, 0, 0, 50, 100, 89.4427]],
            [[[0,0,0],[100,0,0],[0,100,50]], [26.5651, 0, 0, 50, 111.8034, 100]],
            [[[5,5,5],[105,55,5],[-45,105,5]], [0, 0, -153.4349, -55.9017, -111.8034, -400]],
            [[[0,0,0],[-100,0,0],[0,100,0]], [-180, 0, -180, 50, 100, 100]],
            [[[0,0,0],[100,0,0],[200,0,0]], [0, 0, 0, 50, 0, 0]],
            [[[1,2,3],[31,42,53],[71,-18,13]], [-136.7357, 16.6912, -63.7093, 35.3553, 68.9348, 143.0449]]
        ];
        for (i = 0; i < cases.length; i++) {
            var p = cases[i][0], t = s.calculateTransformFromPoints(p[0], p[1], p[2]);
            var got = [t.xRotation, t.yRotation, t.zRotation].concat(t.scale);
            for (k = 0; k < 6; k++) if (Math.abs(got[k] - cases[i][1][k]) > 1e-3) wrong.push(i + ": " + got.join(", "));
            if (t.position.join() !== p[0].join() || t.anchorPoint.join() !== "0,0,0") wrong.push(i + " position");
        }
        function refused(f) { try { f(); return ""; } catch (e) { return e.message; } }
        if (refused(function () { s.calculateTransformFromPoints(); }).indexOf("requires 3 parameters") < 0) wrong.push("none");
        if (refused(function () { s.calculateTransformFromPoints([0, 0], [1, 0], [0, 1]); }).indexOf("3 elements") < 0) wrong.push("2-D");
        if (refused(function () { s.calculateTransformFromPoints([0, 0, 0], [0, 0, 0], [0, 0, 0]); }).indexOf("zero vector") < 0) wrong.push("zero");
        wrong.join("; ")"#,
        json!({}),
    );
    assert_eq!(report.error, None);
    assert_eq!(report.result, json!(""));
}

/// A script that sets a keyframe on each of 400 frames, at once or one by one: the project has
/// each about once, not all of them again for every one. And it is one step to undo.
#[test]
fn a_keyframe_on_every_frame_is_written_once() {
    const START: &str = "var c = app.project.items.addComp('C', 1920, 1080, 1, 20, 30);
        var l = c.layers.addShape();
        var v = l.property('Contents').addProperty('ADBE Vector Group').property('Contents');
        var s = v.addProperty('ADBE Vector Shape - Group');
        c.layers.addText('0');";
    const EACH: &str = "var c = app.project.item(1), l = c.layer(2), t = c.layer(1);
        var P = l.property('Contents').property(1).property('Contents').property(1);
        var T = l.property('Transform');
        function shape(f) {
          var V = [];
          for (var k = 0; k < 60; k++) {
            var a = k / 30 * Math.PI;
            V.push([(200 + f) * Math.cos(a), 200 * Math.sin(a)]);
          }
          var s = new Shape();
          s.vertices = V;
          s.closed = true;
          return s;
        }
        var of = {
          path: [P.property('Path'), shape],
          position: [T.property('Position'), function (f) { return [f * 3, 100 + f]; }],
          opacity: [T.property('Opacity'), function (f) { return f % 100; }],
          text: [t.property('Source Text'), function (f) { return new TextDocument('frame ' + f); }],
        }[WHAT];
        var times = [], values = [];
        for (var f = 0; f < 400; f++) { times.push(f / 30); values.push(of[1](f)); }
        if (ONCE) of[0].setValuesAtTimes(times, values);
        else for (var f = 0; f < 400; f++) of[0].setValueAtTime(times[f], values[f]);
        of[0].numKeys;";
    let mut sizes = Vec::new();
    for what in ["path", "position", "opacity", "text"] {
        for once in [true, false] {
            let mut fx = Fx::new();
            fx.ok(START);
            let trees = |fx: &Fx| {
                let ids = fx.stage.layer_stack().to_vec();
                let layers = ids.iter().filter_map(|id| fx.stage.sublayer(id));
                layers.map(|l| l.to_trees()).collect::<Vec<_>>()
            };
            let size = |fx: &Fx| {
                let ids = fx.stage.layer_stack().to_vec();
                let layers = ids.iter().filter_map(|id| fx.stage.sublayer(id));
                layers
                    .map(|l| l.export_snapshot().unwrap().len())
                    .sum::<usize>()
            };
            let (before, was) = (trees(&fx), size(&fx));
            let start = std::time::Instant::now();
            let source = EACH
                .replace("WHAT", &format!("'{what}'"))
                .replace("ONCE", if once { "true" } else { "false" });
            assert_eq!(fx.ok(&source), json!(400.0), "{what}, {once}");
            let took = start.elapsed();
            let more = size(&fx) - was;
            eprintln!("{what}, {once}: {more} bytes more, {took:.1?}");
            sizes.push((what, once, more));
            let after = trees(&fx);
            fx.stage.undo(&fx.author).unwrap();
            assert!(trees(&fx) == before, "{what}, {once}: undone");
            fx.stage.redo(&fx.author).unwrap();
            assert!(trees(&fx) == after, "{what}, {once}: done again");
        }
    }
    assert!(
        sizes.iter().all(|(.., more)| *more < 2_000_000),
        "{sizes:?}"
    );
}

/// Every kind of layer has the groups AE 26.2.1 counts in it, in AE's order and of AE's types,
/// whatever it shows of them (#2246).
#[test]
fn a_layer_has_the_groups_of_after_effects() {
    let mut fx = Fx::new();
    let made = fx.ok(
        r#"var c = app.project.items.addComp("C", 640, 360, 1, 4, 25), sub = app.project.items.addComp("S", 100, 80, 1, 2, 25);
        var flat = c.layers.addSolid([1, 0, 0], "flat", 100, 80, 1), deep = c.layers.addSolid([1, 0, 0], "deep", 100, 80, 1);
        deep.threeDLayer = true;
        var adjust = c.layers.addSolid([1, 1, 1], "adjust", 640, 360, 1); adjust.adjustmentLayer = true;
        var remapped = c.layers.add(sub); remapped.timeRemapEnabled = true;
        var layers = { flat: flat, deep: deep, adjust: adjust, empty: c.layers.addNull(1), comp: c.layers.add(sub), remapped: remapped,
            text: c.layers.addText("T"), shape: c.layers.addShape(), camera: c.layers.addCamera("cam", [0, 0]), light: c.layers.addLight("light", [0, 0]) };
        var kinds = {}; kinds[PropertyType.PROPERTY] = "p"; kinds[PropertyType.NAMED_GROUP] = "n"; kinds[PropertyType.INDEXED_GROUP] = "i";
        var out = {};
        for (var k in layers) {
            var l = layers[k], names = [];
            for (var i = 1; i <= l.numProperties; i++) {
                var q = l.property(i), same = l.property(q.matchName);
                names.push(q.matchName.replace("ADBE ", "") + " " + kinds[q.propertyType] + (q.propertyType === PropertyType.PROPERTY ? "" : q.numProperties) +
                    (q.propertyIndex === i && same.propertyIndex === i && q.propertyDepth === 1 ? "" : " misplaced"));
            }
            out[k] = names.join(", ");
        }
        out"#,
    );
    let file = "Marker p, Time Remapping p, MTrackers i0, Mask Parade i0, Effect Parade i0, Transform Group n12, \
                Layer Styles n11, Plane Options Group n2, Extrsn Options Group n5, Material Options Group n17, \
                Audio Group n1, Data Group i0, Layer Overrides i0, Layer Sets i0, Source Options Group n1";
    for kind in ["flat", "deep", "adjust", "empty", "comp", "remapped"] {
        assert_eq!(made[kind], file, "{kind}");
    }
    for (kind, own) in [
        ("text", "Text Properties n4"),
        ("shape", "Root Vectors Group i0"),
    ] {
        let drawn = format!(
            "Marker p, {own}, Mask Parade i0, Effect Parade i0, Transform Group n12, Layer Styles n11, \
             Extrsn Options Group n5, Material Options Group n17, Audio Group n1, Layer Sets i0"
        );
        assert_eq!(made[kind], drawn, "{kind}");
    }
    assert_eq!(
        made["camera"],
        "Marker p, Transform Group n12, Camera Options Group n13"
    );
    assert_eq!(
        made["light"],
        "Marker p, Transform Group n12, Light Options Group n14"
    );
}

/// Geometry Options of text and shapes are BAE's extrusion; other layers keep the two of AE's
/// Cinema 4D renderer, and refuse the hidden ones (#2246).
#[test]
fn scripts_reach_the_geometry_options() {
    let mut fx = Fx::new();
    let read = fx.ok(
        r#"var c = app.project.items.addComp("C", 640, 360, 1, 4, 25);
        var t = c.layers.addText("T"), h = c.layers.addShape(), s = c.layers.addSolid([1, 0, 0], "S", 100, 80, 1);
        t.threeDLayer = h.threeDLayer = s.threeDLayer = true;
        function no(f) { try { f(); return "taken"; } catch (e) { return e.message.replace("After Effects error: ", ""); } }
        var g = t.property("ADBE Extrsn Options Group"), depth = g.property("ADBE Extrsn Depth"), was = [depth.value, depth.isModified, depth.minValue, depth.maxValue];
        depth.setValue(40); g.property("ADBE Bevel Styles").setValue(3); g.property("Bevel Depth").expression = "1 + 2";
        h.geometryOption.extrusionDepth.setValueAtTime(0, 0); h.geometryOption.extrusionDepth.setValueAtTime(1, 50);
        var p = s.property("ADBE Plane Options Group"), bent = [p.property(1).value, p.property(2).value, p.property(1).isModified];
        p.property("ADBE Plane Curvature").setValue(30); s.geometryOption.segments.setValue(12);
        var solid = s.property("ADBE Extrsn Options Group").property("ADBE Extrsn Depth");
        [was, [t.geometryOption.extrusionDepth.value, t.geometryOption.bevelStyle.value, t.geometryOption.bevelDepth.value, depth.isModified],
         [h.geometryOption.extrusionDepth.numKeys, h.geometryOption.extrusionDepth.valueAtTime(1, false)],
         bent, [p.property(1).value, p.property(2).value, p.property(1).isModified, p.property(1).maxValue],
         [solid.value, solid.numKeys, solid.canSetExpression], no(function () { solid.setValue(3); }),
         no(function () { t.geometryOption.bevelStyle.setValueAtTime(0, 2); }), no(function () { depth.setValue(-1); }),
         s.property("Geometry Options").matchName, t.property("Geometry Options").matchName]"#,
    );
    assert_eq!(
        read,
        norm(json!([
            [0.0, false, 0.0, 10000.0],
            [40.0, 3, 3.0, true],
            [2, 50.0],
            [0, 4, false],
            [30.0, 12.0, true, 100],
            [0, 0, false],
            "Can not \u{201c}set value\u{201d} with this property, because the property or a parent property is hidden.",
            "Can not perform any keyframe operations on this property, because canVaryOverTime is false.",
            "Unable to call \u{201c}setValue\u{201d} because of parameter 1. Value -1 out of range 0 to 10000.",
            "ADBE Plane Options Group",
            "ADBE Extrsn Options Group"
        ]))
    );
}

/// It reads the file of footage the project has, and names none: a script may.
/// (AE's scripts do it with the menu command, which needs the window.)
#[test]
fn a_script_makes_shapes_of_an_illustrator_file() {
    let mut fx = Fx::new();
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../bae-interop-ai/tests/data/illustrator/structure.ai"
    );
    fx.ok(r#"app.project.items.addComp("Board", 300, 200, 1, 5, 30); 1"#);
    let comp = query::comps(&fx.stage)[0].clone();
    let text = |value: &str| json!({"type": "enum", "value": value});
    let size = |value: i64| json!({"type": "int", "value": value});
    let attrs = json!({"kind": text("vector"), "width": size(300), "height": size(200)});
    let import = json!({"comp": comp, "files": [{"path": file, "attrs": attrs}]});
    fx.reg
        .execute(&mut fx.stage, &fx.author, "item.import", import)
        .unwrap();
    let made = fx.ok(
        r#"
        var comp, items = app.project.items;
        for (var i = 1; i <= items.length; i++) if (items[i] instanceof CompItem) comp = items[i];
        var art = comp.layer(1);
        var made = bae.commands.invoke("layer.create_shapes_from_vector", { layers: [art.primPath] });
        var shape = comp.layer(1);
        [comp.numLayers, made.layers[0] == shape.primPath, art.enabled,
         shape.property("ADBE Root Vectors Group").numProperties > 1];
        "#,
    );
    assert_eq!(made, json!([2.0, true, false, true]));
}

/// The Tracker panel's trackers are in the layer's Motion Trackers group (#2246).
#[test]
fn scripts_read_motion_trackers() {
    let mut fx = Fx::new();
    let read = fx.ok(
        r#"var c = app.project.items.addComp("C", 640, 360, 1, 4, 25), s = c.layers.addSolid([1, 0, 0], "S", 100, 80, 1);
        var none = s.motionTracker.numProperties;
        bae.commands.invoke("tracker.create", { layer: s.primPath, center: [30, 20] });
        var all = s.property("ADBE MTrackers"), one = all.property(1), point = one.property(1), at = point.property("ADBE MTracker Pt Attach Pt");
        at.setValueAtTime(0, [1, 2]); at.setValueAtTime(1, [3, 4]); one.name = "Mine";
        [none, all.numProperties, all.property("Mine").matchName, one.numProperties, point.matchName, point.numProperties, point.featureCenter.value,
         at.numKeys, at.valueAtTime(1, false), one.propertyIndex, point.propertyDepth]"#,
    );
    assert_eq!(
        read,
        norm(json!([
            0,
            1,
            "ADBE MTracker",
            1,
            "ADBE MTracker Pt",
            7,
            [30.0, 20.0],
            2,
            [3.0, 4.0],
            1,
            3
        ]))
    );
}

/// Sound turned into keyframes, tracked points: scripts set one for every frame. Each
/// used to copy and write all of them, and the script was stopped after 30 seconds (AE:
/// 0.2 s). One undo step takes them all back.
#[test]
fn thousands_of_keyframes_are_set_in_one_go() {
    let mut fx = Fx::new();
    fx.ok(
        "var c = app.project.items.addComp('C', 100, 100, 1, 200, 60);
        c.layers.addSolid([1, 1, 1], 'S', 10, 10, 1).rotation.setValueAtTime(0, 7); 1",
    );
    let out = fx.ok(
        "var s = app.project.item(1).layer(1), ts = [], vs = [], ps = [];
        for (var i = 0; i < 10800; i++) { ts.push(i / 60); vs.push(i % 90); ps.push([i % 90, i % 70]); }
        s.rotation.setValuesAtTimes(ts, vs);
        s.position.setValuesAtTimes(ts, ps);
        for (var i = 0; i < 3000; i++) s.opacity.setValueAtTime(ts[i], vs[i]);
        var last; for (var i = 0; i < 3000; i++) last = s.scale.addKey(ts[i]);
        [s.rotation.numKeys, s.position.numKeys, s.opacity.numKeys, s.scale.numKeys, last,
            s.rotation.keyValue(10800), s.position.keyValue(100)[1], s.opacity.keyValue(95), s.scale.addKey(1)]",
    );
    assert_eq!(
        out,
        json!([
            10800.0, 10800.0, 3000.0, 3000.0, 3000.0, 89.0, 29.0, 4.0, 61.0
        ])
    );
    fx.stage.undo(&fx.author).unwrap();
    let comp = fx.comps().pop().unwrap();
    let layer = query::comp_layers(&fx.stage, &comp).remove(0);
    let keys =
        |attr: &str| query::attr_spec(&fx.stage, &layer, attr).map_or(0, |s| s.keyframes.len());
    assert_eq!(keys("transform:rotation"), 1);
    for attr in ["position", "opacity", "scale"] {
        assert_eq!(keys(&format!("transform:{attr}")), 0, "{attr}");
    }
}

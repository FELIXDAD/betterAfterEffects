//! `ae.import` on the exporter's golden files: the real AE 26.2.1 export and
//! the mock project.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_interop_ae::{EntryKind, ImportReport};
use bae_model::effect::{EffectDef, EffectParamDef, ParamKind};
use bae_model::{
    AuthorId, CommandRegistry, FrameRate, Interpolation, PrimPath, Stage, Time, Value,
};

fn golden(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../bridges/ae/examples")
        .join(name)
}

fn param(id: u32, name: &str, kind: ParamKind) -> EffectParamDef {
    EffectParamDef {
        id,
        name: name.into(),
        match_name: None,
        kind,
        default: None,
        flags: Default::default(),
    }
}

/// BAE knows Gaussian Blur (slider, popup, checkbox) and Set Matte (a layer).
fn effects(m: &str) -> Option<EffectDef> {
    let def = |match_name: &str, name: &str, params| EffectDef {
        match_name: match_name.into(),
        name: name.into(),
        category: String::new(),
        plugin: None,
        params,
        thread_safe: true,
        gpu: true,
    };
    let slider = ParamKind::Slider {
        valid_min: 0.0,
        valid_max: 1000.0,
        slider_min: 0.0,
        slider_max: 50.0,
        precision: 1,
        integer: false,
        display: "none".into(),
    };
    match m {
        "ADBE Gaussian Blur 2" => Some(def(
            m,
            "Gaussian Blur",
            vec![
                param(1, "Blurriness", slider),
                param(
                    2,
                    "Blur Dimensions",
                    ParamKind::Popup {
                        options: vec!["a".into(), "b".into(), "c".into()],
                    },
                ),
                param(3, "Repeat Edge Pixels", ParamKind::Checkbox),
            ],
        )),
        "ADBE Set Matte3" => Some(def(
            m,
            "Set Matte",
            vec![param(1, "Take Matte From Layer", ParamKind::Layer)],
        )),
        _ => None,
    }
}

struct Run {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
}

impl Run {
    fn new() -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_interop_ae::register_commands(&mut reg, Arc::new(effects)).unwrap();
        Run {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
        }
    }

    fn import(&mut self, file: &Path) -> ImportReport {
        let out = self
            .reg
            .execute(
                &mut self.stage,
                &self.author,
                "ae.import",
                serde_json::json!({"file": file.to_string_lossy()}),
            )
            .unwrap_or_else(|e| panic!("{}: {e}", file.display()))
            .output;
        serde_json::from_value(out).unwrap()
    }

    fn value(&self, path: &str, attr: &str) -> Option<Value> {
        self.stage
            .prim(&PrimPath::new(path).unwrap())?
            .value(attr)
            .cloned()
    }

    fn keys(&self, path: &str, attr: &str) -> Vec<Time> {
        self.stage
            .prim(&PrimPath::new(path).unwrap())
            .and_then(|v| v.attr(attr).map(|a| a.keyframes.keys().copied().collect()))
            .unwrap_or_default()
    }
}

#[test]
fn real_ae_export_imports_into_one_folder_as_one_step() {
    let mut r = Run::new();
    let report = r.import(&golden("ae26-fixture.bae-interchange.json"));
    // A folder named after the file (the export has no project name), AE's
    // folders inside it, comps and solids in their folders.
    assert_eq!(report.folder.as_str(), "/ae26-fixture");
    let top = "/ae26-fixture";
    assert_eq!(
        r.value(top, "name"),
        Some(Value::String("ae26-fixture".into()))
    );
    let main = format!("{top}/BAE_AE_test/Main_Comp");
    assert!(r.value(&main, "width").is_some(), "{report:#?}");
    assert!(
        r.value(&format!("{top}/Solids/Red_Solid_1"), "kind")
            .is_some()
    );
    assert_eq!(report.comps.len(), 4);
    assert_eq!(report.counts.layers, 9);
    // 29.97 (AE's 2997/100) became true NTSC.
    assert_eq!(
        r.value(&main, "frame_rate"),
        Some(Value::FrameRate(FrameRate::FPS_29_97))
    );
    // Transform attributes have BAE names; AE frame 60 is BAE frame 60.
    let box_layer = format!("{main}/layers/Box");
    let keys = r.keys(&box_layer, "transform:position");
    assert_eq!(keys.len(), 3);
    assert_eq!(keys[2], FrameRate::FPS_29_97.frame_to_time(60));
    assert!(
        r.value(&box_layer, "ae:ADBE_Transform_Group:ADBE_Position")
            .is_none()
    );
    assert!(
        r.stage
            .prim(&PrimPath::new(&box_layer).unwrap())
            .unwrap()
            .attr("transform:rotation")
            .unwrap()
            .expression
            .is_some()
    );
    // Key times: comp time in the file, layer time in BAE.
    let start = format!("{top}/BAE_AE_test/T4_start_1s/layers/Null_2");
    assert_eq!(r.keys(&start, "transform:rotation"), [Time::ONE_SECOND]);
    let stretch = format!("{top}/BAE_AE_test/T4_stretch_200/layers/Null_3");
    assert_eq!(
        r.keys(&stretch, "transform:rotation"),
        [Time(Time::ONE_SECOND.0 / 2)]
    );
    // Sources follow the items.
    let solid = r.value(&format!("{main}/layers/Red_Solid_1"), "source");
    assert_eq!(
        solid,
        Some(Value::PrimRef(
            PrimPath::new(&format!("{top}/Solids/Red_Solid_1")).unwrap()
        ))
    );
    // Effects: values typed like BAE's definitions; references followed.
    let blur = format!("{main}/layers/Red_Solid_1/effects/Gaussian_Blur");
    assert_eq!(r.value(&blur, "param:0002"), Some(Value::Int(1)));
    assert_eq!(r.value(&blur, "param:0003"), Some(Value::Bool(true)));
    let matte = r.value(
        &format!("{main}/layers/Red_Solid_1/effects/Set_Matte"),
        "param:0001",
    );
    assert_eq!(
        matte,
        Some(Value::PrimRef(
            PrimPath::new(&format!("{main}/layers/Controller")).unwrap()
        ))
    );
    // Curves is not in this BAE: a placeholder, reported; so are the
    // exporter's own gaps.
    let effects: Vec<_> = report
        .of(EntryKind::Effect)
        .map(|e| e.what.as_str())
        .collect();
    assert_eq!(effects, ["ADBE CurvesCustom"]);
    let gaps: Vec<_> = report.of(EntryKind::Export).collect();
    assert!(
        gaps.iter().any(|e| e.detail.contains("gradient")),
        "{gaps:#?}"
    );
    // One undo step removes everything.
    assert!(r.stage.undo(&r.author).is_some());
    assert!(r.value(top, "name").is_none());
}

#[test]
fn imported_comps_evaluate_like_ae() {
    let mut r = Run::new();
    let report = r.import(&golden("ae26-fixture.bae-interchange.json"));
    let comp = |name: &str| {
        report
            .comps
            .iter()
            .find(|c| c.name() == name)
            .unwrap()
            .clone()
    };
    // T4: the rotation key AE reports at comp time 2 s holds there in BAE,
    // with the layer starting at 1 s, and stretched 200 %.
    for name in ["T4_start_1s", "T4_stretch_200"] {
        let c = comp(name);
        let at = |s: f64| {
            bae_anim::evaluate_comp(&r.stage, &c, Time::from_seconds(s))
                .unwrap()
                .layers[0]
                .transform
                .rotation
                .z
        };
        let key = r.stage.prim(&c.child("layers").unwrap()).unwrap();
        let layer = key.children()[0].clone();
        let v = r
            .stage
            .prim(&layer)
            .unwrap()
            .attr("transform:rotation")
            .unwrap()
            .keyframes
            .values()
            .next()
            .unwrap()
            .value
            .as_f64()
            .unwrap();
        assert!((at(2.0) - v).abs() < 1e-6, "{name}: {} vs {v}", at(2.0));
    }
    // Box: the third position key at AE frame 60 (2.002 s).
    let main = comp("Main_Comp");
    let ec =
        bae_anim::evaluate_comp(&r.stage, &main, FrameRate::FPS_29_97.frame_to_time(60)).unwrap();
    let b = ec.layers.iter().find(|l| l.path.name() == "Box").unwrap();
    let want = match r
        .stage
        .prim(&b.path)
        .unwrap()
        .attr("transform:position")
        .unwrap()
        .keyframes
        .values()
        .nth(2)
        .unwrap()
        .value
    {
        Value::Vec3(v) => v,
        ref other => panic!("{other:?}"),
    };
    let got = b.transform.position;
    assert!(
        (got.x - want[0]).abs() < 1e-6 && (got.y - want[1]).abs() < 1e-6,
        "{got:?} vs {want:?}"
    );
}

#[test]
fn mock_project_reports_missing_footage_and_unknown_effects() {
    let mut r = Run::new();
    let report = r.import(&golden("mock-project.bae-interchange.json"));
    // Named after the .aep, as AE names an imported project's folder.
    assert_eq!(report.folder.as_str(), "/demo_aep");
    assert_eq!(
        r.value("/demo_aep", "name"),
        Some(Value::String("demo.aep".into()))
    );
    // The test machine has none of the footage.
    let missing: Vec<_> = report
        .of(EntryKind::Footage)
        .map(|e| e.what.clone())
        .collect();
    assert!(
        missing.iter().any(|p| p.ends_with("clip.mov")),
        "{missing:?}"
    );
    assert!(
        missing.iter().any(|p| p == "D:/shots/missing.mov"),
        "{missing:?}"
    );
    assert_eq!(report.counts.footage_found, 0);
    let clip = "/demo_aep/Footage/clip_mov";
    assert_eq!(
        r.value(clip, "file:original"),
        Some(Value::String("/Users/test/footage/clip.mov".into()))
    );
    assert!(r.value(clip, "file:relative").is_none());
    // A pseudo effect stays a placeholder with its data, references followed.
    let effects: Vec<_> = report
        .of(EntryKind::Effect)
        .map(|e| e.what.as_str())
        .collect();
    assert!(effects.contains(&"Pseudo/my_ctrl"), "{effects:?}");
    let ctrl = "/demo_aep/Main_Comp/layers/Red_Solid_1/effects/My_Controls";
    assert_eq!(
        r.value(ctrl, "match_name"),
        Some(Value::String("Pseudo/my_ctrl".into()))
    );
    match r.value(ctrl, "param:0002") {
        Some(Value::PrimRef(p)) => assert!(p.as_str().starts_with("/demo_aep/Main_Comp/"), "{p}"),
        other => panic!("{other:?}"),
    }
    // A second import goes next to the first.
    let again = r.import(&golden("mock-project.bae-interchange.json"));
    assert_eq!(again.folder.as_str(), "/demo_aep_2");
}

/// Cineware's effect keeps its data like any effect BAE does not have, but the
/// report does not mention it.
#[test]
fn cineware_is_kept_and_not_reported() {
    let text = std::fs::read_to_string(golden("mock-project.bae-interchange.json")).unwrap();
    let dir = std::env::temp_dir().join(format!("bae-cineware-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cineware.bae-interchange.json");
    std::fs::write(&path, text.replace("Pseudo/my_ctrl", "CINEMA 4D Effect")).unwrap();
    let mut r = Run::new();
    let report = r.import(&path);
    std::fs::remove_dir_all(dir).unwrap();
    let effects: Vec<_> = report.of(EntryKind::Effect).collect();
    assert!(
        !effects.iter().any(|e| e.what.contains("CINEMA 4D")),
        "{effects:?}"
    );
    let effect = "/demo_aep/Main_Comp/layers/Red_Solid_1/effects/My_Controls";
    assert_eq!(
        r.value(effect, "match_name"),
        Some(Value::String("CINEMA 4D Effect".into()))
    );
    assert!(r.value(effect, "param:0002").is_some());
}

/// A pseudo effect that brings its definition (from the project or preset)
/// imports as an effect BAE knows: values typed by it, nothing reported.
#[test]
fn pseudo_effects_import_with_the_definition_they_carry() {
    let dir = tempdir();
    let doc_path = dir.join("demo.bae-interchange.json");
    let mut doc: serde_json::Value = serde_json::from_slice(
        &std::fs::read(golden("mock-project.bae-interchange.json")).unwrap(),
    )
    .unwrap();
    let def = EffectDef {
        match_name: "Pseudo/my_ctrl".into(),
        name: "My Controls".into(),
        category: String::new(),
        plugin: None,
        params: vec![
            param(1, "Enabled", ParamKind::Checkbox),
            param(2, "Path", ParamKind::Path),
        ],
        thread_safe: true,
        gpu: false,
    };
    fn walk(v: &mut serde_json::Value, json: &str) -> bool {
        match v {
            serde_json::Value::Object(m) => {
                if m.get("name").and_then(|n| n.as_str()) == Some("My_Controls") {
                    m["attrs"]["definition"] =
                        serde_json::json!({"value": {"type": "string", "value": json}});
                    return true;
                }
                m.values_mut().any(|v| walk(v, json))
            }
            serde_json::Value::Array(a) => a.iter_mut().any(|v| walk(v, json)),
            _ => false,
        }
    }
    assert!(walk(&mut doc, &serde_json::to_string(&def).unwrap()));
    std::fs::write(&doc_path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let mut r = Run::new();
    let report = r.import(&doc_path);
    let effects: Vec<_> = report
        .of(EntryKind::Effect)
        .map(|e| e.what.as_str())
        .collect();
    assert!(!effects.contains(&"Pseudo/my_ctrl"), "{effects:?}");
    let ctrl = "/demo_aep/Main_Comp/layers/Red_Solid_1/effects/My_Controls";
    assert_eq!(r.value(ctrl, "param:0001"), Some(Value::Bool(true)));
    match r.value(ctrl, "param:0002") {
        Some(Value::PrimRef(p)) => assert!(p.as_str().starts_with("/demo_aep/Main_Comp/"), "{p}"),
        other => panic!("{other:?}"),
    }
    let kept = r
        .value(ctrl, "definition")
        .and_then(|v| v.as_str().map(str::to_owned));
    let kept: EffectDef = serde_json::from_str(&kept.unwrap()).unwrap();
    assert_eq!(kept.params.len(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn footage_is_relinked_from_the_manifest() {
    // The interchange file next to a copy of the footage, at the relative
    // path the manifest records.
    let dir = tempdir();
    let doc_path = dir.join("export/demo.bae-interchange.json");
    std::fs::create_dir_all(doc_path.parent().unwrap()).unwrap();
    let mut doc: serde_json::Value = serde_json::from_slice(
        &std::fs::read(golden("mock-project.bae-interchange.json")).unwrap(),
    )
    .unwrap();
    let rel = doc["assets"][0]["path_relative"]
        .as_str()
        .unwrap()
        .to_owned();
    let footage = doc_path.parent().unwrap().join(&rel);
    std::fs::create_dir_all(footage.parent().unwrap()).unwrap();
    std::fs::write(&footage, vec![0u8; 16]).unwrap();
    doc["assets"][0]["size"] = 16.into();
    std::fs::write(&doc_path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let mut r = Run::new();
    let report = r.import(&doc_path);
    assert_eq!(report.counts.footage_found, 1, "{report:#?}");
    let original = r.value("/demo_aep/Footage/clip_mov", "file:original");
    let want = bae_model::asset::to_slash(&std::fs::canonicalize(&footage).unwrap());
    assert_eq!(original, Some(Value::String(want)));
    assert_eq!(
        r.value("/demo_aep/Footage/clip_mov", "file:size"),
        Some(Value::Int(16))
    );
    std::fs::remove_dir_all(&dir).ok();
}

fn tempdir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bae-interop-ae-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Imports `tests/aep/<name>.aep.gz` as a `.aep` file.
/// Fixture `name` (tests/aep), unzipped.
fn fixture_bytes(name: &str) -> Vec<u8> {
    use std::io::Read as _;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/aep/{name}.aep.gz"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// AE's own definitions of the effects in an AE project (its `EfdG`), as
/// the app's registry gives BAE's.
fn ae_defs(bytes: &[u8]) -> impl Fn(&str) -> Option<EffectDef> + use<> {
    let defs = bae_interop_ae::aep::effect_definitions(bytes).unwrap();
    move |m: &str| defs.get(m).cloned()
}

fn import_aep(r: &mut Run, name: &str) -> ImportReport {
    let bytes = fixture_bytes(name);
    // Its own folder: tests importing the same fixture run in parallel.
    let dir = tempdir();
    let file = dir.join(format!("{name}.aep"));
    std::fs::write(&file, bytes).unwrap();
    let report = r.import(&file);
    std::fs::remove_dir_all(&dir).ok();
    report
}

/// build_t46.jsx: every kind of property a comp can publish by script, read
/// with the values a pre-comp layer gives them, and replaced media.
#[test]
fn aep_essential_properties_of_every_kind() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t46");
    let not_read: Vec<_> = report
        .entries
        .iter()
        .filter(|e| e.kind == EntryKind::Export)
        .collect();
    assert!(not_read.is_empty(), "{not_read:#?}");
    let kinds = PrimPath::new("/t46_aep/Kinds").unwrap();
    let set = "/t46_aep/Main/layers/set";
    let plain = "/t46_aep/Main/layers/plain";
    let float = |v: f64| Value::Float(v);
    let bg = |effect: &str| format!("bg/effects/{effect}");
    let shape = |item: &str| format!("shape/contents/Box{item}");
    let published = bae_model::essential::properties(&r.stage, &kinds);
    // Name, where it is, BAE's attribute, the value "set" gives it.
    let want: Vec<(&str, String, &str, Option<Value>)> = vec![
        ("Box Scale", shape(""), "transform:scale", None),
        ("Fill Color", shape("/contents/F"), "color", None),
        (
            "Rect Size",
            shape("/contents/R"),
            "size",
            Some(Value::Vec2([55.0, 66.0])),
        ),
        ("Text", "title".into(), "text:source", None),
        ("Ramp Shape", bg("G"), "param:0005", Some(float(2.0))),
        (
            "Ramp Start",
            bg("G"),
            "param:0001",
            Some(Value::Vec2([33.0, 44.0])),
        ),
        ("Angle", bg("A"), "param:0001", Some(float(77.0))),
        (
            "Point",
            bg("P"),
            "param:0001",
            Some(Value::Vec2([11.0, 22.0])),
        ),
        (
            "Color",
            bg("C"),
            "param:0001",
            Some(Value::Color([0.25, 0.5, 0.75, 1.0])),
        ),
        ("Checkbox", bg("C"), "param:0001", Some(float(1.0))),
        ("Slider", bg("S"), "param:0001", Some(float(12.5))),
        (
            "Anchor",
            "pic".into(),
            "transform:anchor_point",
            Some(Value::Vec3([10.0, 20.0, 0.0])),
        ),
        (
            "Position",
            "pic".into(),
            "transform:position",
            Some(Value::Vec3([100.0, 50.0, 0.0])),
        ),
        (
            "Rotation",
            "pic".into(),
            "transform:rotation",
            Some(float(30.0)),
        ),
        (
            "Scale",
            "pic".into(),
            "transform:scale",
            Some(Value::Vec3([50.0, 60.0, 100.0])),
        ),
        (
            "Opacity",
            "bg".into(),
            "transform:opacity",
            Some(float(40.0)),
        ),
    ];
    let names: Vec<&str> = published.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, want.iter().map(|w| w.0).collect::<Vec<_>>());
    for (p, (name, _, attr, value)) in published.iter().zip(&want) {
        assert_eq!(p.attr, *attr, "{name}: {}", p.target);
        assert!(r.stage.has_prim(&p.target), "{name}: {}", p.target);
        let own = r.value(set, &p.override_attr());
        if let Some(value) = value {
            let own = own.unwrap_or_else(|| panic!("{name} has no value"));
            assert_eq!(&own, value, "{name}");
        }
        assert_eq!(r.value(plain, &p.override_attr()), None, "{name}");
    }
    // Under the shape layer's group, by their kind.
    let ty = |i: usize| {
        let view = r.stage.prim(&published[i].target).unwrap();
        view.prim_type().unwrap().as_str().to_owned()
    };
    assert_eq!([ty(0), ty(1), ty(2)], ["ShapeGroup", "Fill", "Rect"]);
    let sec = Time::from_seconds;
    let color = published[1].override_attr();
    assert_eq!(r.keys(set, &color), [Time::ZERO, sec(2.0)]);
    let scale = r.stage.prim(&PrimPath::new(set).unwrap()).unwrap();
    let scale = scale.attr(&published[0].override_attr()).unwrap();
    assert_eq!(
        scale.expression.as_ref().map(|e| e.source.as_str()),
        Some("[150, 50]")
    );
    // Media: the layer's source. "blue" shows a comp AE made as large as
    // "Red" (100x50), "Blue" filling it; "red" shows its own.
    let slot = PrimPath::new("/t46_aep/Slot").unwrap();
    let media = &bae_model::essential::properties(&r.stage, &slot)[0];
    assert_eq!(
        (media.name.as_str(), media.attr.as_str()),
        ("Clip", "source")
    );
    let blue = "/t46_aep/Main/layers/blue";
    let Some(Value::PrimRef(fitted)) = r.value(blue, &media.override_attr()) else {
        panic!("no media");
    };
    let size = ["width", "height"].map(|a| r.value(fitted.as_str(), a));
    assert_eq!(size, [100, 50].map(|v| Some(Value::Int(v))));
    assert_eq!(
        r.value("/t46_aep/Main/layers/red", &media.override_attr()),
        None
    );
    // What each instance shows.
    let main = PrimPath::new("/t46_aep/Main").unwrap();
    let ec = bae_anim::evaluate_comp(&r.stage, &main, Time::ZERO).unwrap();
    let shown = |name: &str| {
        let layer = ec.layers.iter().find(|l| &*l.name == name).unwrap();
        let bae_anim::LayerSource::Comp { nested, .. } = &layer.source else {
            panic!("{name}")
        };
        let bae_anim::LayerSource::Comp { comp, .. } = &nested.as_ref().unwrap().layers[0].source
        else {
            panic!("{name}")
        };
        comp.clone()
    };
    assert_eq!(shown("blue"), fitted);
    assert_eq!(shown("red").name(), "Red");
    let inner = r.stage.children(&fitted.child("layers").unwrap());
    assert_eq!(
        r.value(inner[0].as_str(), "source"),
        Some(Value::PrimRef(PrimPath::new("/t46_aep/Blue").unwrap()))
    );
}

/// build_t45.jsx: paint strokes. AE lists the topmost first and leaves out
/// what is at its default; BAE keeps them oldest first, with AE's values.
#[test]
fn aep_paint_strokes_import() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t45");
    // Nothing of the strokes is left out (this registry has no Paint effect).
    let left_out = |e: &&bae_interop_ae::ReportEntry| {
        !matches!(e.kind, EntryKind::Setting | EntryKind::Effect)
    };
    let lost: Vec<_> = report.entries.iter().filter(left_out).collect();
    assert!(lost.is_empty(), "{lost:#?}");
    let layer = r
        .stage
        .traverse()
        .into_iter()
        .find(|p| p.as_str().ends_with("/Paint/layers/s"))
        .unwrap();
    let effects = r.stage.children(&layer.child("effects").unwrap());
    let strokes = r.stage.children(&effects[0]);
    let names: Vec<&str> = strokes.iter().map(|p| p.name()).collect();
    assert_eq!(names, ["keys", "all", "plain"], "oldest first");
    let all = strokes[1].as_str();
    let float = |v: f64| Some(Value::Float(v));
    let token = |v: &str| Some(Value::Enum(v.into()));
    let sec = Time::from_seconds;
    for (attr, want) in [
        ("name", Some(Value::String("all".into()))),
        ("tool", token("brush")),
        ("mode", token("multiply")),
        ("in_point", Some(Value::Time(sec(1.0)))),
        ("out_point", Some(Value::Time(sec(3.0)))),
        ("start", float(10.0)),
        ("end", float(90.0)),
        ("color", Some(Value::Color([0.25, 0.5, 0.75, 1.0]))),
        ("diameter", float(31.0)),
        ("angle", float(33.0)),
        ("hardness", float(44.0)),
        ("roundness", float(55.0)),
        ("spacing", float(66.0)),
        ("channels", token("rgb")),
        ("opacity", float(77.0)),
        ("flow", float(88.0)),
        ("transform:anchor_point", Some(Value::Vec2([5.0, 6.0]))),
        ("transform:position", Some(Value::Vec2([7.0, 8.0]))),
        ("transform:scale", Some(Value::Vec2([110.0, 120.0]))),
        ("transform:rotation", float(45.0)),
    ] {
        assert_eq!(r.value(all, attr), want, "{attr}");
    }
    // The path in layer pixels, with its handles; AE noted when the brush
    // passed the middle vertex.
    let Some(Value::Bezier(path)) = r.value(all, "path") else {
        panic!("no path");
    };
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3;
    assert!(near(path.vertices[2], [280.0, 180.0]), "{path:?}");
    assert!(near(path.out_tangents[1], [30.0, 0.0]), "{path:?}");
    let Some(Value::FloatList(timing)) = r.value(all, "timing") else {
        panic!("no timing");
    };
    let even = bae_model::stroke::even_timing(&path);
    assert_eq!(timing.len(), 6);
    assert_eq!([timing[1], timing[3], timing[5]], [0.0, 1.0, 2.0]);
    assert!((timing[2] - even[1]).abs() < 1e-3, "{timing:?} {even:?}");
    // What AE left out is AE's default, not BAE's.
    let plain = strokes[2].as_str();
    assert_eq!(r.value(plain, "diameter"), float(13.0));
    assert_eq!(r.value(plain, "hardness"), float(0.0));
    assert_eq!(
        r.value(plain, "color"),
        Some(Value::Color([1.0, 0.0, 0.0, 1.0]))
    );
    let keys = strokes[0].as_str();
    for attr in ["path", "end", "diameter", "color", "transform:position"] {
        assert_eq!(r.keys(keys, attr), [Time::ZERO, sec(1.0)], "{attr}");
    }
}

/// Strokes come back from BAE's own `.aep` of AE's project, and an edit of
/// one goes into AE's own file with the others left as they were.
#[test]
fn aep_paint_strokes_round_trip() {
    use bae_interop_ae::{aep, export};
    assert_fresh_aep_round_trip("t45");
    let original = fixture_bytes("t45");
    let open = |bytes: &[u8]| {
        let path = Path::new("t45.aep");
        let doc = aep::read_aep(bytes, "t45.aep").unwrap();
        let mut r = Run::new();
        bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        r
    };
    let mut r = open(&original);
    let before = export::export(&r.stage, &Default::default());
    let find = |r: &Run, name: &str| {
        let mut all = r.stage.traverse().into_iter();
        all.find(|p| p.as_str().ends_with(name)).unwrap()
    };
    let all = find(&r, "/effects/绘画/all");
    let value = Value::Float(64.0);
    let params = serde_json::json!({"path": all, "attr": "diameter", "value": value});
    r.reg
        .execute(&mut r.stage, &r.author, "attr.set", params)
        .unwrap();
    let after = export::export(&r.stage, &Default::default());
    let bytes = aep::encode_edits(&original, &before, &after, &ae_defs(&original)).unwrap();
    let back = open(&bytes);
    for (stroke, attr) in [
        ("all", "diameter"),
        ("all", "path"),
        ("all", "pressure:diameter"),
        ("all", "mode"),
        ("keys", "color"),
        ("plain", "name"),
    ] {
        let at = find(&r, &format!("/effects/绘画/{stroke}"));
        assert_eq!(
            back.value(at.as_str(), attr),
            r.value(at.as_str(), attr),
            "{stroke} {attr}"
        );
        assert_eq!(back.keys(at.as_str(), attr), r.keys(at.as_str(), attr));
    }
}

#[test]
fn aep_effects_import_as_bae_effects() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t4");
    let layers = "/t4_aep/Effects/layers";
    // Gaussian Blur: its keyed Blurriness, its popup as BAE's integer.
    let blur = format!("{layers}/blurred/effects/Gaussian_Blur");
    assert_eq!(r.keys(&blur, "param:0001").len(), 2, "{report:#?}");
    assert_eq!(r.value(&blur, "param:0002"), Some(Value::Int(2)));
    // Set Matte's layer follows the layer into the import folder.
    assert_eq!(
        r.value(&format!("{layers}/matted/effects/Set_Matte"), "param:0001"),
        Some(Value::PrimRef(
            PrimPath::new(&format!("{layers}/matte")).unwrap()
        ))
    );
    // A disabled effect stays off; effects BAE lacks are placeholders.
    assert_eq!(
        r.value(&format!("{layers}/blurred/effects/Glow"), "enabled"),
        Some(Value::Bool(false))
    );
    assert!(
        report
            .of(EntryKind::Effect)
            .any(|e| e.what == "ADBE CurvesCustom"),
        "{report:#?}"
    );
}

#[test]
fn aep_layers_leave_ae_defaults_unset_and_export_them() {
    let mut r = Run::new();
    import_aep(&mut r, "t4");
    let path = PrimPath::new("/t4_aep/Effects/layers/blurred").unwrap();
    let layer = r.stage.prim(&path).unwrap();
    // AE writes every property; at their default BAE leaves them unset, as
    // its own new layers have them, and reads give the schema default.
    for attr in ["shy", "material:accepts_lights", "blend_mode"] {
        assert!(layer.attr(attr).is_none(), "{attr} is set");
        assert!(
            bae_model::schema::attr_def(&bae_model::PrimType::LAYER, attr)
                .and_then(|d| d.default.to_value())
                .is_some(),
            "{attr} has no default"
        );
    }
    // What says what the layer is stays.
    for attr in ["kind", "name", "ae_id", "in_point", "out_point"] {
        assert!(layer.attr(attr).is_some(), "{attr} is unset");
    }
    // The export writes them out at their default, as AE had them.
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    fn find<'a>(trees: &'a [bae_model::PrimTree], name: &str) -> Option<&'a bae_model::PrimTree> {
        trees.iter().find_map(|t| {
            if t.name == name && t.spec.prim_type.as_ref().map(|p| p.as_str()) == Some("Layer") {
                Some(t)
            } else {
                find(&t.children, name)
            }
        })
    }
    let out = find(&doc.prims, "blurred").unwrap();
    assert_eq!(out.spec.attrs["shy"].value, Some(Value::Bool(false)));
    let lights = bae_interop_ae::names::encode_names(&[
        "ADBE Material Options Group",
        "ADBE Accepts Lights",
    ]);
    assert!(out.spec.attrs[&lights].value.is_some(), "{lights}");
}

#[test]
fn aep_masks_import_as_bae_masks() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t5");
    let masks = "/t5_aep/Masks/layers/masked/masks";
    assert_eq!(
        r.keys(&format!("{masks}/keyed"), "path").len(),
        3,
        "{report:#?}"
    );
    assert_eq!(r.keys(&format!("{masks}/keyed"), "feather").len(), 2);
    let curved = format!("{masks}/curved");
    assert_eq!(r.value(&curved, "inverted"), Some(Value::Bool(true)));
    assert_eq!(r.value(&curved, "expansion"), Some(Value::Float(-5.0)));
    assert_eq!(
        r.value(&format!("{masks}/m_SUBTRACT"), "mode"),
        Some(Value::Enum("subtract".into()))
    );
}

#[test]
fn aep_text_animators_import_as_bae_animators() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t7");
    let fly = "/t7_aep/Animators/layers/animated/animators/Fly_in";
    assert_eq!(
        r.value(fly, "name"),
        Some(Value::String("Fly in".into())),
        "{report:#?}"
    );
    assert_eq!(
        r.value(fly, "animator:position"),
        Some(Value::Vec3([0.0, -50.0, 0.0]))
    );
    assert_eq!(
        r.value(&format!("{fly}/Range_Selector_1"), "match_name"),
        Some(Value::String("ADBE Text Selector".into()))
    );
    // What the renderer evaluates: the animator's selector with its values.
    let comp = PrimPath::new("/t7_aep/Animators").unwrap();
    let frame = bae_anim::evaluate_comp(&r.stage, &comp, Time::ZERO).unwrap();
    let group = &frame.layers[0].text_animators[0];
    assert_eq!(group.children.len(), 1);
    assert_eq!(
        group.children[0].prim_type,
        Some(bae_model::PrimType::TEXT_SELECTOR)
    );
    assert_eq!(group.children[0].f64("amount"), Some(80.0));
    // A Wiggly and an Expression Selector, with their own properties.
    let animator = "/t7_aep/Animators/layers/animated/animators/Animator_1";
    let wiggly = format!("{animator}/Wiggly_Selector_1");
    let expression = format!("{animator}/Expression_Selector_1");
    assert_eq!(
        r.value(&wiggly, "selector_type"),
        Some(Value::Enum("wiggly".into()))
    );
    assert_eq!(
        r.value(&expression, "selector_type"),
        Some(Value::Enum("expression".into()))
    );
    let amount = r.stage.prim(&PrimPath::new(&expression).unwrap()).unwrap();
    assert!(
        amount
            .attr("expression_amount")
            .unwrap()
            .expression
            .is_some()
    );
}

#[test]
fn aep_shape_layers_import_with_their_contents() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t8");
    let boxed = "/t8_aep/Shapes/layers/shapes/contents/Box";
    assert_eq!(
        r.value(&format!("{boxed}/contents/Rectangle_Path_1"), "match_name"),
        Some(Value::String("ADBE Vector Shape - Rect".into())),
        "{report:#?}"
    );
    let path = "/t8_aep/Shapes/layers/shapes/contents/Group_1/contents/Path_1";
    assert_eq!(r.keys(path, "path").len(), 2, "{report:#?}");
}

#[test]
fn aep_markers_and_time_remapping_import() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t9");
    let layer = "/t9_aep/Main/layers/remapped";
    assert_eq!(r.keys(layer, "time_remap").len(), 4, "{report:#?}");
    assert_eq!(
        r.value(&format!("{layer}/markers/marker_1"), "comment"),
        Some(Value::String("Hit".into()))
    );
    assert_eq!(
        r.value("/t9_aep/Main/markers/marker_1", "comment"),
        Some(Value::String("Intro".into()))
    );
}

#[test]
fn aep_gradient_colors_import_as_bae_colors() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t10");
    // The linear fill (build_t10.jsx): red, green at 0.4, blue.
    let fill = "/t10_aep/Gradients/layers/gradients/contents/Group_3/contents/Gradient_Fill_1";
    assert_eq!(
        r.value(fill, "color_stops"),
        Some(Value::Int(3)),
        "{report:#?}"
    );
    let Some(Value::FloatList(colors)) = r.value(fill, "colors") else {
        panic!("{report:#?}");
    };
    assert_eq!(colors.len(), 18);
    assert!(
        (colors[4] - 0.4).abs() < 1e-6 && colors[6] == 1.0,
        "{colors:?}"
    );
}

#[test]
fn aep_gradient_midpoints_import_and_draw_as_in_ae() {
    use bae_model::gradient::GradientColors;
    let mut r = Run::new();
    let report = import_aep(&mut r, "t16");
    // build_t16.jsx: black / white at 0.5 / black, midpoints 25 % and 75 %;
    // opacity 100 % to 50 %, midpoint 30 %.
    let stroke = "/t16_aep/Midpoints/layers/stroke/contents/Group_1/contents/Gradient_Stroke_1";
    let Some(Value::FloatList(colors)) = r.value(stroke, "colors") else {
        panic!("{report:#?}");
    };
    assert_eq!(r.value(stroke, "color_stops"), Some(Value::Int(3)));
    assert_eq!(r.value(stroke, "opacity_stops"), Some(Value::Int(2)));
    let g = GradientColors::parse(&colors, 3, 2);
    // AE stores them as 32-bit floats.
    let mids: Vec<f32> = g
        .color_mids
        .iter()
        .chain(&g.alpha_mids)
        .map(|m| *m as f32)
        .collect();
    assert_eq!(mids, [0.25, 0.75, 0.3]);
    // What AE 26.2 draws (t16.png from the build script, 8-bit): color 207
    // a quarter of the way, opacity 200 there and 160 half way.
    assert!((g.color_at(0.25)[0] * 255.0 - 207.0).abs() < 1.5);
    assert!((g.alpha_at(0.25) * 255.0 - 200.0).abs() < 1.5);
    assert!((g.alpha_at(0.5) * 255.0 - 160.0).abs() < 1.5);
    assert!(
        !report.entries.iter().any(|e| e.detail.contains("midpoint")),
        "{report:#?}"
    );
    // Lottie has no midpoints: the curved gaps get stops on AE's curve.
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let gz = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep/t16.aep.gz");
    flate2::read::GzDecoder::new(std::fs::File::open(gz).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let doc = bae_interop_ae::aep::read_aep(&bytes, "t16.aep").unwrap();
    let lottie = bae_interop_ae::lottie::to_lottie(&doc, None).unwrap();
    fn find<'a>(j: &'a serde_json::Value, ty: &str) -> Option<&'a serde_json::Value> {
        match j {
            serde_json::Value::Object(m) if m.get("ty").is_some_and(|t| t == ty) => Some(j),
            serde_json::Value::Object(m) => m.values().find_map(|v| find(v, ty)),
            serde_json::Value::Array(a) => a.iter().find_map(|v| find(v, ty)),
            _ => None,
        }
    }
    let gs = find(&lottie.json, "gs").expect("gradient stroke");
    let n = gs["g"]["p"].as_u64().unwrap() as usize;
    let k: Vec<f64> = serde_json::from_value(gs["g"]["k"]["k"].clone()).unwrap();
    let flat = GradientColors::parse(&k, n, 0);
    for t in [0.1, 0.25, 0.4, 0.6, 0.9] {
        assert!((flat.color_at(t)[0] - g.color_at(t)[0]).abs() < 0.02, "{t}");
        assert!((flat.alpha_at(t) - g.alpha_at(t)).abs() < 0.02, "{t}");
    }
}

#[test]
fn aep_text_fill_and_stroke_settings_import() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t18");
    let layers = "/t18_aep/Paint/layers";
    let style = |r: &Run, name: &str| match r.value(&format!("{layers}/{name}"), "text:source") {
        Some(Value::TextDocument(d)) => d.style,
        other => panic!("{name}: {other:?} {report:#?}"),
    };
    // build_t18.jsx: no fill keeps its red, transparent; the joins; More
    // Options > Fill & Stroke.
    assert_eq!(style(&r, "nofill").fill_color, [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(style(&r, "round").line_join, bae_model::TextJoin::Round);
    assert_eq!(style(&r, "bevel").line_join, bae_model::TextJoin::Bevel);
    assert_eq!(style(&r, "nofill").line_join, bae_model::TextJoin::Miter);
    let order = |r: &Run, name: &str| r.value(&format!("{layers}/{name}"), "text:fill_and_stroke");
    assert_eq!(
        order(&r, "fills_over"),
        Some(Value::Enum("all_fills_over_all_strokes".into()))
    );
    assert_eq!(
        order(&r, "strokes_over"),
        Some(Value::Enum("all_strokes_over_all_fills".into()))
    );
    assert!(style(&r, "fills_over").stroke_over_fill);
}

#[test]
fn aep_curves_and_levels_import_as_bae_parameters() {
    // The test's registry lacks both effects: they come in as placeholders
    // that keep their parameters.
    let mut r = Run::new();
    let report = import_aep(&mut r, "t11");
    let layers = "/t11_aep/Curves/layers";
    let Some(Value::FloatList(points)) = r.value(
        &format!("{layers}/Grayscale_4/effects/Curves"),
        "param:0001",
    ) else {
        panic!("{report:#?}");
    };
    assert_eq!(points.len(), 12);
    let Some(Value::Float(black)) =
        r.value(&format!("{layers}/levels/effects/Levels"), "param:0003")
    else {
        panic!("{report:#?}");
    };
    assert!((black - 0.09).abs() < 1e-6);
}

#[test]
fn aep_text_paths_import_as_mask_references() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t12");
    let layer = "/t12_aep/Path_text/layers/on_arc";
    assert_eq!(
        r.value(layer, "text:path"),
        Some(Value::PrimRef(
            PrimPath::new(&format!("{layer}/masks/Arc")).unwrap()
        )),
        "{report:#?}"
    );
    assert_eq!(r.value(layer, "text:reverse_path"), Some(Value::Bool(true)));
}

#[test]
fn aep_essential_graphics_import_and_render_per_layer() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t13");
    let template = PrimPath::new("/t13_aep/Template").unwrap();
    let listed = bae_model::essential::properties(&r.stage, &template);
    let attrs: Vec<&str> = listed.iter().map(|p| p.attr.as_str()).collect();
    assert_eq!(
        attrs,
        [
            "transform:position",
            "param:0002",
            "transform:opacity",
            "text:source"
        ],
        "{report:#?}"
    );
    // instance A: opacity 40 %; instance B: 50 + 10 * time.
    let main = PrimPath::new("/t13_aep/Main").unwrap();
    let e = bae_anim::evaluate_comp(&r.stage, &main, Time::ZERO).unwrap();
    let opacity = |name: &str| {
        let l = e.layers.iter().find(|l| l.path.name() == name).unwrap();
        let bae_anim::LayerSource::Comp { nested, .. } = &l.source else {
            panic!()
        };
        let nested = nested.as_ref().unwrap();
        nested
            .layers
            .iter()
            .find(|l| l.path.name() == "bg")
            .unwrap()
            .opacity
    };
    assert!((opacity("instance_A") - 0.4).abs() < 1e-6);
    assert!((opacity("instance_B") - 0.5).abs() < 1e-6);
}

/// build_t32.jsx: Essential Graphics properties of a text layer's animators
/// (a selector's Offset on the third animator, the second animator's
/// Position) are read from the .aep onto that selector or animator, with no
/// report line, and the pre-comp layer's values (as AE reads them back:
/// Offset 25, Slide Position 0, 10, 0) drive them.
#[test]
fn aep_essential_graphics_of_text_animators() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t32");
    let unread: Vec<_> = report
        .entries
        .iter()
        .filter(|e| {
            let e = format!("{e:?}");
            ["Offset", "Slide", "Essential", "not read from .aep"]
                .iter()
                .any(|w| e.contains(w))
        })
        .collect();
    assert!(unread.is_empty(), "{unread:#?}");
    let ticker = PrimPath::new("/t32_aep/Ticker").unwrap();
    let animators = "/t32_aep/Ticker/layers/Ruler/animators";
    let mut listed: Vec<(String, String, String, String)> =
        bae_model::essential::properties(&r.stage, &ticker)
            .into_iter()
            .map(|p| {
                let ty = r
                    .stage
                    .prim(&p.target)
                    .and_then(|v| v.prim_type().cloned())
                    .map_or_else(String::new, |t| t.as_str().to_owned());
                (p.name, p.target.to_string(), ty, p.attr)
            })
            .collect();
    listed.sort();
    assert_eq!(
        listed,
        [
            (
                "Offset".to_owned(),
                // The selector, the animator's own child in BAE.
                format!("{animators}/On/Range"),
                "TextSelector".to_owned(),
                "offset".to_owned()
            ),
            (
                "Slide Position".to_owned(),
                format!("{animators}/Slide"),
                "TextAnimator".to_owned(),
                "animator:position".to_owned()
            ),
        ]
    );
    let instance = "/t32_aep/Main/layers/instance";
    for p in bae_model::essential::properties(&r.stage, &ticker) {
        let want = match p.name.as_str() {
            "Offset" => Value::Float(25.0),
            _ => Value::Vec3([0.0, 10.0, 0.0]),
        };
        assert_eq!(
            r.value(instance, &p.override_attr()),
            Some(want),
            "{}",
            p.name
        );
    }
}

/// build_t32.jsx → BAE → AE script: each animator's selector goes back in
/// its `selectors` group, as AE has it and as the AE import script reads
/// it, and the property published from a selector points there
/// (BAE_TEXT_SELECTORS_JSX=<file> also writes the script, to run in AE).
#[test]
fn text_selectors_and_their_published_properties_export_back_to_ae() {
    let mut r = Run::new();
    import_aep(&mut r, "t32");
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    if let Ok(out) = std::env::var("BAE_TEXT_SELECTORS_JSX") {
        std::fs::write(out, bae_interop_ae::jsx::to_jsx(&doc)).unwrap();
    }
    fn find<'a>(trees: &'a [bae_model::PrimTree], name: &str) -> Option<&'a bae_model::PrimTree> {
        trees.iter().find_map(|t| {
            if t.name == name {
                Some(t)
            } else {
                find(&t.children, name)
            }
        })
    }
    fn kid<'a>(t: &'a bae_model::PrimTree, name: &str) -> Option<&'a bae_model::PrimTree> {
        t.children.iter().find(|c| c.name == name)
    }
    let ticker = find(&doc.prims, "Ticker").unwrap();
    let ruler = find(&ticker.children, "Ruler").unwrap();
    let animators = kid(ruler, "animators").unwrap();
    for a in &animators.children {
        // Only the group under the animator; the selector inside it.
        let names: Vec<&str> = a.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["selectors"], "{}", a.name);
        let selectors = &a.children[0];
        assert!(selectors.spec.prim_type.is_none());
        let sel: Vec<_> = selectors
            .children
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    c.spec.prim_type.as_ref().map(|t| t.as_str()),
                )
            })
            .collect();
        assert_eq!(sel, [("Range", Some("TextSelector"))], "{}", a.name);
    }
    let essential = kid(ticker, "essential").unwrap();
    let mut targets: Vec<(String, String)> = essential
        .children
        .iter()
        .map(|e| {
            let target = match &e.spec.attrs["target"].value {
                Some(Value::PrimRef(p)) => p.to_string(),
                other => panic!("{other:?}"),
            };
            let name = e.spec.attrs["name"].value.as_ref().unwrap();
            (name.as_str().unwrap().to_owned(), target)
        })
        .collect();
    targets.sort();
    let ruler_path = |rest: &str| format!("/comps/Ticker/layers/Ruler/animators/{rest}");
    assert_eq!(
        targets,
        [
            ("Offset".to_owned(), ruler_path("On/selectors/Range")),
            ("Slide Position".to_owned(), ruler_path("Slide")),
        ]
    );
}

/// .aep → BAE → AE script: the list in AE's words, the layers' values in
/// AE's units (BAE_ESSENTIAL_JSX=<file> also writes the script, to run in AE).
#[test]
fn essential_graphics_export_back_to_ae() {
    let mut r = Run::new();
    import_aep(&mut r, "t13");
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    if let Ok(out) = std::env::var("BAE_ESSENTIAL_JSX") {
        std::fs::write(out, bae_interop_ae::jsx::to_jsx(&doc)).unwrap();
    }
    fn find<'a>(trees: &'a [bae_model::PrimTree], name: &str) -> Option<&'a bae_model::PrimTree> {
        trees.iter().find_map(|t| {
            if t.name == name {
                Some(t)
            } else {
                find(&t.children, name)
            }
        })
    }
    let template = find(&doc.prims, "Template").unwrap();
    let list = template
        .children
        .iter()
        .find(|c| c.name == "essential")
        .unwrap();
    let attrs: Vec<&str> = list
        .children
        .iter()
        .map(|e| {
            e.spec.attrs["target_attr"]
                .value
                .as_ref()
                .unwrap()
                .as_str()
                .unwrap()
        })
        .collect();
    assert_eq!(
        attrs,
        [
            "ae:ADBE_Transform_Group:ADBE_Position",
            "param:0002",
            "ae:ADBE_Transform_Group:ADBE_Opacity",
            "ae:ADBE_Text_Properties:ADBE_Text_Document"
        ]
    );
    let a = find(&doc.prims, "instance_A").unwrap();
    let opacity = &a.spec.attrs["essential:Property_3"];
    assert_eq!(opacity.value, Some(Value::Float(40.0)));
    assert_eq!(a.spec.attrs["essential:Property_2"].keyframes.len(), 2);
}

#[test]
fn aep_files_import_directly() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t1");
    // AE names the folder of an imported project after the file ("t1.aep").
    assert_eq!(report.folder.as_str(), "/t1_aep");
    assert_eq!(
        r.value("/t1_aep", "name"),
        Some(Value::String("t1.aep".into()))
    );
    assert_eq!(report.comps.len(), 3, "{report:#?}");
    assert!(report.counts.keyframes >= 10, "{report:#?}");
    // Everything in T1 is read from the file.
    assert_eq!(report.of(EntryKind::Export).count(), 0, "{report:#?}");
    // The title's text came in as BAE's Source Text.
    let Some(Value::TextDocument(title)) =
        r.value("/t1_aep/Top_Folder/Main_Comp/layers/Title", "text:source")
    else {
        panic!("{report:#?}");
    };
    assert_eq!(title.text, "Hello BAE");
}

/// Files from AE export scripts before 0.2.1 have AE's fractions for text
/// scales (T6 was exported by 0.2.0); the .aep reader gives percent too
/// (BAE_TEXT_JSX=<file> writes the .aep's script back to AE, to run in AE).
#[test]
fn text_scales_import_in_percent() {
    use std::io::Read as _;
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep/t6.bae-interchange.json.gz");
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap())
        .read_to_end(&mut json)
        .unwrap();
    let dir = tempdir();
    let file = dir.join("t6.bae-interchange.json");
    std::fs::write(&file, json).unwrap();
    let mut from_script = Run::new();
    let script_top = from_script.import(&file).folder;
    std::fs::remove_dir_all(&dir).ok();
    let mut from_aep = Run::new();
    let aep_top = import_aep(&mut from_aep, "t6").folder;
    if let Ok(out) = std::env::var("BAE_TEXT_JSX") {
        let doc = bae_interop_ae::export::export(&from_aep.stage, &Default::default());
        std::fs::write(out, bae_interop_ae::jsx::to_jsx(&doc)).unwrap();
    }
    let scales = |r: &Run, layer: &str| {
        let Some(Value::TextDocument(d)) = r.value(layer, "text:source") else {
            panic!("{layer}")
        };
        (d.style.horizontal_scale, d.style.vertical_scale)
    };
    // build_t6.jsx: 1.5 and 0.75 on "scale", AE's defaults elsewhere.
    for (r, top) in [(&from_script, script_top), (&from_aep, aep_top)] {
        assert_eq!(
            scales(r, &format!("{top}/Text/layers/scale")),
            (150.0, 75.0)
        );
        assert_eq!(
            scales(r, &format!("{top}/Text/layers/base")),
            (100.0, 100.0)
        );
    }
}

/// The mock project's clip with `path` as the absolute path AE recorded and
/// no relative paths, written next to `interchange`.
fn clip_recorded_at(interchange: &Path, path: &str, relative: Option<&str>) {
    let mut doc: serde_json::Value = serde_json::from_slice(
        &std::fs::read(golden("mock-project.bae-interchange.json")).unwrap(),
    )
    .unwrap();
    fn walk(v: &mut serde_json::Value, path: &str) {
        match v {
            serde_json::Value::String(s) if s == "/Users/test/footage/clip.mov" => {
                *s = path.to_owned();
            }
            serde_json::Value::Object(m) => {
                m.remove("file:relative");
                for v in m.values_mut() {
                    walk(v, path);
                }
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(|v| walk(v, path)),
            _ => {}
        }
    }
    walk(&mut doc, path);
    let clip = &mut doc["assets"][0];
    clip["path_relative"] = relative.into();
    clip["aep_relative"] = serde_json::Value::Null;
    clip["size"] = 16.into();
    std::fs::create_dir_all(interchange.parent().unwrap()).unwrap();
    std::fs::write(interchange, serde_json::to_vec(&doc).unwrap()).unwrap();
}

fn imported_original(r: &Run) -> Option<String> {
    r.value("/demo_aep/Footage/clip_mov", "file:original")
        .and_then(|v| v.as_str().map(str::to_owned))
}

/// AE's order: the absolute path first (even when a relative copy exists),
/// then the project's folder; a project moved together with its footage
/// (from a Windows share, #868) finds the footage by the recorded path's last
/// folders under the folders above the project.
#[test]
fn footage_is_found_in_ae_order() {
    let dir = std::fs::canonicalize(tempdir()).unwrap();
    // Absolute path present: it wins over the relative copy.
    let absolute = dir.join("abs/clip.mov");
    std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
    std::fs::write(&absolute, vec![1u8; 16]).unwrap();
    let doc_path = dir.join("one/demo.bae-interchange.json");
    clip_recorded_at(
        &doc_path,
        &absolute.to_string_lossy(),
        Some("footage/clip.mov"),
    );
    let copy = dir.join("one/footage/clip.mov");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, vec![2u8; 16]).unwrap();
    let mut r = Run::new();
    let report = r.import(&doc_path);
    assert_eq!(report.counts.footage_found, 1, "{report:#?}");
    assert_eq!(
        imported_original(&r),
        Some(bae_model::asset::to_slash(&absolute))
    );

    // Recorded on a Windows share; the project folder now sits elsewhere
    // with its footage folder next to the AE project's folder.
    let doc_path = dir.join("Film/ae/demo.bae-interchange.json");
    clip_recorded_at(&doc_path, r"\\nas\projects\Film\footage\clip.mov", None);
    let moved = dir.join("Film/footage/clip.mov");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::write(&moved, vec![3u8; 16]).unwrap();
    let mut r = Run::new();
    let report = r.import(&doc_path);
    assert_eq!(report.counts.footage_found, 1, "{report:#?}");
    assert_eq!(
        imported_original(&r),
        Some(bae_model::asset::to_slash(&moved))
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// File ▸ Open Project on an `.aep`: AE's items at the root (no folder named
/// after the file), AE's project settings taken, nothing to undo.
#[test]
fn aep_files_open_at_the_root() {
    use std::io::Read as _;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep/t1.aep.gz");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let dir = tempdir();
    let file = dir.join("t1.aep");
    std::fs::write(&file, bytes).unwrap();
    let mut stage = Stage::new();
    let report = bae_interop_ae::open_project_into(&file, &mut stage, &effects).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(report.comps.len(), 3, "{report:#?}");
    let at = |p: &str| stage.has_prim(&PrimPath::new(p).unwrap());
    assert!(at("/Top_Folder/Main_Comp/layers/Title"), "{report:#?}");
    assert!(!at("/t1_aep"));
    // Taken, not compared.
    assert_eq!(report.of(EntryKind::Setting).count(), 0, "{report:#?}");
    assert!(!stage.can_undo(&AuthorId::system()));
    let Some(Value::TextDocument(title)) = stage
        .prim(&PrimPath::new("/Top_Folder/Main_Comp/layers/Title").unwrap())
        .and_then(|v| v.value("text:source").cloned())
    else {
        panic!("{report:#?}");
    };
    assert_eq!(title.text, "Hello BAE");
}

/// A project with nothing in it takes the settings of the AE project imported into it,
/// those AE has not written too; one with something keeps its own and is told what
/// differs.
#[test]
fn an_empty_project_takes_the_settings() {
    const ATTRS: [&str; 5] = [
        "bit_depth",
        "expression_engine",
        "blend_colors_using_gamma_1",
        "ae:workingGamma",
        "ae:gpuAccelType",
    ];
    let has = |r: &Run| {
        ATTRS.map(|attr| match r.value("/project", attr) {
            Some(Value::Float(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            Some(v) => v.as_str().unwrap_or("?").to_owned(),
            None => "-".to_owned(),
        })
    };
    let of_settings = ["16", "extendscript", "true", "2.2", "software"];
    // A project with one setting and nothing else.
    let project = PrimPath::new("/project").unwrap();
    let with = |attr: &str, value: Value| {
        let mut r = Run::new();
        let made = bae_model::Op::CreatePrim {
            path: project.clone(),
            specifier: bae_model::Specifier::Def,
            prim_type: Some(bae_model::PrimType::PROJECT),
            index: None,
        };
        let set = bae_model::Op::SetValue {
            path: project.clone(),
            attr: attr.to_owned(),
            value: Some(value),
        };
        let both = |tx: &mut bae_model::Transaction<'_>| tx.apply(made).and_then(|_| tx.apply(set));
        r.stage.transact(&r.author, "set", both).unwrap();
        r
    };
    let mut r = with("bit_depth", Value::Enum("32".into()));
    let report = import_aep(&mut r, "settings");
    assert_eq!(has(&r), of_settings);
    assert_eq!(report.of(EntryKind::Setting).count(), 0, "{report:#?}");

    let report = import_aep(&mut r, "t1");
    assert_eq!(has(&r), of_settings);
    let differ: Vec<_> = report
        .of(EntryKind::Setting)
        .map(|e| (e.what.as_str(), e.detail.as_str()))
        .collect();
    for told in [
        (
            "expression_engine",
            "the AE project uses javascript; this project keeps extendscript",
        ),
        (
            "blend_colors_using_gamma_1",
            "the AE project uses false; this project keeps true",
        ),
        (
            "working_gamma",
            "the AE project uses 2.4; this project keeps 2.2",
        ),
    ] {
        assert!(differ.contains(&told), "{told:?}: {differ:?}");
    }

    // What AE does not write is as in a new project of AE's.
    let mut r = with("ae:workingGamma", Value::Float(2.2));
    import_aep(&mut r, "t1");
    assert_eq!(
        r.value("/project", "ae:workingGamma"),
        Some(Value::Float(2.4))
    );
}

/// 3D layers of an imported project land where AE's camera puts them: the
/// corners and anchor points of each 3D layer in `t17.aep` (two-node and
/// one-node cameras, zooms, square, portrait and non-square-pixel comps with
/// a square-pixel solid, a
/// camera parented to a null, auto-orient along the path, 3D pre-comps)
/// against AE's `toComp()` of the same points (`t17.ae-points.json`, written
/// by `build_t17.jsx`).
#[test]
fn aep_cameras_project_layers_where_ae_does() {
    use bae_anim::LayerSource;
    use bae_anim::glam::{DVec2, DVec3};
    let mut r = Run::new();
    let report = import_aep(&mut r, "t17");
    let ae: serde_json::Value = serde_json::from_slice(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep/t17.ae-points.json"))
            .unwrap(),
    )
    .unwrap();
    let mut errors = Vec::new();
    for (comp_name, layers) in ae.as_object().unwrap() {
        let comp = report
            .comps
            .iter()
            .find(|c| r.value(c.as_str(), "name") == Some(Value::String(comp_name.clone())))
            .unwrap_or_else(|| panic!("{comp_name}"));
        for t in ["0", "1.5"] {
            let ec =
                bae_anim::evaluate_comp(&r.stage, comp, Time::from_seconds(t.parse().unwrap()))
                    .unwrap();
            let (camera, zoom) = match ec.camera.and_then(|i| ec.layers[i].camera) {
                Some(c) => (c.world_matrix, c.zoom),
                None => bae_anim::default_camera(ec.width, ec.height, ec.pixel_aspect),
            };
            let view = camera.inverse();
            let centre = DVec2::new(f64::from(ec.width), f64::from(ec.height)) / 2.0;
            for (layer_name, times) in layers.as_object().unwrap() {
                let l = ec
                    .layers
                    .iter()
                    .find(|l| &*l.name == layer_name.as_str())
                    .unwrap_or_else(|| panic!("{comp_name}/{layer_name}"));
                let (w, h) = match &l.source {
                    LayerSource::Asset { info, .. } => (info.width, info.height),
                    LayerSource::Comp {
                        nested: Some(n), ..
                    } => (n.width, n.height),
                    other => panic!("{layer_name}: {other:?}"),
                };
                let (w, h) = (f64::from(w), f64::from(h));
                let local = [
                    DVec3::ZERO,
                    DVec3::new(w, 0.0, 0.0),
                    DVec3::new(w, h, 0.0),
                    DVec3::new(0.0, h, 0.0),
                    l.transform.anchor_point,
                ];
                for (i, (p, want)) in local.iter().zip(times[t].as_array().unwrap()).enumerate() {
                    let c = view.transform_point3(l.world_matrix.transform_point3(*p));
                    let got = centre + zoom * DVec2::new(c.x, c.y) / c.z;
                    let want = DVec2::new(want[0].as_f64().unwrap(), want[1].as_f64().unwrap());
                    // Points near the camera's plane project far out; compare
                    // those relative to their distance from the centre.
                    let tolerance = 0.5_f64.max((want - centre).length() * 3e-4);
                    if (got - want).length() > tolerance {
                        errors.push(format!(
                            "{comp_name}/{layer_name} @{t}s point {i}: BAE {got:.2?}, AE {want:.2?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// What AE 26.2.1 makes of `default_camera.aep` (`build_default_camera.jsx`) at seven times:
/// where three corners of each layer are in the comp and what its position, rotations and
/// orientation are. The comps have no camera layer, but default cameras of their own: of
/// another size, of wider pixels, turned, without a point of interest, out of focus. Three
/// layers are a rig, each the next one's parent, with a scale and keyframes for the orientation
/// and every rotation at once; 136 loop, in every way there is, forwards, backwards and slower;
/// eight run backwards, slower, late or on past the end of a comp that was made shorter.
#[test]
fn aep_default_cameras_rigs_loops_and_times_are_as_in_ae() {
    use bae_anim::glam::{DVec2, DVec3};
    let mut r = Run::new();
    let report = import_aep(&mut r, "default_camera");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep/default_camera.json.gz");
    let file = flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap());
    let ae: serde_json::Value = serde_json::from_reader(file).unwrap();
    let numbers = |v: &serde_json::Value| -> Vec<f64> {
        let v = v.as_array().unwrap().iter();
        v.map(|n| n.as_f64().unwrap()).collect()
    };
    let times = numbers(&ae["times"]);
    let (mut errors, mut compared) = (Vec::new(), 0);
    for of_comp in ae["comps"].as_array().unwrap() {
        let name = of_comp["name"].as_str().unwrap();
        let named = |c: &&PrimPath| r.value(c.as_str(), "name") == Some(Value::String(name.into()));
        let comp = report.comps.iter().find(named).unwrap();
        for (k, t) in times.iter().enumerate() {
            let ec = bae_anim::evaluate_comp(&r.stage, comp, Time::from_seconds(*t)).unwrap();
            assert!(ec.errors.is_empty(), "{name}: {:?}", ec.errors);
            assert_eq!(ec.camera, None);
            let (camera, zoom) = match &ec.default_camera {
                Some(c) => (c.world_matrix, c.zoom),
                None => bae_anim::default_camera(ec.width, ec.height, ec.pixel_aspect),
            };
            let centre = DVec2::new(f64::from(ec.width), f64::from(ec.height)) / 2.0;
            for l in of_comp["layers"].as_array().unwrap() {
                let who = l["name"].as_str().unwrap();
                let is = ec.layers.iter().find(|l| &*l.name == who).unwrap();
                let size = match &is.source {
                    bae_anim::LayerSource::Asset { info, .. } => (info.width, info.height),
                    _ => (200, 100),
                };
                let (w, h) = (f64::from(size.0), f64::from(size.1));
                let mut got = Vec::new();
                for p in [DVec3::ZERO, DVec3::new(w, 0.0, 0.0), DVec3::new(w, h, 0.0)] {
                    let p = is.world_matrix.transform_point3(p);
                    let p = match is.switches.three_d {
                        true => {
                            let p = camera.inverse().transform_point3(p);
                            centre + zoom * p.truncate() / p.z
                        }
                        false => p.truncate(),
                    };
                    got.extend(p.to_array());
                }
                let tf = &is.transform;
                match is.switches.three_d {
                    true => {
                        got.extend(tf.position.to_array());
                        got.extend(tf.rotation.to_array());
                        got.extend(tf.orientation.to_array());
                    }
                    false => got.extend([tf.position.x, tf.position.y, tf.rotation.z]),
                }
                let want = numbers(&l["at"][k]);
                assert_eq!(got.len(), want.len(), "{name}, {who}");
                compared += got.len();
                for (i, (got, want)) in got.iter().zip(&want).enumerate() {
                    // (AE's own spread: it works on its time grid, and takes the speed a path
                    // goes on with from two places near its end.)
                    let near = match who {
                        _ if who.contains("continue") => 1.0,
                        // (A layer turned around starts half a millisecond off, and what
                        // is on it goes 800 pixels a second.)
                        _ if name.contains("backwards") => 0.5,
                        _ => 0.05_f64.max(want.abs() * 1e-4),
                    };
                    if (got - want).abs() > near {
                        errors.push(format!(
                            "{name}, {who} at {t} s, {i}: {got:.4}, AE {want:.4}"
                        ));
                    }
                }
                let span = numbers(&l["span"]);
                let timing = is.timing;
                for (got, want) in [timing.in_point, timing.out_point].iter().zip(&span) {
                    if k == 0 && (got.as_seconds() - want).abs() > 1e-3 {
                        let got = got.as_seconds();
                        errors.push(format!("{name}, {who} is on to {got:.4}, AE {want:.4}"));
                    }
                }
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert!(compared > 5000, "{compared}");
}

/// The default camera of a comp goes back into an `.aep` as it was read, with all a camera layer
/// has; a comp that has AE's own has none. The eases of an Orientation go back, too.
#[test]
fn default_cameras_go_back_into_an_aep() {
    let turn = |r: &Run, comps: &[PrimPath]| {
        let rig = |c: &&PrimPath| r.value(c.as_str(), "name") == Some(Value::String("rig".into()));
        let layer = format!("{}/layers/a", comps.iter().find(rig).unwrap());
        let layer = r.stage.prim(&PrimPath::new(&layer).unwrap()).unwrap();
        let keys = &layer.attr("transform:orientation").unwrap().keyframes;
        let eases = keys.values().map(|k| (k.ease_in[0], k.ease_out[0]));
        eases
            .map(|(a, b)| [a.speed, a.influence, b.speed, b.influence].map(|v| v.round() as i64))
            .collect::<Vec<_>>()
    };
    let cameras = |r: &Run, comps: &[PrimPath]| {
        let of = |c: &PrimPath| {
            let view = r.stage.prim(c).unwrap();
            let name = view.value("name").cloned();
            let mut kept: Vec<_> = (view.attr_names().into_iter())
                .filter(|a| a.starts_with(bae_model::schema::DEFAULT_CAMERA))
                .map(|a| (a.to_owned(), view.value(a).cloned()))
                .collect();
            kept.sort_by(|a, b| a.0.cmp(&b.0));
            (format!("{name:?}"), kept)
        };
        let all = comps.iter().map(of);
        all.collect::<std::collections::BTreeMap<_, _>>()
    };
    let mut r = Run::new();
    let comps = import_aep(&mut r, "default_camera").comps;
    let turned = turn(&r, &comps);
    // (As build_default_camera.jsx sets them, 1.5 rounded.)
    assert_eq!(turned, [[0, 20, 0, 60], [0, 54, 2, 40], [6, 50, 0, 20]]);
    let read = cameras(&r, &comps);
    let count = |name: &str| {
        let of = read
            .iter()
            .find(|(n, _)| n.contains(&format!("\"{name}\"")));
        of.unwrap().1.len()
    };
    assert_eq!(
        [count("as made"), count("wide pixels"), count("larger")],
        // (The zoom and the focus distance; the position and the point of interest, too.)
        [0, 2, 4]
    );
    assert_eq!([count("set"), count("one node")], [11, 7], "{read:#?}");

    let dir = tempdir();
    let file = dir.join("back.aep");
    let written = bae_interop_ae::export::export(&r.stage, &Default::default());
    std::fs::write(
        &file,
        bae_interop_ae::aep::encode(&written, &effects).unwrap(),
    )
    .unwrap();
    let mut back = Run::new();
    let comps = back.import(&file).comps;
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(cameras(&back, &comps), read);
    assert_eq!(turn(&back, &comps), turned);
}

/// AE's Constrain Proportions chain (`tdsb` bit 13 when off) becomes
/// `<attr>_unlinked`; the chains left on (AE's default) stay unset.
#[test]
fn constrain_proportions_off_imports_as_unlinked() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t19");
    let layers = "/t19_aep/gui/layers";
    let unlinked = Some(Value::Bool(true));
    assert_eq!(
        r.value(&format!("{layers}/S1"), "transform:scale_unlinked"),
        unlinked,
        "{report:#?}"
    );
    let group = format!("{layers}/Sh/contents/Group_1");
    assert_eq!(r.value(&group, "transform:scale_unlinked"), unlinked);
    for (path, attr) in [
        (format!("{layers}/S3"), "transform:scale_unlinked"),
        (
            format!("{group}/contents/Rectangle_Path_1"),
            "size_unlinked",
        ),
        (
            format!("{layers}/Sh/contents/Repeater_1"),
            "repeater:scale_unlinked",
        ),
        (
            format!("{layers}/Tx/animators/Animator_1"),
            "animator:scale_unlinked",
        ),
    ] {
        assert!(r.stage.has_prim(&PrimPath::new(&path).unwrap()), "{path}");
        assert_ne!(r.value(&path, attr), unlinked, "{path} {attr}");
    }
}

/// An Illustrator or PDF item of an `.aep` comes in as vector footage, drawn
/// as vectors (AE's project calls it footage; decoded as media it was colour
/// bars).
#[test]
fn aep_pdf_footage_is_vector_footage() {
    use std::io::Read as _;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep/t10.aep.gz");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let dir = tempdir();
    let file = dir.join("t10.aep");
    std::fs::write(&file, bytes).unwrap();
    let mut stage = Stage::new();
    bae_interop_ae::open_project_into(&file, &mut stage, &effects).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let pdf = stage
        .sublayers()
        .flat_map(|l| l.paths().cloned().collect::<Vec<_>>())
        .find(|p| {
            p.name().ends_with("_pdf")
                && stage
                    .prim(p)
                    .is_some_and(|v| v.prim_type().is_some_and(|t| t.as_str() == "Asset"))
        })
        .expect("the PDF item");
    assert_eq!(
        stage.prim(&pdf).and_then(|v| v.value("kind").cloned()),
        Some(Value::Enum("vector".into())),
        "{pdf}"
    );
}

/// build_t20.jsx (#1058): animator properties added in AE at the values of
/// properties nobody added stay on the animator; a Range Selector in Units:
/// Index keeps its Index range. AE keeps one range (switching Units converts
/// it), so its file holds the percentage one at its defaults; BAE's save of
/// the opened file keeps them. AE 26.2.1 opened that save with Index 1–4 and,
/// switched to Percentage, showed 20–80 % offset 20 % as for its own file.
#[test]
fn aep_animator_defaults_and_index_selector_round_trip() {
    use std::io::Read as _;
    let check = |r: &Run, report: &ImportReport, end: f64| {
        let animators = format!("{}/layers/Tx/animators", report.comps[0]);
        let defaults = format!("{animators}/Defaults");
        for (attr, v) in [
            ("animator:fill_hue", Value::Float(0.0)),
            ("animator:line_anchor", Value::Float(0.0)),
            ("animator:position", Value::Vec3([0.0, 0.0, 0.0])),
            ("animator:tracking", Value::Float(0.0)),
            ("animator:opacity", Value::Float(50.0)),
        ] {
            assert_eq!(r.value(&defaults, attr), Some(v), "{attr} {report:#?}");
        }
        // Not added in AE.
        for attr in ["animator:scale", "animator:rotation", "animator:fill_color"] {
            assert_eq!(r.value(&defaults, attr), None, "{attr}");
        }
        let selector = format!("{animators}/Index/Range");
        assert_eq!(
            r.value(&selector, "units"),
            Some(Value::Enum("index".into()))
        );
        for (attr, v) in [("start", 1.0), ("end", end), ("offset", 1.0)] {
            assert_eq!(r.value(&selector, attr), Some(Value::Float(v)), "{attr}");
        }
    };
    let mut r = Run::new();
    let report = import_aep(&mut r, "t20");
    check(&r, &report, 3.0);
    // As the app saves an opened `.aep`: its bytes with BAE's edits (Index
    // End 3 → 4).
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep/t20.aep.gz");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let dir = tempdir();
    let path = dir.join("t20.aep");
    let input = bae_interop_ae::read_project_bytes(&path, &bytes).unwrap();
    let mut stage = Stage::new();
    bae_interop_ae::open_document_into(&input, &path, &mut stage, &effects).unwrap();
    let before = bae_interop_ae::export::export(&stage, &Default::default());
    fn find<'a>(
        trees: &'a mut [bae_model::PrimTree],
        name: &str,
    ) -> Option<&'a mut bae_model::PrimTree> {
        trees.iter_mut().find_map(|t| {
            if t.name == name {
                Some(t)
            } else {
                find(&mut t.children, name)
            }
        })
    }
    let index = |m: &str| bae_interop_ae::names::encode_names(&[m]);
    let mut after = before.clone();
    find(&mut after.prims, "Range").unwrap().spec.attrs.insert(
        index("ADBE Text Index End").into(),
        bae_model::AttrSpec::with_value(Value::Float(4.0)),
    );
    let saved =
        bae_interop_ae::aep::encode_edits(&bytes, &before, &after, &ae_defs(&bytes)).unwrap();
    if let Ok(out) = std::env::var("BAE_T20_AEP") {
        std::fs::write(out, &saved).unwrap();
    }
    let mut file = bae_interop_ae::aep::read_aep(&saved, "t20.aep").unwrap();
    let range = find(&mut file.prims, "Range").expect("the selector");
    for (m, v) in [
        ("ADBE Text Index End", 4.0),
        ("ADBE Text Percent Start", 0.0),
        ("ADBE Text Percent End", 100.0),
        ("ADBE Text Percent Offset", 0.0),
    ] {
        let got = range
            .spec
            .attrs
            .get(&index(m))
            .and_then(|a| a.value.clone());
        assert_eq!(got, Some(Value::Float(v)), "{m}");
    }
    std::fs::write(&path, saved).unwrap();
    let mut back = Run::new();
    let report = back.import(&path);
    std::fs::remove_dir_all(&dir).ok();
    check(&back, &report, 4.0);
}

/// Every prim under `path` (itself included) with its attributes, by its
/// path below `path`; AE's ids are left out (a new file numbers its items
/// again).
/// Each prim below `path` (by its path below it) with its attributes;
/// `by_place`: effects by their place in the stack and without their
/// names (AE saves an effect not renamed under its name in AE's language).
fn prims_below_as(
    r: &Run,
    path: &PrimPath,
    by_place: bool,
) -> std::collections::BTreeMap<String, Vec<(String, bae_model::AttrSpec)>> {
    let mut out = std::collections::BTreeMap::new();
    let mut todo = vec![(path.clone(), String::new(), false)];
    while let Some((p, below, effect)) = todo.pop() {
        let Some(view) = r.stage.prim(&p) else {
            continue;
        };
        let mut attrs: Vec<_> = view
            .attr_names()
            .into_iter()
            .filter(|n| *n != bae_model::AE_ID && !(effect && *n == "name"))
            .filter_map(|n| Some((n.to_owned(), view.attr(n)?.clone())))
            .collect();
        attrs.sort_by(|a, b| a.0.cmp(&b.0));
        let effects = by_place && p.as_str().ends_with("/effects");
        for (i, c) in view.children().into_iter().enumerate() {
            let name = if effects {
                format!("#{i}")
            } else {
                c.as_str().rsplit('/').next().unwrap_or_default().to_owned()
            };
            todo.push((c, format!("{below}/{name}"), effects));
        }
        out.insert(below, attrs);
    }
    out
}

/// The same value: numbers within 1e-6 (relative), references relative to
/// their import's folder (`roots`).
fn same_value(a: &Value, b: &Value, roots: (&str, &str)) -> bool {
    let close = |x: f64, y: f64| (x - y).abs() <= 1e-6 * x.abs().max(1.0);
    let all =
        |x: &[f64], y: &[f64]| x.len() == y.len() && x.iter().zip(y).all(|(x, y)| close(*x, *y));
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => close(*x, *y),
        (Value::Vec2(x), Value::Vec2(y)) => all(x, y),
        (Value::Vec3(x), Value::Vec3(y)) => all(x, y),
        (Value::Color(x), Value::Color(y)) => all(x, y),
        (Value::FloatList(x), Value::FloatList(y)) => all(x, y),
        (Value::PrimRef(x), Value::PrimRef(y)) => {
            x.as_str().strip_prefix(roots.0) == y.as_str().strip_prefix(roots.1)
        }
        _ => a == b,
    }
}

fn same_attr(a: &bae_model::AttrSpec, b: &bae_model::AttrSpec, roots: (&str, &str)) -> bool {
    let value = |x: &Option<Value>, y: &Option<Value>| match (x, y) {
        (Some(x), Some(y)) => same_value(x, y, roots),
        (x, y) => x == y,
    };
    value(&a.value, &b.value)
        && a.expression == b.expression
        && a.keyframes.len() == b.keyframes.len()
        && a.keyframes
            .iter()
            .zip(&b.keyframes)
            .all(|((ta, ka), (tb, kb))| {
                let rest = |k: &bae_model::Keyframe| bae_model::Keyframe {
                    value: Value::Bool(false),
                    ..k.clone()
                };
                ta == tb && same_value(&ka.value, &kb.value, roots) && rest(ka) == rest(kb)
            })
}

/// `attr` without what After Effects changes when it draws and saves, in its own
/// files as well: a puppet's meshes, which it works out anew, and the corner
/// angles of a mask's feather points.
fn but_aes_own(attr: &bae_model::AttrSpec) -> bae_model::AttrSpec {
    let mut attr = attr.clone();
    let keys = attr.keyframes.values_mut().map(|k| &mut k.value);
    for value in attr.value.iter_mut().chain(keys) {
        match value {
            Value::Bytes(b) if b.starts_with(b"fpms") => *value = Value::Int(b.len() as i64),
            Value::Bezier(path) => {
                let points = &mut std::sync::Arc::make_mut(path).feather;
                points.iter_mut().for_each(|f| f.corner_angle = 0.0);
            }
            _ => {}
        }
    }
    attr
}

/// `name` (tests/aep) imported, written as a new `.aep` (`aep::encode`, as
/// "Save as AE project" writes a project not opened from one) and imported
/// again: each comp, its layers and their contents come back the same.
fn assert_fresh_aep_round_trip(name: &str) {
    let mut r = Run::new();
    let report = import_aep(&mut r, name);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let bytes = bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes(name))).unwrap();
    let dir = tempdir();
    let file = dir.join(format!("{name}_bae.aep"));
    std::fs::write(&file, bytes).unwrap();
    assert_reads_back_as(name, &r, &report, &file, false);
    std::fs::remove_dir_all(&dir).ok();
}

/// `file` (BAE's `.aep` of fixture `name`, or what AE saved of it) imports
/// as the fixture did into `r` (`report`): each footage item, comp, layer
/// and their contents the same.
/// `by_ae`: `file` is what AE saved (effects by their place, see
/// `prims_below_as`).
fn assert_reads_back_as(name: &str, r: &Run, report: &ImportReport, file: &Path, by_ae: bool) {
    let mut back = Run::new();
    let again = back.import(file);
    assert_eq!(report.comps.len(), again.comps.len(), "{again:#?}");
    // BAE's file keeps the first import's folder; `r` read from a file BAE
    // made (a variant of a fixture) has it already.
    let inner = if again.folder == report.folder {
        report.folder.to_string()
    } else {
        format!("{}{}", again.folder, report.folder)
    };
    let roots = (report.folder.as_str(), inner.as_str());
    let comp_name = |r: &Run, p: &PrimPath| r.value(p.as_str(), "name");
    let mut errors = vec![];
    // Footage and solids, by name; of several with one name, the most alike.
    assert_eq!(report.assets.len(), again.assets.len(), "{again:#?}");
    let mut left: Vec<&PrimPath> = again.assets.iter().collect();
    for asset in &report.assets {
        let ours = prims_below_as(r, asset, by_ae);
        let differs = |other: &PrimPath| {
            let theirs = prims_below_as(&back, other, by_ae);
            let mut out = vec![];
            for (k, a) in &ours[""] {
                match theirs[""].iter().find(|(n, _)| n == k) {
                    Some((_, b)) if same_attr(a, b, roots) => {}
                    b => out.push(format!("{asset} {k}: {a:?} != {b:?}")),
                }
            }
            out
        };
        let named = left.iter().enumerate();
        let named = named.filter(|(_, c)| comp_name(&back, c) == comp_name(r, asset));
        let best = named
            .map(|(i, c)| (i, differs(c)))
            .min_by_key(|(_, e)| e.len());
        let Some((i, differs)) = best else {
            errors.push(format!("{asset}: not written"));
            continue;
        };
        left.remove(i);
        errors.extend(differs);
    }
    for comp in &report.comps {
        let other = again
            .comps
            .iter()
            .find(|c| comp_name(&back, c) == comp_name(r, comp))
            .unwrap_or_else(|| panic!("{comp} not written"));
        let (ours, theirs) = (
            prims_below_as(r, comp, by_ae),
            prims_below_as(&back, other, by_ae),
        );
        for (path, attrs) in &ours {
            let Some(t) = theirs.get(path) else {
                errors.push(format!("{comp}{path}: missing"));
                continue;
            };
            // What AE saves leaves out what it does not use at its default
            // (a star's inner radius on a polygon): read back, the default.
            let ty = PrimPath::new(&format!("{comp}{path}"))
                .ok()
                .and_then(|p| r.stage.prim(&p))
                .and_then(|v| v.prim_type().cloned());
            let at_default = |k: &str, a: &bae_model::AttrSpec| {
                let default = ty
                    .as_ref()
                    .and_then(|ty| bae_model::schema::attr_def(ty, k))
                    .and_then(|d| d.default.to_value());
                a.keyframes.is_empty()
                    && a.expression.is_none()
                    && a.value
                        .as_ref()
                        .zip(default.as_ref())
                        .is_some_and(|(v, d)| same_value(v, d, roots))
            };
            // An effect by its place: AE renames it.
            let placed = |r: &Run, a: &bae_model::AttrSpec| {
                let Some(Value::PrimRef(p)) = &a.value else {
                    return None;
                };
                let (layer, effect) = p.as_str().split_once("/effects/")?;
                let effects = PrimPath::new(&format!("{layer}/effects")).unwrap();
                let all = r.stage.children(&effects);
                let at = all.iter().position(|e| e.name() == effect)?;
                Some((layer.rsplit('/').next()?.to_owned(), at))
            };
            for (k, a) in attrs {
                match t.iter().find(|(n, _)| n == k) {
                    Some((_, b)) if same_attr(a, b, roots) => {}
                    Some((_, b)) if by_ae && same_attr(&but_aes_own(a), &but_aes_own(b), roots) => {
                    }
                    Some((_, b))
                        if by_ae && placed(r, a).is_some_and(|p| Some(p) == placed(&back, b)) => {}
                    None if by_ae && at_default(k, a) => {}
                    b => errors.push(format!("{comp}{path} {k}: {a:?} != {b:?}")),
                }
            }
            for (k, b) in t {
                if !attrs.iter().any(|(n, _)| n == k) {
                    errors.push(format!("{comp}{path} {k}: only after: {b:?}"));
                }
            }
        }
    }
    assert!(errors.is_empty(), "{name}:\n{}", errors.join("\n"));
}

/// Each fixture BAE can write, written as a new `.aep` (as
/// `assert_fresh_aep_round_trip` writes it) into the folder in
/// `BAE_NEW_AEP_OUT` as `<fixture>_bae.aep`, for After Effects to open and
/// save (`tools/ae/aep_resave`). Without the variable it writes
/// nothing.
#[test]
fn new_aep_files_for_after_effects_to_save() {
    let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") else {
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep");
    let mut names: Vec<String> = std::fs::read_dir(fixtures)
        .unwrap()
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            Some(name.strip_suffix(".aep.gz")?.to_owned())
        })
        .collect();
    names.sort();
    for name in names {
        let mut r = Run::new();
        import_aep(&mut r, &name);
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        match bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes(&name))) {
            Ok(bytes) => {
                std::fs::write(Path::new(&out).join(format!("{name}_bae.aep")), bytes).unwrap();
            }
            Err(e) => eprintln!("{name}: {e}"),
        }
    }
    std::fs::write(
        Path::new(&out).join("t26_keys_bae.aep"),
        t26_with_keys_apart().1,
    )
    .unwrap();
}

/// What After Effects saved after opening BAE's own `.aep` of each fixture
/// (`new_aep_files_for_after_effects_to_save`, then `tools/ae/aep_resave
/// <folder>`; the folder in `BAE_AE_SAVED_COPIES`) reads back
/// as the fixture: AE saved the project and kept what BAE wrote. Effects go
/// by their place (AE names one not renamed in its own language). Without
/// the variable it checks nothing (the copies are AE's files, kept out of
/// the repository).
#[test]
fn what_ae_saves_of_new_aep_files_reads_back_the_same() {
    let Some(dir) = std::env::var_os("BAE_AE_SAVED_COPIES") else {
        return;
    };
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            Some(name.strip_suffix("_bae.aep")?.to_owned())
        })
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no <fixture>_bae.aep in {dir:?}");
    let mut failed = vec![];
    let ours = tempdir();
    for name in names {
        let mut r = Run::new();
        // A variant BAE made (no fixture of AE's): as BAE reads its own file.
        let report = if name == "t26_keys" {
            let file = ours.join("t26_keys_bae.aep");
            std::fs::write(&file, t26_with_keys_apart().1).unwrap();
            r.import(&file)
        } else {
            import_aep(&mut r, &name)
        };
        let copy = Path::new(&dir).join(format!("{name}_bae.aep"));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_reads_back_as(&name, &r, &report, &copy, true)
        }));
        if outcome.is_err() {
            failed.push(name);
        }
    }
    std::fs::remove_dir_all(&ours).ok();
    assert!(failed.is_empty(), "differ: {failed:?}");
}

/// build_t23.jsx: sequences (PNG, TIFF, EXR; a missing frame, conformed
/// rates), stills in each format, movies, sound files, a placeholder and a
/// missing file come back from BAE's own `.aep`; and t3's movie with sound
/// and its layers' in and out points off the comp's frames.
#[test]
fn footage_round_trips_through_a_new_aep() {
    for name in ["t23", "t3"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// Cameras and lights (with their options and keys) and the comps' 3D
/// renderers come back from BAE's own `.aep`: build_t22.jsx, and t17's
/// one-node, two-node, parented and path-following cameras.
#[test]
fn cameras_lights_and_renderers_round_trip_through_a_new_aep() {
    for name in ["t22", "t17"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// t19 (Constrain Proportions off on a layer, a shape group and a
/// repeater) and t7 (wiggly and expression selectors) come back from BAE's
/// own `.aep`; neither is reported as missing from AE any more (a report
/// item stops the app's "Save as AE project").
#[test]
fn unlinked_scales_and_selector_kinds_round_trip_through_a_new_aep() {
    for name in ["t19", "t7"] {
        let mut r = Run::new();
        import_aep(&mut r, name);
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        assert!(
            doc.report.unsupported.is_empty(),
            "{:#?}",
            doc.report.unsupported
        );
        assert_fresh_aep_round_trip(name);
    }
}

/// t9's time-remapped layer (keyed) comes back from BAE's own `.aep`, with
/// its cameras, light and markers.
#[test]
fn time_remapping_round_trips_through_a_new_aep() {
    assert_fresh_aep_round_trip("t9");
}

/// A reversed layer's keys (t2), Dancing Dissolve (t2) and RotoBezier
/// masks (t5) come back from BAE's own `.aep`.
#[test]
fn reversed_layers_dissolves_and_roto_masks_round_trip_through_a_new_aep() {
    for name in ["t2", "t5"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// Gradient fills and strokes and vector (PDF) footage come back from
/// BAE's own `.aep` (t10, t16).
#[test]
fn gradients_and_vector_footage_round_trip_through_a_new_aep() {
    for name in ["t10", "t16"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// Levels' every channel (t11, levels_channels, t26), Curves from AE's own
/// presets (t11, t26), and Levels and Curves keyed (t26) come back from
/// BAE's own `.aep`.
#[test]
fn levels_and_curves_round_trip_through_a_new_aep() {
    for name in ["t11", "levels_channels", "t26"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// Each effect prim in `trees` whose match name is `mn`.
fn each_effect(
    trees: &mut [bae_model::PrimTree],
    mn: &str,
    f: &mut dyn FnMut(&mut bae_model::PrimTree),
) {
    for t in trees {
        if t.spec
            .attrs
            .get("match_name")
            .and_then(|a| a.value.as_ref())
            == Some(&Value::String(mn.to_owned()))
        {
            f(t);
        }
        each_effect(&mut t.children, mn, f);
    }
}

/// t26 with keys AE's scripts cannot set (they cannot write Levels' and
/// Curves' data): its keyed Levels with each key's channels apart, its
/// keyed Curves' second key a curve on four channels; as BAE's own `.aep`,
/// with the document it was written from.
fn t26_with_keys_apart() -> (bae_interop_ae::Interchange, Vec<u8>) {
    let mut r = Run::new();
    import_aep(&mut r, "t26");
    let mut doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let mut keyed = 0;
    each_effect(&mut doc.prims, "ADBE Easy Levels2", &mut |t| {
        let Some(a) = t.spec.attrs.get_mut("param:0002") else {
            return;
        };
        for (i, k) in a.keyframes.values_mut().enumerate() {
            let i = i as f64;
            // Per channel (RGB, red, green, blue, alpha): input black and
            // white, gamma, output black and white; exact as f32.
            let n: Vec<f64> = (0..5)
                .flat_map(|ch| {
                    let ch = f64::from(ch);
                    [
                        (ch + i) / 64.,
                        1. - (ch + 2. * i) / 32.,
                        1. + (ch - i) / 8.,
                        i / 16.,
                        1. - ch / 16.,
                    ]
                })
                .collect();
            k.value = Value::FloatList(n);
            keyed += 1;
        }
    });
    each_effect(&mut doc.prims, "ADBE CurvesCustom", &mut |t| {
        let Some(a) = t.spec.attrs.get_mut("param:0001") else {
            return;
        };
        let Some(k) = a.keyframes.values_mut().nth(1) else {
            return;
        };
        let level = |v: u8| f64::from(v) / 255.;
        let points: &[(u8, u8, u8)] = &[
            (0, 0, 0),
            (0, 64, 30),
            (0, 255, 255),
            (1, 0, 20),
            (1, 255, 235),
            (2, 0, 0),
            (2, 100, 140),
            (2, 180, 200),
            (2, 255, 255),
            (4, 0, 0),
            (4, 128, 200),
            (4, 255, 255),
        ];
        k.value = Value::FloatList(
            points
                .iter()
                .flat_map(|&(ch, x, y)| [f64::from(ch), level(x), level(y)])
                .collect(),
        );
        keyed += 1;
    });
    assert_eq!(keyed, 4, "t26's keyed Levels (3 keys) and Curves");
    let bytes = bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes("t26"))).unwrap();
    (doc, bytes)
}

/// Keyed Levels and Curves whose keys differ (each channel, each key) come
/// back from BAE's own `.aep` as they were written.
#[test]
fn levels_and_curves_keys_that_differ_round_trip_through_a_new_aep() {
    let (mut doc, bytes) = t26_with_keys_apart();
    let mut back = bae_interop_ae::aep::read_aep(&bytes, "t26_keys.aep").unwrap();
    for (mn, key) in [
        ("ADBE Easy Levels2", "param:0002"),
        ("ADBE CurvesCustom", "param:0001"),
    ] {
        let keys = |prims: &mut [bae_model::PrimTree]| {
            let mut out = vec![];
            each_effect(prims, mn, &mut |t| {
                if let Some(a) = t.spec.attrs.get(key).filter(|a| !a.keyframes.is_empty()) {
                    out.push(a.keyframes.clone());
                }
            });
            out
        };
        let (written, read) = (keys(&mut doc.prims), keys(&mut back.prims));
        assert_eq!(written.len(), 1, "{mn}");
        assert_eq!(written, read, "{mn}");
    }
}

/// Hue/Saturation's channel ranges (custom data), Audio Spectrum's audio
/// layer and its path (a mask), and t24's 33 effects of AE's (each kind of
/// parameter, groups, keys, expressions, a renamed and a second instance)
/// come back from BAE's own `.aep`.
#[test]
fn effect_parameters_round_trip_through_a_new_aep() {
    for name in ["hue_saturation", "audio_spectrum", "t24"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// Text (t6), markers (t14), a placeholder (t15) and sound files that are
/// offline (footage_tracks) come back from BAE's own `.aep`.
#[test]
fn text_markers_and_offline_footage_round_trip_through_a_new_aep() {
    for name in ["t6", "t14", "t15", "footage_tracks"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// A Dropdown Menu Control, whose items are defined in the project, comes back
/// from BAE's own `.aep`.
#[test]
fn a_dropdown_menu_control_round_trips_through_a_new_aep() {
    assert_fresh_aep_round_trip("t4");
}

/// An effect a script defined in the project (a pseudo effect), with controls
/// of every kind, set and at their defaults: the definition and the values go
/// into a new `.aep` and come back. AE 26.2.1 opens it (`BAE_NEW_AEP_OUT`).
#[test]
fn a_pseudo_effect_with_every_control_round_trips() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t4");
    let slider = |integer: bool, display: &str| ParamKind::Slider {
        valid_min: -100.0,
        valid_max: 1000.0,
        slider_min: 0.0,
        slider_max: 50.0,
        precision: if integer { 0 } else { 2 },
        integer,
        display: display.into(),
    };
    let popup = ParamKind::Popup {
        options: vec!["左".into(), "Middle".into(), "Right".into()],
    };
    let with = |id, name: &str, kind, default| EffectParamDef {
        default,
        ..param(id, name, kind)
    };
    let relative = |id, name: &str, kind, default| {
        let mut p = with(id, name, kind, Some(default));
        p.flags.relative_default = true;
        p
    };
    let color = |c: [f64; 4]| Value::Color(c);
    let def = EffectDef {
        match_name: "Pseudo/bae test controls".into(),
        name: "测试 Controls".into(),
        category: String::new(),
        plugin: None,
        params: vec![
            with(
                1,
                "小数位数",
                slider(false, "none"),
                Some(Value::Float(3.5)),
            ),
            with(2, "Digits", slider(true, "none"), Some(Value::Int(2))),
            with(
                3,
                "Amount",
                slider(false, "percent"),
                Some(Value::Float(50.0)),
            ),
            param(4, "Placing", ParamKind::GroupStart),
            relative(5, "Point", ParamKind::Point, Value::Vec2([0.5, 0.25])),
            relative(
                6,
                "Point 3D",
                ParamKind::Point3d,
                Value::Vec3([0.5, 0.5, 0.0]),
            ),
            param(7, "", ParamKind::GroupEnd),
            with(8, "Angle", ParamKind::Angle, Some(Value::Float(30.0))),
            with(
                9,
                "Follow the path",
                ParamKind::Checkbox,
                Some(Value::Bool(true)),
            ),
            with(
                10,
                "Overlay Color",
                ParamKind::Color,
                Some(color([1.0, 0.0, 0.0, 1.0])),
            ),
            with(11, "Side", popup, Some(Value::Int(2))),
            param(12, "Layer", ParamKind::Layer),
            param(13, "Path", ParamKind::Path),
            param(14, "Reset", ParamKind::Button),
            with(
                15,
                "Left alone",
                slider(false, "none"),
                Some(Value::Float(7.0)),
            ),
        ],
        thread_safe: true,
        gpu: false,
    };
    // On the layer that has the dropdown, in its place.
    let effect = report
        .comps
        .iter()
        .flat_map(|c| {
            r.stage
                .prim(&c.child("layers").unwrap())
                .unwrap()
                .children()
        })
        .filter_map(|l| r.stage.prim(&l.child("effects").unwrap()))
        .flat_map(|f| f.children())
        .find(|e| {
            let name = r.value(e.as_str(), "match_name");
            name.is_some_and(|n| n.as_str().is_some_and(|n| n.starts_with("Pseudo/")))
        })
        .expect("the dropdown");
    let layer = effect.parent().unwrap().parent().unwrap();
    let old = r.stage.prim(&effect).unwrap();
    let mut ops: Vec<bae_model::Op> = old
        .attr_names()
        .into_iter()
        .filter(|a| a.starts_with("param:"))
        .map(|a| bae_model::Op::SetValue {
            path: effect.clone(),
            attr: a.to_owned(),
            value: None,
        })
        .collect();
    let values = [
        ("match_name", Value::String(def.match_name.clone())),
        (
            "definition",
            Value::String(serde_json::to_string(&def).unwrap()),
        ),
        ("param:0001", Value::Float(12.25)),
        ("param:0002", Value::Int(6)),
        ("param:0005", Value::Vec2([10.0, 20.0])),
        ("param:0006", Value::Vec3([1.0, 2.0, 3.0])),
        ("param:0008", Value::Float(-90.0)),
        ("param:0009", Value::Bool(false)),
        ("param:0010", color([0.0, 0.2, 1.0, 1.0])),
        ("param:0011", Value::Int(3)),
        ("param:0012", Value::PrimRef(layer.clone())),
    ];
    ops.extend(values.iter().map(|(attr, value)| bae_model::Op::SetValue {
        path: effect.clone(),
        attr: (*attr).to_owned(),
        value: Some(value.clone()),
    }));
    r.stage
        .transact(&r.author, "Controls", |tx| {
            ops.into_iter()
                .try_for_each(|op| tx.apply(op))
                .map_err(|e: bae_model::ModelError| e)
        })
        .unwrap();
    let dir = tempdir();
    let write = |r: &Run, name: &str| {
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let bytes = bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes("t4"))).unwrap();
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            std::fs::write(Path::new(&out).join("pseudo_bae.aep"), &bytes).unwrap();
        }
        let file = dir.join(name);
        std::fs::write(&file, bytes).unwrap();
        file
    };
    let mut once = Run::new();
    let report = once.import(&write(&r, "once.aep"));
    let effect = report
        .comps
        .iter()
        .map(|c| format!("{c}/layers/controls/effects/Dropdown_Menu_Control"))
        .find(|e| once.value(e, "match_name").is_some())
        .unwrap();
    let read = once.value(&effect, "definition").unwrap();
    let read: EffectDef = serde_json::from_str(read.as_str().unwrap()).unwrap();
    assert_eq!(read.name, def.name);
    assert_eq!(read.params.len(), def.params.len());
    for (a, b) in def.params.iter().zip(&read.params) {
        assert_eq!((a.id, &a.name, &a.kind), (b.id, &b.name, &b.kind));
        assert_eq!(a.default, b.default, "{}", a.name);
    }
    for (attr, value) in values.iter().skip(2) {
        let read = once.value(&effect, attr);
        match (value, &read) {
            (Value::PrimRef(_), Some(Value::PrimRef(p))) => {
                assert!(p.as_str().ends_with("/layers/controls"), "{p}");
            }
            _ => assert_eq!(read.as_ref(), Some(value), "{attr}"),
        }
    }
    // Left alone: AE has no stream for them, they are at their defaults.
    assert_eq!(once.value(&effect, "param:0003"), Some(Value::Float(50.0)));
    assert_eq!(once.value(&effect, "param:0015"), Some(Value::Float(7.0)));
    // As AE's own from then on.
    let twice = write(&once, "twice.aep");
    assert_reads_back_as("pseudo", &once, &report, &twice, false);
    std::fs::remove_dir_all(&dir).ok();
}

/// What a new `.aep` cannot carry yet is found before anything is written,
/// all of it, each with the comp and layer it is on.
#[test]
fn what_cannot_be_written_yet_is_listed_with_its_place() {
    use bae_interop_ae::aep::{NotWritable, Unwritable};
    let not_writable = |name: &str| -> Vec<NotWritable> {
        let mut r = Run::new();
        let report = import_aep(&mut r, name);
        // No mesh of AE's nor of BAE's.
        let first = |of: String| r.stage.children(&PrimPath::new(&of).unwrap())[0].clone();
        let layer = first(format!("{}/layers", report.comps[0]));
        let effect = first(format!("{layer}/effects"));
        let odd = bae_model::Op::SetValue {
            path: effect,
            attr: "param:0004".into(),
            value: Some(Value::Bytes(vec![1, 2, 3].into())),
        };
        let author = r.author.clone();
        (r.stage.transact(&author, "Mesh", |tx| tx.apply(odd))).unwrap();
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let defs = ae_defs(&fixture_bytes(name));
        let listed = bae_interop_ae::aep::unwritable(&doc, &defs);
        let rest = bae_interop_ae::aep::without_unwritable(&doc, &defs);
        assert_eq!(bae_interop_ae::aep::unwritable(&rest, &defs), []);
        bae_interop_ae::aep::encode(&rest, &defs).unwrap();
        match bae_interop_ae::aep::encode(&doc, &defs) {
            Err(bae_interop_ae::Error::NotWritable(items)) => assert_eq!(items, listed),
            other => panic!("{name}: {other:?}"),
        }
        listed
    };
    let at = |place: &str, what: Unwritable| NotWritable {
        place: place.to_owned(),
        what,
    };
    assert_eq!(
        not_writable("mesh_warp"),
        [at(
            "C › chart.png",
            Unwritable::EffectParameter {
                effect: "Mesh Warp".into(),
                match_name: "ADBE MESH WARP".into(),
                id: 4,
                name: "Distortion Mesh".into(),
            }
        )]
    );
}

/// Mesh Warp's mesh (mesh_warp) comes back from BAE's own `.aep`, as AE had it.
#[test]
fn mesh_warps_mesh_round_trips() {
    assert_fresh_aep_round_trip("mesh_warp");
}

/// Liquify's mesh (build_liquify.py: pushed, at half, with keys) is BAE's grid
/// with AE's nodes every 4 pixels, and comes back from BAE's own `.aep`.
#[test]
fn liquifys_mesh_round_trips() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "liquify");
    let layers = PrimPath::new(&format!("{}/layers", report.comps[0])).unwrap();
    let mesh = |name: &str| {
        let named = |l: &&PrimPath| r.value(l.as_str(), "name") == Some(Value::String(name.into()));
        let layer = (r.stage.children(&layers).iter().find(named).cloned()).unwrap();
        let effects = PrimPath::new(&format!("{layer}/effects")).unwrap();
        let effect = r.stage.children(&effects)[1].clone();
        r.stage.prim(&effect).unwrap().attr("param:0014").cloned()
    };
    assert_eq!(mesh("still"), None);
    // Columns, rows, spacing, corner; then where each node reads from it.
    let node = |v: &Value, x: usize, y: usize| {
        let Value::FloatList(v) = v else {
            panic!("{v:?}");
        };
        assert_eq!(v[..5], [40., 30., 4., 0., 0.]);
        let at = 5 + 2 * (y * 40 + x);
        [v[at], v[at + 1]]
    };
    let near = |a: [f64; 2], b: [f64; 2]| {
        let same = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(same, "{a:?}, not {b:?}");
    };
    let pushed = mesh("pushed").unwrap().value.unwrap();
    // (2 pixels from the middle of the push, which reaches 42.)
    let weight = (1_f64 - 4. / (42. * 42.)).powi(2);
    near(node(&pushed, 15, 13), [-18. * weight, 11. * weight]);
    near(node(&pushed, 0, 0), [0.; 2]);
    let keyed = mesh("keyed").unwrap();
    let keys: Vec<_> = keyed.keyframes.values().map(|k| &k.value).collect();
    assert_eq!(keys.len(), 2);
    near(node(keys[0], 19, 14), [0.; 2]);
    assert!(node(keys[1], 19, 14)[1] < -23.);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("liquify"));
    assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
    assert_fresh_aep_round_trip("liquify");
}

/// Basic Text's and Path Text's text, font, direction and alignment, which AE asks
/// for in a window (old_text_basic, old_text_path; AE saved them on a Chinese Mac),
/// are BAE's parameters, and come back from BAE's own `.aep`.
#[test]
fn the_obsolete_texts_round_trip() {
    let read = |name: &str| {
        let mut r = Run::new();
        let report = import_aep(&mut r, name);
        let layers = PrimPath::new(&format!("{}/layers", report.comps[0])).unwrap();
        let effects: Vec<PrimPath> = (r.stage.children(&layers).iter())
            .map(|l| PrimPath::new(&format!("{l}/effects")).unwrap())
            .map(|e| r.stage.children(&e)[0].clone())
            .collect();
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let defs = ae_defs(&fixture_bytes(name));
        assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
        assert_fresh_aep_round_trip(name);
        (r, effects)
    };
    let text = |s: &str| Some(Value::String(s.into()));
    let (r, effects) = read("old_text_basic");
    let of = |k: usize, id: u32| r.value(effects[k].as_str(), &format!("param:{id:04}"));
    let number = |k, id| of(k, id).and_then(|v| v.as_f64());
    // Text, font, direction, alignment; size.
    assert_eq!(of(0, 101), text("中文A\r第二行"));
    assert_eq!(of(0, 102), text("ArialMT"));
    assert_eq!((number(0, 103), number(0, 104)), (Some(1.), Some(3.)));
    assert_eq!(number(0, 1), Some(48.));
    assert_eq!(of(1, 101), text("Up"));
    assert_eq!((number(1, 103), number(1, 104)), (Some(2.), Some(1.)));
    assert_eq!((number(2, 103), number(2, 104)), (Some(3.), Some(2.)));
    let (r, effects) = read("old_text_path");
    let of = |id: u32| r.value(effects[0].as_str(), &format!("param:{id:04}"));
    assert_eq!(of(101), text("沿着圆 Text"));
    assert_eq!(of(21).and_then(|v| v.as_f64()), Some(2.));
    assert_eq!(of(103), None);
}

/// A layer of a 3D model's file (model_layer: a GLB After Effects imported) is one
/// of a model, and stays one in BAE's own `.aep`: AE shows it as a flat picture where
/// its record does not say so. What BAE notes of the model is no loss.
#[test]
fn layers_of_3d_models_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "model_layer");
    let model = report
        .assets
        .iter()
        .find(|a| r.value(a.as_str(), "kind") == Some(Value::Enum("model".into())))
        .expect("a model")
        .clone();
    // Its layer has the transform of the file's top node, AE's way.
    assert_eq!(
        r.value(model.as_str(), "model:top_in_layer"),
        Some(Value::Bool(true))
    );
    let author = r.author.clone();
    let anchor = bae_model::Op::SetValue {
        path: model,
        attr: "model:anchor".into(),
        value: Some(Value::Vec3([1., 2., 3.])),
    };
    r.stage
        .transact(&author, "test", |tx| tx.apply(anchor))
        .unwrap();
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let lost = |a: &bae_interop_ae::format::ReportItem| a.attr.as_deref() == Some("model:anchor");
    assert!(!doc.report.unsupported.iter().any(lost));
    let defs = ae_defs(&fixture_bytes("model_layer"));
    assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
    let ours = bae_interop_ae::aep::encode(&doc, &defs).unwrap();
    // (The kind of the first layer's record, `ldta`.)
    let kind = |file: &[u8]| {
        let at = file
            .windows(8)
            .position(|w| w == b"ldta\0\0\0\xa4")
            .unwrap();
        file[at + 8 + 131]
    };
    assert_eq!((kind(&fixture_bytes("model_layer")), kind(&ours)), (5, 5));
    // The animation a layer plays goes there and back by its number.
    let layers = PrimPath::new(&format!("{}/layers", report.comps[0])).unwrap();
    let layer = r.stage.children(&layers)[0].clone();
    let source = r.value(layer.as_str(), "source");
    let Some(Value::PrimRef(source)) = source else {
        panic!("{source:?}");
    };
    let mut set = |path: &PrimPath, attr: &str, value: &str| {
        let op = bae_model::Op::SetValue {
            path: path.clone(),
            attr: attr.into(),
            value: Some(Value::String(value.into())),
        };
        r.stage
            .transact(&author, "test", |tx| tx.apply(op))
            .unwrap();
    };
    let clips = r#"[["Walk",1.5],["Run",0.8]]"#;
    set(&source, bae_model::asset::MODEL_CLIPS, clips);
    set(&layer, "model:clip", "Run");
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let said = |a: &bae_interop_ae::format::ReportItem| a.attr.as_deref() == Some("model:clip");
    assert!(!doc.report.unsupported.iter().any(said));
    let ours = bae_interop_ae::aep::encode(&doc, &defs).unwrap();
    let at = ours.windows(4).position(|w| w == b"mdla").unwrap();
    assert_eq!(ours[at + 4..at + 12], [0, 0, 1, 0, 2, 0, 0, 0]);
    assert_eq!(&ours[at + 8 + 256..at + 8 + 260], b"mdlv");
    let dir = tempdir();
    let file = dir.join("ours.aep");
    std::fs::write(&file, &ours).unwrap();
    let mut back = Run::new();
    let report = back.import(&file);
    std::fs::remove_dir_all(&dir).ok();
    let layers = PrimPath::new(&format!("{}/layers", report.comps[0])).unwrap();
    let layer = back.stage.children(&layers)[0].clone();
    assert_eq!(
        back.value(layer.as_str(), "model:clip"),
        Some(Value::String("#2".into()))
    );
    assert_fresh_aep_round_trip("model_layer");
}

/// EXtractoR's four channels and Cryptomatte's pass and objects (exr_effects) come
/// back from BAE's own `.aep`.
#[test]
fn exr_settings_round_trip() {
    use bae_model::effect::exr::{self, CryptoSelection, Route, Routing};
    let mut r = Run::new();
    let report = import_aep(&mut r, "exr_effects");
    let effects = |comp: &str| -> Vec<PrimPath> {
        let named = |c: &&PrimPath| r.value(c.as_str(), "name") == Some(Value::String(comp.into()));
        let comp = report.comps.iter().find(named).unwrap();
        let layers = PrimPath::new(&format!("{comp}/layers")).unwrap();
        (r.stage.children(&layers).iter())
            .map(|l| PrimPath::new(&format!("{l}/effects")).unwrap())
            .map(|e| r.stage.children(&e)[0].clone())
            .collect()
    };
    let extractors = effects("EXtractoR");
    let value = r.value(extractors[2].as_str(), "param:0013");
    let routing: Routing = exr::read(value.as_ref());
    assert_eq!(
        routing.channels,
        [
            Route::Channel("一层.R".into()),
            Route::Copy,
            Route::Channel("Pass.X".into()),
            Route::Channel("Pass.Y".into())
        ]
    );
    let value = r.value(effects("Cryptomatte")[1].as_str(), "param:0001");
    let selection: CryptoSelection = exr::read(value.as_ref());
    assert_eq!(selection.layer, "CryptoObject");
    assert_eq!(selection.objects, [0x1385_1a76, 0xb4a1_dd1b].into());
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("exr_effects"));
    assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
    assert_fresh_aep_round_trip("exr_effects");
}

/// What a comp publishes and the values pre-comp layers give it come back
/// from BAE's own `.aep`: AE's projects, with keys, expressions, texts, text
/// animators, points of every kind of layer and replaced media.
#[test]
fn essential_graphics_round_trip_through_a_new_aep() {
    for name in ["t13", "t32", "t46"] {
        assert_fresh_aep_round_trip(name);
    }
}

/// An edit of a layer's own value goes into AE's own file; the list and the
/// other values stay AE's.
#[test]
fn an_essential_property_edit_goes_into_aes_file() {
    use bae_interop_ae::{aep, export};
    let original = fixture_bytes("t46");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "t46.aep").unwrap();
        let mut r = Run::new();
        let path = Path::new("t46.aep");
        bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        r
    };
    let mut r = open(&original);
    let defs = ae_defs(&original);
    let before = export::export(&r.stage, &Default::default());
    let kinds = PrimPath::new("/Kinds").unwrap();
    let published = bae_model::essential::properties(&r.stage, &kinds);
    let named = |name: &str| {
        let p = published.iter().find(|p| p.name == name).unwrap();
        p.override_attr()
    };
    // One changed, one given to the layer that had none.
    for (layer, name, value) in [
        ("/Main/layers/set", "Slider", Value::Float(64.0)),
        ("/Main/layers/plain", "Rect Size", Value::Vec2([20.0, 30.0])),
    ] {
        let params = serde_json::json!({"path": layer, "attr": named(name), "value": value});
        r.reg
            .execute(&mut r.stage, &r.author, "attr.set", params)
            .unwrap();
    }
    // An effect the project did not use, published and given another value:
    // AE knows it by its definition, added to the project's.
    let blur = "/Kinds/layers/pic/effects/Blur";
    let entry = "/Kinds/essential/Property_90";
    let text = |s: &str| Value::String(s.into());
    let mut create = |path: &str, ty: &str, attrs: Vec<(&str, Value)>| {
        let mut run = |command: &str, params: serde_json::Value| {
            r.reg
                .execute(&mut r.stage, &r.author, command, params)
                .unwrap_or_else(|e| panic!("{command}: {e}"));
        };
        run(
            "prim.create",
            serde_json::json!({"path": path, "prim_type": ty}),
        );
        for (attr, value) in attrs {
            run(
                "attr.set",
                serde_json::json!({"path": path, "attr": attr, "value": value}),
            );
        }
    };
    create("/Kinds/layers/pic/effects", "Folder", vec![]);
    let name = text("ADBE Gaussian Blur 2");
    create(
        blur,
        "Effect",
        vec![
            ("match_name", name),
            ("name", text("Gaussian Blur")),
            ("param:0001", Value::Float(5.0)),
        ],
    );
    let target = Value::PrimRef(PrimPath::new(blur).unwrap());
    create(
        entry,
        "EssentialProperty",
        vec![
            ("target", target),
            ("target_attr", text("param:0001")),
            ("name", text("Blurriness")),
        ],
    );
    let own = serde_json::json!({
        "path": "/Main/layers/plain", "attr": "essential:Property_90", "value": Value::Float(20.0),
    });
    r.reg
        .execute(&mut r.stage, &r.author, "attr.set", own)
        .unwrap();
    let published = bae_model::essential::properties(&r.stage, &kinds);
    assert_eq!(published.len(), 17);
    let after = export::export(&r.stage, &Default::default());
    let with_blur = |m: &str| defs(m).or_else(|| effects(m));
    let bytes = aep::encode_edits(&original, &before, &after, &with_blur).unwrap();
    // For After Effects to open (`tools/ae/aep_check`).
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("t46_edited.aep"), &bytes).unwrap();
    }
    let used = aep::effect_definitions(&bytes).unwrap();
    assert!(used.contains_key("ADBE Gaussian Blur 2") && used.contains_key("ADBE Ramp"));
    let back = open(&bytes);
    // The entries are numbered anew.
    let again = bae_model::essential::properties(&back.stage, &kinds);
    assert_eq!(again.len(), published.len());
    for layer in ["/Main/layers/set", "/Main/layers/plain"] {
        for (p, q) in published.iter().zip(&again) {
            let (a, b) = (p.override_attr(), q.override_attr());
            assert_eq!(p.name, q.name);
            assert_eq!(back.value(layer, &b), r.value(layer, &a), "{}", p.name);
            assert_eq!(back.keys(layer, &b), r.keys(layer, &a), "{}", p.name);
        }
    }
}

/// What BAE cannot read of an `.aep` is noted on its comp and layer, so that the
/// user is told what, and where, before the project is saved as another. Here a
/// comp publishes a property of a comp that is not there, and a layer gives it
/// a value.
#[test]
fn what_was_not_read_is_listed_before_another_file_is_written() {
    use bae_interop_ae::aep::{NotWritable, UNREAD, Unwritable, encode, unread, unwritable};
    let mut bytes = fixture_bytes("essential_nested");
    let mut at = 0;
    while let Some(i) = bytes[at..].windows(4).position(|w| w == b"CCId") {
        at += i + 8;
        bytes[at..at + 4].copy_from_slice(&9999u32.to_be_bytes());
    }
    let dir = tempdir();
    let file = dir.join("essential_nested.aep");
    std::fs::write(&file, &bytes).unwrap();
    let mut r = Run::new();
    let report = r.import(&file);
    std::fs::remove_dir_all(&dir).ok();
    let noted = |place: &str| {
        let comp = report.comps[0].parent().unwrap();
        r.value(&format!("{comp}/{place}"), UNREAD)
    };
    let names = |n: &str| Some(Value::String(n.into()));
    assert_eq!(noted("Middle"), names("Level\nColor\nSpot\nWords"));
    assert_eq!(noted("Middle/layers/inner_layer"), names("Level"));
    assert_eq!(
        noted("Outer/layers/middle_layer"),
        names("Level\nColor\nSpot\nWords")
    );
    assert_eq!(noted("Deep"), None);

    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let listed = unread(&doc);
    let level = |place: &str| NotWritable {
        place: place.into(),
        what: Unwritable::NotRead("Level".into()),
    };
    for place in [
        "Inner",
        "Middle",
        "Middle › inner layer",
        "Outer › middle layer",
    ] {
        assert!(listed.contains(&level(place)), "{place}: {listed:?}");
    }
    assert_eq!(listed.len(), 1 + 4 + 1 + 4, "{listed:?}");
    // It can be written all the same, without them.
    let defs = ae_defs(&bytes);
    assert_eq!(unwritable(&doc, &defs), []);
    encode(&doc, &defs).unwrap();
}

/// build_essential_nested.jsx (issue 2192): what a comp publishes can be in a
/// comp further in. It is found there, the layers' values for it come in with
/// their keys, and all of it goes into a new `.aep` and back.
#[test]
fn properties_of_comps_further_in_are_published() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "essential_nested");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    assert_eq!(report.of(EntryKind::Export).count(), 0, "{report:#?}");
    let comp = |name: &str| {
        let named = |c: &&PrimPath| c.name() == name;
        report.comps.iter().find(named).unwrap().clone()
    };
    let listed = |name: &str| {
        let list = bae_model::essential::properties(&r.stage, &comp(name));
        let row = |p: &bae_model::essential::Property| {
            let deep = comp("Deep");
            let target = p.target.as_str().strip_prefix(deep.as_str()).unwrap();
            format!("{}: {target} {}", p.name, p.attr)
        };
        list.iter().map(row).collect::<Vec<_>>()
    };
    let level = "Level: /layers/box/effects/Amount param:0001";
    assert_eq!(listed("Inner"), [level]);
    let middle = [
        level,
        "Color: /layers/box/effects/填充 param:0002",
        "Spot: /layers/box/effects/点控制 param:0001",
        "Words: /layers/words text:source",
    ];
    assert_eq!(listed("Middle"), middle);
    let layer = |of: &str, name: &str| comp(of).child("layers").unwrap().child(name).unwrap();
    let keys = |layer: PrimPath| -> Vec<(f64, Option<f64>)> {
        let view = r.stage.prim(&layer).unwrap();
        let keys = &view.attr("essential:Property_1").unwrap().keyframes;
        let row = |(t, k): (&Time, &bae_model::Keyframe)| (t.as_seconds(), k.value.as_f64());
        keys.iter().map(row).collect()
    };
    let inner = keys(layer("Middle", "inner_layer"));
    assert_eq!(inner, [(0.4, Some(20.0)), (2.0, Some(60.0))]);
    let outer = layer("Outer", "middle_layer");
    assert_eq!(keys(outer.clone()), [(1.0, Some(30.0)), (3.0, Some(90.0))]);
    // Made Bezier by the script alone: no influence, in AE too.
    let first = r.stage.prim(&layer("Middle", "inner_layer")).unwrap();
    let first = first
        .attr("essential:Property_1")
        .unwrap()
        .keyframes
        .values()
        .next();
    let ease = first.unwrap();
    assert_eq!(
        (ease.interp_out, ease.ease_out[0].influence),
        (Interpolation::Bezier, 0.0)
    );
    assert!((ease.ease_in[0].influence - 100.0 / 6.0).abs() < 1e-9);
    let given = |entry: &str| r.value(outer.as_str(), entry).unwrap();
    assert_eq!(
        given("essential:Property_2"),
        Value::Color([1.0, 0.0, 0.5, 1.0])
    );
    // In the pixels of the comp the point is in.
    assert_eq!(given("essential:Property_3"), Value::Vec2([25.0, 40.0]));
    let Value::TextDocument(text) = given("essential:Property_4") else {
        panic!("{:?}", given("essential:Property_4"));
    };
    assert_eq!(text.text, "other");
    assert_fresh_aep_round_trip("essential_nested");
}

/// Groups (with what is in them) and comments of the list go into AE's own
/// file and into a new one, and come back in their places; the values the
/// layers give the properties stay with them.
#[test]
fn essential_groups_and_comments_round_trip() {
    use bae_interop_ae::{aep, export};
    let original = fixture_bytes("t46");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "t46.aep").unwrap();
        let mut r = Run::new();
        let path = Path::new("t46.aep");
        bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        r
    };
    let mut r = open(&original);
    let before = export::export(&r.stage, &Default::default());
    let list = "/Kinds/essential";
    let text = |s: &str| Value::String(s.into());
    let target = Value::PrimRef(PrimPath::new("/Kinds/layers/pic").unwrap());
    for (path, ty, attrs) in [
        ("Group_1", "EssentialGroup", vec![("name", text("Look"))]),
        (
            "Group_1/Comment_1",
            "EssentialComment",
            vec![("name", text("Pick a look"))],
        ),
        (
            "Group_1/Property_90",
            "EssentialProperty",
            vec![
                ("target", target),
                ("target_attr", text("transform:opacity")),
                ("name", text("Pic Opacity")),
            ],
        ),
        ("Group_2", "EssentialGroup", vec![("name", text("Empty"))]),
        (
            "Comment_2",
            "EssentialComment",
            vec![("name", text("结尾的注释"))],
        ),
    ] {
        let path = format!("{list}/{path}");
        let new = serde_json::json!({"path": path, "prim_type": ty});
        r.reg
            .execute(&mut r.stage, &r.author, "prim.create", new)
            .unwrap();
        for (attr, value) in attrs {
            let set = serde_json::json!({"path": path, "attr": attr, "value": value});
            r.reg
                .execute(&mut r.stage, &r.author, "attr.set", set)
                .unwrap();
        }
    }
    let own = serde_json::json!({
        "path": "/Main/layers/plain", "attr": "essential:Property_90", "value": Value::Float(20.0),
    });
    r.reg
        .execute(&mut r.stage, &r.author, "attr.set", own)
        .unwrap();
    // Each entry: how deep, its type and its name.
    fn outline(r: &Run, at: &str, depth: usize, out: &mut Vec<(usize, String, String)>) {
        for p in r.stage.children(&PrimPath::new(at).unwrap()) {
            let view = r.stage.prim(&p).unwrap();
            let name = view.value("name").and_then(Value::as_str).unwrap();
            let ty = view.prim_type().unwrap().as_str();
            out.push((depth, ty.to_owned(), name.to_owned()));
            outline(r, p.as_str(), depth + 1, out);
        }
    }
    let entries = |r: &Run| {
        let mut out = Vec::new();
        outline(r, list, 0, &mut out);
        out
    };
    let ours = entries(&r);
    assert_eq!(ours.len(), 21);
    let after = export::export(&r.stage, &Default::default());
    let defs = ae_defs(&original);
    let kinds = PrimPath::new("/Kinds").unwrap();
    let edited = aep::encode_edits(&original, &before, &after, &defs).unwrap();
    let new = aep::encode(&after, &defs).unwrap();
    for (name, bytes) in [("t46_groups_edited", edited), ("t46_groups_new", new)] {
        // For After Effects to open (`tools/ae/aep_check`).
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            std::fs::write(Path::new(&out).join(format!("{name}.aep")), &bytes).unwrap();
        }
        let back = open(&bytes);
        assert_eq!(entries(&back), ours, "{name}");
        let published = bae_model::essential::properties(&back.stage, &kinds);
        let own = published.iter().find(|p| p.name == "Pic Opacity").unwrap();
        assert_eq!(
            back.value("/Main/layers/plain", &own.override_attr()),
            Some(Value::Float(20.0))
        );
    }
}

/// Projects of earlier AE versions have the list under other tags only.
#[test]
fn earlier_essential_graphics_lists_are_read() {
    let names = |bytes: &[u8]| {
        let doc = bae_interop_ae::aep::read_aep(bytes, "x.aep").unwrap();
        let mut r = Run::new();
        let path = Path::new("x.aep");
        bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        let kinds = PrimPath::new("/Kinds").unwrap();
        let published = bae_model::essential::properties(&r.stage, &kinds);
        published.into_iter().map(|p| p.name).collect::<Vec<_>>()
    };
    let mut bytes = fixture_bytes("t46");
    let all = names(&bytes);
    assert_eq!(all.len(), 16);
    // Each has the kinds of properties its version knew.
    let second: Vec<_> = all.iter().filter(|n| *n != "Ramp Shape").cloned().collect();
    let first = [
        "Fill Color",
        "Text",
        "Color",
        "Checkbox",
        "Slider",
        "Opacity",
    ];
    for (newer, listed) in [
        (b"CIF3", &second[..]),
        (b"CIF2", &first.map(str::to_owned)[..]),
    ] {
        let at: Vec<usize> = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, w)| w == newer)
            .map(|(i, _)| i)
            .collect();
        assert!(!at.is_empty());
        for i in at {
            bytes[i..i + 4].copy_from_slice(b"none");
        }
        assert_eq!(names(&bytes), listed);
    }
}

/// A layer deleted with what it published: the project saves, and what else
/// is published keeps its values. Projects that still list a property of a
/// deleted layer (or hold a value for one) save as well: AE has neither.
#[test]
fn a_deleted_layers_published_properties_are_not_written() {
    use bae_interop_ae::{aep, export};
    let original = fixture_bytes("t46");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "x.aep").unwrap();
        let mut r = Run::new();
        let path = Path::new("x.aep");
        bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        r
    };
    let kinds = PrimPath::new("/Kinds").unwrap();
    let names = |r: &Run| -> Vec<String> {
        let list = bae_model::essential::properties(&r.stage, &kinds);
        list.into_iter().map(|p| p.name).collect()
    };
    let defs = ae_defs(&original);
    for forgotten in [false, true] {
        let mut r = open(&original);
        let before = export::export(&r.stage, &Default::default());
        let list = bae_model::essential::properties(&r.stage, &kinds);
        let of_pic: Vec<_> = list
            .iter()
            .filter(|p| p.target.as_str() == "/Kinds/layers/pic")
            .collect();
        assert_eq!(of_pic.len(), 4);
        let delete = |r: &mut Run, path: &str| {
            let params = serde_json::json!({"path": path});
            r.reg
                .execute(&mut r.stage, &r.author, "prim.delete", params)
                .unwrap();
        };
        delete(&mut r, "/Kinds/layers/pic");
        if forgotten {
            for p in &of_pic {
                delete(&mut r, p.path.as_str());
            }
        }
        let after = export::export(&r.stage, &Default::default());
        assert!(after.report.unsupported.is_empty(), "{:?}", after.report);
        let left: Vec<String> = list
            .iter()
            .filter(|p| p.target.as_str() != "/Kinds/layers/pic")
            .map(|p| p.name.clone())
            .collect();
        let edited = aep::encode_edits(&original, &before, &after, &defs).unwrap();
        let new = aep::encode(&after, &defs).unwrap();
        for (name, bytes) in [("t46_deleted_edited", edited), ("t46_deleted_new", new)] {
            // For After Effects to open (`tools/ae/aep_check`).
            if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
                std::fs::write(Path::new(&out).join(format!("{name}.aep")), &bytes).unwrap();
            }
            let back = open(&bytes);
            assert_eq!(names(&back), left, "{name}");
            for p in bae_model::essential::properties(&back.stage, &kinds) {
                let was = list.iter().find(|q| q.name == p.name).unwrap();
                let at = "/Main/layers/set";
                let (a, b) = (was.override_attr(), p.override_attr());
                assert_eq!(back.value(at, &b), r.value(at, &a), "{name} {}", p.name);
            }
        }
    }
}

/// Another text for a comment of AE's goes into its text; its title in AE
/// stays.
#[test]
fn a_comments_text_changes_and_its_title_stays() {
    use bae_interop_ae::{aep, export};
    let original = fixture_bytes("essential_groups");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "x.aep").unwrap();
        let mut r = Run::new();
        let path = Path::new("x.aep");
        bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        r
    };
    let mut r = open(&original);
    let before = export::export(&r.stage, &Default::default());
    let comment = "/Kinds/essential/Comment_2";
    let was = Some(Value::String("结尾的注释".into()));
    assert_eq!(r.value(comment, "name"), was);
    let new = Value::String("Changed".into());
    let params = serde_json::json!({"path": comment, "attr": "name", "value": new});
    r.reg
        .execute(&mut r.stage, &r.author, "attr.set", params)
        .unwrap();
    let after = export::export(&r.stage, &Default::default());
    let bytes = aep::encode_edits(&original, &before, &after, &ae_defs(&original)).unwrap();
    assert_eq!(open(&bytes).value(comment, "name"), Some(new));
    let count = |bytes: &[u8]| {
        let title = "结尾的注释".as_bytes();
        bytes.windows(title.len()).filter(|w| *w == title).count()
    };
    // Its text is twice in the list, and once in each of the two layers
    // showing the comp; the titles are left.
    assert_eq!(count(&original) - count(&bytes), 4);
    assert!(count(&bytes) > 0);
}

/// Published layer style properties (build_essential_styles.jsx): AE has them
/// on the layer, BAE on its styles. The values a layer gives them are what the
/// styles are drawn with there, they come back from a file BAE writes, and a
/// change goes into AE's own.
#[test]
fn published_layer_styles_go_both_ways() {
    use bae_interop_ae::{aep, export};
    use bae_model::layer_styles::{GROUPS, PRIM};
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "x.aep").unwrap();
        let mut r = Run::new();
        let path = Path::new("x.aep");
        let report =
            bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        (r, report)
    };
    let id = |mn: &str| {
        let mut fields = GROUPS.iter().flat_map(|g| g.fields);
        fields.find(|f| f.match_name == mn).unwrap().id
    };
    let styles = PrimPath::new("/Styles").unwrap();
    let given = [
        ("Red", "ADBE R Channel Blend", Value::Bool(true)),
        (
            "Fill Opacity",
            "ADBE Layer Fill Opacity2",
            Value::Float(55.),
        ),
        ("Global Angle", "ADBE Global Angle2", Value::Float(77.)),
        ("Gradient Scale", "gradientFill/scale", Value::Float(120.)),
        (
            "Gradient Offset",
            "gradientFill/offset",
            Value::Vec2([25., 40.]),
        ),
        ("Knocks Out", "dropShadow/layerConceals", Value::Bool(true)),
        (
            "Shadow Angle",
            "dropShadow/localLightingAngle",
            Value::Float(12.),
        ),
        ("Shadow Distance", "dropShadow/distance", Value::Float(16.5)),
        ("Shadow Opacity", "dropShadow/opacity", Value::Float(33.)),
        (
            "Shadow Color",
            "dropShadow/color",
            Value::Color([0.9, 0.1, 0.3, 1.]),
        ),
        ("Shadow Mode", "dropShadow/mode2", Value::Int(7)),
    ];
    let same = |a: &Value, b: &Value| match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-6,
        _ => match (a, b) {
            (Value::Color(a), Value::Color(b)) => {
                a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
            }
            _ => a == b,
        },
    };
    let check = |what: &str, bytes: &[u8], angle: f64| {
        let (r, report) = open(bytes);
        let odd: Vec<_> = report.of(EntryKind::Property).collect();
        assert!(odd.is_empty(), "{what}: {odd:#?}");
        let listed = bae_model::essential::properties(&r.stage, &styles);
        assert_eq!(listed.len(), given.len(), "{what}");
        // As "set" shows the comp half a second in.
        let main = PrimPath::new("/Main").unwrap();
        let time = Time(Time::FLICKS_PER_SECOND / 2);
        let main = bae_anim::evaluate_comp(&r.stage, &main, time).unwrap();
        let shown = |layer: &str| {
            let layer = main.layers.iter().find(|l| l.path.name() == layer).unwrap();
            match &layer.source {
                bae_anim::LayerSource::Comp { nested, .. } => nested.clone().unwrap(),
                _ => panic!(),
            }
        };
        let (set, plain) = (shown("set"), shown("plain"));
        for (p, (name, mn, value)) in listed.iter().zip(&given) {
            assert_eq!((p.name.as_str(), p.target.name()), (*name, PRIM), "{what}");
            assert_eq!(p.attr, bae_model::effect::param_attr(id(mn)), "{what}");
            let layer = p.target.parent().unwrap();
            let drawn = |comp: &bae_anim::EvaluatedComp| {
                let layer = comp.layers.iter().find(|l| l.path == layer).unwrap();
                let params = &layer.layer_styles.as_ref().unwrap().params;
                params[&format!("{:04}", id(mn))].clone()
            };
            let value = match *name {
                "Shadow Angle" => &Value::Float(angle),
                _ => value,
            };
            assert!(
                same(&drawn(&set), value),
                "{what}: {name} {:?}",
                drawn(&set)
            );
            // The comp's own where the layer gives none.
            assert!(
                !same(&drawn(&plain), value) || *name == "Knocks Out",
                "{what}: {name}"
            );
        }
        r
    };
    let original = fixture_bytes("essential_styles");
    let mut r = check("AE's", &original, 12.);
    let defs = ae_defs(&original);
    let before = export::export(&r.stage, &Default::default());
    check("written anew", &aep::encode(&before, &defs).unwrap(), 12.);
    let listed = bae_model::essential::properties(&r.stage, &styles);
    let entry = listed.iter().find(|p| p.name == "Shadow Angle").unwrap();
    let params = serde_json::json!({"path": "/Main/layers/set", "attr": entry.override_attr(),
        "value": Value::Float(99.)});
    r.reg
        .execute(&mut r.stage, &r.author, "attr.set", params)
        .unwrap();
    let after = export::export(&r.stage, &Default::default());
    let edited = aep::encode_edits(&original, &before, &after, &defs).unwrap();
    check("changed", &edited, 99.);
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        let out = Path::new(&out);
        std::fs::write(out.join("essential_styles_edited.aep"), &edited).unwrap();
        let new = aep::encode(&after, &defs).unwrap();
        std::fs::write(out.join("essential_styles_new.aep"), new).unwrap();
    }
}

/// A list with groups and comments as AE saves it: what is in a group is in
/// it, and the values the layers give it are read (AE nests them by group).
#[test]
fn aep_essential_groups_and_comments() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "essential_groups");
    let not_read = |e: &&bae_interop_ae::ReportEntry| e.kind == EntryKind::Export;
    let lost: Vec<_> = report.entries.iter().filter(not_read).collect();
    assert!(lost.is_empty(), "{lost:#?}");
    let comp = |name: &str| {
        let named = |c: &&PrimPath| r.value(c.as_str(), "name") == Some(Value::String(name.into()));
        report.comps.iter().find(named).unwrap().clone()
    };
    let (kinds, main) = (comp("Kinds"), comp("Main"));
    let names = |at: &PrimPath| -> Vec<(String, String)> {
        let children = r.stage.children(at);
        let of = |p: &PrimPath| {
            let view = r.stage.prim(p).unwrap();
            let name = view.value("name").and_then(Value::as_str).unwrap();
            let ty = view.prim_type().unwrap().as_str().to_owned();
            (ty, name.to_owned())
        };
        children.iter().map(of).collect()
    };
    let entry = |ty: &str, name: &str| (ty.to_owned(), name.to_owned());
    let list = bae_model::essential::folder(&kinds).unwrap();
    assert_eq!(
        names(&list)[16..],
        [
            entry("EssentialGroup", "Look"),
            entry("EssentialGroup", "Empty"),
            entry("EssentialComment", "结尾的注释"),
        ]
    );
    let look = r.stage.children(&list)[16].clone();
    assert_eq!(
        names(&look),
        [
            entry("EssentialComment", "Pick a look"),
            entry("EssentialProperty", "Pic Opacity"),
        ]
    );
    let published = bae_model::essential::properties(&r.stage, &kinds);
    let own = published.iter().find(|p| p.name == "Pic Opacity").unwrap();
    let slider = published.iter().find(|p| p.name == "Slider").unwrap();
    for (layer, opacity, before) in [("plain", 20.0, None), ("set", 35.0, Some(12.5))] {
        let path = format!("{main}/layers/{layer}");
        let value = |p: &bae_model::essential::Property| r.value(&path, &p.override_attr());
        assert_eq!(value(own), Some(Value::Float(opacity)), "{layer}");
        assert_eq!(value(slider), before.map(Value::Float), "{layer}");
    }
}

/// A layer style (here a Drop Shadow, as the reader keeps one from an AE
/// file) is listed rather than left out of the new `.aep`; so is content
/// under a layer the writer does not know.
#[test]
fn layer_styles_and_unknown_layer_content_are_listed_as_not_writable() {
    use bae_interop_ae::aep::Unwritable;
    let mut r = Run::new();
    import_aep(&mut r, "t2");
    let mut doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("t2"));
    assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
    fn style(t: &mut bae_model::PrimTree) -> Option<String> {
        if t.spec.prim_type.as_ref().map(|p| p.as_str()) == Some("Layer") {
            let key =
                bae_interop_ae::names::encode_names(&["ADBE Layer Styles", "dropShadow/enabled"]);
            t.spec.attrs.insert(
                key.into(),
                bae_model::AttrSpec::with_value(Value::Float(1.)),
            );
            return Some(t.name.clone());
        }
        t.children.iter_mut().find_map(style)
    }
    let layer = doc.prims.iter_mut().find_map(style).unwrap();
    let listed = bae_interop_ae::aep::unwritable(&doc, &defs);
    let rest = bae_interop_ae::aep::without_unwritable(&doc, &defs);
    assert_eq!(bae_interop_ae::aep::unwritable(&rest, &defs), []);
    bae_interop_ae::aep::encode(&rest, &defs).unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].what, Unwritable::LayerStyles);
    assert!(
        listed[0].place.ends_with(&format!(" › {layer}")),
        "{listed:?}"
    );
    assert!(matches!(
        bae_interop_ae::aep::encode(&doc, &defs),
        Err(bae_interop_ae::Error::NotWritable(items)) if items == listed
    ));

    fn unknown(t: &mut bae_model::PrimTree) -> bool {
        if t.spec.prim_type.as_ref().map(|p| p.as_str()) == Some("Layer") {
            let tree = |name: &str, children| bae_model::PrimTree {
                name: name.into(),
                spec: Default::default(),
                children,
            };
            t.children.push(tree("tracks", vec![tree("a", vec![])]));
            return true;
        }
        t.children.iter_mut().any(unknown)
    }
    assert!(doc.prims.iter_mut().any(unknown));
    let listed = bae_interop_ae::aep::unwritable(&doc, &defs);
    let rest = bae_interop_ae::aep::without_unwritable(&doc, &defs);
    assert_eq!(bae_interop_ae::aep::unwritable(&rest, &defs), []);
    bae_interop_ae::aep::encode(&rest, &defs).unwrap();
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert_eq!(listed[1].what, Unwritable::LayerContent("tracks".into()));
}

/// Composition Settings from an AE project (t25): drop-frame timecode, the
/// resolution and the start timecode are read, and come back from BAE's own
/// `.aep`.
#[test]
fn comp_settings_are_read_and_round_trip_through_a_new_aep() {
    let mut r = Run::new();
    import_aep(&mut r, "t25");
    let comp = |name: &str| {
        let comps = PrimPath::new("/t25_aep").unwrap();
        r.stage
            .children(&comps)
            .into_iter()
            .find(|c| {
                r.stage.prim(c).and_then(|v| v.value("name").cloned())
                    == Some(Value::String(name.into()))
            })
            .unwrap_or_else(|| panic!("no comp {name}"))
    };
    let value = |name: &str, attr: &str| r.value(comp(name).as_str(), attr);
    for (name, drop_frame, resolution) in [
        ("df 29.97", true, [1., 1.]),
        ("ndf 29.97", false, [1., 1.]),
        ("df 59.94", true, [2., 2.]),
        ("half", false, [2., 2.]),
        ("quarter", false, [4., 4.]),
        ("custom", false, [3., 5.]),
    ] {
        assert_eq!(
            value(name, "drop_frame"),
            Some(Value::Bool(drop_frame)),
            "{name}"
        );
        assert_eq!(
            value(name, "resolution"),
            Some(Value::Vec2(resolution)),
            "{name}"
        );
    }
    let start = |name: &str| match value(name, "display_start_time") {
        Some(Value::Time(t)) => t.as_seconds(),
        other => panic!("{name}: {other:?}"),
    };
    // AE's 29.97 is 2997/100; BAE's 30000/1001 keeps the frame count.
    assert!((start("one hour df") - 107_892. * 1001. / 30_000.).abs() < 1e-6);
    assert_eq!(start("ten seconds"), 10.);
    // AE keeps it as 2167057 / 2^21 seconds.
    assert!((start("a frame past a second") - 31. / 30.).abs() < 1e-6);
    assert_fresh_aep_round_trip("t25");
}

/// What Composition Settings, the viewers and the timeline set on a comp, a
/// layer or a footage item exports without a report (a report item stops
/// "Save as AE project"): every comp attribute, every static layer
/// attribute of each kind, a footage item's guides. Reported still, by
/// name: content AE has that the writer does not write yet (an environment
/// layer, a 3D model layer's settings, per-character 3D text).
#[test]
fn every_comp_and_layer_setting_exports_without_a_report() {
    use bae_model::schema::{DefaultValue, LAYER_KINDS, attr_defs};
    use bae_model::{PrimType, ValueType};
    let mut stage = Stage::new();
    let reg = CommandRegistry::with_builtins();
    let me = AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, p: serde_json::Value| {
        reg.execute(&mut stage, &me, id, p.clone())
            .unwrap_or_else(|e| panic!("{id} {p}: {e}"));
    };
    let set = |run: &mut dyn FnMut(&str, serde_json::Value), path: &str, attr: &str, v: Value| {
        run(
            "attr.set",
            serde_json::json!({"path": path, "attr": attr, "value": v}),
        );
    };
    for (path, ty) in [
        ("/comps", "Folder"),
        ("/comps/C", "Comp"),
        ("/assets", "Folder"),
        ("/assets/S", "Asset"),
        ("/comps/C/layers", "Folder"),
    ] {
        run(
            "prim.create",
            serde_json::json!({"path": path, "prim_type": ty}),
        );
    }
    let changed = |d: &bae_model::schema::AttrDef| -> Option<Value> {
        Some(match d.value_type {
            ValueType::Bool => Value::Bool(!matches!(d.default, DefaultValue::Bool(true))),
            ValueType::Int => Value::Int(3),
            ValueType::Float => Value::Float(1.5),
            ValueType::Time => Value::Time(Time::from_seconds(1.)),
            ValueType::Color => Value::Color([0.1, 0.2, 0.3, 1.]),
            ValueType::FloatList => Value::FloatList(vec![0., 100.]),
            ValueType::Vec2 => Value::Vec2([2., 2.]),
            ValueType::Enum => Value::Enum((*d.options.last()?).into()),
            ValueType::String => Value::String("x".into()),
            ValueType::FrameRate => Value::FrameRate(FrameRate::new(24, 1)),
            _ => return None,
        })
    };
    for d in attr_defs(&PrimType::COMP) {
        if let Some(v) = changed(d) {
            set(&mut run, "/comps/C", d.name, v);
        }
    }
    for (attr, v) in [
        ("kind", Value::Enum("solid".into())),
        ("width", Value::Int(100)),
        ("height", Value::Int(100)),
        ("solid_color", Value::Color([1., 0., 0., 1.])),
        ("guides", Value::FloatList(vec![0., 10.])),
    ] {
        set(&mut run, "/assets/S", attr, v);
    }
    for kind in LAYER_KINDS {
        let path = format!("/comps/C/layers/{kind}");
        run(
            "prim.create",
            serde_json::json!({"path": path, "prim_type": "Layer"}),
        );
        set(&mut run, &path, "kind", Value::Enum((*kind).into()));
        for d in attr_defs(&PrimType::LAYER) {
            // Locked last: a locked layer takes no more edits.
            let skip = [
                "kind",
                "source",
                "parent",
                "track_matte_layer",
                "name",
                "locked",
                // AE's scripts cannot choose a model's animation (its files can, `aep/write.rs`):
                // this way to AE says so.
                "model:clip",
                "model:after_end",
            ];
            if (!d.kinds.is_empty() && !d.kinds.contains(kind))
                || d.animatable
                || skip.contains(&d.name)
            {
                continue;
            }
            if let Some(v) = changed(d).filter(|v| !matches!(v, Value::Time(_) | Value::Color(_))) {
                set(&mut run, &path, d.name, v);
            }
        }
        set(&mut run, &path, "locked", Value::Bool(true));
    }
    let doc = bae_interop_ae::export::export(&stage, &Default::default());
    assert!(doc.report.unsupported.is_empty(), "{:#?}", doc.report);
}

/// A `layer_styles` prim (BAE's layer styles) with `params` (`param:<id>`).
fn bae_styles(params: &[(u32, Value)]) -> bae_model::PrimTree {
    use bae_model::layer_styles as styles;
    let mut spec = bae_model::PrimSpec {
        prim_type: Some(bae_model::PrimType::EFFECT),
        ..Default::default()
    };
    let mut set = |k: String, v: Value| {
        spec.attrs
            .insert(k.into(), bae_model::AttrSpec::with_value(v));
    };
    set("match_name".into(), Value::String(styles::RENDER_ID.into()));
    set("name".into(), Value::String("Layer Styles".into()));
    for (id, v) in params {
        set(bae_model::effect::param_attr(*id), v.clone());
    }
    bae_model::PrimTree {
        name: styles::PRIM.into(),
        spec,
        children: vec![],
    }
}

/// BAE's layer styles a new `.aep` cannot carry are listed with their
/// layer, never left out: Blend If ranges in use of a PSD the layer does not
/// show, a parameter BAE's styles do not have. So is a prim under a layer the
/// writer does not know. A gradient and a Pattern Overlay read from AE go in.
#[test]
fn layer_styles_and_footage_a_new_aep_cannot_carry_are_listed() {
    use bae_interop_ae::aep::Unwritable;
    let mut r = Run::new();
    import_aep(&mut r, "t2");
    let mut doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("t2"));
    assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
    let gradient = Value::FloatList(vec![0., 1., 0., 0., 1., 1., 0., 0., 1., 1.]);
    fn layers(trees: &mut [bae_model::PrimTree], out: &mut Vec<*mut bae_model::PrimTree>) {
        for t in trees {
            if t.spec.prim_type.as_ref().map(|p| p.as_str()) == Some("Layer") {
                out.push(t);
            }
            layers(&mut t.children, out);
        }
    }
    let mut all = vec![];
    layers(&mut doc.prims, &mut all);
    // SAFETY: distinct prims of `doc`, used one at a time.
    let mut layer = |i: usize| unsafe { &mut *all[i] };
    let names: Vec<String> = (0..7)
        .map(|i| {
            let l = layer(i);
            l.spec.attrs["name"]
                .value
                .as_ref()
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    // Gradient Overlay and an Outer Glow in Gradient: written.
    layer(0).children.push(bae_styles(&[
        (800, Value::Bool(true)),
        (803, gradient.clone()),
        (300, Value::Bool(true)),
        (304, Value::Int(2)),
        (306, gradient.clone()),
    ]));
    // An Outer Glow in a single color: its gradient does not show.
    layer(1).children.push(bae_styles(&[
        (300, Value::Bool(true)),
        (306, gradient.clone()),
    ]));
    layer(2).children.push(bae_styles(&[
        (100, Value::Bool(true)),
        (9, Value::FloatList(vec![0.1; 32])),
    ]));
    layer(3).children.push(bae_styles(&[
        (100, Value::Bool(true)),
        (150, Value::Float(1.)),
    ]));
    // Blend If not in use (Use Source's Blend Ranges off): not listed.
    layer(6).children.push(bae_styles(&[
        (100, Value::Bool(true)),
        (8, Value::Bool(false)),
        (9, Value::FloatList(vec![0.1; 32])),
    ]));
    let pattern = bae_interop_ae::names::encode_names(&[
        "ADBE Layer Styles",
        "patternFill/enabled",
        "patternFill/opacity",
    ]);
    layer(4).spec.attrs.insert(
        pattern.into(),
        bae_model::AttrSpec::with_value(Value::Float(50.)),
    );
    layer(5).children.push(bae_model::PrimTree {
        name: "mystery".into(),
        spec: bae_model::PrimSpec {
            prim_type: Some(bae_model::PrimType::EFFECT),
            ..Default::default()
        },
        children: vec![],
    });
    fn footage(trees: &mut [bae_model::PrimTree]) -> Option<&mut bae_model::PrimTree> {
        trees.iter_mut().find_map(|t| {
            if t.spec.prim_type.as_ref().map(|p| p.as_str()) == Some("Asset")
                && t.spec.attrs.contains_key("file:original")
            {
                Some(t)
            } else {
                footage(&mut t.children)
            }
        })
    }
    let listed = bae_interop_ae::aep::unwritable(&doc, &defs);
    let rest = bae_interop_ae::aep::without_unwritable(&doc, &defs);
    assert_eq!(bae_interop_ae::aep::unwritable(&rest, &defs), []);
    bae_interop_ae::aep::encode(&rest, &defs).unwrap();
    let found = |what: &Unwritable, layer: usize| {
        listed
            .iter()
            .any(|n| &n.what == what && n.place.ends_with(&format!(" › {}", names[layer])))
    };
    for (what, at) in [
        (Unwritable::BlendIf, 2),
        (Unwritable::StyleParameter("Drop Shadow".into()), 3),
        (Unwritable::LayerContent("mystery".into()), 5),
    ] {
        assert!(found(&what, at), "{what:?} at {at:?}: {listed:#?}");
    }
    assert_eq!(listed.len(), 3, "{listed:#?}");
    assert!(matches!(
        bae_interop_ae::aep::encode(&doc, &defs),
        Err(bae_interop_ae::Error::NotWritable(items)) if items == listed
    ));
    // Without all that, for who saves it anyway: the rest is there.
    let rest = bae_interop_ae::aep::without_unwritable(&doc, &defs);
    assert_eq!(bae_interop_ae::aep::unwritable(&rest, &defs), []);
    let bytes = bae_interop_ae::aep::encode(&rest, &defs).unwrap();
    assert_eq!(bae_interop_ae::aep::missing(&rest, &bytes, true), None);
    assert_eq!(bae_interop_ae::aep::missing(&doc, &bytes, true), None);
    // t3's movie, as if it were one layer of a PSD file that is missing: AE
    // finds the layer by its name once the file is there again.
    let mut r = Run::new();
    import_aep(&mut r, "t3");
    let mut doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("t3"));
    let asset = footage(&mut doc.prims).expect("footage with a file");
    asset.spec.attrs.insert(
        bae_model::psd::LayerImage::KEY.into(),
        bae_model::AttrSpec::with_value(Value::Int(2)),
    );
    assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
    bae_interop_ae::aep::encode(&doc, &defs).unwrap();
}

/// A layer showing its footage's layer styles (a PSD layer's) gets a copy
/// of them as its own in the exported project, so a new `.aep` has them;
/// one whose own styles were removed (`layer_styles:use_source` off) does
/// not.
#[test]
fn layers_showing_their_footages_styles_export_them() {
    use bae_model::layer_styles as styles;
    let mut r = Run::new();
    import_aep(&mut r, "t2");
    let layer = r
        .stage
        .traverse()
        .into_iter()
        .find(|p| {
            r.stage.prim(p).is_some_and(|v| {
                v.is_a(&bae_model::PrimType::LAYER)
                    && v.value("source").and_then(Value::as_prim_ref).is_some()
            })
        })
        .expect("a layer with a source");
    let source = r
        .stage
        .prim(&layer)
        .unwrap()
        .value("source")
        .unwrap()
        .as_prim_ref()
        .unwrap()
        .clone();
    let styles_tree = bae_styles(&[(100, Value::Bool(true)), (103, Value::Float(40.))]);
    let edit = |r: &mut Run, op: bae_model::Op| {
        let author = r.author.clone();
        r.stage
            .transact(&author, "test", |tx| tx.apply(op))
            .unwrap();
    };
    edit(
        &mut r,
        bae_model::Op::RestorePrim {
            path: source.child(styles::PRIM).unwrap(),
            tree: styles_tree.clone(),
            index: None,
        },
    );
    let exported = |r: &Run| {
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        fn find(trees: &[bae_model::PrimTree], name: &str) -> Option<bae_model::PrimTree> {
            trees.iter().find_map(|t| {
                if t.spec.prim_type.as_ref().map(|p| p.as_str()) == Some("Layer")
                    && t.spec.attrs.get("name").and_then(|a| a.value.as_ref())
                        == Some(&Value::String(name.into()))
                {
                    Some(t.clone())
                } else {
                    find(&t.children, name)
                }
            })
        }
        let name = r.value(layer.as_str(), "name").unwrap();
        let t = find(&doc.prims, name.as_str().unwrap()).expect("the layer");
        t.children.into_iter().find(|c| c.name == styles::PRIM)
    };
    let copy = exported(&r).expect("the source's styles");
    // Exported as AE's numbers (BAE's switches are booleans).
    let number = |t: &bae_model::PrimTree, k: &str| {
        let v = t.spec.attrs[k].value.as_ref().unwrap();
        v.as_f64().or_else(|| v.as_bool().map(f64::from))
    };
    for k in ["param:0100", "param:0103"] {
        assert_eq!(number(&copy, k), number(&styles_tree, k), "{k}");
    }
    edit(
        &mut r,
        bae_model::Op::SetValue {
            path: layer.clone(),
            attr: styles::USE_SOURCE.into(),
            value: Some(Value::Bool(false)),
        },
    );
    assert!(exported(&r).is_none());
    // Neither that nor what BAE noted of a PSD's layer counts as lost.
    for (attr, value) in [
        ("psd:ignore_styles", Value::Bool(false)),
        ("psd:text", Value::String("(a text document)".into())),
        ("psd:text_origin", Value::Vec2([3., 4.])),
    ] {
        edit(
            &mut r,
            bae_model::Op::SetValue {
                path: source.clone(),
                attr: attr.into(),
                value: Some(value),
            },
        );
    }
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let lost: Vec<_> = (doc.report.unsupported.iter())
        .filter_map(|u| u.attr.as_deref())
        .filter(|a| a.starts_with("psd:") || *a == styles::USE_SOURCE)
        .collect();
    assert!(lost.is_empty(), "{lost:?}");
}

/// build_t28.jsx: each layer's Preserve Underlying Transparency, sampling
/// and frame blending (Frame Mix, Pixel Motion), on solids and pre-comp
/// layers, are read from AE's file and come back from BAE's own `.aep`.
#[test]
fn layer_switches_are_read_and_round_trip_through_a_new_aep() {
    let mut r = Run::new();
    import_aep(&mut r, "t28");
    let expected: &[(&str, bool, &str, &str)] = &[
        ("defaults", false, "bilinear", "off"),
        ("preserve", true, "bilinear", "off"),
        ("bicubic", false, "bicubic", "off"),
        ("frame mix", false, "bilinear", "frame_mix"),
        ("pixel motion", false, "bilinear", "pixel_motion"),
        ("pre-comp defaults", false, "bilinear", "off"),
        ("pre-comp frame mix", false, "bilinear", "frame_mix"),
        ("pre-comp pixel motion", false, "bilinear", "pixel_motion"),
        ("pre-comp all", true, "bicubic", "pixel_motion"),
        ("draft bicubic", false, "bicubic", "off"),
    ];
    let layers: Vec<PrimPath> = r
        .stage
        .traverse()
        .into_iter()
        .filter(|p| {
            r.stage
                .prim(p)
                .is_some_and(|v| v.is_a(&bae_model::PrimType::LAYER))
        })
        .collect();
    let mut seen = 0;
    for &(name, preserve, sampling, blending) in expected {
        let layer = layers
            .iter()
            .find(|p| r.value(p.as_str(), "name") == Some(Value::String(name.into())))
            .unwrap_or_else(|| panic!("layer {name}"));
        // Unset: the schema's default.
        let got = |attr: &str, default: Value| r.value(layer.as_str(), attr).unwrap_or(default);
        let off = Value::Bool(false);
        assert_eq!(
            got("preserve_transparency", off),
            Value::Bool(preserve),
            "{name}"
        );
        let (bilinear, none) = (Value::Enum("bilinear".into()), Value::Enum("off".into()));
        assert_eq!(
            got("sampling", bilinear),
            Value::Enum(sampling.into()),
            "{name}"
        );
        assert_eq!(
            got("frame_blending", none),
            Value::Enum(blending.into()),
            "{name}"
        );
        seen += 1;
    }
    assert_eq!(seen, expected.len());
    assert_fresh_aep_round_trip("t28");
}

/// build_t27.jsx: AE's layer styles become BAE's own when read (each style
/// added, on or off, the whole group off, values, a key and an expression)
/// and come back from BAE's own `.aep`.
#[test]
fn layer_styles_round_trip_through_a_new_aep() {
    assert_fresh_aep_round_trip("t27");
}

/// A Pattern Overlay read from AE is BAE's, and goes into a new `.aep`; so
/// does one a project has kept as AE's properties, as BAE did up to 0.2.3.
#[test]
fn a_pattern_overlay_goes_both_ways() {
    let ae = fixture_bytes("t27");
    let mut doc = bae_interop_ae::aep::read_aep(&ae, "t27.aep").unwrap();
    let pattern = |m: &[&str]| {
        let mut path = vec!["ADBE Layer Styles", "patternFill/enabled"];
        path.extend(m);
        bae_interop_ae::names::encode_names(&path)
    };
    fn first_layer(trees: &mut [bae_model::PrimTree]) -> Option<&mut bae_model::PrimTree> {
        trees.iter_mut().find_map(|t| {
            if t.spec.prim_type.as_ref().map(|p| p.as_str()) == Some("Layer") {
                Some(t)
            } else {
                first_layer(&mut t.children)
            }
        })
    }
    let layer = first_layer(&mut doc.prims).unwrap();
    for (k, v) in [
        (pattern(&[]), Value::Bool(true)),
        (pattern(&["patternFill/opacity"]), Value::Float(50.)),
    ] {
        layer
            .spec
            .attrs
            .insert(k.into(), bae_model::AttrSpec::with_value(v));
    }
    let dir = tempdir();
    let file = dir.join("t27.aep");
    let mut stage = Stage::new();
    let report = bae_interop_ae::open_document_into(&doc, &file, &mut stage, &|_| None).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let lost = |e: &&bae_interop_ae::ReportEntry| e.what.contains("patternFill");
    assert_eq!(report.entries.iter().find(lost).map(|e| &e.what), None);
    let styled = |p: &PrimPath| {
        let styles = p.child(bae_model::layer_styles::PRIM).ok()?;
        let opacity = stage.prim(&styles)?.value("param:1002")?.as_f64()?;
        (opacity == 50.).then_some(styles)
    };
    let styles = stage.traverse().iter().find_map(styled);
    let styles = styles.expect("a layer with the Pattern Overlay");
    let mut exported = bae_interop_ae::export::export(&stage, &Default::default());
    let written = |doc: &bae_interop_ae::Interchange| {
        let bytes = bae_interop_ae::aep::encode(doc, &ae_defs(&ae)).unwrap();
        bae_interop_ae::aep::read_aep(&bytes, "back.aep").unwrap()
    };
    let back = written(&exported);
    fn found(trees: &[bae_model::PrimTree], attr: &str) -> Option<Value> {
        trees.iter().find_map(|t| {
            let own = t.spec.attrs.get(attr).and_then(|a| a.value.clone());
            own.or_else(|| found(&t.children, attr))
        })
    }
    let opacity = pattern(&["patternFill/opacity"]);
    assert_eq!(found(&back.prims, &opacity), Some(Value::Float(50.)));
    // As 0.2.3 had it.
    let layer = styles.parent().unwrap();
    let name = stage.prim(&layer).unwrap().value("name").cloned();
    let old = first_layer(&mut exported.prims).unwrap();
    assert_eq!(old.spec.attrs["name"].value, name);
    for c in &mut old.children {
        c.spec.attrs.retain(|k, _| !k.starts_with("param:10"));
    }
    for (k, v) in [
        (pattern(&[]), Value::Bool(true)),
        (opacity.clone(), Value::Float(30.)),
    ] {
        old.spec
            .attrs
            .insert(k.into(), bae_model::AttrSpec::with_value(v));
    }
    let back = written(&exported);
    assert_eq!(found(&back.prims, &opacity), Some(Value::Float(30.)));
}

/// Photoshop's layer styles as AE keeps them when it imports the file as a
/// composition (build_psd_styles.jsx): the gradients are BAE's, with the stops
/// of color and of opacity and a skewed midpoint, and all of it comes back from
/// BAE's own `.aep`; nothing is left out.
#[test]
fn photoshop_layer_styles_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "psd_styles");
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("psd_styles"));
    assert_eq!(bae_interop_ae::aep::unwritable(&doc, &defs), []);
    let layers = PrimPath::new(&format!("{}/layers", report.comps[0])).unwrap();
    let gradient = |name: &str, id: u32| {
        let named = |l: &&PrimPath| r.value(l.as_str(), "name") == Some(Value::String(name.into()));
        let layer = (r.stage.children(&layers).iter().find(named).cloned()).unwrap();
        let styles = format!("{layer}/{}", bae_model::layer_styles::PRIM);
        match r.value(&styles, &bae_model::effect::param_attr(id)) {
            Some(Value::FloatList(v)) => v,
            other => panic!("{name}: {other:?}"),
        }
    };
    for (name, id) in [
        ("gradient overlay", 803),
        ("outer glow", 306),
        ("inner glow", 406),
    ] {
        let g = bae_model::gradient::GradientColors::from_style(&gradient(name, id));
        let near = |t: f64, wanted: [f64; 4]| {
            let [red, green, blue] = g.color_at(t);
            let got = [red, green, blue, g.alpha_at(t)];
            assert!(
                got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.01),
                "{name} at {t}: {got:?}, not {wanted:?}"
            );
        };
        near(0., [230. / 255., 30. / 255., 20. / 255., 1.]);
        near(1500. / 4096., [40. / 255., 200. / 255., 60. / 255., 0.752]);
        near(1., [20. / 255., 40. / 255., 240. / 255., 0.9]);
    }
    assert_fresh_aep_round_trip("psd_styles");
}

/// What AE takes from the PSD itself when it draws a layer's styles (the pattern, a
/// stroke's gradient, Blend If) is read from the file, where it is found.
#[test]
fn a_psds_pattern_stroke_gradient_and_blend_if_are_read_from_it() {
    use bae_model::layer_styles::{
        PATTERN_TILE, PRIM, Pattern, SOURCE_BLEND_RANGES, STROKE_GRADIENT,
    };
    let dir = tempdir();
    let psd = dir.join("styles.psd");
    let packed = include_bytes!("aep/psd_styles.psd.gz");
    let mut bytes = Vec::new();
    let mut packed = flate2::read::GzDecoder::new(&packed[..]);
    std::io::Read::read_to_end(&mut packed, &mut bytes).unwrap();
    std::fs::write(&psd, bytes).unwrap();
    let ae = fixture_bytes("psd_styles");
    let mut doc = bae_interop_ae::aep::read_aep(&ae, "psd_styles.aep").unwrap();
    fn assets(trees: &mut [bae_model::PrimTree], f: &mut impl FnMut(&mut bae_model::PrimSpec)) {
        for t in trees {
            f(&mut t.spec);
            assets(&mut t.children, f);
        }
    }
    let there = Value::String(psd.to_string_lossy().replace('\\', "/"));
    assets(&mut doc.prims, &mut |spec| {
        spec.attrs.remove("file:relative");
        if let Some(a) = spec.attrs.get_mut("file:original") {
            a.value = Some(there.clone());
        }
    });
    let mut stage = Stage::new();
    let file = dir.join("psd_styles.aep");
    bae_interop_ae::open_document_into(&doc, &file, &mut stage, &|_| None).unwrap();
    let all = stage.traverse();
    let of = |layer: &str, id: u32| {
        let named = |p: &&PrimPath| {
            let prim = stage.prim(p).unwrap();
            let name = prim.value("name").and_then(Value::as_str);
            prim.is_a(&bae_model::PrimType::LAYER) && name == Some(layer)
        };
        let styles = all.iter().find(named).unwrap().child(PRIM).unwrap();
        let attr = bae_model::effect::param_attr(id);
        stage.prim(&styles).and_then(|s| s.value(&attr).cloned())
    };
    let tile = of("pattern", PATTERN_TILE).unwrap();
    let tile = Pattern::from_value(&tile).unwrap();
    assert_eq!((tile.size, tile.angle), ([8, 8], 0.));
    assert_eq!(tile.pixels[..4], [40, 160, 90, 255]);
    assert_eq!(tile.pixels[16..20], [255; 4]);
    assert_eq!(of("pattern", 1004), Some(Value::Float(150.)));
    let Some(Value::FloatList(gradient)) = of("stroke", STROKE_GRADIENT) else {
        panic!("no gradient");
    };
    // Angle, type, reverse, align, scale, offset; from its end.
    assert_eq!(gradient[..7], [0., 1., 0., 1., 100., 0., 0.]);
    assert!((gradient[9] - 20. / 255.).abs() < 1e-6, "{gradient:?}");
    assert!(of("blend if", SOURCE_BLEND_RANGES).is_some());
    assert_eq!(of("outer glow", STROKE_GRADIENT), None);
    // They are the file's, no loss for a new project.
    let model = bae_interop_ae::export::export(&stage, &Default::default());
    let lost = bae_interop_ae::aep::unwritable(&model, &ae_defs(&ae));
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(lost, []);
}

/// With `BAE_T27_SCRIPT_EXPORT` (t27 exported by the script bridge,
/// `bridges/ae/bae-export.jsx`, run in AE), the layer styles BAE takes over
/// from it are those it takes over from t27's `.aep`: each layer's styles,
/// whether they and the group are on, their values, keys and expressions.
/// Without the variable it checks nothing (the export is AE's).
#[test]
fn layer_styles_from_the_script_bridge_are_those_of_the_aep() {
    let Some(json) = std::env::var_os("BAE_T27_SCRIPT_EXPORT") else {
        return;
    };
    fn numbers(v: &Value) -> Vec<f64> {
        match v {
            Value::Bool(b) => vec![f64::from(u8::from(*b))],
            Value::Color(c) => c.to_vec(),
            Value::Vec2(p) => p.to_vec(),
            Value::Vec3(p) => p.to_vec(),
            Value::FloatList(l) => l.clone(),
            v => v.as_f64().into_iter().collect(),
        }
    }
    use std::collections::BTreeMap;
    type Styles = BTreeMap<String, BTreeMap<String, (Vec<f64>, Vec<Vec<f64>>, Option<String>)>>;
    let styles = |r: &Run| -> Styles {
        let mut out = BTreeMap::new();
        for p in r.stage.traverse() {
            let Some(v) = r.stage.prim(&p) else { continue };
            if !v.is_a(&bae_model::PrimType::LAYER) {
                continue;
            }
            let Some(Value::String(name)) = r.value(p.as_str(), "name") else {
                continue;
            };
            let s = p.child(bae_model::layer_styles::PRIM).unwrap();
            let Some(sv) = r.stage.prim(&s) else { continue };
            let mut attrs = BTreeMap::new();
            for k in sv.attr_names() {
                if !(k.starts_with("param:") || k == "enabled") {
                    continue;
                }
                let Some(a) = sv.attr(k) else { continue };
                let value = a.value.as_ref().map(numbers).unwrap_or_default();
                let keys = a.keyframes.values().map(|k| numbers(&k.value)).collect();
                let expr = a.expression.as_ref().map(|e| e.source.clone());
                attrs.insert(k.to_string(), (value, keys, expr));
            }
            out.insert(name, attrs);
        }
        out
    };
    let mut aep = Run::new();
    import_aep(&mut aep, "t27");
    let mut script = Run::new();
    script.import(Path::new(&json));
    let (theirs, ours) = (styles(&aep), styles(&script));
    assert_eq!(theirs.len(), 9, "{:?}", theirs.keys());
    // Blending Options' nine parameters, at least, on every layer.
    assert!(theirs.values().all(|a| a.len() > 9), "{theirs:?}");
    assert_eq!(
        theirs.keys().collect::<Vec<_>>(),
        ours.keys().collect::<Vec<_>>()
    );
    let close = |a: &[f64], b: &[f64]| {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    };
    let mut errors = vec![];
    for (layer, a) in &theirs {
        let b = &ours[layer];
        for (k, (v, keys, expr)) in a {
            match b.get(k) {
                Some((w, keys2, expr2))
                    if close(v, w)
                        && keys.len() == keys2.len()
                        && keys.iter().zip(keys2).all(|(x, y)| close(x, y))
                        && expr == expr2 => {}
                other => errors.push(format!("{layer} {k}: {:?} != {other:?}", (v, keys, expr))),
            }
        }
        for k in b.keys().filter(|k| !a.contains_key(*k)) {
            errors.push(format!("{layer} {k}: only from the script"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

const ANCHOR: &str = "transform:anchor_point";

/// `got` is AE's `want`; a value left out is BAE's default, 0, 0, 0.
fn assert_point(got: Option<Value>, want: [f64; 3], what: &str) {
    let got = match got {
        None => [0.0; 3],
        Some(Value::Vec3(got)) => got,
        other => panic!("{what}: {other:?}"),
    };
    let close = got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6);
    assert!(close, "{what}: {got:?}, AE has {want:?}");
}

/// The layers of build_t33.jsx in folder `root` have AE's anchor points.
fn assert_t33_anchor_points(r: &Run, root: &str) {
    for (layer, want) in [
        ("Nulls/layers/default", [0.0, 0.0, 0.0]),
        ("Nulls/layers/set", [730.5, 475.5, 0.0]),
        ("Nulls/layers/solid_child", [10.0, 5.0, 0.0]),
        ("Nulls/layers/text_child", [0.0; 3]),
        ("Nulls/layers/wide", [60.0, 30.0, 0.0]),
        ("Nulls/layers/expression", [25.0, 75.0, 0.0]),
        ("Nulls/layers/separated", [15.0, 5.0, 0.0]),
        ("Nulls/layers/3d", [40.0, 60.0, -80.0]),
        ("Small/layers/inner_null", [12.0, 34.0, 0.0]),
        ("Small/layers/inner_solid", [6.0, 12.0, 0.0]),
        ("Small/layers/inner_text", [7.0, -9.0, 0.0]),
        ("Kinds/layers/solid", [20.0, 30.0, 0.0]),
        ("Kinds/layers/adjustment", [40.0, 50.0, 0.0]),
        ("Kinds/layers/pre-comp", [32.0, 90.0, 0.0]),
        ("Kinds/layers/placeholder", [64.0, 36.0, 0.0]),
        ("Kinds/layers/text", [11.0, -22.0, 0.0]),
        ("Kinds/layers/box_text", [13.0, -26.0, 0.0]),
        ("Kinds/layers/shape", [17.0, 23.0, 0.0]),
    ] {
        assert_point(r.value(&format!("{root}/{layer}"), ANCHOR), want, layer);
    }
    // A camera's and a light's is their point of interest.
    for (layer, want) in [
        ("camera", [600.0, 300.0, 25.0]),
        ("light", [610.0, 310.0, 35.0]),
    ] {
        let path = format!("{root}/Kinds/layers/{layer}");
        assert_point(r.value(&path, "transform:point_of_interest"), want, layer);
    }
    let keyed = PrimPath::new(&format!("{root}/Nulls/layers/keyed")).unwrap();
    let keyed = r.stage.prim(&keyed).unwrap();
    let keys: Vec<_> = keyed.attr(ANCHOR).unwrap().keyframes.values().collect();
    let [first, second] = keys.as_slice() else {
        panic!("{keys:?}");
    };
    for (got, want, what) in [
        (Some(first.value.clone()), [10.0, 20.0, 0.0], "first key"),
        (Some(second.value.clone()), [110.0, 70.0, 0.0], "second key"),
        (
            first.spatial_out.map(Value::Vec3),
            [30.0, -10.0, 0.0],
            "tangent out",
        ),
        (
            second.spatial_in.map(Value::Vec3),
            [-20.0, 15.0, 0.0],
            "tangent in",
        ),
    ] {
        assert_point(got, want, what);
    }
}

/// build_t33.jsx: every kind of layer's anchor point is AE's value (a null's
/// is stored as a fraction of its solid's size, like the other layers with a
/// source; text, shapes, cameras and lights in pixels), also with keyframes,
/// an expression, separated dimensions and as an Essential Property, and
/// comes back from BAE's own `.aep`.
#[test]
fn anchor_points_of_every_layer_kind_are_aes() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t33");
    assert_t33_anchor_points(&r, "/t33_aep");
    // The anchor points a pre-comp layer overrides.
    let overridden = |r: &Run, root: &str| {
        let small = PrimPath::new(&format!("{root}/Small")).unwrap();
        let published = bae_model::essential::properties(&r.stage, &small);
        assert_eq!(published.len(), 3);
        for p in published {
            let want = match p.name.as_str() {
                "Null Anchor" => [21.0, 43.0, 0.0],
                "Solid Anchor" => [18.0, 27.0, 0.0],
                _ => [-5.0, 8.0, 0.0],
            };
            let layer = format!("{root}/Instance/layers/instance");
            assert_point(r.value(&layer, &p.override_attr()), want, &p.name);
        }
    };
    overridden(&r, "/t33_aep");
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let bytes = bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes("t33"))).unwrap();
    // For After Effects to read back (tools/ae/aep_check).
    let keep = std::env::var_os("BAE_NEW_AEP_OUT").map(std::path::PathBuf::from);
    let dir = keep.clone().unwrap_or_else(tempdir);
    let file = dir.join("t33_anchors_bae.aep");
    std::fs::write(&file, bytes).unwrap();
    let mut back = Run::new();
    let again = back.import(&file);
    let root = if again.folder == report.folder {
        report.folder.to_string()
    } else {
        format!("{}{}", again.folder, report.folder)
    };
    assert_t33_anchor_points(&back, &root);
    overridden(&back, &root);
    if keep.is_none() {
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// build_t34.jsx: layers stretched after they were animated keep their keys in
/// a time base of their own. Every key and marker, set at 0.4 s and 2 s of
/// the unstretched layer, is there in layer time (AE's comp times 0.6 and 3
/// at 150 %, 0.32 and 1.6 at 80 %, -0.6 and -3 at -150 %), read from AE's
/// file and from BAE's own.
#[test]
fn keys_of_stretched_layers_are_where_ae_has_them() {
    fn check(r: &Run, report: &ImportReport) {
        assert_eq!(report.comps.len(), 4);
        for comp in &report.comps {
            let (mut animated, mut markers) = (0, Vec::new());
            let mut todo = vec![comp.clone()];
            while let Some(p) = todo.pop() {
                let v = r.stage.prim(&p).unwrap();
                for attr in v.attr_names() {
                    let keys = r.keys(p.as_str(), attr);
                    if keys.is_empty() {
                        continue;
                    }
                    animated += 1;
                    let times: Vec<f64> = keys.iter().map(|t| t.as_seconds()).collect();
                    let close = times.len() == 2
                        && (times[0] - 0.4).abs() < 1e-4
                        && (times[1] - 2.0).abs() < 1e-4;
                    assert!(close, "{p} {attr}: {times:?}");
                }
                if v.prim_type() == Some(&bae_model::PrimType::MARKER) {
                    markers.push(v.value("time").and_then(Value::as_time).unwrap());
                }
                todo.extend(r.stage.children(&p));
            }
            // Position, Opacity, the mask's path, Source Text.
            assert_eq!(animated, 4, "{comp}");
            markers.sort();
            let times: Vec<f64> = markers.iter().map(|t| t.as_seconds()).collect();
            assert_eq!(times.len(), 2, "{comp}");
            assert!((times[0] - 0.4).abs() < 1e-4 && (times[1] - 2.0).abs() < 1e-4);
        }
    }
    let mut r = Run::new();
    let report = import_aep(&mut r, "t34");
    check(&r, &report);
    // At comp time 1 s the 150 % layer is 1/6 of the way (AE).
    let comp = report
        .comps
        .iter()
        .find(|c| r.value(c.as_str(), "name") == Some(Value::String("150".into())))
        .unwrap();
    let evaluated = bae_anim::evaluate_comp(&r.stage, comp, Time::ONE_SECOND).unwrap();
    let solid = evaluated
        .layers
        .iter()
        .find(|l| &*l.name == "solid")
        .unwrap();
    let x = solid.transform.position.x;
    assert!((x - (50.0 + 350.0 / 6.0)).abs() < 0.01, "{x}");
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let bytes = bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes("t34"))).unwrap();
    let dir = tempdir();
    let file = dir.join("t34_bae.aep");
    std::fs::write(&file, bytes).unwrap();
    let mut back = Run::new();
    let again = back.import(&file);
    check(&back, &again);
    std::fs::remove_dir_all(&dir).ok();
}

/// build_switch_keys.jsx: keyframes of switches, menus and whole numbers
/// (camera Depth of Field and Iris Shape, a light's Falloff, text path
/// options, a selector's Mode, Lock Dimensions and Random Seed) come in, with
/// no report line, hold until the next key as in AE, and come back from
/// BAE's own `.aep`.
#[test]
fn keyframes_of_switches_and_menus_are_aes() {
    use bae_anim::LightFalloff;
    fn check(r: &Run, report: &ImportReport) {
        let dropped: Vec<_> = report.of(EntryKind::Property).collect();
        assert!(dropped.is_empty(), "{dropped:#?}");
        for (t, late) in [(0.5, false), (1.5, true)] {
            let time = Time::from_seconds(t);
            let ec = bae_anim::evaluate_comp(&r.stage, &report.comps[0], time).unwrap();
            assert!(ec.errors.is_empty(), "{:?}", ec.errors);
            let layer = |name: &str| ec.layers.iter().find(|l| &*l.name == name).unwrap();
            let camera = layer("camera").camera.as_ref().unwrap();
            assert_eq!(camera.depth_of_field, late);
            assert_eq!(camera.iris.shape, if late { 5 } else { 1 });
            let light = layer("light").light.as_ref().unwrap();
            let falloff = if late {
                LightFalloff::InverseSquareClamped
            } else {
                LightFalloff::None
            };
            assert_eq!(light.falloff, falloff);
            let text = layer("text");
            let path = text.text_path.as_ref().unwrap();
            assert_eq!(
                (path.reverse, path.perpendicular, path.force_alignment),
                (late, !late, late)
            );
            let selectors = &text.text_animators[0].children;
            let get = |i: usize, attr: &str| selectors[i].get(attr).cloned();
            let token = |i: usize| get(i, "mode").and_then(|v| v.as_str().map(str::to_owned));
            let (range, wiggly) = if late {
                ("subtract", "difference")
            } else {
                ("add", "intersect")
            };
            assert_eq!(token(0).as_deref(), Some(range));
            assert_eq!(token(1).as_deref(), Some(wiggly));
            assert_eq!(get(1, "lock_dimensions"), Some(Value::Bool(late)));
            if late {
                let seed = |i: usize| get(i, "random_seed").and_then(|v| v.as_f64());
                assert_eq!((seed(0), seed(1)), (Some(8.0), Some(7.0)));
            }
        }
    }
    let mut r = Run::new();
    let report = import_aep(&mut r, "switch_keys");
    check(&r, &report);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("switch_keys"));
    let bytes = bae_interop_ae::aep::encode(&doc, &defs).unwrap();
    let keep = std::env::var_os("BAE_NEW_AEP_OUT").map(std::path::PathBuf::from);
    let dir = keep.clone().unwrap_or_else(tempdir);
    let file = dir.join("switch_keys_bae.aep");
    std::fs::write(&file, bytes).unwrap();
    let mut back = Run::new();
    let again = back.import(&file);
    check(&back, &again);
    if keep.is_none() {
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// build_point_speed.jsx: anchor points and effect points with eased
/// keyframes, on sources and comps whose width is not their height, move as in
/// AE (it keeps their speeds as fractions of the height), also from BAE's own
/// `.aep`. Values from AE.
#[test]
fn eased_anchor_and_effect_points_move_as_in_ae() {
    fn check(r: &Run, report: &ImportReport) {
        let layers = |name: &str| {
            let folder = report.comps.iter().find_map(|c| {
                let layers = c.child("layers").unwrap();
                r.stage
                    .children(&layers)
                    .into_iter()
                    .find(|l| r.value(l.as_str(), "name") == Some(Value::String(name.to_owned())))
            });
            folder.unwrap_or_else(|| panic!("no layer {name}"))
        };
        let effect = |layer: &str, n: usize| {
            let effects = layers(layer).child("effects").unwrap();
            r.stage.children(&effects)[n].clone()
        };
        const ANCHOR: &str = "transform:anchor_point";
        let cases = [
            (
                layers("wide"),
                ANCHOR,
                50.0,
                [66.8957560193889, 34.029959377425, 0.0],
                [122.624598490661, 69.4269907796787, 0.0],
            ),
            (
                effect("wide", 0),
                "param:0001",
                100.0,
                [89.7165023678538, 42.4291255919634, 0.0],
                [202.64185318612, 70.66046329653, 0.0],
            ),
            (
                effect("wide", 1),
                "param:0001",
                40.0,
                [32.5500161257999, 29.0200064503199, 43.5300096754799],
                [91.418579097492, 52.5674316389968, 78.8511474584952],
            ),
            (
                layers("tall"),
                ANCHOR,
                200.0,
                [29.2504338970897, 116.252169485449, 24.0630423713621],
                [73.5150993859042, 337.575496929521, 79.3938742323802],
            ),
            // AE shows 100 here, yet moves the point by 100 heights a second
            // (text and shape layers only).
            (
                effect("text", 0),
                "param:0001",
                20_000.0,
                [136.842689924393, 78.4213449621964, 0.0],
                [140.750574942162, 80.375287471081, 0.0],
            ),
        ];
        for (prim, attr, speed, early, late) in cases {
            let spec = r.stage.prim(&prim).unwrap().attr(attr).cloned().unwrap();
            let first = spec.keyframes.values().next().unwrap();
            assert!(
                (first.ease_out[0].speed - speed).abs() < 1e-6,
                "{prim} {attr}: speed {}, want {speed}",
                first.ease_out[0].speed
            );
            for (t, ae) in [(0.25, early), (0.6, late)] {
                let time = Time::from_seconds(t);
                let v = bae_anim::evaluate_attribute(&r.stage, &prim, attr, time).unwrap();
                let got = match v {
                    Value::Vec2([x, y]) => [x, y, 0.0],
                    Value::Vec3(p) => p,
                    other => panic!("{other:?}"),
                };
                assert!(
                    got.iter().zip(ae).all(|(g, a)| (g - a).abs() < 0.02),
                    "{prim} {attr} at {t}: {got:?}, AE {ae:?}"
                );
            }
        }
    }
    let mut r = Run::new();
    let report = import_aep(&mut r, "point_speed");
    check(&r, &report);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("point_speed"));
    let dir = tempdir();
    let file = dir.join("point_speed_bae.aep");
    std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
    let mut back = Run::new();
    let again = back.import(&file);
    check(&back, &again);
    if let Some(keep) = std::env::var_os("BAE_NEW_AEP_OUT").map(std::path::PathBuf::from) {
        std::fs::copy(&file, keep.join("point_speed_bae.aep")).unwrap();
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// build_collapsed_points.jsx: AE keeps the effect points of a pre-comp layer
/// as fractions of the pre-comp's size, and of the comp's when the layer is
/// collapsed. They come in with AE's numbers, and come back from BAE's own
/// `.aep`. Values from AE.
#[test]
fn effect_points_of_collapsed_pre_comps_are_aes() {
    fn check(r: &Run, report: &ImportReport) {
        let mut seen = 0;
        for comp in &report.comps {
            for layer in r.stage.children(&comp.child("layers").unwrap()) {
                let Some(Value::String(name)) = r.value(layer.as_str(), "name") else {
                    continue;
                };
                if !["collapsed", "plain"].contains(&name.as_str()) {
                    continue;
                }
                seen += 1;
                let collapsed = r.value(layer.as_str(), "collapse_transformation");
                assert_eq!(collapsed == Some(Value::Bool(true)), name == "collapsed");
                let effects = r.stage.children(&layer.child("effects").unwrap());
                let point = |n: usize| {
                    let view = r.stage.prim(&effects[n]).unwrap();
                    view.attr("param:0001").cloned().unwrap()
                };
                let keys: Vec<_> = point(0)
                    .keyframes
                    .values()
                    .map(|k| k.value.clone())
                    .collect();
                let still = point(1).value.unwrap();
                for (v, ae) in keys.iter().chain([&still]).zip([
                    [300.0, 120.0],
                    [1200.0, 700.0],
                    [1500.0, 90.0],
                ]) {
                    let Value::Vec2([x, y]) = v else {
                        panic!("{v:?}")
                    };
                    let near = (x - ae[0]).abs() < 1e-3 && (y - ae[1]).abs() < 1e-3;
                    assert!(near, "{name}: {v:?}, AE {ae:?}");
                }
            }
        }
        assert_eq!(seen, 2);
    }
    let mut r = Run::new();
    let report = import_aep(&mut r, "collapsed_points");
    check(&r, &report);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("collapsed_points"));
    let dir = tempdir();
    let file = dir.join("collapsed_points_bae.aep");
    std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
    let mut back = Run::new();
    let again = back.import(&file);
    check(&back, &again);
    if let Some(keep) = std::env::var_os("BAE_NEW_AEP_OUT").map(std::path::PathBuf::from) {
        std::fs::copy(&file, keep.join("collapsed_points_bae.aep")).unwrap();
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A project moved together with its footage: AE says where a file is from
/// the project's folder. Another of its name near the project is not it, and
/// does not make BAE give up.
#[test]
fn footage_beside_the_project_is_found() {
    let dir = std::fs::canonicalize(tempdir()).unwrap();
    let project = dir.join("moved/real_size.aep");
    // AE recorded `…/bae-aep-fixtures/sized.png`, next to the project.
    for (folder, byte) in [("moved", 1u8), ("bae-aep-fixtures", 2)] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join("sized.png"), vec![byte; 738]).unwrap();
    }
    std::fs::write(&project, fixture_bytes("real_size")).unwrap();
    let mut r = Run::new();
    let report = r.import(&project);
    assert_eq!(report.counts.footage_found, 1, "{report:#?}");
    let beside = bae_model::asset::to_slash(&dir.join("moved/sized.png"));
    assert!(
        report
            .assets
            .iter()
            .any(|a| r.value(a.as_str(), "file:original") == Some(Value::String(beside.clone())))
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// A project moved with its footage, two files of one name in their own
/// folders (sequences often start with `0001.png`): the folder tells which is
/// which. Where it does not, none is taken for the other.
#[test]
fn moved_files_of_one_name_are_told_apart_by_their_folders() {
    let gone = "/nonexistent/disk/film";
    let dir = std::fs::canonicalize(tempdir()).unwrap();
    let (project, film) = (dir.join("film/film.aep"), dir.join("film"));
    for folder in ["run", "walk"] {
        std::fs::create_dir_all(film.join(folder)).unwrap();
        std::fs::write(film.join(folder).join("frame_5.png"), b"png").unwrap();
    }
    let at = |folder: &str| bae_model::asset::to_slash(&film.join(folder).join("frame_5.png"));
    let old = |folder: &str| format!("{gone}/{folder}/frame_5.png");
    for (recorded, found) in [
        // Both moved with the project.
        ([old("run"), old("walk")], [at("run"), at("walk")]),
        // One was found and saved since; the other is the same file.
        ([at("run"), old("run")], [at("run"), at("run")]),
        ([at("walk"), old("run")], [at("walk"), at("run")]),
        // Two folders of the same name: which of them is here?
        ([old("a/run"), old("b/run")], [old("a/run"), old("b/run")]),
        // Beside the project, not in a folder of the recorded name.
        ([old("run"), old("jump")], [at("run"), old("jump")]),
    ] {
        let mut r = Run::new();
        let report = import_aep(&mut r, "sequences");
        let sequence = |a: &&PrimPath, is: bool| {
            let numbered = r.value(a.as_str(), "sequence:pattern").is_some();
            let listed = r.value(a.as_str(), "ae:footage_source").is_some();
            numbered == is && !listed
        };
        let one = |is| report.assets.iter().find(|a| sequence(a, is)).unwrap();
        let assets = [one(true).clone(), one(false).clone()];
        let changes = assets.iter().zip(&recorded);
        let changes: Vec<_> = changes.map(|(a, f)| (a.clone(), f.clone())).collect();
        r.stage
            .transact(&r.author, "Footage", |tx| {
                changes.into_iter().try_for_each(|(path, file)| {
                    tx.apply(bae_model::Op::SetValue {
                        path,
                        attr: "file:original".into(),
                        value: Some(Value::String(file)),
                    })
                })
            })
            .unwrap();
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let bytes = bae_interop_ae::aep::encode(&doc, &|_: &str| None).unwrap();
        std::fs::write(&project, bytes).unwrap();

        let mut back = Run::new();
        let report = back.import(&project);
        let files: Vec<_> = report
            .assets
            .iter()
            .filter_map(|a| match back.value(a.as_str(), "file:original") {
                Some(Value::String(f)) if f.ends_with("frame_5.png") => Some(f),
                _ => None,
            })
            .collect();
        let sorted = |mut l: Vec<String>| {
            l.sort();
            l
        };
        assert_eq!(sorted(files), sorted(found.to_vec()), "{recorded:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// build_real_size.jsx: the project says when AE last read a footage file and
/// how long it was. A file of another length by now is kept as the project
/// knew it, so that it is found changed and read again in the background;
/// opening the project reads no footage. A copy, with another time only, is
/// the same file.
#[test]
fn footage_that_changed_since_is_found() {
    const LENGTH: usize = 738;
    let dir = tempdir();
    let file = dir.join("real_size.aep");
    std::fs::write(&file, fixture_bytes("real_size")).unwrap();
    for (bytes, changed) in [(LENGTH, false), (LENGTH + 5, true)] {
        std::fs::write(dir.join("sized.png"), vec![0; bytes]).unwrap();
        let mut r = Run::new();
        let report = r.import(&file);
        assert_eq!(report.counts.footage_found, 1);
        let item = report
            .assets
            .iter()
            .find(|a| r.value(a.as_str(), "name") == Some(Value::String("sized.png".into())))
            .expect("the picture");
        let expected: &[PrimPath] = if changed {
            std::slice::from_ref(item)
        } else {
            &[]
        };
        assert_eq!(report.changed_footage, expected, "{bytes} bytes");
        let number = |attr: &str| match r.value(item.as_str(), attr) {
            Some(Value::Int(v)) => v,
            other => panic!("{attr}: {other:?}"),
        };
        assert_eq!(number("file:size"), LENGTH as i64);
        // The recorded time is in whole seconds; an unchanged file has its own.
        let modified = std::fs::metadata(dir.join("sized.png")).unwrap().modified();
        let now = modified
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        assert_eq!(number("file:mtime") == now.as_millis() as i64, !changed);
        assert_eq!((number("width"), number("height")), (300, 200));
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// build_tracking.jsx: Tracking Type (Before & After, Before, After, and with
/// keyframes, which hold) and a Range Selector counting by index with a
/// keyframed Offset come in, with no report line, and come back from BAE's own
/// `.aep`. `bae-text` has where AE draws them.
#[test]
fn tracking_types_and_index_offsets_are_aes() {
    fn check(r: &Run, report: &ImportReport) {
        let dropped: Vec<_> = report.of(EntryKind::Property).collect();
        assert!(dropped.is_empty(), "{dropped:#?}");
        let at = |name: &str, t: f64| {
            let time = Time::from_seconds(t);
            let ec = bae_anim::evaluate_comp(&r.stage, &report.comps[0], time).unwrap();
            let layer = ec.layers.iter().find(|l| &*l.name == name).unwrap();
            let animator = &layer.text_animators[0];
            let kind = animator
                .get("animator:tracking_type")
                .and_then(Value::as_str);
            let offset = animator.children[0].f64("offset").unwrap_or(0.0);
            (kind.map(str::to_owned), offset)
        };
        for (name, t, kind) in [
            ("before", 0.0, "before"),
            ("after", 0.0, "after"),
            ("keys", 0.5, "before"),
            ("keys", 1.0, "after"),
        ] {
            assert_eq!(at(name, t).0.as_deref(), Some(kind), "{name} at {t}");
        }
        let both = at("both", 0.0).0;
        assert!(both.is_none_or(|k| k == "before_and_after"));
        assert_eq!([0.0, 0.5, 1.0].map(|t| at("offset", t).1), [0.0, 2.0, 4.0]);
    }
    let mut r = Run::new();
    let report = import_aep(&mut r, "tracking");
    check(&r, &report);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("tracking"));
    let dir = tempdir();
    let file = dir.join("tracking_bae.aep");
    std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
    let mut back = Run::new();
    let again = back.import(&file);
    check(&back, &again);
    if let Some(keep) = std::env::var_os("BAE_NEW_AEP_OUT").map(std::path::PathBuf::from) {
        std::fs::copy(&file, keep.join("tracking_bae.aep")).unwrap();
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// build_wiggle_transform.jsx: AE's Wiggle Transform (its matchName says
/// Wiggler) and Wiggle Paths (Roughen) come in as themselves, with all their
/// settings and no report line, and come back from BAE's own `.aep`.
/// `bae-vector` has where AE draws them.
#[test]
fn wiggle_transforms_import_and_round_trip() {
    fn check(r: &Run, report: &ImportReport) {
        let dropped: Vec<_> = report.of(EntryKind::Property).collect();
        assert!(dropped.is_empty(), "{dropped:#?}");
        let at = |name: &str, t: f64| {
            let time = Time::from_seconds(t);
            let ec = bae_anim::evaluate_comp(&r.stage, &report.comps[0], time).unwrap();
            let layer = ec.layers.iter().find(|l| &*l.name == name).unwrap();
            fn operator(prims: &[bae_anim::EvaluatedPrim]) -> Option<bae_anim::EvaluatedPrim> {
                prims.iter().find_map(|p| {
                    let own = p.get("operator").and_then(Value::as_str);
                    if own.is_some_and(|o| o.starts_with("wiggle_")) {
                        return Some(p.clone());
                    }
                    operator(&p.children)
                })
            }
            operator(&layer.contents).unwrap()
        };
        let token = |p: &bae_anim::EvaluatedPrim| {
            let token = p.get("operator").and_then(Value::as_str);
            token.unwrap().to_owned()
        };
        let turned = at("turned", 0.0);
        assert_eq!(token(&turned), "wiggle_transform");
        for (attr, v) in [
            ("seed", 2.0),
            ("correlation", 80.0),
            ("temporal_phase", 40.0),
            ("spatial_phase", 70.0),
            ("rotation", 90.0),
        ] {
            let got = turned.f64(&format!("wiggle_transform:{attr}"));
            assert_eq!(got, Some(v), "{attr}");
            assert_ne!(turned.f64(&format!("wiggle_paths:{attr}")), Some(v));
        }
        let scaled = at("scaled", 0.0);
        assert_eq!(scaled.f64("wiggle_transform:frequency"), Some(5.0));
        for (attr, v) in [
            ("anchor_point", [-60.0, 20.0]),
            ("position", [50.0, 0.0]),
            ("scale", [80.0, 40.0]),
        ] {
            let got = scaled.get(&format!("wiggle_transform:{attr}"));
            assert_eq!(got, Some(&Value::Vec2(v)), "{attr}");
        }
        // Wiggles/Second holds between its keyframes.
        for (t, v) in [(0.0, 1.0), (0.52, 1.0), (1.4, 6.0)] {
            let got = at("keys", t).f64("wiggle_transform:frequency");
            assert_eq!(got, Some(v), "at {t}");
        }
        for (t, v) in [(0.0, [10.0, 20.0]), (1.0, [200.0, 100.0])] {
            let points = at("points", t);
            let position = points.get("wiggle_transform:position");
            assert_eq!(position, Some(&Value::Vec2(v)), "at {t}");
        }
        let paths = at("paths", 0.0);
        assert_eq!(token(&paths), "wiggle_paths");
        assert_eq!(paths.f64("wiggle_paths:size"), Some(40.0));
        assert_eq!(paths.f64("wiggle_paths:detail"), Some(0.0));
    }
    let mut r = Run::new();
    let report = import_aep(&mut r, "wiggle_transform");
    check(&r, &report);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let defs = ae_defs(&fixture_bytes("wiggle_transform"));
    let dir = tempdir();
    let file = dir.join("wiggle_transform_bae.aep");
    std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
    let mut back = Run::new();
    let again = back.import(&file);
    check(&back, &again);
    std::fs::remove_dir_all(&dir).ok();
}

/// build_puppet.jsx: a Puppet effect comes in with its settings, outlines,
/// meshes and pins (kinds, keyframes, Overlap), with no report line, and
/// deforms its layer as AE does.
#[test]
fn puppet_pins_deform_as_in_ae() {
    use bae_anim::puppet::{pins, rig_of_ae};
    let mut r = Run::new();
    let report = import_aep(&mut r, "puppet");
    let dropped: Vec<_> = report.of(EntryKind::Property).collect();
    assert!(dropped.is_empty(), "{dropped:#?}");
    let export: Vec<_> = report.of(EntryKind::Export).collect();
    assert!(export.is_empty(), "{export:#?}");
    let comp = report
        .comps
        .iter()
        .find(|c| r.value(c.as_str(), "name") == Some(Value::String("Puppet".into())))
        .unwrap();
    let effect = |name: &str, t: f64| {
        let ec = bae_anim::evaluate_comp(&r.stage, comp, Time::from_seconds(t)).unwrap();
        let layer = ec.layers.iter().find(|l| &*l.name == name).unwrap();
        layer.effects[0].clone()
    };
    // From where in the layer to where at 1 s, as `sampleImage` counts in AE:
    // from the middle of the first pixel.
    for (name, refinement, from, to) in [
        ("position", 20.0, [59.497, 29.5981], [62.5, 54.5]),
        ("position", 20.0, [189.9043, 25.1932], [180.5, 26.5]),
        ("bend", 8.0, [47.6465, 7.7893], [62.5, -3.5]),
        ("bend", 8.0, [121.6288, 14.1515], [146.5, 20.5]),
        ("advanced", 8.0, [98.2831, 19.0998], [122.5, 50.5]),
        ("advanced", 8.0, [3.4071, 68.4675], [-3.5, 56.5]),
    ] {
        let e = effect(name, 1.0);
        assert_eq!(
            e.param(2).and_then(Value::as_f64).unwrap_or(20.0),
            refinement
        );
        assert!(matches!(e.param(6), Some(Value::Bytes(b)) if b.len() > 100));
        let Some(Value::Bytes(meshes)) = e.param(7) else {
            panic!("{name}: no meshes");
        };
        let pins = pins(&e.children);
        assert_eq!(pins.len(), 3, "{name}");
        let rig = rig_of_ae(meshes, &pins, 200.0).expect("the pins the mesh is for");
        let posed = rig.pose(&pins, refinement);
        let at = puppet_point(&rig, &posed, from);
        assert!(
            (at[0] - to[0]).abs() < 0.005 && (at[1] - to[1]).abs() < 0.005,
            "{name}: {from:?} went to {at:?}, in AE to {to:?}"
        );
    }
    let folded = effect("overlap", 1.0);
    let over = pins(&folded.children).pop().unwrap();
    assert_eq!(over.kind.token(), "overlap");
    assert_eq!([over.position.x, over.position.y], [170.0, 50.0]);
    assert_eq!([over.in_front, over.extent], [-80.0, 30.0]);
}

/// Where a point of a Puppet effect's layer goes.
fn puppet_point(
    rig: &bae_anim::puppet::Rig,
    posed: &[impl Copy + Into<[f64; 2]>],
    from: [f64; 2],
) -> [f64; 2] {
    let p = from.map(|v| v + 0.5);
    let at = rig.mesh.tris.iter().find_map(|t| {
        let [a, b, c] = t.map(|v| <[f64; 2]>::from(rig.mesh.rest[v as usize]));
        let cross = |u: [f64; 2], v: [f64; 2]| u[0] * v[1] - u[1] * v[0];
        let edge = |b: [f64; 2]| [b[0] - a[0], b[1] - a[1]];
        let (u, v, w) = (edge(b), edge(c), edge(p));
        let area = cross(u, v);
        let (s, t2) = (cross(w, v) / area, cross(u, w) / area);
        let [a, b, c]: [[f64; 2]; 3] = t.map(|v| posed[v as usize].into());
        let p = [0, 1].map(|k| a[k] * (1.0 - s - t2) + b[k] * s + c[k] * t2 - 0.5);
        (s >= 0.0 && t2 >= 0.0 && s + t2 <= 1.0).then_some(p)
    });
    at.expect("a point on the mesh")
}

/// puppet_legacy: the first of build_puppet.jsx's layers with Puppet Engine
/// Legacy and two Starch pins at (60, 50), Amount 1 within 60 pixels and -1
/// within 30. Its mesh, Starch pins and pins that are not on a vertex arrive,
/// and it deforms as in AE.
#[test]
fn the_legacy_puppet_engine_deforms_as_in_ae() {
    use bae_anim::puppet::{Rig, legacy_mesh_of_ae, pins};
    let mut r = Run::new();
    let report = import_aep(&mut r, "puppet_legacy");
    let dropped: Vec<_> = report.of(EntryKind::Property).collect();
    assert!(dropped.is_empty(), "{dropped:#?}");
    let comp = report.comps.iter().find_map(|comp| {
        let comp = bae_anim::evaluate_comp(&r.stage, comp, Time::from_seconds(1.0)).unwrap();
        let mut layers = comp.layers.iter();
        layers.find_map(|l| {
            l.effects
                .iter()
                .find(|e| &*e.match_name == "ADBE FreePin3")
                .cloned()
        })
    });
    let e = comp.expect("a Puppet effect");
    assert_eq!(e.param(1).and_then(Value::as_f64), Some(1.0));
    assert_eq!(e.param(5).and_then(Value::as_f64), Some(50.0 / 35.0));
    let pins = pins(&e.children);
    let mut rest: Vec<_> = pins
        .iter()
        .map(|p| [p.rest.x.round(), p.rest.y.round()])
        .collect();
    rest.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(
        rest[..],
        [
            [20.0, 50.0],
            [60.0, 50.0],
            [60.0, 50.0],
            [100.0, 50.0],
            [180.0, 50.0]
        ]
    );
    let starch = pins.iter().filter(|p| p.kind.token() == "starch");
    let mut starch: Vec<_> = starch.map(|p| [p.amount, p.extent]).collect();
    starch.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(starch, [[-1.0, 30.0], [1.0, 60.0]]);
    let Some(Value::Bytes(meshes)) = e.param(7) else {
        panic!("no meshes");
    };
    let rig = Rig::legacy(&legacy_mesh_of_ae(meshes, 200.0).unwrap(), &pins);
    let posed = rig.pose(&pins, 20.0);
    for (from, to) in [
        ([17.9902, 61.9987], [10.5, 60.5]),
        ([62.9331, 91.2932], [45.5, 105.5]),
        ([71.2997, 56.1984], [65.5, 75.5]),
        ([165.4068, 71.7696], [165.5, 85.5]),
    ] {
        let at = puppet_point(&rig, &posed, from);
        assert!(
            (at[0] - to[0]).abs() < 0.005 && (at[1] - to[1]).abs() < 0.005,
            "{from:?} went to {at:?}, in AE to {to:?}"
        );
    }
}

/// Puppet effects as BAE writes them: AE's meshes go back byte for byte, with
/// the pins, their keyframes and the settings (puppet_layers: a tall layer and
/// a shape layer, put together from AE's chunks and saved by AE). With a pin
/// gone AE gets the outline and the rest of the pins to make a mesh of.
#[test]
fn puppet_effects_go_back_to_ae() {
    fn effects(t: &bae_model::PrimTree, out: &mut Vec<bae_model::PrimTree>) {
        let name = t
            .spec
            .attrs
            .get("match_name")
            .and_then(|a| a.value.as_ref());
        if name.and_then(Value::as_str) == Some("ADBE FreePin3") {
            out.push(t.clone());
        }
        t.children.iter().for_each(|c| effects(c, out));
    }
    let all = |doc: &bae_interop_ae::Interchange| {
        let mut out = vec![];
        doc.prims.iter().for_each(|t| effects(t, &mut out));
        out
    };
    let others_in = |name: &str| match name {
        "puppet" => 1,
        "puppet_legacy" => 2,
        _ => 0,
    };
    let dir = tempdir();
    for (name, count) in [("puppet", 4), ("puppet_layers", 3), ("puppet_legacy", 1)] {
        let bytes = fixture_bytes(name);
        let file = dir.join(format!("{name}.aep"));
        let mut r = Run::new();
        import_aep(&mut r, name);
        let mut doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let sent = all(&doc);
        assert_eq!(sent.len(), count);
        let defs = ae_defs(&bytes);
        std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
        let back = all(&bae_interop_ae::read_project(&file).unwrap());
        assert_eq!(back.len(), count);
        for (sent, back) in sent.iter().zip(&back) {
            for (key, a) in &sent.spec.attrs {
                // Mesh Rotation Refinement 20 is AE's default.
                let unset = key == "param:0002" && a.value == Some(Value::Float(20.0));
                if key.starts_with("param:") && !unset {
                    assert_eq!(back.spec.attrs.get(key), Some(a), "{name}: {key}");
                }
            }
            assert_eq!(back.children.len(), sent.children.len());
            for (sent, back) in sent.children.iter().zip(&back.children) {
                for key in [
                    "name", "pin_type", "rest", "position", "scale", "rotation", "amount", "extent",
                ] {
                    let [sent, back] = [sent, back].map(|p| p.spec.attrs.get(key));
                    let (Some(sent), Some(back)) = (sent, back) else {
                        // AE leaves out what is at its default.
                        let value = sent.and_then(|a| a.value.as_ref()?.as_f64());
                        assert!(matches!(value, None | Some(0.0 | 100.0)), "{key}");
                        continue;
                    };
                    assert_eq!(sent.value, back.value, "{name}: {key}");
                    assert_eq!(sent.keyframes.len(), back.keyframes.len(), "{key}");
                    for ((t, a), (u, b)) in sent.keyframes.iter().zip(&back.keyframes) {
                        assert_eq!((t, &a.value), (u, &b.value), "{name}: {key}");
                    }
                }
            }
        }
        // Without its first pin.
        fn drop_pin(t: &mut bae_model::PrimTree) {
            let is_pin = |t: &bae_model::PrimTree| {
                t.spec.prim_type.as_ref() == Some(&bae_model::PrimType::PUPPET_PIN)
            };
            if t.children.first().is_some_and(is_pin) {
                t.children.remove(0);
            }
            t.children.iter_mut().for_each(drop_pin);
        }
        doc.prims.iter_mut().for_each(drop_pin);
        std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
        for (left, sent) in all(&bae_interop_ae::read_project(&file).unwrap())
            .iter()
            .zip(&sent)
        {
            assert_eq!(left.children.len(), sent.children.len() - 1);
            for (left, sent) in left.children.iter().zip(&sent.children[1..]) {
                let [Some(Value::Vec2(a)), Some(Value::Vec2(b))] =
                    [left, sent].map(|p| p.spec.attrs.get("rest").and_then(|a| a.value.clone()))
                else {
                    panic!("{name}: a pin without a place");
                };
                assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6, "{a:?} {b:?}");
            }
        }
        let keep = std::env::var_os("BAE_NEW_AEP_OUT").map(std::path::PathBuf::from);
        if let Some(keep) = &keep {
            std::fs::copy(&file, keep.join(format!("{name}_less.aep"))).unwrap();
        }
        // With only the pins that hold nothing left, those stay.
        fn others(t: &mut bae_model::PrimTree) {
            t.children.retain(|t| !t.name.starts_with("pin_"));
            t.children.iter_mut().for_each(others);
        }
        let mut left = doc.clone();
        left.prims.iter_mut().for_each(others);
        std::fs::write(&file, bae_interop_ae::aep::encode(&left, &defs).unwrap()).unwrap();
        let count =
            |all: Vec<bae_model::PrimTree>| -> usize { all.iter().map(|e| e.children.len()).sum() };
        let held = count(all(&left));
        let back = count(all(&bae_interop_ae::read_project(&file).unwrap()));
        assert_eq!((held, back), (others_in(name), others_in(name)), "{name}");
        if let Some(keep) = &keep {
            std::fs::copy(&file, keep.join(format!("{name}_others.aep"))).unwrap();
        }
        if name != "puppet_legacy" {
            continue;
        }
        // With a mesh of BAE's own, which the Legacy engine takes as it is.
        fn finer(t: &mut bae_model::PrimTree) {
            let mut found = vec![];
            effects(t, &mut found);
            if found.first().is_some_and(|e| e.name == t.name) {
                let density = bae_model::AttrSpec::with_value(Value::Float(4.0));
                t.spec.attrs.insert("param:0005".into(), density);
            }
            t.children.iter_mut().for_each(finer);
        }
        doc.prims.iter_mut().for_each(finer);
        std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
        let effect = &all(&bae_interop_ae::read_project(&file).unwrap())[0];
        let value = |key: &str| effect.spec.attrs[key].value.clone();
        assert_eq!(value("param:0005"), Some(Value::Float(4.0)));
        let Some(Value::Bytes(meshes)) = value("param:0007") else {
            panic!("no meshes");
        };
        let mesh = bae_anim::puppet::legacy_mesh_of_ae(&meshes, 200.0).unwrap();
        assert!((100..200).contains(&mesh.tris.len()), "{}", mesh.tris.len());
        if let Some(keep) = &keep {
            std::fs::copy(&file, keep.join("puppet_legacy_finer.aep")).unwrap();
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// build_auto_orient.jsx: layers turned towards the camera, alone and under a
/// turned null, and one along the path an expression draws lie as in AE, and
/// still do when they come back from BAE's own `.aep`.
#[test]
fn auto_orientation_turns_layers_as_in_ae() {
    // Three corners of each at 0.4 s, by `toWorld`.
    let corners = [
        (
            "facing",
            [
                [420.1310, 322.1135, 207.3921],
                [608.2059, 387.7370, 225.3201],
                [391.7941, 412.2630, 174.6799],
            ],
        ),
        (
            "child",
            [
                [159.3738, 215.7129, 48.3677],
                [433.5814, 215.7129, 170.0648],
                [170.9114, 362.9918, 22.3713],
            ],
        ),
        (
            "written",
            [
                [651.1372, 373.0337, 0.0],
                [471.2253, 460.3934, 0.0],
                [607.4574, 283.0778, 0.0],
            ],
        ),
    ];
    let check = |r: &Run, comp: &PrimPath| {
        let e = bae_anim::evaluate_comp(&r.stage, comp, Time::from_seconds(0.4)).unwrap();
        for (name, want) in corners {
            let layer = e.layers.iter().find(|l| &*l.name == name).unwrap();
            for (corner, want) in [[0.0, 0.0], [200.0, 0.0], [0.0, 100.0]].iter().zip(want) {
                let p = glam::DVec3::new(corner[0], corner[1], 0.0);
                let at = layer.world_matrix.transform_point3(p);
                let off = at.distance(glam::DVec3::from_array(want));
                assert!(off < 0.01, "{name} {corner:?}: {at}, in AE {want:?}");
            }
        }
    };
    let bytes = fixture_bytes("auto_orient");
    let mut r = Run::new();
    let report = import_aep(&mut r, "auto_orient");
    check(&r, &report.comps[0]);
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let dir = tempdir();
    let file = dir.join("back.aep");
    let written = bae_interop_ae::aep::encode(&doc, &ae_defs(&bytes)).unwrap();
    std::fs::write(&file, written).unwrap();
    let mut back = Run::new();
    let report = back.import(&file);
    check(&back, &report.comps[0]);
    std::fs::remove_dir_all(&dir).ok();
}

/// Cameras and lights of every kind, however much they say of it, look where
/// they did when they come back from BAE's own `.aep`, and from the one 0.2.2
/// wrote of the lights: it left out that they look at their point of interest.
#[test]
fn cameras_and_lights_keep_looking_where_they_did() {
    use bae_interop_ae::aep;
    let mut r = Run::new();
    let run = |r: &mut Run, id: &str, params: serde_json::Value| {
        let run = r.reg.execute(&mut r.stage, &r.author, id, params);
        run.unwrap_or_else(|e| panic!("{id}: {e}"));
    };
    for (path, ty) in [
        ("/comps", "Folder"),
        ("/comps/C", "Comp"),
        ("/comps/C/layers", "Folder"),
    ] {
        let new = serde_json::json!({"path": path, "prim_type": ty});
        run(&mut r, "prim.create", new);
    }
    let cameras = [None, Some("two_node"), Some("one_node")].map(|t| ("camera", t));
    let lights = [
        None,
        Some("spot"),
        Some("parallel"),
        Some("point"),
        Some("ambient"),
        Some("environment"),
    ];
    let orients = [
        None,
        Some("off"),
        Some("towards_point_of_interest"),
        Some("along_path"),
    ];
    for (kind, ty) in cameras.into_iter().chain(lights.map(|t| ("light", t))) {
        for orient in orients {
            let name = [kind, ty.unwrap_or("unsaid"), orient.unwrap_or("unsaid")].join("_");
            let path = format!("/comps/C/layers/{name}");
            let new = serde_json::json!({"path": path, "prim_type": "Layer"});
            run(&mut r, "prim.create", new);
            let word = |v: &str| Value::Enum(v.into());
            let mut attrs = vec![
                ("kind".to_owned(), word(kind)),
                ("name".to_owned(), Value::String(name)),
                ("out_point".to_owned(), Value::Time(Time::from_seconds(4.0))),
                (
                    "transform:position".to_owned(),
                    Value::Vec3([700.0, 100.0, -800.0]),
                ),
                (
                    "transform:point_of_interest".to_owned(),
                    Value::Vec3([300.0, 250.0, 40.0]),
                ),
                ("transform:rotation_y".to_owned(), Value::Float(12.0)),
            ];
            attrs.extend(ty.map(|t| (format!("{kind}:type"), word(t))));
            attrs.extend(orient.map(|o| ("auto_orient".to_owned(), word(o))));
            // One that lights only the layers below it.
            if ty == Some("ambient") {
                attrs.push(("adjustment_layer".to_owned(), Value::Bool(true)));
            }
            for (attr, value) in attrs {
                let set = serde_json::json!({"path": path, "attr": attr, "value": value});
                run(&mut r, "attr.set", set);
            }
        }
    }
    let looks = |r: &Run, comp: &PrimPath| {
        let e = bae_anim::evaluate_comp(&r.stage, comp, Time::ZERO).unwrap();
        let mut all: Vec<_> = (e.layers.iter())
            .map(|l| {
                let below = if l.switches.adjustment { " below" } else { "" };
                (format!("{}{below}", l.name), l.world_matrix)
            })
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    };
    let drawn = looks(&r, &PrimPath::new("/comps/C").unwrap());
    let (_, turned) = (drawn.iter().find(|(n, _)| n == "light_spot_unsaid")).unwrap();
    let ahead = turned.transform_vector3(glam::DVec3::Z).normalize();
    assert!(ahead.x < -0.2, "looks at its point: {ahead}");
    // (In AE too: its flag is on, and what is parented to it does not turn.)
    let all_round = |orient: &str| {
        let name = format!("light_point_{orient}");
        drawn.iter().find(|(n, _)| *n == name).unwrap().1
    };
    let towards = all_round("towards_point_of_interest");
    assert_eq!(towards, all_round("off"));

    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let written = aep::encode(&doc, &effects).unwrap();
    assert!(aep::mended(&written).is_none());
    let dir = tempdir();
    let check = |name: &str, bytes: &[u8], same: &dyn Fn(&str) -> bool| {
        let file = dir.join(name);
        std::fs::write(&file, bytes).unwrap();
        let mut back = Run::new();
        let report = back.import(&file);
        let read = looks(&back, &report.comps[0]);
        assert_eq!(read.len(), drawn.len());
        for ((name, want), (back, got)) in drawn.iter().zip(&read) {
            assert_eq!(back, name);
            let off = (*want - *got).abs_diff_eq(glam::DMat4::ZERO, 1e-6);
            assert!(off || !same(name), "{name}: {got} was {want}");
        }
    };
    check("back.aep", &written, &|_| true);

    // As 0.2.2 wrote them: turned where they say it, and none in 3D. (Of a
    // camera there is no telling: a one-node one looks the same.)
    let mut doc = doc;
    fn unsay(t: &mut bae_model::PrimTree) {
        if t.name.ends_with("_unsaid") && t.name.starts_with("light") {
            let off = bae_model::AttrSpec::with_value(Value::Enum("off".into()));
            t.spec.attrs.insert("auto_orient".into(), off);
        }
        t.children.iter_mut().for_each(unsay);
    }
    doc.prims.iter_mut().for_each(unsay);
    let mut old = aep::encode(&doc, &effects).unwrap();
    let mut records = 0;
    for i in 0..old.len() - 172 {
        if old[i..].starts_with(b"ldta\0\0\0\xa4") && old[i + 8 + 131] == 1 {
            old[i + 8 + 38] &= !4;
            records += 1;
        }
    }
    assert_eq!(records, 24);
    // One turned off by hand was drawn so, and is taken for one of the others.
    let shines_all_round = |n: &str| {
        let kinds = ["point", "ambient", "environment"];
        kinds.iter().any(|k| n.contains(&format!("_{k}_")))
    };
    let same = |n: &str| !n.starts_with("light") || !n.ends_with("_off") || shines_all_round(n);
    check("old.aep", &old, &same);
    let whole = aep::mended(&old).unwrap();
    assert!(aep::mended(&whole).is_none());
    check("mended.aep", &whole, &same);
    std::fs::remove_dir_all(&dir).ok();
}

/// A puppet made in BAE, with the outline BAE traced or with none yet, can be
/// written: the project is not refused, and AE's outline goes round the shape.
#[test]
fn puppets_made_in_bae_go_to_ae() {
    let bytes = fixture_bytes("puppet_legacy");
    let defs = ae_defs(&bytes);
    let mut r = Run::new();
    import_aep(&mut r, "puppet_legacy");
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    fn puppet<'a>(t: &'a mut bae_model::PrimTree, f: &dyn Fn(&mut bae_model::PrimTree)) {
        let name = t.spec.attrs.get("match_name").and_then(|a| a.value.clone());
        if name == Some(Value::String("ADBE FreePin3".into())) {
            f(t);
        }
        t.children.iter_mut().for_each(|c| puppet(c, f));
    }
    // 20 cells of 10 pixels, 10 rows: the left half inside, but its top row.
    let mut cells = vec![20.0, 10.0, 10.0, 0.0, 0.0, 20.0];
    cells.extend([10.0; 18]);
    let dir = tempdir();
    let file = dir.join("puppet.aep");
    for (traced, engine) in [(true, 2.0), (false, 2.0), (true, 1.0), (false, 1.0)] {
        let mut doc = doc.clone();
        for t in &mut doc.prims {
            puppet(t, &|t| {
                let mut set = |key: &str, v: Value| {
                    let v = bae_model::AttrSpec::with_value(v);
                    t.spec.attrs.insert(key.to_owned().into(), v);
                };
                set("param:0001", Value::Float(engine));
                set("param:0007", Value::Bytes(vec![].into()));
                set(
                    "param:0006",
                    Value::FloatList(if traced { cells.clone() } else { vec![] }),
                );
            });
        }
        std::fs::write(&file, bae_interop_ae::aep::encode(&doc, &defs).unwrap()).unwrap();
        let mut back = bae_interop_ae::read_project(&file).unwrap();
        for t in &mut back.prims {
            puppet(t, &|t| {
                let Some(Value::Bytes(outline)) = &t.spec.attrs["param:0006"].value else {
                    panic!("no outline");
                };
                let outlines = bae_anim::puppet::outlines_of_ae(outline);
                let [outline] = &outlines[..] else {
                    panic!("{} outlines", outlines.len());
                };
                let (left, top, right) = if traced {
                    (0.0, 10.0, 100.0)
                } else {
                    (0.0, 0.0, 200.0)
                };
                let lo = outline.iter().copied().reduce(|a, b| a.min(b)).unwrap();
                let hi = outline.iter().copied().reduce(|a, b| a.max(b)).unwrap();
                assert_eq!([lo.x, lo.y, hi.x, hi.y], [left, top, right, 100.0]);
                assert_eq!(t.children.len(), 5);
            });
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// build_t31.jsx: Shape Direction 1, 2 and 3 on each kind of shape path
/// (AE draws 2 exactly like 1, AE-SHP-014) import as BAE's direction with no
/// report line, and come back from BAE's own `.aep`.
#[test]
fn shape_path_directions_import_and_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t31");
    let about_direction: Vec<_> = report
        .entries
        .iter()
        .filter(|e| format!("{e:?}").contains("Shape Direction"))
        .collect();
    assert!(about_direction.is_empty(), "{about_direction:#?}");
    let layers = PrimPath::new(&format!("{}/layers", report.comps[0])).unwrap();
    let mut seen = Vec::new();
    for layer in r.stage.children(&layers) {
        let Some(Value::String(name)) = r.value(layer.as_str(), "name") else {
            panic!("{layer} has no name");
        };
        // The direction of each path in the layer, top to bottom (AE's
        // default, 1, is not in the file: the schema's normal).
        let paths = ["Path", "Rect", "Ellipse", "Star"].map(bae_model::PrimType::new);
        let mut directions = Vec::new();
        let mut todo = vec![layer.clone()];
        while let Some(p) = todo.pop() {
            let ty = r.stage.prim(&p).and_then(|v| v.prim_type().cloned());
            if ty.is_some_and(|t| paths.contains(&t)) {
                directions.push(match r.value(p.as_str(), "direction") {
                    Some(Value::Enum(d)) => d.to_string(),
                    None => "normal".to_owned(),
                    other => panic!("{p}: {other:?}"),
                });
            }
            todo.extend(r.stage.children(&p).into_iter().rev());
        }
        seen.push((name, directions));
    }
    seen.sort();
    let mut want = vec![("Overlap".to_owned(), vec!["normal", "reversed"])];
    for kind in ["Rect", "Ellipse", "Star", "PathCW", "PathCCW"] {
        for (d, token) in [(1, "normal"), (2, "normal"), (3, "reversed")] {
            want.push((format!("{kind} {d}"), vec![token]));
        }
    }
    want.sort();
    let want: Vec<(String, Vec<String>)> = want
        .into_iter()
        .map(|(n, d)| (n, d.into_iter().map(str::to_owned).collect()))
        .collect();
    assert_eq!(seen, want);
    assert_fresh_aep_round_trip("t31");
}

/// build_t35.jsx: effects that draw along a mask. A mask parameter at the
/// effect's default (Stroke's Path: mask 1, Audio Waveform's: mask 2,
/// Smear's Source and Boundary Mask: 2 and 1) is not in the file; it picks
/// that mask of the layer, as AE reads it. None, a layer without masks and
/// a default past the layer's last mask pick none. BAE's own `.aep` brings
/// each back the same.
#[test]
fn mask_parameters_at_their_default_pick_the_effects_default_mask() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t35");
    let layers = PrimPath::new(&format!("{}/layers", report.comps[0])).unwrap();
    let mut seen = Vec::new();
    for layer in r.stage.children(&layers) {
        let Some(Value::String(name)) = r.value(layer.as_str(), "name") else {
            panic!("{layer} has no name");
        };
        let effects = r.stage.children(&layer.child("effects").unwrap());
        let [effect] = effects.as_slice() else {
            panic!("{layer}: {effects:?}");
        };
        let ids: &[u32] = match r.value(effect.as_str(), "match_name") {
            Some(Value::String(mn)) => match mn.as_str() {
                "ADBE Stroke" => &[1],
                "ADBE AudWave" => &[4],
                "ADBE SCHMEAR" => &[1, 2],
                "ADBE Scribble Fill" => &[2],
                "APC Vegas" => &[50],
                "APC Radio Waves" => &[66],
                other => panic!("{other}"),
            },
            other => panic!("{effect}: {other:?}"),
        };
        let masks = layer.child("masks").unwrap();
        let picked: Vec<String> = ids
            .iter()
            .map(
                |&id| match r.value(effect.as_str(), &bae_model::effect::param_attr(id)) {
                    None => "none".to_owned(),
                    Some(Value::PrimRef(m)) if m.parent().as_ref() == Some(&masks) => {
                        m.name().to_owned()
                    }
                    other => panic!("{effect} {id}: {other:?}"),
                },
            )
            .collect();
        seen.push((name, picked.join(" ")));
    }
    seen.sort();
    // AE 26.2.1 (build_t35.jsx's return value).
    let mut want = [
        ("open", "Line"),
        ("ellipse", "Ellipse"),
        ("text", "Line"),
        ("second", "B"),
        ("first", "A"),
        ("none", "none"),
        ("bare", "none"),
        ("later", "none"),
        ("wave", "B"),
        ("wave one", "none"),
        ("smear", "B A"),
        ("scribble", "A"),
        ("vegas", "A"),
        ("radio", "A"),
    ]
    .map(|(l, m)| (l.to_owned(), m.to_owned()));
    want.sort();
    assert_eq!(seen, want, "{report:#?}");
    assert_fresh_aep_round_trip("t35");
}

/// build_t36.jsx: AE does not write effect parameters left at their default.
/// They come in at the value the project's own definition gives, points on
/// the layer, a layer parameter on the effect's own layer (None where the
/// file says so), a path on the mask it starts on; expressions reading them
/// work without the app's effect definitions. BAE's `.aep` brings each back.
#[test]
fn parameters_at_their_default_come_in_with_their_value() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t36");
    let layers = format!("{}/layers", report.comps[0]);
    let own = Value::PrimRef(PrimPath::new(&format!("{layers}/controls")).unwrap());
    let second = Value::PrimRef(PrimPath::new(&format!("{layers}/controls/masks/B")).unwrap());
    // AE 26.2.1 (build_t36.jsx's return value; the layer is its index 2).
    for (effect, id, want) in [
        ("slider", 1, Value::Float(0.0)),
        ("point", 1, Value::Vec2([300.0, 200.0])),
        ("point3d", 1, Value::Vec3([300.0, 200.0, 0.0])),
        ("angle", 1, Value::Float(0.0)),
        ("checkbox", 1, Value::Float(0.0)),
        ("color", 1, Value::Color([1.0, 0.0, 0.0, 1.0])),
        ("layer", 1, own.clone()),
        ("displace", 1, own.clone()),
        ("displace", 2, Value::Float(1.0)),
        ("displace", 3, Value::Float(5.0)),
        ("displace", 8, Value::Float(1.0)),
        // Set to None: not the parameter's default.
        ("matte", 2, Value::Float(4.0)),
        ("channels", 8, Value::Float(4.0)),
        ("wave", 1, own),
        ("wave", 2, Value::Vec2([60.0, 200.0])),
        ("wave", 3, Value::Vec2([540.0, 200.0])),
        ("wave", 4, second),
        ("wave", 5, Value::Float(120.0)),
        ("wave", 10, Value::Float(0.5)),
    ] {
        let at = format!("{layers}/controls/effects/{effect}");
        let got = r.value(&at, &bae_model::effect::param_attr(id));
        assert!(
            got.as_ref().is_some_and(|v| same_value(v, &want, ("", ""))),
            "{effect} {id}: {got:?}, AE {want:?}"
        );
    }
    let matte = format!("{layers}/controls/effects/matte");
    assert!(!matches!(
        r.value(&matte, "param:0001"),
        Some(Value::PrimRef(_))
    ));

    let ec = bae_anim::evaluate_comp(&r.stage, &report.comps[0], Time::ZERO).unwrap();
    assert!(ec.errors.is_empty(), "{:?}", ec.errors);
    let reader = ec
        .layers
        .iter()
        .find(|l| l.path.name() == "reader")
        .unwrap();
    let t = &reader.transform;
    assert_eq!((t.position.x, t.position.y), (300.0, 200.0));
    assert_eq!((t.anchor_point.x, t.anchor_point.y), (30.0, 20.0));
    assert_eq!(t.rotation.z, 10.0);
    assert_eq!(t.opacity, 30.0);
    assert_eq!((t.scale.x, t.scale.y), (100.0, 50.0));
    assert_fresh_aep_round_trip("t36");
}

/// build_t37.jsx: a stroke's dashes, gaps and offset, solid and gradient,
/// with their keys, eases and expressions; one not added is absent, one
/// added at AE's 10 px is there. Nothing is reported, an expression elsewhere
/// reads them, and BAE's `.aep` brings each back.
#[test]
fn stroke_dashes_import_animate_and_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t37");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    assert_eq!(report.of(EntryKind::Export).count(), 0, "{report:#?}");
    // Each stroke at 0 s and 0.48 s, as AE 26.2.1 reads it (build_t37.jsx's
    // return value).
    let names = ["dash_1", "gap_1", "dash_2", "gap_2", "dash_3", "gap_3"];
    let at = |frame: i64| {
        let time = Time::from_seconds(frame as f64 / 25.0);
        let ec = bae_anim::evaluate_comp(&r.stage, &report.comps[0], time).unwrap();
        assert!(ec.errors.is_empty(), "{:?}", ec.errors);
        ec
    };
    let (first, later) = (at(0), at(12));
    for (layer, dashes, offsets) in [
        ("pair", vec![(40.0, 40.0), (20.0, 20.0)], (-25.0, -25.0)),
        ("dash", vec![(10.0, 10.0)], (0.0, 0.0)),
        (
            "six",
            [40.0, 10.0, 20.0, 15.0, 5.0, 8.0].map(|v| (v, v)).to_vec(),
            (7.0, 7.0),
        ),
        (
            "keys",
            vec![(10.0, 29.2), (20.0, 24.8)],
            (0.0, 42.172_411_257_016_7),
        ),
        ("gradient", vec![(30.0, 30.0), (12.0, 12.0)], (0.0, -28.8)),
        ("solid", vec![], (0.0, 0.0)),
    ] {
        for (ec, late) in [(&first, false), (&later, true)] {
            let l = ec.layers.iter().find(|l| l.path.name() == layer).unwrap();
            let stroke = l.contents.iter().find(|c| c.path.name() == "Stroke");
            let stroke = stroke.unwrap_or_else(|| panic!("{layer}: no stroke"));
            let number = |a: &str| stroke.attrs.get(a).and_then(Value::as_f64);
            let got: Vec<f64> = names.iter().filter_map(|a| number(a)).collect();
            let pick = |(a, b): (f64, f64)| if late { b } else { a };
            let want: Vec<f64> = dashes.iter().copied().map(pick).collect();
            assert_eq!(got.len(), want.len(), "{layer}: {got:?}");
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() < 1e-4, "{layer}: {got:?}, AE {want:?}");
            }
            let offset = number("dash_offset").unwrap_or(0.0);
            assert!(
                (offset - pick(offsets)).abs() < 1e-3,
                "{layer} offset {offset}, AE {offsets:?}"
            );
        }
    }
    let turned = |ec: &bae_anim::EvaluatedComp| {
        let l = ec.layers.iter().find(|l| l.path.name() == "solid");
        l.unwrap().transform.rotation.z
    };
    assert_eq!(turned(&first), 12.0);
    assert!((turned(&later) - 54.172_411_257_016_7).abs() < 1e-3);
    assert_fresh_aep_round_trip("t37");
}

/// Issue 2191: of a Photoshop and a TIFF file AE records the size of the picture,
/// one layer's for each layer, where it has the length of other files. By that
/// every layer of an unchanged file had changed. The file's time tells.
#[test]
fn unchanged_photoshop_and_tiff_files_are_not_found_changed() {
    let dir = tempdir();
    for (fixture, name, items, modified) in [
        ("t29", "layers.psd", 7, 1_797_742_033),
        ("formats", "still.tif", 1, 1_797_956_520),
    ] {
        let project = dir.join("project.aep");
        std::fs::write(&project, fixture_bytes(fixture)).unwrap();
        let file = dir.join(name);
        std::fs::write(&file, b"another length").unwrap();
        for later in [0, 60] {
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(500);
            let time = time + std::time::Duration::from_secs(modified + later);
            let open = std::fs::File::options().write(true).open(&file).unwrap();
            open.set_modified(time).unwrap();
            let mut r = Run::new();
            let report = r.import(&project);
            assert_eq!(report.counts.footage_found, items, "{name}");
            let changed = if later == 0 { 0 } else { items };
            assert_eq!(report.changed_footage.len(), changed, "{name} {later}");
            // One that changed keeps the time the project knew.
            for item in &report.changed_footage {
                let known = r.value(item.as_str(), "file:mtime");
                assert_eq!(known, Some(Value::Int(modified as i64 * 1000)));
            }
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// build_t29.jsx: one layer of a PSD as footage (at the canvas's size and
/// cropped to the layer, a grouped layer among them) is read as BAE's
/// layer of the file (by its index, as AE finds it) and comes back from
/// BAE's own `.aep`; the whole file stays the whole file.
#[test]
fn psd_layers_are_read_and_round_trip_through_a_new_aep() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t29");
    let mut seen: Vec<(Option<Value>, Option<Value>, Option<Value>)> = report
        .assets
        .iter()
        .map(|a| {
            let v = |k: &str| r.value(a.as_str(), k);
            (
                v(bae_model::psd::LayerImage::KEY),
                v(bae_model::psd::LayerImage::CANVAS),
                v("psd:layer_name"),
            )
        })
        .collect();
    seen.sort_by_key(|s| format!("{s:?}"));
    let layer = |index: i64, canvas: bool, name: &str| {
        (
            Some(Value::Int(!index)),
            Some(Value::Bool(canvas)),
            Some(Value::String(name.into())),
        )
    };
    let mut want = vec![
        (None, None, None),
        layer(0, false, "red"),
        layer(0, true, "red"),
        layer(2, false, "green box"),
        layer(2, true, "green box"),
        layer(4, false, "blue bar"),
        layer(4, true, "blue bar"),
    ];
    want.sort_by_key(|s| format!("{s:?}"));
    assert_eq!(seen, want);
    assert_fresh_aep_round_trip("t29");
}

/// build_art_layers.jsx: an Illustrator file imported as a composition, once with each layer on
/// the page and once at its own size, and whole. Each item is the layer AE has, two of one name
/// by their place; BAE's own `.aep` has the same.
#[test]
fn illustrator_layers_are_read_and_round_trip_through_a_new_aep() {
    use bae_model::art_layer::ArtLayer;
    let mut r = Run::new();
    let report = import_aep(&mut r, "art_layers");
    let item = |a: &PrimPath| {
        let asset = r.stage.prim(a).unwrap();
        let text = |key: &str| asset.value(key).and_then(|v| v.as_str().map(str::to_owned));
        assert_eq!(text("kind").as_deref(), Some("vector"));
        (ArtLayer::from_asset(&asset), text("name").unwrap())
    };
    let items: Vec<_> = report.assets.iter().map(item).collect();
    assert_eq!(items.len(), 33);
    // The whole file is not one of its layers.
    let whole: Vec<_> = items.iter().filter(|(l, _)| l.is_none()).collect();
    assert_eq!(whole, [&(None, "whole".to_owned())]);
    let named = |name: &str, own: bool| -> Vec<&ArtLayer> {
        let layers = items.iter().filter_map(|(l, _)| l.as_ref());
        let mut all: Vec<_> = layers
            .filter(|l| l.name == name && l.area.is_some() == own)
            .collect();
        all.sort_by_key(|l| l.index);
        all
    };
    for own in [false, true] {
        let same = named("Same", own);
        assert_eq!(same.iter().map(|l| l.index).collect::<Vec<_>>(), [3, 4]);
        assert!(same.iter().all(|l| l.of == Some(16)));
        assert_eq!(named("背景", own)[0].index, 0);
        assert_eq!(named("Stroke/线", own)[0].index, 13);
    }
    let area = named("Same", true)[1].area;
    assert_eq!(area, Some([89.75, 249.75, 140.25, 280.25]));
    let area = named("背景", true)[0].area;
    assert_eq!(area, Some([-0.25, -0.25, 400.25, 300.25]));
    assert!(items.iter().any(|(_, name)| name == "Clip/art_layers.ai"));
    assert_fresh_aep_round_trip("art_layers");
}

/// The project's settings can be in an agent's sublayer (it set one of them): an
/// AE project imported by a person brings what BAE keeps of it all the same.
#[test]
fn an_import_after_an_agent_touched_the_project_settings() {
    let mut r = Run::new();
    let agent = bae_model::SublayerId::new("agent/claude").unwrap();
    r.stage.create_sublayer(agent.clone(), 0).unwrap();
    r.stage.set_edit_target(&agent).unwrap();
    let by = AuthorId::new("agent:claude").unwrap();
    let project = serde_json::json!({"path": "/project", "prim_type": "Project"});
    r.reg
        .execute(&mut r.stage, &by, "prim.create", project)
        .unwrap();
    let root = bae_model::SublayerId::root();
    r.stage.set_edit_target(&root).unwrap();
    import_aep(&mut r, "settings");
    let gamma = r.value("/project", "ae:workingGamma");
    assert_eq!(gamma, Some(Value::Float(2.2)));
}

/// build_t38.jsx: motion trackers of every type, with their options and
/// targets, their points' keys and expression. Nothing is reported, the
/// values are AE's, and BAE's `.aep` brings each back.
#[test]
fn motion_trackers_import_and_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t38");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    assert_eq!(report.of(EntryKind::Export).count(), 0, "{report:#?}");
    let layers = format!("{}/layers", report.comps[0]);
    let src = format!("{layers}/src");
    let folder = PrimPath::new(&format!("{src}/motion_trackers")).unwrap();
    let trackers = r.stage.children(&folder);
    let text = |at: &PrimPath, k: &str| match r.value(at.as_str(), k) {
        Some(Value::String(s) | Value::Enum(s)) => s,
        Some(Value::PrimRef(p)) => p.name().to_owned(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Float(f)) => f.to_string(),
        other => format!("{other:?}"),
    };
    let rows: Vec<String> = trackers
        .iter()
        .map(|t| {
            let switches = ["position", "rotation", "scale", "subpixel"];
            let on: String = switches
                .iter()
                .map(|k| if text(t, k) == "true" { 'x' } else { '-' })
                .collect();
            let points = r.stage.children(t);
            [
                text(t, "name"),
                text(t, "track_type"),
                on,
                text(t, "channel"),
                text(t, "enhance"),
                text(t, "threshold"),
                text(t, "low_confidence"),
                points.len().to_string(),
            ]
            .join(" ")
        })
        .collect();
    assert_eq!(
        rows,
        [
            "one transform x--x rgb sharpen 55 adapt 1",
            "two transform xxx- saturation none 80 stop 2",
            "still stabilize -x-x luminance none 80 adapt 2",
            "corner parallel x--x luminance none 80 adapt 4",
            "wide perspective x--x luminance none 80 extrapolate 4",
            "raw raw x--x luminance none 80 adapt 2",
            "point transform x--x luminance none 80 adapt 1",
        ]
    );
    // What the motion goes to: the layer, nothing, an effect's point.
    let mover = PrimPath::new(&format!("{layers}/mover")).unwrap();
    let target = |i: usize| r.value(trackers[i].as_str(), "target");
    assert_eq!(target(0), Some(Value::PrimRef(mover.clone())));
    assert_eq!(target(5), None);
    let effects = r.stage.children(&mover.child("effects").unwrap());
    assert_eq!(target(6), Some(Value::PrimRef(effects[1].clone())));
    assert_eq!(text(&trackers[6], "target_property"), "param:0001");
    // The first point's values at 0.6 s, as AE reads them (its return value).
    let point = &r.stage.children(&trackers[0])[0];
    let at = Time::from_seconds(0.6);
    for (attr, want) in [
        ("feature_center", [220.769_895, 126.153_288]),
        ("feature_size", [30.0, 22.0]),
        ("search_offset", [3.0, -4.0]),
        ("search_size", [80.0, 60.0]),
        ("attach_point", [234.0, 111.0]),
        ("attach_offset", [6.0, 5.0]),
    ] {
        let Ok(Value::Vec2(got)) = bae_anim::evaluate_attribute(&r.stage, point, attr, at) else {
            panic!("{attr}: no value");
        };
        let close = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(close, "{attr}: {got:?}, AE {want:?}");
    }
    let confidence = bae_anim::evaluate_attribute(&r.stage, point, "confidence", at).unwrap();
    assert!((confidence.as_f64().unwrap() - 88.846_153).abs() < 1e-3);
    assert_fresh_aep_round_trip("t38");
}

/// build_t39.jsx: a text layer's Anchor Point Grouping and Grouping
/// Alignment, plain, keyed and by an expression, and a layer's Per-character
/// 3D. Nothing is reported, the values are AE's, and BAE's `.aep` brings them
/// back.
#[test]
fn text_anchor_grouping_imports_and_round_trips() {
    use bae_model::AnchorGrouping::{All, Character, Line, Word};
    let mut r = Run::new();
    let report = import_aep(&mut r, "t39");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    let at = |t: f64| {
        let time = Time::from_seconds(t);
        bae_anim::evaluate_comp(&r.stage, &report.comps[0], time).unwrap()
    };
    let (first, later) = (at(0.0), at(0.6));
    for (name, grouping, start, end) in [
        ("expr", All, [10.0, 0.0], [10.0, 30.0]),
        ("keys", Word, [0.0, -50.0], [60.0, 10.0]),
        ("line", Line, [25.0, -75.0], [25.0, -75.0]),
        ("plain", Character, [0.0, 0.0], [0.0, 0.0]),
    ] {
        for (comp, want) in [(&first, start), (&later, end)] {
            assert!(comp.errors.is_empty(), "{:?}", comp.errors);
            let layer = comp.layers.iter().find(|l| l.path.name() == name).unwrap();
            assert_eq!(layer.text_anchor.grouping, grouping, "{name}");
            assert_eq!(layer.switches.per_char_3d, name == "expr", "{name}");
            let got = layer.text_anchor.alignment;
            let close = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
            assert!(close, "{name}: {got:?}, AE {want:?}");
        }
    }
    assert_fresh_aep_round_trip("t39");
}

/// build_t40.jsx: a stroke's Taper and Wave, a gradient's Scale, Rotation and
/// Composite, with keys and expressions. Nothing is reported, the values are
/// AE's, an expression elsewhere reads them, and BAE's `.aep` brings each back.
#[test]
fn stroke_taper_and_wave_and_gradient_transform_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t40");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    assert_eq!(report.of(EntryKind::Export).count(), 0, "{report:#?}");
    let at = |t: f64| {
        let time = Time::from_seconds(t);
        let comp = bae_anim::evaluate_comp(&r.stage, &report.comps[0], time).unwrap();
        assert!(comp.errors.is_empty(), "{:?}", comp.errors);
        comp
    };
    let comps = [at(0.0), at(0.48)];
    // At 0 s and 0.48 s, as AE 26.2.1 reads it (build_t40.jsx's return value).
    for (layer, attr, want) in [
        ("percent", "taper:start_length", [60.0, 79.2]),
        ("percent", "taper:end_length", [30.0; 2]),
        ("percent", "taper:start_width", [10.0; 2]),
        ("percent", "taper:end_width", [20.0; 2]),
        ("percent", "taper:start_ease", [50.0; 2]),
        ("percent", "taper:end_ease", [-40.0; 2]),
        ("percent", "wave:amount", [0.0, 24.0]),
        ("percent", "wave:wavelength", [40.0; 2]),
        ("percent", "wave:phase", [90.0; 2]),
        ("pixels", "taper:start_length_px", [80.0; 2]),
        ("pixels", "taper:end_length_px", [50.0; 2]),
        ("pixels", "wave:amount", [60.0; 2]),
        ("pixels", "wave:cycles", [3.0; 2]),
        ("pixels", "gradient_rotation", [0.0, 43.2]),
        ("fill", "gradient_rotation", [30.0; 2]),
    ] {
        for (comp, want) in comps.iter().zip(want) {
            let got = paint_of(comp, layer).f64(attr).unwrap();
            assert!(
                (got - want).abs() < 1e-3,
                "{layer} {attr}: {got}, AE {want}"
            );
        }
    }
    let later = &comps[1];
    for (layer, attr, want) in [
        ("pixels", "taper:units", Value::Enum("pixels".into())),
        ("pixels", "wave:units", Value::Enum("cycles".into())),
        ("pixels", "composite", Value::Enum("above".into())),
        ("pixels", "gradient_scale", Value::Vec2([50.0, 200.0])),
        ("fill", "composite", Value::Enum("above".into())),
        ("fill", "gradient_scale", Value::Vec2([100.0, 124.0])),
    ] {
        assert_eq!(
            paint_of(later, layer).attrs.get(attr),
            Some(&want),
            "{layer} {attr}"
        );
    }
    let plain = later
        .layers
        .iter()
        .find(|l| l.path.name() == "plain")
        .unwrap();
    assert!((plain.transform.rotation.z - 30_204_079.2).abs() < 1e-3);
    assert_fresh_aep_round_trip("t40");
}

/// The evaluated paint of a shape layer of build_t40.jsx.
fn paint_of<'c>(comp: &'c bae_anim::EvaluatedComp, layer: &str) -> &'c bae_anim::EvaluatedPrim {
    let layer = comp.layers.iter().find(|l| l.path.name() == layer).unwrap();
    layer
        .contents
        .iter()
        .find(|c| c.path.name() == "Paint")
        .unwrap()
}

/// Expressions turned off in AE (the switch beside them in the Timeline)
/// come in turned off, on properties of every storage kind, and go back so;
/// the same ones turned on stay on.
#[test]
fn expressions_turned_off_stay_off() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t41");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    let mut seen = [0, 0];
    let mut todo = r.stage.children(&report.comps[0]);
    while let Some(p) = todo.pop() {
        let v = r.stage.prim(&p).unwrap();
        for a in v.attr_names() {
            if let Some(e) = v.attr(a).and_then(|a| a.expression.as_ref()) {
                let on = !p.as_str().contains("/off");
                assert_eq!(e.enabled, on, "{p} {a}: {}", e.source);
                seen[usize::from(on)] += 1;
            }
        }
        todo.extend(r.stage.children(&p));
    }
    assert_eq!(seen, [12, 12]);
    // What AE gives at 0.5 s (build_t41.jsx's return value).
    let comp =
        bae_anim::evaluate_comp(&r.stage, &report.comps[0], Time::from_seconds(0.5)).unwrap();
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    for (layer, opacity, x) in [("on solid", 40.0, 10.0), ("off solid", 100.0, 150.0)] {
        let l = comp.layers.iter().find(|l| &*l.name == layer).unwrap();
        assert_eq!(l.opacity * 100.0, opacity, "{layer}");
        assert!(
            (l.transform.position[0] - x).abs() < 1e-2,
            "{layer}: {:?}",
            l.transform
        );
    }
    assert_fresh_aep_round_trip("t41");
}

/// A stroke that is off keeps its color, there and back (an animator's
/// Stroke Opacity shows it), as the fill does.
#[test]
fn a_stroke_that_is_off_keeps_its_color() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t42");
    let style = |layer: &str| {
        let comp = &report.comps[0];
        let Some(Value::TextDocument(doc)) =
            r.value(&format!("{comp}/layers/{layer}"), "text:source")
        else {
            panic!("no text in {layer}");
        };
        doc.style
    };
    let near = |c: [f64; 4], want: [f64; 4]| c.iter().zip(want).all(|(c, w)| (c - w).abs() < 1e-3);
    let fill = style("fill");
    assert!(near(fill.fill_color, [0.2, 0.6, 1.0, 0.0]), "{fill:?}");
    let stroke = style("stroke");
    assert_eq!(stroke.stroke_color, None);
    assert!(
        near(stroke.stroke_off_color.unwrap(), [0.0, 1.0, 0.0, 1.0]),
        "{stroke:?}"
    );
    assert_fresh_aep_round_trip("t42");
}

/// The four Character Alignments of text animators, there and back.
#[test]
fn character_alignment_round_trips() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t43");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    let comp = bae_anim::evaluate_comp(&r.stage, &report.comps[0], Time::ZERO).unwrap();
    for (layer, want) in [
        ("1", "left_or_top"),
        ("2", "center"),
        ("3", "right_or_bottom"),
        ("4", "adjust_kerning"),
    ] {
        let l = comp.layers.iter().find(|l| &*l.name == layer).unwrap();
        let animator = &l.text_animators[0];
        assert_eq!(animator.f64("animator:character_value"), Some(87.0));
        let got = animator
            .get("animator:character_alignment")
            .and_then(Value::as_str)
            .unwrap_or("left_or_top");
        assert_eq!(got, want, "{layer}");
    }
    assert_fresh_aep_round_trip("t43");
}

/// Every item of text's Inter-Character Blending menu, there and back.
#[test]
fn inter_character_blending_round_trips() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t44");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    let modes: Vec<String> = [
        1, 2, 4, 5, 6, 7, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 23, 24, 26, 27, 28, 29,
    ]
    .iter()
    .map(|n| {
        let layer = format!("{}/layers/{n}", report.comps[0]);
        let mode = r.value(&layer, "text:character_blend");
        mode.map_or("normal".into(), |v| v.as_str().unwrap().to_owned())
    })
    .collect();
    assert_eq!(
        modes.join(" "),
        "normal dissolve darken multiply linear_burn color_burn add lighten screen linear_dodge \
         color_dodge overlay soft_light hard_light linear_light vivid_light pin_light hard_mix \
         difference exclusion hue saturation color luminosity"
    );
    assert_fresh_aep_round_trip("t44");
}

/// A path nobody has drawn yet and variable-width feather, still and with
/// keyframes (`build_paths.jsx`), are read as AE has them and go into a new
/// `.aep`; so do an empty path in a mask and one that keyframes start from.
#[test]
fn empty_paths_and_variable_feather_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "paths");
    assert_eq!(report.of(EntryKind::Property).count(), 0, "{report:#?}");
    let paths = |r: &Run, layer: &str| -> Vec<bae_model::BezierPath> {
        let layer = PrimPath::new(&format!("{}/layers/{layer}", report.comps[0])).unwrap();
        let mut below = vec![r.stage.prim(&layer).expect("the layer")];
        let mut out = vec![];
        while let Some(prim) = below.pop() {
            below.extend(prim.children().iter().filter_map(|c| r.stage.prim(c)));
            for attr in prim.attr_names() {
                let spec = prim.attr(attr).unwrap();
                let keys = spec.keyframes.values().map(|k| &k.value);
                let values = keys.chain(spec.value.as_ref());
                out.extend(values.filter_map(|v| match v {
                    Value::Bezier(p) => Some(bae_model::BezierPath::clone(p)),
                    _ => None,
                }));
            }
        }
        out
    };
    let [empty] = &paths(&r, "empty_shape")[..] else {
        panic!("one path");
    };
    assert!(empty.vertices.is_empty(), "{empty:?}");
    // AE writes no path for a mask nobody has drawn.
    assert_eq!(paths(&r, "empty_mask"), []);
    let point = |segment, t, radius| bae_model::FeatherPoint {
        segment,
        t,
        radius,
        ..Default::default()
    };
    let feather = |layer: &str| -> Vec<Vec<bae_model::FeatherPoint>> {
        paths(&r, layer).into_iter().map(|p| p.feather).collect()
    };
    assert_eq!(feather("one_point"), [[point(1, 0.25, 40.0)]]);
    let hold = |tension, p| bae_model::FeatherPoint {
        hold: true,
        tension,
        ..p
    };
    let inner = bae_model::FeatherPoint {
        inner: true,
        tension: 0.5,
        ..point(2, 0.5, 30.0)
    };
    assert_eq!(
        feather("points"),
        [[
            point(0, 0.1, 40.0),
            hold(0.25, point(1, 0.25, 20.0)),
            inner,
            hold(0.125, point(3, 0.75, 10.0)),
        ]]
    );
    let corner = |corner_angle, p| bae_model::FeatherPoint { corner_angle, ..p };
    assert_eq!(
        feather("corners"),
        [[
            corner(0.5, point(0, 1.0, 40.0)),
            corner(-0.25, point(2, 1.0, 25.0)),
        ]]
    );
    let keyed = feather("keyed");
    assert!(keyed.contains(&vec![point(0, 0.5, 40.0), point(2, 0.5, 10.0)]));
    assert!(keyed.contains(&vec![point(0, 0.25, 10.0), point(2, 0.75, 50.0)]));
    let many = feather("many_vertices");
    // A clockwise path: what is to the right of it is inside.
    let inside = |p| bae_model::FeatherPoint { inner: true, ..p };
    let want = [inside(point(10, 0.5, 40.0)), inside(point(299, 0.5, 20.0))];
    assert_eq!(many, [want]);
    assert_fresh_aep_round_trip("paths");

    let mask = |layer: &str| {
        let masks = format!("{}/layers/{layer}/masks", report.comps[0]);
        let masks = r.stage.prim(&PrimPath::new(&masks).unwrap()).unwrap();
        masks.children()[0].clone()
    };
    let (still, keyed) = (mask("empty_mask"), mask("keyed"));
    let closed = bae_model::BezierPath {
        closed: true,
        ..Default::default()
    };
    let keys = &r
        .stage
        .prim(&keyed)
        .unwrap()
        .attr("path")
        .unwrap()
        .keyframes;
    let (time, first) = keys.iter().next().unwrap();
    let set = |attr: &str, value| bae_model::Op::SetValue {
        path: still.clone(),
        attr: attr.into(),
        value: Some(value),
    };
    let ops = [
        // A path is read with whether it is a RotoBezier's.
        set("path", Value::Bezier(closed.clone().into())),
        set("roto_bezier", Value::Bool(false)),
        bae_model::Op::SetKeyframe {
            path: keyed.clone(),
            attr: "path".into(),
            time: *time,
            keyframe: bae_model::Keyframe {
                value: Value::Bezier(closed.into()),
                ..first.clone()
            },
        },
    ];
    r.stage
        .transact(&r.author, "Empty", |tx| {
            ops.into_iter().try_for_each(|op| tx.apply(op))
        })
        .unwrap();
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let bytes = bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes("paths"))).unwrap();
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("empty_paths_bae.aep"), &bytes).unwrap();
    }
    let dir = tempdir();
    let file = dir.join("empty_paths.aep");
    std::fs::write(&file, bytes).unwrap();
    assert_reads_back_as("paths", &r, &report, &file, false);
    std::fs::remove_dir_all(&dir).ok();
}

/// Shape paths with RotoBezier on (Layer › Mask and Shape Path › RotoBezier
/// in AE 26.2.1, `build_roto_shapes.jsx`), with and without keys, beside the
/// same path without it: read as RotoBezier, and written as AE writes them
/// (the stream's `tdsb` bit 24, no tensions), so that the project is saved as
/// an `.aep` and reads back the same. They were not written before, and an
/// `.aep` of a project with one was not saved at all.
#[test]
fn rotobezier_shape_paths_round_trip() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "roto_shapes");
    let path = |layer: &str| {
        format!(
            "{}/layers/{layer}/contents/Shape/contents/Outline",
            report.comps[0]
        )
    };
    let roto = |r: &Run, layer: &str| r.value(&path(layer), "roto_bezier");
    assert_eq!(roto(&r, "roto"), Some(Value::Bool(true)));
    assert_eq!(roto(&r, "roto_keyed"), Some(Value::Bool(true)));
    assert_ne!(roto(&r, "plain"), Some(Value::Bool(true)));
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    assert!(
        doc.report.unsupported.is_empty(),
        "{:#?}",
        doc.report.unsupported
    );
    let bytes = bae_interop_ae::aep::encode(&doc, &ae_defs(&fixture_bytes("roto_shapes"))).unwrap();
    // The paths' streams, as AE's file has them: the same flags, and no
    // tensions in any of their values.
    let streams = |bytes: &[u8]| -> Vec<(u32, usize)> {
        let mut out = vec![];
        let mut at = 0;
        while let Some(i) = find(&bytes[at..], b"om-s") {
            let oms = at + i;
            let sb = oms + find(&bytes[oms..], b"tdsb").unwrap();
            let flags = u32::from_be_bytes(bytes[sb + 8..sb + 12].try_into().unwrap());
            let end = find(&bytes[oms + 4..], b"om-s").map_or(bytes.len(), |j| oms + 4 + j);
            let tensions = (oms..end)
                .filter(|&j| bytes[j..].starts_with(b"omtn"))
                .map(|j| u32::from_be_bytes(bytes[j + 4..j + 8].try_into().unwrap()) as usize)
                .sum();
            out.push((flags, tensions));
            at = end;
        }
        out
    };
    let ours = streams(&bytes);
    assert_eq!(ours, streams(&fixture_bytes("roto_shapes")));
    assert_eq!(
        ours.iter().filter(|(f, _)| f & 0x0100_0000 != 0).count(),
        2,
        "{ours:x?}"
    );
    assert_fresh_aep_round_trip("roto_shapes");
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// An effect nothing defines (its plug-in is not installed): its values do not
/// make the list of parameters AE has of the plug-in. AE 26.2.1 resets controls
/// of such a file, or ends (L3tt3rM4pp3r2): it is told before a byte is written.
#[test]
fn a_plug_in_that_is_not_installed_is_told_before_it_is_written() {
    use bae_interop_ae::aep::{self, Unwritable};
    let mut r = Run::new();
    let report = import_aep(&mut r, "t4");
    let effects = PrimPath::new(&format!("{}/layers/controls/effects", report.comps[0])).unwrap();
    let effect = r.stage.prim(&effects).unwrap().children()[0].clone();
    let old = r.stage.prim(&effect).unwrap();
    let set = |attr: &str, value| bae_model::Op::SetValue {
        path: effect.clone(),
        attr: attr.to_owned(),
        value,
    };
    let mut ops: Vec<bae_model::Op> = old
        .attr_names()
        .into_iter()
        .filter(|a| a.starts_with("param:") || *a == "definition")
        .map(|a| set(a, None))
        .collect();
    let values = [
        ("match_name", Value::String("BAE test plug-in".into())),
        ("name", Value::String("Sorter".into())),
        ("param:0001", Value::Float(12.25)),
        ("param:0005", Value::Color([0.0, 0.2, 1.0, 1.0])),
    ];
    ops.extend(values.iter().map(|(a, v)| set(a, Some(v.clone()))));
    r.stage
        .transact(&r.author, "Plug-in", |tx| {
            ops.into_iter().try_for_each(|op| tx.apply(op))
        })
        .unwrap();
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let aes = ae_defs(&fixture_bytes("t4"));
    let listed = aep::unwritable(&doc, &aes);
    let what: Vec<_> = listed.iter().map(|l| l.what.clone()).collect();
    assert_eq!(what, [Unwritable::NoPlugIn("Sorter".into())]);
    assert!(aep::encode(&doc, &aes).is_err());
    let rest = aep::without_unwritable(&doc, &aes);
    assert!(aep::encode(&rest, &aes).is_ok());

    // Installed, with all its parameters.
    let slider = ParamKind::Slider {
        valid_min: 0.0,
        valid_max: 100.0,
        slider_min: 0.0,
        slider_max: 100.0,
        precision: 1,
        integer: false,
        display: "none".into(),
    };
    let installed = EffectDef {
        params: vec![
            param(1, "Amount", slider),
            param(5, "Tint", ParamKind::Color),
            param(6, "Reverse", ParamKind::Checkbox),
        ],
        ..aes("ADBE Slider Control").unwrap()
    };
    let defs = |m: &str| match m {
        "BAE test plug-in" => Some(installed.clone()),
        m => aes(m),
    };
    assert_eq!(aep::unwritable(&doc, &defs), []);
    let bytes = aep::encode(&doc, &defs).unwrap();
    let [list] = part_lists(&bytes, "BAE test plug-in-0006")[..] else {
        panic!("one list");
    };
    // The layer, the parameters, Compositing Options.
    let count = list.windows(4).position(|w| w == b"parn").unwrap() + 8;
    assert_eq!(list[count..count + 4], [0, 0, 0, 5]);

    // What the plug-in keeps of a new one is in it, as in AE's own; what the
    // project has of the effect is written as it is.
    struct Keeps<F>(F);
    impl<F: Fn(&str) -> Option<EffectDef>> aep::EffectDefs for Keeps<F> {
        fn def(&self, name: &str) -> Option<EffectDef> {
            (self.0)(name)
        }
        fn new_state(&self, name: &str) -> Option<Vec<u8>> {
            (name == "BAE test plug-in").then(|| b"new".to_vec())
        }
    }
    let own = |bytes: &[u8]| -> Vec<Vec<u8>> {
        // (Other effects have some too, not of this length.)
        let chunks = bytes.windows(8 + 3);
        let ours = chunks.filter(|c| c[..8] == *b"sdat\0\0\0\x03");
        ours.map(|c| c[8..].to_vec()).collect()
    };
    assert_eq!(own(&bytes), Vec::<Vec<u8>>::new());
    let defs = Keeps(defs);
    assert_eq!(own(&aep::encode(&doc, &defs).unwrap()), [b"new"]);
    let kept = set(
        bae_model::effect::STATE_ATTR,
        Some(Value::Bytes(b"old".to_vec().into())),
    );
    r.stage
        .transact(&r.author, "Kept", |tx| tx.apply(kept))
        .unwrap();
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    assert_eq!(own(&aep::encode(&doc, &defs).unwrap()), [b"old"]);
}

/// t4 with its Dropdown Menu Control as a plug-in's effect: AE defines both
/// alike.
fn with_a_plug_in() -> Vec<u8> {
    let mut bytes = fixture_bytes("t4");
    let (pseudo, plug_in) = (b"Pseudo/", b"Plugin/");
    let mut at = 0;
    while let Some(i) = bytes[at..].windows(7).position(|w| w == pseudo) {
        at += i;
        bytes[at..at + 7].copy_from_slice(plug_in);
    }
    assert!(at > 0);
    bytes
}

/// The body of each `parT` list with a parameter named `param`.
fn part_lists<'a>(bytes: &'a [u8], param: &str) -> Vec<&'a [u8]> {
    let starts = bytes.windows(4).enumerate();
    starts
        .filter(|(_, w)| w == b"parT")
        .map(|(i, _)| {
            let len = u32::from_be_bytes(bytes[i - 4..i].try_into().unwrap()) as usize;
            &bytes[i + 4..i + len]
        })
        .filter(|part| part.windows(param.len()).any(|w| w == param.as_bytes()))
        .collect()
}

/// A plug-in's effect in a project from AE, the plug-in not installed: its
/// definition is kept with the project and written back as it was, whatever
/// the app says of a plug-in of that name.
#[test]
fn a_plug_ins_definition_is_written_as_the_project_had_it() {
    let bytes = with_a_plug_in();
    let dir = tempdir();
    let file = dir.join("plugin.aep");
    std::fs::write(&file, &bytes).unwrap();
    let mut r = Run::new();
    let report = r.import(&file);
    let layer = format!("{}/layers/controls/effects", report.comps[0]);
    let effects = r.stage.prim(&PrimPath::new(&layer).unwrap()).unwrap();
    let effect = effects
        .children()
        .into_iter()
        .find(|e| {
            let name = r.value(e.as_str(), "match_name");
            name.is_some_and(|n| n.as_str().is_some_and(|n| n.starts_with("Plugin/")))
        })
        .expect("the plug-in's effect")
        .clone();
    let mn = r.value(effect.as_str(), "match_name").unwrap();
    let mn = mn.as_str().unwrap();
    assert_eq!(r.value(effect.as_str(), "definition"), None);
    let menu = format!("{mn}-0001");
    let theirs = part_lists(&bytes, &menu);
    assert!(!theirs.is_empty());

    let aes = ae_defs(&bytes);
    // Another version of it, with a slider where the project has a menu.
    let other = |params: &[(u32, bool)]| EffectDef {
        params: params
            .iter()
            .map(|(id, menu)| EffectParamDef {
                kind: if *menu {
                    ParamKind::Popup { options: vec![] }
                } else {
                    ParamKind::Angle
                },
                ..param(*id, "Other", ParamKind::Angle)
            })
            .collect(),
        ..aes(mn).unwrap()
    };
    let write = |r: &Run, installed: Option<EffectDef>| {
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let defs = |m: &str| if m == mn { installed.clone() } else { aes(m) };
        bae_interop_ae::aep::encode(&doc, &defs).unwrap()
    };
    // What a new file cannot carry, and whether the effect is left out of one.
    let lacks = |r: &Run, installed: Option<EffectDef>| {
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let defs = |m: &str| if m == mn { installed.clone() } else { aes(m) };
        let listed = bae_interop_ae::aep::unwritable(&doc, &defs);
        let rest = bae_interop_ae::aep::without_unwritable(&doc, &defs);
        assert_eq!(bae_interop_ae::aep::unwritable(&rest, &defs), []);
        let bytes = bae_interop_ae::aep::encode(&rest, &defs).unwrap();
        let what: Vec<_> = listed.into_iter().map(|l| l.what).collect();
        (what, part_lists(&bytes, &menu).is_empty())
    };
    for installed in [None, Some(other(&[(1, false)]))] {
        assert_eq!(lacks(&r, installed.clone()), (vec![], false));
        let ours = write(&r, installed);
        let written = part_lists(&ours, &menu);
        // In the effect alone, not in the project's list of definitions.
        assert_eq!(written, [theirs[0]]);
        let file = dir.join("again.aep");
        std::fs::write(&file, &ours).unwrap();
        assert_reads_back_as("plug-in", &r, &report, &file, false);
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            std::fs::write(Path::new(&out).join("plugin_kept_bae.aep"), &ours).unwrap();
        }
    }

    // A parameter the project's version lacks: from what is installed.
    r.stage
        .transact(&r.author, "Newer", |tx| {
            tx.apply(bae_model::Op::SetValue {
                path: effect.clone(),
                attr: "param:0002".into(),
                value: Some(Value::Float(30.0)),
            })
        })
        .unwrap();
    let newer = other(&[(1, true), (2, false)]);
    assert_eq!(lacks(&r, Some(newer.clone())), (vec![], false));
    let ours = write(&r, Some(newer));
    let [written] = part_lists(&ours, &menu)[..] else {
        panic!("one list");
    };
    assert!(written.windows(5).any(|w| w == b"Other"));
    // Nothing installed that has it: told before anything is written.
    let effect_name = r.value(effect.as_str(), "name").unwrap();
    let effect_name = effect_name.as_str().unwrap().to_owned();
    use bae_interop_ae::aep::Unwritable;
    let told = vec![Unwritable::NoPlugIn(effect_name.clone())];
    assert_eq!(lacks(&r, None), (told, true));
    // The version installed lacks it: written without that parameter.
    let older = other(&[(1, true)]);
    let (told, whole) = lacks(&r, Some(older));
    let [
        Unwritable::EffectParameter {
            effect, id, name, ..
        },
    ] = &told[..]
    else {
        panic!("{told:?}");
    };
    assert_eq!((effect, *id, name.as_str()), (&effect_name, 2, "0002"));
    assert!(!whole);
    std::fs::remove_dir_all(&dir).ok();
}

/// `chunk` put into `bytes` at `at`, the lists around it that much longer.
fn insert_chunk(bytes: &mut Vec<u8>, at: usize, chunk: &[u8]) {
    let size =
        |b: &[u8], i: usize| u32::from_be_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
    let mut list = 0;
    loop {
        let len = size(bytes, list);
        let grown = (len + chunk.len()) as u32;
        bytes[list + 4..list + 8].copy_from_slice(&grown.to_be_bytes());
        let end = list + 8 + len;
        let mut child = list + 12;
        let within = loop {
            let next = child + 8 + size(bytes, child).next_multiple_of(2);
            if child == at || child >= end {
                break None;
            }
            if at < next {
                break Some(child);
            }
            child = next;
        };
        match within {
            Some(child) => list = child,
            None => break,
        }
    }
    bytes.splice(at..at, chunk.iter().copied());
}

/// What a plug-in keeps besides its parameters (AE's sequence data, `sdat`: an
/// Element 3D scene, whose mocha project it is): it stays with the effect, the
/// plug-in installed or not, and goes back into an .aep as it was.
#[test]
fn what_a_plug_in_keeps_besides_its_parameters_stays() {
    let mut bytes = with_a_plug_in();
    // An odd number of bytes: chunks are padded, and the data does not say so.
    let state = b"F2485A7B-B8B8-42D2-89D9-26BF68A0792F\0";
    let mut chunk = b"sdat\0\0\0\x25".to_vec();
    chunk.extend(state);
    chunk.push(0);
    // After the parameters of each `LIST` `sspc` that follows its matchName.
    let named = |i: &usize| bytes[i - 48..].starts_with(b"Plugin/");
    let is_effect = bytes.windows(4).enumerate().filter(|(_, w)| w == b"sspc");
    let lists: Vec<usize> = is_effect.map(|(i, _)| i).filter(named).collect();
    assert!(!lists.is_empty());
    for effect in lists.into_iter().rev() {
        let pgui = bytes[effect..].windows(4).position(|w| w == b"pgui");
        insert_chunk(&mut bytes, effect + pgui.unwrap(), &chunk);
    }
    let dir = tempdir();
    let file = dir.join("keeps.aep");
    std::fs::write(&file, &bytes).unwrap();
    let mut r = Run::new();
    let report = r.import(&file);
    let all = r.stage.traverse().into_iter();
    let keeps: Vec<PrimPath> = all
        .filter(|p| {
            let name = r.value(p.as_str(), "match_name");
            name.is_some_and(|n| n.as_str().is_some_and(|n| n.starts_with("Plugin/")))
        })
        .collect();
    let [effect] = &keeps[..] else {
        panic!("one effect: {keeps:?}");
    };
    let value = |r: &Run| r.value(effect.as_str(), "state");
    assert_eq!(value(&r), Some(Value::Bytes(state.to_vec().into())));

    let aes = ae_defs(&bytes);
    let write = |r: &Run| {
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        let none = |m: &str| Some(m).filter(|m| !m.starts_with("Plugin/")).and_then(&aes);
        bae_interop_ae::aep::encode(&doc, &none).unwrap()
    };
    let ours = write(&r);
    let at = |b: &[u8], what: &[u8]| -> Vec<usize> {
        let found = b.windows(what.len()).enumerate();
        found.filter(|(_, w)| *w == what).map(|(i, _)| i).collect()
    };
    // Once: the definition of the effect in the project's list has none.
    let [once] = at(&ours, &chunk)[..] else {
        panic!("{:?}", at(&ours, &chunk));
    };
    assert_eq!(&ours[once + chunk.len()..][..4], b"pgui");
    let again = dir.join("again.aep");
    std::fs::write(&again, &ours).unwrap();
    let mut read = Run::new();
    let comp = read.import(&again).comps[0].clone();
    let there = effect
        .as_str()
        .replacen(report.comps[0].as_str(), comp.as_str(), 1);
    assert_eq!(
        read.value(&there, "state"),
        Some(Value::Bytes(state.to_vec().into()))
    );

    // The project opened and saved into its file: untouched with another edit,
    // else what the plug-in keeps now.
    let mut open = Run::new();
    let doc = bae_interop_ae::aep::read_aep(&bytes, "keeps.aep").unwrap();
    bae_interop_ae::open_document_into(&doc, &file, &mut open.stage, &effects).unwrap();
    let export = |r: &Run| bae_interop_ae::export::export(&r.stage, &Default::default());
    let before = export(&open);
    let mut all = open.stage.traverse().into_iter();
    let effect = all
        .find(|p| {
            let name = open.value(p.as_str(), "match_name");
            name.is_some_and(|n| n.as_str().is_some_and(|n| n.starts_with("Plugin/")))
        })
        .unwrap();
    let set = |r: &mut Run, attr: &str, value| {
        let op = bae_model::Op::SetValue {
            path: effect.clone(),
            attr: attr.to_owned(),
            value: Some(value),
        };
        r.stage
            .transact(&r.author, "Edit", |tx| tx.apply(op))
            .unwrap();
    };
    let saved =
        |r: &Run| bae_interop_ae::aep::encode_edits(&bytes, &before, &export(r), &aes).unwrap();
    let there = at(&bytes, &chunk).len();
    set(&mut open, "enabled", Value::Bool(false));
    assert_eq!(at(&saved(&open), &chunk).len(), there);
    set(
        &mut open,
        "state",
        Value::Bytes(b"another scene".to_vec().into()),
    );
    let saved = saved(&open);
    assert_eq!(at(&saved, b"sdat\0\0\0\x0danother scene").len(), 1);
    assert_eq!(at(&saved, &chunk).len(), there - 1);
    std::fs::remove_dir_all(&dir).ok();
}

/// Custom data an installed plug-in has: its default is in the effect's
/// parameter list, as AE writes it.
#[test]
fn a_plug_ins_custom_data_has_its_default() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "t4");
    let layer = format!("{}/layers/controls/effects", report.comps[0]);
    let effects = r.stage.prim(&PrimPath::new(&layer).unwrap()).unwrap();
    let effect = effects.children()[0].clone();
    let mut ops: Vec<bae_model::Op> = r
        .stage
        .prim(&effect)
        .unwrap()
        .attr_names()
        .into_iter()
        .filter(|a| a.starts_with("param:") || *a == "definition")
        .map(|a| bae_model::Op::SetValue {
            path: effect.clone(),
            attr: a.to_owned(),
            value: None,
        })
        .collect();
    ops.push(bae_model::Op::SetValue {
        path: effect,
        attr: "match_name".into(),
        value: Some(Value::String("BAE test curve".into())),
    });
    r.stage
        .transact(&r.author, "Plug-in", |tx| {
            ops.into_iter().try_for_each(|op| tx.apply(op))
        })
        .unwrap();
    let def = EffectDef {
        match_name: "BAE test curve".into(),
        name: "Curve".into(),
        category: String::new(),
        plugin: None,
        params: vec![EffectParamDef {
            default: Some(Value::Bytes(b"default data".to_vec().into())),
            ..param(1, "Data", ParamKind::ArbitraryData)
        }],
        thread_safe: true,
        gpu: false,
    };
    let aes = ae_defs(&fixture_bytes("t4"));
    let defs = |m: &str| {
        (m == def.match_name)
            .then(|| def.clone())
            .or_else(|| aes(m))
    };
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let bytes = bae_interop_ae::aep::encode(&doc, &defs).unwrap();
    let [part] = part_lists(&bytes, "BAE test curve-0001")[..] else {
        panic!("one list");
    };
    let data = b"aRbp\0\0\0\x0cdefault data";
    let count = |b: &[u8]| b.windows(data.len()).filter(|w| w == data).count();
    assert_eq!(count(part), 1);
    // And in the effect itself, which has none of its own.
    assert_eq!(count(&bytes), 2);
}

/// Footage in each format AE imports (`build_formats.jsx`) comes back from
/// BAE's own `.aep`, and so do formats only BAE has and a file without an
/// extension: AE opens the project, says it cannot read those and shows them
/// as missing, with their path.
#[test]
fn footage_of_any_format_goes_into_a_new_aep() {
    assert_fresh_aep_round_trip("formats");

    let mut r = Run::new();
    let report = import_aep(&mut r, "formats");
    let others = [
        ("movie.mkv", "movie.webm"),
        ("sound.mp3", "sound.flac"),
        ("still.png", "still.jp2"),
        ("still.webp", "still"),
    ];
    let folder = "/private/tmp/bae-aep-formats/";
    let mut renamed = 0;
    for asset in &report.assets {
        let path = r.value(asset.as_str(), "file:original").unwrap();
        let from = path.as_str().unwrap().strip_prefix(folder).unwrap();
        let Some((_, to)) = others.iter().find(|(f, _)| *f == from) else {
            continue;
        };
        let set = |attr: &str, value: Value| bae_model::Op::SetValue {
            path: asset.clone(),
            attr: attr.into(),
            value: Some(value),
        };
        let path = format!("/private/tmp/bae-no-such-folder/{to}");
        let ops = [
            set("file:original", Value::String(path)),
            set("name", Value::String((*to).to_owned())),
            // AE keeps whole seconds.
            set("file:mtime", Value::Int(1_797_956_520_000)),
        ];
        r.stage
            .transact(&r.author, "Other", |tx| {
                ops.into_iter().try_for_each(|op| tx.apply(op))
            })
            .unwrap();
        renamed += 1;
    }
    assert_eq!(renamed, others.len());
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let bytes = bae_interop_ae::aep::encode(&doc, &|_: &str| None).unwrap();
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("other_formats_bae.aep"), &bytes).unwrap();
    }
    let dir = tempdir();
    let file = dir.join("other.aep");
    std::fs::write(&file, bytes).unwrap();
    assert_reads_back_as("other formats", &r, &report, &file, false);
    std::fs::remove_dir_all(&dir).ok();
}

/// A project whose footage BAE cannot read, or never saw, can be saved: what
/// AE has of a source BAE has none for goes back as it was, and an item
/// without a file is AE's placeholder.
#[test]
fn footage_without_a_file_goes_into_a_new_aep() {
    // An image sequence in alphabetical order (`build_sequences.jsx`): its
    // first frame here.
    let mut r = Run::new();
    let report = import_aep(&mut r, "sequences");
    let folder = "/private/tmp/bae-aep-sequences/";
    let of = |r: &Run, attr: &str| -> Vec<Option<Value>> {
        let assets = report.assets.iter();
        assets.map(|a| r.value(a.as_str(), attr)).collect()
    };
    let text = |s: String| Some(Value::String(s));
    let mut files = of(&r, "file:original");
    files.sort_by_key(|f| format!("{f:?}"));
    let names = ["apple 1.png", "cat 3.png", "frame_5.png"];
    assert_eq!(files, names.map(|n| text(format!("{folder}{n}"))));
    let kept = "ae:footage_source";
    assert_eq!(of(&r, kept).iter().flatten().count(), 1);
    assert_fresh_aep_round_trip("sequences");

    // The frames' names go back; not once it is another file.
    let write = |r: &Run| {
        let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
        bae_interop_ae::aep::encode(&doc, &|_: &str| None).unwrap()
    };
    let has = |bytes: &[u8], what: &str| bytes.windows(what.len()).any(|w| w == what.as_bytes());
    let bytes = write(&r);
    assert!(has(&bytes, "bird 2.png"));
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("no_file_bae.aep"), &bytes).unwrap();
    }
    let mut assets = report.assets.iter();
    let has_kept = |a: &&PrimPath| r.value(a.as_str(), kept).is_some();
    let asset = assets.find(has_kept).unwrap().clone();
    let change = |r: &mut Run, changes: Vec<(&str, Option<Value>)>| {
        r.stage
            .transact(&r.author, "Footage", |tx| {
                changes.into_iter().try_for_each(|(attr, value)| {
                    tx.apply(bae_model::Op::SetValue {
                        path: asset.clone(),
                        attr: attr.into(),
                        value,
                    })
                })
            })
            .unwrap();
    };
    change(
        &mut r,
        vec![("file:original", text(format!("{folder}other.png")))],
    );
    let bytes = write(&r);
    assert!(!has(&bytes, "bird 2.png") && has(&bytes, "other.png"));

    // Nothing known of it but its name.
    change(
        &mut r,
        ["file:original", "width", "height", "duration", "frame_rate"]
            .map(|attr| (attr, None))
            .to_vec(),
    );
    let bytes = write(&r);
    let dir = tempdir();
    let file = dir.join("no_file.aep");
    std::fs::write(&file, &bytes).unwrap();
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("nothing_known_bae.aep"), &bytes).unwrap();
    }
    let mut back = Run::new();
    let again = back.import(&file);
    let kinds: Vec<_> = again
        .assets
        .iter()
        .filter_map(|a| back.value(a.as_str(), "kind"))
        .filter(|k| *k == Value::Enum("placeholder".into()))
        .collect();
    assert_eq!(kinds.len(), 1);

    // A movie and a sequence without their timing or size.
    let mut r = Run::new();
    let report = import_aep(&mut r, "t23");
    let ops: Vec<_> = report
        .assets
        .iter()
        .flat_map(|a| {
            ["width", "height", "duration", "frame_rate"].map(|attr| bae_model::Op::SetValue {
                path: a.clone(),
                attr: attr.into(),
                value: None,
            })
        })
        .collect();
    r.stage
        .transact(&r.author, "Unknown", |tx| {
            ops.into_iter().try_for_each(|op| tx.apply(op))
        })
        .unwrap();
    let bytes = write(&r);
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("no_timing_bae.aep"), &bytes).unwrap();
    }
    std::fs::write(&file, &bytes).unwrap();
    let again = Run::new().import(&file);
    assert_eq!(again.assets.len(), report.assets.len());
    std::fs::remove_dir_all(&dir).ok();
}

/// AE does not render an Invert without data of its own (and stops answering
/// with a Color Stabilizer without): one added in BAE goes into an .aep with
/// what a new one has in AE.
#[test]
fn effects_added_in_bae_have_the_data_ae_needs() {
    let mut r = Run::new();
    import_aep(&mut r, "t4");
    let mut all = r.stage.traverse().into_iter();
    let effect = all
        .find(|p| r.value(p.as_str(), "match_name") == Some(Value::String("ADBE Invert".into())))
        .unwrap();
    assert!(r.value(effect.as_str(), "state").is_some());
    let op = bae_model::Op::SetValue {
        path: effect.clone(),
        attr: "state".into(),
        value: None,
    };
    r.stage
        .transact(&r.author, "Edit", |tx| tx.apply(op))
        .unwrap();
    let doc = bae_interop_ae::export::export(&r.stage, &Default::default());
    let aes = ae_defs(&fixture_bytes("t4"));
    let ours = bae_interop_ae::aep::encode(&doc, &aes).unwrap();
    let mut new = b"sdat\0\0\x24\x20".to_vec();
    new.resize(8 + 9248, 0);
    assert_eq!(ours.windows(new.len()).filter(|w| *w == new).count(), 1);
}

/// Keyframes that are not in the file are found, with where they should be.
#[test]
fn keyframes_missing_from_a_file_are_found() {
    use bae_interop_ae::{aep, export};
    let mut r = Run::new();
    let report = import_aep(&mut r, "long_lists");
    let doc = export::export(&r.stage, &Default::default());
    let bytes = aep::encode(&doc, &ae_defs(&fixture_bytes("long_lists"))).unwrap();
    assert_eq!(aep::missing(&doc, &bytes, true), None);
    let layer = PrimPath::new(&format!("{}/layers/Keys", report.comps[0])).unwrap();
    r.stage
        .transact(&r.author, "Key", |tx| {
            tx.apply(bae_model::Op::SetKeyframe {
                path: layer,
                attr: "transform:opacity".into(),
                time: Time::from_seconds(3.0),
                keyframe: bae_model::Keyframe::linear(Value::Float(5.0)),
            })
        })
        .unwrap();
    let more = export::export(&r.stage, &Default::default());
    let missing = aep::missing(&more, &bytes, true).unwrap();
    assert_eq!(missing.place, "Long lists › Keys");
    assert_eq!(
        (missing.what, missing.count.1 - missing.count.0),
        ("keyframes", 1)
    );
    assert_eq!(aep::missing(&more, &bytes, false), None);
}

/// AE 26's 3D shapes: every option, the material and the compositing
/// options, whichever the shape (build_meshes.jsx changed every one).
#[test]
fn mesh_layers_come_in_with_their_options() {
    let mut r = Run::new();
    let report = import_aep(&mut r, "meshes");
    let mut lost = report.entries.iter().filter(|e| e.what != "bit_depth");
    assert!(lost.next().is_none(), "{:?}", report.entries);
    let value = |comp: &str, layer: &str, attr: &str, at: f64| {
        let mut comps = report.comps.iter();
        let comp = comps.find(|c| c.name() == comp).unwrap();
        let path = PrimPath::new(&format!("{comp}/layers/{layer}")).unwrap();
        let prim = r.stage.prim(&path).unwrap();
        let keys = prim
            .attr(attr)
            .map(|a| a.keyframes.clone())
            .unwrap_or_default();
        let key = keys.get(&Time::from_seconds(at)).map(|k| k.value.clone());
        let unset = || {
            let def = bae_model::schema::attr_def(&bae_model::PrimType::LAYER, attr)?;
            def.default.to_value()
        };
        key.or_else(|| prim.value(attr).cloned()).or_else(unset)
    };
    let number = |layer: &str, attr: &str| match value("Changed", layer, attr, 0.0) {
        Some(Value::Float(f)) => f,
        Some(Value::Int(i)) => i as f64,
        Some(Value::Bool(b)) => f64::from(u8::from(b)),
        other => panic!("{layer}: {attr}: {other:?}"),
    };
    for (i, (layer, shape)) in [
        ("Cube", "cube"),
        ("Sphere", "sphere"),
        ("Plane", "plane"),
        ("Torus", "torus"),
        ("Cone", "cone"),
        ("Cylinder", "cylinder"),
    ]
    .into_iter()
    .enumerate()
    {
        for comp in ["Defaults", "Changed"] {
            assert_eq!(
                value(comp, layer, "mesh:shape", 0.0),
                Some(Value::Enum(shape.into()))
            );
            assert_eq!(
                value(comp, layer, "kind", 0.0),
                Some(Value::Enum("mesh".into()))
            );
        }
        // As AE makes them: BAE's defaults.
        assert_eq!(
            value("Defaults", layer, "mesh:roughness", 0.0),
            Some(Value::Float(30.0))
        );
        // The first option has keyframes, the second an expression.
        let first = [
            "width",
            "radius",
            "width",
            "ring_radius",
            "top_radius",
            "radius",
        ][i];
        let end = value("Changed", layer, &format!("mesh:{first}"), 1.0);
        assert_eq!(end, Some(Value::Float(80.0 + i as f64)), "{layer}");
        assert_eq!(number(layer, "mesh:metallic"), 54.0, "{layer}");
        assert_eq!(number(layer, "mesh:emission_intensity"), 58.0, "{layer}");
        let color = value("Changed", layer, "mesh:base_color", 0.0);
        let Some(Value::Color([r, g, b, _])) = color else {
            panic!("{color:?}")
        };
        for (got, want) in [(r, 0.25), (g, 0.4), (b, 0.6)] {
            assert!((got - want).abs() < 1e-3, "{layer}: {got} for {want}");
        }
    }
    for (layer, attr, want) in [
        ("Cube", "mesh:depth", 36.0),
        ("Cube", "mesh:bevel_radius", 5.0),
        ("Sphere", "mesh:slice_caps", 0.0),
        ("Sphere", "mesh:slice_start", 39.0),
        ("Sphere", "mesh:invert_slice", 1.0),
        ("Cylinder", "material:casts_shadows", 1.0),
        ("Plane", "mesh:corner_radius", 38.0),
        ("Plane", "material:accepts_shadows", 0.0),
        ("Torus", "mesh:caps", 0.0),
        ("Torus", "mesh:pipe_sides", 41.0),
        ("Cone", "mesh:bottom_cap", 0.0),
        ("Cone", "mesh:bevel_bottom_radius", 9.0),
        ("Cylinder", "mesh:top_cap", 0.0),
        ("Cylinder", "mesh:slice_end", 51.0),
        ("Cylinder", "mesh:bevel_sides", 7.0),
    ] {
        assert_eq!(number(layer, attr), want, "{layer}: {attr}");
    }
}

/// A project OCIO manages the colors of: engine, working space, display and the space of each
/// file go into a new `.aep` and into the project's own, and come back. A file without a space
/// of its own gets the one After Effects 26.2.1 writes for it, and is still without one.
#[test]
fn ocio_projects_go_out_and_come_back() {
    use bae_interop_ae::{aep, export};
    let bytes = fixture_bytes("footage_tracks");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "p.aep").unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, Path::new("p.aep"), &mut stage, &effects).unwrap();
        stage
    };
    let defs = ae_defs(&bytes);
    let mut stage = open(&bytes);
    let before = export::export(&stage, &Default::default());
    let is_file = |stage: &Stage, p: &PrimPath| {
        let view = stage.prim(p);
        view.is_some_and(|v| v.value("file:original").is_some())
    };
    let files: Vec<PrimPath> = stage.traverse();
    let files: Vec<PrimPath> = files.into_iter().filter(|p| is_file(&stage, p)).collect();
    assert!(!files.is_empty());
    let config = bae_color::ocio::config("ACES 1.2").unwrap();
    let project = PrimPath::new("/project").unwrap();
    let set = [
        (
            project.clone(),
            "ae:colorManagement",
            r#"{"colorManagementSystem":1,"ocioConfigurationFile":"ACES 1.2"}"#.to_owned(),
        ),
        (
            project.clone(),
            "working_space",
            "ACES/ACES - ACEScct".into(),
        ),
        (
            project.clone(),
            "ae:displayColorSpace",
            config.view_json("ACES/Rec.709").unwrap(),
        ),
        (
            files[0].clone(),
            "color_space",
            "Utility/Utility - sRGB - Texture".into(),
        ),
    ];
    let says = |stage: &Stage| {
        set.clone().map(|(path, attr, _)| {
            let view = stage.prim(&path).unwrap();
            let value = view.value(attr).and_then(Value::as_str);
            value.unwrap_or_default().to_owned()
        })
    };
    stage
        .transact(&AuthorId::system(), "Settings", |tx| {
            set.clone().into_iter().try_for_each(|(path, attr, value)| {
                tx.apply(bae_model::Op::SetValue {
                    path,
                    attr: attr.into(),
                    value: Some(Value::String(value)),
                })
            })
        })
        .unwrap();
    let after = export::export(&stage, &Default::default());
    let new = aep::encode(&after, &defs).unwrap();
    let edited = aep::encode_edits(&bytes, &before, &after, &defs).unwrap();
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("ocio_new.aep"), &new).unwrap();
        std::fs::write(Path::new(&out).join("ocio_edited.aep"), &edited).unwrap();
    }
    let role = config.space_json("ACES - ACES2065-1").unwrap();
    let count = |bytes: &[u8], text: &str| {
        let text = text.as_bytes();
        bytes.windows(text.len()).filter(|w| *w == text).count()
    };
    for bytes in [&new, &edited] {
        let back = open(bytes);
        assert_eq!(says(&back), set.clone().map(|(.., value)| value));
        assert_eq!(count(bytes, &role), files.len() - 1);
        for file in &files[1..] {
            assert!(back.prim(file).unwrap().value("color_space").is_none());
        }
    }
}

/// The working space, linearized or blended with a gamma of 1, goes into a
/// new file and into the project's own: AE's profile as AE had it, one BAE
/// makes for a space chosen in BAE. A space BAE knows nothing of is named
/// before it is left out. (working_space: a project BAE wrote, saved by AE.)
#[test]
fn working_spaces_go_out() {
    use bae_interop_ae::{aep, export};
    let bytes = fixture_bytes("working_space");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "p.aep").unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, Path::new("p.aep"), &mut stage, &effects).unwrap();
        stage
    };
    let project = PrimPath::new("/project").unwrap();
    let settings = |stage: &Stage| {
        let p = stage.prim(&project).unwrap();
        let space = p.value("working_space").and_then(Value::as_str);
        let on = |a| p.value(a).and_then(Value::as_bool) == Some(true);
        (
            space.unwrap_or_default().to_owned(),
            on("linearize"),
            on("blend_colors_using_gamma_1"),
        )
    };
    // The JSON after `PwCs`.
    let profile = |bytes: &[u8]| {
        let at = bytes.windows(4).position(|w| w == b"PwCs").unwrap() + 10;
        assert_eq!(&bytes[at..at + 4], b"Utf8");
        let len = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        bytes[at + 8..at + 8 + len].to_vec()
    };
    let defs = ae_defs(&bytes);
    let mut stage = open(&bytes);
    let theirs = ("sRGB IEC61966-2.1".to_owned(), true, false);
    assert_eq!(settings(&stage), theirs);
    let before = export::export(&stage, &Default::default());
    let new = aep::encode(&before, &defs).unwrap();
    assert_eq!(settings(&open(&new)), theirs);
    assert_eq!(profile(&new), profile(&bytes));
    // `bae_motion::project_settings::WORKING_SPACES`.
    for space in [
        "",
        "sRGB IEC61966-2.1",
        "HDTV (Rec. 709)",
        "Rec.709 Gamma 2.4",
        "Rec.2020 Gamma 2.4",
        "Rec.2100 PQ",
        "Rec.2100 HLG W100",
        "P3 D65 Gamma 2.4",
        "P3 D65 Gamma 2.6",
        "Adobe RGB (1998)",
        "image P3",
        "ProPhoto RGB",
        "ACEScg ACES Working Space AMPAS S-2014-004",
        "ACEScct",
    ] {
        for (linearize, blend) in [(false, false), (true, false), (false, true)] {
            stage
                .transact(&AuthorId::system(), "Settings", |tx| {
                    let all = [
                        ("working_space", Value::String(space.into())),
                        ("linearize", Value::Bool(linearize)),
                        ("blend_colors_using_gamma_1", Value::Bool(blend)),
                    ];
                    all.into_iter().try_for_each(|(attr, value)| {
                        tx.apply(bae_model::Op::SetValue {
                            path: project.clone(),
                            attr: attr.into(),
                            value: Some(value),
                        })
                    })
                })
                .unwrap();
            let after = export::export(&stage, &Default::default());
            let new = aep::encode(&after, &defs).unwrap();
            let edited = aep::encode_edits(&bytes, &before, &after, &defs).unwrap();
            let is = (space.to_owned(), linearize, blend);
            assert_eq!(settings(&open(&new)), is);
            assert_eq!(settings(&open(&edited)), is);
            if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
                let n = space.chars().filter(char::is_ascii_alphanumeric);
                let n: String = n.chain([if linearize { 'l' } else { 'n' }]).collect();
                std::fs::write(Path::new(&out).join(format!("ws_{n}_new.aep")), &new).unwrap();
                let name = format!("ws_{n}_edited.aep");
                std::fs::write(Path::new(&out).join(name), &edited).unwrap();
            }
        }
    }
    let mut unknown = export::export(&stage, &Default::default());
    let settings = unknown.prims.iter_mut().find(|p| p.name == "project");
    settings.unwrap().spec.attrs.insert(
        "working_space".into(),
        bae_model::AttrSpec::with_value(Value::String("Somebody's".into())),
    );
    let lost = aep::unwritable(&unknown, &defs);
    assert_eq!(
        lost[0].what,
        aep::Unwritable::WorkingSpace("Somebody's".into())
    );
    assert!(aep::encode(&unknown, &defs).is_err());
    let less = aep::without_unwritable(&unknown, &defs);
    assert!(aep::encode(&less, &defs).is_ok());
}

/// Comments of items and layers, Interpret Footage's alpha, linear light and
/// loops, and the time display (build_notes.jsx): read, written, and changed in the
/// file they are from.
#[test]
fn comments_and_footage_settings_go_both_ways() {
    use bae_interop_ae::{aep, export};
    let bytes = fixture_bytes("notes");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "p.aep").unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, Path::new("p.aep"), &mut stage, &effects).unwrap();
        stage
    };
    // What each item and layer has of these, by its name.
    let of = |stage: &Stage| {
        let mut out = std::collections::BTreeMap::new();
        for path in stage.traverse() {
            let prim = stage.prim(&path).unwrap();
            let mut has = Vec::new();
            for attr in [
                "alpha_mode",
                "premultiply_color",
                "invert_alpha",
                "linear_light",
                "loop",
                "comment",
                "ae:comment",
                "time_display",
            ] {
                has.extend(prim.value(attr).map(|v| match v {
                    Value::Color(c) => format!("{attr} {:.2?}", &c[..3]),
                    Value::Bool(b) => format!("{attr} {b}"),
                    Value::Int(i) => format!("{attr} {i}"),
                    v => format!("{attr} {}", v.as_str().unwrap()),
                }));
            }
            if !has.is_empty() {
                out.insert(path.name().to_owned(), has.join(", "));
            }
        }
        out
    };
    let rows = |rows: &[(&str, &str)]| {
        let rows = rows.iter().map(|(a, b)| (a.to_string(), b.to_string()));
        rows.collect::<std::collections::BTreeMap<_, _>>()
    };
    // (All of them are a picture that has alpha: it is said, or it would be written as one
    // without, which AE shows opaque.)
    let theirs = rows(&[
        ("As_it_is", "alpha_mode straight"),
        ("Ignore", "alpha_mode ignore"),
        (
            "Premultiplied",
            "alpha_mode premultiplied, premultiply_color [1.00, 0.50, 0.25]",
        ),
        (
            "Black",
            "alpha_mode premultiplied, premultiply_color [0.00, 0.00, 0.00]",
        ),
        ("Inverted", "alpha_mode straight, invert_alpha true"),
        ("Loop_3", "alpha_mode straight, loop 3, ae:comment 三遍"),
        ("Loop_300", "alpha_mode straight, loop 300"),
        ("Folder", "ae:comment a folder"),
        ("Comp", "ae:comment a comp\nin two lines"),
        ("text", "comment 说明 £ \"x\""),
        ("Camera", "comment camera"),
        ("project", "time_display frames"),
    ]);
    let mut stage = open(&bytes);
    assert_eq!(of(&stage), theirs);
    let defs = ae_defs(&bytes);
    let before = export::export(&stage, &Default::default());
    assert!(before.report.unsupported.is_empty());
    let same = aep::encode(&before, &defs).unwrap();
    assert_eq!(of(&open(&same)), theirs);

    // A layer's own, not its source's of the same name.
    let find = |name: &str| {
        let mut all = stage.traverse().into_iter();
        all.rfind(|p| p.name() == name).unwrap()
    };
    let changes: Vec<_> = [
        ("As_it_is", "alpha_mode", Some(Value::Enum("ignore".into()))),
        ("Premultiplied", "alpha_mode", None),
        ("Premultiplied", "premultiply_color", None),
        ("Inverted", "invert_alpha", Some(Value::Bool(false))),
        ("Loop_300", "loop", Some(Value::Int(257))),
        ("Loop_3", "linear_light", Some(Value::Enum("off".into()))),
        ("Black", "linear_light", Some(Value::Enum("on".into()))),
        ("Camera", "comment", None),
        ("Plain", "comment", Some(Value::String("新的".into()))),
        ("project", "time_display", None),
    ]
    .into_iter()
    .map(|(name, attr, value)| bae_model::Op::SetValue {
        path: find(name),
        attr: attr.into(),
        value,
    })
    .collect();
    stage
        .transact(&AuthorId::system(), "Change", |tx| {
            changes.into_iter().try_for_each(|op| tx.apply(op))
        })
        .unwrap();
    let mut expected = theirs;
    for name in ["Premultiplied", "Camera", "project"] {
        expected.remove(name);
    }
    expected.extend(rows(&[
        ("As_it_is", "alpha_mode ignore"),
        ("Inverted", "alpha_mode straight"),
        ("Loop_300", "alpha_mode straight, loop 257"),
        (
            "Loop_3",
            "alpha_mode straight, linear_light off, loop 3, ae:comment 三遍",
        ),
        (
            "Black",
            "alpha_mode premultiplied, premultiply_color [0.00, 0.00, 0.00], linear_light on",
        ),
        ("Plain", "comment 新的"),
    ]));
    let after = export::export(&stage, &Default::default());
    let new = aep::encode(&after, &defs).unwrap();
    let edited = aep::encode_edits(&bytes, &before, &after, &defs).unwrap();
    for (kind, bytes) in [("same", &same), ("new", &new), ("edited", &edited)] {
        if kind != "same" {
            assert_eq!(of(&open(bytes)), expected);
        }
        // For After Effects to open.
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            let name = format!("notes_changed_{kind}.aep");
            std::fs::write(Path::new(&out).join(name), bytes).unwrap();
        }
    }
}

/// The settings of the project, of footage's interpretation, of comps and of
/// layers that AE's scripts can set (`build_settings.jsx`, each on an item or
/// a layer named after it): read, written anew and, changed, into AE's file.
#[test]
fn settings_of_ae_go_both_ways() {
    use bae_interop_ae::{aep, export};
    let bytes = fixture_bytes("settings");
    let open = |bytes: &[u8]| {
        let doc = aep::read_aep(bytes, "p.aep").unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, Path::new("p.aep"), &mut stage, &effects).unwrap();
        stage
    };
    // What each item and layer has of them, by its name.
    let has = |stage: &Stage| {
        let mut out = std::collections::BTreeMap::new();
        for path in stage.traverse() {
            let prim = stage.prim(&path).unwrap();
            let show = |a: &str| {
                let own = [
                    "guides",
                    "essential_name",
                    "environment_layer",
                    "light:source",
                    "file:frame_rate",
                ];
                // Others' (comments, markers), and what is not a setting.
                let others = ["ae:parentFolder", "ae:comment", "ae:eventCuePoint"];
                if !(a.starts_with("ae:") || own.contains(&a))
                    || others.contains(&a)
                    || a.starts_with("ae:param:")
                    || a.starts_with("ae:ADBE")
                {
                    return None;
                }
                Some(match prim.value(a)? {
                    Value::FloatList(l) => format!("{a} {l:?}"),
                    Value::FrameRate(r) => {
                        let Some(Value::FrameRate(shown)) = prim.value("frame_rate") else {
                            panic!("{path} has no frame rate");
                        };
                        format!("{a} {:.3} of {:.3}", shown.as_f64(), r.as_f64())
                    }
                    Value::Time(t) => format!("{a} {}", t.as_seconds()),
                    Value::Float(f) => format!("{a} {f}"),
                    Value::Bool(b) => format!("{a} {b}"),
                    Value::PrimRef(p) => format!("{a} {}", p.name()),
                    v => format!("{a} {}", v.as_str().unwrap_or("?")),
                })
            };
            let mut shown: Vec<_> = prim.attr_names().into_iter().filter_map(show).collect();
            if prim.value("light:type").and_then(Value::as_str) == Some("environment") {
                shown.push("environment light".into());
            }
            if !shown.is_empty() {
                out.insert(path.name().to_owned(), shown.join(", "));
            }
        }
        out
    };
    let mut theirs = std::collections::BTreeMap::new();
    for row in [
        "comp_guides: guides [0.0, 10.5, 1.0, 30.0, 1.0, 40.0]",
        "comp_motionGraphicsTemplateName: essential_name a template",
        "comp_time: ae:time 1.2",
        "environment: light:source sequence_for_the_light, environment light",
        "environmentLayer: environment_layer true",
        "movie_conformFrameRate_12: file:frame_rate 12.000 of 29.970",
        "movie_fieldSeparationType_lower: ae:fieldSeparationType lower_field_first",
        "movie_fieldSeparationType_upper: ae:fieldSeparationType upper_field_first",
        "movie_guides: guides [0.0, 12.0, 1.0, 20.0]",
        "movie_highQualityFieldSeparation: ae:fieldSeparationType lower_field_first, \
         ae:highQualityFieldSeparation true",
        "project: ae:compensateForSceneReferredProfiles false, ae:feetFramesFilmType mm16, \
         ae:footageTimecodeDisplayStartType start_0, ae:framesCountType start_1, \
         ae:framesUseFeetFrames true, ae:gpuAccelType software, \
         ae:transparencyGridThumbnails true, ae:workingGamma 2.2",
        "sequence_for_the_light: environment_layer true",
        "text_autoOrient_characters: ae:autoOrient characters_toward_camera",
    ] {
        let (name, what) = row.split_once(": ").unwrap();
        theirs.insert(name.to_owned(), what.to_owned());
    }
    for phase in [
        "SSWWW",
        "SWWWS",
        "WSSWW",
        "WWSSW",
        "WWWSS",
        "SWWWW_24P",
        "WSWWW_24P",
        "WWSWW_24P",
        "WWWSW_24P",
        "WWWWS_24P",
    ] {
        let token = phase.to_lowercase().replace("24p", "24p_advance");
        theirs.insert(
            format!("movie_removePulldown_{phase}"),
            format!(
                "ae:fieldSeparationType lower_field_first, ae:removePulldown {token}, \
                 file:frame_rate 23.976 of 29.970"
            ),
        );
    }
    let mut stage = open(&bytes);
    assert_eq!(has(&stage), theirs);
    let defs = ae_defs(&bytes);
    let before = export::export(&stage, &Default::default());
    assert!(before.report.unsupported.is_empty());
    let same = aep::encode(&before, &defs).unwrap();
    assert_eq!(has(&open(&same)), theirs);

    let find = |name: &str| {
        let mut all = stage.traverse().into_iter();
        all.rfind(|p| p.name() == name).unwrap()
    };
    let rate = |fps| Some(Value::FrameRate(bae_model::FrameRate::from_fps(fps)));
    let picture = Value::PrimRef(
        find("ambient")
            .parent()
            .unwrap()
            .child("sequence_for_the_light")
            .unwrap(),
    );
    let changes: Vec<_> = [
        // As Interpret Footage sets another rate.
        ("movie_as_it_is", "frame_rate", rate(10.)),
        ("movie_as_it_is", "file:frame_rate", rate(29.97)),
        ("movie_conformFrameRate_12", "frame_rate", rate(29.97)),
        ("movie_conformFrameRate_12", "file:frame_rate", None),
        // Sound alone has no fields and no pulldown: AE does not open a
        // file that says so.
        (
            "movie_removePulldown_WSSWW",
            "has_video",
            Some(Value::Bool(false)),
        ),
        // At the file's rate the pulldown is still removed.
        ("movie_removePulldown_SSWWW", "frame_rate", rate(29.97)),
        ("movie_removePulldown_SSWWW", "file:frame_rate", None),
        ("movie_guides", "guides", None),
        (
            "comp_guides",
            "guides",
            Some(Value::FloatList(vec![1., 8.25])),
        ),
        (
            "comp_label_7",
            "guides",
            Some(Value::FloatList(vec![0., 5., 0., 6.])),
        ),
        (
            "environmentLayer",
            "environment_layer",
            Some(Value::Bool(false)),
        ),
        ("layer_shy", "environment_layer", Some(Value::Bool(true))),
        ("environment", "light:source", None),
        (
            "ambient",
            "light:type",
            Some(Value::Enum("environment".into())),
        ),
        ("ambient", "light:source", Some(picture)),
    ]
    .into_iter()
    .map(|(name, attr, value)| bae_model::Op::SetValue {
        path: find(name),
        attr: attr.into(),
        value,
    })
    .collect();
    stage
        .transact(&AuthorId::system(), "Change", |tx| {
            changes.into_iter().try_for_each(|op| tx.apply(op))
        })
        .unwrap();
    let mut expected = theirs;
    for name in [
        "movie_conformFrameRate_12",
        "movie_removePulldown_WSSWW",
        "movie_guides",
        "environmentLayer",
    ] {
        expected.remove(name);
    }
    for (name, what) in [
        ("movie_as_it_is", "file:frame_rate 10.000 of 29.970"),
        ("comp_guides", "guides [1.0, 8.25]"),
        ("comp_label_7", "guides [0.0, 5.0, 0.0, 6.0]"),
        ("layer_shy", "environment_layer true"),
        ("environment", "environment light"),
        (
            "ambient",
            "light:source sequence_for_the_light, environment light",
        ),
    ] {
        expected.insert(name.to_owned(), what.to_owned());
    }
    let after = export::export(&stage, &Default::default());
    let new = aep::encode(&after, &defs).unwrap();
    let edited = aep::encode_edits(&bytes, &before, &after, &defs).unwrap();
    for (kind, bytes) in [("same", &same), ("new", &new), ("edited", &edited)] {
        if kind != "same" {
            assert_eq!(has(&open(bytes)), expected, "{kind}");
        }
        // For After Effects to open.
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            let name = format!("settings_changed_{kind}.aep");
            std::fs::write(Path::new(&out).join(name), bytes).unwrap();
        }
    }
}

/// Levels and Hue/Saturation keep every channel's (range's) values in data of
/// their own, and AE takes them from there: what BAE's controls are set to is
/// put into it, for the channel chosen, in a new file and in the one AE saved.
/// The other channels keep theirs. (Up to 0.2.2 the controls' values were
/// left out, and AE showed the defaults.)
#[test]
fn what_the_controls_of_levels_and_hue_saturation_show_is_in_their_data() {
    use bae_interop_ae::aep;
    // Fixture, effect; its menu, data and controls; where each choice's
    // numbers start.
    type Case<'a> = (
        &'a str,
        &'a str,
        u32,
        u32,
        &'a [(u32, f64)],
        fn(usize) -> usize,
    );
    let cases: [Case<'_>; 2] = [
        (
            "levels_channels",
            "ADBE Easy Levels2",
            1,
            2,
            &[(3, 0.125), (4, 0.75), (5, 1.5), (6, 0.0625), (7, 0.875)],
            |c| 5 * (c - 1),
        ),
        (
            "hue_saturation",
            "ADBE HUE SATURATION",
            2,
            3,
            &[(4, 60.0), (5, -40.0), (6, 15.0)],
            |c| if c == 1 { 0 } else { 7 * (c - 1) },
        ),
    ];
    let param = bae_model::effect::param_attr;
    for (name, mn, menu, data, controls, start) in cases {
        let original = fixture_bytes(name);
        let mut r = Run::new();
        let doc = aep::read_aep(&original, "x.aep").unwrap();
        let path = Path::new("x.aep");
        bae_interop_ae::open_document_into(&doc, path, &mut r.stage, &effects).unwrap();
        let before = bae_interop_ae::export::export(&r.stage, &Default::default());
        let numbers = |a: Option<&bae_model::AttrSpec>| match a.and_then(|a| a.value.as_ref()) {
            Some(Value::FloatList(n)) => n.clone(),
            other => panic!("{mn}: {other:?}"),
        };
        for choice in [1usize, 3] {
            // Every such effect of the project that is not keyed.
            let mut after = before.clone();
            let mut want = vec![];
            each_effect(&mut after.prims, mn, &mut |t| {
                let attrs = &mut t.spec.attrs;
                if attrs.get(&param(data)).is_none_or(|a| a.value.is_none()) {
                    return;
                }
                let mut set = |id: u32, v: f64| {
                    let v = bae_model::AttrSpec::with_value(Value::Float(v));
                    attrs.insert(param(id).into(), v);
                };
                set(menu, choice as f64);
                controls.iter().for_each(|&(id, v)| set(id, v));
                let mut all = numbers(attrs.get(&param(data)));
                for (k, (_, v)) in controls.iter().enumerate() {
                    all[start(choice) + k] = *v;
                }
                want.push(all);
            });
            assert!(!want.is_empty(), "{name}");
            let defs = ae_defs(&original);
            let new = aep::encode(&after, &defs).unwrap();
            let edited = aep::encode_edits(&original, &before, &after, &defs).unwrap();
            for file in [new, edited] {
                let mut back = aep::read_aep(&file, "x.aep").unwrap();
                let mut got = vec![];
                each_effect(&mut back.prims, mn, &mut |t| {
                    let attrs = &t.spec.attrs;
                    if attrs.get(&param(data)).is_none_or(|a| a.value.is_none()) {
                        return;
                    }
                    got.push(numbers(attrs.get(&param(data))));
                    for &(id, v) in controls {
                        let shown = attrs.get(&param(id)).and_then(|a| a.value.clone());
                        assert_eq!(shown, Some(Value::Float(v)), "{mn} {id}");
                    }
                });
                assert_eq!(got, want, "{mn}, choice {choice}");
            }
        }
        // AE has no keys or expression on a control: it is said, and left out.
        let mut after = before.clone();
        each_effect(&mut after.prims, mn, &mut |t| {
            let mut a = bae_model::AttrSpec::with_value(Value::Float(0.5));
            a.expression = Some(bae_model::Expression::new("time"));
            t.spec.attrs.insert(param(controls[0].0).into(), a);
        });
        let defs = ae_defs(&original);
        assert!(!aep::unwritable(&after, &defs).is_empty(), "{mn}");
        let rest = aep::without_unwritable(&after, &defs);
        aep::encode(&rest, &defs).unwrap();
    }
}

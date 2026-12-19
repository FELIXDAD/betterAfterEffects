use super::*;
use bae_model::Value;

#[test]
fn local_preset_probe() {
    let Some(root) = std::env::var_os("BAE_FFX_DIR") else { return };
    let filter = std::env::var("ZZ_FILTER").unwrap_or_default();
    let mut files = Vec::new();
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { collect(&p, out) } else if p.extension().is_some_and(|x| x == "ffx") { out.push(p) }
        }
    }
    collect(Path::new(&root), &mut files);
    files.sort();
    let gui = Gui::new();
    let defs = gui.app.resource::<bae_ui_motion::effects::EffectRegistries>().cloned().unwrap();
    let mut missing: std::collections::BTreeMap<String, (usize, std::collections::BTreeSet<String>)> = Default::default();
    let mut skipped_other: std::collections::BTreeMap<String, usize> = Default::default();
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        let ffx = bae_interop_ae::aep::read_ffx(&bytes).unwrap();
        let text = format!("{ffx:?}");
        if !filter.is_empty() && !text.contains(&filter) { continue; }
        let preset = bae_motion::preset::read_preset(&bytes, &|m| defs.def(m)).unwrap();
        for e in &ffx.effects {
            if preset.skipped.contains(&e.name) {
                let m = missing.entry(e.match_name.clone()).or_default();
                m.0 += 1;
                m.1.insert(e.name.trim().to_owned());
            }
        }
        for s in ffx.skipped.iter().chain(&preset.unused) {
            *skipped_other.entry(s.clone()).or_default() += 1;
        }
        if std::env::var_os("ZZ_SUMMARY").is_some() { continue; }
        println!("== {}", f.strip_prefix(&root).unwrap().display());
        for e in &ffx.effects {
            println!("  ffx effect name={:?} match={:?} def={} params={}", e.name, e.match_name, e.definition.is_some(), e.definition.as_ref().map_or(0, |d| d.params.len()));
        }
        println!("  ffx skipped={:?}", ffx.skipped);
        println!("  preset effects={:?} skipped={:?} unused={:?}", preset.effects.iter().map(|e| (&e.name, &e.match_name)).collect::<Vec<_>>(), preset.skipped, preset.unused);
        println!("  contents={:?}", preset.contents.iter().map(|c| &c.container).collect::<Vec<_>>());
        if std::env::var_os("ZZ_TREE").is_some() {
            fn walk(v: &serde_json::Value, d: usize) {
                let name = v.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let ty = v.get("prim_type").or_else(|| v.get("type")).map(|t| t.to_string()).unwrap_or_default();
                let attrs: Vec<String> = v.get("attrs").and_then(|a| a.as_object()).map(|a| a.iter().map(|(k, x)| {
                    let val = x.get("value").map(|y| y.to_string()).unwrap_or_default();
                    let ex = if x.get("expression").is_some() { " [expr]" } else { "" };
                    format!("{k}={}{ex}", val.chars().take(40).collect::<String>())
                }).collect()).unwrap_or_default();
                println!("{}{name} {ty} {}", "  ".repeat(d), attrs.join(" "));
                if let Some(c) = v.get("children").and_then(|c| c.as_array()) { for x in c { walk(x, d + 1); } }
            }
            for c in &preset.contents { walk(&serde_json::to_value(&c.tree).unwrap(), 2); }
        }
    }
    for (m, (n, names)) in &missing {
        println!("MISSING {n:4} {m} {names:?}");
    }
    for (s, n) in &skipped_other {
        println!("SKIPPED {n:4} {s}");
    }
}

#[test]
fn local_preset_apply_probe() {
    let Some(file) = std::env::var_os("ZZ_FFX") else { return };
    let mut gui = Gui::new();
    let defs = gui.app.resource::<bae_ui_motion::effects::EffectRegistries>().cloned().unwrap();
    let preset = bae_motion::preset::read_preset(&std::fs::read(&file).unwrap(), &|m| defs.def(m)).unwrap();
    gui.dispatch(Invocation::with_params("comp.create", serde_json::json!({"name": "P"})));
    let comp = bae_motion::query::comps(gui.stage()).pop().unwrap();
    gui.dispatch(Invocation::with_params("effect.apply_preset", serde_json::json!({
        "layers": [], "effects": preset.effects, "properties": preset.properties, "styles": preset.styles,
        "contents": preset.contents, "new_layer": {"comp": comp, "name": "P"}})));
    fn walk(stage: &bae_model::Stage, p: &PrimPath) {
        let name = stage.prim(p).and_then(|v| v.value("name").and_then(|n| n.as_str().map(str::to_owned))).unwrap_or_default();
        println!("PRIM {p} name={name:?}");
        for c in stage.children(p) { walk(stage, &c); }
    }
    walk(gui.stage(), &comp);
    if let Ok(target) = std::env::var("ZZ_ATTR") {
        let (prim, attr) = target.rsplit_once(' ').unwrap();
        let spec = bae_motion::query::attr_spec(gui.stage(), &PrimPath::new(prim).unwrap(), attr);
        println!("EXPR {:?}", spec.and_then(|s| s.expression.clone().map(|e| e.source)));
    }
    let ec = bae_anim::evaluate_comp(gui.stage(), &comp, bae_model::Time::from_seconds(0.5)).unwrap();
    for e in &ec.errors { println!("ERR {} {} {}", e.prim, e.attr, e.message.chars().take(120).collect::<String>().escape_debug()); }
}

#[test]
fn local_preset_errors() {
    let Some(root) = std::env::var_os("BAE_FFX_DIR") else { return };
    let filter = std::env::var("ZZ_FILTER").unwrap_or_default();
    let mut files = Vec::new();
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { collect(&p, out) } else if p.extension().is_some_and(|x| x == "ffx") { out.push(p) }
        }
    }
    collect(Path::new(&root), &mut files);
    files.sort();
    let mut gui = Gui::new();
    let defs = gui.app.resource::<bae_ui_motion::effects::EffectRegistries>().cloned().unwrap();
    for (i, file) in files.iter().enumerate() {
        let rel = file.strip_prefix(&root).unwrap().display().to_string();
        if !filter.is_empty() && !rel.contains(&filter) { continue; }
        let Ok(preset) = bae_motion::preset::read_preset(&std::fs::read(file).unwrap(), &|m| defs.def(m)) else { continue };
        if std::env::var_os("ZZ_SRC").is_some() {
            for e in &preset.effects {
                println!("EFF {:?} {} values={:?} keys={:?}", e.name, e.match_name, e.values, e.keys.iter().map(|(k, v)| (k, v.len())).collect::<Vec<_>>());
            }
            for p in &preset.properties {
                println!("PROP {} value={} keys={} expr={}", p.attr, format!("{:?}", p.value).chars().take(400).collect::<String>(), p.keys.len(), p.expression.is_some());
            }
            let ffx = bae_interop_ae::aep::read_ffx(&std::fs::read(file).unwrap()).unwrap();
            for e in &ffx.effects {
                println!("FFX {:?} {} {:?}", e.name, e.match_name, e.params.iter().map(|(k, v)| (k, v.keyframes.len())).collect::<Vec<_>>());
            }
        }
        gui.dispatch(Invocation::with_params("comp.create", serde_json::json!({ "name": format!("preset {i}") })));
        let Some(comp) = bae_motion::query::comps(gui.stage()).pop() else { continue };
        gui.dispatch(Invocation::with_params("effect.apply_preset", serde_json::json!({
            "layers": [], "effects": preset.effects, "properties": preset.properties, "styles": preset.styles,
            "contents": preset.contents, "new_layer": { "comp": comp, "name": format!("preset {i}") },
        })));
        let mut seen = std::collections::BTreeSet::new();
        for t in [0.0, 0.5, 1.0, 2.5] {
            let Ok(ec) = bae_anim::evaluate_comp(gui.stage(), &comp, bae_model::Time::from_seconds(t)) else { continue };
            for e in ec.errors {
                if seen.insert((e.prim.to_string(), e.attr.clone(), e.message.clone())) {
                    println!("ERR {rel} | {} {} | t={t} | {}", e.prim, e.attr, e.message);
                    if std::env::var_os("ZZ_SRC").is_some() {
                        let src = gui.stage().prim(&e.prim).and_then(|v| v.attr(&e.attr).and_then(|a| a.expression.as_ref().map(|x| x.source.clone())));
                        println!("SRC {}", src.unwrap_or_default().replace('\n', " ⏎ "));
                    }
                }
            }
        }
    }
}

#[test]
fn local_preset_compare() {
    let Ok(list) = std::fs::read_to_string("/private/tmp/bae-c/cmp/presets.txt") else { return };
    let root = "/Applications/Adobe After Effects 2026/Presets/";
    let mut gui = Gui::new();
    let defs = gui.app.resource::<bae_ui_motion::effects::EffectRegistries>().cloned().unwrap();
    let fmt = |v: &Value| -> String {
        let r = |x: f64| ((x * 1000.0).round() / 1000.0).to_string();
        match v {
            Value::Float(x) => r(*x),
            Value::Int(i) => i.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Vec2(a) => format!("[{}]", a.iter().map(|x| r(*x)).collect::<Vec<_>>().join(",")),
            Value::Vec3(a) => format!("[{}]", a.iter().map(|x| r(*x)).collect::<Vec<_>>().join(",")),
            Value::Bezier(b) => format!("shape{}", b.vertices.len()),
            other => format!("{other:?}").chars().take(60).collect(),
        }
    };
    for (k, line) in list.lines().filter(|l| !l.is_empty()).enumerate() {
        let (kind, rel) = line.split_once('|').unwrap();
        let comp = gui.dispatch(Invocation::with_params("comp.create", serde_json::json!({
            "name": format!("C{k}"), "width": 640, "height": 360, "fps": 30.0,
            "duration": bae_model::Time::from_seconds(5.0), "bg_color": [0.0, 0.0, 0.0, 1.0] })));
        let _ = comp;
        let comp = bae_motion::query::comps(gui.stage()).pop().unwrap();
        if kind == "t" {
            gui.dispatch(Invocation::with_params("text.create", serde_json::json!({
                "comp": comp, "text": "Hello World", "position": [320.0, 200.0], "font": "ArialMT",
                "font_size": 60.0, "fill_color": [1.0, 1.0, 1.0, 1.0], "justification": "center" })));
        } else {
            gui.dispatch(Invocation::with_params("layer.create", serde_json::json!({
                "comp": comp, "kind": "solid", "color": [0.5, 0.5, 0.5, 1.0], "size": [640, 360], "name": "S" })));
        }
        let layer = bae_motion::query::comp_layers(gui.stage(), &comp).first().cloned().unwrap();
        let preset = bae_motion::preset::read_preset(&std::fs::read(format!("{root}{rel}")).unwrap(), &|m| defs.def(m)).unwrap();
        gui.dispatch(Invocation::with_params("effect.apply_preset", serde_json::json!({
            "layers": [layer], "effects": preset.effects, "properties": preset.properties,
            "styles": preset.styles, "contents": preset.contents })));
        let stage = gui.stage();
        println!("== {k} {rel} layers={} skipped={:?} unused={:?}", bae_motion::query::comp_layers(stage, &comp).len(), preset.skipped, preset.unused);
        let kids = |folder: &str| -> Vec<PrimPath> {
            stage.traverse().into_iter().filter(|p| p.parent().is_some_and(|q| q.as_str() == format!("{layer}/{folder}"))).collect()
        };
        let name = |p: &PrimPath| stage.prim(p).and_then(|v| v.value("name").and_then(|n| n.as_str().map(str::to_owned))).unwrap_or_else(|| p.name().to_owned());
        let mn = |p: &PrimPath| stage.prim(p).and_then(|v| v.value("match_name").and_then(|n| n.as_str().map(str::to_owned))).unwrap_or_default();
        println!("  effects {}", kids("effects").iter().map(|p| format!("{}{{{}}}", name(p), mn(p))).collect::<Vec<_>>().join(", "));
        println!("  masks {}", kids("masks").iter().map(&name).collect::<Vec<_>>().join(", "));
        for a in kids("animators") {
            let sels: Vec<String> = stage.traverse().into_iter().filter(|p| p.parent().as_ref() == Some(&a))
                .map(|p| format!("{}{{{}}}", name(&p), stage.prim(&p).and_then(|v| v.value("selector_type").map(|t| format!("{t:?}"))).unwrap_or("range".into()))).collect();
            println!("  animator {}: {}", name(&a), sels.join(", "));
        }
        for p in stage.traverse().into_iter().filter(|p| p.as_str().starts_with(layer.as_str())) {
            let Some(view) = stage.prim(&p) else { continue };
            for attr in view.attr_names() {
                if view.attr(attr).is_some_and(|a| a.expression.is_some()) {
                    let v = bae_anim::evaluate_attribute(stage, &p, attr, bae_model::Time::from_seconds(1.0));
                    let rel_path = p.as_str().strip_prefix(layer.as_str()).unwrap_or("");
                    println!("  X {rel_path} {attr} = {}", match &v { Ok(v) => fmt(v), Err(e) => format!("ERR {e}") });
                }
            }
        }
    }
    gui.doc.save_a_copy(Path::new("/private/tmp/bae-c/cmp/bae.bae")).unwrap();
}

#[test]
fn local_preset_source() {
    let Ok(want) = std::env::var("ZZ_SOURCE") else { return };
    let bytes = std::fs::read(std::env::var("ZZ_FILE").unwrap()).unwrap();
    let ffx = bae_interop_ae::aep::read_ffx(&bytes).unwrap();
    fn tree(t: &bae_model::PrimTree, want: &str) {
        for (a, s) in &t.spec.attrs {
            if a.contains(want) && let Some(x) = &s.expression { println!("SRC {} {a}:\n{}", t.name, x.source); }
        }
        t.children.iter().for_each(|c| tree(c, want));
    }
    for c in &ffx.contents { tree(&c.tree, &want); }
}

#[test]
fn local_counter_probe() {
    let Ok(file) = std::env::var("ZZ_COUNTER") else { return };
    let mut gui = Gui::new();
    let defs = gui.app.resource::<bae_ui_motion::effects::EffectRegistries>().cloned().unwrap();
    gui.dispatch(Invocation::with_params("comp.create", serde_json::json!({"name": "C", "width": 640, "height": 360, "fps": 30.0, "duration": bae_model::Time::from_seconds(5.0)})));
    let comp = bae_motion::query::comps(gui.stage()).pop().unwrap();
    gui.dispatch(Invocation::with_params("text.create", serde_json::json!({"comp": comp, "text": "Hello World", "position": [320.0, 200.0], "font": "ArialMT", "font_size": 60.0})));
    let layer = bae_motion::query::comp_layers(gui.stage(), &comp).first().cloned().unwrap();
    let preset = bae_motion::preset::read_preset(&std::fs::read(&file).unwrap(), &|m| defs.def(m)).unwrap();
    gui.dispatch(Invocation::with_params("effect.apply_preset", serde_json::json!({"layers": [layer], "effects": preset.effects, "properties": preset.properties, "styles": preset.styles, "contents": preset.contents})));
    let stage = gui.stage();
    let fx = stage.traverse().into_iter().find(|p| p.parent().is_some_and(|q| q.as_str() == format!("{layer}/effects"))).unwrap();
    let spec = stage.prim(&fx).unwrap().attr("param:0001").cloned();
    println!("KEYS {:?}", spec.map(|s| s.keyframes.iter().map(|(t, k)| (t.as_seconds(), format!("{:?}", k.value))).collect::<Vec<_>>()));
    for t in [0.0, 0.5, 1.0, 2.5] {
        let v = bae_anim::evaluate_attribute(stage, &fx, "param:0001", bae_model::Time::from_seconds(t));
        let ec = bae_anim::evaluate_comp(stage, &comp, bae_model::Time::from_seconds(t)).unwrap();
        let text = ec.layers[0].text.as_ref().map(|t| t.text.clone());
        let sel = &ec.layers[0].text_animators[0].children;
        let a = &ec.layers[0].text_animators[0];
        println!("ANIM attrs={:?}", a.attrs.keys().collect::<Vec<_>>());
        println!("T {t} animate={v:?} text={text:?} values={:?} errors={:?}", sel.first().and_then(|s| s.get("values")), ec.errors);
    }
}

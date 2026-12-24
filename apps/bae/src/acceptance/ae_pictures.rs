//! A comp for each kind of layer BAE makes, and for each way it makes a shape
//! layer, in a new project and in one from After Effects. Saved as `.aep` and
//! opened again, every comp is the same picture.
//!
//! What AE draws of the file only AE can say: it once drew nothing of any
//! shape layer, whose every value it read right. `BAE_AE_PICTURES=<folder>`
//! keeps the projects and BAE's pictures there for `tools/ae/aep_pictures`,
//! which lets AE draw each comp and compares. `z_changed.aep` is the new project
//! with other content in the same layers: AE, which has just drawn them, must
//! not show what they were. Each has a comp `frames` with every other for one
//! frame, so that `aerender` can draw them all at once.

use super::*;
use bae_model::PrimPath;
use serde_json::{Value as Json, json};

/// Our comps, among those of a project from After Effects.
const NAME: &str = "BAE ";

struct Maker {
    h: Ui,
    footage: String,
    exr: String,
    vector: String,
    comps: Vec<(String, PrimPath)>,
}

fn white() -> Json {
    json!({"color": [1.0, 1.0, 1.0, 1.0]})
}

impl Maker {
    fn run(&mut self, id: &str, params: Json) -> Json {
        let inv = Invocation::with_params(id, params);
        let (outcome, output) = self.h.state_mut().doc.run_with_output(&inv);
        assert!(
            matches!(outcome, Outcome::Changed),
            "{id}: {outcome:?} in {:?}",
            self.comps.last()
        );
        output
    }

    /// The same by an agent in the app.
    fn by_agent(&mut self, command: &str, params: Json) {
        use bae_agent::{AgentIdentity, AgentSession, Permission, Selection, Step};
        let agent = AgentIdentity::new("check").unwrap();
        let mut agent = AgentSession::new(agent, Permission::AnyLayer).with_as_user(true);
        let step = Step {
            command: command.to_owned(),
            params,
        };
        let doc = &mut self.h.state_mut().doc;
        let (done, _) = doc.with_agent_workspace(&Selection::default, |ws| {
            agent.execute(ws, None, &[step]).map(|_| ())
        });
        done.unwrap();
    }

    fn comp(&mut self, name: &str) -> String {
        let name = format!("{NAME}{name}");
        let made = self.run(
            "comp.create",
            json!({"name": name, "width": 240, "height": 160, "fps": 25, "duration": 705_600_000}),
        );
        let path = made["path"].as_str().unwrap();
        self.comps.push((name, PrimPath::new(path).unwrap()));
        path.to_owned()
    }

    fn layer(&mut self, comp: &str, kind: &str, more: Json) -> String {
        let mut params = json!({"comp": comp, "kind": kind, "name": kind});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let made = self.run("layer.create", params);
        made["path"].as_str().unwrap().to_owned()
    }

    fn set(&mut self, path: &str, attr: &str, kind: &str, value: Json) {
        self.run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": {"type": kind, "value": value}}),
        );
    }

    fn switch(&mut self, layer: &str, attr: &str) {
        self.run(
            "layer.set_attr",
            json!({"layers": [layer], "attr": attr, "value": {"type": "bool", "value": true}}),
        );
    }

    fn solid(&mut self, comp: &str) -> String {
        self.layer(
            comp,
            "solid",
            json!({"color": [0.9, 0.3, 0.1, 1.0], "size": [120, 90]}),
        )
    }

    fn rect(&mut self, comp: &str) -> String {
        let made = self.run(
            "shape.add",
            json!({"comp": comp, "name": "Box", "kind": "rect", "size": [120, 90],
                "fill": {"color": [0.1, 0.6, 0.9, 1.0]}, "stroke": {"color": [1.0, 1.0, 1.0, 1.0], "width": 8}}),
        );
        made["layer"].as_str().unwrap().to_owned()
    }

    fn text(&mut self, comp: &str) -> String {
        let made = self.run(
            "text.create",
            json!({"comp": comp, "text": "Ab", "position": [50, 120], "font_size": 100, "fill_color": [1.0, 0.8, 0.1, 1.0]}),
        );
        made["path"].as_str().unwrap().to_owned()
    }

    /// One layer of the kinds that draw something of their own.
    fn drawn(&mut self, comp: &str, kind: &str, inside: &str) -> String {
        let footage = self.footage.clone();
        match kind {
            "solid" => self.solid(comp),
            "shape" => self.rect(comp),
            "text" => self.text(comp),
            "footage" => self.layer(comp, kind, json!({"source": footage})),
            "pre-comp" => self.layer(comp, "pre_comp", json!({"source": inside})),
            _ => unreachable!("{kind}"),
        }
    }

    /// Cameras, lights and what else 3D has.
    fn make_3d(&mut self) {
        let made = self.run(
            "script.run",
            json!({"source": include_str!("scenes_3d.js"), "time_limit": 120.0}),
        );
        for path in made["result"].as_str().unwrap().split('|') {
            let path = PrimPath::new(path).unwrap();
            let stage = self.h.state().stage();
            let name = stage.prim(&path).unwrap().value("name").unwrap().clone();
            self.comps.push((name.as_str().unwrap().to_owned(), path));
        }
    }

    /// The comp `frames`: the first frame of each of ours, one after the other
    /// as `list` names them.
    fn line_up(&mut self, list: &Path) {
        let names: Vec<_> = self.comps.iter().map(|(name, _)| name.as_str()).collect();
        std::fs::write(list, names.join("\n")).unwrap();
        let paths: Vec<_> = self.comps.iter().map(|(_, path)| path.as_str()).collect();
        let source = format!(
            "var of = {}, all = {{}}, n = of.length, i; \
             for (i = 1; i <= app.project.numItems; i++) all[app.project.item(i)._p] = app.project.item(i); \
             var c = app.project.items.addComp('frames', all[of[0]].width, all[of[0]].height, 1, n / 25, 25); \
             for (i = 0; i < n; i++) {{ var l = c.layers.add(all[of[i]]); \
             l.startTime = i / 25; l.outPoint = (i + 1) / 25; }}",
            serde_json::to_string(&paths).unwrap()
        );
        self.run("script.run", json!({"source": source, "time_limit": 120.0}));
    }

    /// Footage in a project with a working space: its colours are converted.
    fn make_managed(&mut self) {
        self.run(
            "project.set_settings",
            json!({"working_space": "Rec.2020 Gamma 2.4"}),
        );
        let files = [self.footage.clone(), self.exr.clone(), self.vector.clone()];
        for (name, source) in ["PNG", "EXR", "PDF"].iter().zip(files) {
            let c = self.comp(&format!("{name} in a space"));
            self.layer(&c, "footage", json!({"source": source}));
        }
    }

    fn make(&mut self) {
        let inside = self.comp("inside");
        self.solid(&inside);
        let shape = self.rect(&inside);
        self.set(&shape, "transform:rotation", "float", json!(30.0));
        for kind in ["solid", "shape", "text", "footage", "pre-comp"] {
            for with in ["", " mask", " style", " effect", " 3D", " scaled", " keys"] {
                let comp = self.comp(&format!("{kind}{with}"));
                let l = self.drawn(&comp, kind, &inside);
                match with {
                    " mask" => {
                        let at = match kind {
                            "shape" => [10, 5],
                            "text" => [60, -35],
                            _ => [60, 45],
                        };
                        self.run(
                            "mask.create",
                            json!({"layer": l, "kind": "ellipse", "position": at, "size": [100, 70], "mode": "add"}),
                        );
                    }
                    " style" => {
                        self.run(
                            "layer.styles",
                            json!({"layers": [l], "operation": "add", "style": "solidFill"}),
                        );
                    }
                    " effect" => {
                        self.run(
                            "effect.apply",
                            json!({"layers": [l], "match_name": "ADBE Invert"}),
                        );
                    }
                    " 3D" => {
                        self.switch(&l, "three_d");
                        self.set(&l, "transform:rotation_y", "float", json!(40.0));
                    }
                    " scaled" => {
                        self.set(&l, "transform:scale", "vec3", json!([50.0, 70.0, 100.0]))
                    }
                    " keys" => {
                        self.run(
                            "attr.set_animated",
                            json!({"path": l, "attr": "transform:rotation", "animated": true, "time": 0}),
                        );
                        for (time, value) in [(0, 25.0), (352_800_000, 60.0)] {
                            self.run(
                                "attr.set_at",
                                json!({"path": l, "attr": "transform:rotation", "time": time,
                                    "value": {"type": "float", "value": value}}),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }

        // Layers that change what others draw.
        let c = self.comp("null");
        let child = self.rect(&c);
        let above = self.layer(&c, "null", json!({}));
        self.run(
            "layer.set_parent",
            json!({"layers": [child], "parent": above}),
        );
        self.set(
            &above,
            "transform:scale",
            "vec3",
            json!([60.0, 60.0, 100.0]),
        );
        let c = self.comp("adjustment");
        self.rect(&c);
        let over = self.solid(&c);
        self.switch(&over, "adjustment_layer");
        self.run(
            "effect.apply",
            json!({"layers": [over], "match_name": "ADBE Invert"}),
        );
        let c = self.comp("camera");
        for l in [self.solid(&c), self.rect(&c)] {
            self.switch(&l, "three_d");
            self.set(&l, "transform:rotation_x", "float", json!(35.0));
        }
        self.layer(&c, "camera", json!({}));
        let c = self.comp("mesh");
        self.run("layer.create_mesh", json!({"comp": c, "shape": "cube"}));
        // Its lit faces are the ones towards the light.
        let c = self.comp("mesh and light");
        let l = self.run("layer.create_mesh", json!({"comp": c, "shape": "cube"}));
        let l = l["path"].as_str().unwrap().to_owned();
        self.set(&l, "transform:rotation_x", "float", json!(25.0));
        self.set(&l, "transform:rotation_y", "float", json!(35.0));
        self.layer(
            &c,
            "light",
            json!({"light": {"light_type": "point", "intensity": 80.0}}),
        );
        let c = self.comp("light");
        for l in [self.solid(&c), self.rect(&c)] {
            self.switch(&l, "three_d");
        }
        self.layer(
            &c,
            "light",
            json!({"light": {"light_type": "point", "intensity": 80.0}}),
        );
        let c = self.comp("matte");
        let l = self.solid(&c);
        let matte = self.rect(&c);
        self.set(&matte, "transform:rotation", "float", json!(20.0));
        self.run(
            "layer.set_track_matte",
            json!({"layers": [l], "source": matte, "matte": "alpha"}),
        );
        let c = self.comp("collapsed pre-comp");
        let l = self.layer(&c, "pre_comp", json!({"source": inside}));
        self.switch(&l, "collapse_transformation");
        self.set(&l, "transform:scale", "vec3", json!([150.0, 150.0, 100.0]));

        let c = self.comp("several lines");
        self.run(
            "text.create",
            json!({"comp": c, "text": "One\nTwo\nThree", "position": [40, 40], "font_size": 40, "fill_color": [1.0, 1.0, 1.0, 1.0]}),
        );
        let c = self.comp("text in a box");
        self.run(
            "text.create",
            json!({"comp": c, "text": "Words that need three lines\nand more", "position": [120, 80], "box_size": [200, 130],
                "font_size": 24, "fill_color": [1.0, 1.0, 1.0, 1.0]}),
        );
        let c = self.comp("Chinese text");
        self.run(
            "text.create",
            json!({"comp": c, "text": "中文 Hb", "position": [20, 100], "font_size": 50, "fill_color": [1.0, 1.0, 1.0, 1.0]}),
        );
        let c = self.comp("kerning with a space");
        self.run(
            "text.create",
            json!({"comp": c, "text": "V A", "position": [20, 100], "font_size": 80, "fill_color": [1.0, 1.0, 1.0, 1.0]}),
        );
        let c = self.comp("emoji");
        self.run(
            "text.create",
            json!({"comp": c, "text": "A 👍🏽 b", "position": [20, 100], "font_size": 60, "fill_color": [1.0, 1.0, 1.0, 1.0]}),
        );
        // Each piece in a style of its own, and in fonts that have it.
        let c = self.comp("text in many scripts");
        let made = self.run(
            "text.create",
            json!({"comp": c, "text": "中Ab文かな\n한국 ไทย é，\n粗体 Bold斜", "position": [10, 40], "font_size": 34,
                "fill_color": [1.0, 1.0, 1.0, 1.0]}),
        );
        let l = made["path"].as_str().unwrap().to_owned();
        for (start, end, style) in [
            (
                1,
                4,
                json!({"font_size": 50, "fill_color": [1.0, 0.6, 0.1, 1.0], "tracking": 60}),
            ),
            (
                8,
                12,
                json!({"stroke_color": [0.1, 0.5, 1.0, 1.0], "stroke_width": 3, "stroke": true}),
            ),
            (18, 24, json!({"font": "Arial-BoldMT", "baseline_shift": 6})),
            (24, 25, json!({"font": "Arial-BoldItalicMT"})),
        ] {
            self.run(
                "text.set_style",
                json!({"layers": [l], "style": style, "range": {"start": start, "end": end}}),
            );
        }
        // By its family's name, as scripts and agents may.
        let c = self.comp("font family");
        self.run(
            "text.create",
            json!({"comp": c, "text": "Family", "position": [20, 100], "font_size": 50, "font": "Times New Roman",
                "fill_color": [1.0, 1.0, 1.0, 1.0]}),
        );
        let c = self.comp("EXR");
        let exr = self.exr.clone();
        self.layer(&c, "footage", json!({"source": exr}));
        let c = self.comp("slider");
        let l = self.rect(&c);
        let made = self.run(
            "effect.apply",
            json!({"layers": [l], "match_name": "ADBE Slider Control"}),
        );
        let slider = made["effects"][0].as_str().unwrap().to_owned();
        self.set(&slider, "param:0001", "float", json!(35.0));
        self.run(
            "attr.set_expression",
            json!({"path": l, "attr": "transform:rotation", "source": "effect(\"Slider Control\")(1)"}),
        );
        for style in bae_model::layer_styles::GROUPS {
            if style.token == "blendingOptions" {
                continue;
            }
            for kind in ["solid", "text"] {
                let c = self.comp(&format!("{kind} {}", style.token));
                let l = self.drawn(&c, kind, &inside);
                self.run(
                    "layer.styles",
                    json!({"layers": [l], "operation": "add", "style": style.token}),
                );
            }
        }
        // A preset's own layer, with what a shape layer of ours has in it.
        let of = self.comp("preset's shapes");
        let l = PrimPath::new(&self.rect(&of))
            .unwrap()
            .child("contents")
            .unwrap();
        let stage = self.h.state().stage();
        let group = stage.children(&l)[0].clone();
        let trees = stage.flatten();
        let tree = group
            .segments()
            .fold(None, |at: Option<&bae_model::PrimTree>, name| {
                let among = at.map_or(&trees, |t| &t.children);
                among.iter().find(|t| t.name == name)
            });
        let contents = json!([{"container": "contents", "tree": tree.unwrap()}]);
        let c = self.comp("preset");
        self.run(
            "effect.apply_preset",
            json!({"layers": [], "contents": contents, "new_layer": {"comp": c, "name": "Preset"}, "time": 0,
                "effects": [{"match_name": "ADBE Invert"}],
                "styles": [{"style": "dropShadow"}],
                "properties": [{"attr": "transform:rotation", "value": {"type": "float", "value": 15.0}}]}),
        );
        let c = self.comp("agent");
        self.by_agent(
            "shape.add",
            json!({"comp": c, "name": "Star", "kind": "star", "size": [120, 120], "fill": white()}),
        );
        self.by_agent(
            "text.create",
            json!({"comp": c, "text": "Agent", "position": [20, 150], "font_size": 30, "fill_color": [1.0, 0.2, 0.2, 1.0]}),
        );

        // Every way to a shape layer.
        let c = self.comp("shape by pen");
        let none = [[0, 0]; 3];
        self.run(
            "shape.add",
            json!({"comp": c, "name": "Pen", "kind": "path", "fill": white(), "path": {"closed": true,
                "vertices": [[20, 20], [200, 40], [100, 130]], "in_tangents": none, "out_tangents": none}}),
        );
        let c = self.comp("shape from menu");
        self.layer(&c, "shape", json!({"shape": "star"}));
        let c = self.comp("shape copied");
        let l = self.rect(&c);
        self.run("layer.duplicate", json!({"layers": [l]}));
        self.run("layer.delete", json!({"layers": [l]}));
        let c = self.comp("shape split");
        let l = self.rect(&c);
        self.run("layer.split", json!({"layers": [l], "time": 352_800_000}));
        let c = self.comp("shape from text");
        let l = self.text(&c);
        self.run("text.create_shapes", json!({"layers": [l], "time": 0}));
        let c = self.comp("shape from vector");
        let vector = self.vector.clone();
        let l = self.layer(&c, "footage", json!({"source": vector}));
        self.run("layer.create_shapes_from_vector", json!({"layers": [l]}));
        let c = self.comp("shape by script");
        let source = "var l = app.project.activeItem.layers.addShape(), \
            g = l.property('ADBE Root Vectors Group').addProperty('ADBE Vector Group').property('ADBE Vectors Group'); \
            g.addProperty('ADBE Vector Shape - Rect').property('ADBE Vector Rect Size').setValue([120, 90]); \
            g.addProperty('ADBE Vector Graphic - Fill').property('ADBE Vector Fill Color').setValue([1, 1, 1, 1]);";
        self.run("script.run", json!({"source": source, "active_comp": c}));
        let c = self.comp("shape precomposed");
        let l = self.rect(&c);
        let within = format!("{NAME}within");
        self.run(
            "layer.precompose",
            json!({"layers": [l], "name": within, "mode": "move"}),
        );
    }

    /// The layer at the top of the comp `name`.
    fn top(&self, name: &str) -> String {
        let name = format!("{NAME}{name}");
        let comp = &self.comps.iter().find(|(n, _)| *n == name).unwrap().1;
        let layers = bae_motion::query::comp_layers(self.h.state().stage(), comp);
        layers[0].to_string()
    }

    /// Other content in the same layers, a kind each.
    fn change(&mut self, footage: &Path) {
        for name in ["text", "several lines", "text mask", "text keys"] {
            let layer = self.top(name);
            self.run("text.set_text", json!({"layer": layer, "text": "Hg"}));
        }
        let layer = self.top("text scaled");
        self.run(
            "text.set_style",
            json!({"layers": [layer], "style": {"fill_color": [0.1, 1.0, 0.3, 1.0]}}),
        );
        for (name, folder, attr, kind, value) in [
            ("shape", "contents", "size", "vec2", json!([60.0, 130.0])),
            ("solid mask", "masks", "expansion", "float", json!(-15.0)),
            ("text style", "", "transform:opacity", "float", json!(50.0)),
        ] {
            let layer = PrimPath::new(&self.top(name)).unwrap();
            let mut at = vec![layer.clone()];
            if !folder.is_empty() {
                at = self
                    .h
                    .state()
                    .stage()
                    .children(&layer.child(folder).unwrap());
            }
            // The first item inside that has it.
            let target = loop {
                let path = at.remove(0);
                let stage = self.h.state().stage();
                let has = stage.prim(&path).is_some_and(|p| p.value(attr).is_some());
                if has || folder != "contents" {
                    break path;
                }
                at.extend(stage.children(&path));
            };
            self.set(target.as_str(), attr, kind, value);
        }
        let layer = self.top("solid scaled");
        self.run(
            "solid.set_settings",
            json!({"target": layer, "color": [0.2, 0.9, 0.9, 1.0]}),
        );
        let layer = self.top("solid effect");
        let effect = format!("{layer}/effects");
        let effect = self
            .h
            .state()
            .stage()
            .children(&PrimPath::new(&effect).unwrap())[0]
            .clone();
        self.run(
            "effect.set_enabled",
            json!({"effects": [effect], "enabled": false}),
        );
        let file = bae_ui_motion::import::probe(&[footage.to_owned()], &Default::default());
        let item = self.footage.clone();
        self.run(
            "item.replace_file",
            json!({"item": item, "file": file.files[0]}),
        );
    }

    /// Saves as `file`; every comp of ours as a picture in `to`.
    fn save(&mut self, file: &Path, to: &Path) {
        let h = &mut self.h;
        h.state_mut().dialogs.save.push_back(Some(file.to_owned()));
        h.state_mut().invoke(Invocation::new(ids::SAVE_AS));
        settle(h);
        assert_eq!(h.state().dialogs.errors, [""; 0]);
        assert!(file.is_file(), "{}", file.display());
        draw(h, to);
    }
}

/// Every comp of ours in the open project, as AE's `saveFrameToPng` has it.
fn draw(h: &mut Ui, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    let source = format!(
        "var to = {}; for (var i = 1; i <= app.project.numItems; i++) {{ var c = app.project.item(i); \
         if (c instanceof CompItem && c.name.indexOf({NAME:?}) === 0) c.saveFrameToPng(0, new File(to + '/' + c.name + '.png')); }}",
        serde_json::to_string(to).unwrap()
    );
    let inv = Invocation::with_params(
        bae_script::RUN_SCRIPT,
        json!({"source": source, "interactive": true, "time_limit": 600.0}),
    );
    let out = h.state_mut().doc.run_with_output(&inv);
    assert!(out.1["error"].is_null(), "{out:?}");
}

/// A one-page PDF with a filled square and a line.
fn pdf() -> Vec<u8> {
    let content = "1 0 0 rg 10 10 50 50 re f 0 0 1 RG 4 w 70 20 m 90 50 l S";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 80] /Contents 4 0 R >>".to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let (mut out, mut table) = ("%PDF-1.4\n".to_owned(), String::new());
    for (i, o) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let at = out.len();
    out += &format!(
        "xref\n0 5\n0000000000 65535 f \n{table}trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n"
    );
    out.into_bytes()
}

/// A 120 x 90 OpenEXR file, half floats: red grows to the right, green down.
fn open_exr() -> Vec<u8> {
    let (w, h) = (120i32, 90i32);
    let mut out = [20000630u32.to_le_bytes(), 2u32.to_le_bytes()].concat();
    let mut attribute = |name: &str, kind: &str, data: &[u8]| {
        out.extend([name.as_bytes(), b"\0", kind.as_bytes(), b"\0"].concat());
        out.extend((data.len() as i32).to_le_bytes());
        out.extend(data);
    };
    let channel = |name: &[u8]| {
        let numbers = [1i32, 0, 1, 1].map(i32::to_le_bytes).concat();
        [name, b"\0", &numbers].concat()
    };
    let channels = [channel(b"B"), channel(b"G"), channel(b"R"), vec![0]].concat();
    let window = [0, 0, w - 1, h - 1].map(i32::to_le_bytes).concat();
    attribute("channels", "chlist", &channels);
    attribute("compression", "compression", &[0]);
    attribute("dataWindow", "box2i", &window);
    attribute("displayWindow", "box2i", &window);
    attribute("lineOrder", "lineOrder", &[0]);
    attribute("pixelAspectRatio", "float", &1f32.to_le_bytes());
    attribute("screenWindowCenter", "v2f", &[0; 8]);
    attribute("screenWindowWidth", "float", &1f32.to_le_bytes());
    out.push(0);
    let line = w as usize * 3 * 2;
    let first = out.len() + h as usize * 8;
    for y in 0..h as usize {
        out.extend(((first + y * (8 + line)) as u64).to_le_bytes());
    }
    for y in 0..h {
        out.extend(y.to_le_bytes());
        out.extend((line as i32).to_le_bytes());
        for (dx, dy, base) in [(0.0, 0.0, 0.25), (0.0, 1.0, 0.0), (1.0, 0.0, 0.0)] {
            for x in 0..w {
                let v = base + dx * x as f32 / w as f32 + dy * y as f32 / h as f32;
                out.extend(half::f16::from_f32(v).to_le_bytes());
            }
        }
    }
    out
}

/// A project made in After Effects, from the tests of its reader.
pub(super) fn from_ae(name: &str, to: &Path) -> PathBuf {
    let packed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/bae-interop-ae/tests/aep")
        .join(format!("{name}.aep.gz"));
    let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(packed).unwrap());
    let file = to.join(format!("{name}.aep"));
    std::io::copy(&mut packed, &mut std::fs::File::create(&file).unwrap()).unwrap();
    file
}

fn open(h: &mut Ui, file: &Path) {
    h.state_mut().dialogs.open.push_back(Some(file.to_owned()));
    h.state_mut().invoke(Invocation::new(ids::OPEN_PROJECT));
    settle(h);
    assert_eq!(h.state().dialogs.errors, [""; 0]);
}

/// The project with a working space.
const MANAGED: &str = "managed";
/// The one with cameras and lights.
const IN_3D: &str = "in_3d";

/// The largest difference of two pictures of the same comp, premultiplied: a
/// pixel nobody sees may be of any colour.
fn apart(a: &Path, b: &Path) -> u8 {
    let [a, b] = [a, b].map(|p| bae_render::png_out::read_rgba8(p).unwrap());
    assert_eq!((a.0, a.1), (b.0, b.1));
    let seen = |p: &[u8; 4]| {
        let [r, g, b, a] = p.map(u32::from);
        [r * a / 255, g * a / 255, b * a / 255, a]
    };
    let pixels = a.2.as_chunks().0.iter().zip(b.2.as_chunks().0);
    let off = pixels.flat_map(|(a, b)| {
        let (a, b) = (seen(a), seen(b));
        (0..4).map(move |i| a[i].abs_diff(b[i]) as u8)
    });
    off.max().unwrap()
}

#[test]
fn every_new_layer_is_the_same_picture_from_its_aep() {
    let Some(gpu) = gpu() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let kept = std::env::var_os("BAE_AE_PICTURES").map(PathBuf::from);
    let root = kept.clone().unwrap_or_else(|| dir.path().to_owned());
    let inputs = root.join("inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    let [footage, exr, vector] =
        ["tile.png", "light.exr", "drawing.pdf"].map(|name| inputs.join(name));
    let write_png = |file: &Path, colours: &[u8]| {
        let mut png = png::Encoder::new(std::fs::File::create(file).unwrap(), 120, 90);
        png.set_color(png::ColorType::Rgb);
        let mut png = png.write_header().unwrap();
        png.write_image_data(colours).unwrap();
        png.finish().unwrap();
    };
    let colours = (0..120 * 90).flat_map(|i| match (i % 120 < 60, i / 120 < 45) {
        (true, true) => [230u8, 40, 40],
        (false, true) => [40, 200, 60],
        (true, false) => [50, 80, 230],
        (false, false) => [240, 220, 60],
    });
    let mut colours: Vec<u8> = colours.collect();
    write_png(&footage, &colours);
    let other = inputs.join("other.png");
    colours.reverse();
    write_png(&other, &colours);
    std::fs::write(&exr, open_exr()).unwrap();
    std::fs::write(&vector, pdf()).unwrap();

    let mut projects = vec![("into_ae", Some("paths")), (MANAGED, None), (IN_3D, None)];
    // One of them is enough where no one but BAE draws it.
    if kept.is_some() {
        projects.push(("new", None));
    }
    for (project, from) in projects {
        let mut app = Gui::new();
        assert!(app.with_gpu());
        let mut h = gui_with(app);
        let prefs = h.state().app.resource::<Arc<bae_prefs::PrefsStore>>();
        let prefs = prefs.unwrap().clone();
        let mut write = (*prefs.current()).clone();
        write.set(bae_ui_motion::script_services::WRITE_FILES_PREF, true);
        prefs.set(write).unwrap();
        settle(&mut h);
        let desktop = h
            .state()
            .app
            .resource::<bae_ui_motion::script_services::Desktop>();
        desktop.unwrap().use_gpu(&gpu);
        if let Some(name) = from {
            open(&mut h, &from_ae(name, &inputs));
        }
        let mut maker = Maker {
            h,
            footage: String::new(),
            exr: String::new(),
            vector: String::new(),
            comps: Vec::new(),
        };
        let files = [&footage, &exr, &vector].map(|f| f.to_owned());
        let probed = bae_ui_motion::import::probe(&files, &Default::default());
        let made = maker.run("item.import", json!({"files": probed.files}));
        let item = |i: usize| made["items"][i].as_str().unwrap().to_owned();
        (maker.footage, maker.exr, maker.vector) = (item(0), item(1), item(2));
        match project {
            MANAGED => maker.make_managed(),
            IN_3D => maker.make_3d(),
            _ => maker.make(),
        }
        let file = root.join(format!("{project}.aep"));
        let ours = root.join(project).join("bae");
        std::fs::create_dir_all(&ours).unwrap();
        maker.line_up(&root.join(project).join("frames.txt"));
        maker.save(&file, &ours);
        let mut h = maker.h;
        open(&mut h, &file);
        let again = dir.path().join(project);
        draw(&mut h, &again);
        let mut seen = 0;
        for picture in std::fs::read_dir(&ours).unwrap() {
            let picture = picture.unwrap().file_name();
            let off = apart(&ours.join(&picture), &again.join(&picture));
            assert!(off <= 2, "{project}: {picture:?} changed by {off}");
            seen += 1;
        }
        // And what was precomposed.
        let precomposed = usize::from(![MANAGED, IN_3D].contains(&project));
        assert_eq!(seen, maker.comps.len() + precomposed, "{project}");
        if project == "new" {
            maker.h = h;
            maker.change(&other);
            let ours = root.join("z_changed").join("bae");
            std::fs::create_dir_all(&ours).unwrap();
            let list = "frames.txt";
            std::fs::copy(
                root.join(project).join(list),
                root.join("z_changed").join(list),
            )
            .unwrap();
            maker.save(&root.join("z_changed.aep"), &ours);
        }
    }
}

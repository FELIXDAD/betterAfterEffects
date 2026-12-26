//! Projects made of anything: comps in comps, layers of every kind, BAE's effects and
//! the plug-ins installed here, masks, mattes, modes, expressions, keyframes, artwork
//! from Illustrator, in any order, with undos in between. Of each:
//!
//! - what the viewer shows is what is exported,
//! - saved and opened again it is the same project and the same picture, as `.bae`
//!   and as `.aep`,
//! - undone to its beginning and redone it is the same, letter for letter,
//! - nothing crashes, hangs, or cannot be saved.
//!
//! ```text
//! BAE_RANDOM_SEEDS=1..40 BAE_RANDOM_OUT=<folder> BAE_RANDOM_BAE=target/debug/bae \
//!     cargo test -p bae-shell --lib random_projects -- --ignored --nocapture
//! ```
//!
//! `BAE_RANDOM_BAE`: the program that exports (`bae render`, another process).
//! `BAE_RANDOM_PLUGINS=1`: with the AE plug-ins installed here (`BAE_AEX_RUNNER`).
//! `BAE_RANDOM_FOOTAGE=<folder>`: films and sounds to use as well.
//! Every step is a line in `<seed>.steps`, written before it is done: with
//! `BAE_RANDOM_REPLAY=<file>` those lines are done again instead, and
//! `BAE_RANDOM_CHECK=<name>` looks for one thing only. That is how a failure is made
//! small (`tools/perf/random_projects.py`).

use std::io::Write as _;
use std::process::Command;
use std::time::{Duration, Instant};

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Time};
use serde_json::{Value as Json, json};

use super::monkey::{Rng, difference, lines};
use super::project_playback::picture;
use super::*;

/// A step that takes this long hangs.
const HANGS: Duration = Duration::from_secs(60);
/// A frame that is in no cache by then is not going to be.
const UNKEPT: Duration = Duration::from_secs(15);
/// Pictures may be this far apart (of 255): both sides round.
const NEAR: u8 = 3;

struct Maker {
    h: Ui,
    registry: Arc<bae_gpu::viewport::ViewportTextureRegistry>,
    rng: Rng,
    effects: Vec<Arc<EffectDef>>,
    plugins: Vec<Arc<EffectDef>>,
    footage: Vec<String>,
    artwork: Vec<Vec<Json>>,
    comps: Vec<String>,
    layers: Vec<(String, &'static str)>,
    made: usize,
    refused: usize,
    why: std::collections::BTreeMap<String, usize>,
    log: Option<std::fs::File>,
    slowest: (Duration, String),
}

fn flicks(seconds: f64) -> i64 {
    Time::from_seconds(seconds).flicks()
}

impl Maker {
    fn new(rng: Rng, log: Option<std::fs::File>) -> Self {
        let mut gui = Gui::new();
        assert!(gui.with_gpu(), "no GPU");
        let registry = Arc::new(bae_gpu::viewport::ViewportTextureRegistry::new());
        gui.app.insert_resource(registry.clone());
        if std::env::var_os("BAE_RANDOM_PLUGINS").is_some() {
            let dirs = bae_platform::AppDirs::resolve().unwrap();
            gui.app.insert_resource(dirs);
            assert!(bae_aex::runner_exe().is_some(), "no bae-aex-runner");
            bae_aex::load_installed(&mut gui.app, true);
        }
        let all = gui.app.get_registry::<dyn bae_render::Effect>().unwrap();
        let defs: Vec<_> = (all.snapshot().iter())
            .map(|e| Arc::new(e.item().def().clone()))
            .collect();
        let (plugins, effects) = defs.into_iter().partition(|d| d.plugin.is_some());
        Maker {
            h: gui_with(gui),
            registry,
            rng,
            effects,
            plugins,
            footage: Vec::new(),
            artwork: Vec::new(),
            comps: Vec::new(),
            layers: Vec::new(),
            made: 0,
            refused: 0,
            why: Default::default(),
            log,
            slowest: Default::default(),
        }
    }

    /// Does one thing, written down before.
    fn run(&mut self, id: &str, params: Json) -> Option<Json> {
        if let Some(log) = &mut self.log {
            writeln!(log, "{}", json!([id, params])).unwrap();
            log.flush().unwrap();
        }
        let inv = Invocation::with_params(id, params);
        let began = Instant::now();
        let (outcome, output) = self.h.state_mut().doc.run_with_output(&inv);
        let took = began.elapsed();
        if took > self.slowest.0 {
            self.slowest = (took, id.to_owned());
        }
        assert!(took < HANGS, "{id} took {took:?}");
        match outcome {
            Outcome::Failed(why) => {
                self.refused += 1;
                let why = why.to_string();
                let why = why.lines().next().unwrap_or_default().chars().take(70);
                *self
                    .why
                    .entry(format!("{id}: {}", why.collect::<String>()))
                    .or_default() += 1;
                None
            }
            _ => Some(output),
        }
    }

    fn name(&mut self, kind: &str) -> String {
        self.made += 1;
        format!("{kind} {}", self.made)
    }

    fn number(&mut self, from: f64, to: f64) -> f64 {
        let part = self.rng.below(10_001) as f64 / 10_000.0;
        ((from + (to - from) * part) * 100.0).round() / 100.0
    }

    fn color(&mut self) -> Json {
        let c = [0; 3].map(|_| self.number(0.0, 1.0));
        json!([c[0], c[1], c[2], 1.0])
    }

    fn comp(&mut self) {
        let name = self.name("comp");
        let color = self.color();
        let [w, h] = [0; 2].map(|_| 80 + 8 * self.rng.below(40));
        let fps = *self.rng.of(&[25.0, 24.0, 30.0, 23.976, 12.0]);
        let made = self.run(
            "comp.create",
            json!({"name": name, "width": w, "height": h, "fps": fps, "duration": flicks(3.0),
                "bg_color": color}),
        );
        if let Some(path) = made.and_then(|m| Some(m["path"].as_str()?.to_owned())) {
            self.comps.push(path);
        }
    }

    fn any_comp(&mut self) -> String {
        self.rng.of(&self.comps).clone()
    }

    fn any_layer(&mut self) -> Option<(String, &'static str)> {
        let stage = self.h.state().stage();
        let there =
            |l: &&(String, &str)| PrimPath::new(&l.0).is_ok_and(|p| stage.prim(&p).is_some());
        let all: Vec<_> = self.layers.iter().filter(there).cloned().collect();
        (!all.is_empty()).then(|| self.rng.of(&all).clone())
    }

    fn keep(&mut self, made: Option<Json>, key: &str, kind: &'static str) {
        if let Some(path) = made.and_then(|m| Some(m[key].as_str()?.to_owned())) {
            self.layers.push((path, kind));
        }
    }

    fn layer(&mut self) {
        let comp = self.any_comp();
        let place = json!([self.number(0.0, 300.0), self.number(0.0, 250.0)]);
        let size = json!([20 + self.rng.below(300), 20 + self.rng.below(240)]);
        let color = self.color();
        match self.rng.below(12) {
            0..3 => {
                let name = self.name("solid");
                let made = self.run(
                    "layer.create",
                    json!({"comp": comp, "kind": "solid",
                    "name": name, "color": color, "size": size, "position": place}),
                );
                self.keep(made, "path", "solid");
            }
            3..5 => {
                let name = self.name("text");
                let text = *self.rng.of(&["Ab 12", "合成", "Two\nlines", "fi é ♥", "W"]);
                let font_size = self.number(8.0, 120.0);
                let made = self.run(
                    "text.create",
                    json!({"comp": comp, "name": name,
                    "text": text, "position": place, "font_size": font_size, "fill_color": color}),
                );
                self.keep(made, "path", "text");
            }
            5..7 => {
                let name = self.name("shape");
                let kind = *self.rng.of(&["rect", "ellipse", "star", "polygon"]);
                let (width, stroke) = (self.number(0.0, 30.0), self.color());
                let round = self.number(0.0, 40.0);
                let made = self.run(
                    "shape.add",
                    json!({"comp": comp, "name": name, "kind": kind,
                    "size": size, "position": place, "roundness": round,
                    "fill": {"color": color}, "stroke": {"color": stroke, "width": width}}),
                );
                self.keep(made, "layer", "shape");
            }
            7 if !self.footage.is_empty() => {
                let name = self.name("footage");
                let source = self.rng.of(&self.footage).clone();
                let made = self.run(
                    "layer.create",
                    json!({"comp": comp, "kind": "footage",
                    "name": name, "source": source, "position": place}),
                );
                self.keep(made, "path", "footage");
            }
            8 if self.comps.len() > 1 => {
                // (One that holds this one is refused.)
                let name = self.name("nested");
                let source = self.any_comp();
                let made = self.run(
                    "layer.create",
                    json!({"comp": comp, "kind": "pre_comp",
                    "name": name, "source": source, "position": place}),
                );
                self.keep(made, "path", "nested");
            }
            9 => {
                let kind = *self.rng.of(&["adjustment", "null", "camera", "light"]);
                let name = self.name(kind);
                let made = self.run(
                    "layer.create",
                    json!({"comp": comp, "kind": kind, "name": name}),
                );
                self.keep(made, "path", kind);
            }
            10 if !self.artwork.is_empty() && self.rng.chance(50) => {
                let layers = self.rng.of(&self.artwork).clone();
                let made = self.run(
                    "layer.paste_artwork",
                    json!({"comp": comp, "layers": layers}),
                );
                if let Some(all) = made.as_ref().and_then(|m| m["paths"].as_array()) {
                    let all = all.iter().filter_map(|p| p.as_str());
                    self.layers.extend(all.map(|p| (p.to_owned(), "artwork")));
                }
            }
            _ => {
                let name = self.name("box");
                let made = self.run(
                    "layer.create",
                    json!({"comp": comp, "kind": "solid",
                    "name": name, "color": color}),
                );
                self.keep(made, "path", "solid");
            }
        }
    }

    /// A value for a parameter of an effect.
    fn value(&mut self, kind: &ParamKind, layer: &str) -> Option<Json> {
        Some(match kind {
            ParamKind::Slider {
                valid_min,
                valid_max,
                slider_min,
                slider_max,
                integer,
                ..
            } => {
                // What the slider has; with BAE_RANDOM_EXTREMES at times all that is
                // allowed. (Of a plug-in that may be more memory than there is.)
                let far = std::env::var_os("BAE_RANDOM_EXTREMES").is_some();
                let (from, to) = match self.rng.below(12) {
                    0 if far => (*valid_min, *valid_min),
                    1 if far && *valid_max < 1000.0 => (*valid_max, *valid_max),
                    _ => (*slider_min, *slider_max),
                };
                let v = self.number(from.max(-1e4), to.min(1e4));
                if *integer {
                    json!({"type": "int", "value": v.round() as i64})
                } else {
                    json!({"type": "float", "value": v})
                }
            }
            ParamKind::Angle => json!({"type": "float", "value": self.number(-400.0, 400.0)}),
            ParamKind::Checkbox => json!({"type": "bool", "value": self.rng.chance(50)}),
            ParamKind::Color => json!({"type": "color", "value": self.color()}),
            ParamKind::Point => {
                json!({"type": "vec2", "value": [self.number(-50.0, 350.0), self.number(-50.0, 300.0)]})
            }
            ParamKind::Point3d => json!({"type": "vec3", "value": [self.number(-50.0, 350.0),
                self.number(-50.0, 300.0), self.number(-200.0, 200.0)]}),
            ParamKind::Popup { options } => {
                json!({"type": "int", "value": 1 + self.rng.below(options.len())})
            }
            ParamKind::Layer => {
                let comp = layer.rsplit_once("/layers/")?.0.to_owned();
                let mut same = self.layers.iter().filter(|l| l.0.starts_with(&comp));
                json!({"type": "prim_ref", "value": same.next()?.0})
            }
            _ => return None,
        })
    }

    fn effect(&mut self) {
        let Some((layer, _)) = self.any_layer() else {
            return;
        };
        let plugin = !self.plugins.is_empty() && self.rng.chance(35);
        let from = if plugin { &self.plugins } else { &self.effects };
        let def = self.rng.of(from).clone();
        let made = self.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": def.match_name}),
        );
        let path = made.and_then(|m| {
            let one = m["paths"]
                .get(0)
                .or_else(|| m["effects"].get(0))
                .unwrap_or(&m["path"]);
            one.as_str().map(str::to_owned)
        });
        let Some(path) = path else {
            return;
        };
        for _ in 0..self.rng.below(5) {
            let Some(param) = (!def.params.is_empty()).then(|| self.rng.of(&def.params).clone())
            else {
                break;
            };
            if param.flags.hidden || param.flags.disabled {
                continue;
            }
            let Some(value) = self.value(&param.kind, &layer) else {
                continue;
            };
            let attr = format!("param:{:04}", param.id);
            if self.rng.chance(25) && !param.flags.cannot_animate {
                for seconds in [0.0, 1.5] {
                    let Some(value) = self.value(&param.kind, &layer) else {
                        break;
                    };
                    self.run(
                        "key.set",
                        json!({"path": path, "attr": attr, "time": flicks(seconds),
                        "keyframe": {"value": value}}),
                    );
                }
            } else {
                self.run(
                    "attr.set",
                    json!({"path": path, "attr": attr, "value": value}),
                );
            }
        }
    }

    fn change(&mut self) {
        let Some((layer, kind)) = self.any_layer() else {
            return;
        };
        let one = json!([layer]);
        match self.rng.below(17) {
            0 => {
                let v = [self.number(-50.0, 350.0), self.number(-50.0, 300.0)];
                self.run(
                    "attr.set",
                    json!({"path": layer, "attr": "transform:position",
                    "value": {"type": "vec3", "value": [v[0], v[1], 0.0]}}),
                );
            }
            1 => {
                let v = [self.number(-150.0, 250.0), self.number(10.0, 250.0)];
                self.run(
                    "attr.set",
                    json!({"path": layer, "attr": "transform:scale",
                    "value": {"type": "vec3", "value": [v[0], v[1], 100.0]}}),
                );
            }
            2 => {
                let v = self.number(-400.0, 400.0);
                self.run(
                    "attr.set",
                    json!({"path": layer, "attr": "transform:rotation",
                    "value": {"type": "float", "value": v}}),
                );
            }
            3 => {
                for seconds in [0.2, 1.0, 2.2] {
                    let v = self.number(0.0, 100.0);
                    self.run("key.set", json!({"path": layer, "attr": "transform:opacity",
                        "time": flicks(seconds), "keyframe": {"value": {"type": "float", "value": v}}}));
                }
            }
            4 => {
                for seconds in [0.0, 0.9, 2.5] {
                    let v = [self.number(0.0, 300.0), self.number(0.0, 240.0)];
                    self.run("key.set", json!({"path": layer, "attr": "transform:position",
                        "time": flicks(seconds), "keyframe": {"value": {"type": "vec3", "value": [v[0], v[1], 0.0]}}}));
                }
            }
            5 | 6 => {
                let mode = *self.rng.of(&bae_render::BlendMode::ALL);
                self.run(
                    "layer.set_attr",
                    json!({"layers": one, "attr": "blend_mode",
                    "value": {"type": "enum", "value": mode.token()}}),
                );
            }
            7 => {
                let shape = *self.rng.of(&["rect", "ellipse", "star"]);
                let mode = *self
                    .rng
                    .of(&["add", "subtract", "intersect", "none", "difference"]);
                let size = json!([20 + self.rng.below(200), 20 + self.rng.below(160)]);
                let place = json!([self.number(0.0, 200.0), self.number(0.0, 160.0)]);
                let inverted = self.rng.chance(20);
                let made = self.run(
                    "mask.create",
                    json!({"layer": layer, "kind": shape,
                    "size": size, "position": place, "mode": mode, "inverted": inverted}),
                );
                if let Some(mask) = made.and_then(|m| Some(m["path"].as_str()?.to_owned()))
                    && self.rng.chance(50)
                {
                    let feather = [self.number(0.0, 60.0), self.number(0.0, 60.0)];
                    self.run(
                        "attr.set",
                        json!({"path": mask, "attr": "feather",
                        "value": {"type": "vec2", "value": feather}}),
                    );
                }
            }
            8 => {
                let matte = *self
                    .rng
                    .of(&["alpha", "alpha_inverted", "luma", "luma_inverted"]);
                self.run(
                    "layer.set_track_matte",
                    json!({"layers": one, "matte": matte}),
                );
            }
            9 => {
                let attr = *self.rng.of(&[
                    "three_d",
                    "motion_blur",
                    "collapse_transformation",
                    "adjustment_layer",
                    "enabled",
                    "solo",
                    "preserve_transparency",
                ]);
                let value = self.rng.chance(75);
                self.run(
                    "layer.set_attr",
                    json!({"layers": one, "attr": attr,
                    "value": {"type": "bool", "value": value}, "enable_comp_switch": true}),
                );
            }
            10 => {
                let (attr, source) = *self.rng.of(&[
                    ("transform:rotation", "time * 40"),
                    ("transform:opacity", "50 + 50 * Math.sin(time * 3)"),
                    (
                        "transform:position",
                        "value + [Math.cos(time) * 20, index * 3]",
                    ),
                    ("transform:position", "wiggle(2, 30)"),
                    ("transform:scale", "[80, 80] + [time * 10, 0]"),
                    ("transform:opacity", "thisComp.layer(index).nothing"),
                ]);
                self.run(
                    "attr.set_expression",
                    json!({"path": layer, "attr": attr, "source": source}),
                );
            }
            11 => {
                let name = self.name("precomp");
                let made = self.run("layer.precompose", json!({"layers": one, "name": name}));
                self.keep(made, "layer", "nested");
            }
            12 => {
                self.run("layer.duplicate", json!({"layers": one}));
            }
            13 => {
                let time = flicks(self.number(0.2, 2.6));
                self.run("layer.split", json!({"layers": one, "time": time}));
            }
            14 => match self.rng.below(4) {
                0 => drop(self.run("layer.time_reverse", json!({"layers": one}))),
                1 => {
                    let stretch = *self.rng.of(&[50.0, 200.0, -100.0, 33.0]);
                    self.run(
                        "layer.time_stretch",
                        json!({"layers": one, "stretch": stretch}),
                    );
                }
                2 => drop(self.run("layer.time_remap", json!({"layers": one, "enabled": true}))),
                _ => {
                    let delta = flicks(self.number(-1.0, 1.0));
                    self.run("layer.shift_time", json!({"layers": one, "delta": delta}));
                }
            },
            15 => {
                if let Some((parent, _)) = self.any_layer() {
                    self.run("layer.set_parent", json!({"layers": one, "parent": parent}));
                }
            }
            _ => {
                if kind != "nested" && self.rng.chance(40) {
                    self.run("layer.delete", json!({"layers": one}));
                } else {
                    let index = self.rng.below(4);
                    self.run("layer.reorder", json!({"layers": one, "index": index}));
                }
            }
        }
    }

    /// Outlines: of masks and of shapes, still and moving.
    fn outline(&mut self) {
        let stage = self.h.state().stage();
        let mut paths = stage.prims_with(bae_motion::path::PATH_ATTR);
        paths.retain(|p| stage.prim(p).is_some());
        let layer = self.any_layer();
        if paths.is_empty() || self.rng.chance(25) {
            let Some((layer, kind)) = layer else {
                return;
            };
            match (kind, self.rng.below(3)) {
                ("text", 0) => drop(self.run("text.create_shapes", json!({"layers": [layer]}))),
                ("text", 1) => drop(self.run("text.create_masks", json!({"layers": [layer]}))),
                ("shape", 0 | 1) => {
                    let item = *self.rng.of(&[
                        "path",
                        "trim",
                        "offset",
                        "repeater",
                        "round_corners",
                        "zig_zag",
                        "twist",
                        "pucker_bloat",
                        "merge",
                        "wiggle_paths",
                        "group",
                        "gradient_fill",
                        "stroke",
                    ]);
                    self.run("shape.add_item", json!({"targets": [layer], "item": item}));
                }
                _ => {
                    let comp = self.any_comp();
                    let name = self.name("outline");
                    let size = json!([30 + self.rng.below(200), 30 + self.rng.below(150)]);
                    let color = self.color();
                    let made = self.run(
                        "shape.add",
                        json!({"comp": comp, "name": name, "kind": "ellipse", "bezier": true,
                        "size": size, "position": [120, 90], "fill": {"color": color}}),
                    );
                    self.keep(made, "layer", "shape");
                }
            }
            return;
        }
        let path = self.rng.of(&paths).clone();
        let spec = bae_motion::query::attr_spec(self.h.state().stage(), &path, "path");
        let now = spec.and_then(|a| {
            let first = a.keyframes.values().next().map(|k| k.value.clone());
            first.or_else(|| a.value.clone())
        });
        let Some(bae_model::Value::Bezier(now)) = now else {
            return;
        };
        let path = path.to_string();
        let count = now.vertices.len().max(1);
        match self.rng.below(12) {
            0..5 => {
                // The same one with some of it moved: at two times or as it is.
                let times: &[f64] =
                    self.rng
                        .of(&[&[0.0][..], &[0.0, 1.2][..], &[0.4, 1.0, 2.4][..]]);
                for seconds in times {
                    let mut other = (*now).clone();
                    for _ in 0..1 + self.rng.below(3) {
                        let i = self.rng.below(count);
                        let by = [self.number(-60.0, 60.0), self.number(-60.0, 60.0)];
                        let which = match self.rng.below(3) {
                            0 => &mut other.in_tangents,
                            1 => &mut other.out_tangents,
                            _ => &mut other.vertices,
                        };
                        if let Some(v) = which.get_mut(i) {
                            *v = [v[0] + by[0], v[1] + by[1]];
                        }
                    }
                    if times.len() == 1 {
                        let mut all = serde_json::to_value(&other).unwrap();
                        all["path"] = json!(path);
                        self.run("path.set_vertices", all);
                    } else {
                        let value = serde_json::to_value(bae_model::Value::Bezier(other.into()));
                        self.run(
                            "key.set",
                            json!({"path": path, "attr": "path",
                            "time": flicks(*seconds), "keyframe": {"value": value.unwrap()}}),
                        );
                    }
                }
            }
            5 | 6 => {
                let segment = self.rng.below(count);
                let t = self.number(0.05, 0.95);
                self.run(
                    "path.insert_vertex",
                    json!({"path": path, "segment": segment, "t": t}),
                );
            }
            7 => {
                let index = self.rng.below(count);
                self.run("path.delete_vertex", json!({"path": path, "index": index}));
            }
            8 => {
                let on = self.rng.chance(60);
                self.run(
                    "path.edit_whole",
                    json!({"paths": [path], "edit": "roto_bezier", "on": on}),
                );
            }
            9 => {
                let index = self.rng.below(count);
                self.run(
                    "path.edit_whole",
                    json!({"paths": [path], "edit": "first_vertex", "index": index}),
                );
            }
            10 => {
                let closed = self.rng.chance(50);
                self.run(
                    "path.edit_whole",
                    json!({"paths": [path], "edit": "closed", "closed": closed}),
                );
            }
            _ => {
                if let Some((layer, _)) = layer {
                    self.run("layer.duplicate", json!({"layers": [layer]}));
                }
            }
        }
    }

    fn step(&mut self) {
        match self.rng.below(100) {
            0..4 => self.comp(),
            4..32 => self.layer(),
            32..50 => self.effect(),
            50..72 => self.change(),
            72..89 => self.outline(),
            89..92 => {
                let depth = *self.rng.of(&["8", "16", "32"]);
                self.run("project.set_settings", json!({"bit_depth": depth}));
            }
            _ => {
                let times = 1 + self.rng.below(9);
                for _ in 0..times {
                    self.run(ids::UNDO, json!({}));
                }
                if self.rng.chance(70) {
                    for _ in 0..times {
                        self.run(ids::REDO, json!({}));
                    }
                }
            }
        }
    }

    fn doc(&mut self) -> &mut Document {
        &mut self.h.state_mut().doc
    }

    /// The comps with the most in them, and when to look.
    fn looks(&self) -> Vec<(PrimPath, f64)> {
        let stage = self.h.state().stage();
        let mut comps = bae_motion::query::comps(stage);
        comps.sort_by_key(|c| std::cmp::Reverse(bae_motion::query::comp_layers(stage, c).len()));
        let mut looks = Vec::new();
        for comp in comps.into_iter().take(2) {
            let Some(info) = bae_motion::query::comp_info(stage, &comp) else {
                continue;
            };
            // (Where a frame begins: between two the export has another time.)
            for seconds in [0.48, 1.76] {
                let frame = info.frame_rate.time_to_frame(Time::from_seconds(seconds));
                let at = info.frame_rate.frame_to_time(frame);
                looks.push((comp.clone(), at.as_seconds()));
            }
        }
        looks
    }

    /// What the viewer shows of `comp` at `seconds`, once it stays: premultiplied.
    fn shown(&mut self, comp: &PrimPath, seconds: f64) -> Option<(u32, u32, Vec<u8>)> {
        let info = bae_motion::query::comp_info(self.h.state().stage(), comp)?;
        let rate = info.frame_rate;
        let time = rate.frame_to_time(rate.time_to_frame(Time::from_seconds(seconds + 1e-4)));
        {
            let session = self.h.state().session();
            let mut session = session.lock();
            session.open_comp(comp);
            session.fixed_resolution = true;
            session.set_time(&info, time);
        }
        let began = Instant::now();
        let mut last: Option<Vec<u8>> = None;
        let mut same = 0;
        while began.elapsed() < Duration::from_secs(40) {
            for _ in 0..4 {
                frame(&mut self.h);
                std::thread::sleep(Duration::from_millis(15));
            }
            let Some((w, h, pixels)) = self.read() else {
                continue;
            };
            if [w, h] != [info.width, info.height] {
                continue;
            }
            // (The frame of before stays until this one is there: a slow plug-in takes
            // seconds. Of one that is not kept nothing says so.)
            let drawn = began.elapsed() > UNKEPT || self.is_drawn(comp, time);
            same = if drawn && last.as_ref() == Some(&pixels) {
                same + 1
            } else {
                0
            };
            last = Some(pixels);
            if same == 4 {
                return Some((w, h, last?));
            }
        }
        panic!("the viewer shows no picture that stays of {comp} at {seconds} s");
    }

    /// Whether the frame of `comp` at `time` is in the preview's cache.
    fn is_drawn(&self, comp: &PrimPath, time: Time) -> bool {
        let revision = self.h.state().stage().revision();
        let session = self.h.state().session();
        let session = session.lock();
        let kept = session.cached_frames(comp, revision);
        kept.iter().any(|span| span.contains(time))
    }

    /// The preview is played for a while, and stopped.
    fn play(&mut self) {
        let Some((comp, _)) = self.looks().first().cloned() else {
            return;
        };
        self.h.state().session().lock().open_comp(&comp);
        self.h.state_mut().invoke(Invocation::new("motion.play"));
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(1500) {
            frame(&mut self.h);
            std::thread::sleep(Duration::from_millis(5));
        }
        self.h.state_mut().invoke(Invocation::new("motion.play"));
        frame(&mut self.h);
    }

    fn read(&self) -> Option<(u32, u32, Vec<u8>)> {
        let shown = picture(&self.h, &self.registry)?;
        let all = self.registry.snapshot();
        let entry = all.iter().find(|e| e.display_handle == Some(shown))?;
        let texture = entry.texture.as_ref()?.view.texture().clone();
        let gpu = gpu()?;
        let region = bae_gpu::transfer::TextureRegion {
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            size: wgpu::Extent3d {
                width: texture.width(),
                height: texture.height(),
                depth_or_array_layers: 1,
            },
        };
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        let back = bae_gpu::transfer::TextureReadback::record(&gpu, &mut encoder, &texture, region)
            .ok()?;
        gpu.queue().submit([encoder.finish()]);
        let image = back.map().wait(&gpu).ok()?;
        let swapped = format!("{:?}", image.format).starts_with("Bgra");
        let mut data = image.data;
        if swapped {
            data.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|p| p.swap(0, 2));
        }
        (data.len() == image.width as usize * image.height as usize * 4).then_some((
            image.width,
            image.height,
            data,
        ))
    }
}

/// `bae render` of a frame of `file`: straight.
fn exported(
    file: &Path,
    comp: &PrimPath,
    seconds: f64,
    depth: &str,
) -> Result<(u32, u32, Vec<u8>), String> {
    let program = std::env::var_os("BAE_RANDOM_BAE").expect("BAE_RANDOM_BAE");
    let out = file.with_extension("png");
    let _ = std::fs::remove_file(&out);
    let mut command = Command::new(program);
    if std::env::var_os("BAE_RANDOM_PLUGINS").is_none() {
        command.arg("--safe-mode");
    }
    command
        .arg("render")
        .arg(file)
        .args([
            "--comp",
            comp.as_str(),
            "--time",
            &seconds.to_string(),
            "--depth",
            depth,
        ])
        .args(["--json", "--log", "error", "-o"])
        .arg(&out);
    let done = command.output().map_err(|e| e.to_string())?;
    if !out.exists() {
        let why = String::from_utf8_lossy(&done.stderr);
        return Err(format!(
            "{}: {}",
            done.status,
            why.trim().chars().take(400).collect::<String>()
        ));
    }
    bae_render::png_out::read_rgba8(&out).map_err(|e| e.to_string())
}

/// The largest difference of two pictures, and of how many pixels it is more than
/// [`NEAR`]; both premultiplied.
fn apart(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>)) -> (u8, usize) {
    if (a.0, a.1) != (b.0, b.1) {
        return (255, usize::MAX);
    }
    let (mut most, mut many) = (0, 0);
    for (a, b) in a.2.as_chunks::<4>().0.iter().zip(b.2.as_chunks::<4>().0) {
        // (A colour brighter than white where the picture is not opaque: a file with
        // straight colours has it as white.)
        let at_most = |p: &[u8; 4], i: usize| if i < 3 { p[i].min(p[3]) } else { p[3] };
        let off = (0..4).map(|i| at_most(a, i).abs_diff(at_most(b, i)));
        let off = off.max().unwrap();
        most = most.max(off);
        many += usize::from(off > NEAR);
    }
    (most, many)
}

fn premultiplied(mut p: (u32, u32, Vec<u8>)) -> (u32, u32, Vec<u8>) {
    for px in p.2.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        for v in &mut px[..3] {
            *v = ((u32::from(*v) * a + 127) / 255) as u8;
        }
    }
    p
}

/// What is wrong with the project, each as `name: text`.
fn check(m: &mut Maker, dir: &Path, only: Option<&str>) -> Vec<String> {
    let mut wrong = Vec::new();
    let wanted = |name: &str| only.is_none_or(|o| o == name);
    let now = lines(m.h.state().stage());

    if wanted("undo") {
        // Some of it first: what is drawn meanwhile is of a project gone back.
        let mut back = 0;
        for _ in 0..7 {
            let undone = m.doc().run(&Invocation::new(ids::UNDO));
            back += usize::from(matches!(undone, Outcome::Changed));
        }
        frame(&mut m.h);
        for _ in 0..back {
            m.doc().run(&Invocation::new(ids::REDO));
        }
        let doc = m.doc();
        let run =
            |doc: &mut Document, id| matches!(doc.run(&Invocation::new(id)), Outcome::Changed);
        let mut steps = 0;
        while run(doc, ids::UNDO) {
            steps += 1;
        }
        let mut again = 0;
        while again < steps && run(doc, ids::REDO) {
            again += 1;
        }
        if again != steps {
            wrong.push(format!("undo: {steps} steps undone, {again} redone"));
        }
        if let Some(how) = difference(&now, &lines(doc.stage())) {
            wrong.push(format!(
                "undo: undone and redone it is another project {how}"
            ));
        }
    }

    let bae = dir.join("random.bae");
    if let Err(e) = m.doc().save_copy(&bae) {
        wrong.push(format!("save: {e:#}"));
        return wrong;
    }
    if wanted("open") {
        let mut again = Document::new(None);
        match again.open(&bae) {
            Err(e) => wrong.push(format!("open: {e:#}")),
            Ok(_) => {
                if let Some(how) = difference(&now, &lines(again.stage())) {
                    wrong.push(format!(
                        "open: saved and opened it is another project {how}"
                    ));
                }
            }
        }
    }
    let aep = dir.join("random.aep");
    let _ = std::fs::remove_file(&aep);
    let as_aep = wanted("aep").then(|| m.doc().save_a_copy(&aep));
    if let Some(Err(e)) = &as_aep {
        wrong.push(format!("aep: not saved: {e:#}"));
    }
    // What an `.aep` cannot hold is said, and is no fault of it.
    let from_aep = matches!(as_aep, Some(Ok(()))).then(|| {
        let mut again = Document::new(None);
        let opened = again.open(&aep).map(|_| ());
        opened.map_err(|e| format!("{e:#}")).and_then(|()| {
            let back = dir.join("from_aep.bae");
            again.save_copy(&back).map_err(|e| format!("{e:#}"))?;
            Ok((back, again))
        })
    });
    if let Some(Err(e)) = &from_aep {
        wrong.push(format!("aep: does not open: {e}"));
    }

    if !(wanted("export") || wanted("preview") || wanted("aep")) {
        return wrong;
    }
    let depth = bae_motion::project_settings::bit_depth(m.h.state().stage()).to_string();
    if wanted("preview") || wanted("play") {
        m.play();
    }
    for (comp, seconds) in m.looks() {
        let out = match exported(&bae, &comp, seconds, &depth) {
            Ok(picture) => premultiplied(picture),
            Err(e) => {
                wrong.push(format!("export: {comp} at {seconds} s: {e}"));
                continue;
            }
        };
        if wanted("preview")
            && let Some(shown) = m.shown(&comp, seconds)
        {
            let (most, many) = apart(&shown, &out);
            if many > 0 {
                wrong.push(format!(
                    "preview: {comp} at {seconds} s: {many} pixels are not what is exported, by up to {most}"
                ));
                keep(dir, "preview", &shown);
                keep(dir, "export", &out);
            }
        }
        if let Some(Ok((back, again))) = &from_aep {
            let name = |stage: &Stage, c: &PrimPath| {
                bae_motion::query::comp_info(stage, c).map(|i| i.name)
            };
            let ours = name(m.h.state().stage(), &comp);
            let there = bae_motion::query::comps(again.stage());
            let Some(there) = there.into_iter().find(|c| name(again.stage(), c) == ours) else {
                wrong.push(format!("aep: {comp} is not in it"));
                continue;
            };
            match exported(back, &there, seconds, &depth) {
                Err(e) => wrong.push(format!("aep: {comp} at {seconds} s: {e}")),
                Ok(picture) => {
                    let (most, many) = apart(&premultiplied(picture), &out);
                    if many > 0 {
                        wrong.push(format!(
                            "aep: {comp} at {seconds} s: {many} pixels are not what they were, by up to {most}"
                        ));
                    }
                }
            }
        }
    }
    wrong
}

fn keep(dir: &Path, name: &str, p: &(u32, u32, Vec<u8>)) {
    let file = std::fs::File::create(dir.join(format!("{name}.kept.png"))).unwrap();
    let mut png = png::Encoder::new(file, p.0, p.1);
    png.set_color(png::ColorType::Rgba);
    let mut png = png.write_header().unwrap();
    png.write_image_data(&p.2).unwrap();
}

/// What was copied in Illustrator, from the tests of its reader: layers to paste.
fn artwork() -> Vec<Vec<Json>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/bae-interop-ai/tests/data/illustrator");
    let read = |name: &str| {
        let file = std::fs::read(folder.join(name)).ok()?;
        let copied = bae_interop_ai::read_clipboard(&file, None, None).ok()?;
        let made = bae_interop_ai::artwork_layers(&copied, [320.0, 240.0], &Default::default());
        let made = made
            .ok()
            .filter(|a| a.images.is_empty() && a.comps.is_empty())?;
        let layers = made.layers.into_iter().take(12).enumerate();
        Some(
            layers
                .map(|(i, tree)| json!({"path": format!("/copied/layer_{i}"), "tree": tree}))
                .collect(),
        )
    };
    [
        "basic.ai",
        "paths.ai",
        "paint.ai",
        "structure.ai",
        "text.ai",
    ]
    .into_iter()
    .filter_map(read)
    .collect()
}

/// Files to import: a picture and a drawing.
fn footage(dir: &Path) -> Vec<PathBuf> {
    let picture = dir.join("tile.png");
    let colours: Vec<u8> = (0..120 * 90)
        .flat_map(|i| {
            [
                (i % 120 * 2) as u8,
                (i / 120 * 2) as u8,
                90,
                if i % 7 == 0 { 120 } else { 255 },
            ]
        })
        .collect();
    let mut png = png::Encoder::new(std::fs::File::create(&picture).unwrap(), 120, 90);
    png.set_color(png::ColorType::Rgba);
    let mut png = png.write_header().unwrap();
    png.write_image_data(&colours).unwrap();
    drop(png);
    let mut all = vec![picture];
    // Films and sound, if there are some.
    if let Some(more) = std::env::var_os("BAE_RANDOM_FOOTAGE") {
        let files = std::fs::read_dir(more).unwrap().flatten();
        all.extend(files.map(|f| f.path()));
        all[1..].sort();
    }
    all
}

fn one(seed: u64, steps: usize, out: &Path) -> Vec<String> {
    let replay = std::env::var_os("BAE_RANDOM_REPLAY").map(PathBuf::from);
    let only = std::env::var("BAE_RANDOM_CHECK").ok();
    // (Beside the steps: a project says where its footage is.)
    let dir = out.join(format!("{seed}"));
    std::fs::create_dir_all(&dir).unwrap();
    let log = replay.is_none().then(|| {
        std::fs::File::create(out.join(format!("{seed}.steps"))).expect("the list of steps")
    });
    let mut m = Maker::new(Rng(seed), log);
    m.artwork = artwork();
    if let Some(file) = replay {
        for line in std::fs::read_to_string(file).unwrap().lines() {
            let (id, params): (String, Json) = serde_json::from_str(line).unwrap();
            m.run(&id, params);
        }
        return check(&mut m, &dir, only.as_deref());
    }
    let files = footage(out);
    let probed = bae_ui_motion::import::probe(&files, &Default::default());
    if let Some(made) = m.run("item.import", json!({"files": probed.files})) {
        let items = made["items"].as_array().cloned().unwrap_or_default();
        m.footage = items
            .iter()
            .filter_map(|i| Some(i.as_str()?.to_owned()))
            .collect();
    }
    m.comp();
    for i in 0..steps {
        m.step();
        // As in the app: the viewer is drawn while the project changes.
        if i % 9 == 0 {
            frame(&mut m.h);
        }
    }
    if std::env::var_os("BAE_RANDOM_WHY").is_some() {
        println!("refused {:#?}", m.why);
    }
    let wrong = check(&mut m, &dir, only.as_deref());
    println!(
        "seed {seed}: {} comps, {} layers, {} of the steps refused, slowest {:.1?} ({})",
        m.comps.len(),
        m.layers.len(),
        m.refused,
        m.slowest.0,
        m.slowest.1
    );
    wrong
}

#[test]
#[ignore = "makes projects for as long as it is told to"]
fn random_projects() {
    let out = PathBuf::from(std::env::var_os("BAE_RANDOM_OUT").expect("BAE_RANDOM_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let steps = std::env::var("BAE_RANDOM_STEPS").map_or(45, |s| s.parse().unwrap());
    let seeds = std::env::var("BAE_RANDOM_SEEDS").unwrap_or("1..2".into());
    let (from, to) = seeds.split_once("..").expect("from..to");
    let mut broke = Vec::new();
    for seed in from.parse().unwrap()..to.parse().unwrap() {
        println!("BEGIN\t{seed}");
        let done = std::panic::catch_unwind(|| one(seed, steps, &out));
        let wrong = done.unwrap_or_else(|why| {
            let why = (why.downcast_ref::<String>().map(String::as_str))
                .or(why.downcast_ref::<&str>().copied())
                .unwrap_or("?");
            vec![format!("panic: {why}")]
        });
        if wrong.is_empty() {
            println!("FINE\t{seed}");
            let _ = std::fs::remove_dir_all(out.join(format!("{seed}")));
        } else {
            for w in &wrong {
                println!("WRONG\t{seed}\t{}", w.replace('\n', "\n    "));
            }
            broke.push(seed);
        }
    }
    println!("DONE\t{} wrong: {broke:?}", broke.len());
}

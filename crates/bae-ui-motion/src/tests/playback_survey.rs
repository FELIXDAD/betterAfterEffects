//! Preview speed survey (docs/perf.md, 预览速度普查): common content played in
//! the viewer's renderer at 1080p and 4K, 60 fps, every layer moving so every
//! frame draws anew. Release build on a hardware adapter:
//!
//! ```text
//! tools/perf/make_footage.sh            # PNG stills, ProRes and H.264 clips
//! BAE_BENCH_FRAMES=60 cargo test --release -p bae-ui-motion --lib \
//!     tests::playback_survey -- --exact --ignored --nocapture
//! ```
//!
//! `BAE_SURVEY=text,images,…` picks scenes (default all), `BAE_SURVEY_RES=1080`
//! or `4k` one size, `BAE_PERF_FOOTAGE` the footage folder (default
//! `/private/tmp/bae-perf`). Each scene is described in `tools/perf/scenes.md`
//! for AE.

use super::Harness;
use super::playback_4k::{bench_frames, bench_gpu, measure};
use crate::gpu_preview::{PreviewEffects, PreviewSources};
use bae_app::AppBuilder;
use bae_model::{PrimPath, Value};
use serde_json::{Value as Json, json};
use std::path::PathBuf;
use std::sync::Arc;

mod vector_effects;

/// A survey comp and the harness holding it.
struct Survey {
    h: Harness,
    comp: PrimPath,
    size: [u32; 2],
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

fn value(v: Value) -> Json {
    serde_json::to_value(&v).unwrap()
}

impl Survey {
    /// An empty 60 fps, 10 s comp of `size`, with the app's effects, shape
    /// and text renderers.
    fn new(size: [u32; 2]) -> Self {
        let mut h = Harness::new();
        let mut modules = AppBuilder::new();
        modules.add_module(bae_effects::EffectsModule);
        modules
            .register_arc::<dyn bae_render::SourceProvider>(
                bae_vector::SHAPE_PROVIDER,
                Arc::new(bae_vector::render::ShapeProvider::new()),
            )
            .unwrap();
        modules
            .register_arc::<dyn bae_render::SourceProvider>(
                bae_text::TEXT_PROVIDER,
                bae_text::render::TextProvider::shared(),
            )
            .unwrap();
        let mut app = modules.build();
        bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
        h.resources.insert(PreviewEffects(app.registry()));
        h.resources.insert(PreviewSources(app.registry()));
        let comp = h.run(
            "comp.create",
            json!({"name":"Survey","width":size[0],"height":size[1],"fps":60}),
        );
        Survey {
            comp: path(&comp["path"]),
            h,
            size,
        }
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.h.run(id, params)
    }

    fn set(&mut self, path: &PrimPath, attr: &str, v: Value) {
        self.run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value(v)}),
        );
    }

    fn expression(&mut self, path: &PrimPath, attr: &str, source: &str) {
        self.run(
            "attr.set_expression",
            json!({"path": path, "attr": attr, "source": source}),
        );
    }

    fn layer_attr(&mut self, layers: &[PrimPath], attr: &str, v: Value) {
        self.run(
            "layer.set_attr",
            json!({"layers": layers, "attr": attr, "value": value(v)}),
        );
    }

    /// `i` of `n` cells of a grid over the comp: its centre.
    fn cell(&self, i: usize, n: usize) -> [f64; 2] {
        let cols = (n as f64).sqrt().ceil() as usize;
        let rows = n.div_ceil(cols);
        let [w, h] = self.size.map(f64::from);
        [
            (i % cols) as f64 * w / cols as f64 + w / cols as f64 / 2.0,
            (i / cols) as f64 * h / rows as f64 + h / rows as f64 / 2.0,
        ]
    }

    /// 1 at 1080p, 2 at 4K.
    fn k(&self) -> f64 {
        f64::from(self.size[0]) / 1920.0
    }

    /// A turning shape layer (a rectangle, AE's default size for the comp).
    fn shape(&mut self, comp: &PrimPath, i: usize, position: [f64; 2]) -> PrimPath {
        let layer = self.run(
            "layer.create",
            json!({"comp": comp, "name": format!("R{i:04}"), "kind": "shape",
                "shape": "rect", "position": position}),
        );
        let layer = path(&layer["path"]);
        self.expression(&layer, "transform:rotation", &format!("time*120 + {i}"));
        layer
    }

    fn effect(&mut self, layer: &PrimPath, match_name: &str, params: &[(u32, Value)]) -> PrimPath {
        let out = self.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": match_name}),
        );
        let fx = path(&out["effects"][0]);
        for (id, v) in params {
            self.set(&fx, &format!("param:{id:04}"), v.clone());
        }
        fx
    }
}

/// Moving in a small loop around where it is (a position expression).
const WANDER: &str = "value + [Math.sin(time*3 + index)*40, Math.cos(time*2 + index)*30]";

fn footage_dir() -> PathBuf {
    std::env::var_os("BAE_PERF_FOOTAGE")
        .map_or_else(|| PathBuf::from("/private/tmp/bae-perf"), PathBuf::from)
}

/// Imports `name` from the footage folder; its item.
fn import(s: &mut Survey, name: &str) -> PrimPath {
    let file = footage_dir().join(name);
    assert!(
        file.is_file(),
        "{} missing: run tools/perf/make_footage.sh",
        file.display()
    );
    let probed = crate::import::probe(&[file], &crate::import::ImportDefaults::default());
    let out = s.run("item.import", json!({"files": probed.files}));
    path(&out["items"][0])
}

/// Scene 1, Text: 100 one-line layers mixing Chinese and Latin, with a stroke,
/// turning; `animator`: each also with a per-character rotation animator
/// whose range moves.
fn text(s: &mut Survey, animator: bool) {
    let comp = s.comp.clone();
    let size = 28.0 * s.k();
    for i in 0..100 {
        let position = s.cell(i, 100);
        let out = s.run(
            "text.create",
            json!({"comp": comp, "text": format!("动效预览 Motion {i:02}"), "position": position,
                "font_size": size,
                "style": {"font": "Arial", "font_size": size, "fill_color": [1.0, 0.9, 0.3, 1.0],
                    "stroke_color": [0.1, 0.1, 0.4, 1.0], "stroke_width": 2.0 * s.k()}}),
        );
        let layer = path(&out["path"]);
        s.expression(&layer, "transform:rotation", &format!("time*60 + {i}"));
        if animator {
            let out = s.run(
                "text.animate",
                json!({"layers": [layer], "property": "rotation"}),
            );
            let animator = path(&out["animators"][0]);
            s.set(&animator, "animator:rotation", Value::Float(40.0));
            let selector =
                bae_motion::text_animators::selectors_of(&s.h.stage, &animator)[0].clone();
            s.set(&selector, "end", Value::Float(30.0));
            s.expression(&selector, "offset", "(time*80) % 100");
        }
    }
}

/// Scene 2, Images: 100 PNG layers of four sizes, each with a feathered elliptical
/// mask, wandering; `matte`: every other layer is the alpha matte of the one
/// below it.
fn images(s: &mut Survey, matte: bool) {
    images_with(s, matte, Some(30.0));
}

/// [`images`] with masks feathered by `feather` px, or no masks (references).
fn images_with(s: &mut Survey, matte: bool, feather: Option<f64>) {
    let comp = s.comp.clone();
    let stills = [
        ("square", [512.0, 512.0]),
        ("medium", [800.0, 600.0]),
        ("large", [1024.0, 768.0]),
        ("wide", [1280.0, 720.0]),
    ];
    let items: Vec<PrimPath> = stills
        .iter()
        .map(|(n, _)| import(s, &format!("still_{n}.png")))
        .collect();
    let k = s.k();
    let mut layers = Vec::new();
    for i in 0..100 {
        let position = s.cell(i, 100);
        let out = s.run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": items[i % 4], "position": position,
                "index": i}),
        );
        let layer = path(&out["path"]);
        s.set(
            &layer,
            "transform:scale",
            Value::Vec3([25.0 * k, 25.0 * k, 100.0]),
        );
        s.expression(&layer, "transform:position", WANDER);
        let dims = stills[i % 4].1;
        if let Some(feather) = feather {
            let mask = s.run(
                "mask.create",
                json!({"layer": layer, "kind": "ellipse",
                    "position": [dims[0] / 2.0, dims[1] / 2.0],
                    "size": [dims[0] * 0.8, dims[1] * 0.8]}),
            );
            let mask = path(&mask["mask"]);
            s.set(&mask, "feather", Value::Vec2([feather, feather]));
        }
        layers.push(layer);
    }
    if matte {
        for pair in layers.chunks(2) {
            s.run(
                "layer.set_track_matte",
                json!({"layers": [pair[1]], "matte": "alpha", "source": pair[0]}),
            );
        }
    }
}

/// Scene 3, Video: 20 layers of 1080p30 clips, half ProRes, half H.264, wandering
/// and fading.
fn video(s: &mut Survey) {
    let comp = s.comp.clone();
    let items = [import(s, "prores_1080.mov"), import(s, "h264_1080.mp4")];
    let scale = 25.0 * s.k();
    for i in 0..20 {
        let position = s.cell(i, 20);
        let out = s.run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": items[i % 2], "position": position}),
        );
        let layer = path(&out["path"]);
        s.set(
            &layer,
            "transform:scale",
            Value::Vec3([scale, scale, 100.0]),
        );
        s.expression(&layer, "transform:position", WANDER);
        s.expression(
            &layer,
            "transform:opacity",
            &format!("60 + 40*Math.sin(time*2 + {i})"),
        );
    }
}

/// Scene 4, Precomps: 10 precomps (half the comp's size) of 20 turning shapes,
/// scaled and turning outside; `collapse`: Collapse Transformations on.
fn precomps(s: &mut Survey, collapse: bool) {
    let comp = s.comp.clone();
    let inner_size = s.size.map(|v| v / 2);
    for p in 0..10 {
        let inner = s.run(
            "comp.create",
            json!({"name": format!("Inner {p}"), "width": inner_size[0], "height": inner_size[1], "fps": 60}),
        );
        let inner = path(&inner["path"]);
        for i in 0..20 {
            let cols = 5.0;
            let position = [
                (i % 5) as f64 * f64::from(inner_size[0]) / cols + f64::from(inner_size[0]) / 10.0,
                (i / 5) as f64 * f64::from(inner_size[1]) / 4.0 + f64::from(inner_size[1]) / 8.0,
            ];
            let layer = s.shape(&inner, i, position);
            s.set(&layer, "transform:scale", Value::Vec3([20.0, 20.0, 100.0]));
        }
        let position = s.cell(p, 10);
        let out = s.run(
            "layer.create",
            json!({"comp": comp, "kind": "pre_comp", "source": inner, "position": position}),
        );
        let layer = path(&out["path"]);
        s.expression(
            &layer,
            "transform:scale",
            &format!("[40 + 10*Math.sin(time*2 + {p}), 40 + 10*Math.sin(time*2 + {p}), 100]"),
        );
        s.expression(&layer, "transform:rotation", &format!("time*45 + {p}"));
        if collapse {
            s.layer_attr(
                std::slice::from_ref(&layer),
                "collapse_transformation",
                Value::Bool(true),
            );
        }
    }
}

/// Scene 5, Adjustment layers: 50 turning shapes under three adjustment layers
/// (Levels, Curves, Hue/Saturation).
fn adjustment(s: &mut Survey) {
    let comp = s.comp.clone();
    for i in 0..50 {
        let position = s.cell(i, 50);
        s.shape(&comp, i, position);
    }
    let curve = vec![
        0.0, 0.0, 0.0, 0.0, 0.25, 0.15, 0.0, 0.75, 0.85, 0.0, 1.0, 1.0,
    ];
    let effects: [(&str, Vec<(u32, Value)>); 3] = [
        ("ADBE HUE SATURATION", vec![(5, Value::Float(40.0))]),
        ("ADBE CurvesCustom", vec![(1, Value::FloatList(curve))]),
        (
            "ADBE Easy Levels2",
            vec![(4, Value::Float(0.8)), (5, Value::Float(1.3))],
        ),
    ];
    for (match_name, params) in effects {
        let out = s.run(
            "layer.create",
            json!({"comp": comp, "kind": "adjustment", "index": 0}),
        );
        let layer = path(&out["path"]);
        s.effect(&layer, match_name, &params);
    }
}

/// Scene 6, 3D: 50 3D solids in depth, a point light and a moving camera; `dof`:
/// the camera's depth of field on.
fn three_d(s: &mut Survey, dof: bool) {
    let comp = s.comp.clone();
    let k = s.k();
    for i in 0..50 {
        let [x, y] = s.cell(i, 50);
        let out = s.run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "size": [(200.0 * k) as u32, (200.0 * k) as u32],
                "color": [0.2 + (i % 5) as f64 * 0.15, 0.5, 0.9 - (i % 7) as f64 * 0.1, 1.0]}),
        );
        let layer = path(&out["path"]);
        s.layer_attr(std::slice::from_ref(&layer), "three_d", Value::Bool(true));
        s.set(
            &layer,
            "transform:position",
            Value::Vec3([x, y, (i % 10) as f64 * 150.0 * k - 600.0 * k]),
        );
        s.expression(&layer, "transform:rotation_y", &format!("time*40 + {i}"));
    }
    let mut camera = json!({"zoom": 1600.0 * k});
    if dof {
        camera["depth_of_field"] = json!(true);
        camera["aperture"] = json!(60.0 * k);
        camera["focus_distance"] = json!(1600.0 * k);
        camera["blur_level"] = json!(100.0);
    }
    let out = s.run(
        "layer.create",
        json!({"comp": comp, "kind": "camera", "camera": camera, "index": 0}),
    );
    let cam = path(&out["path"]);
    s.expression(
        &cam,
        "transform:position",
        "value + [Math.sin(time*1.5)*300, Math.cos(time)*150, 0]",
    );
    s.run(
        "layer.create",
        json!({"comp": comp, "kind": "light", "light": {"light_type": "point"}, "index": 0}),
    );
}

/// Scene 7, Blending modes: 100 turning shapes cycling through 10 modes;
/// `styles`: 20 of them with a Drop Shadow and a Stroke layer style.
fn blending(s: &mut Survey, styles: bool) {
    blending_with(s, styles, None, Layout::Grid);
}

/// How the layers of [`blending_with`] are laid out.
#[derive(Clone, Copy, PartialEq)]
enum Layout {
    /// A 10 × 10 grid of the default rectangles (which overlap their
    /// neighbours).
    Grid,
    /// The grid, scaled to 20 % so no two layers overlap.
    Apart,
    /// All near the comp's centre, each overlapping the ones before it.
    Stacked,
}

/// [`blending`] with every layer in `only` (references: Normal draws with
/// fixed-function blending, Multiply reads the backdrop), laid out by `layout`.
fn blending_with(s: &mut Survey, styles: bool, only: Option<&str>, layout: Layout) {
    let comp = s.comp.clone();
    let modes = [
        "multiply",
        "screen",
        "overlay",
        "add",
        "difference",
        "soft_light",
        "hard_light",
        "color_dodge",
        "darken",
        "lighten",
    ];
    for i in 0..100 {
        let position = if layout == Layout::Stacked {
            let [w, h] = s.size.map(f64::from);
            [
                w / 2.0 + (i % 10) as f64 * 6.0,
                h / 2.0 + (i / 10) as f64 * 4.0,
            ]
        } else {
            s.cell(i, 100)
        };
        let layer = s.shape(&comp, i, position);
        if layout == Layout::Apart {
            s.set(&layer, "transform:scale", Value::Vec3([20.0, 20.0, 100.0]));
        }
        s.layer_attr(
            std::slice::from_ref(&layer),
            "blend_mode",
            Value::Enum(only.unwrap_or(modes[i % 10]).into()),
        );
        if styles && i % 5 == 0 {
            for style in ["dropShadow", "frameFX"] {
                s.run(
                    "layer.styles",
                    json!({"layers": [layer], "operation": "add", "style": style}),
                );
            }
        }
    }
}

/// Ten precomps of the comp's size over each other, screened, each with five
/// turning shapes; every other one enlarged a little.
fn screen_precomps(s: &mut Survey) {
    let comp = s.comp.clone();
    let [w, h] = s.size;
    for p in 0..10 {
        let inner = s.run(
            "comp.create",
            json!({"name": format!("Inner {p}"), "width": w, "height": h, "fps": 60}),
        );
        let inner = path(&inner["path"]);
        for i in 0..5 {
            let position = s.cell((i * 7 + p * 3) % 40, 40);
            s.shape(&inner, i, position);
        }
        let at = [f64::from(w) / 2.0, f64::from(h) / 2.0];
        let out = s.run(
            "layer.create",
            json!({"comp": comp, "kind": "pre_comp", "source": inner, "position": at}),
        );
        let layer = path(&out["path"]);
        if p % 2 == 1 {
            s.set(
                &layer,
                "transform:scale",
                Value::Vec3([110.0, 110.0, 100.0]),
            );
        }
        s.layer_attr(&[layer], "blend_mode", Value::Enum("screen".into()));
    }
}

/// Scene 8: one effect on 10 turning shapes.
fn effect_layers(s: &mut Survey, match_name: &str, params: &[(u32, Value)]) {
    let comp = s.comp.clone();
    for i in 0..10 {
        let position = s.cell(i, 10);
        let layer = s.shape(&comp, i, position);
        if !match_name.is_empty() {
            s.effect(&layer, match_name, params);
        }
    }
}

/// One clip as large as the comp, a new picture on every frame.
fn playback(s: &mut Survey, name: &str) {
    let comp = s.comp.clone();
    let [w, h] = s.size;
    let item = import(s, &name.replace("{h}", &h.to_string()));
    s.run(
        "layer.create",
        json!({"comp": comp, "kind": "footage", "source": item, "position": [w / 2, h / 2]}),
    );
}

/// `count` turning shapes beside each other.
fn shapes(s: &mut Survey, count: usize) {
    let comp = s.comp.clone();
    let small = 400.0 / (count as f64).sqrt().ceil();
    for i in 0..count {
        let position = s.cell(i, count);
        let layer = s.shape(&comp, i, position);
        s.set(
            &layer,
            "transform:scale",
            Value::Vec3([small, small, 100.0]),
        );
    }
}

/// Ten layers with a Gaussian Blur that changes on every frame: photos inside a
/// turning shape (`matte`), or shapes with a turning Drop Shadow.
fn blurred(s: &mut Survey, matte: bool) {
    let comp = s.comp.clone();
    let photo = matte.then(|| import(s, "still_wide.png"));
    for i in 0..10 {
        let position = s.cell(i, 10);
        let layer = if let Some(photo) = &photo {
            let out = s.run(
                "layer.create",
                json!({"comp": comp, "kind": "footage", "source": photo, "position": position}),
            );
            let layer = path(&out["path"]);
            let scale = 50.0 * s.k();
            s.set(
                &layer,
                "transform:scale",
                Value::Vec3([scale, scale, 100.0]),
            );
            let shape = s.shape(&comp, i, position);
            s.run(
                "layer.set_track_matte",
                json!({"layers": [layer], "matte": "alpha", "source": shape}),
            );
            layer
        } else {
            let layer = s.shape(&comp, i, position);
            let shadow = s.effect(&layer, "ADBE Drop Shadow", &[]);
            s.expression(&shadow, "param:0003", &format!("time*90 + {i}"));
            layer
        };
        let blur = s.effect(&layer, "ADBE Gaussian Blur 2", &[]);
        s.expression(
            &blur,
            "param:0001",
            &format!("20 + 10*Math.sin(time*2 + {i})"),
        );
    }
}

/// The effects of scene 8: label, match name, parameters set off their
/// defaults where those draw nothing.
/// An effect of scene 8: label, match name, parameters.
type CommonEffect = (&'static str, &'static str, Vec<(u32, Value)>);

fn common_effects() -> Vec<CommonEffect> {
    let curve = vec![
        0.0, 0.0, 0.0, 0.0, 0.25, 0.15, 0.0, 0.75, 0.85, 0.0, 1.0, 1.0,
    ];
    vec![
        (
            "fast_box_blur",
            "ADBE Box Blur2",
            vec![(1, Value::Float(10.0))],
        ),
        (
            "levels",
            "ADBE Easy Levels2",
            vec![(4, Value::Float(0.8)), (5, Value::Float(1.3))],
        ),
        (
            "curves",
            "ADBE CurvesCustom",
            vec![(1, Value::FloatList(curve))],
        ),
        ("tint", "ADBE Tint", vec![]),
        ("fractal_noise", "ADBE Fractal Noise", vec![]),
        ("turbulent_displace", "ADBE Turbulent Displace", vec![]),
        ("wave_warp", "ADBE Wave Warp", vec![]),
        ("twirl", "ADBE Twirl", vec![(1, Value::Float(60.0))]),
        ("drop_shadow", "ADBE Drop Shadow", vec![]),
        ("glow", "ADBE Glo2", vec![]),
        ("sharpen", "ADBE Sharpen", vec![(1, Value::Int(50))]),
        (
            "transform",
            "ADBE Geometry2",
            vec![(2, Value::Vec2([30.0, 20.0]))],
        ),
    ]
}

/// Scene 9: effects whose input stays the same: only what is drawn over or
/// after them changes from frame to frame.
fn kept(s: &mut Survey, variant: &str) {
    let comp = s.comp.clone();
    let k = s.k();
    if variant == "lit" {
        let light = s.run("layer.create", json!({"comp": comp, "kind": "light"}));
        s.set(
            &path(&light["path"]),
            "transform:position",
            Value::Vec3([600.0 * k, 200.0 * k, -900.0 * k]),
        );
    }
    for i in 1..=10 {
        let position = s.cell(i - 1, 10);
        let layer = path(
            &s.run(
                "text.create",
                json!({"comp": comp, "text": format!("Title {i}"), "position": position,
                    "style": {"font_size": 60.0 * k, "fill_color": [0.8, 0.9, 0.7, 1.0]}}),
            )["path"],
        );
        match variant {
            "styles" => {
                for style in ["dropShadow", "frameFX"] {
                    s.run(
                        "layer.styles",
                        json!({"layers": [layer], "operation": "add", "style": style}),
                    );
                }
            }
            _ => drop(s.effect(&layer, "ADBE Turbulent Displace", &[])),
        }
        match variant {
            "fading" => s.expression(
                &layer,
                "transform:opacity",
                &format!("60 + 30 * Math.sin(time * 3 + {i})"),
            ),
            "lit" => {
                s.layer_attr(std::slice::from_ref(&layer), "three_d", Value::Bool(true));
                s.set(&layer, "transform:rotation_y", Value::Float(20.0));
            }
            _ => {}
        }
    }
    // Something always moves in front.
    s.shape(&comp, 0, [300.0 * k, 200.0 * k]);
}

type Build = Box<dyn Fn(&mut Survey)>;

/// Every group: (scene, variant, builder).
fn groups() -> Vec<(&'static str, String, Build)> {
    let mut out: Vec<(&'static str, String, Build)> = vec![
        ("text", "stroke".into(), Box::new(|s| text(s, false))),
        ("text", "animator".into(), Box::new(|s| text(s, true))),
        ("images", "mask".into(), Box::new(|s| images(s, false))),
        ("images", "mask+matte".into(), Box::new(|s| images(s, true))),
        (
            "images",
            "no_mask".into(),
            Box::new(|s| images_with(s, false, None)),
        ),
        (
            "images",
            "mask_no_feather".into(),
            Box::new(|s| images_with(s, false, Some(0.0))),
        ),
        ("video", "prores+h264".into(), Box::new(video)),
        (
            "playback",
            "h264".into(),
            Box::new(|s| playback(s, "h264_{h}p60.mp4")),
        ),
        (
            "playback",
            "prores".into(),
            Box::new(|s| playback(s, "prores_{h}p60.mov")),
        ),
        ("shapes", "100".into(), Box::new(|s| shapes(s, 100))),
        ("shapes", "1000".into(), Box::new(|s| shapes(s, 1000))),
        ("mixed", "matte+blur".into(), Box::new(|s| blurred(s, true))),
        (
            "mixed",
            "shadow+blur".into(),
            Box::new(|s| blurred(s, false)),
        ),
        ("precomp", "plain".into(), Box::new(|s| precomps(s, false))),
        (
            "precomp",
            "collapse".into(),
            Box::new(|s| precomps(s, true)),
        ),
        (
            "adjustment",
            "levels+curves+hue".into(),
            Box::new(adjustment),
        ),
        ("3d", "camera+light".into(), Box::new(|s| three_d(s, false))),
        ("3d", "dof".into(), Box::new(|s| three_d(s, true))),
        ("blend", "modes".into(), Box::new(|s| blending(s, false))),
        (
            "blend",
            "modes+styles".into(),
            Box::new(|s| blending(s, true)),
        ),
        (
            "blend",
            "all_normal".into(),
            Box::new(|s| blending_with(s, false, Some("normal"), Layout::Grid)),
        ),
        (
            "blend",
            "all_multiply".into(),
            Box::new(|s| blending_with(s, false, Some("multiply"), Layout::Grid)),
        ),
        (
            "blend",
            "all_screen".into(),
            Box::new(|s| blending_with(s, false, Some("screen"), Layout::Grid)),
        ),
        ("blend", "screen_precomps".into(), Box::new(screen_precomps)),
        (
            "blend",
            "modes_stacked".into(),
            Box::new(|s| blending_with(s, false, None, Layout::Stacked)),
        ),
        (
            "blend",
            "modes_apart".into(),
            Box::new(|s| blending_with(s, false, None, Layout::Apart)),
        ),
        (
            "blend",
            "normal_apart".into(),
            Box::new(|s| blending_with(s, false, Some("normal"), Layout::Apart)),
        ),
        (
            "effects",
            "none".into(),
            Box::new(|s| effect_layers(s, "", &[])),
        ),
        ("kept", "fading".into(), Box::new(|s| kept(s, "fading"))),
        ("kept", "lit".into(), Box::new(|s| kept(s, "lit"))),
        ("kept", "styles".into(), Box::new(|s| kept(s, "styles"))),
    ];
    for (label, match_name, params) in common_effects() {
        out.push((
            "effects",
            label.into(),
            Box::new(move |s| effect_layers(s, match_name, &params)),
        ));
    }
    out
}

#[test]
#[ignore = "hardware preview survey"]
fn playback_survey() {
    let frames = bench_frames();
    let gpu = bench_gpu();
    let scenes = std::env::var("BAE_SURVEY").ok();
    let picked = |scene: &str, variant: &str| {
        scenes.as_deref().is_none_or(|list| {
            list.split(',')
                .any(|w| w == scene || w == format!("{scene}:{variant}"))
        })
    };
    let sizes: Vec<(&str, [u32; 2])> = match std::env::var("BAE_SURVEY_RES").as_deref() {
        Ok("1080") => vec![("1080", [1920, 1080])],
        Ok("4k") => vec![("4k", [3840, 2160])],
        _ => vec![("1080", [1920, 1080]), ("4k", [3840, 2160])],
    };
    for (scene, variant, build) in groups() {
        if !picked(scene, &variant) {
            continue;
        }
        for (res, size) in &sizes {
            let mut s = Survey::new(*size);
            build(&mut s);
            let shot = std::env::var_os("BAE_SURVEY_SHOT")
                .map(|d| PathBuf::from(d).join(format!("{scene}-{variant}-{res}.png")));
            let m = measure(&gpu, &s.h, &s.comp, *size, 30, frames, shot.as_deref());
            println!("scene={scene} variant={variant} res={res} frames={frames} {m}");
        }
    }
}

//! A sequence drawn: its tracks, a transition between two clips, one sequence in
//! another and in a comp, an adjustment layer, and masks that come after the effects.

use bae_model::{FrameRate, PrimPath, Time, Value};
use bae_render::fixture::{SceneBuilder, rect_path};
use bae_render::{AnimEvaluator, CompEvaluator, OutputAlpha, RenderRequest, Renderer};

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn word(v: &str) -> Value {
    Value::Enum(v.into())
}

/// 64 × 36 at 25 frames a second.
struct Scene(SceneBuilder);

impl Scene {
    fn new() -> Self {
        let mut scene = Scene(SceneBuilder::new());
        for (name, color) in [
            ("red", [1.0, 0.0, 0.0, 1.0]),
            ("green", [0.0, 1.0, 0.0, 1.0]),
            ("blue", [0.0, 0.0, 1.0, 1.0]),
            ("white", [1.0; 4]),
        ] {
            let size = [("width", Value::Int(64)), ("height", Value::Int(36))];
            let own = [
                ("kind", word("solid")),
                ("solid_color", Value::Color(color)),
            ];
            scene.prim(&format!("/{name}"), "Asset", &[size, own].concat());
        }
        scene.sequence("/cut");
        scene
    }

    fn prim(&mut self, path: &str, kind: &str, attrs: &[(&str, Value)]) {
        let at = self.0.prim(path, kind).unwrap();
        for (attr, value) in attrs {
            self.0.set(&at, attr, value.clone()).unwrap();
        }
    }

    fn sequence(&mut self, path: &str) {
        let rate = ("frame_rate", Value::FrameRate(FrameRate::FPS_25));
        let size = [("width", Value::Int(64)), ("height", Value::Int(36)), rate];
        self.prim(path, "Sequence", &size);
        for track in ["v1", "v2"] {
            self.prim(&format!("{path}/{track}"), "Track", &[]);
        }
    }

    fn clip(&mut self, path: &str, source: &str, (start, end): (f64, f64), more: &[(&str, Value)]) {
        let attrs = [
            ("source", Value::PrimRef(p(source))),
            ("anchor", Value::Time(s(start))),
            ("tail", Value::Time(s(end - start))),
        ];
        self.prim(path, "Clip", &[&attrs, more].concat());
    }

    fn transition(&mut self, path: &str, name: &str, before: f64, after: f64) {
        let attrs = [
            ("match_name", Value::String(name.into())),
            ("before", Value::Time(s(before))),
            ("after", Value::Time(s(after))),
        ];
        self.prim(path, "Transition", &attrs);
    }
}

/// What is seen of `path` at some times: `pixel(time, x, y)`, premultiplied.
fn draw(scene: Scene, path: &str) -> Option<impl FnMut(f64, usize, usize) -> [u8; 4]> {
    let mut renderer = Renderer::new(bae_gpu::testing::shared_context()?);
    let mut registry = bae_model::EffectRegistry::new();
    bae_effects::register(&mut registry, renderer.effects_mut());
    let (stage, path) = (scene.0.into_stage(), p(path));
    let mut evaluator = AnimEvaluator::new(None);
    Some(move |time: f64, x: usize, y: usize| {
        let comp = evaluator.evaluate(&stage, &path, s(time)).unwrap();
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        let image = renderer
            .read_rgba8(&frame, OutputAlpha::Premultiplied)
            .unwrap();
        let i = (y * image.width as usize + x) * 4;
        image.data[i..i + 4].try_into().unwrap()
    })
}

#[track_caller]
fn near(got: [u8; 4], want: [u8; 4]) {
    let off = got.iter().zip(want).map(|(a, b)| a.abs_diff(b)).max();
    assert!(off <= Some(2), "{got:?} is not {want:?}");
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// Red, then green with a second of dissolve around the cut; blue above, half as large.
fn film(transition: &str) -> Scene {
    let mut scene = Scene::new();
    scene.clip("/cut/v1/a", "/red", (0.0, 1.0), &[]);
    scene.clip("/cut/v1/b", "/green", (1.0, 2.0), &[]);
    scene.transition("/cut/v1/b/transition_in", transition, 0.48, 0.52);
    let half = [("transform:scale", Value::Vec2([50.0, 50.0]))];
    scene.clip("/cut/v2/top", "/blue", (1.6, 2.0), &half);
    scene
}

#[test]
fn tracks_and_a_dissolve() {
    // One that BAE does not have is a dissolve.
    for name in ["ADBE Cross Dissolve New", "ADBE Nobody Has This"] {
        let Some(mut at) = draw(film(name), "/cut") else {
            return;
        };
        near(at(0.2, 5, 5), RED);
        near(at(0.52, 5, 5), RED);
        // Twelve frames of twenty-five are behind.
        near(at(1.0, 5, 5), [133, 122, 0, 255]);
        near(at(1.8, 5, 5), GREEN);
        near(at(1.8, 32, 18), BLUE);
        near(at(2.0, 5, 5), [0; 4]);
    }
}

#[test]
fn from_nothing_and_to_nothing() {
    let mut scene = Scene::new();
    scene.clip("/cut/v1/below", "/blue", (0.0, 4.0), &[]);
    scene.clip("/cut/v2/a", "/red", (1.0, 3.0), &[]);
    scene.transition(
        "/cut/v2/a/transition_in",
        "ADBE Cross Dissolve New",
        0.0,
        1.0,
    );
    scene.transition(
        "/cut/v2/a/transition_out",
        "ADBE Cross Dissolve New",
        1.0,
        0.0,
    );
    let Some(mut at) = draw(scene, "/cut") else {
        return;
    };
    near(at(1.0, 5, 5), BLUE);
    near(at(1.2, 5, 5), [51, 0, 204, 255]);
    near(at(2.2, 5, 5), [204, 0, 51, 255]);
    near(at(3.0, 5, 5), BLUE);
}

/// The same picture through another sequence and through a comp.
#[test]
fn one_in_another() {
    const NAME: &str = "ADBE Cross Dissolve New";
    let mut scene = film(NAME);
    let size = [("width", Value::Int(64)), ("height", Value::Int(36))];
    let times = [
        ("frame_rate", Value::FrameRate(FrameRate::FPS_25)),
        ("duration", Value::Time(s(4.0))),
    ];
    scene.prim("/comp", "Comp", &[size, times].concat());
    scene.prim("/comp/layers", "Folder", &[]);
    let middle = Value::Vec3([32.0, 18.0, 0.0]);
    let layer = [
        ("kind", word("pre_comp")),
        ("source", Value::PrimRef(p("/cut"))),
        ("start_time", Value::Time(s(1.0))),
        ("in_point", Value::Time(s(1.0))),
        ("out_point", Value::Time(s(3.0))),
        ("transform:position", middle.clone()),
        ("transform:anchor_point", middle),
    ];
    scene.prim("/comp/layers/edit", "Layer", &layer);
    let (Some(mut at), Some(mut comp)) = (draw(film(NAME), "/cut"), draw(scene, "/comp")) else {
        return;
    };
    let mut scene = film(NAME);
    scene.sequence("/outer");
    scene.clip("/outer/v1/cut", "/cut", (1.0, 3.0), &[]);
    let mut outer = draw(scene, "/outer").unwrap();
    for time in [0.2, 1.0, 1.4, 1.8] {
        for (x, y) in [(5, 5), (32, 18)] {
            let want = at(time, x, y);
            near(outer(time + 1.0, x, y), want);
            near(comp(time + 1.0, x, y), want);
        }
    }
    near(outer(0.5, 5, 5), [0; 4]);
}

#[test]
fn an_adjustment_layer_is_for_all_below() {
    let mut scene = Scene::new();
    let size = [
        ("width", Value::Int(64)),
        ("height", Value::Int(36)),
        ("kind", word("adjustment")),
    ];
    scene.prim("/adjust", "Asset", &size);
    scene.clip("/cut/v1/a", "/red", (0.0, 1.0), &[]);
    scene.clip("/cut/v2/look", "/adjust", (0.4, 1.0), &[]);
    scene.prim("/cut/v2/look/effects", "Folder", &[]);
    let invert = [("match_name", Value::String("ADBE Invert".into()))];
    scene.prim("/cut/v2/look/effects/fx", "Effect", &invert);
    let Some(mut at) = draw(scene, "/cut") else {
        return;
    };
    near(at(0.2, 5, 5), RED);
    near(at(0.6, 5, 5), [0, 255, 255, 255]);
}

/// Blurred first and then cut: the edge of the mask is sharp.
#[test]
fn a_mask_cuts_what_the_effects_made() {
    let mut scene = Scene::new();
    scene.clip("/cut/v1/a", "/white", (0.0, 1.0), &[]);
    scene.prim("/cut/v1/a/effects", "Folder", &[]);
    let blur = [
        ("match_name", Value::String("ADBE Gaussian Blur 2".into())),
        ("param:0001", Value::Float(20.0)),
        ("param:0003", Value::Bool(true)),
    ];
    scene.prim("/cut/v1/a/effects/fx", "Effect", &blur);
    scene.prim("/cut/v1/a/masks", "Folder", &[]);
    let half = Value::Bezier(std::sync::Arc::new(rect_path(0.0, 0.0, 32.0, 36.0)));
    scene.prim("/cut/v1/a/masks/m", "Mask", &[("path", half)]);
    let Some(mut at) = draw(scene, "/cut") else {
        return;
    };
    near(at(0.2, 30, 18), [255; 4]);
    near(at(0.2, 33, 18), [0; 4]);
}

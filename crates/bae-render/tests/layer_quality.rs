//! The Quality switch at Draft and Wireframe, and what of a pre-comp layer's switches reaches the
//! layers in it (nothing), against After Effects 26.2.1.

use bae_model::{FrameRate, PrimPath, Time, Value};
use bae_render::fixture::{SceneBuilder, rect_path};
use bae_render::{
    AnimEvaluator, CompEvaluator as _, LayerContent, LayerSwitchUse, OutputAlpha, RenderPurpose,
    RenderRequest, Renderer, SwitchUse,
};

const W: usize = 120;
const H: usize = 80;

struct Scene {
    b: SceneBuilder,
    comp: PrimPath,
}

impl Scene {
    fn new() -> Self {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp(
                "main",
                W as u32,
                H as u32,
                FrameRate::FPS_30,
                Time::ONE_SECOND,
            )
            .unwrap();
        Scene { b, comp }
    }

    /// A green solid of 40 × 30 in the middle, turned by 20°, at `quality`.
    fn tilted(&mut self, quality: &str) -> PrimPath {
        let comp = self.comp.clone();
        self.solid(&comp, quality)
    }

    fn solid(&mut self, comp: &PrimPath, quality: &str) -> PrimPath {
        let l = self
            .b
            .solid_layer(comp, "tilted", [0.0, 1.0, 0.0, 1.0], [40, 30], [0.0, 0.0])
            .unwrap();
        let center = Value::Vec3([20.0, 15.0, 0.0]);
        self.set(&l, "transform:anchor_point", center);
        self.set(&l, "transform:position", Value::Vec3([60.0, 40.0, 0.0]));
        self.set(&l, "transform:rotation", Value::Float(20.0));
        self.set(&l, "quality", Value::Enum(quality.into()));
        l
    }

    fn set(&mut self, l: &PrimPath, attr: &str, v: Value) {
        self.b.set(l, attr, v).unwrap();
    }

    fn effect(&mut self, l: &PrimPath, name: &str) -> PrimPath {
        self.b.prim(&format!("{l}/effects"), "Folder").unwrap();
        let fx = self.b.prim(&format!("{l}/effects/fx"), "Effect").unwrap();
        self.set(&fx, "match_name", Value::String(name.into()));
        fx
    }

    fn draw(&self, r: &mut Renderer, purpose: RenderPurpose) -> Vec<[u8; 4]> {
        let mut eval = AnimEvaluator::new(None).with_purpose(purpose);
        let rc = eval
            .evaluate(self.b.stage(), &self.comp, Time::ZERO)
            .unwrap();
        let request = RenderRequest {
            purpose,
            ..RenderRequest::default()
        };
        let frame = r.render_frame(&rc, &request).unwrap();
        let image = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        image.data.as_chunks::<4>().0.to_vec()
    }

    /// How many effects are drawn on the layers of the nested comp.
    fn effects_inside(&self) -> usize {
        let mut eval = AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview);
        let time = Time::ZERO;
        let rc = eval.evaluate(self.b.stage(), &self.comp, time).unwrap();
        let of = |layers: &[bae_render::RenderLayer]| {
            layers.iter().map(|l| l.effects.len()).sum::<usize>()
        };
        let nested = rc.layers.iter().filter_map(|l| match &l.content {
            LayerContent::Comp(c) => Some(of(&c.layers)),
            _ => None,
        });
        of(&rc.layers) + nested.sum::<usize>()
    }

    fn view(&self, r: &mut Renderer) -> Vec<[u8; 4]> {
        self.draw(r, RenderPurpose::Preview)
    }
}

fn soft(p: &[[u8; 4]]) -> usize {
    p.iter().filter(|p| (1..255).contains(&p[3])).count()
}

fn inked(p: &[[u8; 4]]) -> usize {
    p.iter().filter(|p| p[3] > 0).count()
}

#[test]
fn draft_has_no_soft_edges() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    for (three_d, masked) in [(false, false), (true, false), (false, true)] {
        let mut s = Scene::new();
        let l = s.tilted("draft");
        if three_d {
            s.set(&l, "three_d", Value::Bool(true));
            s.set(&l, "transform:rotation_y", Value::Float(50.0));
        }
        if masked {
            let mut shape = rect_path(0.0, 0.0, 0.0, 0.0);
            shape.vertices = vec![[4.0, 6.0], [38.0, 0.0], [36.0, 26.0], [0.0, 30.0]];
            s.b.mask(&l, "m", shape, "add").unwrap();
        }
        let draft = s.view(&mut r);
        assert!(inked(&draft) > 300);
        assert_eq!(soft(&draft), 0, "3D {three_d}, masked {masked}");
        let best = s.draw(&mut r, RenderPurpose::Final);
        assert!(soft(&best) > 20, "an export at Best Settings is smooth");
        s.set(&l, "transform:opacity", Value::Float(40.0));
        let faint = s.view(&mut r);
        assert!(faint.iter().all(|p| p[3] == 0 || p[3].abs_diff(102) <= 1));
    }
}

/// The box and its diagonals, white and opaque whatever the layer is; no diagonals in 3D.
#[test]
fn a_wireframe_is_a_crossed_box() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    let mut s = Scene::new();
    let comp = s.comp.clone();
    let l = s.tilted("wireframe");
    let lines = s.view(&mut r);
    assert!(lines.iter().all(|p| p[3] == 0 || *p == [255; 4]));
    let at = |p: &[[u8; 4]], x: usize, y: usize| p[y * W + x] != [0; 4];
    assert!(at(&lines, 60, 40), "the diagonals meet in the middle");
    // AE's has 221 pixels, of lines drawn from corner to corner.
    let count = inked(&lines);
    assert!((190..=250).contains(&count), "{count}");
    let best = s.draw(&mut r, RenderPurpose::Final);
    assert!(inked(&best) > 1100, "whole at Best Settings");

    // Neither its opacity, blending mode, effects switch nor being an adjustment layer matters.
    s.set(&l, "transform:opacity", Value::Float(50.0));
    s.set(&l, "blend_mode", Value::Enum("multiply".into()));
    s.set(&l, "adjustment_layer", Value::Bool(true));
    assert_eq!(s.view(&mut r), lines);

    // In 3D the outline alone.
    s.set(&l, "three_d", Value::Bool(true));
    s.set(&l, "transform:rotation_y", Value::Float(50.0));
    let outline = s.view(&mut r);
    assert!(inked(&outline) > 60 && !at(&outline, 60, 40));

    // Masked, the box of the mask.
    s.set(&l, "three_d", Value::Bool(false));
    let shape = rect_path(0.0, 0.0, 20.0, 30.0);
    s.b.mask(&l, "m", shape, "add").unwrap();
    let half = s.view(&mut r);
    assert!(inked(&half) + 40 < count);

    // As a track matte it is the layer it is.
    let mut filled = false;
    let mut fill = |quality: &str| {
        s.set(&l, "quality", Value::Enum(quality.into()));
        s.set(&l, "enabled", Value::Bool(false));
        s.set(&l, "adjustment_layer", Value::Bool(false));
        s.set(&l, "transform:opacity", Value::Float(100.0));
        if !filled {
            filled = true;
            let under =
                s.b.solid_layer(&comp, "fill", [1.0; 4], [W as u32, H as u32], [0.0, 0.0])
                    .unwrap();
            s.set(&under, "track_matte", Value::Enum("alpha".into()));
            s.set(&under, "track_matte_layer", Value::PrimRef(l.clone()));
        }
        s.view(&mut r)
    };
    let (wire, best) = (fill("wireframe"), fill("best"));
    assert!(inked(&best) > 500 && wire == best);
}

/// The layers in a comp go by their own switches; a pre-comp layer's are of its own picture, and
/// collapsed it has none.
#[test]
fn nothing_is_handed_down_to_nested_layers() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    let mut s = Scene::new();
    let rate = FrameRate::FPS_30;
    let inner =
        s.b.comp("inner", W as u32, H as u32, rate, Time::ONE_SECOND)
            .unwrap();
    let deep = s.solid(&inner, "best");
    s.effect(&deep, "ADBE Gaussian Blur 2");
    let main = s.comp.clone();
    let pre = s.b.layer(&main, "pre", "pre_comp", Some(&inner)).unwrap();
    let smooth = s.view(&mut r);
    assert!(soft(&smooth) > 20);
    for collapsed in [false, true] {
        s.set(&pre, "collapse_transformation", Value::Bool(collapsed));
        for quality in ["draft", "best"] {
            s.set(&pre, "quality", Value::Enum(quality.into()));
            s.set(&pre, "effects_enabled", Value::Bool(quality == "best"));
            assert_eq!(s.view(&mut r), smooth, "{quality}, collapsed {collapsed}");
            assert_eq!(s.effects_inside(), 1, "{quality}, collapsed {collapsed}");
        }
        s.set(&pre, "quality", Value::Enum("wireframe".into()));
        let shown = s.view(&mut r);
        if collapsed {
            assert_eq!(shown, smooth);
        } else {
            // The box of the comp.
            assert_eq!([shown[0], shown[W * H - 1]], [[255; 4]; 2]);
            assert_eq!(shown[20 * W + 60], [0; 4]);
        }
        s.set(&pre, "quality", Value::Enum("best".into()));
        s.set(&deep, "quality", Value::Enum("draft".into()));
        assert_eq!(soft(&s.view(&mut r)), 0, "the inner layer's own");
        s.set(&deep, "quality", Value::Enum("best".into()));
    }
}

/// Render Settings ▸ Quality, Effects, Solo Switches and Guide Layers, each against AE's render
/// queue: they are for nested layers too, but a guide layer in a nested comp is never drawn.
#[test]
fn the_export_settings_for_the_layers_switches() {
    let rate = FrameRate::FPS_30;
    let mut s = Scene::new();
    let main = s.comp.clone();
    let inner =
        s.b.comp("inner", W as u32, H as u32, rate, Time::ONE_SECOND)
            .unwrap();
    let pre = s.b.layer(&main, "pre", "pre_comp", Some(&inner)).unwrap();
    s.set(&pre, "solo", Value::Bool(true));
    let white = s.b.solid_asset("white", [1.0; 4], 10, 10).unwrap();
    for comp in [&main, &inner] {
        let mut add = |name: &str| s.b.layer(comp, name, "solid", Some(&white)).unwrap();
        let [soloed, plain, guide] = ["soloed", "plain", "guide"].map(&mut add);
        s.set(&guide, "guide", Value::Bool(true));
        s.set(&soloed, "quality", Value::Enum("draft".into()));
        for l in [&soloed, &guide] {
            s.set(l, "solo", Value::Bool(true));
        }
        for (l, on) in [(&soloed, true), (&plain, false)] {
            let fx = s.effect(l, "ADBE Fill");
            s.set(&fx, "enabled", Value::Bool(on));
        }
        s.set(&plain, "effects_enabled", Value::Bool(false));
    }
    // Of the layers drawn in the comp and in the one in it: quality and effects on.
    let read = |set: LayerSwitchUse| {
        let mut eval = AnimEvaluator::new(None);
        eval.set_layer_switches(set);
        let rc = eval.evaluate(s.b.stage(), &main, Time::ZERO).unwrap();
        let drawn = |layers: &[bae_render::RenderLayer]| {
            let mut out = Vec::new();
            for l in layers.iter().filter(|l| l.active && l.visible) {
                if let LayerContent::Comp(_) = l.content {
                    continue;
                }
                let name = l.path.name().to_owned();
                let fx = l.effects.iter().filter(|e| e.enabled).count();
                out.push(format!("{name} {} {fx}", l.quality.as_str()));
            }
            out.sort();
            out.join(", ")
        };
        let nested = rc.layers.iter().find_map(|l| match &l.content {
            LayerContent::Comp(c) => Some(drawn(&c.layers)),
            _ => None,
        });
        [drawn(&rc.layers), nested.unwrap()]
    };
    let same = |text: &str| [text; 2].map(str::to_owned);
    assert_eq!(read(LayerSwitchUse::BEST), same("soloed best 1"));
    assert_eq!(read(LayerSwitchUse::DRAFT), same("soloed draft 1"));
    assert_eq!(
        read(LayerSwitchUse::CURRENT),
        ["guide best 0, soloed draft 1", "soloed draft 1"].map(str::to_owned)
    );
    let heard = |set: LayerSwitchUse| {
        let mut eval = AnimEvaluator::new(None);
        eval.set_layer_switches(set);
        eval.guides_count()
    };
    let sets = [LayerSwitchUse::BEST, LayerSwitchUse::CURRENT];
    assert_eq!(sets.map(heard), [false, true], "their sound");
    let set = LayerSwitchUse {
        solo: false,
        effects: SwitchUse::Checked,
        ..LayerSwitchUse::BEST
    };
    assert_eq!(read(set), same("plain best 1, soloed best 1"));
    let set = LayerSwitchUse {
        effects: SwitchUse::Off,
        ..LayerSwitchUse::BEST
    };
    assert_eq!(read(set), same("soloed best 0"));
}

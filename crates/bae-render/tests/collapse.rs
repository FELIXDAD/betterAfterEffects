//! Pre-comps with Collapse Transformations on and 3D layers (AE-CMP-053,
//! AE-CMP-424): where and in which colour AE 26.2.1 (Classic 3D) draws them,
//! from frames it rendered of the same 480 × 270 comps.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, FrameRate, PrimPath, Time, Value};
use bae_render::fixture::{SceneBuilder, rect_path};
use bae_render::{
    AnimEvaluator, CompEvaluator, Effect, EffectParams, EncodeContext, GpuImage, IRect,
    OutputAlpha, RenderError, RenderRequest, Renderer,
};

/// Layer attributes besides the defaults.
type Attrs<'a> = &'a [(&'a str, Value)];
/// A case: its name, the pre-comp layer's attributes and AE's bounds.
type Case = (&'static str, Vec<(&'static str, Value)>, [usize; 4]);

fn v3(x: f64, y: f64, z: f64) -> Value {
    Value::Vec3([x, y, z])
}

struct Scene {
    b: SceneBuilder,
    main: PrimPath,
}

const WHITE: [f64; 4] = [1.0; 4];
const CYAN: [f64; 4] = [0.0, 1.0, 1.0, 1.0];

impl Scene {
    fn new() -> Self {
        let mut b = SceneBuilder::new();
        let main = b
            .comp("main", 480, 270, FrameRate::FPS_25, Time::ONE_SECOND)
            .unwrap();
        Self { b, main }
    }

    fn comp(&mut self, name: &str) -> PrimPath {
        self.b
            .comp(name, 200, 160, FrameRate::FPS_25, Time::ONE_SECOND)
            .unwrap()
    }

    fn set(&mut self, layer: &PrimPath, attrs: Attrs<'_>) {
        for (attr, value) in attrs {
            self.b.set(layer, attr, value.clone()).unwrap();
        }
    }

    /// A solid below the layers of `comp`, its centre at `at`; 3D when a
    /// depth or rotation is given.
    fn solid(
        &mut self,
        comp: &PrimPath,
        name: &str,
        color: [f64; 4],
        size: [u32; 2],
        at: [f64; 3],
        attrs: Attrs<'_>,
    ) -> PrimPath {
        let name = format!("{}_{name}", comp.name());
        let l = self
            .b
            .solid_layer(comp, &name, color, size, [0.0, 0.0])
            .unwrap();
        self.set(&l, &[("transform:position", v3(at[0], at[1], at[2]))]);
        self.set(&l, attrs);
        l
    }

    /// The pre-comp `inner` collapsed into `comp`, below its layers.
    fn collapsed(&mut self, comp: &PrimPath, inner: &PrimPath, attrs: Attrs<'_>) -> PrimPath {
        let l = self.b.layer(comp, "pre", "pre_comp", Some(inner)).unwrap();
        self.set(
            &l,
            &[
                ("collapse_transformation", Value::Bool(true)),
                ("transform:anchor_point", v3(100.0, 80.0, 0.0)),
                ("transform:position", v3(200.0, 120.0, 0.0)),
            ],
        );
        self.set(&l, attrs);
        l
    }

    /// The pre-comp most cases use: a solid at z 80, turned 35° about y.
    fn one(&mut self) -> PrimPath {
        let c = self.comp("one");
        self.turned(&c);
        c
    }

    fn turned(&mut self, comp: &PrimPath) {
        self.solid(
            comp,
            "s",
            WHITE,
            [100, 60],
            [110.0, 70.0, 80.0],
            &[THREE_D, ("transform:rotation_y", Value::Float(35.0))],
        );
    }

    fn camera(&mut self, comp: &PrimPath, at: [f64; 3], towards: [f64; 3]) {
        let zoom = bae_render::camera::Camera::default_for(480, 270, 1.0).zoom;
        let c = self.b.layer(comp, "cam", "camera", None).unwrap();
        self.set(
            &c,
            &[
                ("camera:type", Value::Enum("two_node".into())),
                ("camera:zoom", Value::Float(zoom)),
                ("transform:position", v3(at[0], at[1], at[2])),
                (
                    "transform:point_of_interest",
                    v3(towards[0], towards[1], towards[2]),
                ),
            ],
        );
    }

    /// The camera of the cases with one: beside and above, close.
    fn aside(&mut self) {
        let main = self.main.clone();
        self.camera(&main, [320.0, 60.0, -500.0], [240.0, 135.0, 0.0]);
    }

    fn light(&mut self, comp: &PrimPath, at: [f64; 3]) {
        let l = self.b.layer(comp, "light", "light", None).unwrap();
        self.set(
            &l,
            &[
                ("light:type", Value::Enum("point".into())),
                ("transform:position", v3(at[0], at[1], at[2])),
            ],
        );
    }

    /// The solid at z 60 behind or in front of the pre-comp's.
    fn wall(&mut self) {
        let main = self.main.clone();
        self.solid(
            &main,
            "wall",
            CYAN,
            [200, 200],
            [240.0, 135.0, 60.0],
            &[THREE_D],
        );
    }

    fn effect(&mut self, layer: &PrimPath, id: &str) {
        self.b
            .prim(&format!("{}/effects", layer.as_str()), "Folder")
            .unwrap();
        let fx = self
            .b
            .prim(&format!("{}/effects/fx", layer.as_str()), "Effect")
            .unwrap();
        self.set(&fx, &[("match_name", Value::String(id.into()))]);
    }

    fn draw(self, r: &mut Renderer) -> Frame {
        self.draw_at(r, Time::ZERO)
    }

    fn draw_at(self, r: &mut Renderer, time: Time) -> Frame {
        let stage = self.b.into_stage();
        let rc = AnimEvaluator::new(None)
            .evaluate(&stage, &self.main, time)
            .unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::full()).unwrap();
        let img = r.read_rgba8(&frame, OutputAlpha::Premultiplied).unwrap();
        Frame {
            w: img.width as usize,
            data: img.data,
        }
    }
}

const THREE_D: (&str, Value) = ("three_d", Value::Bool(true));

struct Frame {
    w: usize,
    data: Vec<u8>,
}

impl Frame {
    fn px(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.w + x) * 4;
        self.data[i..i + 3].try_into().unwrap()
    }

    /// `[left, top, right, bottom]` of the pixels `is` holds for.
    fn bounds(&self, is: impl Fn([u8; 3]) -> bool) -> [usize; 4] {
        let mut out = [usize::MAX, usize::MAX, 0, 0];
        for i in 0..self.data.len() / 4 {
            let (x, y) = (i % self.w, i / self.w);
            if is(self.px(x, y)) {
                out = [
                    out[0].min(x),
                    out[1].min(y),
                    out[2].max(x + 1),
                    out[3].max(y + 1),
                ];
            }
        }
        out
    }
}

fn white(p: [u8; 3]) -> bool {
    p.iter().all(|&c| c > 127)
}

#[track_caller]
fn at(got: [usize; 4], ae: [usize; 4], what: &str) {
    assert!(
        got.iter().zip(ae).all(|(g, a)| g.abs_diff(a) <= 1),
        "{what}: {got:?}, AE {ae:?}"
    );
}

#[track_caller]
fn color(got: [u8; 3], ae: [u8; 3], what: &str) {
    assert!(
        got.iter().zip(ae).all(|(g, a)| g.abs_diff(a) <= 2),
        "{what}: {got:?}, AE {ae:?}"
    );
}

fn renderer() -> Option<Renderer> {
    let gpu = bae_gpu::testing::shared_context();
    if gpu.is_none() {
        eprintln!("no GPU adapter; skipping");
    }
    let mut r = Renderer::new(gpu?);
    for yellow in [false, true] {
        r.effects_mut().register(Arc::new(TestEffect {
            yellow,
            def: EffectDef {
                match_name: if yellow { YELLOW } else { COPY }.into(),
                name: "Test".into(),
                category: String::new(),
                plugin: None,
                params: Vec::new(),
                thread_safe: true,
                gpu: true,
            },
        }));
    }
    Some(r)
}

/// An effect that changes nothing.
const COPY: &str = "test.copy";
/// An effect that turns everything yellow.
const YELLOW: &str = "test.yellow";

struct TestEffect {
    yellow: bool,
    def: EffectDef,
}

impl Effect for TestEffect {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if !self.yellow {
            return Ok(input.clone());
        }
        let out = ctx.allocate(output_roi, input.pixel_scale)?;
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test.yellow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 1.0,
                            g: 1.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        Ok(out)
    }
}

/// The pre-comp layer's 2D transform places its 3D layers, which the comp's
/// camera sees; with its 3D switch on or off, and never the pre-comp's camera.
#[test]
fn layers_of_a_2d_pre_comp_are_seen_by_this_comps_camera() {
    let Some(mut r) = renderer() else { return };
    let rotation = |v: f64| ("transform:rotation", Value::Float(v));
    let scale = ("transform:scale", v3(150.0, 80.0, 100.0));
    let cases: [(Case, bool); 5] = [
        (("as it is", vec![], [179, 84, 250, 140]), false),
        (("3D switch", vec![THREE_D], [179, 84, 250, 140]), false),
        (
            ("rotated", vec![rotation(15.0)], [176, 82, 258, 151]),
            false,
        ),
        (("scaled", vec![scale], [166, 91, 274, 136]), false),
        (("camera", vec![rotation(15.0)], [180, 51, 273, 146]), true),
    ];
    for ((name, attrs, ae), camera) in cases {
        for inner_camera in [false, true] {
            let mut s = Scene::new();
            let (main, one) = (s.main.clone(), s.one());
            if inner_camera {
                s.camera(&one, [40.0, 40.0, -300.0], [100.0, 80.0, 0.0]);
            }
            if camera {
                s.aside();
            }
            s.collapsed(&main, &one, &attrs);
            let frame = s.draw(&mut r);
            at(
                frame.bounds(white),
                ae,
                &format!("{name}, camera in the pre-comp: {inner_camera}"),
            );
        }
    }
}

/// Collapsed pre-comps in collapsed pre-comps, 2D and 3D.
#[test]
fn nested_collapsed_pre_comps() {
    let Some(mut r) = renderer() else { return };
    let turn = |axis: &'static str, v: f64| (axis, Value::Float(v));
    let here = ("transform:position", v3(100.0, 80.0, 0.0));
    let cases = [
        (
            "3D of 2D of 3D",
            vec![here.clone(), turn("transform:rotation", 20.0)],
            vec![THREE_D, turn("transform:rotation_y", 40.0)],
            [261, 52, 292, 158],
        ),
        (
            "2D of 3D of 3D",
            vec![
                THREE_D,
                ("transform:position", v3(100.0, 80.0, 30.0)),
                turn("transform:rotation_x", 30.0),
            ],
            vec![turn("transform:rotation", 10.0)],
            [197, 1, 274, 105],
        ),
    ];
    for (name, middle, outer, ae) in cases {
        let mut s = Scene::new();
        s.aside();
        let (main, one, mid) = (s.main.clone(), s.one(), s.comp("middle"));
        s.collapsed(&mid, &one, &middle);
        s.collapsed(&main, &mid, &outer);
        at(s.draw(&mut r).bounds(white), ae, name);
    }
}

/// The 2D layers of a collapsed 3D pre-comp stay 2D: only the position's x and
/// y, the Z rotation, the scale and the anchor point of the pre-comp layer
/// place them, no camera sees them and no light lights them.
#[test]
fn flat_layers_of_a_3d_pre_comp_stay_flat() {
    let Some(mut r) = renderer() else { return };
    let angle = |axis: &'static str, v: f64| (axis, Value::Float(v));
    let cases: [Case; 4] = [
        (
            "rotation",
            vec![angle("transform:rotation_y", 40.0)],
            [160, 80, 260, 140],
        ),
        (
            "depth",
            vec![("transform:position", v3(200.0, 120.0, 200.0))],
            [160, 80, 260, 140],
        ),
        (
            "orientation",
            vec![("transform:orientation", v3(60.0, 0.0, 30.0))],
            [160, 80, 260, 140],
        ),
        (
            "all",
            vec![
                ("transform:position", v3(220.0, 130.0, 100.0)),
                ("transform:anchor_point", v3(90.0, 70.0, 40.0)),
                ("transform:scale", v3(150.0, 80.0, 100.0)),
                ("transform:orientation", v3(20.0, 30.0, 40.0)),
                angle("transform:rotation", 25.0),
                angle("transform:rotation_x", 50.0),
                angle("transform:rotation_y", 30.0),
            ],
            [170, 90, 324, 195],
        ),
    ];
    for (name, attrs, ae) in cases {
        let mut s = Scene::new();
        let (main, flat) = (s.main.clone(), s.comp("flat"));
        s.aside();
        s.light(&main, [120.0, 110.0, -100.0]);
        s.solid(&flat, "s", WHITE, [100, 60], [110.0, 70.0, 0.0], &[]);
        s.collapsed(&main, &flat, &attrs);
        s.set(
            &main.child("layers").unwrap().child("pre").unwrap(),
            &[THREE_D],
        );
        let frame = s.draw(&mut r);
        at(frame.bounds(white), ae, name);
        color(frame.px(230, 120), [255; 3], name);
    }
}

/// They intersect with the comp's 3D layers next to the pre-comp, above or
/// below; drawn on its own (an effect, a mask, a track matte), the pre-comp
/// covers what is below it.
#[test]
fn collapsed_layers_meet_the_3d_layers_around_them() {
    let Some(mut r) = renderer() else { return };
    let (meets, covers) = ([240, 84, 250, 139], [179, 84, 250, 139]);
    for (name, ae) in [
        ("above the wall", meets),
        ("below the wall", meets),
        ("effect", covers),
        ("mask", covers),
        ("matte", covers),
    ] {
        let mut s = Scene::new();
        let (main, one) = (s.main.clone(), s.one());
        if name == "below the wall" {
            s.wall();
        }
        let matte = (name == "matte").then(|| {
            let all = [220.0, 120.0, 0.0];
            let off = ("enabled", Value::Bool(false));
            s.solid(&main, "matte", WHITE, [200, 200], all, &[off])
        });
        let pre = s.collapsed(&main, &one, &[]);
        if name != "below the wall" {
            s.wall();
        }
        match name {
            "effect" => s.effect(&pre, COPY),
            "mask" => {
                let whole = rect_path(0.0, 0.0, 200.0, 160.0);
                s.b.mask(&pre, "m", whole, "add").unwrap();
            }
            _ => {}
        }
        if let Some(matte) = matte {
            s.set(
                &pre,
                &[
                    ("track_matte", Value::Enum("alpha".into())),
                    ("track_matte_layer", Value::PrimRef(matte)),
                ],
            );
        }
        // The wall is cyan. AE's own seam is some pixels off where the planes
        // meet (x 238.7), whichever layer is above.
        let mut red = s.draw(&mut r).bounds(|p| p[0] > 127);
        if ae == meets && red[0].abs_diff(ae[0]) <= 3 {
            red[0] = ae[0];
        }
        at(red, ae, name);
    }
}

/// On its own the pre-comp is seen by this comp's camera too; its masks are
/// where the layer is (under a 3D one, as the camera sees it).
#[test]
fn pre_comps_drawn_on_their_own_keep_this_comps_camera() {
    let Some(mut r) = renderer() else { return };
    let turned = ("transform:rotation", Value::Float(15.0));
    let y = ("transform:rotation_y", Value::Float(40.0));
    for (name, attrs, ae) in [
        ("effect", vec![turned.clone()], [180, 51, 272, 146]),
        (
            "effect 3D",
            vec![turned.clone(), THREE_D],
            [180, 51, 272, 146],
        ),
        (
            "effect 3D turned",
            vec![("transform:rotation_y", Value::Float(30.0)), THREE_D],
            [246, 59, 281, 138],
        ),
        ("mask", vec![turned.clone()], [182, 53, 272, 146]),
        ("mask 3D turned", vec![y, THREE_D], [265, 59, 279, 137]),
        ("matte", vec![turned.clone()], [190, 51, 250, 144]),
        ("is a matte", vec![turned], [180, 51, 272, 146]),
    ] {
        let mut s = Scene::new();
        let (main, one) = (s.main.clone(), s.one());
        s.aside();
        let matted = |matte: &PrimPath| {
            [
                ("track_matte", Value::Enum("alpha".into())),
                ("track_matte_layer", Value::PrimRef(matte.clone())),
            ]
        };
        let hidden = ("enabled", Value::Bool(false));
        let middle = [220.0, 120.0, 0.0];
        let pre = s.collapsed(&main, &one, &attrs);
        if name.starts_with("effect") {
            s.effect(&pre, COPY);
        } else if name.starts_with("mask") {
            let right = rect_path(80.0, 0.0, 200.0, 160.0);
            s.b.mask(&pre, "m", right, "add").unwrap();
        } else if name == "matte" {
            let m = s.solid(&main, "m", WHITE, [60, 200], middle, &[hidden]);
            s.set(&pre, &matted(&m));
        } else {
            let l = s.solid(&main, "l", WHITE, [200, 200], middle, &[]);
            s.set(&l, &matted(&pre));
            s.set(&pre, &[hidden]);
        }
        at(s.draw(&mut r).bounds(|p| p[0] > 127), ae, name);
    }
}

/// Opacity fades each layer, or the picture drawn on its own; the pre-comp
/// layer's blending mode only counts for that picture.
#[test]
fn opacity_and_blending_mode_of_a_collapsed_pre_comp() {
    let Some(mut r) = renderer() else { return };
    let half = ("transform:opacity", Value::Float(50.0));
    let add = ("blend_mode", Value::Enum("add".into()));
    for (name, attrs, masked, on_gray, ae) in [
        ("opacity", vec![half.clone()], false, false, [32, 0, 64]),
        ("mode", vec![add.clone()], false, true, [0, 0, 128]),
        ("masked", vec![half, add], true, true, [64, 64, 128]),
    ] {
        let mut s = Scene::new();
        let (main, over) = (s.main.clone(), s.comp("over"));
        let blue = [0.0, 0.0, 0.5, 1.0];
        let red = [0.5, 0.0, 0.0, 1.0];
        s.solid(&over, "b", blue, [100, 60], [120.0, 80.0, 0.0], &[THREE_D]);
        s.solid(&over, "r", red, [100, 60], [80.0, 80.0, 0.0], &[THREE_D]);
        let pre = s.collapsed(&main, &over, &attrs);
        if masked {
            let right = rect_path(80.0, 0.0, 200.0, 160.0);
            s.b.mask(&pre, "m", right, "add").unwrap();
        }
        if on_gray {
            let gray = [0.25, 0.25, 0.25, 1.0];
            s.solid(&main, "g", gray, [300, 200], [240.0, 135.0, 0.0], &[]);
        }
        // Where both solids are.
        color(s.draw(&mut r).px(200, 120), ae, name);
    }
}

/// The comp's lights light them, the pre-comp's do not.
#[test]
fn collapsed_layers_are_lit_by_this_comps_lights() {
    let Some(mut r) = renderer() else { return };
    let mut draw = |inner: bool, outer: bool, three_d: bool, mask: bool| {
        let mut s = Scene::new();
        let (main, one) = (s.main.clone(), s.one());
        if inner {
            s.light(&one, [20.0, 70.0, -100.0]);
        }
        if outer {
            s.light(&main, [120.0, 110.0, -100.0]);
        }
        let pre = s.collapsed(&main, &one, &[("three_d", Value::Bool(three_d))]);
        if mask {
            let whole = rect_path(0.0, 0.0, 200.0, 160.0);
            s.b.mask(&pre, "m", whole, "add").unwrap();
        }
        s.draw(&mut r).px(200, 110)
    };
    color(draw(true, false, false, false), [255; 3], "light inside");
    let lit = draw(false, true, true, false);
    assert!(lit[0] < 240 && lit[0] > 150, "lit: {lit:?}");
    assert_eq!(draw(false, true, false, false), lit, "3D switch off");
    assert_eq!(draw(false, true, false, true), lit, "masked");
}

/// An adjustment layer of a collapsed pre-comp changes everything below it,
/// also this comp's layers, inside its own bounds.
#[test]
fn adjustment_layers_of_a_collapsed_pre_comp_reach_below_it() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let (main, pre) = (s.main.clone(), s.comp("adjusted"));
    s.aside();
    let a = s.solid(
        &pre,
        "adj",
        WHITE,
        [200, 160],
        [100.0, 80.0, 0.0],
        &[("adjustment_layer", Value::Bool(true))],
    );
    s.effect(&a, YELLOW);
    s.solid(
        &pre,
        "s",
        WHITE,
        [100, 60],
        [170.0, 70.0, 80.0],
        &[THREE_D, ("transform:rotation_y", Value::Float(35.0))],
    );
    s.collapsed(&main, &pre, &[]);
    let gray = [0.25, 0.25, 0.25, 1.0];
    s.solid(&main, "g", gray, [300, 200], [240.0, 135.0, 0.0], &[]);
    let frame = s.draw(&mut r);
    at(
        frame.bounds(|p| p[0] > 127 && p[2] < 128),
        [100, 40, 300, 200],
        "adjusted",
    );
    at(frame.bounds(white), [300, 60, 336, 133], "outside it");
}

/// Motion blur follows the switches of the pre-comp's layers, not the pre-comp
/// layer's own, with the motion of the pre-comp layer: 200 pixels a frame, half
/// of them in the shutter.
#[test]
fn collapsed_layers_blur_by_their_own_switch() {
    let Some(mut r) = renderer() else { return };
    let blur = |on: bool| ("motion_blur", Value::Bool(on));
    for (inside, outside, ae) in [
        (true, true, Some([300, 414])),
        (true, false, Some([300, 414])),
        (false, true, None),
    ] {
        let mut s = Scene::new();
        let (main, moving) = (s.main.clone(), s.comp("moving"));
        for comp in [&main, &moving] {
            let shutter = ("shutter_phase", Value::Float(0.0));
            s.set(comp, &[("motion_blur", Value::Bool(true)), shutter]);
        }
        let place = [110.0, 70.0, 1.0];
        s.solid(
            &moving,
            "s",
            WHITE,
            [20, 60],
            place,
            &[THREE_D, blur(inside)],
        );
        let pre = s.collapsed(&main, &moving, &[blur(outside)]);
        for (frame, x) in [(0, 100.0), (2, 500.0)] {
            let time = FrameRate::FPS_25.frame_to_time(frame);
            s.b.key(&pre, "transform:position", time, v3(x, 120.0, 0.0))
                .unwrap();
        }
        let frame = s.draw_at(&mut r, FrameRate::FPS_25.frame_to_time(1));
        let [left, _, right, _] = frame.bounds(|p| p[0] > 3);
        let name = format!("switches: {inside}, {outside}");
        match ae {
            Some([l, r]) => at([left, 0, right, 0], [l, 0, r, 0], &name),
            // Sharp.
            None => assert!(right - left <= 21, "{name}: {left}..{right}"),
        }
    }
}

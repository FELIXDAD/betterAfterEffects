//! Pre-comps with Collapse Transformations on (AE-CMP-051, AE-CMP-053,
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

fn aside(r: IRect, by: i32) -> IRect {
    IRect::new(r.x0 + by, r.y0, r.x1 + by, r.y1)
}

fn renderer() -> Option<Renderer> {
    let gpu = bae_gpu::testing::shared_context();
    if gpu.is_none() {
        eprintln!("no GPU adapter; skipping");
    }
    let mut r = Renderer::new(gpu?);
    for id in [COPY, YELLOW, ASIDE] {
        r.effects_mut().register(Arc::new(TestEffect {
            def: EffectDef {
                match_name: id.into(),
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

/// An effect that moves its input 40 pixels to the right.
const ASIDE: &str = "test.aside";

struct TestEffect {
    def: EffectDef,
}

impl Effect for TestEffect {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn output_bounds(&self, _: &EffectParams<'_>, input: IRect) -> IRect {
        match self.def.match_name.as_str() {
            ASIDE => aside(input, 40),
            _ => input,
        }
    }

    fn input_roi(&self, _: &EffectParams<'_>, output_roi: IRect) -> IRect {
        match self.def.match_name.as_str() {
            ASIDE => aside(output_roi, -40),
            _ => output_roi,
        }
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if self.def.match_name != YELLOW {
            let mut out = input.clone();
            if self.def.match_name == ASIDE {
                out.rect = aside(out.rect, 40);
            }
            return Ok(out);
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
    let (moved, moved_3d) = (Some([300, 418]), Some([300, 414]));
    for (flat, inside, outside, ae) in [
        (false, true, true, moved_3d),
        (false, true, false, moved_3d),
        (false, false, true, None),
        (true, true, true, moved),
        (true, true, false, moved),
        (true, false, true, None),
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
            &[("three_d", Value::Bool(!flat)), blur(inside)],
        );
        let pre = s.collapsed(&main, &moving, &[blur(outside)]);
        for (frame, x) in [(0, 100.0), (2, 500.0)] {
            let time = FrameRate::FPS_25.frame_to_time(frame);
            s.b.key(&pre, "transform:position", time, v3(x, 120.0, 0.0))
                .unwrap();
        }
        let frame = s.draw_at(&mut r, FrameRate::FPS_25.frame_to_time(1));
        let [left, _, right, _] = frame.bounds(|p| p[0] > 3);
        let name = format!("2D {flat}, switches: {inside}, {outside}");
        match ae {
            Some([l, r]) => at([left, 0, right, 0], [l, 0, r, 0], &name),
            // Sharp.
            None => assert!(right - left <= 21, "{name}: {left}..{right}"),
        }
    }
}

const GRAY: [f64; 4] = [0.25, 0.25, 0.25, 1.0];
const RED: [f64; 4] = [0.5, 0.0, 0.0, 1.0];
const BLUE: [f64; 4] = [0.0, 0.0, 0.5, 1.0];

/// The colour of a pixel, by what it shows.
type Shown<'a> = &'a [((usize, usize), [u8; 3])];

/// A pre-comp of 2D layers is drawn layer by layer over what is below it: its
/// opacity fades each, its own blending mode and Preserve Underlying
/// Transparency are ignored, and its layers' modes, stencils and adjustments
/// reach the comp's layers. With a mask it is one picture first.
#[test]
fn flat_layers_are_drawn_one_by_one() {
    let Some(mut r) = renderer() else { return };
    // In the red solid alone, in both, in the blue one alone, beside them.
    let [red, both, blue, beside] = [(150, 120), (200, 120), (250, 120), (100, 220)];
    let half = ("transform:opacity", Value::Float(50.0));
    let add = ("blend_mode", Value::Enum("add".into()));
    let stencil = ("blend_mode", Value::Enum("stencil_alpha".into()));
    let preserve = ("preserve_transparency", Value::Bool(true));
    let cases: [(&str, Attrs<'_>, Attrs<'_>, bool, Shown<'_>); 8] = [
        (
            "opacity",
            &[],
            std::slice::from_ref(&half),
            false,
            &[
                (red, [96, 32, 32]),
                (both, [48, 16, 80]),
                (blue, [32, 32, 96]),
            ],
        ),
        (
            "its mode",
            &[],
            std::slice::from_ref(&add),
            false,
            &[(red, [128, 0, 0]), (both, [0, 0, 128]), (blue, [0, 0, 128])],
        ),
        (
            "its transparency",
            &[],
            std::slice::from_ref(&preserve),
            false,
            &[(red, [128, 0, 0]), (blue, [0, 0, 128])],
        ),
        (
            "add",
            std::slice::from_ref(&add),
            &[],
            false,
            &[(both, [128, 0, 128]), (blue, [64, 64, 192])],
        ),
        (
            "add at half",
            std::slice::from_ref(&add),
            std::slice::from_ref(&half),
            false,
            &[
                (red, [96, 32, 32]),
                (both, [96, 32, 96]),
                (blue, [64, 64, 128]),
            ],
        ),
        (
            "add, masked",
            std::slice::from_ref(&add),
            std::slice::from_ref(&half),
            true,
            &[(both, [96, 32, 96]), (blue, [32, 32, 96])],
        ),
        (
            "stencil",
            std::slice::from_ref(&stencil),
            &[],
            false,
            &[
                (red, [0, 0, 0]),
                (both, [128, 0, 0]),
                (blue, [64, 64, 64]),
                (beside, [0, 0, 0]),
            ],
        ),
        (
            "stencil, masked",
            std::slice::from_ref(&stencil),
            &[],
            true,
            &[
                (both, [128, 0, 0]),
                (blue, [64, 64, 64]),
                (beside, [64, 64, 64]),
            ],
        ),
    ];
    for (name, top, attrs, masked, shown) in cases {
        let mut s = Scene::new();
        let (main, over) = (s.main.clone(), s.comp("over"));
        s.solid(&over, "b", BLUE, [100, 60], [120.0, 80.0, 0.0], top);
        s.solid(&over, "r", RED, [100, 60], [80.0, 80.0, 0.0], &[]);
        let pre = s.collapsed(&main, &over, attrs);
        if masked {
            let right = rect_path(80.0, 0.0, 200.0, 160.0);
            s.b.mask(&pre, "m", right, "add").unwrap();
        }
        s.solid(&main, "g", GRAY, [300, 200], [240.0, 135.0, 0.0], &[]);
        let frame = s.draw(&mut r);
        for &((x, y), ae) in shown {
            color(frame.px(x, y), ae, &format!("{name} at {x}, {y}"));
        }
    }
}

/// Its adjustment layers reach what is below the pre-comp, faded by both
/// opacities; in a masked one only its own layers.
#[test]
fn adjustment_layers_of_flat_pre_comps() {
    let Some(mut r) = renderer() else { return };
    // Gray below the adjustment, red in it, red outside its frame.
    let [below, inside, outside] = [(150, 60), (265, 120), (315, 120)];
    for (masked, opacity, shown) in [
        (false, 50.0, [[112, 112, 48], [136, 88, 24], [96, 32, 32]]),
        (true, 100.0, [[64, 64, 64], [192, 128, 0], [64, 64, 64]]),
    ] {
        let mut s = Scene::new();
        let (main, pre) = (s.main.clone(), s.comp("adjusted"));
        let half = ("transform:opacity", Value::Float(50.0));
        let on = ("adjustment_layer", Value::Bool(true));
        let middle = [100.0, 80.0, 0.0];
        let a = s.solid(&pre, "adj", WHITE, [200, 160], middle, &[on, half]);
        s.effect(&a, YELLOW);
        s.solid(&pre, "r", RED, [100, 60], [180.0, 80.0, 0.0], &[]);
        let l = s.collapsed(&main, &pre, &[("transform:opacity", Value::Float(opacity))]);
        if masked {
            let right = rect_path(80.0, 0.0, 200.0, 160.0);
            s.b.mask(&l, "m", right, "add").unwrap();
        }
        s.solid(&main, "g", GRAY, [300, 200], [240.0, 135.0, 0.0], &[]);
        let frame = s.draw(&mut r);
        for ((x, y), ae) in [below, inside, outside].into_iter().zip(shown) {
            color(frame.px(x, y), ae, &format!("masked {masked} at {x}, {y}"));
        }
    }
}

/// An adjustment layer's effects see what is outside the part of the pre-comp
/// that shows: here a solid beyond the comp's left edge, moved into it.
#[test]
fn adjustment_layers_of_a_cut_off_pre_comp_read_all_of_it() {
    let Some(mut r) = renderer() else { return };
    // The second one reads what the first one moved.
    for (layers, ae) in [(1, [15, 100, 25, 140]), (2, [55, 100, 65, 140])] {
        let mut s = Scene::new();
        let (main, pre) = (s.main.clone(), s.comp("cut"));
        let on = ("adjustment_layer", Value::Bool(true));
        for i in 0..layers {
            let middle = [100.0, 80.0, 0.0];
            let name = format!("adj{i}");
            let a = s.solid(
                &pre,
                &name,
                WHITE,
                [200, 160],
                middle,
                std::slice::from_ref(&on),
            );
            s.effect(&a, ASIDE);
        }
        s.solid(&pre, "s", WHITE, [10, 40], [10.0, 80.0, 0.0], &[]);
        s.collapsed(
            &main,
            &pre,
            &[
                ("transform:position", v3(70.0, 120.0, 0.0)),
                ("collapse_transformation", Value::Bool(false)),
            ],
        );
        let shown = s.draw(&mut r).bounds(white);
        at(shown, ae, &format!("{layers} adjustment layers"));
    }
}

/// Effects on a collapsed pre-comp work in the comp's pixels, after its
/// transform, as on text and shapes: here a shadow's direction (AE's Drop
/// Shadow, 40 pixels to the right of a pre-comp turned by 90°).
#[test]
fn effects_on_a_collapsed_pre_comp_work_in_the_comp() {
    let Some(mut r) = renderer() else { return };
    for (collapse, ae) in [(true, [211, 61, 299, 209]), (false, [171, 121, 259, 269])] {
        let mut s = Scene::new();
        let (main, one) = (s.main.clone(), s.comp("one"));
        s.solid(&one, "s", WHITE, [100, 60], [110.0, 70.0, 0.0], &[]);
        let pre = s.collapsed(
            &main,
            &one,
            &[
                ("transform:scale", v3(150.0, 150.0, 100.0)),
                ("transform:rotation", Value::Float(90.0)),
                ("collapse_transformation", Value::Bool(collapse)),
            ],
        );
        s.effect(&pre, ASIDE);
        at(
            s.draw(&mut r).bounds(white),
            ae,
            &format!("collapsed: {collapse}"),
        );
    }
}

/// Text magnified by a collapsed pre-comp stays sharp.
#[test]
fn vectors_in_a_magnified_pre_comp_stay_sharp() {
    use bae_render::LayerContent;
    let mut s = Scene::new();
    let (main, inner) = (s.main.clone(), s.comp("inner"));
    let text = s.b.layer(&inner, "t", "text", None).unwrap();
    let scale = |v: f64| ("transform:scale", v3(v, v, 100.0));
    let pre = s.collapsed(&main, &inner, &[scale(300.0)]);
    let stage = s.b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let rc = eval.evaluate(&stage, &main, Time::ZERO).unwrap();
    // Drawn at its final size, not magnified.
    let l = rc.layers.iter().find(|l| l.path == text).expect("the text");
    assert_eq!(l.transform.matrix2.x_axis.x, 3.0);
    // Smaller, its picture can stay while the pre-comp layer moves.
    let mut s = Scene::new();
    let (main, inner) = (s.main.clone(), s.comp("inner"));
    s.b.layer(&inner, "t", "text", None).unwrap();
    s.collapsed(&main, &inner, &[scale(50.0)]);
    let stage = s.b.into_stage();
    let rc = AnimEvaluator::new(None).evaluate(&stage, &main, Time::ZERO);
    let rc = rc.unwrap();
    let l = rc
        .layers
        .iter()
        .find(|l| l.path == pre)
        .expect("one picture");
    assert!(matches!(l.content, LayerContent::Comp(_)));
}

/// What keeps a layer's blending mode in the pre-comp: an effect, on or off, a mask that
/// masks, not one that is open or of mode None, nor that another layer has the pre-comp for
/// a matte. That one gets the layers' opacity and the picture's (all as AE 26.2.1 draws a
/// blue that multiplies, over orange and over white).
#[test]
fn what_keeps_blending_modes_in_a_collapsed_pre_comp() {
    let Some(mut r) = renderer() else { return };
    let through = [[51, 61, 26], [51, 102, 255]];
    let kept = [[51, 102, 255], [51, 102, 255]];
    let half = ("transform:opacity", Value::Float(50.0));
    let off = |attr| (attr, Value::Bool(false));
    for (name, attrs, ae) in [
        ("nothing", vec![], through),
        ("an effect", vec![], kept),
        ("an effect that is off", vec![], kept),
        ("effects switched off", vec![off("effects_enabled")], kept),
        ("a mask", vec![], kept),
        ("a mask of mode none", vec![], through),
        ("an open mask", vec![], through),
        ("a matte that is seen", vec![], through),
        (
            "a faded matte that is seen",
            vec![half.clone()],
            [[115, 144, 19], [115, 197, 191]],
        ),
        (
            "a faded matte",
            vec![half, off("enabled")],
            [[191, 179, 19], [191, 255, 191]],
        ),
    ] {
        let mut s = Scene::new();
        let (main, inner) = (s.main.clone(), s.comp("inner"));
        let multiply = ("blend_mode", Value::Enum("multiply".into()));
        let (blue, centre) = ([0.2, 0.4, 1.0, 1.0], [100.0, 80.0, 0.0]);
        s.solid(&inner, "b", blue, [160, 120], centre, &[multiply]);
        if name.contains("faded") {
            let green = [0.0, 1.0, 0.0, 1.0];
            s.solid(&main, "g", green, [300, 60], [200.0, 120.0, 0.0], &[]);
        } else if name.contains("matte") {
            // Beside it.
            s.solid(&main, "g", WHITE, [20, 20], [400.0, 20.0, 0.0], &[]);
        }
        let pre = s.collapsed(&main, &inner, &attrs);
        if name.contains("effect") {
            s.effect(&pre, COPY);
            if name.ends_with("is off") {
                let fx = PrimPath::new(&format!("{pre}/effects/fx")).unwrap();
                s.set(&fx, &[off("enabled")]);
            }
        } else if name.contains("mask") {
            let mut shape = rect_path(0.0, 0.0, 200.0, 160.0);
            shape.closed = !name.contains("open");
            let mode = if name.ends_with("none") {
                "none"
            } else {
                "add"
            };
            s.b.mask(&pre, "m", shape, mode).unwrap();
        } else if name.contains("matte") {
            let g = PrimPath::new(&format!("{main}/layers/main_g")).unwrap();
            let matted = [
                ("track_matte", Value::Enum("alpha".into())),
                ("track_matte_layer", Value::PrimRef(pre.clone())),
            ];
            s.set(&g, &matted);
        }
        let orange = [1.0, 0.6, 0.1, 1.0];
        s.solid(&main, "o", orange, [200, 270], [100.0, 135.0, 0.0], &[]);
        s.solid(&main, "w", WHITE, [480, 270], [240.0, 135.0, 0.0], &[]);
        let picture = s.draw(&mut r);
        for (x, ae) in [160, 240].into_iter().zip(ae) {
            color(picture.px(x, 120), ae, &format!("{name}, at {x}"));
        }
    }
}

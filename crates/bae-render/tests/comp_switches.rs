//! Enable Motion Blur, Enable Frame Blending and Draft 3D through nested comps, against AE 26.2.1: its
//! render queue drew each case in comps of its own (setting a comp's switch there also writes it to
//! the comps in it, so one comp changed back and forth says something else).

use bae_model::{FrameRate, PrimPath, Time, Value};
use bae_render::fixture::{SceneBuilder, rect_path};
use bae_render::{
    AnimEvaluator, CompEvaluator, LayerContent, OutputAlpha, RenderComp, RenderPurpose,
    RenderRequest, Renderer, SwitchUse,
};

const FPS: FrameRate = FrameRate::FPS_30;
const USES: [SwitchUse; 3] = [SwitchUse::Checked, SwitchUse::Off, SwitchUse::Current];

/// `inner` in `middle` in `outer`; the shutters are open for 180°, 90° and 360°.
struct Nest {
    b: SceneBuilder,
    outer: PrimPath,
    middle: PrimPath,
    inner: PrimPath,
    layers: [PrimPath; 2],
}

impl Nest {
    fn new(size: [u32; 2]) -> Self {
        let mut b = SceneBuilder::new();
        let [outer, middle, inner] =
            [("outer", 360.0), ("middle", 90.0), ("inner", 180.0)].map(|(name, shutter)| {
                let comp = b
                    .comp(name, size[0], size[1], FPS, Time::ONE_SECOND)
                    .unwrap();
                b.set(&comp, "shutter_angle", Value::Float(shutter))
                    .unwrap();
                b.set(&comp, "shutter_phase", Value::Float(-shutter / 2.0))
                    .unwrap();
                comp
            });
        let layers = [(&middle, &inner), (&outer, &middle)]
            .map(|(comp, source)| b.layer(comp, "pre", "pre_comp", Some(source)).unwrap());
        Self {
            b,
            outer,
            middle,
            inner,
            layers,
        }
    }

    /// The comps' switches, from the outer one in, and those of the pre-comp layers.
    fn set(&mut self, attr: &str, comps: [bool; 3], layers: [Value; 2]) {
        for (comp, on) in [&self.outer, &self.middle, &self.inner]
            .into_iter()
            .zip(comps)
        {
            self.b.set(comp, attr, Value::Bool(on)).unwrap();
        }
        for (layer, value) in self.layers.iter().zip(layers) {
            self.b.set(layer, attr, value).unwrap();
        }
    }

    fn collapse(&mut self, on: bool) {
        for layer in &self.layers {
            self.b
                .set(layer, "collapse_transformation", Value::Bool(on))
                .unwrap();
        }
    }

    /// Frame `frame` of the outer comp, in 8-bit RGBA.
    fn draw(&self, r: &mut Renderer, frame: i64, set: [SwitchUse; 2], nested: bool) -> Vec<u8> {
        let mut eval = AnimEvaluator::new(None);
        eval.set_motion_blur(set[0]);
        eval.set_frame_blending(set[1]);
        eval.set_nested_switches(nested);
        let time = FPS.frame_to_time(frame);
        let rc = eval.evaluate(self.b.stage(), &self.outer, time).unwrap();
        let frame = r.render_frame(&rc, &RenderRequest::default()).unwrap();
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap().data
    }
}

/// How many pixels of the row through the middle are covered.
fn wide(data: &[u8], width: usize) -> usize {
    let row = &data[20 * width * 4..][..width * 4];
    row.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count()
}

const SHARP: usize = 20;

/// A solid 20 pixels wide that moves by 40 a frame.
#[test]
fn motion_blur_through_nested_comps_is_as_in_ae() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    let mut n = Nest::new([200, 40]);
    let solid =
        n.b.solid_layer(&n.inner, "s", [1.0; 4], [20, 20], [30.0, 10.0])
            .unwrap();
    n.b.set(&solid, "motion_blur", Value::Bool(true)).unwrap();
    for (frame, x) in [(0, 40.0), (2, 120.0)] {
        let at = Value::Vec3([x, 20.0, 0.0]);
        n.b.key(&solid, "transform:position", FPS.frame_to_time(frame), at)
            .unwrap();
    }
    for collapsed in [false, true] {
        n.collapse(collapsed);
        // As wide as the shutter of the comp that says so lets it be: the inner one's own, or the
        // outer one's where the pre-comps are collapsed.
        let blurred = if collapsed { 60 } else { 40 };
        for case in 0..16 {
            let [outer, middle, inner, layers] = [8, 4, 2, 1].map(|bit| case & bit != 0);
            n.set(
                "motion_blur",
                [outer, middle, inner],
                [Value::Bool(layers), Value::Bool(layers)],
            );
            for set in USES {
                let blurs = match set {
                    SwitchUse::Checked => true,
                    SwitchUse::Off => false,
                    SwitchUse::Current if collapsed => outer,
                    SwitchUse::Current => inner,
                };
                for nested in [true, false] {
                    let got = wide(&n.draw(&mut r, 1, [set, SwitchUse::Current], nested), 200);
                    let ae = if blurs { blurred } else { SHARP };
                    assert!(
                        got.abs_diff(ae) <= usize::from(blurs) * 3,
                        "collapsed {collapsed}, comps {outer} {middle} {inner}, layers {layers}, \
                         {set:?}, preference {nested}: {got}, AE {ae}"
                    );
                }
            }
        }
    }
    // The layer's own switch counts in all of them.
    n.b.set(&solid, "motion_blur", Value::Bool(false)).unwrap();
    n.set(
        "motion_blur",
        [true; 3],
        [Value::Bool(true), Value::Bool(true)],
    );
    for collapsed in [false, true] {
        n.collapse(collapsed);
        let got = USES.map(|set| wide(&n.draw(&mut r, 1, [set; 2], true), 200));
        assert_eq!(got, [SHARP; 3], "collapsed {collapsed}");
    }
}

/// A mask that moves, with a motion blur of its own: On goes without the layer's switch.
#[test]
fn masks_blur_by_the_same_comp_as_layers() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    let mut n = Nest::new([200, 40]);
    let solid =
        n.b.solid_layer(&n.inner, "s", [1.0; 4], [200, 40], [0.0, 0.0])
            .unwrap();
    let shape = |x: f64| rect_path(x - 10.0, 10.0, x + 10.0, 30.0);
    let mask = n.b.mask(&solid, "m", shape(40.0), "add").unwrap();
    for (frame, x) in [(0, 40.0), (2, 120.0)] {
        let at = Value::Bezier(shape(x).into());
        n.b.key(&mask, "path", FPS.frame_to_time(frame), at)
            .unwrap();
    }
    for (mode, layer, blurs) in [
        ("same_as_layer", false, false),
        ("same_as_layer", true, true),
        ("on", false, true),
        ("off", true, false),
    ] {
        n.b.set(&mask, "motion_blur", Value::Enum(mode.into()))
            .unwrap();
        n.b.set(&solid, "motion_blur", Value::Bool(layer)).unwrap();
        for (collapsed, blurred) in [(false, 40), (true, 60)] {
            n.collapse(collapsed);
            for (outer, inner) in [(false, false), (false, true), (true, false), (true, true)] {
                n.set(
                    "motion_blur",
                    [outer, false, inner],
                    [Value::Bool(false), Value::Bool(false)],
                );
                let on = blurs && if collapsed { outer } else { inner };
                let got = wide(&n.draw(&mut r, 1, [SwitchUse::Current; 2], true), 200);
                let ae = if on { blurred } else { SHARP };
                assert!(
                    got.abs_diff(ae) <= usize::from(on) * 3,
                    "{mode}, layer {layer}, collapsed {collapsed}, {outer} {inner}: {got}, {ae}"
                );
            }
        }
    }
}

/// Footage at 5 frames a second, each 20 levels lighter than the one before.
#[test]
fn frame_blending_through_nested_comps_is_as_in_ae() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    for i in 0..10u8 {
        let level = 20 + 20 * i;
        let image = bae_gpu::transfer::ImageData {
            width: 40,
            height: 40,
            format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
            bytes_per_row: 160,
            data: [level, level, level, 255].repeat(1600),
        };
        let file = dir.path().join(format!("f_{i:02}.png"));
        bae_render::png_out::write_rgba8(&file, &image).unwrap();
    }
    let mut r = Renderer::new(gpu);
    let mut n = Nest::new([40, 40]);
    let first = dir.path().join("f_00.png");
    let asset =
        n.b.footage_asset("f", &first, None, Some([40, 40]))
            .unwrap();
    n.b.set(&asset, "kind", Value::Enum("sequence".into()))
        .unwrap();
    let rate = Value::FrameRate(FrameRate::from_fps(5.0));
    n.b.set(&asset, "frame_rate", rate).unwrap();
    let footage = n.b.layer(&n.inner, "f", "footage", Some(&asset)).unwrap();
    let mode = |on: bool| Value::Enum(if on { "frame_mix" } else { "off" }.into());
    for (footage_on, collapsed) in [(true, false), (true, true), (false, false)] {
        n.b.set(&footage, "frame_blending", mode(footage_on))
            .unwrap();
        n.collapse(collapsed);
        for case in 0..32 {
            let [outer, middle, inner, p, q] = [16, 8, 4, 2, 1].map(|bit| case & bit != 0);
            n.set("frame_blending", [outer, middle, inner], [mode(q), mode(p)]);
            for set in USES {
                let blends = footage_on
                    && match set {
                        SwitchUse::Checked => true,
                        SwitchUse::Off => false,
                        SwitchUse::Current if collapsed => outer,
                        SwitchUse::Current => inner,
                    };
                let got =
                    n.draw(&mut r, 8, [SwitchUse::Current, set], case % 3 > 0)[(20 * 40 + 20) * 4];
                // A third of the way from 40 to 60.
                let ae = if blends { 46 } else { 40 };
                assert!(
                    got.abs_diff(ae) <= 1,
                    "footage {footage_on}, collapsed {collapsed}, comps {outer} {middle} {inner}, \
                     layers {p} {q}, {set:?}: {got}, AE {ae}"
                );
            }
        }
    }
}

/// Draft 3D (AE 26.2.1, Classic 3D): previews of the comp have no shadows and no depth of field,
/// its lights stay; a comp nested in it is drawn in full whether it has the switch on or not, and
/// renders never change.
#[test]
fn draft_3d_is_about_the_comp_in_the_viewer() {
    let mut n = Nest::new([100, 100]);
    for comp in [n.outer.clone(), n.inner.clone()] {
        let lamp = n.b.layer(&comp, "lamp", "light", None).unwrap();
        n.b.set(&lamp, "light:type", Value::Enum("spot".into()))
            .unwrap();
        n.b.set(&lamp, "light:casts_shadows", Value::Bool(true))
            .unwrap();
        let camera = n.b.layer(&comp, "cam", "camera", None).unwrap();
        n.b.set(&camera, "camera:depth_of_field", Value::Bool(true))
            .unwrap();
        let card =
            n.b.solid_layer(
                &comp,
                &format!("card_{}", comp.name()),
                [1.0; 4],
                [20, 20],
                [0.0, 0.0],
            )
            .unwrap();
        for (path, attr) in [
            (&card, "three_d"),
            (&card, "motion_blur"),
            (&comp, "motion_blur"),
        ] {
            n.b.set(path, attr, Value::Bool(true)).unwrap();
        }
    }
    // Whether a comp has shadows and depth of field, in the frame and through its shutter.
    let full = |rc: &RenderComp| {
        let blur = rc.motion_blur.as_ref().expect("a card that blurs");
        assert_eq!(rc.lights.len(), 1, "the light stays");
        let mut all = vec![(
            rc.lights[0].casts_shadows,
            rc.camera.unwrap().depth_of_field,
        )];
        all.extend((blur.lights.iter().zip(&blur.cameras)).map(|(l, c)| {
            assert_eq!(l.len(), 1, "the light stays");
            (l[0].casts_shadows, c.unwrap().depth_of_field)
        }));
        assert!(
            all.iter().all(|x| *x == all[0]) && all[0].0 == all[0].1,
            "{all:?}"
        );
        all[0].0
    };
    fn within(rc: &RenderComp) -> &RenderComp {
        let nested = rc.layers.iter().find_map(|l| match &l.content {
            LayerContent::Comp(nested) => Some(nested.as_ref()),
            _ => None,
        });
        nested.expect("a pre-comp")
    }
    for (outer, inner) in [(false, false), (false, true), (true, false), (true, true)] {
        n.b.set(&n.outer, "draft_3d", Value::Bool(outer)).unwrap();
        n.b.set(&n.inner, "draft_3d", Value::Bool(inner)).unwrap();
        for (purpose, draft) in [
            (RenderPurpose::Preview, outer),
            (RenderPurpose::Final, false),
        ] {
            let mut eval = AnimEvaluator::new(None).with_purpose(purpose);
            let rc = eval.evaluate(n.b.stage(), &n.outer, Time::ZERO).unwrap();
            assert_eq!(full(&rc), !draft, "{purpose:?} {outer} {inner}");
            assert!(
                full(within(within(&rc))),
                "nested, {purpose:?} {outer} {inner}"
            );
        }
    }
}

//! What a frame draws with is compiled off the UI thread
//! ([`super::Pipelines::prepare`]): the UI thread gets an incomplete frame at
//! once, and later the same picture any other thread gets.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_gpu::GpuContext;
use bae_model::{EffectDef, PrimPath};
use glam::{DAffine2, DMat4, DVec2, DVec3};

use crate::camera::Camera;
use crate::light::{Falloff, Light, LightKind, ShadowMode};
use crate::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent, MaskMode, RenderComp,
    RenderEffect, RenderError, RenderLayer, RenderMask, RenderRequest, Renderer,
};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// A pass-through effect: it makes the adjustment layer mix.
struct Copy(EffectDef);

impl Effect for Copy {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

fn solid(name: &str, color: [f32; 4], size: [u32; 2]) -> RenderLayer {
    RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color,
            width: size[0],
            height: size[1],
        },
    )
}

fn in_space(mut layer: RenderLayer, centre: DVec3, degrees: f64, half: DVec3) -> RenderLayer {
    let m = DMat4::from_translation(centre)
        * crate::camera::xyz_rotation(DVec3::new(0.0, degrees, 0.0))
        * DMat4::from_translation(-half);
    layer.matrix_3d = Some(m);
    layer.transform = DAffine2::from_cols(
        m.x_axis.truncate().truncate(),
        m.y_axis.truncate().truncate(),
        m.w_axis.truncate().truncate(),
    );
    layer
}

fn masked() -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 160, 120);
    let mut layer = solid("masked", [1.0, 0.2, 0.1, 1.0], [160, 120]);
    layer.masks = vec![RenderMask {
        path: p("/comps/main/layers/masked/masks/m"),
        shape: crate::fixture::ellipse_path(20.0, 20.0, 120.0, 100.0),
        mode: MaskMode::Add,
        inverted: false,
        opacity: 1.0,
        feather: [6.0, 6.0],
        expansion: 0.0,
        linear_falloff: false,
        motion: Vec::new(),
    }];
    comp.layers = vec![layer];
    comp
}

fn adjusted() -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 160, 120);
    let mut adjust = solid("adjust", [1.0; 4], [80, 120]);
    adjust.adjustment = true;
    adjust.opacity = 0.5;
    adjust.effects.push(RenderEffect {
        path: p("/comps/main/layers/adjust/effects/fx"),
        effect: "test.copy".into(),
        enabled: true,
        params: Vec::new(),
    });
    let mut below = solid("below", [0.1, 0.9, 0.3, 1.0], [100, 80]);
    below.transform = DAffine2::from_translation(DVec2::new(30.0, 20.0));
    comp.layers = vec![adjust, below];
    comp
}

fn out_of_focus() -> RenderComp {
    let zoom = 200.0;
    let mut comp = RenderComp::new(p("/comps/main"), 160, 120);
    let mut camera = Camera::new(DMat4::from_translation(DVec3::new(80.0, 60.0, -zoom)), zoom);
    camera.depth_of_field = true;
    camera.focus_distance = zoom;
    camera.aperture = 60.0;
    comp.camera = Some(camera);
    comp.layers = vec![in_space(
        solid("far", [0.2, 0.4, 1.0, 1.0], [80, 60]),
        DVec3::new(80.0, 60.0, 200.0),
        20.0,
        DVec3::new(40.0, 30.0, 0.0),
    )];
    comp
}

/// A see-through ball and a cube before a wall, their shadows on it.
fn models() -> RenderComp {
    let mesh = |shape: &str, base_color: [f64; 4]| {
        LayerContent::Mesh(Box::new(bae_anim::MeshState {
            shape: shape.into(),
            width: 60.0,
            height: 60.0,
            depth: 60.0,
            length: 60.0,
            radius: 30.0,
            sides: 24.0,
            ring_radius: 30.0,
            pipe_radius: 10.0,
            ring_sides: 24.0,
            pipe_sides: 24.0,
            top_radius: 0.0,
            bottom_radius: 30.0,
            top_cap: true,
            bottom_cap: true,
            slice_start: 0.0,
            slice_end: 360.0,
            invert_slice: false,
            smoothing_angle: 40.0,
            slice_caps: true,
            caps: true,
            bevel_radius: 0.0,
            bevel_sides: 8.0,
            bevel_top_radius: 0.0,
            bevel_top_sides: 8.0,
            bevel_bottom_radius: 0.0,
            bevel_bottom_sides: 8.0,
            corner_radius: 1.0,
            corner_sides: 8.0,
            base_color,
            roughness: 30.0,
            metallic: 30.0,
            emission_color: [1.0; 4],
            emission_intensity: 0.0,
        }))
    };
    let mut comp = RenderComp::new(p("/comps/main"), 200, 200);
    let layer = |name: &str, content, centre| {
        let mut l = in_space(
            RenderLayer::new(p(&format!("/comps/main/layers/{name}")), content),
            centre,
            30.0,
            DVec3::ZERO,
        );
        l.material.casts_shadows = ShadowMode::On;
        l
    };
    comp.layers = vec![
        layer(
            "ball",
            mesh("sphere", [0.9, 0.3, 0.2, 0.5]),
            DVec3::new(60.0, 100.0, 0.0),
        ),
        layer(
            "cube",
            mesh("cube", [0.8, 0.8, 0.8, 1.0]),
            DVec3::new(120.0, 100.0, 40.0),
        ),
        in_space(
            solid("wall", [1.0; 4], [600, 600]),
            DVec3::new(100.0, 100.0, 150.0),
            0.0,
            DVec3::new(300.0, 300.0, 0.0),
        ),
    ];
    comp.lights = vec![Light {
        kind: LightKind::Point,
        world: DMat4::from_translation(DVec3::new(0.0, 100.0, -300.0)),
        point_of_interest: DVec3::new(100.0, 100.0, 0.0),
        color: [1.0, 1.0, 1.0],
        intensity: 100.0,
        cone_angle: 90.0,
        cone_feather: 50.0,
        falloff: Falloff::None,
        radius: 500.0,
        falloff_distance: 500.0,
        casts_shadows: true,
        shadow_darkness: 100.0,
        shadow_diffusion: 0.0,
        scope_below: None,
        environment: None,
    }];
    comp
}

/// (Compiling on the UI thread panics: `crate::compiling`.)
#[test]
fn the_ui_thread_compiles_nothing() {
    if bae_gpu::testing::shared_context().is_none() {
        return;
    }
    for (what, comp) in [
        ("masks", masked()),
        ("an adjustment layer", adjusted()),
        ("depth of field", out_of_focus()),
        ("3D models", models()),
    ] {
        // Its own device: nothing is compiled there yet.
        let gpu = GpuContext::new_headless(bae_gpu::GpuContextDescriptor::default().with_env())
            .expect("a second device");
        let renderer = |gpu: Arc<GpuContext>| {
            let mut r = Renderer::new(gpu);
            r.set_frame_cache_budget(0);
            r.effects_mut().register(Arc::new(Copy(EffectDef {
                match_name: "test.copy".into(),
                name: "Copy".into(),
                category: String::new(),
                plugin: None,
                params: Vec::new(),
                thread_safe: true,
                gpu: true,
            })));
            r
        };
        let mut here = renderer(gpu.clone());
        crate::set_interactive_thread(true);
        let first = here.render_frame(&comp, &RenderRequest::full()).unwrap();
        assert!(first.incomplete, "{what}: compiled before it was asked for");
        let start = Instant::now();
        while here
            .render_frame(&comp, &RenderRequest::full())
            .unwrap()
            .incomplete
        {
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "{what}: never ready"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // Shadow maps are drawn once a layer stays as it is: the third frame
        // of both.
        let third = |r: &mut Renderer| {
            for _ in 0..2 {
                r.render_frame(&comp, &RenderRequest::full()).unwrap();
            }
            r.render_frame(&comp, &RenderRequest::full()).unwrap()
        };
        let ready = third(&mut here);
        crate::set_interactive_thread(false);
        let pixels =
            |frame: &crate::RenderedFrame| crate::testing::read_pixels(&gpu, &frame.image).unwrap();
        let mut there = renderer(gpu.clone());
        let reference = third(&mut there);
        let (a, b) = (pixels(&ready), pixels(&reference));
        assert!(b.iter().any(|p| p[3] != 0.0), "{what}: nothing drawn");
        // Rounding is no other picture: a driver may put a faster version of a
        // shader in place while it runs (NVIDIA: up to an eighth of a level).
        let off = a.iter().zip(&b).enumerate().filter_map(|(i, (p, q))| {
            let off = p.iter().zip(q).map(|(p, q)| (p - q).abs());
            let (i, off) = (i as u32, off.fold(0.0, f32::max) * 255.0);
            (off > 0.5).then_some((i % comp.width, i / comp.width, off))
        });
        let off: Vec<_> = off.collect();
        assert!(
            off.is_empty(),
            "{what}: another picture in {} pixels: (x, y, levels) {:?}",
            off.len(),
            &off[..off.len().min(12)]
        );
    }
}

//! BAE's own glow for Deep Glow (`effects::deep_glow`): how its light falls off, and
//! that it does not flicker, cut off bright values or depend on what is around its
//! images. The numbers are its own.

mod common;

use std::sync::Arc;

use bae_effects::effects::deep_glow::DeepGlow;
use bae_effects::{EffectTarget, Standalone, TargetEffect};
use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, EffectParamDef, ParamKind, Value};
use bae_render::{EffectParams, GpuImage, IRect, RenderEffect, RenderError};
use common::{F16, F32, Pixels, context, instance, software};

const RADIUS: u32 = 1;
const EXPOSURE: u32 = 2;
const BLEND: u32 = 3;
const SOURCE: u32 = 4;
const UNMULT: u32 = 5;
const ASPECT: u32 = 6;

/// A plug-in with these controls.
fn glow() -> DeepGlow {
    let slider = |id, name: &str, value: f64| EffectParamDef {
        id,
        name: name.into(),
        match_name: None,
        kind: ParamKind::Slider {
            valid_min: 0.0,
            valid_max: 2000.0,
            slider_min: 0.0,
            slider_max: 500.0,
            precision: 2,
            integer: false,
            display: "none".into(),
        },
        default: Some(Value::Float(value)),
        flags: Default::default(),
    };
    let blend = EffectParamDef {
        kind: ParamKind::Popup {
            options: vec!["Screen".into(), "Add".into()],
        },
        default: Some(Value::Int(1)),
        ..slider(BLEND, "Blend Mode", 0.0)
    };
    let unmult = EffectParamDef {
        kind: ParamKind::Checkbox,
        default: Some(Value::Bool(true)),
        ..slider(UNMULT, "Unmult", 0.0)
    };
    DeepGlow::of(&EffectDef {
        match_name: "TEST Deep Glow".into(),
        name: "Deep Glow".into(),
        category: String::new(),
        plugin: None,
        params: vec![
            slider(RADIUS, "Radius", 100.0),
            slider(EXPOSURE, "Exposure", 1.0),
            blend,
            slider(SOURCE, "Source Opacity", 100.0),
            unmult,
            slider(ASPECT, "Aspect Ratio", 1.0),
        ],
        thread_safe: true,
        gpu: true,
    })
    .unwrap()
}

/// Only the light, as it is added.
fn only_light(radius: f64) -> Vec<(u32, Value)> {
    vec![
        (RADIUS, Value::Float(radius)),
        (BLEND, Value::Int(2)),
        (SOURCE, Value::Float(0.0)),
        (UNMULT, Value::Bool(false)),
    ]
}

fn draw(
    gpu: &Arc<GpuContext>,
    target: &mut dyn EffectTarget,
    format: wgpu::TextureFormat,
    input: &Pixels,
    params: Vec<(u32, Value)>,
) -> GpuImage {
    let inst: RenderEffect = instance("TEST Deep Glow", params);
    let p = EffectParams {
        float: true,
        ..EffectParams::new(&inst)
    };
    let image = input.upload(gpu, format);
    glow().encode(target, &p, &image, input.rect).unwrap()
}

fn drawn(gpu: &Arc<GpuContext>, input: &Pixels, params: Vec<(u32, Value)>) -> Pixels {
    let mut target = Standalone::new(gpu.clone(), F32);
    let out = draw(gpu, &mut target, F32, input, params);
    target.finish().unwrap();
    Pixels::download(gpu, &out)
}

/// A white disc of `radius` pixels at `at`, its edge as much covered as it is.
fn disc(size: u32, at: [f32; 2], radius: f32) -> Pixels {
    Pixels::new(IRect::from_size(size, size), |x, y| {
        let mut n = 0;
        for i in 0..64 {
            let (u, v) = ((i % 8) as f32, (i / 8) as f32);
            let d = [
                x as f32 + (u + 0.5) / 8.0 - at[0],
                y as f32 + (v + 0.5) / 8.0 - at[1],
            ];
            n += i32::from(d[0].hypot(d[1]) < radius);
        }
        [n as f32 / 64.0; 4]
    })
}

/// What a picture's number is as light.
fn light(c: [f32; 4]) -> f32 {
    c[0].max(0.0).powf(2.4)
}

/// Light falls off with the square of the distance within the radius, and ends there.
#[test]
fn light_falls_off_with_the_square_of_the_distance() {
    let Some(gpu) = context() else { return };
    let out = drawn(&gpu, &disc(512, [256.0, 256.0], 2.0), only_light(500.0));
    let at = |r: i32| light(out.get(256 + r, 256)) * (r * r) as f32;
    let near = at(16);
    for r in [24, 32, 48, 64] {
        assert!(
            (at(r) / near - 1.0).abs() < 0.35,
            "{r}: {} of {near}",
            at(r)
        );
    }
    let short = drawn(&gpu, &disc(512, [256.0, 256.0], 2.0), only_light(100.0));
    assert!(light(short.get(256 + 80, 256)) < 1e-6);
    // The same every way.
    let (side, up) = (light(out.get(296, 256)), light(out.get(256, 296)));
    let slant = light(out.get(256 + 28, 256 + 28));
    assert!((side / up - 1.0).abs() < 0.02, "{side} {up}");
    assert!((slant / side - 1.0).abs() < 0.1, "{slant} {side}");
}

/// A point that moves by parts of a pixel glows as much in every frame.
#[test]
fn a_moving_point_does_not_flicker() {
    let Some(gpu) = context() else { return };
    let steps = if software(&gpu) { 4 } else { 12 };
    let around: Vec<f32> = (0..steps)
        .map(|i| {
            let at = [128.2 + 0.3 * i as f32, 128.1 + 0.13 * i as f32];
            let out = drawn(&gpu, &disc(256, at, 3.0), only_light(300.0));
            let ring = (0..32).map(|k| {
                let a = k as f32 / 32.0 * std::f32::consts::TAU;
                let (x, y) = (at[0] + 20.0 * a.cos(), at[1] + 20.0 * a.sin());
                light(out.get(x as i32, y as i32))
            });
            ring.sum::<f32>()
        })
        .collect();
    for pair in around.windows(2) {
        assert!((pair[1] / pair[0] - 1.0).abs() < 0.06, "{around:?}");
    }
}

/// Values above white glow as much as they are, and stay.
#[test]
fn values_above_white_glow_more() {
    let Some(gpu) = context() else { return };
    let white = disc(256, [128.0, 128.0], 4.0);
    let bright = white.map(|[r, g, b, a]| [r * 3.0, g * 3.0, b * 3.0, a]);
    let params = only_light(200.0);
    let (a, b) = (
        drawn(&gpu, &white, params.clone()),
        drawn(&gpu, &bright, params),
    );
    let ratio = light(b.get(148, 128)) / light(a.get(148, 128));
    assert!((ratio / 3f32.powf(2.4) - 1.0).abs() < 0.02, "{ratio}");
    let shown = drawn(&gpu, &bright, vec![(BLEND, Value::Int(2))]);
    assert!(shown.get(128, 128)[0] > 3.0);
}

/// A target whose images are in larger textures with something else around them, as
/// those of the renderer's pool are.
struct Roomy(Standalone);

impl EffectTarget for Roomy {
    fn declarative(
        &mut self,
        effect: &bae_plugin::DeclarativeEffect,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.declarative(effect, p, input, roi)
    }
    fn gpu(&self) -> &Arc<GpuContext> {
        self.0.gpu()
    }
    fn format(&self) -> wgpu::TextureFormat {
        self.0.format()
    }
    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.0.encoder()
    }
    fn compute_pass(&mut self) -> &mut wgpu::ComputePass<'static> {
        self.0.compute_pass()
    }
    fn allocate_format(
        &mut self,
        rect: IRect,
        _pixel_scale: f64,
        _format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        let whole = IRect::from_size(rect.width() + 40, rect.height() + 40);
        let red = Pixels::new(whole, |_, _| [9.0, 0.0, 0.0, 1.0]);
        let mut image = red.upload(self.gpu(), F32);
        image.rect = rect;
        Ok(image)
    }
    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.allocate_format(rect, pixel_scale, format)
    }
}

/// Narrow one way, some levels are much finer that way than the other.
#[test]
fn what_is_around_an_image_does_not_show() {
    let Some(gpu) = context() else { return };
    let input = disc(200, [30.0, 170.0], 20.0);
    for aspect in [1.0, 0.4] {
        let params = vec![
            (RADIUS, Value::Float(300.0)),
            (ASPECT, Value::Float(aspect)),
        ];
        let alone = drawn(&gpu, &input, params.clone());
        let mut target = Roomy(Standalone::new(gpu.clone(), F32));
        let out = draw(&gpu, &mut target, F32, &input, params);
        target.0.finish().unwrap();
        let data = bae_gpu::transfer::read_texture(&gpu, &out.texture).unwrap();
        for y in (0..200).step_by(3) {
            for x in (0..200).step_by(3) {
                let px = data.pixel(x, y);
                let red = f32::from_le_bytes(px[..4].try_into().unwrap());
                let there = alone.get(x as i32, y as i32)[0];
                assert!(
                    (red - there).abs() < 1e-3,
                    "{aspect} at {x}, {y}: {red} {there}"
                );
            }
        }
    }
}

/// The formats of 8 and 32 bit projects give the same picture.
#[test]
fn half_floats_are_enough() {
    let Some(gpu) = context() else { return };
    let input = disc(256, [100.0, 128.0], 12.0);
    let whole = drawn(&gpu, &input, vec![(RADIUS, Value::Float(400.0))]);
    let mut target = Standalone::new(gpu.clone(), F16);
    let out = draw(
        &gpu,
        &mut target,
        F16,
        &input,
        vec![(RADIUS, Value::Float(400.0))],
    );
    target.finish().unwrap();
    let half = Pixels::download(&gpu, &out);
    for (a, b) in whole.data.iter().zip(&half.data) {
        for k in 0..4 {
            assert!((a[k] - b[k]).abs() < 0.004, "{a:?} {b:?}");
        }
    }
}

//! CC Ball Action and CC Star Burst: balls with a depth, so that they cut into each other.
use super::solid::{BYTES, COLOR, Shape, Solids};
use super::{Kind, Scene};
use crate::EffectTarget;
use crate::gpu::{self, Binding, KernelKey, KernelSource, Resource, UniformWriter};
use bae_render::{GpuImage, IRect, RenderError, effect::Store};
use std::sync::Arc;

const LABEL: &str = "bae.effects.balls";

/// What gives each ball its colour.
pub(super) fn cells(rt: &gpu::Runtime) -> Result<Arc<gpu::Kernel>, RenderError> {
    rt.kernel(
        &KernelKey {
            owner: Arc::from("bae.effects/simulation"),
            entry: Arc::from("balls"),
            variant: 0,
        },
        || {
            Ok(KernelSource {
                label: LABEL,
                wgsl: bae_gpu::wgsl!("balls.wgsl").into(),
                entry: "cells",
                bindings: vec![
                    (0, Binding::Uniform(BYTES as u32)),
                    (1, Binding::Texture),
                    (2, Binding::Storage(COLOR)),
                ],
                workgroup: [8, 8, 1],
            })
        },
    )
}

/// CC Ball Action, and CC Star Burst (`stars`).
pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    roi: IRect,
    solids: &Solids,
    stars: bool,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let p = scene.p;
    let scale = p.p.scale as f32;
    let spacing = p.f(if stars { 4 } else { 6 }).max(0.).round();
    // Half the way from one to the next.
    let cell = if stars { spacing.max(1.) } else { spacing + 1. };
    // Those whose middle is on the layer.
    let [columns, rows] = scene
        .size
        .map(|size| (f64::from(size) / (2. * cell) + 0.5).floor().max(1.) as u32);
    let mut u = UniformWriter::with_size(BYTES as usize);
    u.f32s(
        0,
        &[
            roi.x0 as f32 / scale - scene.origin[0],
            roi.y0 as f32 / scale - scene.origin[1],
            roi.width() as f32 / scale,
            roi.height() as f32 / scale,
        ],
    )
    .f32s(
        16,
        &[
            scene.origin[0] * scale - input.rect.x0 as f32,
            scene.origin[1] * scale - input.rect.y0 as f32,
            input.rect.width() as f32,
            input.rect.height() as f32,
        ],
    )
    .f32s(32, &scene.size);
    let [radius, turn, twist, displace, scatter, motion, shading] = if stars {
        // Once past the camera every two seconds.
        let phase = p.f(3) / 360. + 0.5 * p.f(2) * p.p.time.as_seconds();
        [
            0.01 * p.f(5).max(0.) * cell,
            phase.rem_euclid(1.),
            0.,
            0.,
            0.02 * p.f(1) * f64::from(scene.size[0]),
            0.,
            p.f(7),
        ]
    } else {
        [
            0.02 * p.f(7).max(0.) * cell,
            p.f(3).to_radians(),
            p.f(5).to_radians(),
            p.f(11),
            p.f(1),
            // (Every four turns it starts anew.)
            0.25 * p.f(8).to_radians(),
            p.f(10),
        ]
    };
    let numbers = [
        f64::from(scale),
        cell,
        radius,
        turn,
        twist,
        displace,
        scatter,
        motion,
        shading * 0.01,
    ];
    u.f32s(40, &numbers.map(|v| v as f32))
        .u32(76, if stars { Kind::Stars } else { Kind::Ball }.seed())
        .u32(80, columns);
    let popups = if stars {
        [1; 4]
    } else {
        [9, 2, 4, 12].map(|id| p.popup(id))
    };
    for (i, v) in popups.into_iter().enumerate() {
        u.u32(84 + 4 * i, v as u32);
    }
    if !stars && p.p.store() == Store::Whole8 {
        u.f32(100, 255.);
    }
    u.u32(104, u32::from(stars))
        .f32(108, if stars { 1. } else { std::f32::consts::SQRT_2 });
    if !stars {
        let rows = crate::effects::comp_view::rows(p.p);
        for (i, row) in rows.iter().flatten().enumerate() {
            u.f32s(112 + 16 * i, row);
        }
    }
    let offset = rt.uniform(&u.bytes);
    let kernel = cells(&rt)?;
    let grid = [columns, rows];
    let colors = target.allocate_format(
        IRect::new(0, 0, columns as i32, rows as i32),
        input.pixel_scale,
        COLOR,
    )?;
    let group = rt.bind_group(
        &kernel,
        &[
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&colors.view),
        ],
    );
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernel, &group, &[offset], grid);
    drop(pass);
    let shape = if stars { Shape::Star } else { Shape::Ball };
    let area = (roi, input.pixel_scale);
    let across = 2. * radius * f64::from(scale);
    let what = (shape, columns * rows, across * across);
    solids.draw(target, what, &u.bytes, [&colors; 2], area)
}

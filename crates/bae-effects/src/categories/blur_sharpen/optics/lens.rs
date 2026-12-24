//! Camera Lens Blur, as AE 26.2.1 draws it: the mean over the outline of an iris
//! ([`super::outline`]). With running sums along the lines of the picture (lens_sums.wgsl) a
//! line of the outline costs what its two ends cost, however far apart. An outline wider than
//! [`WIDE`] takes a picture half as large, or a quarter, and so on.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError};
use glam::DVec2;

use super::outline::{self, Iris, MARGIN, RIM, Span};
use super::{Shader, image_grid};
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime};
use crate::{EffectTarget, params::Params};

const LABEL: &str = "bae.effects.optics.lens-sums";
/// Pixels to each side, across the lines, that an outline reaches at most.
const WIDE: f64 = 12.;
/// Half as large each.
const LEVELS: usize = 7;
const SPANS: usize = 144;
/// Lines one group adds up.
const LINES: u32 = 16;
const BYTES: usize = 48 + LEVELS * 32 + SPANS * 16;
/// Steps of the outline's table, for a map.
const STEPS: usize = 128;

fn kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: LABEL.into(),
        entry: entry.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        let mut bindings = vec![
            (0, Binding::Uniform(BYTES as u32)),
            (2, Binding::ReadWriteBuffer),
        ];
        match entry {
            "add_up" => bindings.push((1, Binding::Texture)),
            _ => bindings.push((3, Binding::Storage(format))),
        }
        if entry == "gather_mapped" {
            bindings.push((4, Binding::Texture));
        }
        Ok(KernelSource {
            label: LABEL,
            wgsl: crate::wgsl!("lens_sums.wgsl")
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?)
                .replace("LEVELS", &LEVELS.to_string())
                .replace("SPANS", &SPANS.to_string())
                .replace("LINES", &LINES.to_string())
                .replace("WIDE", &format!("{WIDE:.1}"))
                .replace("RIM", &RIM.to_string()),
            entry,
            bindings,
            workgroup: match entry {
                "add_up" => [LINES, 1, 1],
                _ => [8, 8, 1],
            },
        })
    })
}

pub(super) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in ["add_up", "gather", "gather_mapped"] {
        kernel(rt, format, entry)?;
    }
    shader!("lens").kernel(rt, format).map(|_| ())
}

/// How many times the picture is halved for an outline that reaches so many pixels across the
/// lines.
fn halvings(across: f64) -> usize {
    ((across / WIDE).log2().ceil().max(0.) as usize).min(LEVELS - 1)
}

/// How far around a pixel its colour comes from, in render pixels.
pub(super) fn margin(v: Params<'_>) -> i32 {
    let radius = v.f(1).max(0.) * v.p.scale + MARGIN;
    let reach = radius * v.f(5).max(1.);
    // And the pixels of the smallest picture around it.
    (reach + 4. * (radius / WIDE).max(1.)).ceil() as i32
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    v: Params<'_>,
    input: &GpuImage,
    map: Option<&GpuImage>,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let radius = v.f(1) * v.p.scale;
    if roi.is_empty() || radius <= 0. {
        return Ok(input.clone());
    }
    let radius = radius + MARGIN;
    let shader = shader!("lens");
    let grid = image_grid::grid_scale(v.p, input);
    let source = image_grid::pixel_rect(input.rect, 1. / grid);
    let repeat = v.b(21);
    let prepared = shader.dispatch(target, v, source, input, [], [0, 0])?;
    let size = map
        .map(|map| shader.dispatch(target, v, roi, input, [Some(map)], [1, 0]))
        .transpose()?;

    let iris = Iris {
        shape: v.popup(3),
        roundness: v.f(4) * 0.01,
        aspect: v.f(5).max(0.01),
        rotation: v.f(6).to_radians(),
    };
    let mut outline = iris.outline();
    let [x, y] = outline::reach(&outline);
    // The lines go along the longer way.
    let turned = y > x;
    if turned {
        outline.iter_mut().for_each(|p| *p = DVec2::new(p.y, p.x));
    }
    let across = x.min(y);
    let halvings = halvings(across * radius);
    let mut pictures = vec![prepared];
    for _ in 0..halvings {
        let last = pictures.last().expect("the picture itself");
        let half = image_grid::half_level(target, last, IRect::EMPTY, grid, repeat)?;
        pictures.push(half);
    }

    let mut u = gpu::UniformWriter::with_size(BYTES);
    let swap = |[a, b]: [i32; 2]| if turned { [b, a] } else { [a, b] };
    let mut entries = 0;
    let mut used = Vec::new();
    for (level, picture) in pictures.iter().enumerate() {
        // Without a map only the last one is read.
        if map.is_none() && level < halvings {
            continue;
        }
        let scale = picture.pixel_scale;
        let origin = [picture.rect.x0, picture.rect.y0].map(|v| (f64::from(v) / scale).round());
        let [ox, oy] = swap(origin.map(|v| v as i32));
        let [w, h] = swap(picture.texel_size().map(|v| v as i32));
        let texel = picture.origin.map(|v| v as i32);
        u.i32s(48 + level * 16, &[ox, oy, w, h]);
        let at = 48 + (LEVELS + level) * 16;
        u.i32s(at, &[texel[0], texel[1], entries as i32, 0]);
        entries += (w as u64 + 1) * h as u64;
        used.push((level, h as u32));
    }
    let rt = gpu::runtime(target.gpu());
    let sums = rt.scratch(LABEL, 16 * entries);

    let shrink = f64::from(1 << if map.is_some() { 0 } else { halvings });
    let drawn = if shrink == 1. {
        roi
    } else {
        let [x0, y0] = [roi.x0, roi.y0].map(|v| (f64::from(v) / shrink).floor() as i32 - 1);
        let [x1, y1] = [roi.x1, roi.y1].map(|v| (f64::from(v) / shrink).ceil() as i32 + 1);
        IRect::new(x0, y0, x1, y1)
    };
    let [w, h] = drawn.size();
    u.i32s(0, &[drawn.x0, drawn.y0, w as i32, h as i32])
        .u32(20, u32::from(repeat))
        .u32(24, u32::from(turned))
        .u32(28, halvings as u32);
    let list = 48 + LEVELS * 32;
    let fringe = v.f(7).clamp(0., 500.);
    if map.is_some() {
        for (i, [from, to]) in outline::table(&outline, STEPS).into_iter().enumerate() {
            u.f32s(list + i * 16, &[0., from as f32, to as f32, 0.]);
        }
        u.u32(16, STEPS as u32 + 1)
            .f32(32, radius as f32)
            .f32(36, across as f32)
            .f32(40, outline::area(&outline) as f32)
            .f32(44, outline::rim(fringe) as f32);
    } else {
        let spans = outline::spans(&outline, radius / shrink, radius, fringe);
        debug_assert!(spans.len() <= SPANS, "{}", spans.len());
        u.u32(16, spans.len() as u32);
        for (i, span) in spans.iter().take(SPANS).enumerate() {
            let Span { row, ends, weight } = span;
            let [from, to] = ends.map(|x| x as f32);
            u.f32s(list + i * 16, &[*row as f32, from, to, *weight as f32]);
        }
    }

    for (level, lines) in used {
        u.u32(28, level as u32);
        let offset = gpu::push_uniform(&rt, &u);
        let kernel = kernel(&rt, target.format(), "add_up")?;
        let resources = [
            Resource::Uniform,
            Resource::Buffer(&sums),
            Resource::View(&pictures[level].view),
        ];
        let group = rt.bind_group(&kernel, &resources);
        gpu::dispatch(
            target.compute_pass(),
            &kernel,
            &group,
            &[offset],
            [lines, 1],
        );
    }
    u.u32(28, halvings as u32);
    let offset = gpu::push_uniform(&rt, &u);
    let scale = grid * shrink;
    let out = target.allocate(image_grid::pixel_rect(drawn, scale), scale)?;
    let mut resources = vec![
        Resource::Uniform,
        Resource::Buffer(&sums),
        Resource::View(&out.view),
    ];
    resources.extend(size.as_ref().map(|size| Resource::View(&size.view)));
    let entry = match size {
        Some(_) => "gather_mapped",
        None => "gather",
    };
    let kernel = kernel(&rt, target.format(), entry)?;
    let group = rt.bind_group(&kernel, &resources);
    gpu::dispatch(target.compute_pass(), &kernel, &group, &[offset], [w, h]);
    shader.dispatch_last(target, v, roi, input, [Some(&out)], [2, 0])
}

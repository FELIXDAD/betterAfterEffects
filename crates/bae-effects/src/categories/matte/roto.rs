use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, Time};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use bae_vision::{SPAN, STROKES, Span, segments, spans};

use crate::{
    Builtin, EffectTarget, TargetEffect,
    effects::{
        image_grid,
        temporal::{self, flow},
    },
    gpu::{self, Resource, UniformWriter},
    params::Params,
    rust_builtin,
};

const LABEL: &str = "bae.vision.roto";
const SEGMENTS: usize = 240;
const BYTES: u32 = SEGMENTS as u32 + 32 * 32;

pub(super) fn builtin() -> Builtin {
    let (def, names) = super::definition::definition().build();
    rust_builtin(
        (Arc::new(Roto(def)), names),
        "roto-brush",
        "对象遮罩",
        &["rotoscope", "前景", "分割"],
    )
}

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<gpu::Kernel>, RenderError> {
    image_grid::kernel_at(
        rt,
        format,
        LABEL,
        &[bae_gpu::wgsl_str!(bae_vision::SEGMENT_SHADER)],
        entry,
        BYTES,
        4,
    )
}
pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format, "accumulate")?;
    kernel(rt, format, "region")?;
    kernel(rt, format, "regularize")?;
    kernel(rt, format, "connect")?;
    kernel(rt, format, "resolve")?;
    Ok(())
}

struct Roto(EffectDef);

fn active(p: &EffectParams<'_>) -> Option<Span> {
    spans(p.value(SPAN), p.value(STROKES))
        .into_iter()
        .find(|s| s.contains(p.time))
}
fn source(p: &EffectParams<'_>, stamp: f64) -> Option<LayerDependency> {
    let delta = Time(stamp as i64) - p.time;
    let t = p.comp_time + Time::from_seconds(delta.as_seconds() * p.layer_time_scale);
    (t != p.comp_time)
        .then(|| temporal::before_effect(p, t))
        .flatten()
}

fn frozen_input(p: &EffectParams<'_>) -> Option<LayerDependency> {
    let mut dep = crate::effects::layer_input::dependency(p, bae_vision::FROZEN, false)?;
    if let Some(bae_model::Value::Vec3([start, source, stretch])) =
        p.value(bae_vision::FROZEN_TIMING)
    {
        dep.time = Time(*start as i64)
            + Time(((p.time.0 as f64 - source) * stretch / 100.).round() as i64);
    }
    Some(dep)
}

impl Effect for Roto {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.0
    }
    fn full_surface(&self) -> bool {
        true
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        roi.union(&image_grid::layer_rect(p))
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        let Some(span) = active(p) else {
            return Vec::new();
        };
        if let Some(dep) = frozen_input(p) {
            return vec![dep];
        }
        let mut times: Vec<_> = segments(p.value(STROKES))
            .iter()
            .chain(segments(p.value(bae_vision::EDGE_STROKES)))
            .filter(|s| span.reaches(Time(s[0] as i64), p.time))
            .map(|s| s[0] as i64)
            .collect();
        times.sort_unstable();
        times.dedup();
        times
            .into_iter()
            .filter_map(|t| source(p, t as f64))
            .collect()
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

fn dispatch(
    target: &mut dyn EffectTarget,
    entry: &'static str,
    u: &UniformWriter,
    images: [&GpuImage; 4],
    roi: IRect,
    grid: f64,
) -> Result<GpuImage, RenderError> {
    let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
    dispatch_into(target, entry, u, images, roi, &out)?;
    Ok(out)
}

fn dispatch_into(
    target: &mut dyn EffectTarget,
    entry: &'static str,
    u: &UniformWriter,
    images: [&GpuImage; 4],
    roi: IRect,
    out: &GpuImage,
) -> Result<(), RenderError> {
    let rt = gpu::runtime(target.gpu());
    let k = kernel(&rt, target.format(), entry)?;
    let [a, b, c, d] = images;
    let group = rt.bind_group(
        &k,
        &[
            Resource::Uniform,
            Resource::View(&a.view),
            Resource::View(&b.view),
            Resource::View(&c.view),
            Resource::View(&d.view),
            Resource::View(&out.view),
        ],
    );
    let offset = gpu::push_uniform(&rt, u);
    gpu::dispatch(target.compute_pass(), &k, &group, &[offset], roi.size());
    Ok(())
}

/// A baked matte where nothing is masked out: full confidence, no refine
/// region (the layer shows as it is, as without strokes).
fn unmatted(target: &mut dyn EffectTarget, roi: IRect, grid: f64) -> Result<GpuImage, RenderError> {
    let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
    target
        .encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(LABEL),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 1.,
                        g: 0.,
                        b: 1.,
                        a: 1.,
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

impl TargetEffect for Roto {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let strokes = segments(p.value(STROKES));
        let bake = p
            .value(bae_vision::BAKE)
            .and_then(bae_model::Value::as_bool)
            == Some(true);
        let Some(span) = active(p).filter(|_| !strokes.is_empty()) else {
            return if bake {
                unmatted(target, roi, image_grid::grid_scale(p, input))
            } else {
                Ok(input.clone())
            };
        };
        let v = Params::new(&self.0, p);
        let grid = image_grid::grid_scale(p, input);
        let mut u = UniformWriter::with_size(BYTES as usize);
        image_grid::image_coords(&mut u, 0, input, grid);
        u.i32s(96, &image_grid::rect4(roi))
            .f32(128, (v.f(4) / grid) as f32)
            .f32(132, v.f(9) as f32);
        // A frozen matte that does not render (its layer was deleted, the
        // footage is missing) is computed from the strokes instead.
        let frozen = frozen_input(p).and_then(|dep| target.effect_layer(&dep).cloned());
        let edge_tuning = v.b(22);
        let chatter = if edge_tuning && v.popup(28) >= 3 {
            let intensity = if v.popup(28) == 4 { 0.025 } else { 0.012 };
            1.0 - (-intensity * v.f(29)).exp()
        } else {
            0.
        };
        let matte_chatter = if v.b(13) { v.f(18) / 100. } else { 0. };
        u.f32s(
            144,
            &[
                (v.f(21) / grid) as f32,
                f32::from(u8::from(v.b(20))),
                matte_chatter as f32,
                chatter as f32,
            ],
        )
        .f32s(
            160,
            &if edge_tuning {
                [
                    (v.f(24) / grid) as f32,
                    (v.f(25) / grid) as f32,
                    v.f(26) as f32 * 0.01,
                    v.f(27) as f32 * 0.01,
                ]
            } else {
                [0.; 4]
            },
        )
        .f32s(
            176,
            &[
                if v.b(37) { v.f(39) as f32 * 0.01 } else { 0. },
                (v.f(41) / grid) as f32,
                f32::from(u8::from(v.b(40))),
                f32::from(u8::from(v.b(42))),
            ],
        );
        let flags = match p.value(bae_vision::STROKE_MODES) {
            Some(bae_model::Value::FloatList(v)) => v.as_slice(),
            _ => &[],
        };
        let mut grow = false;
        let version = v.popup(1);
        u.f32(192, version as f32);
        let mut scores = frozen.clone();

        let edge_strokes = segments(p.value(bae_vision::EDGE_STROKES));
        let (live_strokes, edge_strokes) = if frozen.is_some() {
            (&[][..], &[][..])
        } else {
            (strokes, edge_strokes)
        };
        // Apply corrections in propagation order, stable within a frame.
        // The drawing order across different frames must not change the result.
        let mut groups = Vec::new();
        for (samples, edge) in [(live_strokes, false), (edge_strokes, true)] {
            let mut first = 0;
            for group in samples.chunk_by(|a, b| a[0] == b[0]) {
                let seed = Time(group[0][0] as i64);
                if span.reaches(seed, p.time) {
                    groups.push((seed.0.abs_diff(span.base.0), first, group, edge));
                }
                first += group.len();
            }
        }
        groups.sort_by_key(|entry| entry.0);
        for (_, mut ordinal, group, edge) in groups {
            let dep = source(p, group[0][0]);
            let base = match &dep {
                Some(d) => match target.effect_layer(d) {
                    Some(image) => image.clone(),
                    // The seed frame does not render (the layer is inactive
                    // there, its footage is missing): its strokes are left out.
                    None => {
                        continue;
                    }
                },
                None => input.clone(),
            };
            let field = if let Some(dep) = dep {
                let pair = flow::Pair {
                    images: [input, &base],
                    times: [p.comp_time, dep.time],
                    layer: &dep.layer,
                    roi,
                    grid,
                    detail: if version >= 3 || (version == 2 && v.popup(2) == 2) {
                        50.
                    } else {
                        25.
                    },
                    analysis: Default::default(),
                };
                Some(pair.forward(target)?.grid_image(grid))
            } else {
                None
            };
            let motion = field.as_ref().unwrap_or(input);
            image_grid::image_coords(&mut u, 32, &base, grid);
            image_grid::image_coords(&mut u, 64, motion, grid);
            for chunk in group.chunks(32) {
                u.u32(112, chunk.len() as u32)
                    .u32(116, u32::from(field.is_some()))
                    .u32(120, u32::from(scores.is_some()));
                for (i, s) in chunk.iter().enumerate() {
                    let mode = flags.get(ordinal).copied().unwrap_or(0.);
                    grow |= !edge && s[1] > 0. && mode != 1.;
                    let at = SEGMENTS + 32 * i;
                    u.f32s(at, &[s[2], s[3], s[4], s[5]].map(|v| (v / grid) as f32))
                        .f32(at + 16, (s[1] / grid) as f32)
                        .f32(at + 24, f32::from(u8::from(edge)))
                        .f32(at + 28, mode as f32);
                    ordinal += 1;
                }
                scores = Some(dispatch(
                    target,
                    "accumulate",
                    &u,
                    [input, &base, motion, scores.as_ref().unwrap_or(input)],
                    roi,
                    grid,
                )?);
                // Each pass over the layer its own submission (see
                // `EffectTarget::flush`).
                target.flush();
            }
        }
        // Nothing could be propagated: the layer as it is.
        let Some(mut scores) = scores else {
            return if bake {
                unmatted(target, roi, grid)
            } else {
                Ok(input.clone())
            };
        };
        // Flood from the labelled pixels through the connected region at
        // successively finer scales, before baking or applying matte controls.
        let shortest = roi.width().min(roi.height());
        if grow && version > 1 && shortest >= 16 {
            // Reuse the two score textures even on a long 4K span.
            let mut scratch = dispatch(
                target,
                "region",
                &u,
                [input, input, input, &scores],
                roi,
                grid,
            )?;
            dispatch_into(
                target,
                "regularize",
                &u,
                [input, input, input, &scratch],
                roi,
                &scores,
            )?;
            let max_stride = (shortest / 24).max(1).next_power_of_two().min(128);
            let fine = (0..max_stride.ilog2()).rev().map(|i| 1 << i);
            for stride in std::iter::repeat_n(max_stride, 13)
                .chain(fine)
                .chain([4, 2, 1])
            {
                u.u32(112, stride);
                dispatch_into(
                    target,
                    "connect",
                    &u,
                    [input, input, input, &scores],
                    roi,
                    &scratch,
                )?;
                std::mem::swap(&mut scratch, &mut scores);
            }
        }
        let width = if v.b(13) {
            (0.02 + v.f(15) * 0.003) * (1.5 - v.f(16) * 0.01)
        } else {
            0.02
        };
        if let Some(img) = &frozen {
            let mut aligned = img.clone();
            aligned.rect = IRect::new(
                p.layer_bounds.x0,
                p.layer_bounds.y0,
                p.layer_bounds.x0 + img.rect.width() as i32,
                p.layer_bounds.y0 + img.rect.height() as i32,
            );
            image_grid::image_coords(&mut u, 32, &aligned, grid);
        }
        let format = match p.value(bae_vision::FROZEN_FORMAT) {
            Some(bae_model::Value::Int(bae_vision::FROZEN_RGB)) => 1,
            _ => 2,
        };
        u.u32(116, if frozen.is_some() { format } else { 0 })
            .u32(120, u32::from(bake));
        u.f32(136, width as f32)
            .f32(140, if v.b(13) { v.f(17) as f32 * 0.003 } else { 0. })
            .u32(124, u32::from(v.b(12)));
        // The Layer panel's Alpha Boundary / Overlay and X-ray (preview only).
        let mode = match p.value(bae_vision::VIEW) {
            Some(bae_model::Value::Int(m)) => *m as f32,
            _ => 0.,
        };
        let xray = p
            .value(bae_vision::XRAY)
            .and_then(bae_model::Value::as_bool)
            == Some(true);
        let color = match p.value(bae_vision::VIEW_COLOR) {
            Some(bae_model::Value::Color(c)) => c.map(|v| v as f32),
            _ => [1., 0., 1., 0.5],
        };
        u.f32s(208, &[mode, f32::from(u8::from(xray)), 0., 0.])
            .f32s(224, &color);
        dispatch(
            target,
            "resolve",
            &u,
            [input, input, input, &scores],
            roi,
            grid,
        )
    }
}

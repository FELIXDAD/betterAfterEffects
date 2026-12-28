use std::{hash::BuildHasher, sync::Arc};

use bae_gpu::wgpu;
use bae_model::{EffectDef, Time};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use bae_vision::{SPAN, STROKES, Span, spans};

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

mod chain;
mod cut;

use chain::{Kept, Known, Mattes, Route};
use cut::{Cutter, Follow, Grid, Mark};

const LABEL: &str = "bae.vision.roto";
const BYTES: u32 = 192;

pub(super) fn builtin() -> Builtin {
    let (def, names) = super::definition::definition().build();
    rust_builtin(
        (
            Arc::new(Roto {
                def,
                mattes: Mattes::default(),
            }),
            names,
        ),
        "roto-brush",
        "对象遮罩",
        &["rotoscope", "前景", "分割"],
    )
}

fn kernel(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<Arc<gpu::Kernel>, RenderError> {
    image_grid::kernel_at(
        rt,
        format,
        LABEL,
        &[bae_gpu::Wgsl::plain(bae_gpu::wgsl_str!(
            bae_vision::SEGMENT_SHADER
        ))],
        "resolve",
        BYTES,
        2,
    )
}
pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format)?;
    cut::prewarm(rt, format)?;
    // Its first run compiles its last stages.
    flow::prewarm(rt, format)
}

struct Roto {
    def: EffectDef,
    mattes: Mattes,
}

fn active(p: &EffectParams<'_>) -> Option<Span> {
    spans(p.value(SPAN), p.value(STROKES))
        .into_iter()
        .find(|s| s.contains(p.time))
}
/// The layer without the effect at layer time `at`; none for this frame.
fn source(p: &EffectParams<'_>, at: Time) -> Option<LayerDependency> {
    let delta = at - p.time;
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
        &self.def
    }
    /// For [`EffectParams::document`].
    fn parameter_keys(&self) -> bool {
        true
    }
    fn traces_inputs(&self) -> bool {
        true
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
        if spanless(p) {
            return Vec::new();
        }
        let route = Route::new(p, span);
        let grid = Grid::new(image_grid::layer_rect(p), 1. / p.scale);
        self.mattes.pace();
        let plan = self
            .mattes
            .plan(p, &route, key(p, &grid, span, follow(&self.def, p)));
        let times = self.mattes.ask(p, &route, plan);
        times.into_iter().filter_map(|t| source(p, t)).collect()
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
    u: &UniformWriter,
    [input, scores]: [&GpuImage; 2],
    roi: IRect,
    grid: f64,
) -> Result<GpuImage, RenderError> {
    let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
    let rt = gpu::runtime(target.gpu());
    let k = kernel(&rt, target.format())?;
    let group = rt.bind_group(
        &k,
        &[
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&scores.view),
            Resource::View(&out.view),
        ],
    );
    let offset = gpu::push_uniform(&rt, u);
    gpu::dispatch(target.compute_pass(), &k, &group, &[offset], roi.size());
    Ok(out)
}

/// Whether there is nothing to select with.
fn spanless(p: &EffectParams<'_>) -> bool {
    bae_vision::segments(p.value(STROKES)).is_empty()
}

/// Search Radius and Edge Detection; AE greys the latter without the classic
/// controls.
fn follow(def: &EffectDef, p: &EffectParams<'_>) -> Follow {
    let v = Params::new(def, p);
    let classic = v.popup(1) == 1 || v.b(6);
    Follow {
        search: v.f(4),
        pull: match v.popup(9) {
            1 if classic => 1.6,
            3 if classic => 0.6,
            _ => 1.,
        },
    }
}

/// Stands for all a frame's matte depends on besides the strokes and the
/// picture.
fn key(p: &EffectParams<'_>, grid: &Grid, span: Span, follow: Follow) -> u64 {
    rustc_hash::FxBuildHasher.hash_one((
        grid.size,
        grid.step,
        grid.origin,
        grid.scale.to_bits(),
        span.base.0,
        p.linear,
        follow.search.to_bits(),
        follow.pull.to_bits(),
    ))
}

/// The matte is on its way: the frame is rendered again to go on.
fn unfinished() -> RenderError {
    bae_gpu::warm_up::request_redraw();
    RenderError::Unfinished("Object Matte is following the subject".into())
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

impl Roto {
    /// The matte of this frame ([`Cutter::enlarge`]); none when no frame up
    /// to here had both a picture and strokes.
    fn matte(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
        span: Span,
    ) -> Result<Option<GpuImage>, RenderError> {
        // The mattes are kept: none is made from a picture still to come.
        if target.late() {
            return Err(bae_render::warming_up("a picture Object Matte reads"));
        }
        let grid = image_grid::grid_scale(p, input);
        let layer = if p.layer_bounds.is_empty() {
            roi
        } else {
            image_grid::layer_rect(p)
        };
        let cells = Grid::new(layer, grid);
        let route = Route::new(p, span);
        let follow = follow(&self.def, p);
        let key = key(p, &cells, span, follow);
        let plan = self.mattes.plan(p, &route, key);
        let picture = |target: &dyn EffectTarget, t: Time| {
            if t == p.time {
                return Ok(Some(input.clone()));
            }
            let image = source(p, t).and_then(|d| target.effect_layer(&d).cloned());
            // Not there because the mattes known have changed since the
            // frame was planned; otherwise the layer does not render there.
            if image.is_none() && !self.mattes.asked(p, t) {
                return Err(unfinished());
            }
            Ok(image)
        };
        // Whose picture and matte the next step starts from.
        let mut last: Option<(wgpu::Buffer, GpuImage, Time)> = None;
        let mut shown = span.base;
        // The frame gone on from, when its picture is the one it had.
        let mut seen = None;
        if let Some(from) = &plan.from {
            shown = from.0.shown;
            if let Some(matte) = from.0.matte.clone() {
                // Kept for this frame, from an earlier picture: there was none
                // here.
                let image = if plan.frames.is_empty() && shown != p.time {
                    Some(input.clone())
                } else {
                    let image = picture(target, shown)?;
                    match self.mattes.agrees(p, key, from, image.as_ref()) {
                        Known::Not => return Err(unfinished()),
                        Known::Likely => {}
                        Known::Surely => seen = Some((from.1, shown)),
                    }
                    image
                };
                last = image.map(|image| (matte, image, shown));
            }
        }
        let gpu = target.gpu().clone();
        let spare = self.mattes.spare(&gpu, &cells, seen);
        let mut cutter = Cutter::new(target, cells, p.linear, follow, spare);
        // Unless it is the picture this workspace has seen last.
        if let Some((_, image, _)) = &last
            && (seen.is_none() || cutter.space.looked != seen)
        {
            cutter.look(image, 1)?;
        }
        let mut frames = Vec::with_capacity(plan.frames.len());
        for &t in &plan.frames {
            let image = picture(cutter.target, t)?;
            let seeds = route.seeds(t, grid);
            let selects = seeds
                .iter()
                .any(|s| matches!(s.mark, Mark::Foreground | Mark::Background));
            if let Some(image) = image.filter(|_| last.is_some() || !seeds.is_empty()) {
                let strokes = cutter.seeds(&seeds);
                let count = seeds.len() as u32;
                if let Some((matte, ..)) = &last {
                    cutter.look(&image, 1)?;
                    let field = cutter.motion(matte)?;
                    if selects {
                        // Without them first: only what they touch changes.
                        cutter.advance(matte, &field, &strokes, 0)?;
                        cutter.hold()?;
                    }
                    cutter.advance(matte, &field, &strokes, count)?;
                    if selects {
                        cutter.correct(&image)?;
                    }
                } else {
                    cutter.look(&image, 2)?;
                    cutter.select(&seeds, &strokes)?;
                }
                let matte = cutter.finish()?;
                // A step is a submission of its own ([`EffectTarget::flush`]).
                cutter.target.flush();
                shown = t;
                last = Some((matte, image, t));
            }
            let matte = last.as_ref().map(|(m, ..)| m.clone());
            let picture = last.as_ref().and_then(|(_, image, _)| image.content_key());
            frames.push((t, Kept::new(matte, shown, picture, shown == p.time)));
        }
        let mut out = None;
        if plan.whole
            && let Some((matte, ..)) = &last
        {
            // The strokes with exact outlines.
            let mut seeds = route.seeds(p.time, grid);
            if seeds
                .iter()
                .all(|s| matches!(s.mark, Mark::Foreground | Mark::Background))
            {
                seeds.clear();
            }
            let strokes = cutter.seeds(&seeds);
            out = Some(cutter.enlarge(input, matte, &strokes, seeds.len() as u32, roi)?);
            cutter.target.flush();
        }
        // (A frame without a picture of its own has been looked at instead of
        // the one shown.)
        let looked = last.map(|(.., t)| t);
        let looked = looked.filter(|t| !frames.is_empty() || *t == p.time);
        let chain = plan.from.map(|(_, chain)| chain);
        let space = (cutter.space, looked);
        self.mattes
            .keep(&gpu, p, (&route, key), chain, frames, space);
        if plan.whole {
            Ok(out)
        } else {
            Err(unfinished())
        }
    }
}

impl TargetEffect for Roto {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let bake = p
            .value(bae_vision::BAKE)
            .and_then(bae_model::Value::as_bool)
            == Some(true);
        let Some(span) = active(p).filter(|_| !spanless(p)) else {
            return if bake {
                unmatted(target, roi, image_grid::grid_scale(p, input))
            } else {
                Ok(input.clone())
            };
        };
        let v = Params::new(&self.def, p);
        let grid = image_grid::grid_scale(p, input);
        let mut u = UniformWriter::with_size(BYTES as usize);
        image_grid::image_coords(&mut u, 0, input, grid);
        u.i32s(64, &image_grid::rect4(roi));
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
            112,
            &[
                (v.f(21) / grid) as f32,
                f32::from(u8::from(v.b(20))),
                matte_chatter as f32,
                chatter as f32,
            ],
        )
        .f32s(
            128,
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
            144,
            &[
                if v.b(37) { v.f(39) as f32 * 0.01 } else { 0. },
                (v.f(41) / grid) as f32,
                f32::from(u8::from(v.b(40))),
                f32::from(u8::from(v.b(42))),
            ],
        );
        let scores = match &frozen {
            Some(image) => Some(image.clone()),
            None => self.matte(target, p, input, roi, span)?,
        };
        // Nothing could be selected: the layer as it is.
        let Some(scores) = scores else {
            return if bake {
                unmatted(target, roi, grid)
            } else {
                Ok(input.clone())
            };
        };
        let width = if v.b(13) {
            (0.02 + v.f(15) * 0.003) * (1.5 - v.f(16) * 0.01)
        } else {
            0.02
        };
        if frozen.is_some() {
            let mut aligned = scores.clone();
            aligned.rect = IRect::new(
                p.layer_bounds.x0,
                p.layer_bounds.y0,
                p.layer_bounds.x0 + scores.rect.width() as i32,
                p.layer_bounds.y0 + scores.rect.height() as i32,
            );
            image_grid::image_coords(&mut u, 32, &aligned, grid);
        } else {
            image_grid::image_coords(&mut u, 32, &scores, grid);
        }
        let format = match p.value(bae_vision::FROZEN_FORMAT) {
            Some(bae_model::Value::Int(format)) if frozen.is_some() => *format as u32,
            _ if frozen.is_some() => 0,
            _ => bae_vision::FROZEN_DISTANCE as u32,
        };
        u.u32(80, format)
            .u32(84, u32::from(bake))
            .u32(88, u32::from(v.b(12)))
            .f32(96, width as f32)
            .f32(100, if v.b(13) { v.f(17) as f32 * 0.003 } else { 0. });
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
        // (The outline's distance in `scores` goes over 32 layer pixels.)
        let refined = if edge_tuning { v.f(24) / 32. } else { 0. };
        u.f32s(160, &[mode, f32::from(u8::from(xray)), refined as f32, 0.])
            .f32s(176, &color);
        dispatch(target, &u, [input, &scores], roi, grid)
    }
}

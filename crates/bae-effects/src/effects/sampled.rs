//! A layer-space compute pass for effects with auxiliary images. Each parameter
//! occupies its AE disk-ID slot. This keeps the CPU and WGSL layouts identical.
pub(crate) mod lights;
use super::{cc_map, image_grid, layer_input};
use crate::{
    EffectTarget, TargetEffect, drawn,
    gpu::{self, Resource, UniformWriter},
    params::Params,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError,
    effect::LayerDependency,
};

const SLOTS: usize = 233;
const HEADER: usize = 224;
const BYTES: u32 = (HEADER + SLOTS * 16) as u32;
/// `store` in sampled.wgsl.
pub(crate) const STORE: usize = 204;

pub(crate) struct Shader {
    pub label: &'static str,
    /// The WGSL in parts, joined when the kernel is first built: shared files
    /// (`sampled.wgsl`, `generated_blend.wgsl`, …) are then embedded once
    /// instead of once per shader that `concat!`s them.
    pub source: &'static [bae_gpu::Wgsl],
}

impl Shader {
    pub(crate) fn kernel(
        &self,
        rt: &gpu::Runtime,
        format: wgpu::TextureFormat,
    ) -> Result<std::sync::Arc<gpu::Kernel>, RenderError> {
        self.kernel_at(rt, format, "main")
    }

    /// The kernel of another `@compute` entry point in the same source.
    pub(crate) fn kernel_at(
        &self,
        rt: &gpu::Runtime,
        format: wgpu::TextureFormat,
        entry: &'static str,
    ) -> Result<std::sync::Arc<gpu::Kernel>, RenderError> {
        image_grid::kernel_at(rt, format, self.label, self.source, entry, BYTES, 5)
    }

    pub fn dispatch<const N: usize>(
        &self,
        target: &mut dyn EffectTarget,
        v: Params<'_>,
        roi: IRect,
        input: &GpuImage,
        aux: [Option<&GpuImage>; N],
        stage: [u32; 2],
    ) -> Result<GpuImage, RenderError> {
        self.dispatch_at("main", target, v, roi, input, aux, stage, |_, _| {})
    }

    /// [`Self::dispatch`] of an effect's result, not of a step on the way.
    pub fn dispatch_last<const N: usize>(
        &self,
        target: &mut dyn EffectTarget,
        v: Params<'_>,
        roi: IRect,
        input: &GpuImage,
        aux: [Option<&GpuImage>; N],
        stage: [u32; 2],
    ) -> Result<GpuImage, RenderError> {
        self.dispatch_at("main", target, v, roi, input, aux, stage, |u, _| {
            u.u32(STORE, v.p.store() as u32);
        })
    }

    /// [`Self::dispatch`] through entry point `entry`; `extra` writes uniforms
    /// past the parameter slots (given the header size).
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_at<const N: usize>(
        &self,
        entry: &'static str,
        target: &mut dyn EffectTarget,
        v: Params<'_>,
        roi: IRect,
        input: &GpuImage,
        aux: [Option<&GpuImage>; N],
        stage: [u32; 2],
        extra: impl FnOnce(&mut UniformWriter, usize),
    ) -> Result<GpuImage, RenderError> {
        const { assert!(N <= 4) };
        let rt = gpu::runtime(target.gpu());
        let kernel = self.kernel_at(&rt, target.format(), entry)?;
        let grid = image_grid::grid_scale(v.p, input);
        let layer = if v.p.layer_bounds.is_empty() {
            image_grid::pixel_rect(input.rect, 1. / grid)
        } else {
            image_grid::layer_rect(v.p)
        };
        let out = drawn::output(target, &kernel, image_grid::pixel_rect(roi, grid), grid)?;
        let mut u = UniformWriter::with_size(BYTES as usize);
        let mut presence = 0;
        image_grid::image_coords(&mut u, 0, input, grid);
        let maps = std::array::from_fn::<_, 4, _>(|i| {
            if let Some(image) = aux.get(i).copied().flatten() {
                presence |= 1 << i;
                image_grid::image_coords(&mut u, (i + 1) * 32, image, grid);
                image
            } else {
                input
            }
        });
        u.i32s(160, &image_grid::rect4(roi))
            .i32s(176, &image_grid::rect4(layer))
            .u32(192, presence)
            .u32(196, stage[0])
            .u32(200, stage[1])
            .u32(STORE, v.p.step() as u32)
            .f32(208, v.p.scale as f32)
            .f32(212, v.p.time.as_seconds() as f32)
            .f32(216, (1.0 / v.p.time_step.as_seconds()) as f32);
        for p in &v.def.params {
            let i = p.id as usize;
            if i >= SLOTS {
                continue;
            }
            let offset = HEADER + i * 16;
            match v.value(p.id) {
                Some(Value::Color(c)) => {
                    u.f32s(offset, &c.map(|x| x as f32));
                }
                Some(Value::Vec2(_)) => {
                    if let Some(point) = v.render_point(
                        p,
                        [f64::from(layer.x0), f64::from(layer.y0)],
                        layer.size().map(f64::from),
                    ) {
                        u.f32s(offset, &point.map(|v| v as f32));
                    }
                }
                Some(Value::Int(_) | Value::Bool(_) | Value::Float(_)) => {
                    u.f32(offset, v.f(p.id) as f32);
                }
                _ => {}
            }
        }
        lights::write(v.p.scene, &mut u, HEADER);
        extra(&mut u, HEADER);
        let offset = gpu::push_uniform(&rt, &u);
        let resources = [
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&maps[0].view),
            Resource::View(&maps[1].view),
            Resource::View(&maps[2].view),
            Resource::View(&maps[3].view),
            Resource::View(&out.view),
        ];
        drawn::run(target, &kernel, &resources, offset, &out, roi.size());
        Ok(out)
    }
}

pub(crate) type Region = fn(Params<'_>, IRect) -> IRect;

pub(crate) fn unchanged(_: Params<'_>, roi: IRect) -> IRect {
    roi
}

/// A single-pass effect. Each algorithm declares its input footprint and output bounds.
pub(crate) struct Sampled {
    pub def: EffectDef,
    pub shader: &'static Shader,
    pub mode: u32,
    pub inputs: &'static [(u32, bool)],
    pub read: Region,
    pub bounds: Region,
    /// Its "Using" popup, when it can shade with the comp's lights (AE Lights = 2).
    pub lights: Option<u32>,
}

impl Effect for Sampled {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        self.scene_lights(p)
    }
    /// "Using: AE Lights": the comp lights shade it (and key its cache).
    fn scene_lights(&self, p: &EffectParams<'_>) -> bool {
        self.lights
            .is_some_and(|id| Params::new(&self.def, p).popup(id) == 2)
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            roi
        } else {
            (self.read)(Params::new(&self.def, p), roi)
        }
    }
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        (self.bounds)(Params::new(&self.def, p), input)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.inputs
            .iter()
            .filter_map(|&(id, own)| layer_input::dependency(p, id, own))
            .collect()
    }
    fn accepts_aligned_layer_roi(&self) -> bool {
        self.def.match_name == "ADBE Set Matte3"
    }
    fn keeps_opaque(&self, _: &RenderEffect) -> bool {
        self.def.match_name == "CS Vignette"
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

impl TargetEffect for Sampled {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let mut maps = [None, None, None, None];
        for (slot, &(id, own)) in self.inputs.iter().enumerate() {
            if let Some(dep) = layer_input::dependency(p, id, own) {
                maps[slot] = target.effect_layer(&dep).cloned().or_else(|| {
                    (own && p.layer_bounds.is_empty() && p.value(id).is_none())
                        .then(|| input.clone())
                });
            }
        }
        let aux = maps.each_ref().map(Option::as_ref);
        self.shader.dispatch_last(
            target,
            Params::new(&self.def, p),
            roi,
            input,
            aux,
            [self.mode, u32::from(p.aligned_layer_roi)],
        )
    }
}

/// One that draws in space, seen by the comp's camera ([`super::comp_view`]): in the slots
/// from [`VIEW`], which are empty when it has a view of its own.
pub(crate) struct Viewed(pub Sampled);

/// (Of no parameter of theirs.)
const VIEW: usize = 40;

impl Effect for Viewed {
    fn def(&self) -> &EffectDef {
        self.0.def()
    }
    /// The comp's camera (it keys the cache).
    fn uses_scene(&self, _: &EffectParams<'_>) -> bool {
        true
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        self.0.input_roi(p, roi)
    }
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        self.0.output_bounds(p, input)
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

impl TargetEffect for Viewed {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let s = &self.0;
        let v = Params::new(&s.def, p);
        let write = |u: &mut UniformWriter, header: usize| {
            u.u32(STORE, p.store() as u32);
            for (i, row) in super::comp_view::rows(p).iter().flatten().enumerate() {
                u.f32s(header + (VIEW + i) * 16, row);
            }
        };
        s.shader
            .dispatch_at("main", target, v, roi, input, [], [s.mode, 0], write)
    }
}

/// The CC effects whose surface is another layer's Property (control 3): the first
/// input arrives as that, on all of the layer and under Softness (control 4), for its
/// slopes to be found in one pass ([`super::cc_map`]); whether in whole numbers.
pub(crate) struct Bumped(pub Sampled, pub bool);

impl Effect for Bumped {
    fn def(&self) -> &EffectDef {
        self.0.def()
    }
    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        self.0.uses_scene(p)
    }
    fn scene_lights(&self, p: &EffectParams<'_>) -> bool {
        self.0.scene_lights(p)
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        self.0.input_roi(p, roi)
    }
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        self.0.output_bounds(p, input)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.0.layer_dependencies(p)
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

impl TargetEffect for Bumped {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let s = &self.0;
        let (layer, own) = s.inputs[0];
        let bump = layer_input::dependency(p, layer, own).and_then(|dep| {
            target.effect_layer(&dep).cloned().or_else(|| {
                (p.layer_bounds.is_empty() && p.value(layer).is_none()).then(|| input.clone())
            })
        });
        let v = Params::new(&s.def, p);
        let bump = bump
            .map(|b| {
                let property = cc_map::Property {
                    index: v.popup(3) as u32,
                    surface: true,
                    whole: self.1,
                };
                cc_map::cc_map(target, p, input, &b, property, v.f(4))
            })
            .transpose()?;
        s.shader
            .dispatch_last(target, v, roi, input, [bump.as_ref()], [s.mode, 0])
    }
}

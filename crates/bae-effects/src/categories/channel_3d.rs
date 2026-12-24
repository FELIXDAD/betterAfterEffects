//! Auxiliary footage effects in source-layer coordinates.
mod depth;
mod ids;
mod kernel;
use bae_model::effect::exr as settings;

use crate::{
    Builtin, EffectTarget, Registry, TargetEffect,
    catalog::DefBuilder,
    effects::{image_grid, layer_input, sampled::Shader},
    gpu,
    params::Params,
    rust_builtin,
};
use bae_gpu::{channels::FootageChannels, wgpu};
use bae_model::{EffectDef, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError,
    effect::{LayerDependency, LayerStage},
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Method {
    Extract,
    Focus,
    Matte,
    Fog,
    IdMatte,
    Crypto,
    Routing,
    Identifier,
}

struct ChannelEffect {
    def: EffectDef,
    method: Method,
}

pub(crate) fn register(r: &mut Registry) {
    r.native(prewarm, depth::entries());
    r.native(prewarm, ids::entries());
}

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel::pipeline(rt, format)?;
    NOTHING.kernel(rt, format)?;
    Ok(())
}

fn entry(builder: DefBuilder, method: Method, slug: &str, zh: &str) -> Builtin {
    let (def, labels) = builder.build();
    rust_builtin(
        (Arc::new(ChannelEffect { def, method }), labels),
        slug,
        zh,
        &["EXR", "3D 通道"],
    )
}

static NOTHING: Shader = Shader {
    label: "bae.effects.channel_3d.nothing",
    source: &[
        crate::wgsl!("../effects/sampled.wgsl"),
        bae_gpu::Wgsl::plain(
            "fn evaluate(p: vec2f) -> vec4f {
    return vec4f(vec3f(0.0), fx_bilinear(input_tex, u.images[0], p, false).a);
}",
        ),
    ],
};

fn source(p: &EffectParams<'_>) -> Option<LayerDependency> {
    Some(LayerDependency {
        layer: layer_input::own_layer(p)?,
        time: p.comp_time,
        stage: LayerStage::Source,
    })
}

impl Effect for ChannelEffect {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if self.method == Method::Focus && !roi.is_empty() {
            let radius = Params::new(&self.def, p).f(2) * p.scale;
            roi.inflate(radius.ceil() as i32)
        } else {
            roi
        }
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        let mut deps: Vec<_> = source(p).into_iter().collect();
        if self.method == Method::Fog {
            deps.extend(layer_input::dependency(p, 7, false));
        }
        deps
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

impl TargetEffect for ChannelEffect {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let footage = source(p).and_then(|dep| target.effect_layer(&dep)).cloned();
        let channels = (input.channels.clone())
            .or_else(|| footage.as_ref().and_then(|image| image.channels.clone()));
        let Some(channels) = channels.as_ref() else {
            // EXtractoR draws black where the footage has no channels to choose from.
            if self.method == Method::Routing && footage.is_some() && !roi.is_empty() {
                let v = Params::new(&self.def, p);
                return NOTHING.dispatch_last(target, v, roi, input, [None], [0, 0]);
            }
            return Ok(input.clone());
        };
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let params = Params::new(&self.def, p);
        let ramp = (self.method == Method::Fog)
            .then(|| layer_input::dependency(p, 7, false))
            .flatten()
            .and_then(|dep| target.effect_layer(&dep))
            .cloned();
        let rt = gpu::runtime(target.gpu());
        let kernel = kernel::pipeline(&rt, target.format())?;
        let grid = image_grid::grid_scale(p, input);
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let mut u = gpu::UniformWriter::with_size(kernel::BYTES as usize);
        image_grid::image_coords(&mut u, 0, input, grid);
        image_grid::image_coords(&mut u, 32, ramp.as_ref().unwrap_or(input), grid);
        u.i32s(64, &image_grid::rect4(roi))
            .u32(96, self.method as u32)
            .f32(100, grid as f32)
            .u32(104, p.store() as u32)
            .u32(108, u32::from(ramp.is_some()));
        for id in 1..=8 {
            let at = 112 + id as usize * 16;
            if let Some(Value::Color(c)) = params.value(id) {
                u.f32s(at, &c.map(|x| x as f32));
            } else {
                u.f32(at, params.f(id) as f32);
            }
        }
        let (planes, objects) =
            ids::uniforms(self.method, channels, params, &mut u).ok_or_else(|| {
                RenderError::Other("could not load requested EXR channel planes".into())
            })?;
        let selected = if objects.is_empty() {
            rt.scratch("bae.effects.empty_ids", 4)
        } else {
            use wgpu::util::DeviceExt;
            let bytes: Vec<_> = objects.into_iter().flat_map(u32::to_le_bytes).collect();
            rt.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae.effects.selected_ids"),
                    contents: &bytes,
                    usage: wgpu::BufferUsages::STORAGE,
                })
        };
        let offset = gpu::push_uniform(&rt, &u);
        let group = rt.bind_group(
            &kernel,
            &[
                gpu::Resource::Uniform,
                gpu::Resource::View(&input.view),
                gpu::Resource::View(&planes.words),
                gpu::Resource::View(&ramp.as_ref().unwrap_or(input).view),
                gpu::Resource::View(&out.view),
                gpu::Resource::View(&planes.halves),
                gpu::Resource::Buffer(&selected),
            ],
        );
        let mut profiler = crate::profile::PROFILER.lock();
        let timestamp_writes = profiler.as_mut().and_then(|timer| {
            let scope = timer.scope(self.def.match_name.clone())?;
            Some(timer.compute_pass_writes(scope))
        });
        let mut pass = target
            .encoder()
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bae.effects.channel_3d"),
                timestamp_writes,
            });
        gpu::dispatch(&mut pass, &kernel, &group, &[offset], roi.size());
        Ok(out)
    }
}

fn plane(channels: &FootageChannels, names: &[&str]) -> i32 {
    channels.info.find(names).map_or(-1, |index| index as i32)
}

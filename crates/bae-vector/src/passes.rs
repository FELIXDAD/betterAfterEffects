//! Shape blend modes Vello does not have: AE's Linear Burn, Darker Color, Add,
//! Lighter Color, Linear Light, Vivid Light, Pin Light and Hard Mix
//! (AE-SHP-005, [`BlendMode::needs_passes`]).
//!
//! A group or paint in such a mode is drawn in passes: what is below it in its
//! group is rendered, the item on its own, and a compute pass blends the two
//! with AE's formula (bae-render's layer formulas; Darker / Lighter Color pick
//! by luminance and Hard Mix needs a sum above 1, as AE 26.2.1 draws shapes).
//! The result is the bottom image of what is drawn next in the group, so items
//! above it blend with it as with anything else. A group with such an item
//! inside is rendered first and drawn into its parent as an image.

use std::sync::OnceLock;

use bae_gpu::{GpuContext, wgpu};
use bae_render::RenderError;
use kurbo::{Affine, Rect};
use vello::peniko::{self, ImageBrush, ImageData, ImageQuality};

use crate::paint::BlendMode;
use crate::render::{VelloRenderer, begin_layer, encode_item, end_layer};
use crate::scene::{DrawItem, LayerDraw, VectorScene, needs_passes};

/// Renders `vs` like [`VelloRenderer::render`] (a `width × height` straight
/// alpha texture), in passes; `transform` maps layer space to texels and
/// `clip` (in the space `transform` maps from) limits what shows.
pub(crate) fn render(
    renderer: &VelloRenderer,
    gpu: &GpuContext,
    vs: &VectorScene,
    transform: Affine,
    clip: Option<Rect>,
    width: u32,
    height: u32,
) -> Result<wgpu::Texture, RenderError> {
    let mut passes = Passes {
        renderer,
        gpu,
        transform,
        viewport: Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
        width,
        height,
        images: Vec::new(),
    };
    let result = (|| {
        let out = passes.list(&vs.items)?;
        match clip {
            None => Ok(out),
            Some(clip) => {
                let mut scene = vello::Scene::new();
                scene.push_clip_layer(peniko::Fill::NonZero, transform, &clip);
                passes.draw_texture(&mut scene, &out)?;
                scene.pop_layer();
                passes.flush(&scene)
            }
        }
    })();
    passes.release();
    result
}

struct Passes<'a> {
    renderer: &'a VelloRenderer,
    gpu: &'a GpuContext,
    transform: Affine,
    viewport: Rect,
    width: u32,
    height: u32,
    /// Textures registered with Vello for this render.
    images: Vec<ImageData>,
}

impl Passes<'_> {
    /// `items` (one group's content, transparent below) as a texture.
    fn list(&mut self, items: &[DrawItem]) -> Result<wgpu::Texture, RenderError> {
        let mut scene = vello::Scene::new();
        // The texture at the bottom of `scene`, and whether anything is drawn
        // over it.
        let mut below: Option<wgpu::Texture> = None;
        let mut over = false;
        for item in items {
            match item {
                DrawItem::Layer(l) if l.blend.needs_passes() => {
                    let dst = match &below {
                        Some(t) if !over => t.clone(),
                        _ => self.flush(&scene)?,
                    };
                    let src = self.isolated(l)?;
                    let out = self.blend(l.blend, l.opacity, &src, &dst)?;
                    scene = vello::Scene::new();
                    self.draw_texture(&mut scene, &out)?;
                    below = Some(out);
                    over = false;
                }
                DrawItem::Layer(l) if needs_passes(&l.items) => {
                    let content = self.list(&l.items)?;
                    begin_layer(&mut scene, l, self.transform, self.viewport);
                    self.draw_texture(&mut scene, &content)?;
                    end_layer(&mut scene, l, self.transform, self.viewport);
                    over = true;
                }
                _ => {
                    encode_item(&mut scene, item, self.transform, self.viewport);
                    over = true;
                }
            }
        }
        match below {
            Some(t) if !over => Ok(t),
            _ => self.flush(&scene),
        }
    }

    /// What is in `l` drawn on its own (transparent below), as that cuts it.
    fn isolated(&mut self, l: &LayerDraw) -> Result<wgpu::Texture, RenderError> {
        let plain = l.clip.is_none() && l.mask.is_none();
        if plain && needs_passes(&l.items) {
            return self.list(&l.items);
        }
        let mut scene = vello::Scene::new();
        if plain {
            for item in &l.items {
                encode_item(&mut scene, item, self.transform, self.viewport);
            }
            return self.flush(&scene);
        }
        let content = self.list(&l.items)?;
        let cut = LayerDraw {
            clip: l.clip.clone(),
            mask: l.mask.clone(),
            ..LayerDraw::new(1.0, BlendMode::Normal, Vec::new())
        };
        begin_layer(&mut scene, &cut, self.transform, self.viewport);
        self.draw_texture(&mut scene, &content)?;
        end_layer(&mut scene, &cut, self.transform, self.viewport);
        self.flush(&scene)
    }

    fn flush(&self, scene: &vello::Scene) -> Result<wgpu::Texture, RenderError> {
        self.renderer
            .render(self.gpu, scene, self.width, self.height)
    }

    /// Draws `texture` (a pass's result) texel for texel into `scene`.
    fn draw_texture(
        &mut self,
        scene: &mut vello::Scene,
        texture: &wgpu::Texture,
    ) -> Result<(), RenderError> {
        let vello = self
            .renderer
            .vello()
            .ok_or_else(|| RenderError::Other("vello GPU rendering is disabled".into()))?;
        let image = vello.lock().register_texture(texture.clone());
        scene.draw_image(
            &ImageBrush::new(image.clone()).with_quality(ImageQuality::Low),
            Affine::IDENTITY,
        );
        self.images.push(image);
        Ok(())
    }

    fn release(&mut self) {
        if let Some(vello) = self.renderer.vello() {
            let mut vello = vello.lock();
            for image in self.images.drain(..) {
                vello.unregister_texture(image);
            }
        }
    }

    /// `src` at `opacity` over `dst` in `mode` (AE's formula), as a new texture.
    fn blend(
        &self,
        mode: BlendMode,
        opacity: f32,
        src: &wgpu::Texture,
        dst: &wgpu::Texture,
    ) -> Result<wgpu::Texture, RenderError> {
        let device = self.gpu.device();
        let pipeline = blend_pipeline(device);
        let out = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bae-vector.blend"),
            size: wgpu::Extent3d {
                width: self.width.max(1),
                height: self.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: crate::render::VELLO_FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let index: u32 = match mode {
            BlendMode::LinearBurn => 0,
            BlendMode::DarkerColor => 1,
            BlendMode::Add => 2,
            BlendMode::LighterColor => 3,
            BlendMode::LinearLight => 4,
            BlendMode::VividLight => 5,
            BlendMode::PinLight => 6,
            BlendMode::HardMix => 7,
            _ => unreachable!("{mode:?} is drawn by Vello"),
        };
        let mut uniform = [0u8; 16];
        uniform[0..4].copy_from_slice(&index.to_le_bytes());
        uniform[4..8].copy_from_slice(&opacity.to_le_bytes());
        uniform[8..12].copy_from_slice(&self.width.to_le_bytes());
        uniform[12..16].copy_from_slice(&self.height.to_le_bytes());
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bae-vector.blend"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.gpu.queue().write_buffer(&buffer, 0, &uniform);
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (src_view, dst_view, out_view) = (view(src), view(dst), view(&out));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-vector.blend"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dst_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae-vector.blend"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bae-vector.blend"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(self.width.div_ceil(8), self.height.div_ceil(8), 1);
        }
        self.gpu.queue().submit([encoder.finish()]);
        Ok(out)
    }
}

const BLEND_WGSL: &str = r"
@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var dst_tex: texture_2d<f32>;
@group(0) @binding(2) var out_tex: texture_storage_2d<rgba8unorm, write>;
struct Params { mode: u32, opacity: f32, width: u32, height: u32 }
@group(0) @binding(3) var<uniform> u: Params;

fn burn(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    return select(1.0 - (1.0 - b) / max(s, vec3<f32>(1e-6)), vec3<f32>(0.0), s <= vec3<f32>(0.0));
}

fn dodge(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    return select(b / max(1.0 - s, vec3<f32>(1e-6)), vec3<f32>(1.0), s >= vec3<f32>(1.0));
}

fn lum(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.3, 0.59, 0.11));
}

fn blend(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 0u: { return b + s - 1.0; }
        case 1u: { return select(b, s, lum(s) < lum(b)); }
        case 3u: { return select(b, s, lum(s) > lum(b)); }
        case 4u: { return b + 2.0 * s - 1.0; }
        case 5u: { return select(dodge(b, 2.0 * s - 1.0), burn(b, 2.0 * s), s <= vec3<f32>(0.5)); }
        case 6u: { return select(max(b, 2.0 * s - 1.0), min(b, 2.0 * s), s <= vec3<f32>(0.5)); }
        case 7u: { return select(vec3<f32>(0.0), vec3<f32>(1.0), b + s > vec3<f32>(1.0 + 1.0 / 512.0)); }
        default: { return b + s; }
    }
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= u.width || id.y >= u.height { return; }
    // Straight alpha in and out, like Vello's targets.
    let s = textureLoad(src_tex, id.xy, 0);
    let b = textureLoad(dst_tex, id.xy, 0);
    let a_s = s.a * u.opacity;
    var out = b;
    if a_s > 0.0 && b.a <= 0.0 {
        out = vec4<f32>(s.rgb, a_s);
    } else if a_s > 0.0 {
        let ao = a_s + b.a * (1.0 - a_s);
        let bl = clamp(blend(u.mode, b.rgb, s.rgb), vec3<f32>(0.0), vec3<f32>(1.0));
        var co = (1.0 - b.a) * a_s * s.rgb + (1.0 - a_s) * b.a * b.rgb + a_s * b.a * bl;
        if u.mode == 2u {
            co = a_s * s.rgb + b.a * b.rgb;
        }
        co = clamp(co, vec3<f32>(0.0), vec3<f32>(ao));
        out = vec4<f32>(co / ao, ao);
    }
    textureStore(out_tex, id.xy, out);
}
";

/// The blend pass's pipeline for `device` (one device per process in practice;
/// a second device gets its own).
fn blend_pipeline(device: &wgpu::Device) -> &'static wgpu::ComputePipeline {
    static PIPELINES: OnceLock<
        parking_lot::Mutex<Vec<(wgpu::Device, &'static wgpu::ComputePipeline)>>,
    > = OnceLock::new();
    let mut all = PIPELINES.get_or_init(Default::default).lock();
    if let Some((_, p)) = all.iter().find(|(d, _)| d == device) {
        return p;
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bae-vector.blend"),
        source: wgpu::ShaderSource::Wgsl(BLEND_WGSL.into()),
    });
    let pipeline = Box::leak(Box::new(device.create_compute_pipeline(
        &wgpu::ComputePipelineDescriptor {
            label: Some("bae-vector.blend"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        },
    )));
    all.push((device.clone(), pipeline));
    pipeline
}

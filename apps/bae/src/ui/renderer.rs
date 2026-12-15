//! egui-wgpu on the shared [`GpuContext`], plus the viewport-texture bridge.

use std::collections::{HashMap, HashSet};

use bae_gpu::viewport::{ViewportTextureId, ViewportTextureRegistry};
use bae_gpu::{GpuContext, wgpu};

/// What one egui pass produced that the renderer needs.
pub struct UiOutput {
    /// Shapes to tessellate.
    pub shapes: Vec<egui::epaint::ClippedShape>,
    /// Font atlas / image updates.
    pub textures_delta: egui::TexturesDelta,
    /// Scale of the pass.
    pub pixels_per_point: f32,
}

/// Draws egui output into any texture view of the configured format, on the
/// device every other subsystem uses.
pub struct UiRenderer {
    renderer: egui_wgpu::Renderer,
    format: wgpu::TextureFormat,
    synced_generation: Option<u64>,
    viewports: HashMap<ViewportTextureId, (egui::TextureId, u64)>,
    /// The surface is in the display's extended range (Preferences ▸ Video ▸
    /// Enable HDR Previews): the UI is drawn as usual into an 8-bit texture
    /// and converted into it. `None` in SDR: the UI goes straight to the
    /// surface, nothing extra.
    hdr: Option<HdrOutput>,
}

impl UiRenderer {
    /// Creates a renderer targeting `format`.
    pub fn new(gpu: &GpuContext, format: wgpu::TextureFormat) -> Self {
        let renderer = egui_wgpu::Renderer::new(
            gpu.device(),
            format,
            egui_wgpu::RendererOptions {
                msaa_samples: 1,
                depth_stencil_format: None,
                dithering: true,
                predictable_texture_filtering: false,
            },
        );
        Self {
            renderer,
            format,
            synced_generation: None,
            viewports: HashMap::new(),
            hdr: None,
        }
    }

    /// Follows the surface's output: `format` in `color_space`. An extended
    /// (HDR) space adds the conversion pass; any other drops it.
    pub fn set_output(
        &mut self,
        gpu: &GpuContext,
        format: wgpu::TextureFormat,
        color_space: wgpu::SurfaceColorSpace,
    ) {
        let space = match color_space {
            wgpu::SurfaceColorSpace::ExtendedSrgbLinear => Some(HdrSpace::LinearSrgb),
            wgpu::SurfaceColorSpace::ExtendedDisplayP3 => Some(HdrSpace::DisplayP3),
            _ => None,
        };
        self.hdr = match (space, self.hdr.take()) {
            (Some(space), Some(hdr)) if hdr.space == space && hdr.format == format => Some(hdr),
            (Some(space), _) => Some(HdrOutput::new(gpu, format, space)),
            (None, _) => None,
        };
    }

    /// Target format.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Mirrors the [`ViewportTextureRegistry`] into egui-wgpu: newly published
    /// views are registered (zero-copy: egui samples the renderer's texture),
    /// republished ones re-bound, removed ones freed. Each entry's display handle
    /// is set to its egui `TextureId::User` value. Cheap when nothing changed.
    pub fn sync_viewports(&mut self, gpu: &GpuContext, registry: &ViewportTextureRegistry) {
        let generation = registry.generation();
        if self.synced_generation == Some(generation) {
            return;
        }
        let entries = registry.snapshot();
        let live: HashSet<ViewportTextureId> = entries
            .iter()
            .filter(|e| e.texture.is_some())
            .map(|e| e.id)
            .collect();
        let renderer = &mut self.renderer;
        self.viewports.retain(|id, (texture_id, _)| {
            let keep = live.contains(id);
            if !keep {
                renderer.free_texture(texture_id);
                registry.set_display_handle(*id, None);
            }
            keep
        });
        for entry in entries {
            let Some(texture) = entry.texture else {
                continue;
            };
            let texture_id = match self.viewports.get_mut(&entry.id) {
                Some((texture_id, synced)) => {
                    if *synced != texture.generation {
                        renderer.update_egui_texture_from_wgpu_texture(
                            gpu.device(),
                            &texture.view,
                            texture.filter,
                            *texture_id,
                        );
                        *synced = texture.generation;
                    }
                    *texture_id
                }
                None => {
                    let texture_id = renderer.register_native_texture(
                        gpu.device(),
                        &texture.view,
                        texture.filter,
                    );
                    self.viewports
                        .insert(entry.id, (texture_id, texture.generation));
                    texture_id
                }
            };
            if let egui::TextureId::User(handle) = texture_id
                && entry.display_handle != Some(handle)
            {
                registry.set_display_handle(entry.id, Some(handle));
            }
        }
        self.synced_generation = Some(generation);
    }

    /// Applies texture uploads and frees without drawing (a skipped frame must
    /// still keep egui's font atlas and images in sync).
    pub fn apply_textures(&mut self, gpu: &GpuContext, mut delta: egui::TexturesDelta) {
        self.upload_textures(gpu, &mut delta);
        self.free_textures(&mut delta);
    }

    fn upload_textures(&mut self, gpu: &GpuContext, delta: &mut egui::TexturesDelta) {
        // epaint asserts that every delta is consumed, so drain rather than iterate.
        for (id, images) in delta.set.drain() {
            for image in &images {
                self.renderer
                    .update_texture(gpu.device(), gpu.queue(), id, image);
            }
        }
    }

    fn free_textures(&mut self, delta: &mut egui::TexturesDelta) {
        for id in delta.free.drain() {
            self.renderer.free_texture(&id);
        }
    }

    /// Renders `output` into `target` (`size_in_pixels` must match it) and
    /// submits. `clear` is the background (gamma-space for non-sRGB targets).
    pub fn render(
        &mut self,
        gpu: &GpuContext,
        egui_ctx: &egui::Context,
        mut output: UiOutput,
        target: &wgpu::TextureView,
        size_in_pixels: [u32; 2],
        clear: egui::Color32,
    ) {
        let device = gpu.device();
        let queue = gpu.queue();
        self.upload_textures(gpu, &mut output.textures_delta);
        let mut paint_jobs = egui_ctx.tessellate(output.shapes, output.pixels_per_point);
        // Preferences > Appearance > Color Theme.
        bae_ui::theme::apply_appearance(&mut paint_jobs);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels,
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae.ui"),
        });
        let mut commands =
            self.renderer
                .update_buffers(device, queue, &mut encoder, &paint_jobs, &screen);
        // HDR: the UI goes to its own texture first.
        let ui_target = match &mut self.hdr {
            Some(hdr) => hdr.ui_view(device, self.format, size_in_pixels).clone(),
            None => target.clone(),
        };
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bae.ui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &ui_target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear_color(clear, self.format)),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &paint_jobs, &screen);
        }
        if let Some(hdr) = &self.hdr {
            hdr.compose(&mut encoder, target);
        }
        commands.push(encoder.finish());
        queue.submit(commands);
        self.free_textures(&mut output.textures_delta);
    }
}

fn clear_color(color: egui::Color32, format: wgpu::TextureFormat) -> wgpu::Color {
    if format.is_srgb() {
        let linear = egui::Rgba::from(color);
        wgpu::Color {
            r: f64::from(linear.r()),
            g: f64::from(linear.g()),
            b: f64::from(linear.b()),
            a: f64::from(linear.a()),
        }
    } else {
        let [r, g, b, a] = color.to_array();
        wgpu::Color {
            r: f64::from(r) / 255.0,
            g: f64::from(g) / 255.0,
            b: f64::from(b) / 255.0,
            a: f64::from(a) / 255.0,
        }
    }
}

/// The extended color space of an HDR surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HdrSpace {
    /// Linear BT.709 primaries, values above 1 brighter than SDR white
    /// (EDR on macOS, scRGB on Windows).
    LinearSrgb,
    /// Display P3 primaries, sRGB transfer, extended range (macOS).
    DisplayP3,
}

/// Converts the UI, drawn as usual in 8-bit gamma space, into an
/// extended-range surface: the same picture as in SDR.
struct HdrOutput {
    space: HdrSpace,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// The UI's texture, its size and the bind group reading it.
    ui: Option<(wgpu::TextureView, [u32; 2], wgpu::BindGroup)>,
}

const HDR_SHADER: &str = r"
@group(0) @binding(0) var ui: texture_2d<f32>;

override display_p3: bool = false;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn decode(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn encode(c: vec3<f32>) -> vec3<f32> {
    let a = abs(c);
    return sign(c) * select(1.055 * pow(a, vec3<f32>(1.0 / 2.4)) - 0.055, a * 12.92, a <= vec3<f32>(0.0031308));
}

@fragment
fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(ui, vec2<i32>(p.xy), 0);
    if (c.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    var rgb = decode(c.rgb / c.a);
    if (display_p3) {
        // Linear BT.709 to linear Display P3, sRGB-encoded.
        let to_p3 = mat3x3<f32>(
            vec3<f32>(0.8225, 0.0332, 0.0171),
            vec3<f32>(0.1774, 0.9669, 0.0724),
            vec3<f32>(0.0, 0.0, 0.9108),
        );
        rgb = encode(to_p3 * rgb);
    }
    return vec4<f32>(rgb * c.a, c.a);
}
";

impl HdrOutput {
    fn new(gpu: &GpuContext, format: wgpu::TextureFormat, space: HdrSpace) -> Self {
        let device = gpu.device();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae.ui.hdr"),
            source: wgpu::ShaderSource::Wgsl(HDR_SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae.ui.hdr"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae.ui.hdr"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let p3 = f64::from(u8::from(space == HdrSpace::DisplayP3));
        let constants = [("display_p3", p3)];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bae.ui.hdr"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Over what is behind the UI (the viewers' HDR pictures).
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            space,
            format,
            pipeline,
            layout,
            ui: None,
        }
    }

    /// The UI's texture for a frame of `size` (made again when it changes).
    fn ui_view(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: [u32; 2],
    ) -> &wgpu::TextureView {
        if self.ui.as_ref().is_none_or(|(_, s, _)| *s != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bae.ui.hdr.ui"),
                size: wgpu::Extent3d {
                    width: size[0].max(1),
                    height: size[1].max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bae.ui.hdr"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            self.ui = Some((view, size, group));
        }
        &self.ui.as_ref().expect("made above").0
    }

    /// Draws the UI's texture into the surface `target`.
    fn compose(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let Some((_, _, group)) = &self.ui else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae.ui.hdr"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IEEE half to f32 (normal numbers and zero; enough for read-backs).
    fn half(bits: u16) -> f32 {
        let exp = i32::from((bits >> 10) & 0x1f);
        let mantissa = f32::from(bits & 0x3ff) / 1024.0;
        let value = if exp == 0 {
            mantissa * 2f32.powi(-14)
        } else {
            (1.0 + mantissa) * 2f32.powi(exp - 15)
        };
        if bits & 0x8000 != 0 { -value } else { value }
    }

    /// The UI cleared to mid grey, drawn into a `format` target in
    /// `space`; the first pixel's channels as numbers.
    fn grey_frame(
        gpu: &GpuContext,
        format: wgpu::TextureFormat,
        space: wgpu::SurfaceColorSpace,
    ) -> [f32; 4] {
        let mut renderer = UiRenderer::new(gpu, wgpu::TextureFormat::Bgra8Unorm);
        renderer.set_output(gpu, format, space);
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("test"),
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        // A first pass loads the fonts tessellation needs (its atlas goes
        // to the renderer).
        let ctx = egui::Context::default();
        let first = ctx.run_ui(egui::RawInput::default(), |_| {});
        let output = UiOutput {
            shapes: Vec::new(),
            textures_delta: first.textures_delta,
            pixels_per_point: 1.0,
        };
        renderer.render(
            gpu,
            &ctx,
            output,
            &texture.create_view(&Default::default()),
            [4, 4],
            egui::Color32::from_gray(128),
        );
        let image = bae_gpu::transfer::read_texture(gpu, &texture).unwrap();
        let px = image.pixel(0, 0);
        match format {
            wgpu::TextureFormat::Rgba16Float => {
                [0, 1, 2, 3].map(|i| half(u16::from_le_bytes([px[2 * i], px[2 * i + 1]])))
            }
            _ => [px[2], px[1], px[0], px[3]].map(|v| f32::from(v) / 255.0),
        }
    }

    /// Preferences ▸ Video ▸ Enable HDR Previews: in the display's extended
    /// range the UI is the same picture as in SDR (linear for scRGB / EDR,
    /// sRGB-encoded for extended Display P3), and SDR output is untouched.
    #[test]
    fn the_ui_keeps_its_colours_in_hdr() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let grey = 128.0 / 255.0;
        let linear = ((grey + 0.055) / 1.055f32).powf(2.4);
        let close = |a: f32, b: f32| (a - b).abs() < 0.003;
        let [r, g, b, a] = grey_frame(
            &gpu,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
        );
        assert!(
            close(r, linear) && close(g, linear) && close(b, linear) && a == 1.0,
            "{r} {g} {b} {a}"
        );
        let [r, g, b, _] = grey_frame(
            &gpu,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpace::ExtendedDisplayP3,
        );
        assert!(
            close(r, grey) && close(g, grey) && close(b, grey),
            "{r} {g} {b}"
        );
        let [r, g, b, _] = grey_frame(
            &gpu,
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::SurfaceColorSpace::Auto,
        );
        assert!(
            close(r, grey) && close(g, grey) && close(b, grey),
            "{r} {g} {b}"
        );
    }
}

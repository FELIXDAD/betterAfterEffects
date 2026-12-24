//! egui-wgpu on the shared [`GpuContext`], plus the viewport-texture bridge.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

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
    /// Viewport textures holding float frames in the window's extended space
    /// (a viewer's HDR frames), by egui texture.
    hdr_textures: HashMap<egui::TextureId, wgpu::TextureView>,
    /// Windows drawn each frame (the main one and the floating panel
    /// windows): HDR keeps a UI texture for each.
    windows: usize,
    /// Where a frame is drawn that no window shows ([`Self::offscreen`]).
    offscreen: Option<wgpu::Texture>,
    /// The picture of the glyphs drawn so far ([`Self::upload_glyphs`]).
    glyphs: Option<wgpu::Texture>,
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
            hdr_textures: HashMap::new(),
            windows: 1,
            offscreen: None,
            glyphs: None,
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
            (Some(space), _) => Some(HdrOutput::new(gpu, format, self.format, space)),
            (None, _) => None,
        };
    }

    /// How many windows each frame draws (1 + the floating panel windows).
    pub fn set_windows(&mut self, windows: usize) {
        self.windows = windows.max(1);
    }

    /// What [`Self::render`] draws into has this format: the surface's.
    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.hdr.as_ref().map_or(self.format, |hdr| hdr.format)
    }

    /// A texture of `size` like the window's frames, to draw one that no window
    /// shows: a screenshot, a smoke test's while the window is covered.
    pub fn offscreen(&mut self, gpu: &GpuContext, size: [u32; 2]) -> wgpu::Texture {
        let format = self.output_format();
        let [width, height] = size.map(|side| side.max(1));
        let texture = self
            .offscreen
            .take()
            .filter(|t| (t.format(), t.width(), t.height()) == (format, width, height))
            .unwrap_or_else(|| {
                gpu.device().create_texture(&wgpu::TextureDescriptor {
                    label: Some("bae.offscreen"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                })
            });
        self.offscreen = Some(texture.clone());
        texture
    }

    /// A pixel of a frame [`Self::render`] drew, in 8-bit sRGB as the UI's
    /// colours are. What is brighter than white, or beyond sRGB, is cut off.
    pub fn color_of(&self, pixel: &[u8]) -> egui::Color32 {
        let Some(hdr) = &self.hdr else {
            let [a, g, b] = [pixel[0], pixel[1], pixel[2]];
            return match self.format.remove_srgb_suffix() {
                wgpu::TextureFormat::Bgra8Unorm => egui::Color32::from_rgb(b, g, a),
                _ => egui::Color32::from_rgb(a, g, b),
            };
        };
        let channel =
            |i: usize| half::f16::from_le_bytes([pixel[2 * i], pixel[2 * i + 1]]).to_f32();
        let [r, g, b] = hdr
            .space
            .to_linear_srgb([channel(0), channel(1), channel(2)]);
        egui::Rgba::from_rgb(r, g, b).into()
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
            if texture.view.texture().format() == wgpu::TextureFormat::Rgba16Float {
                self.hdr_textures.insert(texture_id, texture.view.clone());
            } else {
                self.hdr_textures.remove(&texture_id);
            }
        }
        let registered: HashSet<egui::TextureId> =
            self.viewports.values().map(|(id, _)| *id).collect();
        self.hdr_textures.retain(|id, _| registered.contains(id));
        self.synced_generation = Some(generation);
    }

    /// Applies texture uploads and frees without drawing (a skipped frame must
    /// still keep egui's font atlas and images in sync).
    pub fn apply_textures(&mut self, gpu: &GpuContext, mut delta: egui::TexturesDelta) {
        self.upload_textures(gpu, &mut delta);
        self.free_textures(&mut delta);
    }

    /// Uploads the texture changes of `delta` (its frees stay for [`Self::apply_textures`]).
    pub fn upload_textures(&mut self, gpu: &GpuContext, delta: &mut egui::TexturesDelta) {
        // epaint asserts that every delta is consumed, so drain rather than iterate.
        for (id, images) in delta.set.drain() {
            for image in &images {
                if id == egui::TextureId::default() {
                    self.upload_glyphs(gpu, image);
                } else {
                    self.renderer
                        .update_texture(gpu.device(), gpu.queue(), id, image);
                }
            }
        }
    }

    /// The new glyphs of `delta`. When the picture they are in grows, egui-wgpu would have it all
    /// uploaded again (it is 16384 pixels wide: 8 MB with 128 rows); here what it had is copied on
    /// the GPU, and only the rows with something new go there.
    fn upload_glyphs(&mut self, gpu: &GpuContext, delta: &egui::epaint::ImageDelta) {
        let (device, queue) = (gpu.device(), gpu.queue());
        let extent = |[width, height]: [usize; 2]| wgpu::Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        };
        let egui::ImageData::Color(image) = &delta.image;
        let old = self.glyphs.take().filter(|_| delta.pos.is_some());
        let texture = match old {
            Some(texture) if delta.grown.is_none() => texture,
            old => {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("bae.ui.glyphs"),
                    size: extent(delta.grown.unwrap_or(image.size)),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                if let Some(old) = old {
                    let mut encoder =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("bae.ui.glyphs"),
                        });
                    encoder.copy_texture_to_texture(
                        old.as_image_copy(),
                        texture.as_image_copy(),
                        old.size(),
                    );
                    queue.submit([encoder.finish()]);
                }
                self.bind_glyphs(gpu, &texture);
                texture
            }
        };
        let [x, y] = delta.pos.unwrap_or_default().map(|v| v as u32);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..texture.as_image_copy()
            },
            image.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * image.size[0] as u32),
                rows_per_image: None,
            },
            extent(image.size),
        );
        self.glyphs = Some(texture);
    }

    /// The UI's text is drawn from `glyphs` from now on.
    fn bind_glyphs(&mut self, gpu: &GpuContext, glyphs: &wgpu::Texture) {
        let id = egui::TextureId::default();
        let options = egui::epaint::TextureAtlas::texture_options();
        if self.renderer.texture(&id).is_none() {
            // egui-wgpu only takes another texture for an id it knows.
            let pixel = egui::ColorImage::filled([1, 1], egui::Color32::WHITE);
            let pixel = egui::epaint::ImageDelta::full(pixel, options);
            self.renderer
                .update_texture(gpu.device(), gpu.queue(), id, &pixel);
        }
        self.renderer.update_egui_texture_from_wgpu_texture(
            gpu.device(),
            &glyphs.create_view(&Default::default()),
            wgpu::FilterMode::Linear,
            id,
        );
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
        // Preferences > Appearance > Skin and Color Theme, the window behind
        // the panels included.
        bae_ui::theme::apply_appearance(&mut paint_jobs);
        let clear = bae_ui::theme::shade(clear);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels,
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae.ui"),
        });
        // HDR: the viewers' float frames are drawn into the surface behind
        // the UI, which they cut through.
        let hdr_meshes = match &self.hdr {
            Some(hdr) if !self.hdr_textures.is_empty() => {
                hdr.take_meshes(device, &mut paint_jobs, &self.hdr_textures, &screen)
            }
            _ => Vec::new(),
        };
        let mut commands =
            self.renderer
                .update_buffers(device, queue, &mut encoder, &paint_jobs, &screen);
        // HDR: the UI goes to its own texture first.
        let ui_target = match &mut self.hdr {
            Some(hdr) => hdr
                .ui_view(device, self.format, size_in_pixels, self.windows)
                .clone(),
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
            hdr.compose(&mut encoder, target, &hdr_meshes, size_in_pixels);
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

impl HdrSpace {
    /// The way back from what `HDR_SHADER` does.
    fn to_linear_srgb(self, rgb: [f32; 3]) -> [f32; 3] {
        if self == Self::LinearSrgb {
            return rgb;
        }
        // Linear Display P3 to linear BT.709.
        const FROM_P3: [[f32; 3]; 3] = [
            [1.2249, -0.2247, 0.0],
            [-0.0420, 1.0419, 0.0],
            [-0.0197, -0.0786, 1.0979],
        ];
        let linear = rgb.map(|c| {
            let c = c.max(0.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        FROM_P3.map(|row| row.iter().zip(linear).map(|(m, c)| m * c).sum())
    }
}

/// Converts the UI, drawn as usual in 8-bit gamma space, into an
/// extended-range surface: the same picture as in SDR.
struct HdrOutput {
    space: HdrSpace,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// The UI's textures, their sizes and the bind groups reading them: one
    /// per window size (floating panel windows draw with this renderer too),
    /// the last used last.
    ui: Vec<(wgpu::TextureView, [u32; 2], wgpu::BindGroup)>,
    /// A viewer's float frame drawn into the surface ([`HdrMesh`]).
    show: wgpu::RenderPipeline,
    /// The same frame cutting through the UI by its alpha.
    cut: Arc<wgpu::RenderPipeline>,
    mesh_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// A mesh egui drew a viewer's float frame with (in physical pixels), its
/// clip rectangle and texture.
struct HdrMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    clip: [u32; 4],
    group: wgpu::BindGroup,
}

/// Bytes of one [`HdrMesh`] vertex: position in physical pixels and texture
/// coordinate (four `f32`), egui's colour (premultiplied, four `u8`).
const MESH_VERTEX: u64 = 20;

/// In the egui pass: the UI under a viewer's float frame is multiplied by
/// one minus the frame's alpha, so the frame drawn behind the UI shows
/// through as if it had been drawn there (overlays drawn after it stay on
/// top).
struct Cut {
    pipeline: Arc<wgpu::RenderPipeline>,
    mesh: Arc<HdrMesh>,
}

impl egui_wgpu::CallbackTrait for Cut {
    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _resources: &egui_wgpu::CallbackResources,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.mesh.group, &[]);
        pass.set_vertex_buffer(0, self.mesh.vertices.slice(..));
        pass.set_index_buffer(self.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.mesh.count, 0, 0..1);
    }
}

const MESH_SHADER: &str = r"
struct Screen { size: vec2<f32>, _pad: vec2<f32> }
@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var frame_sampler: sampler;
@group(0) @binding(2) var<uniform> screen: Screen;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vs(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32>) -> Out {
    var out: Out;
    out.pos = vec4<f32>(pos.x / screen.size.x * 2.0 - 1.0, 1.0 - pos.y / screen.size.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    out.color = color;
    return out;
}

// Into the surface: the frame (premultiplied, the window's space) tinted
// by egui's colour.
@fragment
fn fs_show(in: Out) -> @location(0) vec4<f32> {
    return textureSample(frame, frame_sampler, in.uv) * in.color;
}

// Into the UI: only the coverage (the blend multiplies by 1 - alpha).
@fragment
fn fs_cut(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, textureSample(frame, frame_sampler, in.uv).a * in.color.a);
}
";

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
    fn new(
        gpu: &GpuContext,
        format: wgpu::TextureFormat,
        ui_format: wgpu::TextureFormat,
        space: HdrSpace,
    ) -> Self {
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
        let mesh_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae.ui.hdr.mesh"),
            source: wgpu::ShaderSource::Wgsl(MESH_SHADER.into()),
        });
        let mesh_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae.ui.hdr.mesh"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let mesh_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae.ui.hdr.mesh"),
            bind_group_layouts: &[Some(&mesh_layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4];
        let mesh_pipeline = |entry: &str, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bae.ui.hdr.mesh"),
                layout: Some(&mesh_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &mesh_module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: MESH_VERTEX,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &mesh_module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let show = mesh_pipeline(
            "fs_show",
            format,
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        );
        // dst × (1 − src alpha), colour and alpha alike.
        let out = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let cut = Arc::new(mesh_pipeline(
            "fs_cut",
            ui_format,
            wgpu::BlendState {
                color: out,
                alpha: out,
            },
        ));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bae.ui.hdr.mesh"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            space,
            format,
            pipeline,
            layout,
            ui: Vec::new(),
            show,
            cut,
            mesh_layout,
            sampler,
        }
    }

    /// Takes the meshes drawing a viewer's float frame out of `jobs` (egui
    /// would draw them as 8-bit pictures), leaving a [`Cut`] each in their
    /// place; returns them for [`Self::compose`].
    fn take_meshes(
        &self,
        device: &wgpu::Device,
        jobs: &mut [egui::ClippedPrimitive],
        textures: &HashMap<egui::TextureId, wgpu::TextureView>,
        screen: &egui_wgpu::ScreenDescriptor,
    ) -> Vec<Arc<HdrMesh>> {
        use wgpu::util::DeviceExt;
        let ppp = screen.pixels_per_point;
        let [w, h] = screen.size_in_pixels;
        let mut screen_uniform = None;
        let mut meshes = Vec::new();
        for job in jobs.iter_mut() {
            let egui::epaint::Primitive::Mesh(mesh) = &job.primitive else {
                continue;
            };
            let Some(view) = textures.get(&mesh.texture_id) else {
                continue;
            };
            let mut vertices = Vec::with_capacity(mesh.vertices.len() * MESH_VERTEX as usize);
            for v in &mesh.vertices {
                for f in [v.pos.x * ppp, v.pos.y * ppp, v.uv.x, v.uv.y] {
                    vertices.extend_from_slice(&f.to_ne_bytes());
                }
                vertices.extend_from_slice(&v.color.to_array());
            }
            let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
            let uniform = screen_uniform.get_or_insert_with(|| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae.ui.hdr.screen"),
                    contents: &[w as f32, h as f32, 0.0, 0.0]
                        .iter()
                        .flat_map(|f| f.to_ne_bytes())
                        .collect::<Vec<u8>>(),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bae.ui.hdr.mesh"),
                layout: &self.mesh_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            });
            let clip = job.clip_rect;
            let px = |v: f32, max: u32| ((v * ppp).round().max(0.0) as u32).min(max);
            let (x0, y0) = (px(clip.min.x, w), px(clip.min.y, h));
            let (x1, y1) = (px(clip.max.x, w), px(clip.max.y, h));
            let hdr = Arc::new(HdrMesh {
                vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae.ui.hdr.mesh"),
                    contents: &vertices,
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae.ui.hdr.mesh"),
                    contents: &indices,
                    usage: wgpu::BufferUsages::INDEX,
                }),
                count: mesh.indices.len() as u32,
                clip: [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)],
                group,
            });
            let whole = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w as f32 / ppp, h as f32 / ppp),
            );
            job.primitive =
                egui::epaint::Primitive::Callback(egui_wgpu::Callback::new_paint_callback(
                    whole,
                    Cut {
                        pipeline: self.cut.clone(),
                        mesh: hdr.clone(),
                    },
                ));
            meshes.push(hdr);
        }
        meshes
    }

    /// The UI's texture for a frame of `size` (made again when it changes).
    fn ui_view(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        keep: usize,
    ) -> &wgpu::TextureView {
        if let Some(i) = self.ui.iter().position(|(_, s, _)| *s == size) {
            let used = self.ui.remove(i);
            self.ui.push(used);
        } else {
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
            self.ui.push((view, size, group));
            while self.ui.len() > keep {
                self.ui.remove(0);
            }
        }
        &self.ui.last().expect("made above").0
    }

    /// Draws the viewers' float frames, then the UI's texture over them, into
    /// the surface `target` of `size`.
    fn compose(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        meshes: &[Arc<HdrMesh>],
        size: [u32; 2],
    ) {
        let Some((_, _, group)) = self.ui.iter().find(|(_, s, _)| *s == size) else {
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
        for mesh in meshes {
            let [x, y, w, h] = mesh.clip;
            if w == 0 || h == 0 {
                continue;
            }
            pass.set_scissor_rect(x, y, w, h);
            pass.set_pipeline(&self.show);
            pass.set_bind_group(0, &mesh.group, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
        pass.set_scissor_rect(0, 0, size[0].max(1), size[1].max(1));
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

    /// The interface's text drawn in frames, whose picture of the glyphs is on the GPU, too.
    struct Glyphs {
        gpu: std::sync::Arc<GpuContext>,
        renderer: UiRenderer,
        ctx: egui::Context,
        input: egui::RawInput,
        /// What the renderer did not get yet.
        waiting: egui::TexturesDelta,
    }

    impl Glyphs {
        fn new() -> Option<Self> {
            let gpu = bae_gpu::testing::shared_context()?;
            let ctx = egui::Context::default();
            bae_ui::theme::install_fonts(&ctx);
            Some(Self {
                renderer: UiRenderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm),
                gpu,
                ctx,
                input: egui::RawInput::default(),
                waiting: egui::TexturesDelta::default(),
            })
        }

        /// A frame with `lines` of text of these sizes.
        fn draw<'a>(&mut self, lines: impl IntoIterator<Item = (&'a str, f32)>) {
            let mut lines = Some(lines);
            let out = self.ctx.run_ui(self.input.clone(), |ui| {
                for (line, size) in lines.take().into_iter().flatten() {
                    ui.label(egui::RichText::new(line).size(size));
                }
            });
            self.waiting.append(out.textures_delta);
        }

        /// Uploads what waits. The picture on the GPU has to be egui's then. How often all of
        /// it was uploaded, and how often it grew.
        fn upload(&mut self, what: &str) -> [usize; 2] {
            let deltas = || self.waiting.set.values().flatten();
            let whole = deltas().filter(|d| d.pos.is_none()).count();
            let grew = deltas().filter(|d| d.grown.is_some()).count();
            self.renderer.upload_textures(&self.gpu, &mut self.waiting);
            let image = self.ctx.fonts(|f| f.image());
            let glyphs = self.renderer.glyphs.as_ref().unwrap();
            let size = [glyphs.width(), glyphs.height()];
            assert_eq!(size, image.size.map(|v| v as u32), "{what}");
            let there = bae_gpu::transfer::read_texture(&self.gpu, glyphs).unwrap();
            for (y, row) in (0..).zip(image.pixels.chunks(image.size[0])) {
                let there = there.row(y).chunks(4).zip(row);
                let same = there.fold(true, |same, (a, b)| same && a == b.to_array());
                assert!(same, "row {y}: {what}");
            }
            [whole, grew]
        }

        fn height(&self) -> usize {
            self.ctx.fonts(|f| f.font_image_size())[1]
        }
    }

    /// New glyphs go to the GPU alone, also when the picture they are in grows, and it is the
    /// one egui has: text of other sizes in each frame.
    #[test]
    fn only_new_glyphs_are_uploaded() {
        let Some(mut glyphs) = Glyphs::new() else {
            return;
        };
        let mut grew = 0;
        for frame in 0..12u32 {
            let size = |line| 9.0 + (frame * 5 + line) as f32 * 0.3;
            let lines = 0..frame % 4 * 3;
            glyphs.draw(lines.map(|line| ("Composition 1 : 0123456789 (*&%)", size(line))));
            // (What one frame has to upload may be of several.)
            if frame % 4 == 2 {
                continue;
            }
            let did = glyphs.upload(&format!("frame {frame}"));
            assert_eq!(
                did[0],
                usize::from(frame == 0),
                "all of it in frame {frame}"
            );
            grew += did[1];
        }
        assert!(grew > 1, "{}", glyphs.height());
    }

    /// The interface in another language and back: hundreds of glyphs in one frame, then none.
    #[test]
    fn glyphs_of_another_language_are_uploaded() {
        let Some(mut glyphs) = Glyphs::new() else {
            return;
        };
        // Lines with each letter of a language's texts once.
        let texts = |letters: std::collections::BTreeSet<char>| -> Vec<String> {
            let all: Vec<char> = letters.into_iter().collect();
            all.chunks(60).map(|line| line.iter().collect()).collect()
        };
        let pairs = bae_ui::i18n::all_pairs();
        let en = texts(pairs.iter().flat_map(|(en, _)| en.chars()).collect());
        let zh = texts(pairs.iter().flat_map(|(_, zh)| zh.chars()).collect());
        fn lines(of: &[String]) -> impl Iterator<Item = (&str, f32)> {
            of.iter().map(|line| (line.as_str(), 11.0))
        }
        glyphs.draw(lines(&en));
        assert_eq!(glyphs.upload("English")[0], 1);
        glyphs.draw(lines(&zh));
        assert_eq!(glyphs.upload("Chinese"), [0, 1]);
        glyphs.draw(lines(&en));
        assert_eq!(glyphs.upload("English again"), [0, 0]);
    }

    /// The picture is full: egui writes over older glyphs in it, and starts a new one with the
    /// next frame. Then the interface is shown larger.
    #[test]
    fn glyphs_of_a_full_picture_are_uploaded() {
        let Some(mut glyphs) = Glyphs::new() else {
            return;
        };
        let side = 512;
        glyphs.input.max_texture_side = Some(side);
        glyphs.draw([("Composition", 11.0)]);
        assert_eq!(glyphs.upload("the first text")[0], 1);
        // It fills up slowly: up to the last row there can be.
        for frame in 0..200u32 {
            glyphs.draw([("Composition 1 : 0123456789", 20.0 + frame as f32)]);
            let did = glyphs.upload(&format!("frame {frame} of a small picture"));
            if did[0] > 0 {
                assert!(frame > 3, "anew before it was full");
                break;
            }
        }
        // And in one frame, far more than there is room for.
        let sizes = || (0..60).map(|i| ("Composition 1 : 0123456789", 20.0 + i as f32));
        glyphs.draw(sizes());
        glyphs.upload("more than there is room for");
        assert!(glyphs.height() > side / 2, "{}", glyphs.height());
        glyphs.draw([("Composition", 11.0)]);
        assert_eq!(glyphs.upload("after it was full"), [1, 0]);
        assert!(glyphs.height() < side);
        glyphs.ctx.set_zoom_factor(1.5);
        for _ in 0..2 {
            glyphs.draw([("Composition 1", 11.0)]);
        }
        glyphs.upload("a larger interface");
    }

    /// HDR output drawing windows of two sizes in turn (the main window and
    /// a floating panel window): one UI texture each, kept, not made again
    /// every frame; still grey in both.
    #[test]
    fn hdr_keeps_a_ui_texture_per_window_size() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba16Float;
        let mut renderer = UiRenderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm);
        renderer.set_output(&gpu, format, wgpu::SurfaceColorSpace::ExtendedDisplayP3);
        renderer.set_windows(2);
        let ctx = egui::Context::default();
        let mut first = Some(ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta);
        let target = |size: [u32; 2]| {
            gpu.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("test"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let (main, float) = (target([8, 6]), target([4, 4]));
        let mut kept = Vec::new();
        for _ in 0..3 {
            for (texture, size) in [(&main, [8, 6]), (&float, [4, 4])] {
                let output = UiOutput {
                    shapes: Vec::new(),
                    textures_delta: first.take().unwrap_or_default(),
                    pixels_per_point: 1.0,
                };
                renderer.render(
                    &gpu,
                    &ctx,
                    output,
                    &texture.create_view(&Default::default()),
                    size,
                    egui::Color32::from_gray(128),
                );
            }
            let hdr = renderer.hdr.as_ref().unwrap();
            kept.push(
                hdr.ui
                    .iter()
                    .map(|(v, s, _)| (v.clone(), *s))
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(kept[0].len(), 2);
        // The same textures every frame.
        assert!(kept.windows(2).all(|w| w[0] == w[1]));
        for texture in [&main, &float] {
            let image = bae_gpu::transfer::read_texture(&gpu, texture).unwrap();
            let px = image.pixel(0, 0);
            let r = half(u16::from_le_bytes([px[0], px[1]]));
            assert!((r - 128.0 / 255.0).abs() < 0.003, "{r}");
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

    /// A frame drawn offscreen (the eyedropper's screenshot, a smoke test
    /// while the window is covered) is in the window's format, before and after
    /// each switch between HDR and SDR, and its colours are the UI's.
    #[test]
    fn offscreen_frames_follow_hdr_on_and_off() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        use wgpu::SurfaceColorSpace as S;
        use wgpu::TextureFormat as F;
        let mut renderer = UiRenderer::new(&gpu, F::Bgra8Unorm);
        let ctx = egui::Context::default();
        let mut first = Some(ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta);
        let color = egui::Color32::from_rgb(200, 96, 24);
        let mut last = None;
        for (format, space) in [
            (F::Bgra8Unorm, S::Auto),
            (F::Rgba16Float, S::ExtendedSrgbLinear),
            (F::Bgra8Unorm, S::Auto),
            (F::Rgba16Float, S::ExtendedDisplayP3),
        ] {
            renderer.set_output(&gpu, format, space);
            assert_eq!(renderer.output_format(), format);
            for _ in 0..2 {
                let texture = renderer.offscreen(&gpu, [8, 4]);
                assert_eq!(texture.format(), format);
                let output = UiOutput {
                    shapes: Vec::new(),
                    textures_delta: first.take().unwrap_or_default(),
                    pixels_per_point: 1.0,
                };
                let view = texture.create_view(&Default::default());
                // (A pipeline of another format panics here.)
                renderer.render(&gpu, &ctx, output, &view, [8, 4], color);
                let image = bae_gpu::transfer::read_texture(&gpu, &texture).unwrap();
                let drawn = renderer.color_of(image.pixel(7, 3));
                let expected = bae_ui::theme::shade(color);
                for (a, b) in drawn.to_array().into_iter().zip(expected.to_array()) {
                    assert!(a.abs_diff(b) <= 1, "{space:?}: {drawn:?}, not {expected:?}");
                }
                last = Some(texture);
            }
        }
        // The same one while nothing changes.
        assert_eq!(last.unwrap(), renderer.offscreen(&gpu, [8, 4]));
    }

    /// A viewer's float frame in HDR: drawn into the surface with its own
    /// values (a super-white stays at 2), the UI (the comp background around
    /// it) as in SDR, and an overlay drawn after the frame stays on top.
    #[test]
    fn hdr_frames_show_through_the_ui() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        // A 4 × 4 frame of premultiplied (2, 2, 2, 1): halves 0x4000, 0x3c00.
        let frame = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test frame"),
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let texel = [0x4000u16, 0x4000, 0x4000, 0x3c00];
        let bytes: Vec<u8> = (0..16)
            .flat_map(|_| texel.iter().flat_map(|h| h.to_le_bytes()))
            .collect();
        gpu.queue().write_texture(
            frame.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * 8),
                rows_per_image: None,
            },
            frame.size(),
        );
        let registry = ViewportTextureRegistry::new();
        let id = registry.create("test viewer");
        registry
            .publish_view(
                id,
                frame.create_view(&Default::default()),
                [4, 4],
                wgpu::TextureFormat::Rgba16Float,
                wgpu::FilterMode::Nearest,
            )
            .unwrap();
        let mut renderer = UiRenderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm);
        renderer.set_output(
            &gpu,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
        );
        renderer.sync_viewports(&gpu, &registry);
        let handle = registry.snapshot()[0].display_handle.expect("registered");
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test surface"),
            size: wgpu::Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let ctx = egui::Context::default();
        let first = ctx.run_ui(egui::RawInput::default(), |_| {});
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
            egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
        };
        let screen = rect(0.0, 0.0, 8.0, 8.0);
        let shapes = vec![
            // The frame on the left half, then an overlay over its corner.
            egui::Shape::image(
                egui::TextureId::User(handle),
                rect(0.0, 0.0, 4.0, 8.0),
                rect(0.0, 0.0, 1.0, 1.0),
                egui::Color32::WHITE,
            ),
            egui::Shape::rect_filled(rect(0.0, 0.0, 2.0, 2.0), 0.0, egui::Color32::RED),
        ]
        .into_iter()
        .map(|shape| egui::epaint::ClippedShape {
            clip_rect: screen,
            shape,
        })
        .collect();
        renderer.render(
            &gpu,
            &ctx,
            UiOutput {
                shapes,
                textures_delta: first.textures_delta,
                pixels_per_point: 1.0,
            },
            &target.create_view(&Default::default()),
            [8, 8],
            egui::Color32::from_gray(128),
        );
        let image = bae_gpu::transfer::read_texture(&gpu, &target).unwrap();
        let px = |x, y| {
            let p = image.pixel(x, y);
            [0, 1, 2, 3].map(|i| half(u16::from_le_bytes([p[2 * i], p[2 * i + 1]])))
        };
        let [r, g, _, a] = px(3, 5);
        assert!(
            (r - 2.0).abs() < 0.01 && (g - 2.0).abs() < 0.01 && a == 1.0,
            "frame {r} {g} {a}"
        );
        let grey = (((128.0 / 255.0) + 0.055) / 1.055f32).powf(2.4);
        let [r, ..] = px(6, 5);
        assert!((r - grey).abs() < 0.003, "background {r}");
        let [r, g, ..] = px(1, 1);
        assert!((r - 1.0).abs() < 0.003 && g < 0.003, "overlay {r} {g}");
    }
}

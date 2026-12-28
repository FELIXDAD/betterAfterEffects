//! What AE draws for footage it cannot show (its file is missing, or BAE
//! cannot read it): colour bars at the item's own size with the item's name
//! at the top left, white on black. Measured on AE 26 at 320 × 180,
//! 640 × 360, 1920 × 1080 and 3840 × 2160: the bars match to ±2 of 255.

use std::sync::Arc;

use bae_gpu::BufferInit as _;
use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt;
use bae_model::Time;
use parking_lot::Mutex;

use crate::IRect;
use crate::error::RenderError;
use crate::source::{EncodeContext, GpuImage, ImageAlpha, LayerSource, SourceRequest};

/// Provider ID of the bars with the item's name ([`PlaceholderRef`] in
/// [`CustomContent::data`](crate::CustomContent::data)); bae-text registers
/// it to write the name. Without it the bars are drawn without a name.
pub const PLACEHOLDER_PROVIDER: &str = "bae.placeholder";

/// AE's size for an item whose size is not known (File ▸ Import ▸
/// Placeholder).
pub const PLACEHOLDER_SIZE: [u32; 2] = [640, 480];

/// The bars of one item.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlaceholderRef {
    /// The item's name, written at the top left.
    pub name: String,
    /// The item's size in pixels.
    pub size: [u32; 2],
}

/// The name as a provider draws it: the black box at the bars' top left,
/// `size[0] × size[1]` pixels, with the coverage of the white text in it
/// (row-major).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Label {
    pub size: [u32; 2],
    pub coverage: Vec<u8>,
}

/// Where AE writes the name on bars `height` pixels tall: 36-pixel type
/// with its baseline 41.5 pixels down and 4 pixels in, in a black box 50
/// pixels tall that ends 4 pixels after the text. Bars under 360 pixels
/// tall get it scaled down with their height; taller ones the same size
/// (AE 26 at 1920 × 1080 and 3840 × 2160: a 50-pixel box).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelMetrics {
    pub font_size: f32,
    pub baseline: f32,
    pub margin: f32,
    /// The black box's height.
    pub height: u32,
}

impl LabelMetrics {
    pub fn new(bars_height: u32) -> Self {
        let h = (bars_height as f32).min(360.0);
        Self {
            font_size: h / 10.0,
            baseline: h * 41.5 / 360.0,
            margin: h * 4.0 / 360.0,
            height: ((h * 5.0 / 36.0).round() as u32).clamp(1, bars_height.max(1)),
        }
    }
}

const BARS: [[u8; 3]; 7] = [
    [204, 204, 204],
    [255, 255, 0],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [0, 0, 255],
];

const STRIP: [[u8; 3]; 7] = [
    [0, 0, 255],
    [19, 19, 19],
    [255, 0, 255],
    [19, 19, 19],
    [0, 255, 255],
    [19, 19, 19],
    [204, 204, 204],
];

/// The bars' colour at pixel `(x, y)` of `size`: seven bars over the top
/// two thirds, a strip of seven under them down to three quarters, two
/// grey ramps (white to black over the left three fifths and the rest)
/// down to seven eighths, and a grey scale of 21 steps (black, eleven
/// greys from dark to white, black) at the bottom.
fn bar_color([w, h]: [u32; 2], x: u32, y: u32) -> [u8; 3] {
    let (w, h, x, y) = (u64::from(w), u64::from(h), u64::from(x), u64::from(y));
    let column = ((x + 1) * 7 / w).min(6) as usize;
    if y < 2 * h / 3 {
        return BARS[column];
    }
    if y < 3 * h / 4 {
        return STRIP[column];
    }
    let grey = |v: u64| [v as u8; 3];
    if y < 7 * h / 8 {
        let split = 3 * w / 5;
        return if x < split {
            grey(255 - 255 * x / split.max(1))
        } else {
            grey(255 - 255 * (x - split) / (w - split).max(1))
        };
    }
    match (x + 1) * 21 / w {
        step @ 1..=11 => grey(255 * step / 11),
        _ => grey(0),
    }
}

/// AE's colour bars, `size` pixels: opaque 8-bit RGBA as a picture file
/// would hold it, row-major, with `label` over the top left.
pub fn color_bars(size: [u32; 2], label: Option<&Label>) -> Vec<[u8; 4]> {
    let [w, h] = size;
    let mut pixels = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = bar_color(size, x, y);
            pixels.push([r, g, b, 255]);
        }
    }
    if let Some(label) = label {
        let [lw, lh] = label.size;
        for y in 0..lh.min(h) {
            for x in 0..lw.min(w) {
                let c = label
                    .coverage
                    .get((y * lw + x) as usize)
                    .copied()
                    .unwrap_or(0);
                pixels[(y * w + x) as usize] = [c, c, c, 255];
            }
        }
    }
    pixels
}

/// The longest side of the bars' texture, and its most texels (8K).
const LONGEST: f64 = 16_384.0;
const MOST: f64 = 8192.0 * 4320.0;
/// The longest side the bars cover.
const FARTHEST: u32 = 1 << 24;

/// Colour bars as a layer source (a still). The GPU works them out for what is asked of them:
/// a texture of each missing item, as large as the item, took 6 GB in a project of 60 layers
/// of Photoshop files, and a quarter of a second each to fill.
pub struct ColorBars {
    size: [u32; 2],
    label: Option<Label>,
    hash: u64,
    /// The size of the bars, their colours and the name.
    bound: Mutex<Option<(std::sync::Weak<bae_gpu::GpuContext>, wgpu::BindGroup)>>,
}

impl std::fmt::Debug for ColorBars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ColorBars")
            .field("size", &self.size)
            .field("label", &self.label.as_ref().map(|l| l.size))
            .finish_non_exhaustive()
    }
}

impl ColorBars {
    /// Bars `size` pixels large (at least one), with `label`.
    pub fn new(size: [u32; 2], label: Option<Label>) -> Self {
        use std::hash::{Hash, Hasher};
        let size = size.map(|v| v.max(1));
        let mut hasher = rustc_hash::FxHasher::default();
        "bae.color_bars".hash(&mut hasher);
        size.hash(&mut hasher);
        label.hash(&mut hasher);
        Self {
            size,
            label,
            hash: hasher.finish(),
            bound: Mutex::new(None),
        }
    }

    /// The bars of `placeholder` without its name.
    pub fn unlabeled(placeholder: &PlaceholderRef) -> Arc<dyn LayerSource> {
        Arc::new(Self::new(placeholder.size, None))
    }

    /// How many pixels, across and down, each texel of them covers. Larger ones (a damaged
    /// project can say four billion pixels) are a smaller picture shown larger, without the
    /// name.
    fn step(&self) -> u32 {
        let [width, height] = self.size.map(f64::from);
        let step = (width.max(height) / LONGEST).max((width * height / MOST).sqrt());
        (step.ceil() as u32).max(1)
    }

    /// What `pipelines` draw them with.
    fn bind(&self, gpu: &bae_gpu::GpuContext, layout: &wgpu::BindGroupLayout) -> wgpu::BindGroup {
        let step = self.step();
        let label = self.label.as_ref().filter(|label| {
            step == 1 && label.coverage.len() >= (label.size[0] * label.size[1]) as usize
        });
        let [w, h] = self.size.map(|v| v.div_ceil(step));
        let [lw, lh] = label.map_or([0; 2], |label| label.size);
        // As a texture of half floats would have it, whatever the project works in.
        let level = |v: u8| half::f16::from_f32(f32::from(v) / 255.0).to_f32();
        let color = |[r, g, b]: [u8; 3]| [level(r), level(g), level(b), 1.0];
        let levels: Vec<f32> = (0..=255).map(level).collect();
        let mut uniform: Vec<u8> = Vec::new();
        uniform.extend(bytemuck::cast_slice(&[w, h, lw, lh]));
        for [r, g, b] in BARS.into_iter().chain(STRIP) {
            uniform.extend(bytemuck::cast_slice(&color([r, g, b])));
        }
        uniform.extend(bytemuck::cast_slice(&levels));
        let device = gpu.device();
        let uniform = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae-render.color-bars"),
            contents: &uniform,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let name = device.create_texture_with_data(
            gpu.queue(),
            &wgpu::TextureDescriptor {
                label: Some("bae-render.color-bars"),
                size: wgpu::Extent3d {
                    width: lw.max(1),
                    height: lh.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            label.map_or(&[0], |label| &label.coverage),
        );
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.color-bars"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &name.create_view(&Default::default()),
                    ),
                },
            ],
        })
    }
}

impl LayerSource for ColorBars {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn content_hash(&self, _time: Time) -> u64 {
        self.hash
    }

    fn takes_texture(&self) -> bool {
        true
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let passes = crate::gpu::Shared::get(ctx.gpu).bars.clone();
        let compiled = passes.compiled(ctx.gpu.device(), ctx.format);
        let group = {
            let mut bound = self.bound.lock();
            let here = Arc::downgrade(ctx.gpu);
            let known = bound.as_ref().filter(|(gpu, _)| gpu.ptr_eq(&here));
            match known {
                Some((_, group)) => group.clone(),
                None => {
                    let group = self.bind(ctx.gpu, &compiled.layout);
                    *bound = Some((here, group.clone()));
                    group
                }
            }
        };
        // Whole texels of what is asked for.
        let step = self.step();
        let [w, h] = self.size.map(|v| v.min(FARTHEST) as i32);
        let roi = request.roi.intersect(&IRect::new(0, 0, w, h));
        let across = step as i32;
        let from = [roi.x0, roi.y0].map(|v| v.max(0) / across);
        let to = [(roi.x1, w), (roi.y1, h)].map(|(v, most)| {
            ((v.max(1) - 1) / across + 1)
                .saturating_mul(across)
                .min(most)
        });
        let [x0, y0] = from.map(|v| v * across);
        let rect = IRect::new(x0, y0, to[0].max(x0 + 1), to[1].max(y0 + 1));
        let mut image = ctx.allocate(rect, f64::from(step))?;
        image.alpha = ImageAlpha::Opaque;
        let [width, height] = image.texel_size();
        let mut pass = (ctx.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae-render.color-bars"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &image.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, width, height);
        pass.set_pipeline(&compiled.pipeline);
        pass.set_bind_group(0, &group, &[]);
        // Where in the bars, 15 bits an axis.
        let at = from[0] as u32 | (from[1] as u32) << 15;
        pass.draw(0..3, at..at + 1);
        drop(pass);
        Ok(image)
    }
}

/// [`bar_color`], and the name over it.
const SHADER: &str = "
struct Bars {
    size: vec2<u32>,
    name: vec2<u32>,
    colors: array<vec4<f32>, 14>,
    levels: array<vec4<f32>, 64>,
}
@group(0) @binding(0) var<uniform> bars: Bars;
@group(0) @binding(1) var t_name: texture_2d<f32>;
struct Place {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) at: u32,
}
@vertex
fn vs_full(@builtin(vertex_index) vi: u32, @builtin(instance_index) at: u32) -> Place {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return Place(vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0), at);
}
fn grey(v: u32) -> vec4<f32> {
    let level = bars.levels[(v >> 2u) & 63u][v & 3u];
    return vec4<f32>(level, level, level, 1.0);
}
@fragment
fn fs_main(in: Place) -> @location(0) vec4<f32> {
    let p = vec2<u32>(floor(in.pos.xy)) + vec2<u32>(in.at & 0x7fffu, (in.at >> 15u) & 0x7fffu);
    if p.x < bars.name.x && p.y < bars.name.y {
        return grey(u32(round(textureLoad(t_name, vec2<i32>(p), 0).r * 255.0)));
    }
    let w = bars.size.x;
    let h = bars.size.y;
    let column = min((p.x + 1u) * 7u / w, 6u);
    if p.y < 2u * h / 3u {
        return bars.colors[column];
    }
    if p.y < 3u * h / 4u {
        return bars.colors[7u + column];
    }
    if p.y < 7u * h / 8u {
        let split = 3u * w / 5u;
        if p.x < split {
            return grey(255u - 255u * p.x / max(split, 1u));
        }
        return grey(255u - 255u * (p.x - split) / max(w - split, 1u));
    }
    let step = (p.x + 1u) * 21u / w;
    if step >= 1u && step <= 11u {
        return grey(255u * step / 11u);
    }
    return grey(0u);
}
";

struct Compiled {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

/// What draws bars on a device, by the format of the image.
#[derive(Default)]
pub(crate) struct BarPasses {
    compiled: Mutex<rustc_hash::FxHashMap<wgpu::TextureFormat, Arc<Compiled>>>,
}

impl BarPasses {
    /// Compiled where it is not yet (a short one).
    fn compiled(&self, device: &wgpu::Device, format: wgpu::TextureFormat) -> Arc<Compiled> {
        let mut all = self.compiled.lock();
        let compiled = all.entry(format).or_insert_with(|| {
            let visibility = wgpu::ShaderStages::FRAGMENT;
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bae-render.color-bars"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("bae-render.color-bars"),
                source: wgpu::ShaderSource::Wgsl(SHADER.into()),
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bae-render.color-bars"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bae-render.color-bars"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
            Arc::new(Compiled { layout, pipeline })
        });
        compiled.clone()
    }

    /// The warm-up.
    pub(crate) fn warm(&self, device: &wgpu::Device, formats: &[wgpu::TextureFormat]) {
        for &format in formats {
            self.compiled(device, format);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_are_aes() {
        // Samples of AE 26's placeholder at 640 × 360.
        let size = [640, 360];
        let at = |x, y| bar_color(size, x, y);
        assert_eq!(at(10, 100), [204, 204, 204]);
        assert_eq!(at(100, 100), [255, 255, 0]);
        assert_eq!(at(630, 100), [0, 0, 255]);
        assert_eq!(at(100, 250), [19, 19, 19]);
        assert_eq!(at(0, 280), [255; 3]);
        assert_eq!(at(384, 280), [255; 3]);
        assert_eq!(at(639, 290), [1; 3]);
        assert_eq!(at(10, 330), [0; 3]);
        assert_eq!(at(40, 330), [23; 3]);
        assert_eq!(at(350, 330), [255; 3]);
        assert_eq!(at(400, 330), [0; 3]);
    }

    #[test]
    fn the_label_is_drawn_over_the_top_left() {
        let label = Label {
            size: [4, 2],
            coverage: vec![0, 255, 0, 255, 0, 0, 0, 0],
        };
        let pixels = color_bars([20, 10], Some(&label));
        assert_eq!(pixels[0], [0, 0, 0, 255]);
        assert_eq!(pixels[1], [255, 255, 255, 255]);
        assert_eq!(pixels[20], [0, 0, 0, 255]);
        // Under the label: the bars.
        assert_eq!(pixels[2 * 20], [204, 204, 204, 255]);
    }

    #[test]
    fn the_label_scales_down_with_short_bars_only() {
        let m = LabelMetrics::new(360);
        assert_eq!(m.height, 50);
        assert!((m.font_size - 36.0).abs() < 0.01);
        assert_eq!(LabelMetrics::new(180).height, 25);
        assert_eq!(LabelMetrics::new(1080), m);
        assert_eq!(LabelMetrics::new(2160), m);
    }
}

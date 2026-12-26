//! Histograms of an effect's input for Effect Controls: AE's Levels shows
//! the histogram of what reaches the effect at the current time. A renderer
//! with a probe ([`crate::Renderer::set_histogram_probe`]) bins that effect's
//! input on the GPU while drawing the frame and reads the 4 × 256 bins back
//! without waiting ([`crate::Renderer::histogram`]).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt as _;
use bae_model::{PrimPath, Time};
use parking_lot::Mutex;

use crate::source::{GpuImage, ImageAlpha};

/// Levels per channel.
pub const BINS: usize = 256;

/// An effect input's histogram: pixel counts per 8-bit level of red, green,
/// blue (straight colour of the pixels that are not transparent) and alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    /// The effect instance.
    pub effect: PrimPath,
    /// Comp time of the frame.
    pub time: Time,
    /// Red, green, blue, alpha.
    pub bins: Box<[[u32; BINS]; 4]>,
}

const SHADER: &str = r#"
struct P { origin: vec2<u32>, size: vec2<u32>, straight: u32, step: u32, pad: vec2<u32> }
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>, 1024>;
@group(0) @binding(2) var<uniform> p: P;
var<workgroup> local: array<atomic<u32>, 1024>;

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    for (var i = li; i < 1024u; i += 256u) { atomicStore(&local[i], 0u); }
    workgroupBarrier();
    // Each invocation bins every `step`-th texel of its column and row.
    for (var y = gid.y; y < p.size.y; y += p.step) {
        for (var x = gid.x; x < p.size.x; x += p.step) {
            let c = textureLoad(src, vec2<i32>(p.origin + vec2(x, y)), 0);
            let a = clamp(c.a, 0.0, 1.0);
            atomicAdd(&local[768u + u32(round(a * 255.0))], 1u);
            if (c.a > 0.0) {
                var rgb = c.rgb;
                if (p.straight == 0u) { rgb = rgb / c.a; }
                let l = vec3<u32>(round(clamp(rgb, vec3(0.0), vec3(1.0)) * 255.0));
                atomicAdd(&local[l.x], 1u);
                atomicAdd(&local[256u + l.y], 1u);
                atomicAdd(&local[512u + l.z], 1u);
            }
        }
    }
    workgroupBarrier();
    for (var i = li; i < 1024u; i += 256u) {
        let n = atomicLoad(&local[i]);
        if (n > 0u) { atomicAdd(&bins[i], n); }
    }
}
"#;

/// Invocations per side of the dispatch (a grid of 16 × 16 workgroups, each
/// invocation striding over the image).
const GRID: u32 = 16 * 16;

/// The binning pipeline, made on a background thread the first time a probe
/// is set (the UI never waits for it).
#[derive(Clone, Default)]
pub(crate) struct HistogramPass(Arc<OnceLock<Pipeline>>, Arc<Mutex<bool>>);

pub(crate) struct Pipeline {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl HistogramPass {
    pub fn is_ready(&self) -> bool {
        self.0.get().is_some()
    }

    /// The pipeline, or `None` while it is being made (starting that).
    pub fn ready(&self, device: &wgpu::Device) -> Option<&Pipeline> {
        if let Some(p) = self.0.get() {
            return Some(p);
        }
        let mut started = self.1.lock();
        if !*started {
            *started = true;
            let (cell, device) = (self.0.clone(), device.clone());
            std::thread::spawn(move || {
                let _ = cell.set(Pipeline::new(&device));
            });
        }
        None
    }
}

impl Pipeline {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.histogram"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.histogram"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.histogram"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("bae-render.histogram"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, layout }
    }

    /// Records binning `image` into a new buffer and copying the bins to a
    /// mappable one, which is returned (map it after the submission).
    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        image: &GpuImage,
    ) -> wgpu::Buffer {
        let bytes = (4 * BINS * 4) as u64;
        let bins = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bae-render.histogram.bins"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        // New buffers start zeroed.
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bae-render.histogram.read"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let size = [
            (f64::from(image.rect.width()) / image.pixel_scale).ceil() as u32,
            (f64::from(image.rect.height()) / image.pixel_scale).ceil() as u32,
        ];
        let size = [
            size[0].min(image.texture.width()),
            size[1].min(image.texture.height()),
        ];
        let words = [
            0,
            0,
            size[0],
            size[1],
            u32::from(image.alpha != ImageAlpha::Premultiplied),
            GRID,
            0,
            0,
        ];
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae-render.histogram.params"),
            contents: &words.map(u32::to_le_bytes).concat(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.histogram"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&image.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: bins.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bae-render.histogram"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(GRID / 16, GRID / 16, 1);
        }
        encoder.copy_buffer_to_buffer(&bins, 0, &read, 0, bytes);
        read
    }
}

/// The latest histogram read back, and how many are still on their way.
#[derive(Default)]
pub(crate) struct Readback {
    latest: Mutex<Option<Arc<Histogram>>>,
    reading: AtomicUsize,
}

impl Readback {
    pub fn latest(&self) -> Option<Arc<Histogram>> {
        self.latest.lock().clone()
    }

    pub fn is_reading(&self) -> bool {
        self.reading.load(Ordering::Acquire) > 0
    }
}

/// One of [`Readback::reading`]: over when dropped, whether it came or not.
struct Reading(Arc<Readback>);

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.reading.fetch_sub(1, Ordering::Release);
    }
}

/// Maps `read` (submitted) and stores its bins in `into` when the GPU is done.
pub(crate) fn finish(read: wgpu::Buffer, effect: PrimPath, time: Time, into: &Arc<Readback>) {
    into.reading.fetch_add(1, Ordering::Relaxed);
    let into = Reading(into.clone());
    let buffer = read.clone();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            // (All of it, not only the counter in it: it ends with this callback.)
            let into = into;
            if result.is_err() {
                return;
            }
            let Ok(view) = buffer.slice(..).get_mapped_range() else {
                return;
            };
            let mut bins = Box::new([[0u32; BINS]; 4]);
            for (i, word) in view.as_chunks::<4>().0.iter().enumerate() {
                bins[i / BINS][i % BINS] = u32::from_le_bytes(*word);
            }
            drop(view);
            buffer.unmap();
            *into.0.latest.lock() = Some(Arc::new(Histogram { effect, time, bins }));
        });
}

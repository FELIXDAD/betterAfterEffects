use bae_gpu::{GpuContext, WarmUp, wgpu};
use bae_render::{Renderer, RendererConfig};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(super) struct Ready {
    pub gpu: Arc<GpuContext>,
    pub matcher: Matcher,
    pub features: super::features::Features,
    /// Shared by background tracking jobs. Built during GPU warm-up.
    renderer: Mutex<Renderer>,
}
impl Ready {
    /// The renderer, once no other analysis has it. One that ended in a panic
    /// does not keep the next from running.
    pub fn renderer(&self) -> MutexGuard<'_, Renderer> {
        self.renderer.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
pub(super) struct TrackingGpu(Mutex<Option<Arc<Ready>>>);
impl TrackingGpu {
    pub fn ready(&self, gpu: &Arc<GpuContext>) -> Option<Arc<Ready>> {
        self.0
            .lock()
            .ok()?
            .as_ref()
            .filter(|r| Arc::ptr_eq(&r.gpu, gpu) && !gpu.is_lost())
            .cloned()
    }
}
impl WarmUp for TrackingGpu {
    fn name(&self) -> &str {
        "motion tracker"
    }
    fn priority(&self) -> u8 {
        15
    }
    fn waits(&self) -> bool {
        true
    }
    /// Compiles the matching pipelines (the renderer waits for an analysis).
    /// Windows' shader compiler took more than a minute for the features'
    /// where they were not shipped compiled ([`prepare_distribution`]).
    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        let matcher = Matcher::new(gpu.device());
        bae_gpu::warm_up::give_way();
        let ready = Ready {
            gpu: gpu.clone(),
            matcher,
            features: super::features::Features::new(gpu.device()),
            renderer: Mutex::new(Renderer::with_config(
                gpu.clone(),
                RendererConfig {
                    frame_cache_bytes: 0,
                    pool_idle_bytes: 32 << 20,
                    // Tracking reads each frame once.
                    layer_cache: false,
                    batch: false,
                },
            )),
        };
        *self.0.lock().map_err(|e| e.to_string())? = Some(Arc::new(ready));
        Ok(())
    }
}

/// Compiles the tracker's shaders, which `cargo xtask dist` ships for Windows.
#[cfg(windows)]
pub fn prepare_distribution(gpu: &GpuContext) {
    Matcher::new(gpu.device());
    super::features::Features::new(gpu.device());
}

pub(super) struct Matcher {
    /// The scores of every place, and the peak between them.
    stages: [wgpu::ComputePipeline; 2],
    layout: wgpu::BindGroupLayout,
    /// Buffers and bindings reused from frame to frame (one analysis runs
    /// at a time).
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// One per region of a frame.
    slots: Vec<Slot>,
    /// The peaks read back (16 bytes per region).
    staging: Option<wgpu::Buffer>,
}

/// A region's buffers, grown to the largest search grid so far.
struct Slot {
    params: wgpu::Buffer,
    scores: wgpu::Buffer,
    peak: wgpu::Buffer,
    /// Bindings by (reference, current) texture: the analysed
    /// frames come from a few reused textures.
    groups: Vec<(wgpu::Texture, wgpu::Texture, wgpu::BindGroup)>,
}

/// Regions analysed in one submission at most.
const MAX_REGIONS: usize = 8;
/// Correlation bindings kept per region.
const MAX_GROUPS: usize = 4;

pub(super) struct Region<'a> {
    pub reference: &'a wgpu::Texture,
    pub field: u32,
    pub center: [i32; 2],
    pub search_center: [i32; 2],
    pub feature: [u32; 2],
    pub search: [u32; 2],
}
#[derive(Clone, Copy)]
pub(super) struct Options {
    pub channel: u32,
    pub subpixel: bool,
    pub enhance: u32,
    pub field: u32,
    pub radius: u32,
}

/// Regions being matched.
pub(super) struct Pending {
    staging: wgpu::Buffer,
    ready: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    regions: usize,
}

impl Matcher {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("motion tracker"),
            source: wgpu::ShaderSource::Wgsl(bae_gpu::wgsl!("match.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage = buffer(wgpu::BufferBindingType::Storage { read_only: false });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tracking"),
            entries: &[
                entry(0, picture),
                entry(1, picture),
                entry(2, buffer(wgpu::BufferBindingType::Uniform)),
                entry(3, storage),
                entry(4, storage),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tracking"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let build = |name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            stages: ["correlate", "peak"].map(build),
            layout,
            state: Mutex::default(),
        }
    }

    /// Slot `n` with a scores buffer of at least `bytes`.
    fn slot<'s>(
        &self,
        d: &wgpu::Device,
        slots: &'s mut Vec<Slot>,
        n: usize,
        bytes: u64,
    ) -> &'s mut Slot {
        if slots.get(n).is_none_or(|s| s.scores.size() < bytes) {
            let buf = |label, size, usage| {
                d.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let params = buf(
                "tracking window",
                64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            );
            let scores = buf("tracking scores", bytes, wgpu::BufferUsages::STORAGE);
            let peak = buf(
                "tracking peak",
                16,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            );
            let slot = Slot {
                params,
                scores,
                peak,
                groups: Vec::new(),
            };
            if n < slots.len() {
                slots[n] = slot;
            } else {
                slots.push(slot);
            }
        }
        &mut slots[n]
    }
    /// Runs on the analysis thread: where each region is, and how well it
    /// matches there.
    pub fn analyze(
        &self,
        gpu: &GpuContext,
        current: &wgpu::Texture,
        regions: &[Region<'_>],
        opts: Options,
    ) -> Result<Vec<[f32; 3]>, String> {
        self.finish(gpu, self.begin(gpu, current, regions, opts)?)
    }
    /// Starts to match `regions`; [`Self::finish`] waits for it, before the
    /// next begins. One readback and one submission for all of them; the
    /// buffers and bindings are reused across frames.
    pub fn begin(
        &self,
        gpu: &GpuContext,
        current: &wgpu::Texture,
        regions: &[Region<'_>],
        opts: Options,
    ) -> Result<Pending, String> {
        if regions.is_empty() || regions.len() > MAX_REGIONS {
            return Err("invalid track point count".into());
        }
        let d = gpu.device();
        let mut state = self.state.lock().map_err(|e| e.to_string())?;
        let State { slots, staging } = &mut *state;
        // Taken while mapped: an analysis failing midway leaves no mapped
        // buffer behind.
        let staging = staging.take().unwrap_or_else(|| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("tracking samples"),
                size: 16 * MAX_REGIONS as u64,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let mut groups = Vec::new();
        for (n, r) in regions.iter().enumerate() {
            let f = r.feature.map(|n| n.max(2));
            let search = [r.search[0].max(f[0]), r.search[1].max(f[1])];
            let grid = [search[0] - f[0] + 1, search[1] - f[1] + 1];
            let bytes = u64::from(grid[0]) * u64::from(grid[1]) * 4;
            if bytes > d.limits().max_storage_buffer_binding_size
                || grid
                    .iter()
                    .any(|v| v.div_ceil(8) > d.limits().max_compute_workgroups_per_dimension)
            {
                return Err("tracking search region exceeds device limits".into());
            }
            let origin = [
                r.search_center[0] - (grid[0] / 2) as i32,
                r.search_center[1] - (grid[1] / 2) as i32,
            ];
            let words = [
                r.center[0] as u32,
                r.center[1] as u32,
                origin[0] as u32,
                origin[1] as u32,
                f[0],
                f[1],
                grid[0],
                grid[1],
                opts.channel,
                u32::from(opts.subpixel),
                opts.enhance,
                opts.radius,
                r.field,
                opts.field,
                0,
                0,
            ];
            let data: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
            let slot = self.slot(d, slots, n, bytes);
            gpu.queue().write_buffer(&slot.params, 0, &data);
            let cached = slot
                .groups
                .iter()
                .position(|(a, b, _)| a == r.reference && b == current);
            let at = match cached {
                Some(at) => at,
                None => {
                    let reference = r.reference.create_view(&Default::default());
                    let cur = current.create_view(&Default::default());
                    let resources = [
                        wgpu::BindingResource::TextureView(&reference),
                        wgpu::BindingResource::TextureView(&cur),
                        slot.params.as_entire_binding(),
                        slot.scores.as_entire_binding(),
                        slot.peak.as_entire_binding(),
                    ];
                    let entries: Vec<_> = (0..)
                        .zip(resources)
                        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                        .collect();
                    let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("tracking"),
                        layout: &self.layout,
                        entries: &entries,
                    });
                    if slot.groups.len() >= MAX_GROUPS {
                        slot.groups.remove(0);
                    }
                    slot.groups
                        .push((r.reference.clone(), current.clone(), group));
                    slot.groups.len() - 1
                }
            };
            let group = &slot.groups[at].2;
            groups.push((group.clone(), grid.map(|n| n.div_ceil(8))));
        }
        // All regions at once, stage by stage.
        let mut enc = d.create_command_encoder(&Default::default());
        for (stage, pipeline) in self.stages.iter().enumerate() {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            for (group, grid) in &groups {
                let [x, y] = if stage == 0 { *grid } else { [1, 1] };
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(x, y, 1);
            }
        }
        for (n, slot) in slots.iter().take(regions.len()).enumerate() {
            enc.copy_buffer_to_buffer(&slot.peak, 0, &staging, 16 * n as u64, 16);
        }
        gpu.queue().submit([enc.finish()]);
        let (tx, ready) = std::sync::mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        Ok(Pending {
            staging,
            ready,
            regions: regions.len(),
        })
    }
    pub fn finish(&self, gpu: &GpuContext, pending: Pending) -> Result<Vec<[f32; 3]>, String> {
        let Pending {
            staging,
            ready,
            regions,
        } = pending;
        // Without holding the device lock the UI's presents need.
        let mut got = None;
        gpu.wait_until(|| {
            got = ready.try_recv().ok();
            got.is_some()
        })
        .map_err(|e| e.to_string())?;
        got.expect("ready").map_err(|e| e.to_string())?;
        let data = staging
            .get_mapped_range(..16 * regions as u64)
            .map_err(|e| e.to_string())?;
        let peaks = data
            .as_chunks::<16>()
            .0
            .iter()
            .map(|chunk| {
                std::array::from_fn(|i| {
                    f32::from_le_bytes(chunk[4 * i..4 * i + 4].try_into().expect("four bytes"))
                })
            })
            .collect();
        drop(data);
        staging.unmap();
        self.state.lock().map_err(|e| e.to_string())?.staging = Some(staging);
        Ok(peaks)
    }
}

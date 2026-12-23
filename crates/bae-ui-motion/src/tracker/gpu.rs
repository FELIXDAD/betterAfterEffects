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
    /// [`STAGES`].
    stages: [wgpu::ComputePipeline; 6],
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
    /// A large region and its feature by blocks.
    small: wgpu::Buffer,
    /// Bindings by (reference, current) texture: the analysed
    /// frames come from a few reused textures.
    groups: Vec<(wgpu::Texture, wgpu::Texture, wgpu::BindGroup)>,
}

/// Passes in their order: for a large region the search by blocks, and then
/// around its best place; for all others every place; the peak between them.
const STAGES: [&str; 6] = [
    "shrink",
    "correlate_far",
    "peak_far",
    "correlate_near",
    "correlate",
    "peak",
];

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

/// Pairs of pixels compared in one submission at most, a few milliseconds:
/// Windows resets a GPU that takes two seconds for one.
const MOST_WORK: u64 = 64 << 20;
/// Work submitted at most before the GPU has done it: the app draws after it.
const MOST_AHEAD: u64 = 4 * MOST_WORK;

/// How many pixels apart a region is searched first: a large one by blocks,
/// or a frame would take seconds (300 by 300 pixels searched in 1500 by 1000).
fn step(feature: [u32; 2], grid: [u32; 2]) -> u32 {
    let pairs = pairs(feature, grid);
    let mut step = 1;
    let most = feature[0].min(feature[1]) / 4;
    if pairs > MOST_WORK {
        while pairs / u64::from(step).pow(4) > 24 << 20 && 2 * step <= most {
            step *= 2;
        }
    }
    step
}
fn pairs(feature: [u32; 2], grid: [u32; 2]) -> u64 {
    feature.into_iter().chain(grid).map(u64::from).product()
}

/// One pass over a region: rows of places from `first`, and its work.
struct Part {
    region: usize,
    first: u32,
    tiles: [u32; 2],
    work: u64,
}
/// A search of `grid` places in parts of at most [`MOST_WORK`].
fn parts(region: usize, grid: [u32; 2], work: u64) -> impl Iterator<Item = Part> {
    let rows = grid[1].div_ceil(8);
    let count = work.div_ceil(MOST_WORK).clamp(1, rows.into()) as u32;
    let each = rows.div_ceil(count);
    (0..rows).step_by(each as usize).map(move |first| {
        let rows_here = each.min(rows - first);
        Part {
            region,
            first: 8 * first,
            tiles: [grid[0].div_ceil(8), rows_here],
            work: work * u64::from(rows_here) / u64::from(rows),
        }
    })
}

/// Waits until the GPU has done all that is submitted.
fn settle(gpu: &GpuContext) -> Result<(), String> {
    let (tx, done) = std::sync::mpsc::channel();
    gpu.queue().on_submitted_work_done(move || {
        let _ = tx.send(());
    });
    gpu.wait_until(|| done.try_recv().is_ok())
        .map_err(|e| e.to_string())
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
                entry(5, storage),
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
                compilation_options: wgpu::PipelineCompilationOptions {
                    // Written before they are read; FXC takes long to clear them.
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
        };
        Self {
            stages: STAGES.map(build),
            layout,
            state: Mutex::default(),
        }
    }

    /// Slot `n` with buffers for the scores and the blocks of at least `bytes`.
    fn slot<'s>(
        &self,
        d: &wgpu::Device,
        slots: &'s mut Vec<Slot>,
        n: usize,
        bytes: [u64; 2],
    ) -> &'s mut Slot {
        let held = slots
            .get(n)
            .map_or([0; 2], |s| [s.scores.size(), s.small.size()]);
        if held[0] < bytes[0] || held[1] < bytes[1] {
            let bytes = [held[0].max(bytes[0]), held[1].max(bytes[1])];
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
            let scores = buf("tracking scores", bytes[0], wgpu::BufferUsages::STORAGE);
            let small = buf("tracking blocks", bytes[1], wgpu::BufferUsages::STORAGE);
            let peak = buf(
                "tracking peak",
                16,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            );
            let slot = Slot {
                params,
                scores,
                peak,
                small,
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
        let mut stages: [Vec<Part>; STAGES.len()] = Default::default();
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
            let step = step(f, grid);
            let cells = f.map(|n| n / step);
            let far = grid.map(|n| n.div_ceil(step));
            let mut blocks = u64::from(cells[0]) * u64::from(cells[1]);
            blocks += u64::from(cells[0] + far[0] - 1) * u64::from(cells[1] + far[1] - 1);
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
                step,
                0,
            ];
            let data: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
            let blocks = if step > 1 { 16 * blocks } else { 16 };
            let slot = self.slot(d, slots, n, [bytes, blocks]);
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
                        slot.small.as_entire_binding(),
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
            // To enhance a pixel or to fill in its field takes more of them.
            let enhanced = if opts.enhance == 0 { 1 } else { 5 };
            let cost = enhanced * (1 + u64::from(opts.field.max(r.field).min(1)));
            let one = |region| parts(region, [1; 2], 0);
            if step > 1 {
                let region = [cells[0] + far[0] - 1, cells[1] + far[1] - 1];
                let near = grid.map(|n| n.min(2 * step + 1));
                let shrunk = cost * pairs(region, [step; 2]);
                stages[0].extend(parts(n, region, 0).map(|p| Part { work: shrunk, ..p }));
                stages[1].extend(parts(n, far, pairs(cells, far)));
                stages[2].extend(one(n));
                stages[3].extend(parts(n, near, 0).map(|p| Part {
                    work: cost * pairs(near, [64; 2]),
                    ..p
                }));
            } else {
                stages[4].extend(parts(n, grid, cost * pairs(f, grid)));
            }
            stages[5].extend(one(n));
            groups.push((group.clone(), data));
        }
        // All regions at once, stage by stage.
        let mut enc = d.create_command_encoder(&Default::default());
        let (mut work, mut ahead) = (0, 0);
        let mut set = vec![0; groups.len()];
        for (pipeline, parts) in self.stages.iter().zip(&stages) {
            for part in parts {
                let (group, params) = &groups[part.region];
                let moved = set[part.region] != part.first;
                if work > 0 && (moved || work + part.work > MOST_WORK) {
                    let full =
                        std::mem::replace(&mut enc, d.create_command_encoder(&Default::default()));
                    gpu.queue().submit([full.finish()]);
                    ahead += work;
                    work = 0;
                    if ahead > MOST_AHEAD {
                        settle(gpu)?;
                        ahead = 0;
                    }
                }
                if moved {
                    set[part.region] = part.first;
                    let mut params = params.clone();
                    params[60..64].copy_from_slice(&part.first.to_le_bytes());
                    let slot = &slots[part.region];
                    gpu.queue().write_buffer(&slot.params, 0, &params);
                }
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(part.tiles[0], part.tiles[1], 1);
                drop(pass);
                work += part.work.max(1);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_search_keeps_the_gpu_long() {
        for (feature, search) in [
            ([20, 20], [60, 60]),
            ([300, 300], [1500, 1000]),
            ([1000, 1000], [3840, 2160]),
            ([4, 4], [3840, 2160]),
            ([2000, 10], [3840, 2160]),
        ] {
            let grid = [search[0] - feature[0] + 1, search[1] - feature[1] + 1];
            let step = step(feature, grid);
            let far = grid.map(|n: u32| n.div_ceil(step));
            let work = pairs(feature.map(|n| n / step), far);
            let mut rows = 0;
            for part in parts(0, far, work) {
                assert_eq!(part.first, 8 * rows);
                rows += part.tiles[1];
                // At least one row of tiles.
                let row = work / u64::from(far[1].div_ceil(8));
                assert!(part.work <= MOST_WORK + row, "{feature:?} {search:?}");
            }
            assert_eq!(rows, far[1].div_ceil(8));
        }
        assert_eq!(step([20, 20], [41, 41]), 1);
    }
}

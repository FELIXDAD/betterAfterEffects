use bae_gpu::{GpuContext, WarmUp, wgpu};
use bae_render::{Renderer, RendererConfig};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct Ready {
    pub gpu: Arc<GpuContext>,
    pub matcher: Matcher,
    pub features: crate::features::Features,
    pub shrink: crate::shrink::Shrink,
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
pub struct TrackingGpu(Mutex<Option<Arc<Ready>>>);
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
    /// where they were not shipped compiled (`for_distribution`).
    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        let matcher = Matcher::new(gpu);
        bae_gpu::warm_up::give_way();
        let ready = Ready {
            gpu: gpu.clone(),
            matcher,
            features: crate::features::Features::new(gpu.device()),
            shrink: crate::shrink::Shrink::new(gpu.device()),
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

    fn for_distribution(&self, gpu: &Arc<GpuContext>) {
        Matcher::new(gpu);
        crate::features::Features::new(gpu.device());
        crate::shrink::Shrink::new(gpu.device());
    }
}

pub struct Matcher {
    take_reference: wgpu::ComputePipeline,
    take_frame: wgpu::ComputePipeline,
    /// Of pixels with one value, and with three.
    correlate: [wgpu::ComputePipeline; 2],
    peak_far: wgpu::ComputePipeline,
    take_near: wgpu::ComputePipeline,
    correlate_near: [wgpu::ComputePipeline; 2],
    peak: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    /// Buffers and bindings reused from frame to frame (one analysis runs
    /// at a time).
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// [`BUFFERS`], grown to the largest search so far.
    buffers: Vec<wgpu::Buffer>,
    /// The buffers' bindings by texture: the analysed frames come from a few
    /// reused ones.
    groups: Vec<(wgpu::Texture, wgpu::BindGroup)>,
    /// What the references' values were taken of, by region.
    taken: [Option<Taken>; MAX_REGIONS],
    /// The peaks read back (16 bytes per region).
    staging: Option<wgpu::Buffer>,
}

/// A picture ([`Region::picture`]), what was read of it and where it is kept.
type Taken = (u64, [u32; 14]);

/// The shader's buffers from binding 1 on.
const BUFFERS: [&str; 6] = [
    "tracking regions",
    "tracking passes",
    "tracking scores",
    "tracking peaks",
    "tracking references",
    "tracking frame",
];
/// Bytes of a pass' uniforms with what the offsets to them are aligned to.
const CHUNK: u64 = 256;

/// Regions analysed in one submission at most.
const MAX_REGIONS: usize = 8;
/// Bindings kept: the frames in use and the references.
const MAX_GROUPS: usize = 12;

pub struct Region<'a> {
    pub reference: &'a wgpu::Texture,
    /// A number only this content of `reference` has: what was read of it for
    /// the frame before is used again. `None` reads it every time.
    pub picture: Option<u64>,
    pub field: u32,
    pub center: [i32; 2],
    pub search_center: [i32; 2],
    pub feature: [u32; 2],
    pub search: [u32; 2],
}
#[derive(Clone, Copy)]
pub struct Options {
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
    area(feature) * area(grid)
}
fn area([x, y]: [u32; 2]) -> u64 {
    u64::from(x) * u64::from(y)
}
/// How many pixels apart about `most` of a feature's are, or all of them.
fn apart(feature: [u32; 2], most: f64) -> u32 {
    (area(feature) as f64 / most).sqrt().ceil().max(1.) as u32
}

/// Workgroups of a pass from `first` on, and their work.
#[derive(Clone, Copy, Debug, Default)]
struct Part {
    first: u32,
    groups: u32,
    work: u64,
}
/// A pass over regions of `(workgroups, work)` each, in parts of at most
/// [`MOST_WORK`], and the first workgroup of every region.
fn parts(regions: impl IntoIterator<Item = (u64, u64)>) -> (Vec<u32>, Vec<Part>) {
    /// What `dispatch_workgroups` takes.
    const MOST_GROUPS: u32 = 65535;
    let (mut firsts, mut parts) = (Vec::new(), Vec::new());
    let mut part = Part::default();
    for (groups, work) in regions {
        firsts.push(part.first + part.groups);
        let (mut left, each) = (groups, (work / groups.max(1)).max(1));
        while left > 0 {
            let room = MOST_WORK.saturating_sub(part.work) / each;
            let room = room.max(u64::from(part.groups == 0)).min(left);
            let room = room.min(u64::from(MOST_GROUPS - part.groups)) as u32;
            if room == 0 {
                parts.push(part);
                part = Part {
                    first: part.first + part.groups,
                    ..Part::default()
                };
                continue;
            }
            part.groups += room;
            part.work += u64::from(room) * each;
            left -= u64::from(room);
        }
    }
    if part.groups > 0 {
        parts.push(part);
    }
    (firsts, parts)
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
pub struct Pending {
    staging: wgpu::Buffer,
    submission: wgpu::SubmissionIndex,
    ready: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    regions: usize,
}

impl Matcher {
    pub fn new(gpu: &GpuContext) -> Self {
        let device = gpu.device();
        let shader = wgpu::ShaderModuleDescriptor {
            label: Some("motion tracker"),
            source: wgpu::ShaderSource::Wgsl(crate::packed::wgsl!("match.wgsl").into()),
        };
        // wgpu counts the rounds of every loop to leave it after 2^64 of them.
        let module = if gpu.adapter_info().backend == wgpu::Backend::Metal {
            let checks = wgpu::ShaderRuntimeChecks {
                force_loop_bounding: false,
                ..wgpu::ShaderRuntimeChecks::checked()
            };
            // SAFETY: every loop counts pixels, places, regions or lanes up to a
            // whole number in fixed steps of at least one. All other checks stay.
            unsafe { device.create_shader_module_trusted(shader, checks) }
        } else {
            device.create_shader_module(shader)
        };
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
        let buffer = |ty, has_dynamic_offset| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset,
            min_binding_size: None,
        };
        let storage = buffer(wgpu::BufferBindingType::Storage { read_only: false }, false);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tracking"),
            entries: &[
                entry(0, picture),
                entry(1, buffer(wgpu::BufferBindingType::Uniform, false)),
                entry(2, buffer(wgpu::BufferBindingType::Uniform, true)),
                entry(3, storage),
                entry(4, storage),
                entry(5, storage),
                entry(6, storage),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tracking"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let build = |name, constants: &[(&str, f64)]| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants,
                    // Written before they are read; FXC takes long to clear them.
                    zero_initialize_workgroup_memory: false,
                },
                cache: None,
            })
        };
        let by_values = |name| [1., 3.].map(|n| build(name, &[("VALUES", n)]));
        Self {
            take_reference: build("take_reference", &[]),
            take_frame: build("take_frame", &[]),
            correlate: by_values("correlate"),
            peak_far: build("peak_far", &[]),
            take_near: build("take_near", &[]),
            correlate_near: by_values("correlate_near"),
            peak: build("peak", &[]),
            layout,
            state: Mutex::default(),
        }
    }

    /// The buffers, each of at least `bytes`.
    fn fit(state: &mut State, d: &wgpu::Device, bytes: [u64; BUFFERS.len()]) {
        let held = |i: usize| state.buffers.get(i).map_or(0, wgpu::Buffer::size);
        if (0..BUFFERS.len()).all(|i| held(i) >= bytes[i]) {
            return;
        }
        let buffers = BUFFERS.iter().zip(bytes).enumerate().map(|(i, (name, n))| {
            let usage = match i {
                0 | 1 => wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                _ => wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            };
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(name),
                size: n.max(held(i)),
                usage,
                mapped_at_creation: false,
            })
        });
        state.buffers = buffers.collect();
        state.groups.clear();
        state.taken = Default::default();
    }
    /// The bindings with `picture`.
    fn group(
        &self,
        state: &mut State,
        d: &wgpu::Device,
        picture: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        if let Some(i) = state.groups.iter().position(|(t, _)| t == picture) {
            // The one used longest ago leaves first.
            let held = state.groups.remove(i);
            state.groups.push(held);
            return state.groups[state.groups.len() - 1].1.clone();
        }
        let view = picture.create_view(&Default::default());
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }];
        entries.extend((1..).zip(&state.buffers).map(|(binding, buffer)| {
            let part = (binding == 2)
                .then_some(wgpu::BufferSize::new(16))
                .flatten();
            wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: 0,
                    size: part,
                }),
            }
        }));
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tracking"),
            layout: &self.layout,
            entries: &entries,
        });
        if state.groups.len() >= MAX_GROUPS {
            state.groups.remove(0);
        }
        state.groups.push((picture.clone(), group.clone()));
        group
    }
    /// Lets go of the last analysis' pictures and buffers.
    pub fn release(&self) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = State::default();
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
        let state = &mut *state;
        // Taken while mapped: an analysis failing midway leaves no mapped
        // buffer behind.
        let staging = state.staging.take().unwrap_or_else(|| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("tracking samples"),
                size: 16 * MAX_REGIONS as u64,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let values = if opts.channel == 0 { 3 } else { 1 };
        // To enhance a pixel or to fill in its field takes more of them.
        let cost =
            |field: u32| (if opts.enhance == 0 { 1 } else { 5 }) * (1 + u64::from(field.min(1)));
        // Values kept so far: scores, of the references, of the frame.
        let mut used = [0; 3];
        let mut words: Vec<[u32; 28]> = Vec::new();
        // Workgroups and work of the passes: a reference's, then the frame's.
        let mut references = Vec::new();
        let mut frame: [Vec<(u64, u64)>; 4] = Default::default();
        for r in regions {
            let f = r.feature.map(|n| n.max(2));
            let search = [r.search[0].max(f[0]), r.search[1].max(f[1])];
            let grid = [search[0] - f[0] + 1, search[1] - f[1] + 1];
            let origin = [
                r.search_center[0] - (grid[0] / 2) as i32,
                r.search_center[1] - (grid[1] / 2) as i32,
            ];
            let step = step(f, grid);
            let cells = f.map(|n| n / step);
            let far = grid.map(|n| n.div_ceil(step));
            let wide = [cells[0] + far[0] - 1, cells[1] + far[1] - 1];
            let near = grid.map(|n| n.min(2 * step + 1));
            let strides = [4096., 16384.].map(|most| apart(f, most));
            let [some, more] = strides.map(|n| area(f.map(|v| v.div_ceil(n))));
            let some = if step > 1 { some } else { 0 };
            let more = if opts.subpixel { 3 * more } else { 0 };
            let whole = (0..2).all(|i| {
                let from = i64::from(r.center[i]) - i64::from(f[i] / 2);
                let size = [r.reference.width(), r.reference.height()][i];
                from >= 0 && from + i64::from(f[i]) <= i64::from(size)
            });
            let tiles = |grid: [u32; 2]| area(grid.map(|n| n.div_ceil(8)));
            let taken = area(cells) + some + more;
            references.push((
                taken.div_ceil(64),
                cost(r.field) * (area(cells) * u64::from(step * step) + some + 2 * more),
            ));
            let each = u64::from(step * step) * cost(opts.field);
            frame[0].push((tiles(wide), each * area(wide)));
            frame[1].push((tiles(far), area(cells) * area(far)));
            let tried = some * area(near);
            frame[2].push((tried.div_ceil(64), cost(opts.field) * tried));
            frame[3].push((if some > 0 { tiles(near) } else { 0 }, tried));
            let at = used.map(|n: u64| u32::try_from(n).unwrap_or(u32::MAX));
            words.push([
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
                u32::from(whole),
                at[1],
                at[2],
                at[0],
                strides[0],
                0,
                0,
                0,
                0,
                strides[1],
                0,
                0,
                0,
            ]);
            used[0] += area(far).max(if step > 1 { area(near) } else { 0 });
            used[1] += values * taken;
            used[2] += values * (area(wide) + tried);
        }
        let limit = d.limits().max_storage_buffer_binding_size;
        if used.iter().any(|n| 4 * n > limit) {
            return Err("tracking search region exceeds device limits".into());
        }
        let large = words.iter().any(|w| w[14] > 1);
        let references: Vec<_> = references.into_iter().map(|r| parts([r]).1).collect();
        let [take, far, take_near, near] = frame.map(parts);
        for (i, firsts) in [&take.0, &far.0, &take_near.0, &near.0]
            .into_iter()
            .enumerate()
        {
            for (w, first) in words.iter_mut().zip(firsts) {
                w[20 + i] = *first;
            }
        }
        let frame = [&take.1, &far.1, &take_near.1, &near.1];
        let most = 2 + references.iter().chain(frame).map(Vec::len).sum::<usize>();
        let bytes = [
            size_of::<[[u32; 28]; MAX_REGIONS]>() as u64,
            CHUNK * most as u64,
            4 * used[0],
            16 * MAX_REGIONS as u64,
            4 * used[1],
            4 * used[2],
        ];
        Self::fit(state, d, bytes);
        // Others' values may lie over those of a region that is gone.
        state.taken[regions.len()..].fill(None);
        // Pass by pass: the parts' uniforms, and where each begins.
        let count = regions.len() as u32;
        let mut chunks: Vec<[u32; 3]> = Vec::new();
        let mut passes = Vec::new();
        let mut pass = |pipeline, picture: Option<usize>, parts: &[Part]| {
            for part in parts {
                let region = picture.unwrap_or(0) as u32;
                passes.push((pipeline, picture, chunks.len(), *part));
                chunks.push([part.first, count, region]);
            }
        };
        for (n, r) in regions.iter().enumerate() {
            let w = &words[n];
            let now = r.picture.map(|id| {
                let all = [w[0], w[1], w[4], w[5], w[8], w[9], w[10], w[11], w[12]];
                let more = [w[14], w[16], w[19], w[24], 0];
                let mut read = [0; 14];
                read[..9].copy_from_slice(&all);
                read[9..].copy_from_slice(&more);
                (id, read)
            });
            if now.is_none() || state.taken[n] != now {
                pass(&self.take_reference, Some(n), &references[n]);
            }
            state.taken[n] = now;
        }
        let kind = usize::from(opts.channel == 0);
        let each = [Part {
            groups: count,
            ..Part::default()
        }];
        pass(&self.take_frame, None, &take.1);
        pass(&self.correlate[kind], None, &far.1);
        if large {
            pass(&self.peak_far, None, &each);
            pass(&self.take_near, None, &take_near.1);
            pass(&self.correlate_near[kind], None, &near.1);
        }
        pass(&self.peak, None, &each);
        let bytes = |words: &[u32]| {
            words
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect::<Vec<_>>()
        };
        let queue = gpu.queue();
        queue.write_buffer(&state.buffers[0], 0, &bytes(words.as_flattened()));
        let mut uniforms = vec![0; CHUNK as usize * chunks.len()];
        for (at, chunk) in uniforms.chunks_mut(CHUNK as usize).zip(&chunks) {
            at[..12].copy_from_slice(&bytes(chunk));
        }
        queue.write_buffer(&state.buffers[1], 0, &uniforms);
        let mut enc = d.create_command_encoder(&Default::default());
        let (mut work, mut ahead) = (0, 0);
        for (pipeline, picture, at, part) in passes {
            if work > 0 && work + part.work > MOST_WORK {
                let full =
                    std::mem::replace(&mut enc, d.create_command_encoder(&Default::default()));
                queue.submit([full.finish()]);
                ahead += work;
                work = 0;
                if ahead > MOST_AHEAD {
                    settle(gpu)?;
                    ahead = 0;
                }
            }
            let group = self.group(state, d, picture.map_or(current, |n| regions[n].reference));
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[at as u32 * CHUNK as u32]);
            pass.dispatch_workgroups(part.groups, 1, 1);
            work += part.work.max(1);
        }
        let peaks = 16 * regions.len() as u64;
        enc.copy_buffer_to_buffer(&state.buffers[3], 0, &staging, 0, peaks);
        let submission = queue.submit([enc.finish()]);
        let (tx, ready) = std::sync::mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        Ok(Pending {
            staging,
            submission,
            ready,
            regions: regions.len(),
        })
    }
    pub fn finish(&self, gpu: &GpuContext, pending: Pending) -> Result<Vec<[f32; 3]>, String> {
        let Pending {
            staging,
            submission,
            ready,
            regions,
        } = pending;
        let mut got = None;
        gpu.wait_for(submission, || {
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
            let groups = area(far.map(|n| n.div_ceil(8)));
            // Between two small ones.
            let (firsts, parts) = parts([(1, 10), (groups, work), (3, 10)]);
            assert_eq!(firsts, [0, 1, 1 + groups as u32]);
            let mut first = 0;
            for part in &parts {
                assert_eq!(part.first, first);
                first += part.groups;
                // At least one workgroup.
                assert!(
                    part.work <= MOST_WORK.max(work / groups) && part.groups <= 65535,
                    "{feature:?} {search:?}"
                );
            }
            assert_eq!(first, groups as u32 + 4);
        }
        assert_eq!(step([20, 20], [41, 41]), 1);
    }
}

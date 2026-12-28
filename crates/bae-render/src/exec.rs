//! Executes a [`RenderGraph`] on the shared device: one command encoder per
//! frame, nodes in graph order, intermediates freed as soon as their last
//! consumer is encoded (their pooled textures are reused later in the frame).
//!
//! Composites batch consecutive plain solids into one instanced draw and keep
//! Normal / Add / Screen on fixed-function blending. For backdrop-reading
//! modes (Multiply, Overlay, preserve transparency, clamped Add) Apple's GPUs
//! read the pixel from tile memory, all in one pass. Others copy the layer's
//! destination bounds into a scratch texture before its pass, which ends only
//! before such a layer whose bounds overlap something drawn earlier in it:
//! layers that do not overlap share one pass and one round of copies.
//!
//! 3D layers draw with homographies (perspective-correct, clipped at the
//! camera's near plane) and motion-blurred layers with a list of sample
//! placements the shader averages per pixel (see `gpu/composite.wgsl`); both
//! stay one draw per layer.
//!
//! Mask nodes run their own passes (`gpu/mask.wgsl`, see [`crate::mask`]):
//! coverage accumulation, resolve + horizontal feather, vertical feather, and –
//! with several masks – one accumulator pass merging them with blend states.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use glam::{DAffine2, DVec2};

use crate::blend::BlendMode;
use crate::error::RenderError;
use crate::geom::IRect;
#[cfg(target_os = "macos")]
use crate::gpu::OneImage;
use crate::gpu::{BlendKind, DrawData, Pipelines, SampleData, Variant, flags};
use crate::graph::{CompositeNode, LayerOp, Node, NodeId, NodeKind, OpInput, RenderGraph};
use rustc_hash::FxHashMap;

pub(crate) mod adjust;
mod area;
#[cfg(test)]
mod backdrop_tests;
pub(crate) mod dof;
#[cfg(test)]
mod dof_tests;
pub(crate) mod env;
mod masks;
pub(crate) mod mesh;
mod mips;
#[cfg(test)]
mod pass_through_tests;
mod pose;
mod shadow;
pub(crate) mod shadowmap;
mod steps;
pub(crate) use steps::squeeze;
pub(crate) mod studio;
pub(crate) mod submitter;
use submitter::Submitter;

use crate::pool::TexturePool;
use crate::source::{EncodeContext, GpuImage, ImageAllocator, ImageAlpha};

/// A composite's shadow atlas and where each image caster sits in it.
type ShadowAtlas = (GpuImage, FxHashMap<NodeId, [u32; 2]>);

/// Per-renderer buffers of draw records and motion-blur samples (grown on
/// demand, reused across frames) and their bind group.
#[derive(Default)]
pub(crate) struct DrawBuffer {
    buffer: Option<DrawBuffers>,
    /// The depth-of-field passes' uniforms (one slot per pass), and its bytes.
    dof: Option<(wgpu::Buffer, u64)>,
}

#[derive(Clone)]
struct DrawBuffers {
    draws: wgpu::Buffer,
    samples: wgpu::Buffer,
    lighting: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Bytes of each buffer.
    capacity: [u64; 3],
}

/// A buffer for records that are written while parts of the frame are being
/// submitted ([`submitter`]), full of zeros: what nobody wrote before the first
/// submission wgpu would fill with zeros then, over records another thread
/// writes at that moment (layers were missing in a renderer's first frame).
fn filled(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    buffer.unmap();
    buffer
}

impl DrawBuffers {
    /// Bytes of so many draws, samples and lighting records.
    fn sizes([draws, samples, lighting]: [usize; 3]) -> [u64; 3] {
        [
            draws * std::mem::size_of::<DrawData>(),
            samples * std::mem::size_of::<SampleData>(),
            lighting * 16,
        ]
        .map(|v| v as u64)
    }

    /// Buffers of at least `sizes` bytes.
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, sizes: [u64; 3]) -> Self {
        let create = |label, size| filled(device, label, size, wgpu::BufferUsages::STORAGE);
        let capacity = sizes.map(u64::next_power_of_two);
        let draws = create("bae-render.draws", capacity[0]);
        let samples = create("bae-render.samples", capacity[1]);
        let lighting = create("bae-render.lighting", capacity[2]);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.draws"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: draws.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: samples.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: lighting.as_entire_binding(),
                },
            ],
        });
        Self {
            draws,
            samples,
            lighting,
            group,
            capacity,
        }
    }
}

/// A frame needs more of its records than were counted for it: larger buffers
/// take the place of the full ones, and the frame is drawn as ever. Someone
/// forgot to count something, which a test must not hide.
fn uncounted(what: &'static str, needed: u64, capacity: u64) {
    if crate::testing::few_records() {
        return crate::testing::note_without_room(what);
    }
    tracing::warn!("{what}: {needed} bytes, only {capacity} were counted; more are made");
    debug_assert!(
        false,
        "{what}: {needed} bytes, only {capacity} were counted"
    );
}

impl DrawBuffer {
    fn ensure(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        draws: u64,
        samples: u64,
        lighting: u64,
    ) {
        let mut needed = [
            draws.max(64) * std::mem::size_of::<DrawData>() as u64,
            samples.max(16) * std::mem::size_of::<SampleData>() as u64,
            lighting.max(16) * 16,
        ];
        if crate::testing::few_records() {
            needed = DrawBuffers::sizes([1; 3]);
        }
        if self
            .buffer
            .as_ref()
            .is_some_and(|b| b.capacity.iter().zip(&needed).all(|(c, n)| c >= n))
        {
            return;
        }
        self.buffer = Some(DrawBuffers::new(device, layout, needed));
    }

    /// Grows the depth-of-field uniform buffer to at least `bytes`.
    fn ensure_dof(&mut self, device: &wgpu::Device, bytes: u64) {
        let needed = match crate::testing::few_records() {
            true => 256,
            false => bytes.max(1024),
        };
        if self.dof.as_ref().is_some_and(|(_, c)| *c >= needed) {
            return;
        }
        self.dof = Some(dof::buffer(device, needed));
    }
}

/// A storage buffer grown on demand and reused across frames.
#[derive(Default)]
struct GrowBuffer {
    buffer: Option<(wgpu::Buffer, u64)>,
}

impl GrowBuffer {
    fn ensure(&mut self, device: &wgpu::Device, label: &'static str, bytes: u64) -> &wgpu::Buffer {
        let needed = bytes.max(256);
        if self.buffer.as_ref().is_none_or(|(_, cap)| *cap < needed) {
            let capacity = needed.next_power_of_two();
            let buffer = filled(device, label, capacity, wgpu::BufferUsages::STORAGE);
            self.buffer = Some((buffer, capacity));
        }
        &self.buffer.as_ref().expect("ensured").0
    }
}

/// Per-renderer buffers of mask edges and mask pass records, and the
/// feathered mask pages of the frame before.
#[derive(Default)]
pub(crate) struct MaskBuffers {
    /// Edges and pass records of each batch of masks: one, or one for each
    /// part of a frame with many.
    records: Vec<[GrowBuffer; 2]>,
    /// Batches drawn of the current frame.
    batches: usize,
    /// Kept for the next frame: a raster with the same inputs in the same
    /// place is not drawn again.
    kept: Option<masks::Kept>,
    /// Mask rasters the last frame drew.
    pub drawn: usize,
    /// Mask rasters the last frame reused from the frame before.
    pub reused: usize,
    /// Bytes the GPU memory budget lacked to keep the last frame's pages
    /// (the renderer makes room in its frame cache for the next frame).
    pub short: u64,
}

impl MaskBuffers {
    /// A new frame. `stay`: [`masks::stay`]; else nothing is kept from it.
    fn begin(&mut self, stay: bool) {
        self.records.truncate(self.batches.max(1));
        (self.batches, self.drawn, self.reused) = (0, 0, 0);
        if !stay {
            self.kept = None;
        }
    }

    /// Gives the kept pages back to the pool and the GPU memory budget (the
    /// renders stopped, or memory is short).
    pub fn release(&mut self) {
        self.kept = None;
    }

    /// Bytes of mask pages kept for the next frame.
    pub fn kept_bytes(&self) -> u64 {
        self.kept.as_ref().map_or(0, masks::Kept::bytes)
    }
}

/// What executing a graph produced.
pub(crate) struct Executed {
    pub image: GpuImage,
    pub draw_calls: usize,
    pub passes: usize,
    /// Something was still warming up and is missing from the image.
    pub incomplete: bool,
    /// An effect goes on when the frame is rendered again
    /// ([`RenderError::Unfinished`]).
    pub unfinished: bool,
    /// CPU time encoding each node (by node index), when timed.
    pub node_times: Vec<std::time::Duration>,
    /// The frame converted into the requested RGBA8 target (when asked for),
    /// recorded in the frame's own submission.
    pub output: Option<crate::OutputTarget>,
    /// The probed effect's input histogram, submitted with the frame (map it).
    pub histogram: Option<wgpu::Buffer>,
    /// Content keys of the composites the layer cache did not keep because an
    /// effect could overwrite them ([`crate::layer_cache::LayerLookup`]).
    pub overwritable: Vec<u64>,
}

struct PoolAllocator<'a> {
    pool: &'a mut TexturePool,
    device: &'a wgpu::Device,
    /// For an effect: only what there is room for ([`TexturePool::room`]).
    effect: bool,
}

impl PoolAllocator<'_> {
    fn room(
        &self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<(), RenderError> {
        match self.effect {
            true => self.pool.room(format, rect, pixel_scale),
            false => Ok(()),
        }
    }
}

impl ImageAllocator for PoolAllocator<'_> {
    fn allocate(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.room(rect, pixel_scale, format)?;
        self.pool
            .acquire_written(self.device, format, rect, pixel_scale)
    }

    fn allocate_drawn(
        &mut self,
        rect: IRect,
        pixel_scale: f64,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        self.room(rect, pixel_scale, format)?;
        self.pool
            .acquire_target(self.device, format, rect, pixel_scale)
    }
}

/// Share whole-surface effect outputs between ROI requests in the renderer's
/// existing byte-limited frame cache. Entries are published after submission.
pub(crate) struct TileCache<'a> {
    pub whole_surfaces: bool,
    pub frames: &'a mut crate::cache::FrameCache<GpuImage>,
    pub request: u64,
    pub comp: &'a crate::RenderComp,
}

/// Per-node timing of a frame (the Render Time column).
pub(crate) struct Timing<'a> {
    /// CPU time per node.
    pub cpu: bool,
    /// GPU timestamps per node, when the device supports them.
    pub gpu: Option<&'a mut crate::gpu_timer::GpuTimer>,
    /// Worker renders: leave the GPU to the UI every few milliseconds
    /// ([`submitter`]).
    pub paced: bool,
}

/// Executes `graph` and submits it (a large one in parts, [`submitter`]).
/// Returns the output node's image, with `output` its conversion into the
/// requested RGBA8 target recorded before the last submission (the viewer path:
/// no submission of its own), and, when `timed`, the CPU time of every node.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute(
    gpu: &Arc<GpuContext>,
    pipelines: &mut Pipelines,
    pool: &mut TexturePool,
    draw_buffer: &mut DrawBuffer,
    mask_buffers: &mut MaskBuffers,
    graph: &RenderGraph,
    format: wgpu::TextureFormat,
    mut tiles: Option<TileCache<'_>>,
    layers: Option<crate::layer_cache::LayerLookup<'_>>,
    shadow_maps: &mut shadowmap::ShadowMapCache,
    submitter: &mut Submitter,
    timing: Timing<'_>,
    output: Option<crate::renderer::DisplayOutput>,
    probe: Option<(usize, &crate::probe::Pipeline)>,
) -> Result<Executed, RenderError> {
    let timed = timing.cpu;
    let mut gpu_timer = timing.gpu;
    let paced = timing.paced;
    let mut surfaces: Vec<(crate::cache::FrameKey, u64, GpuImage)> = Vec::new();
    let mut surface_bytes = 0;
    let mut intermediates =
        crate::FrameCache::new(tiles.as_ref().map_or(0, |c| c.frames.stats().budget));
    let device = gpu.device();
    let total_draws: usize = graph
        .nodes
        .iter()
        .map(|n| match &n.kind {
            // Layer draws plus the shadow atlas copies: those of layers whose
            // map is not drawn this time, too.
            NodeKind::Composite(c) => c.ops.len() + shadow::casters(c, |_| true).len(),
            NodeKind::ShadowMap(map) => map.lighting.caster_images().count(),
            NodeKind::Fill(_) => 1,
            _ => 0,
        })
        .sum();
    let total_samples: usize = graph
        .nodes
        .iter()
        .map(|n| match &n.kind {
            NodeKind::Composite(c) => c
                .ops
                .iter()
                .filter_map(|op| op.motion.as_ref())
                .map(|m| m.len())
                .sum(),
            _ => 0,
        })
        .sum();
    let total_lighting: usize = graph
        .nodes
        .iter()
        .map(|n| match &n.kind {
            NodeKind::Composite(c) => c
                .ops
                .iter()
                .filter_map(|op| op.lighting.as_ref())
                .map(|l| l.record_len())
                .sum(),
            _ => 0,
        })
        .sum();
    draw_buffer.ensure(
        device,
        &pipelines.draws_layout,
        total_draws as u64,
        total_samples as u64,
        total_lighting as u64,
    );
    // At most three depth-of-field passes per node, one uniform slot each.
    let dof_slot = dof::slot_size(device);
    let dof_nodes = graph
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::DepthBlur(_)))
        .count() as u64;
    draw_buffer.ensure_dof(device, dof_nodes * 3 * dof_slot);
    let buffers = draw_buffer.buffer.clone().expect("ensured");
    let (dof_buffer, dof_capacity) = draw_buffer.dof.clone().expect("ensured");
    let blendable = format != wgpu::TextureFormat::Rgba32Float
        || gpu.features().contains(wgpu::Features::FLOAT32_BLENDABLE);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("bae-render.frame"),
    });
    let mut needed = needed_nodes(graph, &pipelines.mesh(), pipelines.owner);
    // Layers (and whole composites) drawn before: neither they nor what only
    // they read are drawn again.
    let mut hits = layers
        .as_ref()
        .map(|l| l.find(graph, &mut needed))
        .unwrap_or_default();
    // What this frame draws for the layered cache, kept until it is
    // submitted (at most what the cache can hold).
    let mut fresh: std::collections::VecDeque<(u64, GpuImage)> = Default::default();
    let mut fresh_bytes = 0;
    let fresh_capacity = layers.as_ref().map_or(0, |l| l.cache.capacity());
    // Footage of several layers decodes in parallel while the first is drawn.
    for (node, _) in graph.nodes.iter().zip(&needed).filter(|(_, n)| **n) {
        if let NodeKind::Source(src) = &node.kind {
            src.source.prefetch(&src.request);
        }
    }
    // Work the sources share (vector rasters drawn in one pass), before the
    // first of them renders.
    let mut batches = crate::source::FrameBatches::new(gpu.clone());
    batch_sources(graph, &needed, &mut batches);
    // Last: what is drawn comes first.
    for id in graph.ready.iter().filter(|id| !needed[id.index()]) {
        if let NodeKind::Source(src) = &graph.nodes[id.index()].kind {
            src.source.keep_ready(&mut batches, &src.request);
        }
    }
    batches.flush(pool);
    // Composites an effect may overwrite (`writable_effect_layer`): drawn now
    // into a texture of their own, read by nothing but one effect (as a layer
    // it looks at), no cache keeping them. `overwritable` are their content
    // keys the layer cache would have kept.
    let candidates = overwrite_candidates(graph);
    let onto_reader = onto_readers(graph);
    let passes_on = passed_on(graph, &candidates);
    let writable_inputs = crate::testing::writable_inputs_allowed();
    let mut own = vec![false; graph.nodes.len()];
    let mut overwritable = Vec::new();
    let mut outputs: Vec<Option<GpuImage>> = vec![None; graph.nodes.len()];
    let mut ctx = ExecCtx {
        gpu,
        pipelines,
        buffers,
        next_draw: 0,
        next_sample: 0,
        next_lighting: 0,
        pending: Pending::default(),
        dof_records: dof::Records::new(dof_buffer, dof_capacity, dof_slot),
        dof_batch: dof::Batch::default(),
        dof_waiting: vec![false; graph.nodes.len()],
        dof_compute: dof::batches(device, format),
        depth: graph.depth,
        blend_gamma: graph.blend_gamma.unwrap_or(0.0),
        format,
        blendable,
        draw_calls: 0,
        passes: 0,
        pyramids: 0,
        mask_outs: vec![None; graph.nodes.len()],
        incomplete: false,
        mesh_depths: Default::default(),
        skipped_maps: Default::default(),
    };
    // Every mask of the frame at once, in shared atlases (they have no inputs),
    // or each part's with that part.
    let masks_stay = masks::stay(graph, &needed);
    mask_buffers.begin(masks_stay);
    let pooled = pool.stats();
    let page = steps::mask_page(gpu, pooled.bytes - pooled.bytes_in_use);
    if masks_stay {
        let all = (0..graph.nodes.len()).filter(|&i| needed[i]);
        masks::encode(
            &mut ctx,
            &mut encoder,
            pool,
            mask_buffers,
            graph,
            all,
            page,
            true,
        )?;
        if mask_buffers.batches == 0 {
            mask_buffers.kept = None;
        }
    }

    let mut incomplete = false;
    let mut unfinished = false;
    // Per node: its image is not what it will be when the frame is complete.
    let mut late = vec![graph.incomplete || ctx.incomplete; graph.nodes.len()];
    let mut histogram = None;
    let mut node_times = vec![std::time::Duration::ZERO; if timed { graph.nodes.len() } else { 0 }];
    let drawn: Vec<bool> = (needed.iter().enumerate())
        .map(|(i, needed)| *needed && hits.get(i).is_none_or(Option::is_none))
        .collect();
    let mut uses = steps::uses(graph, &drawn);
    // Only a worker's frames and an export's may wait for the GPU: others are
    // drawn on the UI thread.
    let may_wait = paced || pool.is_output();
    let shared = steps::shared_memory(gpu);
    let spare = pool.spare(steps::gpu_limit(), may_wait, shared);
    let budget = steps::budget(gpu, spare, pooled.bytes - pooled.bytes_in_use);
    let plan = steps::plan(
        graph,
        &needed,
        &drawn,
        format,
        budget,
        (!masks_stay).then_some(page),
        &|c, op| ctx.needs_backdrop(c, &c.ops[op]),
    );
    let steps = &plan.steps;
    // Besides what is in use already: caches, vectors, masks that stay.
    let most = (plan.parts).then(|| {
        let (now, frame) = (pool.stats(), plan.most.max(plan.budget));
        let need = now.bytes_in_use + frame;
        need + match shared.filter(|_| pool.is_output()) {
            Some(all) => steps::spare_now(spare, all, now.bytes, need),
            None => spare,
        }
    });
    pool.set_most(None);
    pool.take_dropped();
    let mut dropped = 0;
    // Views of images drawn with, which no other frame gets.
    let mut once = Vec::new();
    crate::testing::note_frame_plan(crate::testing::FramePlan {
        steps: steps.len(),
        parts: steps.iter().filter(|s| !s.last).count(),
        expected: plan.most,
    });
    // Composites some layers of which are drawn, and whether anything of them
    // was; the content keys of what is already given back.
    let mut begun: FxHashMap<usize, (GpuImage, bool)> = FxHashMap::default();
    let mut content = vec![None; graph.nodes.len()];
    // Layers missing in what the nodes drew ([`GpuImage::missing`]).
    let mut missing: FxHashMap<usize, Arc<[bae_model::PrimPath]>> = FxHashMap::default();
    let gpu_timed = gpu_timer
        .as_deref_mut()
        .is_some_and(|t| t.begin(steps.len()));
    let parts = part_readers(graph);
    let effect_parts = effect_part_readers(graph);
    let readers = readers(graph, &parts, &effect_parts);
    let (mut recorded, mut in_parts) = (0, false);
    for (position, step) in steps.iter().enumerate() {
        let index = step.node;
        let node = &graph.nodes[index];
        let started = timed.then(std::time::Instant::now);
        if gpu_timed && let Some(t) = gpu_timer.as_deref() {
            t.write(&mut encoder, position);
        }
        // What the caches get stays besides.
        if let Some(most) = most {
            pool.set_most(Some(
                most + fresh_bytes + surface_bytes + intermediates.stats().bytes,
            ));
        }
        // Whether anything before this node was incomplete.
        let earlier = std::mem::take(&mut incomplete) | std::mem::take(&mut ctx.incomplete);
        node.kind
            .for_each_input(|id| late[index] |= late[id.index()]);
        // Depth of field waiting for its batch: encoded before its readers.
        if !ctx.dof_batch.is_empty() {
            let mut reads = false;
            steps::for_each_read(graph, step, |id| reads |= ctx.dof_waiting[id.index()]);
            if reads {
                ctx.flush_dof(&mut encoder, format);
            }
        }
        let mut surface_key = tiles.as_ref().and_then(|cache| match &node.kind {
            NodeKind::Effect(fx) if cache.whole_surfaces && fx.effect.full_surface() => {
                Some(crate::cache::FrameKey {
                    comp: fx.instance.path.clone(),
                    time: fx.frame.comp_time,
                    request: cache.request,
                })
            }
            _ => None,
        });
        let hit = hits.get_mut(index).and_then(Option::take);
        let from_layers = hit.is_some();
        let cached = hit.or_else(|| {
            surface_key.as_ref().and_then(|key| {
                let frames = &mut tiles.as_mut()?.frames;
                (frames.content_hash(key) == Some(node.key))
                    .then(|| frames.get(key).cloned())
                    .flatten()
            })
        });
        // A part's masks, one after the other in its steps, are drawn together.
        if matches!(node.kind, NodeKind::Mask(_)) && ctx.mask_outs[index].is_none() {
            let nodes = steps[position..].iter().map(|step| step.node);
            let masks = nodes.take_while(|&n| matches!(graph.nodes[n].kind, NodeKind::Mask(_)));
            masks::encode(
                &mut ctx,
                &mut encoder,
                pool,
                mask_buffers,
                graph,
                masks,
                page,
                false,
            )?;
        }
        // Effects and sources run code outside the executor that may submit
        // the frame's encoder (an effect flushing its work to read it back):
        // what is recorded so far needs its records uploaded first.
        if cached.is_none() && matches!(node.kind, NodeKind::Effect(_) | NodeKind::Source(_)) {
            ctx.flush_writes();
        }
        // A composite drawn into a new texture of its own (not one handed on),
        // or an effect's output in the texture of an input it was given to
        // overwrite.
        let mut fresh_composite = false;
        let mut effect_owned = false;
        // Only what was complete is kept.
        late[index] &= cached.is_none();
        let image = match (&node.kind, cached) {
            (_, Some(image)) => {
                surface_key = None;
                image
            }
            (NodeKind::Composite(c), None) => match ctx
                .pass_through(node, c, &outputs)
                // (Not a picture as it is kept to those who cannot read one.)
                .filter(|i| i.kept.is_none() || readers[index] != crate::source::Reader::Any)
            {
                Some(image) => image,
                None => {
                    let px = node_pixels(node);
                    let ops = &c.ops[step.ops.clone()];
                    let before = begun.remove(&index);
                    // Drawn onto the image its first op only copies, when
                    // that image is this composite's to overwrite.
                    let onto = match c.ops.first().map(|op| &op.input) {
                        Some(&OpInput::Image(id))
                            if step.first
                                && own[id.index()]
                                && onto_reader[id.index()] == Some(index) =>
                        {
                            outputs[id.index()].clone()
                        }
                        _ => None,
                    };
                    let (target, below, ops) = match (before, onto) {
                        (Some((target, true)), _) => (target, Below::Layers, ops),
                        (Some((target, false)), _) => (target, Below::Nothing, ops),
                        (None, Some(mut image)) => {
                            image.content_key = None;
                            crate::testing::count_drawn_onto();
                            (image, Below::Layers, &ops[1..])
                        }
                        (None, None) => (
                            pool.acquire_target(device, format, px, node.pixel_scale)?,
                            Below::Unset,
                            ops,
                        ),
                    };
                    let scratch_needed = ops.iter().any(|op| ctx.needs_backdrop(c, op));
                    let scratch = if scratch_needed {
                        Some(pool.acquire_target(device, format, px, node.pixel_scale)?)
                    } else {
                        None
                    };
                    // Image layers casting shadows here, copied into one atlas.
                    let casters = shadow::casters(c, |map| ctx.skipped_maps.contains(&map));
                    let atlas = if casters.is_empty() {
                        None
                    } else {
                        let (slots, size) = shadow::layout(&casters, &outputs);
                        let atlas =
                            pool.acquire_target(device, format, shadow::atlas_rect(size), 1.0)?;
                        ctx.blit_atlas(&mut encoder, &atlas, &slots, &outputs);
                        Some((atlas, slots))
                    };
                    let any = ctx.composite(
                        &mut encoder,
                        node,
                        c,
                        ops,
                        &target,
                        scratch.as_ref(),
                        &outputs,
                        atlas.as_ref(),
                        below,
                    )?;
                    if !step.last {
                        begun.insert(index, (target.clone(), any));
                    }
                    fresh_composite = true;
                    target
                }
            },
            (NodeKind::Fill(fill), None) => {
                let target =
                    pool.acquire_target(device, format, node_pixels(node), node.pixel_scale)?;
                ctx.fill(&mut encoder, node, fill.color, &fill.rect, &target)?;
                target
            }
            (NodeKind::Source(src), None) => {
                let mut alloc = PoolAllocator {
                    pool,
                    device,
                    effect: false,
                };
                let mut ectx = EncodeContext {
                    gpu,
                    encoder: &mut encoder,
                    format,
                    allocator: &mut alloc,
                    effect_inputs: &[],
                    writable_inputs: &[],
                    intermediates: None,
                    effect_masks: &[],
                    compute: None,
                    before: Some(&*submitter),
                    late: late[index],
                    reader: readers[index],
                };
                // A file drawn as colour bars names this layer.
                let _layer = crate::footage::drawing_layer(&src.layer);
                match src.source.render(&mut ectx, &src.request) {
                    Ok(image) => image,
                    // Not ready yet: nothing this frame (drawn again later).
                    Err(e) if e.is_warming_up() => {
                        incomplete = true;
                        let empty = pool.acquire(device, format, IRect::from_size(1, 1), 1.0)?;
                        clear(&mut encoder, &empty.view);
                        empty
                    }
                    // Not in the picture: said of the layer, not passed over.
                    Err(RenderError::TooManyShapes) => {
                        let content = src.source.content_hash(src.request.time);
                        crate::source::too_many_shapes(&src.layer, content);
                        let mut empty =
                            pool.acquire(device, format, IRect::from_size(1, 1), 1.0)?;
                        clear(&mut encoder, &empty.view);
                        empty.missing = Some([src.layer.clone()].into());
                        empty
                    }
                    Err(e) => return Err(e),
                }
            }
            (NodeKind::Effect(fx), None) => {
                let mut input = outputs[fx.input.index()]
                    .clone()
                    .ok_or_else(|| RenderError::Other("effect input missing".into()))?;
                // A picture as it is kept.
                #[cfg(feature = "media")]
                if input.kept.is_some() {
                    let mut alloc = PoolAllocator {
                        pool,
                        device,
                        effect: false,
                    };
                    let mut ectx = EncodeContext {
                        gpu,
                        encoder: &mut encoder,
                        format,
                        allocator: &mut alloc,
                        effect_inputs: &[],
                        writable_inputs: &[],
                        intermediates: None,
                        effect_masks: &[],
                        compute: None,
                        before: Some(&*submitter),
                        late: late[index],
                        reader: crate::source::Reader::Any,
                    };
                    let passes = crate::gpu::Shared::get(gpu).input_color.clone();
                    let content = input.content_key;
                    input = passes.unpack(&mut ectx, &input, None, None)?;
                    input.content_key = content;
                }
                let probed = probe.is_some_and(|(node, _)| node == index);
                // A moving vector layer's raster where it sits in the frame's
                // atlas: an effect that premultiplies its input reads it
                // there; any other gets a copy of its own.
                if input.is_part()
                    && (probed
                        || input.alpha == crate::source::ImageAlpha::Premultiplied
                        || !fx
                            .effect
                            .premultiplies_input(&effect_params(fx, graph), &input))
                {
                    input = whole(&mut encoder, pool, device, &input)?;
                }
                // Effect Controls asked for this effect's input histogram.
                if let Some((node, pass)) = probe
                    && node == index
                {
                    histogram = Some(pass.encode(device, &mut encoder, &input));
                }
                let mut writable = Vec::with_capacity(fx.layers.len());
                let effect_inputs: Vec<_> = fx
                    .layers
                    .iter()
                    .filter_map(|(dep, id)| {
                        let image = outputs[id.index()].clone()?;
                        writable.push(own[id.index()]);
                        Some((dep.clone(), image))
                    })
                    .collect();
                let effect_masks: Vec<_> = fx
                    .masks
                    .iter()
                    .filter_map(|(m, id)| Some((m.clone(), outputs[id.index()].clone()?)))
                    .collect();
                let mut params = effect_params(fx, graph);
                let before = fx.before().and_then(|id| outputs[id.index()].clone());
                params.part = fx.part.map(|part| crate::effect::EffectPart {
                    index: part.index,
                    last: part.last,
                    before: before.as_ref(),
                });
                let mut alloc = PoolAllocator {
                    pool,
                    device,
                    effect: true,
                };
                let image_cache = tiles
                    .as_mut()
                    .filter(|c| {
                        c.frames.stats().budget > 0
                            && !graph.incomplete
                            && !earlier
                            && !ctx.incomplete
                    })
                    .map(|c| crate::cache::IntermediateImages {
                        submitted: c.frames,
                        pending: &mut intermediates,
                        request: c.request,
                    });
                let mut ectx = EncodeContext {
                    gpu,
                    encoder: &mut encoder,
                    format,
                    allocator: &mut alloc,
                    effect_inputs: &effect_inputs,
                    writable_inputs: &writable,
                    intermediates: image_cache,
                    effect_masks: &effect_masks,
                    compute: None,
                    before: Some(&*submitter),
                    late: late[index],
                    reader: crate::source::Reader::Any,
                };
                let mut image = match fx.effect.render(&mut ectx, &params, &input, node.rect) {
                    Ok(image) => {
                        crate::effect::drew(&params.effect.path);
                        image
                    }
                    // Pipeline not compiled yet: the layer without this effect
                    // this frame (drawn again when it is ready).
                    Err(e) if e.is_warming_up() => {
                        incomplete = true;
                        unfinished |= matches!(e, RenderError::Unfinished(_));
                        input
                    }
                    Err(RenderError::Pipeline(why)) => {
                        let name = &fx.effect.def().name;
                        crate::effect::no_pipeline(&params.effect.path, name, &why);
                        input
                    }
                    // Settings it cannot draw, as a colour profile BAE does not have: that
                    // is no reason for an export to end.
                    Err(RenderError::Other(why)) => {
                        crate::effect::effect_failed(&fx.effect.def().name, &why);
                        input
                    }
                    // Nor is a picture larger than there is room for.
                    Err(e @ (RenderError::TooLarge { .. } | RenderError::TooMuch { .. })) => {
                        crate::effect::effect_failed(&fx.effect.def().name, &e.to_string());
                        input
                    }
                    Err(e) => return Err(e),
                };
                // An input it may overwrite can come back changed: what it
                // holds is not that input's content any more.
                if writable.contains(&true) {
                    image.content_key = None;
                    effect_owned = effect_inputs
                        .iter()
                        .zip(&writable)
                        .any(|((_, input), w)| *w && input.texture == image.texture);
                }
                // Handed back unchanged: the copy it would have had before,
                // so what reads it samples the same texture as ever.
                if image.is_part() {
                    whole(&mut encoder, pool, device, &image)?
                } else {
                    image
                }
            }
            (NodeKind::Mix(mix), None) => {
                let input = |id: crate::graph::NodeId| {
                    outputs[id.index()]
                        .clone()
                        .ok_or_else(|| RenderError::Other("mix input missing".into()))
                };
                use crate::graph::MixCoverage;
                let (cover, weight) = match mix.coverage {
                    MixCoverage::Alpha(id) => (id, None),
                    MixCoverage::Weight(w) => (mix.base, Some(w)),
                };
                let alpha = mix.alpha.map(input).transpose()?;
                let images = [input(mix.base)?, input(mix.over)?, input(cover)?];
                let target =
                    pool.acquire_target(device, format, node_pixels(node), node.pixel_scale)?;
                let mix = ctx.pipelines.mix();
                adjust::encode(
                    &mut mix.lock(),
                    device,
                    weight,
                    &mut encoder,
                    format,
                    &target,
                    ([&images[0], &images[1], &images[2]], alpha.as_ref()),
                );
                ctx.passes += 1;
                target
            }
            (NodeKind::Mesh(mesh), None) => {
                let px = node_pixels(node);
                let target = pool.acquire_target(device, format, px, node.pixel_scale)?;
                // Only planes that pass behind a model read its depth.
                let read = |op: &LayerOp| op.occlusion.is_some_and(|o| o.mesh.index() == index);
                let depth_out = (mesh::samples(mesh, format) == 1
                    || graph.nodes.iter().any(
                        |n| matches!(&n.kind, NodeKind::Composite(c) if c.ops.iter().any(read)),
                    ))
                .then(|| pool.acquire_beside(device, mesh::DEPTH_OUT, &target))
                .transpose()?;
                let environments: Vec<_> = mesh
                    .models
                    .iter()
                    .map(|m| {
                        m.environment.as_ref().map(|e| {
                            (
                                graph.nodes[e.input.index()].key,
                                outputs[e.input.index()].clone(),
                            )
                        })
                    })
                    .collect();
                let planes: Vec<_> = mesh
                    .planes
                    .iter()
                    .map(|p| match p.image {
                        Some(id) => (graph.nodes[id.index()].key, outputs[id.index()].clone()),
                        None => (0, None),
                    })
                    .collect();
                let pipelines = ctx.pipelines.mesh();
                ctx.draw_calls += mesh::encode(
                    &mut pipelines.lock(),
                    device,
                    gpu.queue(),
                    &mut encoder,
                    ctx.pipelines.owner,
                    format,
                    mesh,
                    &environments,
                    &planes,
                    &target,
                    depth_out.as_ref(),
                );
                // Made ready to be read right away. Left to the pass that reads it, that
                // pass now and then found nothing in a tile of it on an NVIDIA card
                // (D3D12, single samples), and the plane behind covered the model there.
                if let Some(depth) = &depth_out {
                    encoder.transition_resources(
                        std::iter::empty(),
                        std::iter::once(wgpu::wgt::TextureTransition {
                            texture: &depth.texture,
                            selector: None,
                            state: wgpu::wgt::TextureUses::RESOURCE,
                        }),
                    );
                }
                ctx.mesh_depths.extend(depth_out.map(|d| (index, d)));
                ctx.passes += 1;
                target
            }
            (NodeKind::Sky(sky), None) => {
                let e = &sky.environment;
                let input = outputs[e.input.index()].clone();
                let target =
                    pool.acquire_target(device, format, node_pixels(node), node.pixel_scale)?;
                let pipelines = ctx.pipelines.mesh();
                mesh::encode_sky(
                    &mut pipelines.lock(),
                    device,
                    &mut encoder,
                    ctx.pipelines.owner,
                    format,
                    sky,
                    graph.nodes[e.input.index()].key,
                    input.as_ref(),
                    &target,
                );
                ctx.passes += 1;
                target
            }
            (NodeKind::ShadowMap(map), None) => match shadow_maps.get(node.key) {
                Some(image) => image,
                // A new map (the layer, its lights or casters changed) on a
                // layer covering fewer output pixels than a map slot has
                // texels: this frame tests the casters per pixel, and the map
                // is drawn once the same key comes again (animated shadows
                // pay for maps only where they are cheaper, such as at 4K).
                // (Model casters exist only in maps.)
                None if map.lighting.models.is_empty()
                    && !shadow_maps.stable(&map.layer, node.key)
                    && map.screen_texels <= {
                        let (_, [w, h]) = map.lighting.shadow_map_size();
                        u64::from(w) * u64::from(h)
                    } =>
                {
                    ctx.skipped_maps.insert(NodeId(index as u32));
                    pool.acquire_texels(
                        device,
                        shadowmap::FORMAT,
                        IRect::from_size(1, 1),
                        1.0,
                        [1, 1],
                    )?
                }
                None => {
                    let l = &map.lighting;
                    // Slots whose light did not change come from the cache.
                    let reuse: Vec<Option<(GpuImage, u32)>> =
                        map.slot_keys.iter().map(|k| shadow_maps.slot(*k)).collect();
                    let draw: Vec<bool> = reuse.iter().map(Option::is_none).collect();
                    let casters: Vec<NodeId> = l.caster_images().collect();
                    let atlas = if casters.is_empty() || !draw.contains(&true) {
                        None
                    } else {
                        let (slots, size) = shadow::layout(&casters, &outputs);
                        let atlas =
                            pool.acquire_target(device, format, shadow::atlas_rect(size), 1.0)?;
                        ctx.blit_atlas(&mut encoder, &atlas, &slots, &outputs);
                        Some((atlas, slots))
                    };
                    let uv = |id: NodeId| {
                        let (image, slots) = atlas.as_ref()?;
                        let img = outputs[id.index()].as_ref()?;
                        Some(shadow::uv_map(img, *slots.get(&id)?, image.texture_size()))
                    };
                    // Packed in layer pixels; the hardest edge a layer pixel or
                    // a map texel wide (the map does not depend on the camera).
                    let mut record = Vec::new();
                    l.pack(&glam::DAffine2::IDENTITY, 1.0, &uv, false, &mut record);
                    let (k, [w, h]) = l.shadow_map_size();
                    let edge = k.max(1.0) * l.matrix.x_axis.truncate().length();
                    record[4][3] = -(edge as f32);
                    let slots = l.shadow_slots();
                    let mut lights = [0u32; 8];
                    for (slot, &li) in slots.iter().enumerate() {
                        lights[slot] = li as u32;
                    }
                    let n = slots.len() as u32;
                    let layout = shadowmap::MapLayout {
                        rect: [l.rect.x0, l.rect.y0, l.rect.x1, l.rect.y1].map(|v| v as f32),
                        slot: [w, h],
                        lights,
                        count: n,
                    };
                    let target = pool.acquire_texels(
                        device,
                        shadowmap::FORMAT,
                        IRect::new(0, 0, (w * n) as i32, h as i32),
                        1.0,
                        [w * n, h],
                    )?;
                    let pipeline = ctx.pipelines.shadow_map();
                    shadowmap::encode(
                        &mut pipeline.lock(),
                        device,
                        gpu.queue(),
                        &mut encoder,
                        &target,
                        &layout,
                        &record,
                        atlas.as_ref().map(|(a, _)| &a.view),
                        &draw,
                    );
                    ctx.passes += 1;
                    if !l.models.is_empty() {
                        let drawn: Vec<(u32, usize)> = slots
                            .iter()
                            .enumerate()
                            .filter(|(slot, _)| draw[*slot])
                            .map(|(slot, &li)| (slot as u32, li))
                            .collect();
                        let mesh = ctx.pipelines.mesh();
                        ctx.draw_calls += mesh::encode_shadows(
                            &mut mesh.lock(),
                            device,
                            gpu.queue(),
                            &mut encoder,
                            ctx.pipelines.owner,
                            l,
                            &drawn,
                            [w, h],
                            &target,
                        );
                        ctx.passes += 1;
                    }
                    for (slot, cached) in reuse.iter().enumerate() {
                        let Some((from, from_slot)) = cached else {
                            continue;
                        };
                        let at = |texture, slot: u32| wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: slot * w,
                                y: 0,
                                z: 0,
                            },
                            aspect: wgpu::TextureAspect::All,
                        };
                        encoder.copy_texture_to_texture(
                            at(&from.texture, *from_slot),
                            at(&target.texture, slot as u32),
                            wgpu::Extent3d {
                                width: w,
                                height: h,
                                depth_or_array_layers: 1,
                            },
                        );
                    }
                    shadow_maps.insert(node.key, target.clone(), &map.slot_keys);
                    target
                }
            },
            (NodeKind::DepthBlur(blur), None) => {
                let input = outputs[blur.input.index()]
                    .clone()
                    .ok_or_else(|| RenderError::Other("depth of field input missing".into()))?;
                let target = pool.acquire(device, format, node_pixels(node), node.pixel_scale)?;
                if ctx.dof_compute {
                    ctx.dof_batch
                        .push(device, pool, format, blur, input, target.clone())?;
                    ctx.dof_waiting[index] = true;
                    target
                } else {
                    let dof = ctx.pipelines.dof();
                    ctx.passes += dof::encode(
                        &mut dof.lock(),
                        device,
                        dof::Uniforms {
                            device,
                            later: gpu.later_writes(),
                            records: &mut ctx.dof_records,
                        },
                        &mut encoder,
                        pool,
                        format,
                        blur,
                        &input,
                        &target,
                    )?;
                    target
                }
            }
            (NodeKind::Mask(_), None) => ctx.mask_outs[index]
                .as_ref()
                .map(|m| m.image.clone())
                .ok_or_else(|| RenderError::Other("mask not encoded".into()))?,
        };
        // Nothing but this node's output has its texture.
        let sole = matches!(node.kind, NodeKind::Effect(_)) && image.is_sole();
        // The rest of its layers come later.
        let image = if step.last { Some(image) } else { None };
        late[index] |= image.is_none() && (incomplete | ctx.incomplete);
        if let Some(mut image) = image {
            // A part of a shared texture (a raster of the frame's vector atlas)
            // is only drawn by composites; anything else, and the caches below
            // (which would keep the whole shared texture), gets an image of its own.
            // Read only by effects, it stays where it is: each effect node
            // copies it out unless its effect premultiplies its input first.
            if image.is_part()
                && (!parts[index] || surface_key.is_some())
                && (!effect_parts[index] || surface_key.is_some())
            {
                image = whole(&mut encoder, pool, device, &image)?;
            }
            if image.missing.is_some() || !missing.is_empty() {
                let mut all: Vec<_> = image.missing.iter().flat_map(|m| m.to_vec()).collect();
                node.kind.for_each_input(|id| {
                    all.extend(missing.get(&id.index()).iter().flat_map(|m| m.to_vec()));
                });
                all.sort_unstable();
                all.dedup();
                if !all.is_empty() {
                    let all: Arc<[_]> = all.into();
                    image.missing = Some(all.clone());
                    missing.insert(index, all);
                }
            }
            // Read by one effect as a layer it may overwrite, or as the first
            // op of one composite that then draws onto it.
            // Handed on by a composite that only copies it (a styled layer right
            // over another one's result): still its reader's to overwrite.
            let handed_on = match &node.kind {
                NodeKind::Composite(c) if !fresh_composite && drawn[index] => {
                    matches!(c.ops[..], [LayerOp { input: OpInput::Image(id), .. }] if own[id.index()])
                }
                _ => false,
            };
            let candidate = writable_inputs
                && !image.is_part()
                && index != graph.output.index()
                && ((candidates[index] && (fresh_composite || handed_on))
                    || ((sole || effect_owned)
                        && passes_on[index].is_some_and(|c| {
                            let reader = &graph.nodes[c];
                            matches!(&reader.kind, NodeKind::Composite(rc)
                            if ctx.copies_whole(reader, rc, &rc.ops[0], &image))
                        }))
                    || ((fresh_composite || effect_owned)
                        && onto_reader[index].is_some_and(|c| {
                            let reader = &graph.nodes[c];
                            matches!(&reader.kind, NodeKind::Composite(rc)
                            if ctx.copies_whole(reader, rc, &rc.ops[0], &image))
                        })));
            let mut kept = surface_key.is_some();
            if let Some(key) = surface_key {
                surfaces.push((key, node.key, image.clone()));
                surface_bytes += image.byte_size();
                // The cache would drop the oldest first anyway.
                let room = tiles.as_ref().map_or(0, |c| c.frames.stats().budget);
                while surface_bytes > room && !surfaces.is_empty() {
                    surface_bytes -= surfaces.remove(0).2.byte_size();
                }
            }
            if !from_layers
            && !image.is_part()
            // (A picture as it is kept, handed on: it is kept already.)
            && image.kept.is_none()
            && let Some(l) = &layers
            && let Some(key) = l.keys[index]
            && crate::layer_cache::keeps(&node.kind)
            && (l.keep_output || index != graph.output.index())
            && l.keeps(key)
            // What the effect reading it may overwrite is not kept unless the
            // frame before drew the same (an edit above it, not playback):
            // then it is kept and the effect copies it.
            // One the next frames read is, too.
            && !(candidate && !l.overwritten_before.contains(&key) && !l.again.contains(&key) && {
                overwritable.push(key);
                true
            }) {
                kept = true;
                fresh_bytes += image.byte_size();
                fresh.push_back((key, image.clone()));
                // The cache would drop the oldest first anyway.
                while fresh_bytes > fresh_capacity
                    && let Some((_, old)) = fresh.pop_front()
                {
                    fresh_bytes -= old.byte_size();
                }
                l.cache.make_room(fresh_bytes);
            }
            late[index] |= incomplete | ctx.incomplete;
            incomplete |= earlier;
            // One still to change has no identity.
            if (graph.traced || graph.time_dependent && intermediates.stats().budget > 0)
                && !late[index]
            {
                use std::hash::{Hash, Hasher};
                let mut identity = rustc_hash::FxHasher::default();
                node.key.hash(&mut identity);
                node.kind
                    .for_each_input(|id| content[id.index()].hash(&mut identity));
                image.content_key = Some(identity.finish());
            }
            own[index] = candidate && !kept;
            content[index] = image.content_key;
            outputs[index] = Some(image);
        } else {
            incomplete |= earlier;
        }
        // Enough for the GPU to start on while the rest is recorded.
        recorded += 1;
        let left = steps.len() - position - 1;
        let bytes = gpu.later_writes().waiting();
        let passes = gpu.later_writes().pushed();
        // Textures given up for others are there until nothing refers to them
        // and the GPU has drawn with them.
        let gone = pool.take_dropped();
        if gone > 0 {
            ctx.pipelines.forget_textures();
            dropped += gone;
        }
        dropped += std::mem::take(&mut ctx.pyramids);
        // A part of an effect is drawn before the next is recorded: what thousands of
        // them read would be there at the same time all the same.
        let part = matches!(&node.kind, NodeKind::Effect(fx) if fx.part.is_some_and(|p| !p.last));
        let wait = may_wait && (part || plan.parts && dropped > plan.budget && left > 0);
        if wait || part || submitter.enough(recorded, left, bytes, passes, paced) {
            let done = std::mem::replace(
                &mut encoder,
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae-render.frame"),
                }),
            );
            ctx.flush_writes();
            submitter.send(gpu, done, std::mem::take(&mut recorded), paced);
            in_parts = true;
        }
        if wait {
            ctx.pipelines.forget_views(&mut once);
            submitter.wait()?;
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(bae_gpu::GpuError::from)?;
            dropped = 0;
        }
        if let Some(started) = started {
            node_times[index] += started.elapsed();
        }
        // Free inputs whose last consumer this was.
        if !drawn[index] {
            continue;
        }
        steps::for_each_read(graph, step, |id| {
            let u = &mut uses[id.index()];
            *u = u.saturating_sub(1);
            if *u == 0 {
                let image = outputs[id.index()].take();
                once.extend(image.filter(|i| i.once).map(|i| i.view));
                // The GPU has it until it has drawn with it.
                dropped += plan.loose[id.index()];
                ctx.mask_outs[id.index()] = None;
                ctx.mesh_depths.remove(&id.index());
            }
        });
    }
    if !ctx.dof_batch.is_empty() {
        ctx.flush_dof(&mut encoder, format);
    }
    let draw_calls = ctx.draw_calls;
    let passes = ctx.passes;
    let incomplete = incomplete || ctx.incomplete;
    if gpu_timed && let Some(t) = gpu_timer.as_deref_mut() {
        t.write(&mut encoder, steps.len());
        let owners: Vec<_> = (steps.iter())
            .map(|step| graph.owners[step.node].clone())
            .collect();
        t.finish(&mut encoder, steps.len() + 1, &owners);
    }
    let image = outputs[graph.output.index()]
        .take()
        .ok_or_else(|| RenderError::Other("graph produced no output".into()))?;
    let output = output.map(|out| {
        let incomplete = graph.incomplete || incomplete;
        out.record(device, ctx.pipelines, &mut encoder, &image, incomplete)
    });
    ctx.flush_writes();
    if in_parts {
        submitter.send(gpu, encoder, recorded, paced);
        submitter.wait()?;
    } else {
        // Parts of a frame that failed.
        submitter.wait()?;
        gpu.flush_writes();
        gpu.queue().submit([encoder.finish()]);
    }
    ctx.pipelines.forget_views(&mut once);
    ctx.pipelines.end_frame();
    if has_models(graph)
        && let Some(models) = ctx.pipelines.mesh().lock().as_mut()
    {
        models.end_frame(ctx.pipelines.owner);
    }
    // Buffers are larger than asked for: a test shall not miss what would not
    // fit in a larger frame.
    if cfg!(debug_assertions) && !crate::testing::few_records() {
        let used = [ctx.next_draw, ctx.next_sample, ctx.next_lighting].map(|n| n as usize);
        let counted = [total_draws, total_samples, total_lighting];
        assert!(
            used.iter()
                .zip(&counted)
                .all(|(used, counted)| used <= counted),
            "draws, samples, lighting: {used:?} used, {counted:?} counted"
        );
    }
    // For the next frame, if they were not enough.
    draw_buffer.buffer = Some(ctx.buffers);
    draw_buffer.dof = Some(ctx.dof_records.into_buffer());
    if gpu_timed && let Some(t) = gpu_timer {
        t.submitted();
    }
    if !graph.incomplete
        && !incomplete
        && let Some(l) = &layers
    {
        l.cache.insert(fresh);
    }
    if !graph.incomplete
        && !incomplete
        && let Some(cache) = tiles
    {
        for (key, hash, image) in surfaces {
            let bytes = image.byte_size();
            let deps = cache.comp.dependencies();
            cache.frames.insert(key, image, bytes, deps, hash);
        }
        intermediates.publish(cache.frames, cache.comp);
    }
    Ok(Executed {
        image,
        draw_calls,
        passes,
        incomplete,
        unfinished,
        node_times,
        output,
        histogram,
        overwritable,
    })
}

/// For each node read by nothing but one composite with more than one op,
/// as the image of its first op: that composite (which may draw onto it).
fn onto_readers(graph: &RenderGraph) -> Vec<Option<usize>> {
    let readers = graph.use_counts();
    let mut onto = vec![None; graph.nodes.len()];
    for (index, node) in graph.nodes.iter().enumerate() {
        if let NodeKind::Composite(c) = &node.kind
            && c.ops.len() > 1
            && let OpInput::Image(id) = c.ops[0].input
            && readers[id.index()] == 1
            && id != graph.output
        {
            onto[id.index()] = Some(index);
        }
    }
    onto
}

/// For each node read by nothing but one composite, as its only op, that is
/// itself one of `candidates`: that composite (which may hand the image on).
fn passed_on(graph: &RenderGraph, candidates: &[bool]) -> Vec<Option<usize>> {
    let readers = graph.use_counts();
    let mut passed = vec![None; graph.nodes.len()];
    for (index, node) in graph.nodes.iter().enumerate() {
        if candidates[index]
            && let NodeKind::Composite(c) = &node.kind
            && let [op] = &c.ops[..]
            && let OpInput::Image(id) = op.input
            && readers[id.index()] == 1
        {
            passed[id.index()] = Some(index);
        }
    }
    passed
}

/// The sources' shared work ([`crate::LayerSource::batch`]). What goes into one picture for a
/// plug-in's effect is a group of its own: vector rasters drawn beside others come out a step
/// apart in a pixel or two, and a plug-in may make a brush stroke of that. So its frame is
/// the same whether others are drawn ahead with it or not, and whatever else the comp has.
fn batch_sources(graph: &RenderGraph, needed: &[bool], batches: &mut crate::source::FrameBatches) {
    let mut done: Vec<bool> = needed.iter().map(|needed| !needed).collect();
    let batch = |i: usize, batches: &mut crate::source::FrameBatches| {
        if let NodeKind::Source(src) = &graph.nodes[i].kind {
            src.source.batch(batches, &src.request);
        }
    };
    let mut group = Vec::new();
    let mut open = Vec::new();
    let mut ends = Vec::new();
    // (What an effect reads comes before it: the innermost first.)
    for node in &graph.nodes {
        let NodeKind::Effect(e) = &node.kind else {
            continue;
        };
        if e.effect.def().plugin.is_none() {
            continue;
        }
        // Its layer now, and any other picture: the layer when a frame drawn ahead has it.
        node.kind.for_each_input(|picture| {
            open.push(picture);
            let from = group.len();
            while let Some(id) = open.pop() {
                if std::mem::replace(&mut done[id.index()], true) {
                    continue;
                }
                match &graph.nodes[id.index()].kind {
                    NodeKind::Source(_) => group.push(id.index()),
                    kind => kind.for_each_input(|id| open.push(id)),
                }
            }
            group[from..].sort_unstable();
            ends.push(group.len());
        });
    }
    let mut from = 0;
    for end in ends {
        if from < end {
            group[from..end].iter().for_each(|i| batch(*i, batches));
            batches.end_group();
        }
        from = end;
    }
    for i in (0..done.len()).filter(|i| !done[*i]) {
        batch(i, batches);
    }
}

/// Nodes whose only reader in the graph is one effect reading them as a
/// layer it looks at ([`crate::EncodeContext::writable_effect_layer`]).
fn overwrite_candidates(graph: &RenderGraph) -> Vec<bool> {
    let readers = graph.use_counts();
    let mut layer = vec![false; graph.nodes.len()];
    for node in &graph.nodes {
        if let NodeKind::Effect(fx) = &node.kind {
            for (_, id) in &fx.layers {
                layer[id.index()] = true;
            }
        }
    }
    (0..graph.nodes.len())
        .map(|i| layer[i] && readers[i] == 1 && i != graph.output.index())
        .collect()
}

/// The nodes to execute: all but an environment light's picture whose maps
/// are already built (and what only it reads). Only those are left out, so
/// nodes read in other ways than [`NodeKind::for_each_input`] still run.
/// The parameters of an effect node.
fn effect_params<'a>(
    fx: &'a crate::graph::EffectNode,
    graph: &RenderGraph,
) -> crate::EffectParams<'a> {
    let mut params = fx.frame.params(&fx.instance);
    params.aligned_layer_roi = fx.aligned_layer_roi;
    params.scene = fx.scene.as_deref();
    params.comp_layers = fx.comp_layers.as_deref().unwrap_or(&[]);
    params.comp_table = fx.comp_layers.as_ref();
    params.comp = fx.comp_facts.as_deref();
    params.pictures = fx.pictures;
    params.aside = fx.frame.comp_time != graph.time;
    params.sixteen_bpc = graph.depth == crate::BitDepth::Bpc16;
    if let Some(samples) = &fx.samples {
        params.parameter_samples = &samples.parameter_samples;
        params.tracks = &samples.tracks;
        params.mask_paths = &samples.paths;
        params.history = &samples.history;
        params.history_at = &samples.history_at;
        params.moments = &samples.moments;
        params.masks_move = samples.masks_move;
        params.ahead = &samples.ahead;
        params.parameter_keys = &samples.parameter_keys;
        params.document = samples.document;
    }
    params
}

/// Nodes whose every reader is a composite drawing them: their images may be
/// parts of a shared texture ([`GpuImage::part`]). Mattes, masks, lighting,
/// effects and the frame's output read whole textures.
fn part_readers(graph: &RenderGraph) -> Vec<bool> {
    let mut parts = vec![true; graph.nodes.len()];
    parts[graph.output.index()] = false;
    for node in &graph.nodes {
        if let NodeKind::Composite(c) = &node.kind {
            for op in &c.ops {
                let mut whole = |id: NodeId| parts[id.index()] = false;
                if let Some(m) = &op.matte {
                    whole(m.node);
                }
                if let Some(m) = &op.mask {
                    whole(m.node);
                }
                if let Some(o) = &op.occlusion {
                    whole(o.mesh);
                }
                if let Some(lighting) = &op.lighting {
                    lighting.shadow_map.into_iter().for_each(&mut whole);
                    lighting.caster_images().for_each(whole);
                }
            }
        } else {
            node.kind.for_each_input(|id| parts[id.index()] = false);
        }
    }
    parts
}

/// Nodes whose every reader is an effect reading it as its input (not as a
/// layer it looks at or a mask, nor the frame's output): a raster that is a
/// part of a shared texture may stay where it is, for effects that
/// premultiply their input ([`crate::Effect::premultiplies_input`]); the
/// effect node copies it out for any other.
fn effect_part_readers(graph: &RenderGraph) -> Vec<bool> {
    let mut effects = vec![false; graph.nodes.len()];
    let mut others = vec![false; graph.nodes.len()];
    others[graph.output.index()] = true;
    for node in &graph.nodes {
        match &node.kind {
            NodeKind::Effect(fx) => {
                effects[fx.input.index()] = true;
                let ids = fx.layers.iter().map(|(_, id)| id);
                for id in ids.chain(fx.masks.iter().map(|(_, id)| id)) {
                    others[id.index()] = true;
                }
                if let Some(id) = fx.before() {
                    others[id.index()] = true;
                }
            }
            kind => kind.for_each_input(|id| others[id.index()] = true),
        }
    }
    effects
        .iter()
        .zip(&others)
        .map(|(e, o)| *e && !*o)
        .collect()
}

/// Who reads each node's image: a source's, or one a composite hands on.
fn readers(
    graph: &RenderGraph,
    parts: &[bool],
    effect_parts: &[bool],
) -> Vec<crate::source::Reader> {
    use crate::source::Reader;
    let uses = graph.use_counts();
    let mut readers: Vec<Reader> = (0..graph.nodes.len())
        .map(|i| match uses[i] {
            1 if effect_parts[i] => Reader::Effect,
            _ if parts[i] => Reader::Composites,
            _ => Reader::Any,
        })
        .collect();
    for node in &graph.nodes {
        // Each part of an effect reads its input.
        if let NodeKind::Effect(fx) = &node.kind
            && fx.part.is_some()
        {
            readers[fx.input.index()] = Reader::Any;
        }
    }
    readers
}

/// `image` (a part of a shared texture) copied into a texture of its own.
fn whole(
    encoder: &mut wgpu::CommandEncoder,
    pool: &mut TexturePool,
    device: &wgpu::Device,
    image: &GpuImage,
) -> Result<GpuImage, RenderError> {
    let mut own = pool.acquire(
        device,
        image.texture.format(),
        image.rect,
        image.pixel_scale,
    )?;
    let [w, h] = image.texel_size();
    encoder.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &image.texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: image.origin[0],
                y: image.origin[1],
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyTextureInfo {
            texture: &own.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    own.alpha = image.alpha;
    own.content_key = image.content_key;
    Ok(own)
}

fn has_models(graph: &RenderGraph) -> bool {
    let model = |n: &Node| matches!(n.kind, NodeKind::Mesh(_) | NodeKind::Sky(_));
    graph.nodes.iter().any(model)
}

fn needed_nodes(
    graph: &RenderGraph,
    mesh: &parking_lot::Mutex<Option<mesh::MeshPipelines>>,
    owner: u64,
) -> Vec<bool> {
    let n = graph.nodes.len();
    // Read on the way to the output; read only by built environment maps.
    let mut reached = vec![false; n];
    let mut env_only = vec![false; n];
    reached[graph.output.index()] = true;
    // Without models there is nothing to wait for (another thread draws some).
    let mut mesh = if has_models(graph) {
        Some(mesh.lock())
    } else {
        mesh.try_lock()
    };
    let mut mesh = mesh.as_mut().and_then(|p| p.as_mut());
    if let Some(p) = &mut mesh {
        p.begin_frame(owner);
    }
    for index in (0..n).rev() {
        let node = &graph.nodes[index];
        if !reached[index] {
            if env_only[index] {
                node.kind.for_each_input(|id| env_only[id.index()] = true);
            }
            continue;
        }
        let (environments, linear): (Vec<_>, bool) = match &node.kind {
            NodeKind::Mesh(m) => (
                m.models
                    .iter()
                    .filter_map(|m| m.environment.as_ref())
                    .collect(),
                m.linear,
            ),
            NodeKind::Sky(s) => (vec![&s.environment], s.linear),
            _ => {
                node.kind.for_each_input(|id| reached[id.index()] = true);
                continue;
            }
        };
        for e in environments {
            let key = graph.nodes[e.input.index()].key;
            if mesh
                .as_mut()
                .is_some_and(|p| p.has_env(owner, key, e.width, linear))
            {
                env_only[e.input.index()] = true;
            } else {
                reached[e.input.index()] = true;
            }
        }
    }
    // Model passes whose models joined another pass draw nothing.
    let emptied =
        |i: usize| matches!(&graph.nodes[i].kind, NodeKind::Mesh(m) if m.models.is_empty());
    (0..n)
        .map(|i| reached[i] || !(env_only[i] || emptied(i)))
        .collect()
}

struct ExecCtx<'a> {
    gpu: &'a Arc<GpuContext>,
    pipelines: &'a mut Pipelines,
    /// Those the next records go to; passes recorded before may read others.
    buffers: DrawBuffers,
    next_draw: u32,
    next_sample: u32,
    next_lighting: u32,
    /// Records written since the last submission, uploaded in one write per
    /// buffer just before it ([`ExecCtx::flush_writes`]).
    pending: Pending,
    /// The depth-of-field passes' uniform slots ([`DrawBuffer::ensure_dof`]).
    dof_records: dof::Records,
    /// Depth-of-field nodes not encoded yet (by node index), run together
    /// before the first node reading one of them ([`dof::Batch`]).
    dof_batch: dof::Batch,
    dof_waiting: Vec<bool>,
    /// The working format runs depth of field as compute passes.
    dof_compute: bool,
    depth: crate::request::BitDepth,
    /// [`crate::RenderGraph::blend_gamma`], 0 when off: every blend reads the
    /// backdrop.
    blend_gamma: f32,
    format: wgpu::TextureFormat,
    blendable: bool,
    draw_calls: usize,
    passes: usize,
    /// Bytes of the reduced pictures made since the last step ([`area::Pyramids`]).
    pyramids: u64,
    /// Where each mask node's output lives (by node index).
    mask_outs: Vec<Option<masks::MaskOut>>,
    /// A pipeline was still compiling for the UI thread (incomplete frame).
    incomplete: bool,
    /// Camera depth of the 3D model passes (by node index), for the planes
    /// drawn over the models.
    mesh_depths: rustc_hash::FxHashMap<usize, GpuImage>,
    /// Shadow maps not drawn this frame: their layers test the casters.
    skipped_maps: rustc_hash::FxHashSet<NodeId>,
}

/// Records waiting for their upload ([`ExecCtx::flush_writes`]).
#[derive(Default)]
struct Pending {
    draws: Vec<DrawData>,
    samples: Vec<SampleData>,
    lighting: Vec<[f32; 4]>,
}

/// What a composite's target holds before some of its layers are drawn.
#[derive(Clone, Copy, PartialEq)]
enum Below {
    /// Whatever its texture held.
    Unset,
    /// Transparency: none of the layers before drew anything.
    Nothing,
    /// The layers before (or the image the first only copies,
    /// [`ExecCtx::copies_whole`]).
    Layers,
}

/// Layers of one image are drawn one by one from this many pixels each: their
/// fragments take a third less time, more than a draw call each costs.
#[cfg(target_os = "macos")]
const ONE_IMAGE_PIXELS: u64 = 256 * 256;

/// A planned draw of one op.
struct Planned {
    data: DrawData,
    /// It reads motion blur samples, lighting records: `data` has where they
    /// start among the composite's until those have their place.
    records: [bool; 2],
    kind: BlendKind,
    /// The blend mode, if there are pipelines for just that one.
    mode: Option<BlendMode>,
    /// It draws a picture as it is kept ([`GpuImage::kept`]).
    kept: bool,
    /// `None`: the shared empty texture group (batchable).
    textures: Option<wgpu::BindGroup>,
    /// Scissor (target texels), and whether the backdrop must be copied first.
    bounds: IRect,
    backdrop: bool,
    /// Fragment entry point (plain, lit, motion-blurred).
    variant: Variant,
}

/// How ops that read the backdrop get it. All give the same bits.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Backdrops {
    /// From the target as they draw, where the GPU can; otherwise `Shared`.
    InPlace,
    /// From a copy made before the pass, which goes on past them when nothing
    /// drawn before them in it touches their bounds.
    #[cfg_attr(not(test), allow(dead_code))]
    Shared,
    /// From a copy, one pass per op.
    #[cfg_attr(not(test), allow(dead_code))]
    Split,
}

fn backdrops() -> Backdrops {
    #[cfg(test)]
    {
        BACKDROPS.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        Backdrops::InPlace
    }
}

#[cfg(test)]
thread_local! {
    /// Tests compare the ways.
    pub(crate) static BACKDROPS: std::cell::Cell<Backdrops> =
        const { std::cell::Cell::new(Backdrops::InPlace) };
}

#[cfg(test)]
thread_local! {
    /// Tests: draw every composite, also one that only copies an image (the
    /// reference [`ExecCtx::pass_through`] must match bit for bit).
    pub(crate) static DRAW_COPIES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a composite that only copies an image hands the image on instead
/// of drawing it. Off only in tests, for the drawn reference.
fn passes_copies_through() -> bool {
    #[cfg(test)]
    {
        !DRAW_COPIES.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        true
    }
}

/// Whether `c` is pictures added up by their share of the whole (frame blending, a layer at
/// the times of the shutter): what is below one never fills the pixel with it.
fn is_average(c: &CompositeNode) -> bool {
    let plain = |op: &LayerOp| op.blend == BlendMode::AlphaAdd && !op.preserve_transparency;
    c.ops.iter().all(plain) && c.ops.iter().map(|op| op.opacity).sum::<f32>() <= 1.0 + 1e-3
}

impl ExecCtx<'_> {
    /// The image a composite would only copy, texel for texel, onto
    /// transparency: its one op draws a premultiplied image of exactly the
    /// composite's size and place, at full opacity, in Normal mode, through
    /// the fixed-function blend (no backdrop read, so no clamp or blend
    /// gamma), untransformed and without masks, matte, lighting or motion.
    /// Such a draw writes every sampled texel unchanged, so the image itself
    /// is the result, without the full-frame pass. Stacked adjustment layers
    /// make one for each layer above the first (its backdrop is the adjusted
    /// image below), and a comp whose only layer covers it makes one more.
    fn pass_through(
        &self,
        node: &Node,
        c: &CompositeNode,
        outputs: &[Option<GpuImage>],
    ) -> Option<GpuImage> {
        if !passes_copies_through() {
            return None;
        }
        let [op] = c.ops.as_slice() else {
            return None;
        };
        let OpInput::Image(id) = op.input else {
            return None;
        };
        let image = outputs[id.index()].as_ref()?;
        self.copies_whole(node, c, op, image).then(|| image.clone())
    }

    /// Whether `op` of composite `node` draws `image` (its input) texel for
    /// texel onto transparency ([`Self::pass_through`]).
    fn copies_whole(&self, node: &Node, c: &CompositeNode, op: &LayerOp, image: &GpuImage) -> bool {
        if self.blend_kind(c, op) != BlendKind::Normal || !copies(node, op) {
            return false;
        }
        let same = image.rect == node_pixels(node)
            && image.pixel_scale == node.pixel_scale
            && !image.is_part()
            && image.origin == [0, 0]
            && (image.kept.is_some()
                || image.alpha == ImageAlpha::Premultiplied
                    && image.texture.format() == self.format);
        same && shadow::casters(c, |_| false).is_empty()
    }

    /// Whether `op` reads a copy of what is below it.
    fn needs_backdrop(&self, c: &CompositeNode, op: &LayerOp) -> bool {
        self.blend_kind(c, op) == BlendKind::Replace
    }

    fn blend_kind(&self, c: &CompositeNode, op: &LayerOp) -> BlendKind {
        let blendable = self.blendable && self.blend_gamma == 0.0;
        if blendable && op.blend == BlendMode::AlphaAdd && is_average(c) {
            return BlendKind::Sum;
        }
        match BlendKind::for_mode(op.blend, c.clamp, op.preserve_transparency, blendable) {
            BlendKind::Replace
                if self.pipelines.reads_in_place() && backdrops() == Backdrops::InPlace =>
            {
                BlendKind::InPlace
            }
            kind => kind,
        }
    }

    /// Makes room for so many more draws, samples and lighting records, which
    /// one pass reads together: what does not fit beside those before goes to
    /// new buffers, from their start.
    fn reserve(&mut self, draws: usize, samples: usize, lighting: usize) {
        let counts = [
            (self.next_draw, draws),
            (self.next_sample, samples),
            (self.next_lighting, lighting),
        ];
        let needed = DrawBuffers::sizes(counts.map(|(next, more)| next as usize + more));
        let capacity = self.buffers.capacity;
        let over = |i: &usize| needed[*i] > capacity[*i];
        if !(0..3).any(|i| over(&i)) {
            return;
        }
        for i in (0..3).filter(over) {
            let what = ["draws", "motion blur samples", "lighting"][i];
            uncounted(what, needed[i], capacity[i]);
        }
        self.flush_draws();
        // As much again, or a frame far off would do this for every pass.
        let sizes = [0, 1, 2].map(|i| needed[i].max(2 * capacity[i]));
        self.buffers = DrawBuffers::new(self.gpu.device(), &self.pipelines.draws_layout, sizes);
        (self.next_draw, self.next_sample, self.next_lighting) = (0, 0, 0);
    }

    /// Records `draws` ([`Self::reserve`]d); the number of the first.
    fn write_draws(&mut self, draws: &[DrawData]) -> u32 {
        let first = self.next_draw;
        self.pending.draws.extend_from_slice(draws);
        self.next_draw += draws.len() as u32;
        first
    }

    /// Encodes the depth-of-field nodes waiting in the batch.
    fn flush_dof(&mut self, encoder: &mut wgpu::CommandEncoder, format: wgpu::TextureFormat) {
        let device = self.gpu.device().clone();
        let dof = self.pipelines.dof();
        self.passes += self.dof_batch.flush(
            &mut dof.lock(),
            &device,
            dof::Uniforms {
                device: &device,
                later: self.gpu.later_writes(),
                records: &mut self.dof_records,
            },
            encoder,
            format,
        );
        self.dof_waiting.fill(false);
    }

    /// Uploads the records written since the last submission: one write per
    /// buffer instead of one per composite and per depth-of-field pass (each
    /// write stages its own buffer).
    fn flush_writes(&mut self) {
        self.flush_draws();
        self.dof_records.flush(self.gpu.later_writes());
    }

    fn flush_draws(&mut self) {
        let later = self.gpu.later_writes();
        let p = &mut self.pending;
        if !p.draws.is_empty() {
            let first = u64::from(self.next_draw) - p.draws.len() as u64;
            let offset = first * std::mem::size_of::<DrawData>() as u64;
            later.push(&self.buffers.draws, offset, bytemuck::cast_slice(&p.draws));
            p.draws.clear();
        }
        if !p.samples.is_empty() {
            let first = u64::from(self.next_sample) - p.samples.len() as u64;
            let offset = first * std::mem::size_of::<SampleData>() as u64;
            later.push(
                &self.buffers.samples,
                offset,
                bytemuck::cast_slice(&p.samples),
            );
            p.samples.clear();
        }
        if !p.lighting.is_empty() {
            let first = u64::from(self.next_lighting) - p.lighting.len() as u64;
            later.push(
                &self.buffers.lighting,
                first * 16,
                bytemuck::cast_slice(&p.lighting),
            );
            p.lighting.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn composite(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        node: &Node,
        c: &CompositeNode,
        ops: &[LayerOp],
        target: &GpuImage,
        scratch: Option<&GpuImage>,
        outputs: &[Option<GpuImage>],
        atlas: Option<&ShadowAtlas>,
        below: Below,
    ) -> Result<bool, RenderError> {
        let device = self.gpu.device();
        let tsize = target.texture_size();
        // The part of the texture that is the node's image.
        #[cfg(target_os = "macos")]
        let canvas = IRect::from_size(node.rect.width(), node.rect.height())
            .intersect(&IRect::from_size(tsize[0], tsize[1]));
        let mut planned: Vec<Planned> = Vec::with_capacity(ops.len());
        let mut samples: Vec<SampleData> = Vec::new();
        let mut lighting: Vec<[f32; 4]> = Vec::new();
        let mut pyramids = area::Pyramids::default();
        let mut drawn_any = below == Below::Layers;
        for op in ops {
            let mut kind = self.blend_kind(c, op);
            let mut reads = matches!(kind, BlendKind::Replace | BlendKind::InPlace);
            if reads && !drawn_any && self.blendable && op.blend.source_over_empty() {
                // These modes reduce to Normal on a transparent backdrop, and
                // preserve-transparency shows nothing.
                if op.preserve_transparency {
                    continue;
                }
                kind = BlendKind::Normal;
                reads = false;
            }
            let backdrop = kind == BlendKind::Replace;
            let Some(mut data) = plan_op(
                node,
                op,
                outputs,
                &self.mask_outs,
                tsize,
                &mut samples,
                &mut lighting,
                atlas,
                &self.skipped_maps,
            )?
            else {
                continue;
            };
            let mut fl = data.mode[1];
            if reads {
                fl |= flags::DST;
            }
            fl |= match op.quality {
                bae_anim::LayerQuality::Best if op.bicubic => flags::BICUBIC,
                bae_anim::LayerQuality::Best => 0,
                bae_anim::LayerQuality::Draft => flags::DRAFT,
                bae_anim::LayerQuality::Wireframe => flags::WIREFRAME,
            };
            if op.hard_mask {
                fl |= flags::HARD_MASK;
            }
            if op.preserve_transparency {
                fl |= flags::PRESERVE;
            }
            if c.clamp {
                fl |= flags::CLAMP;
            }
            data.mode[0] = op.blend.index();
            data.mode[1] = fl;
            data.mode[3] = op.dissolve_seed;
            data.mask_val[2] = self.blend_gamma;
            data.target[3] = match self.depth {
                crate::request::BitDepth::Bpc8 => 255.0,
                crate::request::BitDepth::Bpc16 => 32768.0,
                crate::request::BitDepth::Float32 => 0.0,
            };
            data.fwd_x[3] = node.rect.x0 as f32;
            data.fwd_y[3] = node.rect.y0 as f32;
            let src = match op.input {
                OpInput::Image(id) => outputs[id.index()].as_ref(),
                OpInput::Solid { .. } => None,
            };
            let src_view = src.map(|i| &i.view);
            // Its texels are not in the working format. So are Vello's (shapes and text)
            // where they are mixed: their colour has to be multiplied with alpha before, or
            // the transparent texels around a letter darken its edge.
            let mut kept = src.is_some_and(|i| i.kept.is_some());
            if let Some(i) = src
                && !kept
                && i.alpha == ImageAlpha::Straight
                && data.mixes_texels()
            {
                kept = true;
                let [w, h] = i.texture_size();
                data.color = [0.0, 0.0, w as f32, h as f32];
            }
            #[cfg(target_os = "macos")]
            let straight = if kept { flags::STRAIGHT } else { 0 };
            let area = src.and_then(|src| {
                let n = data.extra[2] as usize;
                let placements = &samples[samples.len() - n..];
                let bounds = IRect::new(
                    op.bounds.x0 - node.rect.x0,
                    op.bounds.y0 - node.rect.y0,
                    op.bounds.x1 - node.rect.x0,
                    op.bounds.y1 - node.rect.y0,
                );
                if !area::needed(&data, placements, bounds) {
                    return None;
                }
                data.mode[1] |= flags::AREA;
                let pipe = self.pipelines.area_pipeline(device);
                Some(pyramids.of(device, pipe, src, data.rect))
            });
            // A plane over 3D models reads their depth in the matte slot.
            let occlusion = op
                .occlusion
                .filter(|_| op.matte.is_none())
                .and_then(|o| Some((o, self.mesh_depths.get(&o.mesh.index())?)));
            if let Some((o, depth)) = &occlusion {
                let s = node.pixel_scale;
                let (x0, y0) = (f64::from(node.rect.x0), f64::from(node.rect.y0));
                let [a, b, c] = o.depth;
                data.occlusion = [
                    (a * s) as f32,
                    (b * s) as f32,
                    ((a * x0 + b * y0) * s + c) as f32,
                    (if o.orthographic { 2.0 } else { 1.0 }) * if o.behind { -1.0 } else { 1.0 },
                ];
                let [dw, dh] = depth.texel_size();
                data.matte = [
                    (f64::from(depth.rect.x0) / depth.pixel_scale - x0) as f32,
                    (f64::from(depth.rect.y0) / depth.pixel_scale - y0) as f32,
                    dw as f32,
                    dh as f32,
                ];
                data.mode[1] |= flags::OCCLUDE;
            }
            let matte_view = match &occlusion {
                Some((_, depth)) => Some(&depth.view),
                None => op
                    .matte
                    .and_then(|m| outputs[m.node.index()].as_ref().map(|i| &i.view)),
            };
            let mask_view = op
                .mask
                .and_then(|m| outputs[m.node.index()].as_ref().map(|i| &i.view));
            let dst_view = if backdrop {
                scratch.map(|s| &s.view)
            } else {
                None
            };
            // Lit layers with a shadow map read it; others with image shadow
            // casters read the shadow atlas.
            let shadow_view = match op
                .lighting
                .as_ref()
                .and_then(|l| l.shadow_map)
                .filter(|id| !self.skipped_maps.contains(id))
            {
                Some(id) => outputs[id.index()].as_ref().map(|i| &i.view),
                None => atlas
                    .filter(|_| op.lighting.as_ref().is_some_and(|l| !l.casters.is_empty()))
                    .map(|(image, _)| &image.view),
            };
            let textures = if src_view.is_none()
                && matte_view.is_none()
                && dst_view.is_none()
                && mask_view.is_none()
                && shadow_view.is_none()
            {
                None
            } else {
                Some(self.pipelines.textures(
                    device,
                    src_view,
                    matte_view,
                    dst_view,
                    mask_view,
                    shadow_view,
                    area.as_ref(),
                ))
            };
            let bounds = if op.blend.is_stencil() {
                IRect::from_size(tsize[0], tsize[1])
            } else {
                IRect::new(
                    op.bounds.x0 - node.rect.x0,
                    op.bounds.y0 - node.rect.y0,
                    op.bounds.x1 - node.rect.x0,
                    op.bounds.y1 - node.rect.y0,
                )
                .intersect(&IRect::from_size(tsize[0], tsize[1]))
            };
            if bounds.is_empty() {
                continue;
            }
            let variant = if op.motion.is_some() {
                Variant::Motion
            } else if op.lighting.is_some() {
                match crate::light::is_factor(&lighting[data.extra[3] as usize..]) {
                    true => Variant::Tinted,
                    false => Variant::Lit,
                }
            } else if op.mask.is_some_and(|m| m.hides) {
                Variant::Hiding
            } else {
                Variant::Plain
            };
            // Metal has shorter shaders for affine images.
            #[cfg(target_os = "macos")]
            let variant = if self.gpu.adapter_info().backend == wgpu::Backend::Metal
                && variant == Variant::Plain
                && match kind {
                    BlendKind::Normal | BlendKind::Screen => true,
                    // A stencil also draws outside its image.
                    BlendKind::InPlace => !op.blend.is_stencil(),
                    BlendKind::Add | BlendKind::Sum | BlendKind::Replace => false,
                }
                && data.mode[1]
                    & !(flags::STRAIGHT | flags::CLAMP | flags::DST | flags::PRESERVE)
                    == flags::TEXTURE
                && data.extra[0] == 0
                // Their edge ramps are those of images at least a texel wide.
                && data.rect[2] - data.rect[0] >= 1.0
                && data.rect[3] - data.rect[1] >= 1.0
            {
                // Batching uses one hardware scissor. Keep each instance's
                // original region in the unused matte slot.
                data.matte = [bounds.x0, bounds.y0, bounds.x1, bounds.y1].map(|v| v as f32);
                if data.src[2] >= 1.0 && data.src[3] >= 1.0 && data.stays_within(&bounds, &canvas) {
                    Variant::WholeImage
                } else {
                    Variant::AffineImage
                }
            } else if self.gpu.adapter_info().backend == wgpu::Backend::Metal
                && variant == Variant::Motion
                && kind == BlendKind::Normal
                && data.mode[1] & !(flags::CLAMP | straight) == flags::TEXTURE | flags::MOTION
                && data.extra[0] == 0
                && data.extra[2] > 0
                && samples[samples.len() - data.extra[2] as usize..]
                    .iter()
                    .all(|s| s.inv_w[0] >= 1.0 && s.inv_w[1] >= 1.0)
            {
                Variant::MotionImage
            } else {
                variant
            };
            // Of a picture as it is kept no more shows than that.
            let bounds = match kept && op.quality != bae_anim::LayerQuality::Wireframe {
                true => bounds.intersect(&data.around_kept()),
                false => bounds,
            };
            if bounds.is_empty() {
                continue;
            }
            planned.push(Planned {
                records: [op.motion.is_some(), op.lighting.is_some()],
                data,
                kind,
                mode: (reads && self.blend_gamma == 0.0 && variant.has_modes()).then_some(op.blend),
                kept,
                textures,
                bounds,
                backdrop,
                variant,
            });
            drawn_any = true;
        }
        if pyramids.bytes > 0 {
            self.passes += pyramids.draw(encoder, self.pipelines.area_pipeline(device));
            self.pyramids += pyramids.bytes;
        }
        if planned.is_empty() && below != Below::Unset {
            return Ok(drawn_any);
        }
        self.reserve(planned.len(), samples.len(), lighting.len());
        for Planned { data, records, .. } in &mut planned {
            data.extra[1] += if records[0] { self.next_sample } else { 0 };
            data.extra[3] += if records[1] { self.next_lighting } else { 0 };
        }
        let datas: Vec<DrawData> = planned.iter().map(|p| p.data).collect();
        let first = self.write_draws(&datas);
        self.next_sample += samples.len() as u32;
        self.pending.samples.extend_from_slice(&samples);
        self.next_lighting += lighting.len() as u32;
        self.pending.lighting.extend_from_slice(&lighting);

        let format = self.format;
        let mut i = 0;
        let mut load = match below {
            Below::Unset => wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            Below::Nothing | Below::Layers => wgpu::LoadOp::Load,
        };
        let batch = backdrops() != Backdrops::Split;
        loop {
            // The ops this pass draws: up to the next op reading the backdrop
            // whose bounds (grown by a texel) overlap an op drawn before it in
            // the pass. Every op reading the backdrop has its bounds copied to
            // the scratch texture before the pass: nothing drawn earlier in
            // the pass touches them, so it reads what it would read in a pass
            // of its own.
            let mut seg_end = (i + 1).min(planned.len());
            if batch {
                let mut drawn: Vec<IRect> = planned[i..seg_end]
                    .iter()
                    .map(|p| p.bounds.inflate(1))
                    .collect();
                let mut all = drawn.first().copied().unwrap_or_default();
                while seg_end < planned.len() {
                    let p = &planned[seg_end];
                    let b = p.bounds.inflate(1);
                    if p.backdrop
                        && !all.intersect(&b).is_empty()
                        && drawn.iter().any(|d| !d.intersect(&b).is_empty())
                    {
                        break;
                    }
                    all = all.union(&b);
                    drawn.push(b);
                    seg_end += 1;
                }
            } else {
                while seg_end < planned.len() && !planned[seg_end].backdrop {
                    seg_end += 1;
                }
            }
            for p in planned[i..seg_end].iter().filter(|p| p.backdrop) {
                if matches!(load, wgpu::LoadOp::Clear(_)) {
                    // Initialise the target before copying its backdrop.
                    clear(encoder, &target.view);
                    self.passes += 1;
                    load = wgpu::LoadOp::Load;
                }
                let scratch =
                    scratch.ok_or_else(|| RenderError::Other("missing scratch texture".into()))?;
                let b = p.bounds;
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &target.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: b.x0 as u32,
                            y: b.y0 as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &scratch.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: b.x0 as u32,
                            y: b.y0 as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: b.width(),
                        height: b.height(),
                        depth_or_array_layers: 1,
                    },
                );
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bae-render.composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.passes += 1;
            load = wgpu::LoadOp::Load;
            pass.set_bind_group(0, &self.buffers.group, &[]);
            let mut current = None;
            while i < planned.len() {
                let p = &planned[i];
                if i >= seg_end {
                    break;
                }
                // Adjacent affine images can instance the same bound texture
                // in painter's order, just as solids share the dummy texture.
                let batchable = p.textures.is_none() && p.kind != BlendKind::InPlace;
                #[cfg(target_os = "macos")]
                let batchable = batchable || p.variant.batches_images();
                let same_textures = |next: &Planned| {
                    #[cfg(target_os = "macos")]
                    if p.variant.batches_images() {
                        return next.textures == p.textures;
                    }
                    next.textures.is_none()
                };
                let mut end = i + 1;
                if batchable && !p.backdrop {
                    while end < seg_end
                        && same_textures(&planned[end])
                        && !planned[end].backdrop
                        && planned[end].kind == p.kind
                        && planned[end].mode == p.mode
                        && planned[end].kept == p.kept
                        && planned[end].variant == p.variant
                    {
                        end += 1;
                    }
                }
                let variant = p.variant;
                // Layers of one image that are not drawn one by one.
                #[cfg(target_os = "macos")]
                let small = |run: &[Planned]| {
                    let pixels =
                        |p: &Planned| u64::from(p.bounds.width()) * u64::from(p.bounds.height());
                    let count = run.len() as u64;
                    count > 1 && run.iter().map(pixels).sum::<u64>() < ONE_IMAGE_PIXELS * count
                };
                // Side by side in an atlas some are drawn a hair larger than they are, some
                // smaller (layers in space): what draws the smaller draws both.
                #[cfg(target_os = "macos")]
                let variant = if batchable && variant.batches_images() && !p.backdrop {
                    let mut all = end;
                    while all < seg_end
                        && planned[all].textures == p.textures
                        && !planned[all].backdrop
                        && planned[all].kind == p.kind
                        && planned[all].mode == p.mode
                        && planned[all].kept == p.kept
                        && planned[all].variant.batches_images()
                    {
                        all += 1;
                    }
                    if all > end && small(&planned[i..all]) {
                        end = all;
                        Variant::AffineImage
                    } else {
                        variant
                    }
                } else {
                    variant
                };
                #[cfg(target_os = "macos")]
                let one_by_one = variant.batches_images() && !small(&planned[i..end]);
                #[cfg(target_os = "macos")]
                let variant = if one_by_one {
                    variant.of_one()
                } else {
                    variant
                };
                if current != Some((p.kind, variant, p.mode, p.kept)) {
                    let Some(pipeline) = self
                        .pipelines
                        .composite(device, format, p.kind, variant, p.mode, p.kept)
                    else {
                        // Still compiling for the UI thread: incomplete frame.
                        self.incomplete = true;
                        current = None;
                        i = end;
                        continue;
                    };
                    pass.set_pipeline(pipeline);
                    current = Some((p.kind, variant, p.mode, p.kept));
                }
                match &p.textures {
                    Some(group) => pass.set_bind_group(1, group, &[]),
                    None => pass.set_bind_group(1, &self.pipelines.empty_textures, &[]),
                }
                #[cfg(target_os = "macos")]
                if one_by_one {
                    for (at, p) in planned[i..end].iter().enumerate() {
                        let b = p.bounds;
                        let draw = first + (i + at) as u32;
                        pass.set_scissor_rect(b.x0 as u32, b.y0 as u32, b.width(), b.height());
                        pass.set_immediates(0, bytemuck::bytes_of(&OneImage::of(&p.data)));
                        pass.draw(0..6, draw..draw + 1);
                    }
                    self.draw_calls += end - i;
                    i = end;
                    continue;
                }
                let scissor = if end == i + 1 {
                    p.bounds
                } else {
                    IRect::from_size(tsize[0], tsize[1])
                };
                // These do not clip themselves.
                #[cfg(target_os = "macos")]
                let scissor = if variant == Variant::WholeImage {
                    canvas.intersect(&scissor)
                } else {
                    scissor
                };
                pass.set_scissor_rect(
                    scissor.x0 as u32,
                    scissor.y0 as u32,
                    scissor.width(),
                    scissor.height(),
                );
                pass.draw(0..6, first + i as u32..first + end as u32);
                self.draw_calls += 1;
                i = end;
            }
            drop(pass);
            if i >= planned.len() {
                break;
            }
        }
        Ok(drawn_any)
    }

    fn fill(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        node: &Node,
        color: [f32; 4],
        rect: &crate::geom::Rect,
        target: &GpuImage,
    ) -> Result<(), RenderError> {
        let device = self.gpu.device();
        let tsize = target.texture_size();
        let to_target = DAffine2::from_translation(DVec2::new(
            -f64::from(node.rect.x0),
            -f64::from(node.rect.y0),
        )) * DAffine2::from_scale(DVec2::splat(1.0 / node.pixel_scale));
        let mut data = DrawData::geometry(&to_target, [rect.x0, rect.y0, rect.x1, rect.y1], tsize)
            .ok_or_else(|| RenderError::Other("degenerate fill".into()))?;
        data.color = color;
        data.mode = [BlendMode::Normal.index(), 0, 0, 0];
        self.reserve(1, 0, 0);
        let first = self.write_draws(&[data]);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae-render.fill"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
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
        self.passes += 1;
        let kind = if self.blendable {
            BlendKind::Normal
        } else {
            BlendKind::Replace
        };
        let Some(pipeline) =
            self.pipelines
                .composite(device, self.format, kind, Variant::Plain, None, false)
        else {
            self.incomplete = true;
            return Ok(());
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.buffers.group, &[]);
        pass.set_bind_group(1, &self.pipelines.empty_textures, &[]);
        pass.draw(0..6, first..first + 1);
        self.draw_calls += 1;
        Ok(())
    }
}

/// Shrinks `data.quad` (input texels, the content `rect` plus a margin) to the
/// part of `rect` inside every half-plane of `clips`, keeping the margin.
fn shrink_quad(data: &mut DrawData, rect: [f64; 4], clips: &[[f64; 4]]) {
    let q = data.quad.map(f64::from);
    let margin = [
        rect[0] - q[0],
        rect[1] - q[1],
        q[2] - rect[2],
        q[3] - rect[3],
    ];
    // The quad's margin is at least one target pixel in input texels; a cut
    // whose coverage reaches past it (the piece drawn first) moves out by two.
    let reach = 2.0 * margin.iter().copied().fold(0.0, f64::max);
    let mut poly = vec![
        DVec2::new(rect[0], rect[1]),
        DVec2::new(rect[2], rect[1]),
        DVec2::new(rect[2], rect[3]),
        DVec2::new(rect[0], rect[3]),
    ];
    for [a, b, c, r] in clips {
        let c = c + if *r > 0.0 { reach * a.hypot(*b) } else { 0.0 };
        let d = |p: DVec2| a * p.x + b * p.y + c;
        let mut out = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let (dp, dq) = (d(p), d(q));
            if dp >= 0.0 {
                out.push(p);
            }
            if (dp >= 0.0) != (dq >= 0.0) {
                out.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
        poly = out;
        if poly.len() < 3 {
            return;
        }
    }
    let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    for p in &poly {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    data.quad = [
        (lo.x - margin[0]).max(q[0]) as f32,
        (lo.y - margin[1]).max(q[1]) as f32,
        (hi.x + margin[2]).min(q[2]) as f32,
        (hi.y + margin[3]).min(q[3]) as f32,
    ];
}

/// Whether `op` puts an image over all of composite `node` as it is.
fn copies(node: &Node, op: &LayerOp) -> bool {
    let plain = op.blend == BlendMode::Normal
        && op.opacity == 1.0
        && op.transform == DAffine2::IDENTITY
        && op.quality == bae_anim::LayerQuality::Best
        && !op.bicubic
        && !op.preserve_transparency
        && op.matte.is_none()
        && op.mask.is_none()
        && op.projection.is_none()
        && op.motion.is_none()
        && op.clips.is_empty()
        && op.lighting.is_none()
        && op.occlusion.is_none();
    let px = node_pixels(node);
    plain
        && op.bounds.contains(&node.rect)
        && op.content.x0 <= f64::from(px.x0)
        && op.content.y0 <= f64::from(px.y0)
        && op.content.x1 >= f64::from(px.x1)
        && op.content.y1 >= f64::from(px.y1)
}

/// `content` as far as `image` has texels: beyond is only what its texture held before.
fn ends_with(content: &crate::geom::Rect, image: &GpuImage) -> crate::geom::Rect {
    let [w, h] = image.texel_size().map(f64::from);
    let (x, y) = (f64::from(image.rect.x0), f64::from(image.rect.y0));
    let (s, c) = (image.pixel_scale, content);
    crate::geom::Rect::new(
        c.x0.max(x),
        c.y0.max(y),
        c.x1.min(x + w * s),
        c.y1.min(y + h * s),
    )
}

/// A composite or fill node's region in space pixels (its `rect` is in texels
/// of `pixel_scale` pixels; composite scales are whole numbers).
fn node_pixels(node: &Node) -> IRect {
    let s = node.pixel_scale;
    let px = |v: i32| (f64::from(v) * s).round() as i32;
    IRect::new(
        px(node.rect.x0),
        px(node.rect.y0),
        px(node.rect.x1),
        px(node.rect.y1),
    )
}

fn clear(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("bae-render.clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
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
}

/// Geometry, colour and flags of one op (blend flags are added by the caller).
/// Motion-blurred ops append their sample placements to `samples`, lit ones
/// their lighting record to `lighting` (the caller offsets `extra.y` / `extra.w`
/// by where the composite's records land).
#[allow(clippy::too_many_arguments)]
fn plan_op(
    node: &Node,
    op: &LayerOp,
    outputs: &[Option<GpuImage>],
    mask_outs: &[Option<masks::MaskOut>],
    target_size: [u32; 2],
    samples: &mut Vec<SampleData>,
    lighting: &mut Vec<[f32; 4]>,
    atlas: Option<&ShadowAtlas>,
    skipped_maps: &rustc_hash::FxHashSet<NodeId>,
) -> Result<Option<DrawData>, RenderError> {
    // Composite texel → … : target texel = comp px / scale − rect origin.
    let to_target = DAffine2::from_translation(DVec2::new(
        -f64::from(node.rect.x0),
        -f64::from(node.rect.y0),
    )) * DAffine2::from_scale(DVec2::splat(1.0 / node.pixel_scale));
    // Input texel → input space px, the content rectangle in input texels and
    // the input image.
    let (from_texel, rect, image) = match &op.input {
        OpInput::Solid { rect, .. } => (
            DAffine2::IDENTITY,
            [rect.x0, rect.y0, rect.x1, rect.y1],
            None,
        ),
        OpInput::Image(id) => {
            let img = outputs[id.index()]
                .as_ref()
                .ok_or_else(|| RenderError::Other(format!("input of {} missing", op.layer)))?;
            // Input texel t → input space px: rect origin + t · pixel_scale.
            // Texel t of a part of a shared texture is texture texel
            // t + `img.origin`; draws address the texture.
            let origin = DVec2::new(f64::from(img.rect.x0), f64::from(img.rect.y0));
            let s = img.pixel_scale;
            let part = DVec2::new(f64::from(img.origin[0]), f64::from(img.origin[1]));
            // Coverage edges: the layer's content bounds (in input texels),
            // which also keep the area filter inside a part. An image that ends before
            // (cut to what shows, or of a shape's or text's ink and handed back by its
            // effects as it was) has nothing there but what its texture held before.
            let c = ends_with(&op.content, img);
            (
                DAffine2::from_translation(origin)
                    * DAffine2::from_scale(DVec2::splat(s))
                    * DAffine2::from_translation(-part),
                [
                    (c.x0 - origin.x) / s + part.x,
                    (c.y0 - origin.y) / s + part.y,
                    (c.x1 - origin.x) / s + part.x,
                    (c.y1 - origin.y) / s + part.y,
                ],
                Some(img),
            )
        }
    };
    let near = op.projection.is_some().then_some(crate::camera::NEAR);
    let geometry = if let Some(placements) = &op.motion {
        let first = samples.len();
        for h in placements.iter() {
            let full = h.followed_by(&to_target).preceded_by(&from_texel);
            if let Some(sample) = SampleData::new(&full, near) {
                samples.push(sample);
            }
        }
        if samples.len() == first {
            return Ok(None);
        }
        let b = IRect::new(
            op.bounds.x0 - node.rect.x0,
            op.bounds.y0 - node.rect.y0,
            op.bounds.x1 - node.rect.x0,
            op.bounds.y1 - node.rect.y0,
        );
        let mut d = DrawData::motion(
            [
                f64::from(b.x0),
                f64::from(b.y0),
                f64::from(b.x1),
                f64::from(b.y1),
            ],
            rect,
            target_size,
        );
        d.extra[1] = first as u32;
        d.extra[2] = (samples.len() - first) as u32;
        if near.is_some() {
            d.mode[1] |= flags::PROJECTIVE;
        }
        Some(d)
    } else if let Some(h) = &op.projection {
        let full = h.followed_by(&to_target).preceded_by(&from_texel);
        DrawData::projective(&full, rect, target_size, crate::camera::NEAR)
    } else {
        DrawData::geometry(&(to_target * op.transform * from_texel), rect, target_size)
    };
    let Some(mut data) = geometry else {
        return Ok(None);
    };
    match (&op.input, image) {
        (OpInput::Solid { color, .. }, _) => data.color = *color,
        (OpInput::Image(_), Some(img)) => {
            // (Of a picture as it is kept: as if all of it were there.)
            let [tw, th] = match img.kept {
                Some(_) => img.texel_size(),
                None => img.texture_size(),
            };
            data.src[0] = 1.0 / tw as f32;
            data.src[1] = 1.0 / th as f32;
            data.mode[1] |= flags::TEXTURE;
            match img.alpha {
                ImageAlpha::Premultiplied => {}
                ImageAlpha::Straight => data.mode[1] |= flags::STRAIGHT,
                ImageAlpha::Opaque => data.mode[1] |= flags::OPAQUE,
            }
            if let Some(part) = img.kept {
                let part = part.offset(-img.rect.x0, -img.rect.y0);
                data.color = [part.x0, part.y0, part.x1, part.y1].map(|v| v as f32);
            }
        }
        (OpInput::Image(_), None) => unreachable!("images resolved above"),
    }
    if let Some(l) = &op.lighting {
        let map = |id: NodeId| {
            let (image, slots) = atlas?;
            let img = outputs[id.index()].as_ref()?;
            Some(shadow::uv_map(img, *slots.get(&id)?, image.texture_size()))
        };
        let per_sample = op.motion.as_ref().is_some_and(|m| {
            m.len() == l.samples.len() && l.samples.iter().all(|s| s.lights.len() == l.lights.len())
        });
        if per_sample {
            // Motion blur: the layer lit at every sample, records back to back.
            data.extra[3] = lighting.len() as u32;
            for s in l.samples.iter() {
                let at = crate::light::Lighting {
                    matrix: s.matrix,
                    lights: s.lights.clone(),
                    eye: s.eye,
                    samples: std::sync::Arc::new([]),
                    ..(**l).clone()
                };
                at.pack(&from_texel, node.pixel_scale, &map, false, lighting);
            }
            data.mode[1] |= flags::LIT_SAMPLES;
        } else {
            let use_map = l.shadow_map.is_some_and(|id| !skipped_maps.contains(&id));
            data.extra[3] = l.pack(&from_texel, node.pixel_scale, &map, use_map, lighting);
        }
        data.mode[1] |= flags::LIT;
    }
    if !op.clips.is_empty() {
        // Input px half-planes → input texels.
        let (o, s) = (from_texel.translation, from_texel.matrix2.x_axis.x);
        let clips: Vec<[f64; 4]> = op
            .clips
            .iter()
            .map(|[a, b, c, reach]| [a * s, b * s, a * o.x + b * o.y + c, *reach])
            .collect();
        data.set_clips(&clips);
        if op.motion.is_none() {
            // Draw only the piece: the rectangle cut by the half-planes, plus
            // the quad's anti-aliasing margin.
            shrink_quad(&mut data, rect, &clips);
        }
    }
    data.target[2] = op.opacity;
    if let Some(m) = op.matte {
        let matte = outputs[m.node.index()]
            .as_ref()
            .ok_or_else(|| RenderError::Other(format!("matte of {} missing", op.layer)))?;
        // The matte composite shares the target's space and scale.
        let [mw, mh] = matte.texel_size();
        data.matte = [
            (f64::from(matte.rect.x0) / matte.pixel_scale - f64::from(node.rect.x0)) as f32,
            (f64::from(matte.rect.y0) / matte.pixel_scale - f64::from(node.rect.y0)) as f32,
            mw as f32,
            mh as f32,
        ];
        data.mode[1] |= flags::MATTE;
        data.mode[2] = m.mode as u32;
    }
    if let Some(m) = op.mask {
        let mask = mask_outs
            .get(m.node.index())
            .and_then(Option::as_ref)
            .ok_or_else(|| RenderError::Other(format!("mask of {} missing", op.layer)))?;
        // Input texel u → layer pixels: solids are drawn in layer pixels, images
        // map their texels; then layer pixels → the mask's atlas uv.
        let (in_scale, in_origin) = match &op.input {
            OpInput::Solid { .. } => (1.0, [0.0, 0.0]),
            OpInput::Image(id) => {
                let img = outputs[id.index()]
                    .as_ref()
                    .ok_or_else(|| RenderError::Other(format!("input of {} missing", op.layer)))?;
                let s = img.pixel_scale;
                (
                    s,
                    [
                        f64::from(img.rect.x0) - f64::from(img.origin[0]) * s,
                        f64::from(img.rect.y0) - f64::from(img.origin[1]) * s,
                    ],
                )
            }
        };
        // Region texels, wherever the atlas put the region (the shader reads
        // it bilinearly from them): the same mask reads the same everywhere.
        let mut uv = [0.0f32; 4];
        let mut region = [0.0f32; 4];
        for i in 0..2 {
            uv[i] = (in_scale / mask.scale[i]) as f32;
            // Texels of the whole mask (the same as for the layer shown whole).
            uv[i + 2] = ((in_origin[i] - mask.px_origin[i]) / mask.scale[i]) as f32;
            region[i] = mask.origin[i] as f32;
            region[i + 2] = mask.texels[i] as f32;
        }
        data.mask_uv = uv;
        data.mask_clip = region;
        data.mask_window = [mask.window[0] as f32, mask.window[1] as f32, 0.0, 0.0];
        data.mask_val = [m.value[0], m.value[1], 0.0, 0.0];
        data.mode[1] |= flags::MASK;
    }
    Ok(Some(data))
}

/// Records the output conversion of `image` into `target` (a `format` view).
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_output_pass(
    device: &wgpu::Device,
    pipelines: &mut Pipelines,
    encoder: &mut wgpu::CommandEncoder,
    image: &GpuImage,
    target: &wgpu::TextureView,
    format: wgpu::TextureFormat,
    uniform: &wgpu::Buffer,
    color: Option<&crate::display_color::DisplayColor>,
) {
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bae-render.output"),
        layout: &pipelines.output_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&image.view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
        ],
    });
    // The whole target: export Crop can make it larger or smaller than the
    // image; texels outside the image are transparent.
    let (w, h) = (target.texture().width(), target.texture().height());
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("bae-render.output"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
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
    match color {
        // Viewer display colour management (prepared for this format).
        Some(c) if c.format == format => {
            pass.set_pipeline(&c.pipeline);
            pass.set_bind_group(1, &c.group, &[]);
        }
        _ => pass.set_pipeline(pipelines.output_for(device, format)),
    }
    pass.set_bind_group(0, &group, &[]);
    pass.set_scissor_rect(0, 0, w.max(1), h.max(1));
    pass.draw(0..3, 0..1);
}

//! The artwork on the canvas as squares of 512 pixels that are kept (docs/spec/draw-model.md §8).
//!
//! A thread of its own draws them, from a copy of the project; the interface only puts them where
//! they belong and never waits. Where a square is not there yet, those of the zoom before stand
//! in for it, larger or smaller.
//!
//! Pixels are the screen's own: at 200 % scaling a square is 256 points.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bae_draw::scene::Sources;
use bae_draw::units::{Carried, Carrying, Changed, Part, Unit, Units};
use bae_gpu::viewport::{ViewportTextureId, ViewportTextureRegistry};
use bae_gpu::{GpuContext, wgpu};
use bae_model::{Change, PrimPath, Stage};
use bae_render::IRect;
use bae_vector::kurbo::{Affine, Rect};
use bae_vector::render::{
    ShownTexture, VELLO_FORMAT, VectorBackend, VectorDraw, VelloRenderer, draw_cpu, encode, fits,
};
use bae_vector::scene::VectorScene;
use parking_lot::{Condvar, Mutex};

/// Pixels of a square each way.
pub const TILE: u32 = 512;
/// How many are drawn at once, across and down.
const AT_ONCE: [i32; 2] = [4, 2];
/// The zoom has to stay this long before squares are drawn for it, if others stand in.
const SETTLES: Duration = Duration::from_millis(40);
/// Memory for squares: 256 MB. Those that are not seen go first; those that are seen always stay.
const MOST_TILES: usize = 256;

/// What of the drawing is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    /// Pixels to a point.
    pub scale: f64,
    /// The pixel of the drawing at the top left corner.
    pub origin: [i64; 2],
    /// In pixels.
    pub size: [u32; 2],
    /// Only outlines, a pixel wide.
    pub outline: bool,
    /// Its pixels are seen larger than those of the screen, each as a square.
    pub squares: bool,
}

impl View {
    /// The first square that is seen, and the last.
    fn tiles(&self) -> [[i32; 2]; 2] {
        let side = i64::from(TILE);
        let one = |v: i64| i32::try_from(v.div_euclid(side)).unwrap_or(0);
        let first = self.origin.map(one);
        let last = [0, 1].map(|k| one(self.origin[k] + i64::from(self.size[k].max(1)) - 1));
        [first, last]
    }

    fn sees(&self, [x, y]: [i32; 2]) -> bool {
        let [first, last] = self.tiles();
        (first[0]..=last[0]).contains(&x) && (first[1]..=last[1]).contains(&y)
    }
}

/// A picture of 512 pixels each way, as the interface shows it.
struct Tile {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    id: ViewportTextureId,
    registry: Arc<ViewportTextureRegistry>,
}

impl Drop for Tile {
    fn drop(&mut self) {
        self.registry.remove(self.id);
        self.texture.destroy();
    }
}

/// The squares of one zoom.
#[derive(Default)]
struct Set {
    scale: f64,
    tiles: HashMap<[i32; 2], Arc<Tile>>,
}

#[derive(Default)]
struct Shown {
    now: Set,
    /// Of the zoom before, until all of this one are there.
    before: Set,
}

struct Request {
    drawing: PrimPath,
    part: Part,
    /// The project, if it is another than it was, and what has changed since; `None`: maybe all.
    project: Option<(Stage, Option<Vec<Change>>)>,
    view: View,
    carried: Option<Carried>,
}

#[derive(Default)]
struct Shared {
    request: Mutex<Option<Request>>,
    wake: Condvar,
    shown: Mutex<Shown>,
    /// What is where in what is shown.
    units: Mutex<Arc<Units>>,
    /// Frames the interface has drawn: a picture that is no longer shown may still be in the last.
    frames: AtomicU64,
    ends: AtomicBool,
    /// Nothing is asked for, and all that was is there.
    rests: AtomicBool,
}

/// The canvas's squares, for the interface.
pub struct Tiles {
    shared: Arc<Shared>,
    registry: Arc<ViewportTextureRegistry>,
    drawing: Option<PrimPath>,
    part: Part,
    revision: u64,
    view: View,
    carried: Option<Carried>,
}

/// A square to be put on the screen.
pub struct Placed {
    /// In pixels from the top left corner of the view.
    pub at: [f64; 2],
    pub side: f64,
    /// What of it is to be seen: left, top, right, bottom, in the same pixels.
    pub within: [f64; 4],
    /// The interface's number of the texture.
    pub handle: u64,
}

impl Drop for Tiles {
    fn drop(&mut self) {
        self.shared.ends.store(true, Ordering::Release);
        self.shared.wake.notify_all();
    }
}

impl Tiles {
    pub fn new(
        gpu: Arc<GpuContext>,
        registry: Arc<ViewportTextureRegistry>,
        sources: impl FnOnce() -> Box<dyn Sources> + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::at_most(gpu, registry, sources, usize::MAX)
    }

    /// `most`: pieces drawn in one go, even if the renderer has room for more (for tests).
    pub(super) fn at_most(
        gpu: Arc<GpuContext>,
        registry: Arc<ViewportTextureRegistry>,
        sources: impl FnOnce() -> Box<dyn Sources> + Send + 'static,
        most: usize,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let (of_thread, own) = (shared.clone(), registry.clone());
        std::thread::Builder::new()
            .name("bae-draw-canvas".into())
            .spawn(move || Worker::new(gpu, own, of_thread, sources(), most).run())?;
        Ok(Tiles {
            shared,
            registry,
            drawing: None,
            part: Part::All,
            revision: 0,
            view: View::default(),
            carried: None,
        })
    }

    /// Says what is to be seen. Costs next to nothing where that is as before.
    pub fn look_at(
        &mut self,
        stage: &Stage,
        (drawing, part): (&PrimPath, &Part),
        view: View,
        carried: Option<&Carried>,
    ) {
        let other = self.drawing.as_ref() != Some(drawing) || self.part != *part;
        let changed = other || self.revision != stage.revision();
        let carries = self.carried.as_ref() != carried;
        if !changed && !carries && self.view == view {
            return;
        }
        // (What gets larger is drawn anew, from the project.)
        let asks = carries && carried.is_some_and(|c| !c.is_rigid());
        let asks = asks || self.view.outline != view.outline;
        let project = (changed || asks).then(|| {
            let changes = stage.changes_since(self.revision).filter(|_| !other);
            let changes = changes.map(|all| all.flat_map(|e| e.changes.iter().cloned()).collect());
            (stage.reading_copy(), changes)
        });
        self.revision = stage.revision();
        (self.drawing, self.part) = (Some(drawing.clone()), part.clone());
        self.view = view;
        self.carried = carried.cloned();
        let mut request = self.shared.request.lock();
        let project = match (project, request.take()) {
            // The one before was not looked at yet.
            (Some((stage, new)), Some(before)) => {
                let earlier = match before.project {
                    _ if before.drawing != *drawing || before.part != *part => None,
                    Some((_, changes)) => changes,
                    None => Some(Vec::new()),
                };
                let all = earlier
                    .zip(new)
                    .map(|(mut all, new): (Vec<Change>, Vec<Change>)| {
                        all.extend(new);
                        all
                    });
                Some((stage, all))
            }
            (None, Some(before)) => before.project,
            (project, None) => project,
        };
        *request = Some(Request {
            drawing: drawing.clone(),
            part: part.clone(),
            project,
            view,
            carried: self.carried.clone(),
        });
        self.shared.rests.store(false, Ordering::Release);
        self.shared.wake.notify_all();
    }

    /// The squares there are for the view, those that stand in for others first.
    pub fn placed(&self) -> Vec<Placed> {
        self.shared.frames.fetch_add(1, Ordering::Relaxed);
        let shown = self.shared.shown.lock();
        let view = &self.view;
        let [first, last] = view.tiles();
        let mut out = Vec::new();
        let side = f64::from(TILE);
        let handle = |tile: &Tile| self.registry.display_handle(tile.id);
        let is_now = shown.now.scale == view.scale;
        let mut missing = Vec::new();
        for y in first[1]..=last[1] {
            for x in first[0]..=last[0] {
                let at = [x, y].map(|v| f64::from(v) * side);
                let at = [0, 1].map(|k| at[k] - view.origin[k] as f64);
                let tile = shown.now.tiles.get(&[x, y]).filter(|_| is_now);
                let within = [at[0], at[1], at[0] + side, at[1] + side];
                match tile.and_then(|t| handle(t)) {
                    Some(handle) => out.push(Placed {
                        at,
                        side,
                        within,
                        handle,
                    }),
                    None => missing.push(within),
                }
            }
        }
        let own = out.len();
        for set in [&shown.before, &shown.now] {
            if missing.is_empty() || set.tiles.is_empty() || set.scale == view.scale {
                continue;
            }
            let larger = view.scale / set.scale;
            for ([x, y], tile) in &set.tiles {
                let Some(handle) = handle(tile) else { continue };
                let at = [*x, *y].map(|v| f64::from(v) * side * larger);
                let at = [0, 1].map(|k| at[k] - view.origin[k] as f64);
                let own = Rect::new(at[0], at[1], at[0] + side * larger, at[1] + side * larger);
                for [x0, y0, x1, y1] in &missing {
                    let seen = own.intersect(Rect::new(*x0, *y0, *x1, *y1));
                    if seen.width() > 0.0 && seen.height() > 0.0 {
                        out.push(Placed {
                            at,
                            side: side * larger,
                            within: [seen.x0, seen.y0, seen.x1, seen.y1],
                            handle,
                        });
                    }
                }
            }
            break;
        }
        out.rotate_left(own);
        out
    }

    /// The pieces of the drawing and where they are, as they were a moment ago.
    pub fn units(&self) -> Arc<Units> {
        self.shared.units.lock().clone()
    }

    /// Whether all that is seen is there as it is now.
    #[cfg(test)]
    pub fn is_done(&self) -> bool {
        self.shared.rests.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------- the thread

struct Worker {
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    shared: Arc<Shared>,
    sources: Box<dyn Sources>,
    units: Units,
    /// The same with what is dragged: that is what is drawn.
    carrying: Option<Carrying>,
    /// What the renderer is told for a piece, by where its display list is in memory (which is
    /// kept with it: nothing else is there as long as it is).
    encoded: HashMap<usize, (Arc<VectorScene>, vello::Scene)>,
    drawing: Option<PrimPath>,
    view: View,
    /// When the zoom last changed.
    zoomed: Option<Instant>,
    /// Those that show something else than there is now.
    stale: HashSet<[i32; 2]>,
    /// Drawn again, until all that are seen are: what moves does not come apart.
    held: Vec<([i32; 2], Arc<Tile>)>,
    /// Not shown any more, and since which frame.
    retired: VecDeque<(u64, Arc<Tile>)>,
    count: usize,
    /// Pieces drawn in one go.
    most: usize,
    /// Drawn by the first use.
    draws: Option<Draws>,
}

struct Draws {
    vello: Arc<VelloRenderer>,
    /// What is drawn in several goes is in one of them and goes into the other with what comes
    /// next: that can blend with all that is under it.
    work: [Work; 2],
    pipeline: wgpu::RenderPipeline,
}

struct Work {
    view: wgpu::TextureView,
    binding: wgpu::BindGroup,
    shown: Option<ShownTexture>,
}

/// Pieces of the drawing for the processor: without a graphics card of its own a computer (a
/// remote desktop, a virtual one) has no other way.
struct Pieces<'p> {
    scenes: Vec<(&'p VectorScene, Affine)>,
    to: Affine,
}

impl VectorDraw for Pieces<'_> {
    fn encode(&self, scene: &mut vello::Scene, transform: Affine, viewport: Rect) {
        let to = transform * self.to;
        self.scenes
            .iter()
            .for_each(|(s, by)| encode(scene, s, to * *by, viewport));
    }

    fn draw_cpu(&self, ctx: &mut vello_cpu::RenderContext, transform: Affine) {
        let to = transform * self.to;
        let all = self.scenes.iter();
        all.for_each(|(s, by)| draw_cpu(ctx, s, to * *by));
    }
}

/// A square out of what was drawn. With `fs` its colors do not have their opacity in them yet.
const PUT: &str = "
@group(0) @binding(0) var work: texture_2d<f32>;
struct Out { @builtin(position) at: vec4f, @location(0) @interpolate(flat) by: vec2u }
@vertex fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Out {
    let p = vec2f(f32((v << 1u) & 2u), f32(v & 2u));
    return Out(vec4f(p * 2.0 - 1.0, 0.0, 1.0), vec2u(i % 4u, i / 4u) * 512u);
}
@fragment fn fs(in: Out) -> @location(0) vec4f {
    let c = textureLoad(work, vec2u(in.at.xy) + in.by, 0);
    return vec4f(c.rgb * c.a, c.a);
}
@fragment fn fs_ready(in: Out) -> @location(0) vec4f {
    return textureLoad(work, vec2u(in.at.xy) + in.by, 0);
}";

impl Draws {
    fn new(gpu: &Arc<GpuContext>) -> Option<Self> {
        let vello = match VelloRenderer::shared(gpu) {
            Ok(vello) => vello,
            Err(e) => {
                tracing::warn!("canvas: {e}");
                return None;
            }
        };
        let device = gpu.device();
        let texture = || {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("draw.canvas.work"),
                size: wgpu::Extent3d {
                    width: AT_ONCE[0] as u32 * TILE,
                    height: AT_ONCE[1] as u32 * TILE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: VELLO_FORMAT,
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("draw.canvas"),
            source: wgpu::ShaderSource::Wgsl(PUT.into()),
        });
        let ready = vello.backend() == VectorBackend::Cpu;
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("draw.canvas"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if ready { "fs_ready" } else { "fs" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: VELLO_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let work = [(); 2].map(|()| {
            let texture = texture();
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let binding = bind(device, &pipeline, &view);
            let shown = vello.shows(texture);
            Work {
                view,
                binding,
                shown,
            }
        });
        Some(Draws {
            vello,
            work,
            pipeline,
        })
    }
}

fn bind(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    work: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("draw.canvas"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(work),
        }],
    })
}

/// Squares beside each other that are drawn at once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Batch {
    first: [i32; 2],
    count: [i32; 2],
}

impl Batch {
    fn all(self) -> impl Iterator<Item = [i32; 2]> {
        let [x, y] = self.first;
        let [w, h] = self.count;
        (y..y + h).flat_map(move |y| (x..x + w).map(move |x| [x, y]))
    }

    /// In pixels.
    fn size(self) -> [u32; 2] {
        self.count.map(|v| v as u32 * TILE)
    }
}

impl Worker {
    fn new(
        gpu: Arc<GpuContext>,
        registry: Arc<ViewportTextureRegistry>,
        shared: Arc<Shared>,
        sources: Box<dyn Sources>,
        most: usize,
    ) -> Self {
        Worker {
            gpu,
            registry,
            shared,
            sources,
            units: Units::default(),
            carrying: None,
            encoded: HashMap::new(),
            drawing: None,
            view: View::default(),
            zoomed: None,
            stale: HashSet::new(),
            held: Vec::new(),
            retired: VecDeque::new(),
            count: 0,
            most,
            draws: None,
        }
    }

    fn run(mut self) {
        while !self.shared.ends.load(Ordering::Acquire) {
            let batch = self.next();
            // What changed is finished before something else is looked at, or a drag that never
            // rests would never be seen.
            let first = batch.is_some_and(|b| {
                b.all()
                    .any(|t| self.stale.contains(&t) && self.view.sees(t))
            });
            if !first && let Some(request) = self.wait(batch.is_none()) {
                self.take(request);
                continue;
            }
            if let Some(batch) = batch
                && !self.draw(batch)
            {
                // (The renderer is still being made, or this card has none.)
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// The next request, which it waits for if there is nothing to do.
    fn wait(&mut self, idle: bool) -> Option<Request> {
        let mut request = self.shared.request.lock();
        let rests = self.zoomed.map(|at| SETTLES.saturating_sub(at.elapsed()));
        if request.is_none() && idle && !self.shared.ends.load(Ordering::Acquire) {
            match rests {
                Some(rest) => _ = self.shared.wake.wait_for(&mut request, rest),
                None => {
                    self.shared.rests.store(true, Ordering::Release);
                    self.shared.wake.wait(&mut request);
                }
            }
        }
        if rests == Some(Duration::ZERO) {
            self.zoomed = None;
        }
        request.take()
    }

    fn take(&mut self, request: Request) {
        let Request {
            drawing,
            part,
            project,
            view,
            carried,
        } = request;
        let sources = self.sources.as_ref();
        let other = self.drawing.as_ref() != Some(&drawing);
        let other = self.units.show(part) || other;
        let mut changed = Changed::Nothing;
        let thin = view.outline.then(|| 1.0 / view.scale.max(1e-9));
        let again = self.units.show_wires(thin);
        if let Some((stage, changes)) = &project {
            let changes = changes.as_deref().filter(|_| !other && !again);
            changed = (self.units).follow(stage, &drawing, sources, changes);
            if changed != Changed::Nothing {
                *self.shared.units.lock() = Arc::new(self.units.clone());
            }
        }
        // (Another project under what is dragged: it is taken out of that again.)
        let is_new = changed != Changed::Nothing;
        let goes_on = |c: &Carrying| !is_new && carried.as_ref().is_some_and(|new| c.is_of(new));
        if let Some(ended) = self.carrying.take_if(|c| !goes_on(c)) {
            changed = changed.and(ended.ends());
        }
        if let Some(carried) = &carried {
            if self.carrying.is_none() {
                self.carrying = Carrying::new(&self.units, carried);
            }
            if let Some(carrying) = &mut self.carrying {
                let project = project
                    .as_ref()
                    .map(|(stage, _)| (stage, &drawing, sources));
                changed = changed.and(carrying.go(carried.by, project));
            }
        }
        self.changed(&changed, other);
        self.drawing = Some(drawing);
        let drawn = self.drawn().list();
        if self.encoded.len() > 2 * drawn.len() + 1000 {
            let all = drawn.iter().chain(self.units.list());
            let live: HashSet<usize> = all.map(place).collect();
            self.encoded.retain(|at, _| live.contains(at));
        }
        if view.scale != self.view.scale {
            let mut shown = self.shared.shown.lock();
            let shown = &mut *shown;
            // The one before stands in, if it has more to show than this one got.
            let seen = shown
                .now
                .tiles
                .keys()
                .filter(|t| self.view.sees(**t))
                .count();
            let [first, last] = self.view.tiles();
            let all = (last[0] - first[0] + 1) * (last[1] - first[1] + 1);
            let new = Set {
                scale: view.scale,
                ..Set::default()
            };
            let was = std::mem::replace(&mut shown.now, new);
            let gone = match seen * 2 >= all as usize || shown.before.tiles.is_empty() {
                true => std::mem::replace(&mut shown.before, was),
                false => was,
            };
            let now = self.shared.frames.load(Ordering::Relaxed);
            self.retired
                .extend(gone.tiles.into_values().map(|t| (now, t)));
            self.stale.clear();
            self.retired
                .extend(self.held.drain(..).map(|(_, t)| (now, t)));
            self.zoomed = (!shown.before.tiles.is_empty()).then(Instant::now);
        }
        self.view = view;
    }

    fn drawn(&self) -> &Units {
        let carrying = self.carrying.as_ref();
        carrying.map_or(&self.units, Carrying::units)
    }

    /// Marks the squares that are no longer as the drawing is.
    fn changed(&mut self, changed: &Changed, other: bool) {
        let mut shown = self.shared.shown.lock();
        if *changed == Changed::Nothing && !other {
            return;
        }
        let now = self.shared.frames.load(Ordering::Relaxed);
        let before = std::mem::take(&mut shown.before.tiles);
        self.retired.extend(before.into_values().map(|t| (now, t)));
        if other {
            let gone = std::mem::take(&mut shown.now.tiles);
            self.retired.extend(gone.into_values().map(|t| (now, t)));
            self.stale.clear();
            return;
        }
        let there = shown.now.tiles.keys();
        match changed {
            Changed::Everything | Changed::Nothing => self.stale.extend(there),
            Changed::Areas(areas) => {
                let side = f64::from(TILE) / shown.now.scale.max(1e-9);
                for area in areas {
                    let tile = |v: f64| (v / side).floor().clamp(-1e9, 1e9) as i32;
                    let (x0, x1) = (tile(area.x0), tile(area.x1));
                    let (y0, y1) = (tile(area.y0), tile(area.y1));
                    let inside =
                        |[x, y]: &&[i32; 2]| (x0..=x1).contains(x) && (y0..=y1).contains(y);
                    self.stale.extend(there.clone().filter(inside));
                }
            }
        }
    }

    /// What is to be drawn next: what is seen, from the middle on, then one square around it.
    fn next(&self) -> Option<Batch> {
        if self.drawing.is_none() || self.view.scale <= 0.0 {
            return None;
        }
        let shown = self.shared.shown.lock();
        let held: HashSet<[i32; 2]> = self.held.iter().map(|(at, _)| *at).collect();
        let to_do = |at: [i32; 2]| {
            !held.contains(&at) && (self.stale.contains(&at) || !shown.now.tiles.contains_key(&at))
        };
        let [first, last] = self.view.tiles();
        let middle = [0, 1].map(|k| f64::from(first[k] + last[k]) / 2.0);
        for around in [0, 1] {
            let (x0, x1) = (first[0] - around, last[0] + around);
            let (y0, y1) = (first[1] - around, last[1] + around);
            let all = (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| [x, y]));
            let far = |[x, y]: [i32; 2]| (f64::from(x) - middle[0]).hypot(f64::from(y) - middle[1]);
            let wanted = all.filter(|t| to_do(*t));
            let Some(from) = wanted.min_by(|a, b| far(*a).total_cmp(&far(*b))) else {
                continue;
            };
            // (While the zoom changes, only what stands in is shown.)
            if self.zoomed.is_some_and(|at| at.elapsed() < SETTLES) {
                return None;
            }
            // As many beside it as there are to do.
            let open =
                |x: i32, y: i32| (x0..=x1).contains(&x) && (y0..=y1).contains(&y) && to_do([x, y]);
            let across = (1..AT_ONCE[0])
                .take_while(|n| open(from[0] + n, from[1]))
                .count() as i32
                + 1;
            let down = (1..AT_ONCE[1])
                .take_while(|n| (0..across).all(|x| open(from[0] + x, from[1] + n)))
                .count() as i32
                + 1;
            return Some(Batch {
                first: from,
                count: [across, down],
            });
        }
        None
    }

    /// `false`: it cannot be drawn now.
    fn draw(&mut self, mut batch: Batch) -> bool {
        if self.draws.is_none() {
            self.draws = Draws::new(&self.gpu);
        }
        let Some(draws) = self.draws.take() else {
            return false;
        };
        let on_card = draws.vello.backend() == VectorBackend::Gpu;
        // No more than the renderer has room for: fewer squares, and if there is too much in one
        // square alone, several goes. (The processor draws any number of them.)
        let mut inside = self.inside(batch);
        let mut whole = on_card.then(|| self.scene(&inside, batch, None));
        let most = self.most;
        let too_much = |inside: &[Encoded], scene: &vello::Scene, batch: Batch| {
            inside.len() > most || !fits(scene, batch.size())
        };
        while whole
            .take_if(|scene| too_much(&inside, scene, batch))
            .is_some()
            && batch.count != [1, 1]
        {
            let k = usize::from(batch.count[0] == 1);
            batch.count[k] = (batch.count[k] / 2).max(1);
            inside = self.inside(batch);
            whole = Some(self.scene(&inside, batch, None));
        }
        let to = self.to(batch);
        let tiles: Vec<([i32; 2], Arc<Tile>)> = batch.all().map(|at| (at, self.tile())).collect();
        let size = batch.size();
        let mut left = inside.as_slice();
        let mut goes = 0;
        let mut binding = None;
        while goes == 0 || !left.is_empty() {
            let [work, before] = [goes, goes + 1].map(|i| &draws.work[i % 2]);
            let mut n = left.len();
            let drawn = if on_card {
                let [w, h] = size;
                let below = before.shown.as_ref().filter(|_| goes > 0);
                let scene = whole.take().unwrap_or_else(|| {
                    n = n.min(most);
                    loop {
                        let scene = self.scene(&left[..n], batch, below);
                        if n < 2 || fits(&scene, size) {
                            return scene;
                        }
                        n = n.div_ceil(2);
                    }
                });
                let done = draws.vello.render_into(&self.gpu, &scene, &work.view, w, h);
                done.map(|()| binding = Some(work.binding.clone()))
            } else {
                let scenes = left.iter();
                let scenes = scenes.map(|(at, by)| (&*self.encoded[at].0, *by)).collect();
                let area = IRect::new(0, 0, size[0] as i32, size[1] as i32);
                let all = Pieces { scenes, to };
                let image = draws.vello.render_region(&self.gpu, area, 1.0, &all);
                image.map(|i| {
                    binding = Some(bind(self.gpu.device(), &draws.pipeline, &i.view));
                })
            };
            left = &left[n..];
            goes += 1;
            if let Err(e) = drawn {
                tracing::warn!("canvas: {e}");
                self.draws = Some(draws);
                return false;
            }
        }
        if let Some(binding) = &binding {
            self.put(&draws.pipeline, binding, batch, &tiles);
        }
        self.draws = Some(draws);
        self.show(tiles);
        true
    }

    /// From the drawing to where `batch` is drawn.
    fn to(&self, batch: Batch) -> Affine {
        let [x, y] = batch.first.map(|v| f64::from(v) * f64::from(TILE));
        Affine::translate((-x, -y)) * Affine::scale(self.view.scale)
    }

    /// `units` as the renderer draws them, on what is there already.
    fn scene(&self, units: &[Encoded], batch: Batch, below: Option<&ShownTexture>) -> vello::Scene {
        let mut scene = vello::Scene::new();
        if let Some(below) = below {
            below.draw(&mut scene);
        }
        let to = self.to(batch);
        for (at, by) in units {
            scene.append(&self.encoded[at].1, Some(to * *by));
        }
        scene
    }

    /// The pieces in it, the lowest first; each is encoded from then on.
    fn inside(&mut self, batch: Batch) -> Vec<Encoded> {
        let side = f64::from(TILE) / self.view.scale;
        let [x, y] = batch.first.map(f64::from);
        let [w, h] = batch.count.map(f64::from);
        let area = Rect::new(x * side, y * side, (x + w) * side, (y + h) * side);
        let mut out = Vec::new();
        // (Not `drawn`: what is encoded is written beside it.)
        let drawn = self.carrying.as_ref().map_or(&self.units, |c| c.units());
        for i in drawn.within(area) {
            let unit = &drawn.list()[i as usize];
            let at = place(unit);
            self.encoded.entry(at).or_insert_with(|| {
                let mut scene = vello::Scene::new();
                let bounds = unit.by.inverse().transform_rect_bbox(unit.bounds);
                encode(&mut scene, &unit.scene, Affine::IDENTITY, bounds);
                (unit.scene.clone(), scene)
            });
            out.push((at, unit.by));
        }
        out
    }

    /// One nobody looks at any more, or a new one.
    fn tile(&mut self) -> Arc<Tile> {
        let now = self.shared.frames.load(Ordering::Relaxed);
        // (A window that is not drawn counts no frames.)
        let free = self
            .retired
            .front()
            .is_some_and(|(since, _)| now > since + 2);
        if free && let Some((_, tile)) = self.retired.pop_front() {
            return tile;
        }
        if self.count >= MOST_TILES {
            self.make_room(now);
        }
        self.count += 1;
        let texture = self.gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("draw.canvas.tile"),
            size: wgpu::Extent3d {
                width: TILE,
                height: TILE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: VELLO_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let id = self.registry.create("draw.canvas");
        let filter = match self.view.squares {
            true => wgpu::FilterMode::Nearest,
            false => wgpu::FilterMode::Linear,
        };
        if let Err(e) = self.registry.publish(id, &texture, filter) {
            tracing::warn!("canvas: {e}");
        }
        Arc::new(Tile {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            id,
            registry: self.registry.clone(),
        })
    }

    /// Lets go of the squares farthest from what is seen.
    fn make_room(&mut self, now: u64) {
        let mut shown = self.shared.shown.lock();
        let [first, last] = self.view.tiles();
        let far = |[x, y]: [i32; 2]| {
            let out = |v: i32, a: i32, b: i32| (a - v).max(v - b).max(0);
            out(x, first[0], last[0]).max(out(y, first[1], last[1]))
        };
        let mut unseen: Vec<[i32; 2]> = shown
            .now
            .tiles
            .keys()
            .copied()
            .filter(|t| far(*t) > 1)
            .collect();
        unseen.sort_by_key(|t| std::cmp::Reverse(far(*t)));
        for at in unseen.into_iter().take(MOST_TILES / 4) {
            self.retired
                .extend(shown.now.tiles.remove(&at).map(|t| (now, t)));
            self.stale.remove(&at);
        }
        drop(shown);
        // (Those are used again; what is more than that goes.)
        while self.count > MOST_TILES && self.retired.len() > 16 {
            let gone = self
                .retired
                .front()
                .is_some_and(|(since, _)| now > since + 2);
            if !gone {
                break;
            }
            self.retired.pop_front();
            self.count -= 1;
        }
    }

    fn put(
        &self,
        pipeline: &wgpu::RenderPipeline,
        binding: &wgpu::BindGroup,
        batch: Batch,
        tiles: &[([i32; 2], Arc<Tile>)],
    ) {
        let mut encoder = self
            .gpu
            .device()
            .create_command_encoder(&Default::default());
        for ([x, y], tile) in tiles {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("draw.canvas"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &tile.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, binding, &[]);
            let which = (y - batch.first[1]) * AT_ONCE[0] + (x - batch.first[0]);
            pass.draw(0..3, which as u32..which as u32 + 1);
        }
        self.gpu.queue().submit([encoder.finish()]);
    }

    fn show(&mut self, tiles: Vec<([i32; 2], Arc<Tile>)>) {
        let now = self.shared.frames.load(Ordering::Relaxed);
        let mut shown = self.shared.shown.lock();
        for (at, tile) in tiles {
            match self.stale.contains(&at) && shown.now.tiles.contains_key(&at) {
                true => self.held.push((at, tile)),
                false => {
                    self.stale.remove(&at);
                    let was = shown.now.tiles.insert(at, tile);
                    self.retired.extend(was.map(|t| (now, t)));
                }
            }
        }
        let held = &self.held;
        let open = |at: &[i32; 2]| self.view.sees(*at) && !held.iter().any(|(h, _)| h == at);
        if !self.stale.iter().any(open) {
            for (at, tile) in self.held.drain(..) {
                self.stale.remove(&at);
                let was = shown.now.tiles.insert(at, tile);
                self.retired.extend(was.map(|t| (now, t)));
            }
        }
        // Nothing has to stand in any more.
        let [first, last] = self.view.tiles();
        let mut seen = (first[1]..=last[1]).flat_map(|y| (first[0]..=last[0]).map(move |x| [x, y]));
        if seen.all(|at| shown.now.tiles.contains_key(&at)) {
            let before = std::mem::take(&mut shown.before.tiles);
            self.retired.extend(before.into_values().map(|t| (now, t)));
        }
        drop(shown);
        bae_gpu::warm_up::request_redraw();
    }
}

/// A piece as it is encoded ([`Worker::encoded`]), and where that is dragged to.
type Encoded = (usize, Affine);

fn place(unit: &Unit) -> usize {
    Arc::as_ptr(&unit.scene).addr()
}

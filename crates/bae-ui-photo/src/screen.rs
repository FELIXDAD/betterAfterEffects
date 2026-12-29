//! The canvas drawn by the graphics card: tiles of the layers are on it, and it puts together
//! what is seen, with the strokes that are being painted. What is stored is made by the processor
//! (`bae_photo::compose`); this is for looking only, and the same but for a level here and there.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak, mpsc};
use std::time::{Duration, Instant};

use bae_blocks::Blocks;
use bae_gpu::viewport::{ViewportTextureId, ViewportTextureRegistry};
use bae_gpu::{GpuContext, WarmUp, wgpu};
use bae_media::memory;
use bae_model::{BlockName, PrimPath, Tiles};
use bae_photo::blend::Mode;
use bae_photo::brush::{Dab, Tip};
use bae_photo::commands::{Painter, Prints};
use bae_photo::compose::Plan;
use bae_photo::compose::steps::{self, Channel, Kind, Look, Part, Step};
use bae_photo::paint::Paint;
use bae_photo::select::Selection;
use bae_photo::tiles::SIDE;
use bytemuck::{Pod, Zeroable};
use egui::{Rect, TextureId, pos2, vec2};
use parking_lot::Mutex;
use rustc_hash::FxHasher;
use wgpu::util::DeviceExt as _;

use crate::pictures::Key;

/// Tiles in one of the four textures the shader knows.
const SHEET: u32 = 1024;
const SHEETS: usize = 4;
/// Bytes of layers' tiles on the card at most, where there is room for them ([`share`]).
const MOST: u64 = 1 << 30;
/// How long an answer of [`share`] counts.
const LOOK_AGAIN: Duration = Duration::from_millis(500);
/// Words of a tile of ink: two pixels each.
const INK: u64 = 256 * 128;
/// So many tiles are read from the store at a time, and sent to the card in a frame.
const LOADING: usize = 48;
const SENDING: usize = 64;
const NOTHING: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct RawStep {
    kind: u32,
    mode: u32,
    fill: f32,
    opacity: f32,
    slot: u32,
    inks: u32,
    ink_count: u32,
    masked: u32,
    corner: [i32; 2],
    end: [i32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct RawJob {
    first: u32,
    count: u32,
    to: [u32; 2],
    at: [i32; 2],
    pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct RawStroke {
    color: [f32; 4],
    opacity: f32,
    mode: u32,
    how: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct RawTip {
    core: f32,
    fade: f32,
    reach: f32,
    roundness: f32,
    turn: [f32; 2],
    pad: [f32; 2],
    inside: [i32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct RawDab {
    at: [f32; 2],
    radius: f32,
    flow: f32,
    most: f32,
    rim: f32,
    pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct RawPrint {
    slot: u32,
    fresh: u32,
    corner: [i32; 2],
    first: u32,
    count: u32,
    pad: [u32; 2],
}

/// What the ink of a stroke does ([`bae_photo::paint::Stroke`]), for the screen.
#[derive(Clone, Copy, Debug)]
pub struct Paints {
    /// Red, green and blue; of a mask how light it is.
    pub color: [f32; 3],
    pub opacity: f32,
    pub mode: u32,
    pub erases: bool,
    pub keeps_alpha: bool,
}

/// A stroke that is not on the card's tiles yet.
struct Stroke {
    id: u64,
    to: PrimPath,
    paints: Paints,
    tip: Tip,
    /// All it printed, in the layer's own pixels.
    dabs: Vec<Dab>,
    /// The canvas in the layer's pixels: from and to.
    within: [i32; 4],
    /// It leaves ink there only; and where the layer's pixels begin.
    only: Option<(Arc<Selection>, [i32; 2])>,
    /// The tiles where it printed, at the level it is seen from; of so many of `dabs`.
    touches: HashSet<[i32; 2]>,
    touched: usize,
    /// Where the ink of a tile is.
    ink: HashMap<[i32; 2], Ink>,
    /// The layer without it, and with it as soon as that is made.
    before: Arc<Tiles>,
    after: Option<Arc<Tiles>>,
    /// The project has it.
    landed: bool,
}

#[derive(Clone, Copy, Debug)]
struct Ink {
    slot: u32,
    /// So many of the stroke's prints were looked at, and so many of them are in it.
    until: usize,
    count: usize,
}

enum Only {
    All,
    Nothing,
    Some(u32),
}

/// What a frame has to do.
struct Work<'w> {
    encoder: &'w mut wgpu::CommandEncoder,
    prints: Vec<RawPrint>,
    dabs: Vec<RawDab>,
    /// Which stroke each of `prints` is of.
    of: Vec<usize>,
    wanted: Vec<Want>,
    /// The layers whose strokes are still needed.
    pending: HashSet<PrimPath>,
}

/// A tile that is not on the card.
struct Want {
    key: u64,
    pixels: Pixels,
    tile: [i32; 2],
}

enum Pixels {
    Of(Arc<Tiles>, Kind),
    /// How much is selected, in the pixels of a layer that begin there.
    Selected(Arc<Selection>, [i32; 2]),
}

/// The sheets of a [`Pool`], for who asks for their memory while nothing is drawn.
struct Sheets(Mutex<Held>);

struct Held {
    sheets: Vec<wgpu::Texture>,
    drawn: Instant,
    /// They are no more: nobody has told the pool yet.
    gone: bool,
}

/// What was drawn so long ago is not being looked at, or does not change.
const RESTS: Duration = Duration::from_secs(2);

impl memory::GivesWay for Sheets {
    fn give_way(&self) {
        let mut held = self.0.lock();
        if held.drawn.elapsed() < RESTS || held.sheets.is_empty() {
            return;
        }
        // (What is seen is a picture of its own, and stays.)
        held.sheets.drain(..).for_each(|sheet| sheet.destroy());
        held.gone = true;
        tracing::info!("the canvas rests: its memory of the graphics card is given back");
    }
}

/// The tiles of layers on the card.
struct Pool {
    held: Arc<Sheets>,
    format: wgpu::TextureFormat,
    sheets: Vec<wgpu::Texture>,
    /// Where each is, and in which frame it was used last.
    slots: HashMap<u64, (u32, u64)>,
    free: Vec<u32>,
    /// How many a sheet can have.
    sheet_most: u32,
    /// Bytes that all of them may take.
    limit: u64,
}

struct Loaded {
    key: u64,
    format: wgpu::TextureFormat,
    bytes: Vec<u8>,
    missing: Vec<BlockName>,
}

struct Pipes {
    together: wgpu::ComputePipeline,
    print: wgpu::ComputePipeline,
}

/// What is shown: tiles side by side, each where it is in the document, wrapped around.
struct Shown {
    id: ViewportTextureId,
    #[cfg_attr(not(test), expect(dead_code, reason = "the view keeps it"))]
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    across: [u32; 2],
    level: u32,
    /// What is in each place: which tile, and what it was made of.
    places: HashMap<[u32; 2], ([i32; 2], u64)>,
}

impl Shown {
    fn new(
        gpu: &GpuContext,
        registry: &ViewportTextureRegistry,
        across: [u32; 2],
        level: u32,
    ) -> Self {
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("photo.shown"),
            size: wgpu::Extent3d {
                width: across[0] * SIDE_,
                height: across[1] * SIDE_,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let id = registry.create("photo.canvas");
        let filter = match level {
            0 => wgpu::FilterMode::Nearest,
            _ => wgpu::FilterMode::Linear,
        };
        if let Err(error) = registry.publish(id, &texture, filter) {
            tracing::warn!("the canvas cannot be shown: {error}");
        }
        Shown {
            id,
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            across,
            level,
            places: HashMap::new(),
        }
    }

    fn place(&self, at: [i32; 2]) -> [u32; 2] {
        [0, 1].map(|i| at[i].rem_euclid(self.across[i] as i32) as u32)
    }
}

const SIDE_: u32 = SIDE as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drew {
    All,
    /// There is no room on the card for so many tiles: from farther off there are fewer.
    TooMuch,
    /// It cannot, or not yet: the processor draws.
    No,
}

/// What is seen in a frame.
pub struct Seen<'s> {
    pub plan: &'s Arc<Plan>,
    pub level: u32,
    /// The tiles, the ones in the middle first.
    pub tiles: &'s [[i32; 2]],
}

/// A plan, and the level and the tiles it was seen at.
type Last = (Arc<Plan>, u32, Vec<[i32; 2]>);

pub struct Card {
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    pipes: Arc<OnceLock<Pipes>>,
    pool: Pool,
    /// When [`Pool::limit`] was asked for.
    looked: Option<Instant>,
    now: Option<Shown>,
    /// From another distance, until all of `now` is there.
    before: Option<Shown>,
    ink: Option<wgpu::Buffer>,
    ink_free: Vec<u32>,
    ink_room: u32,
    strokes: Vec<Stroke>,
    /// So many strokes there were.
    begun: u64,
    frame: u64,
    /// The plan and the tiles of the last frame: where they are the same only strokes make
    /// something new.
    last: Option<Last>,
    /// Where there was no room for all.
    too_near: Option<Last>,
    /// Not all that was seen in the last frame is there as it is.
    lacks: bool,
    loading: HashSet<u64>,
    loads: (mpsc::Sender<Loaded>, mpsc::Receiver<Loaded>),
    /// Those that were made without pixels that are on their way; `true`: some came.
    waits: HashMap<u64, Arc<AtomicBool>>,
}

/// What the tiles may take now, of which there are `held` bytes: what the rest of BAE and the other
/// programs leave on the card, by the limit that all of BAE goes by (`bae_media::memory`). 0: the
/// processor draws.
fn share(held: u64) -> u64 {
    let most = memory::scaled(MOST);
    memory::room_for_pictures(held, 0).map_or(most, |room| room.min(most))
}

impl Drop for Card {
    fn drop(&mut self) {
        self.leave();
    }
}

/// A part of a step, as the shader finds it.
#[derive(Default)]
struct Found {
    slot: u32,
    /// Its ink: where, and which stroke.
    inks: Vec<[u32; 4]>,
    /// Goes into the stamp: what is in the slot and how much ink.
    what: Vec<u64>,
}

impl Card {
    pub fn new(
        gpu: Arc<GpuContext>,
        registry: Arc<ViewportTextureRegistry>,
        shaders: &Shaders,
    ) -> Self {
        let pipes = shaders.of(&gpu);
        if pipes.get().is_none() {
            // (It takes a moment on Windows; the processor draws until then.)
            let (device, to) = (gpu.device().clone(), pipes.clone());
            rayon::spawn(move || _ = to.get_or_init(|| Pipes::new(&device)));
        }
        let sheet_most = SHEET.min(gpu.limits().max_texture_array_layers);
        let held = Arc::new(Sheets(Mutex::new(Held {
            sheets: Vec::new(),
            drawn: Instant::now(),
            gone: false,
        })));
        let holder: Weak<Sheets> = Arc::downgrade(&held);
        memory::holds(holder);
        Card {
            gpu,
            registry,
            pipes,
            pool: Pool {
                held,
                format: wgpu::TextureFormat::Rgba8Unorm,
                sheets: Vec::new(),
                slots: HashMap::new(),
                free: Vec::new(),
                sheet_most,
                limit: 0,
            },
            looked: None,
            now: None,
            before: None,
            ink: None,
            ink_free: Vec::new(),
            ink_room: 0,
            strokes: Vec::new(),
            begun: 0,
            frame: 0,
            last: None,
            too_near: None,
            lacks: true,
            loading: HashSet::new(),
            loads: mpsc::channel(),
            waits: HashMap::new(),
        }
    }

    // ---- strokes

    /// A stroke that has not begun is shown from now on; what it prints is for [`Card::print`].
    pub fn begin(&mut self, painter: &Painter) -> Prints {
        let stroke = painter.stroke();
        let (mode, erases) = match &stroke.paint {
            Paint::Color(_, mode) => (*mode, false),
            Paint::Nothing => (Mode::Normal, true),
        };
        let within = painter.within();
        let paints = Paints {
            color: painter.color(),
            opacity: stroke.opacity,
            mode: mode as u32,
            erases,
            keeps_alpha: stroke.keeps_alpha,
        };
        self.begun += 1;
        self.strokes.push(Stroke {
            id: self.begun,
            to: painter.to().clone(),
            paints,
            tip: painter.tip(),
            dabs: Vec::new(),
            within: [within.from[0], within.from[1], within.to[0], within.to[1]],
            only: painter.only().map(|(only, at)| (only.clone(), at)),
            touches: HashSet::new(),
            touched: 0,
            ink: HashMap::new(),
            before: Arc::new(painter.tiles()),
            after: None,
            landed: false,
        });
        painter.prints()
    }

    /// More prints of the last one that was begun.
    pub fn print(&mut self, dabs: Vec<Dab>) {
        if let Some(stroke) = self.strokes.last_mut() {
            stroke.dabs.extend(dabs);
        }
    }

    /// The last one that was begun is not painted after all.
    pub fn forget(&mut self) {
        if let Some(mut stroke) = self.strokes.pop() {
            self.ink_free
                .extend(stroke.ink.drain().map(|(_, ink)| ink.slot));
            self.last = None;
        }
    }

    /// The first on `to` that has not been stored yet is: with it the layer is `after`.
    pub fn stored(&mut self, to: &PrimPath, after: Arc<Tiles>) {
        let mut open = self.strokes.iter_mut().filter(|s| s.to == *to);
        if let Some(stroke) = open.find(|s| s.after.is_none()) {
            stroke.after = Some(after);
        }
    }

    /// The first on `to` that the project did not have has come to it, or will never.
    pub fn landed(&mut self, to: &PrimPath) {
        let mut open = self.strokes.iter_mut().filter(|s| s.to == *to);
        if let Some(stroke) = open.find(|s| !s.landed) {
            stroke.landed = true;
        }
    }

    // ---- what is seen

    /// Goes by what there is room for now.
    fn keep_to_share(&mut self) {
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK_AGAIN) {
            self.looked = Some(Instant::now());
            self.keep_to(share(self.pool.held()));
        }
    }

    /// The tiles take so many bytes at most. Where that is less than they have, they are gone, and
    /// those that are seen come again, as many as fit.
    fn keep_to(&mut self, limit: u64) {
        let held = self.pool.held();
        if limit != self.pool.limit {
            self.too_near = None;
        }
        self.pool.limit = limit;
        // (A stroke goes on with what it has. A little over it is no matter: it is not to go to and
        // fro.)
        if held <= limit + limit / 8 || !self.strokes.is_empty() {
            return;
        }
        tracing::info!(
            "the canvas gives back {} MB of the graphics card's memory",
            held.saturating_sub(limit) >> 20
        );
        self.pool.clear();
        self.last = None;
    }

    /// The same, whatever others leave: from now on.
    #[cfg(test)]
    pub fn allow(&mut self, bytes: u64) {
        self.looked = Some(Instant::now() + Duration::from_secs(3600));
        self.keep_to(bytes);
    }

    #[cfg(test)]
    pub fn held(&self) -> u64 {
        self.pool.held()
    }

    /// It was drawn last so long ago, and somebody needs the memory.
    #[cfg(test)]
    pub fn rests(&self, for_: Duration) {
        self.pool.held.0.lock().drawn = Instant::now().checked_sub(for_).unwrap();
        memory::GivesWay::give_way(&*self.pool.held);
    }

    /// Makes what is seen and is another one now.
    pub fn draw(&mut self, ctx: &egui::Context, blocks: &Blocks, seen: &Seen<'_>) -> Drew {
        let Some(pipes) = self.pipes.clone().get().map(|_| self.pipes.clone()) else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return Drew::No;
        };
        if self.pool.is_gone() {
            self.pool.clear();
            self.last = None;
        }
        self.keep_to_share();
        let same = |last: &Option<Last>| {
            last.as_ref().is_some_and(|(plan, level, tiles)| {
                Arc::ptr_eq(plan, seen.plan) && *level == seen.level && tiles == seen.tiles
            })
        };
        if same(&self.too_near) {
            return Drew::TooMuch;
        }
        let same = same(&self.last);
        // (Half a float has eleven bits: where the card has whole words, 16 bits stay 16.)
        let words = wgpu::Features::TEXTURE_FORMAT_16BIT_NORM;
        let format = match seen.plan.info.depth {
            8 => wgpu::TextureFormat::Rgba8Unorm,
            16 if self.gpu.features().contains(words) => wgpu::TextureFormat::Rgba16Unorm,
            _ => wgpu::TextureFormat::Rgba16Float,
        };
        if self.pool.format != format {
            self.pool.clear();
            self.pool.format = format;
        }
        if !same && self.count(seen) > self.pool.most() {
            self.too_near = Some((seen.plan.clone(), seen.level, seen.tiles.to_vec()));
            return Drew::TooMuch;
        }
        let other = |(plan, ..): &Last| plan.info.path != seen.plan.info.path;
        if self.last.as_ref().is_some_and(other) {
            // (Nothing of the document before is in this one.)
            self.leave();
        }
        self.frame_for(seen);
        let mut encoder = self
            .gpu
            .device()
            .create_command_encoder(&Default::default());
        let arrived = self.take(ctx, blocks);
        // (`last` is none where there is a new frame for it.)
        let all = !same || arrived || self.lacks || self.last.is_none();
        self.touch(seen.level);
        let inked = |of: &PrimPath, tile: [i32; 2]| {
            let mut on = self.strokes.iter().filter(|s| s.to == *of);
            on.any(|s| s.touches.contains(&tile))
        };
        let mut work: Vec<([i32; 2], Vec<Step>)> = Vec::new();
        // (Nothing is another one: nothing is looked at.)
        let quiet = !all && self.strokes.is_empty();
        for at in seen.tiles.iter().filter(|_| !quiet) {
            // (While only a stroke goes on: the tiles that have some of it.)
            let Some(steps) = seen.plan.steps(*at, seen.level, &inked) else {
                return Drew::No;
            };
            let part = |step: &Step| matches!(step, Step::Pixels(p, _) | Step::MaskPart(p) if inked(&p.of, p.tile));
            if all || steps.iter().any(part) {
                work.push((*at, steps));
            }
        }
        self.frame += u64::from(!quiet);
        self.lacks = false;
        let (mut raw_steps, mut raw_inks, mut jobs) = (Vec::new(), Vec::new(), Vec::new());
        let mut todo = Work {
            encoder: &mut encoder,
            prints: Vec::new(),
            dabs: Vec::new(),
            of: Vec::new(),
            wanted: Vec::new(),
            pending: HashSet::new(),
        };
        for (at, steps) in work {
            let begins = (raw_steps.len(), raw_inks.len());
            let mut stamp = FxHasher::default();
            let mut whole = true;
            for step in &steps {
                let mut raw = raw(step);
                if let Step::Pixels(part, _) | Step::MaskPart(part) = step {
                    let kind = match step {
                        Step::MaskPart(_) => Kind::Mask(part.soft),
                        _ => Kind::Layer,
                    };
                    match self.find(part, kind, seen, &mut todo) {
                        Some(found) => {
                            raw.slot = found.slot;
                            raw.inks = raw_inks.len() as u32;
                            raw.ink_count = found.inks.len() as u32;
                            raw_inks.extend(found.inks);
                            found.what.hash(&mut stamp);
                        }
                        None => whole = false,
                    }
                }
                let mut hashed = raw;
                hashed.inks = 0;
                bytemuck::bytes_of(&hashed).hash(&mut stamp);
                raw_steps.push(raw);
            }
            let stamp = stamp.finish();
            let shown = self.now.as_mut().expect("made for this frame");
            let place = shown.place(at);
            let is_there = shown.places.get(&place) == Some(&(at, stamp));
            if !whole || is_there {
                self.lacks |= !whole;
                raw_steps.truncate(begins.0);
                raw_inks.truncate(begins.1);
                continue;
            }
            shown.places.insert(place, (at, stamp));
            jobs.push(RawJob {
                first: begins.0 as u32,
                count: (raw_steps.len() - begins.0) as u32,
                to: place.map(|v| v * SIDE_),
                at: at.map(|v| v * SIDE_ as i32),
                pad: [0; 2],
            });
        }
        self.load(ctx, blocks, seen, std::mem::take(&mut todo.wanted));
        let pending = std::mem::take(&mut todo.pending);
        if let Some(pipes) = pipes.get() {
            self.print_ink(pipes, todo);
            if !jobs.is_empty() {
                let lists = (&raw_steps[..], &raw_inks[..], &jobs[..]);
                self.put_together(pipes, &mut encoder, seen, lists);
            }
        }
        if !quiet {
            self.gpu.queue().submit([encoder.finish()]);
        }
        self.settle(&pending);
        self.last = Some((seen.plan.clone(), seen.level, seen.tiles.to_vec()));
        let now = self
            .now
            .as_ref()
            .and_then(|now| self.registry.display_handle(now.id));
        if now.is_none() {
            // (The window knows a new texture from the next frame on.)
            ctx.request_repaint();
        } else if !self.lacks
            && let Some(before) = self.before.take()
        {
            self.registry.remove(before.id);
        }
        Drew::All
    }

    /// How many tiles of layers are seen.
    fn count(&self, seen: &Seen<'_>) -> u64 {
        let none = |_: &PrimPath, _: [i32; 2]| false;
        let of = |at: &[i32; 2]| seen.plan.steps(*at, seen.level, &none).unwrap_or_default();
        let part = |step: &Step| matches!(step, Step::Pixels(..) | Step::MaskPart(_));
        let tiles = seen.tiles.iter().flat_map(of);
        tiles.filter(part).count() as u64
    }

    fn leave(&mut self) {
        for shown in [self.now.take(), self.before.take()].into_iter().flatten() {
            self.registry.remove(shown.id);
        }
    }

    /// Room for what is seen from this distance.
    fn frame_for(&mut self, seen: &Seen<'_>) {
        let across = [0, 1].map(|i| {
            let all = seen.tiles.iter().map(|at| at[i]);
            let (least, most) = (all.clone().min().unwrap_or(0), all.max().unwrap_or(0));
            (most - least + 1) as u32
        });
        let fits = |shown: &Shown| {
            shown.level == seen.level && (0..2).all(|i| shown.across[i] >= across[i])
        };
        if self.now.as_ref().is_some_and(fits) {
            return;
        }
        if let Some(before) = self.before.take() {
            self.registry.remove(before.id);
        }
        // (One more each way: when it is moved one comes in before another is gone.)
        let across = across.map(|n| n + 1);
        let new = Shown::new(&self.gpu, &self.registry, across, seen.level);
        self.before = self.now.replace(new);
        self.last = None;
    }

    /// What was read from the store goes on the card.
    fn take(&mut self, ctx: &egui::Context, blocks: &Blocks) -> bool {
        let mut arrived = false;
        let some: Vec<Loaded> = self.loads.1.try_iter().take(SENDING).collect();
        if some.len() == SENDING {
            // (There may be more.)
            ctx.request_repaint();
        }
        for loaded in some {
            arrived = true;
            self.loading.remove(&loaded.key);
            if loaded.format != self.pool.format {
                continue;
            }
            self.waits.remove(&loaded.key);
            if !loaded.missing.is_empty() {
                let some = Arc::new(AtomicBool::new(false));
                let (ctx, came) = (ctx.clone(), some.clone());
                blocks.want(&loaded.missing, move || {
                    came.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                });
                self.waits.insert(loaded.key, some);
            }
            let slot = match self.pool.slots.get(&loaded.key) {
                Some((slot, _)) => *slot,
                None => match self.pool.room(&self.gpu, self.frame) {
                    Some(slot) => slot,
                    None => continue,
                },
            };
            self.pool.slots.insert(loaded.key, (slot, self.frame));
            self.pool.send(&self.gpu, slot, &loaded.bytes);
        }
        if self.waits.values().any(|came| came.load(Ordering::Relaxed)) {
            arrived = true;
        }
        arrived
    }

    /// The tiles where strokes printed since the last frame.
    fn touch(&mut self, level: u32) {
        let other = self
            .now
            .as_ref()
            .is_none_or(|now| self.last.as_ref().is_none_or(|l| l.1 != now.level));
        for stroke in &mut self.strokes {
            if other {
                self.ink_free
                    .extend(stroke.ink.drain().map(|(_, ink)| ink.slot));
                stroke.touches.clear();
                stroke.touched = 0;
            }
            for dab in &stroke.dabs[stroke.touched..] {
                for tile in tiles_of(&stroke.tip, &nearer(dab, level), level, stroke.within) {
                    stroke.touches.insert(tile);
                }
            }
            stroke.touched = stroke.dabs.len();
        }
    }

    /// Where the pixels of `part` are on the card, and the ink that goes on them. `None`: they
    /// are on their way.
    fn find(
        &mut self,
        part: &Part,
        kind: Kind,
        seen: &Seen<'_>,
        work: &mut Work<'_>,
    ) -> Option<Found> {
        let on: Vec<usize> = (self.strokes.iter().enumerate())
            .filter(|(_, s)| s.to == part.of)
            .map(|(n, _)| n)
            .collect();
        // The layer as it is, or as it was before the last strokes, with those on it: the best
        // that is on the card.
        let mut choices: Vec<(Arc<Tiles>, usize)> = Vec::new();
        if on.iter().all(|n| self.strokes[*n].landed) {
            choices.push((part.tiles.clone(), on.len()));
        }
        let stored = on.iter().map_while(|n| self.strokes[*n].after.clone());
        let stored: Vec<Arc<Tiles>> = stored.collect();
        for (n, after) in stored.into_iter().enumerate().rev() {
            choices.push((after, n + 1));
        }
        if let Some(first) = on.first() {
            choices.push((self.strokes[*first].before.clone(), 0));
        }
        let last = choices.len() - 1;
        for (n, (tiles, inks)) in choices.into_iter().enumerate() {
            let key = steps::key(&tiles, kind, part.tile, seen.level);
            let key = key.map(|key| key ^ (seen.plan.info.mode as u64).wrapping_mul(0x9e37_79b9));
            let slot = match key {
                None => Some(NOTHING),
                Some(key) => {
                    let came = self.waits.get(&key);
                    let again = came.is_some_and(|came| came.load(Ordering::Relaxed));
                    if again {
                        self.waits.remove(&key);
                    }
                    let there = self.pool.slots.get_mut(&key).map(|(slot, used)| {
                        *used = self.frame;
                        *slot
                    });
                    if again || there.is_none() && (n == 0 || n == last) {
                        work.wanted.push(Want {
                            key,
                            pixels: Pixels::Of(tiles, kind),
                            tile: part.tile,
                        });
                    }
                    there
                }
            };
            let Some(slot) = slot else { continue };
            if n > 0 {
                work.pending.insert(part.of.clone());
            }
            let mut found = Found {
                slot,
                inks: Vec::new(),
                what: vec![key.unwrap_or_default()],
            };
            for n in &on[inks..] {
                if self.strokes[*n].touches.contains(&part.tile) {
                    let only = match self.only(*n, part.tile, seen.level, work)? {
                        Only::Nothing => continue,
                        Only::All => NOTHING,
                        Only::Some(slot) => slot,
                    };
                    let ink = self.ink(*n, part.tile, seen.level, work)?;
                    found.inks.push([ink.slot, *n as u32, only, 0]);
                    found.what.extend([self.strokes[*n].id, ink.count as u64]);
                }
            }
            return Some(found);
        }
        None
    }

    /// Where in a tile a stroke may leave ink. `None`: that is on its way to the card.
    fn only(&mut self, n: usize, tile: [i32; 2], level: u32, work: &mut Work<'_>) -> Option<Only> {
        let stroke = &self.strokes[n];
        let Some((selection, at)) = &stroke.only else {
            return Some(Only::All);
        };
        let mut all = steps::inside(tile, level).map(|(tile, _)| tile);
        let some = |tile| selection.is_whole(tile, *at);
        if all.all(some) {
            return Some(Only::All);
        }
        let mut hasher = FxHasher::default();
        (stroke.id, tile, level, "selected").hash(&mut hasher);
        let key = hasher.finish();
        if let Some((slot, used)) = self.pool.slots.get_mut(&key) {
            *used = self.frame;
            return Some(Only::Some(*slot));
        }
        if steps::inside(tile, level).all(|(tile, _)| selection.ink(tile, *at).is_none()) {
            return Some(Only::Nothing);
        }
        work.wanted.push(Want {
            key,
            pixels: Pixels::Selected(selection.clone(), *at),
            tile,
        });
        None
    }

    /// The ink of a stroke in a tile, with all that it printed there. `None`: there is no room.
    fn ink(
        &mut self,
        stroke: usize,
        tile: [i32; 2],
        level: u32,
        work: &mut Work<'_>,
    ) -> Option<Ink> {
        let there = self.strokes[stroke].ink.get(&tile).copied();
        let fresh = there.is_none();
        let mut ink = match there {
            Some(ink) => ink,
            None => Ink {
                slot: self.ink_slot(work.encoder)?,
                until: 0,
                count: 0,
            },
        };
        let of = &mut self.strokes[stroke];
        let first = work.dabs.len();
        for dab in &of.dabs[ink.until..] {
            let dab = nearer(dab, level);
            if tiles_of(&of.tip, &dab, level, of.within).any(|t| t == tile) {
                work.dabs.push(RawDab {
                    at: dab.at,
                    radius: dab.radius,
                    flow: dab.flow,
                    most: dab.most,
                    rim: of.tip.rim(dab.radius).unwrap_or(0.0),
                    pad: [0.0; 2],
                });
            }
        }
        let count = work.dabs.len() - first;
        ink.until = of.dabs.len();
        ink.count += count;
        of.ink.insert(tile, ink);
        if count > 0 || fresh {
            work.of.push(stroke);
            work.prints.push(RawPrint {
                slot: ink.slot,
                fresh: u32::from(fresh),
                corner: tile.map(|v| v * SIDE_ as i32),
                first: first as u32,
                count: count as u32,
                pad: [0; 2],
            });
        }
        Some(ink)
    }

    fn ink_slot(&mut self, encoder: &mut wgpu::CommandEncoder) -> Option<u32> {
        if let Some(slot) = self.ink_free.pop() {
            return Some(slot);
        }
        let limits = self.gpu.limits();
        let most = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let most = (most / (INK * 4)).min(2048) as u32;
        let room = (self.ink_room * 2).clamp(64, most.max(64));
        if room <= self.ink_room || room > most {
            return None;
        }
        let new = self.gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("photo.ink"),
            size: u64::from(room) * INK * 4,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if let Some(old) = &self.ink {
            encoder.copy_buffer_to_buffer(old, 0, &new, 0, u64::from(self.ink_room) * INK * 4);
        }
        self.ink = Some(new);
        self.ink_free.extend((self.ink_room..room).rev());
        self.ink_room = room;
        self.ink_free.pop()
    }

    fn load(&mut self, ctx: &egui::Context, blocks: &Blocks, seen: &Seen<'_>, wanted: Vec<Want>) {
        for want in wanted {
            // (The others are asked for again when one of these is there.)
            if self.loading.len() >= LOADING {
                break;
            }
            if !self.loading.insert(want.key) {
                continue;
            }
            let (blocks, tell, ctx) = (blocks.clone(), self.loads.0.clone(), ctx.clone());
            let (mode, level, format) = (seen.plan.info.mode, seen.level, self.pool.format);
            let channel = match format {
                wgpu::TextureFormat::Rgba8Unorm => Channel::Byte,
                wgpu::TextureFormat::Rgba16Unorm => Channel::Word,
                _ => Channel::Half,
            };
            rayon::spawn(move || {
                let mut read = |name: BlockName| blocks.read(name).ok();
                let (bytes, missing) = match &want.pixels {
                    Pixels::Selected(selection, at) => {
                        let bytes = steps::load_selected(selection, *at, want.tile, level, channel);
                        (bytes, Vec::new())
                    }
                    Pixels::Of(tiles, kind) => {
                        steps::load(tiles, mode, *kind, want.tile, level, channel, &mut read)
                    }
                };
                let _ = tell.send(Loaded {
                    key: want.key,
                    format,
                    bytes,
                    missing,
                });
                ctx.request_repaint();
            });
        }
    }

    fn buffer(&self, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        // (A binding of nothing is not allowed.)
        let nothing = [0u8; 64];
        let contents = if bytes.is_empty() { &nothing } else { bytes };
        let of = wgpu::util::BufferInitDescriptor {
            label: Some("photo.screen"),
            contents,
            usage,
        };
        self.gpu.device().create_buffer_init(&of)
    }

    fn print_ink(&self, pipes: &Pipes, work: Work<'_>) {
        let Some(ink) = self.ink.as_ref().filter(|_| !work.prints.is_empty()) else {
            return;
        };
        let device = self.gpu.device();
        let dabs = self.buffer(
            bytemuck::cast_slice(&work.dabs),
            wgpu::BufferUsages::STORAGE,
        );
        // (Of one stroke at a time: each has its tip. There is hardly ever more than one.)
        let mut strokes = work.of.clone();
        strokes.sort_unstable();
        strokes.dedup();
        for stroke in strokes {
            let of = &self.strokes[stroke];
            let level = self.now.as_ref().map_or(0, |now| now.level);
            let tip = RawTip {
                core: of.tip.core,
                fade: of.tip.fade,
                reach: of.tip.reach,
                roundness: of.tip.roundness,
                turn: of.tip.turn,
                pad: [0.0; 2],
                inside: at_level(of.within, level),
            };
            let prints = work.prints.iter().zip(&work.of);
            let prints = prints.filter(|(_, n)| **n == stroke).map(|(p, _)| *p);
            let prints: Vec<RawPrint> = prints.collect();
            let tip = self.buffer(bytemuck::bytes_of(&tip), wgpu::BufferUsages::UNIFORM);
            let jobs = self.buffer(bytemuck::cast_slice(&prints), wgpu::BufferUsages::STORAGE);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipes.print.get_bind_group_layout(0),
                entries: &bound(&[&tip, &dabs, &jobs, ink]),
            });
            let mut pass = work.encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipes.print);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(16, 32, prints.len() as u32);
        }
    }

    fn put_together(
        &self,
        pipes: &Pipes,
        encoder: &mut wgpu::CommandEncoder,
        seen: &Seen<'_>,
        (steps, inks, jobs): (&[RawStep], &[[u32; 4]], &[RawJob]),
    ) {
        let Some(shown) = &self.now else { return };
        let strokes = self.strokes.iter().map(|s| RawStroke {
            color: [s.paints.color[0], s.paints.color[1], s.paints.color[2], 1.0],
            opacity: s.paints.opacity,
            mode: s.paints.mode,
            how: u32::from(s.paints.erases) | u32::from(s.paints.keeps_alpha) << 1,
            pad: 0,
        });
        let strokes: Vec<RawStroke> = strokes.collect();
        let world = [seen.plan.levels(), 0.0, 0.0, 0.0];
        let list = wgpu::BufferUsages::STORAGE;
        let world = self.buffer(bytemuck::cast_slice(&world), wgpu::BufferUsages::UNIFORM);
        let steps = self.buffer(bytemuck::cast_slice(steps), list);
        let inks = self.buffer(bytemuck::cast_slice(inks), list);
        let strokes = self.buffer(bytemuck::cast_slice(&strokes), list);
        let count = jobs.len() as u32;
        let jobs = self.buffer(bytemuck::cast_slice(jobs), list);
        let no_ink;
        let ink = match &self.ink {
            Some(ink) => ink,
            None => {
                no_ink = self.buffer(&[], list);
                &no_ink
            }
        };
        let none;
        let first = match self.pool.sheets.first() {
            Some(sheet) => sheet,
            None => {
                none = sheet(&self.gpu, self.pool.format, 1);
                &none
            }
        };
        let of_sheet = |n: usize| {
            let sheet = self.pool.sheets.get(n).unwrap_or(first);
            sheet.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let sheets: [wgpu::TextureView; SHEETS] = std::array::from_fn(of_sheet);
        let mut entries = bound(&[&world, &steps, &jobs, &inks, &strokes, ink]);
        for view in sheets.iter().chain([&shown.view]) {
            entries.push(wgpu::BindGroupEntry {
                binding: entries.len() as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        let group = self
            .gpu
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipes.together.get_bind_group_layout(0),
                entries: &entries,
            });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipes.together);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(32, 32, count);
    }

    /// Strokes that are in the layers' tiles by now, wherever they are seen, are over.
    fn settle(&mut self, pending: &HashSet<PrimPath>) {
        if self.lacks {
            return;
        }
        let open: HashSet<PrimPath> = (self.strokes.iter())
            .filter(|s| !s.landed)
            .map(|s| s.to.clone())
            .collect();
        let free = &mut self.ink_free;
        self.strokes.retain_mut(|stroke| {
            let stays = open.contains(&stroke.to) || pending.contains(&stroke.to);
            if !stays {
                free.extend(stroke.ink.drain().map(|(_, ink)| ink.slot));
            }
            stays
        });
    }

    /// What is to be painted: each tile, its texture and where it is in that; those from another
    /// distance first.
    pub fn all(&self) -> Vec<(Key, TextureId, Rect)> {
        let mut out = Vec::new();
        for shown in [&self.before, &self.now].into_iter().flatten() {
            let Some(handle) = self.registry.display_handle(shown.id) else {
                continue;
            };
            let [wide, high] = shown.across.map(|n| 1.0 / n as f32);
            for (place, (at, _)) in &shown.places {
                let from = pos2(place[0] as f32 * wide, place[1] as f32 * high);
                let uv = Rect::from_min_size(from, vec2(wide, high));
                out.push(((shown.level, *at), TextureId::User(handle), uv));
            }
        }
        out
    }

    /// All that was seen last is there.
    #[cfg(test)]
    pub fn is_whole(&self) -> bool {
        !self.lacks
    }

    #[cfg(test)]
    pub fn open_strokes(&self) -> usize {
        self.strokes.len()
    }

    /// The pixels of a tile that is seen.
    #[cfg(test)]
    pub fn read(&self, at: [i32; 2]) -> Vec<u8> {
        let shown = self.now.as_ref().unwrap();
        let [x, y] = shown.place(at).map(|v| (v * SIDE_) as usize);
        let all = bae_gpu::transfer::read_texture(&self.gpu, &shown.texture).unwrap();
        let (wide, side) = (shown.texture.width() as usize, SIDE_ as usize);
        let rows = (0..side).map(|row| ((y + row) * wide + x) * 4);
        rows.flat_map(|from| all.data[from..from + side * 4].iter().copied())
            .collect()
    }

    /// Some pixels of what is seen are not on this computer yet.
    pub fn waits(&self) -> bool {
        !self.waits.is_empty()
    }
}

fn bound<'b>(buffers: &[&'b wgpu::Buffer]) -> Vec<wgpu::BindGroupEntry<'b>> {
    let all = buffers.iter().zip(0..);
    all.map(|(buffer, binding)| wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    })
    .collect()
}

fn sheet(gpu: &GpuContext, format: wgpu::TextureFormat, layers: u32) -> wgpu::Texture {
    gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("photo.tiles"),
        size: wgpu::Extent3d {
            width: SIDE_,
            height: SIDE_,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

impl Pool {
    fn texel(&self) -> u32 {
        match self.format {
            wgpu::TextureFormat::Rgba8Unorm => 4,
            _ => 8,
        }
    }

    /// It is drawn now. Whether its sheets were given back since it was last.
    fn is_gone(&self) -> bool {
        let mut held = self.held.0.lock();
        held.drawn = Instant::now();
        std::mem::take(&mut held.gone)
    }

    fn clear(&mut self) {
        self.held.0.lock().sheets.clear();
        self.sheets.clear();
        self.slots.clear();
        self.free.clear();
    }

    fn tile_bytes(&self) -> u64 {
        u64::from(SIDE_ * SIDE_ * self.texel())
    }

    /// Bytes on the card.
    fn held(&self) -> u64 {
        let tiles: u32 = self.sheets.iter().map(|s| s.depth_or_array_layers()).sum();
        u64::from(tiles) * self.tile_bytes()
    }

    /// So many tiles there can be.
    fn most(&self) -> u64 {
        let by_memory = self.limit / self.tile_bytes();
        by_memory.min(u64::from(self.sheet_most) * SHEETS as u64)
    }

    /// A place for one more tile. The ones that were used longest ago go; not those of this frame.
    fn room(&mut self, gpu: &GpuContext, frame: u64) -> Option<u32> {
        if let Some(slot) = self.free.pop() {
            return Some(slot);
        }
        let sheet_most = self.sheet_most;
        let there: u32 = self.sheets.iter().map(|s| s.depth_or_array_layers()).sum();
        let last = self.sheets.len().max(1) - 1;
        let now = self.sheets.last().map_or(0, |s| s.depth_or_array_layers());
        // The last one grows until it is as large as can be, then there is another one.
        let room = u32::try_from(self.most()).unwrap_or(u32::MAX);
        let room = room.saturating_sub(there);
        let (index, layers, more) = match now {
            _ if now < sheet_most => {
                let more = ((now * 2).clamp(128, sheet_most) - now).min(room);
                (last, now + more, more)
            }
            _ => (last + 1, sheet_most.min(room), sheet_most.min(room)),
        };
        if index < SHEETS && more > 0 {
            let new = sheet(gpu, self.format, layers);
            if index == last && now > 0 {
                // (At once: what is sent after this is not to be covered by it.)
                let mut encoder = gpu.device().create_command_encoder(&Default::default());
                encoder.copy_texture_to_texture(
                    self.sheets[last].as_image_copy(),
                    new.as_image_copy(),
                    wgpu::Extent3d {
                        width: SIDE_,
                        height: SIDE_,
                        depth_or_array_layers: now,
                    },
                );
                gpu.queue().submit([encoder.finish()]);
                self.sheets[last] = new;
            } else {
                self.sheets.push(new);
            }
            self.held.0.lock().sheets.clone_from(&self.sheets);
            let from = if index == last { now } else { 0 };
            let slots = (from..layers).rev().map(|n| (index as u32) << 10 | n);
            self.free.extend(slots);
            return self.free.pop();
        }
        let oldest = self.slots.iter().filter(|(_, (_, used))| *used + 1 < frame);
        let oldest = oldest
            .min_by_key(|(_, (_, used))| *used)
            .map(|(key, _)| *key)?;
        self.slots.remove(&oldest).map(|(slot, _)| slot)
    }

    fn send(&self, gpu: &GpuContext, slot: u32, bytes: &[u8]) {
        let texel = self.texel();
        if bytes.len() != (SIDE_ * SIDE_ * texel) as usize {
            return;
        }
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.sheets[(slot >> 10) as usize],
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: slot & 1023,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIDE_ * texel),
                rows_per_image: Some(SIDE_),
            },
            wgpu::Extent3d {
                width: SIDE_,
                height: SIDE_,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// The shaders of all canvases, made when the program starts and part of a package for Windows:
/// there the first document would wait for them.
#[derive(Clone, Default)]
pub struct Shaders(Arc<Mutex<Option<Made>>>);

/// Those of a graphics card.
type Made = (Weak<GpuContext>, Arc<OnceLock<Pipes>>);

impl Shaders {
    fn of(&self, gpu: &Arc<GpuContext>) -> Arc<OnceLock<Pipes>> {
        let mut made = self.0.lock();
        match &*made {
            Some((of, pipes)) if of.as_ptr() == Arc::as_ptr(gpu) => pipes.clone(),
            _ => {
                let pipes = Arc::default();
                *made = Some((Arc::downgrade(gpu), Arc::clone(&pipes)));
                pipes
            }
        }
    }
}

impl WarmUp for Shaders {
    fn name(&self) -> &str {
        "photo canvas"
    }

    fn priority(&self) -> u8 {
        1
    }

    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        self.of(gpu).get_or_init(|| Pipes::new(gpu.device()));
        Ok(())
    }

    fn for_distribution(&self, gpu: &Arc<GpuContext>) {
        Pipes::new(gpu.device());
    }
}

impl Pipes {
    fn new(device: &wgpu::Device) -> Self {
        let make = |source: &'static str, entry: &str| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("photo.screen"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("photo.screen"),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Pipes {
            together: make(include_str!("screen.wgsl"), "put_together"),
            print: make(include_str!("ink.wgsl"), "print"),
        }
    }
}

/// A step for the shader; where its pixels are is not known yet.
fn raw(step: &Step) -> RawStep {
    let looks = |kind: u32, look: &Look| RawStep {
        kind,
        mode: look.mode as u32,
        fill: look.fill,
        opacity: look.opacity,
        masked: u32::from(look.masked),
        slot: NOTHING,
        ..RawStep::default()
    };
    let plain = |kind: u32| RawStep {
        kind,
        slot: NOTHING,
        ..RawStep::default()
    };
    match step {
        Step::Push(color) => RawStep {
            color: *color,
            ..plain(0)
        },
        Step::Again => plain(1),
        Step::Pixels(part, look) => RawStep {
            corner: part.corner,
            ..looks(2, look)
        },
        Step::Whole => plain(3),
        Step::Edge => plain(4),
        Step::Crop(from, to) => RawStep {
            corner: *from,
            end: *to,
            ..plain(5)
        },
        Step::Pop(look) => looks(6, look),
        Step::Mix(look) => looks(7, look),
        Step::Mask(outside) => RawStep {
            opacity: *outside,
            ..plain(8)
        },
        Step::MaskPart(part) => RawStep {
            corner: part.corner,
            ..plain(9)
        },
        Step::MaskEnds(density) => RawStep {
            opacity: *density,
            ..plain(10)
        },
    }
}

/// A print as it is at this level.
fn nearer(dab: &Dab, level: u32) -> Dab {
    let by = 1.0 / (1u32 << level) as f32;
    Dab {
        at: dab.at.map(|v| v * by),
        radius: (dab.radius * by).max(0.25),
        ..*dab
    }
}

fn at_level([left, top, right, bottom]: [i32; 4], level: u32) -> [i32; 4] {
    let up = |v: i32| (v + (1 << level) - 1) >> level;
    [left >> level, top >> level, up(right), up(bottom)]
}

/// The tiles where it may leave ink.
fn tiles_of(
    tip: &Tip,
    dab: &Dab,
    level: u32,
    within: [i32; 4],
) -> impl Iterator<Item = [i32; 2]> + use<> {
    let r = tip.reaches(dab.radius);
    let within = at_level(within, level);
    let side = SIDE_ as i32;
    let range = |i: usize| {
        let from = ((dab.at[i] - r).floor().clamp(-1e9, 1e9) as i32).max(within[i]);
        let to = ((dab.at[i] + r).ceil().clamp(-1e9, 1e9) as i32).min(within[i + 2]);
        match from < to {
            true => from.div_euclid(side)..(to - 1).div_euclid(side) + 1,
            false => 0..0,
        }
    };
    let across = range(0);
    range(1).flat_map(move |y| across.clone().map(move |x| [x, y]))
}

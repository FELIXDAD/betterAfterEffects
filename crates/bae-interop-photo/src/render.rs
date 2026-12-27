//! What a layer of a comp shows of a photo document of the project (feature `render`), for
//! [`bae_render::PHOTO_PROVIDER`]: the pixels that the document has now, put together by the same
//! code as on its own canvas. No file in between.
//!
//! The picture stays on the graphics card. A stroke changes a few squares of 256 pixels: these
//! alone are put together again, on a copy, as a frame that is kept may still show the last one.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, OpenBlocks};
use bae_color::ColorTransform;
use bae_gpu::{GpuContext, wgpu};
use bae_media::memory::{self, GivesWay};
use bae_model::document::{Take, photo};
use bae_model::psd::PixelMask;
use bae_model::{BlockName, PrimPath, Time};
use bae_photo::compose::Plan;
use bae_photo::tiles::SIDE;
use bae_render::{
    CustomContent, EncodeContext, FootageColor, GpuImage, IRect, LayerSource, PHOTO_PROVIDER,
    PhotoRef, RenderError, SourceProvider, SourceRequest,
};
use half::f16;
use half::slice::HalfFloatSliceExt as _;
use parking_lot::Mutex;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

const SIDE_: i32 = SIDE as i32;
/// Half floats, as the buffers of a comp have them.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const PIXEL_BYTES: u64 = 8;
/// Up to so many pixels a document is there as a whole, as it is. Of larger ones only what is
/// seen, and from afar with fewer pixels.
const WHOLE: u64 = 4096 * 4096;
/// A pixel stands for 256 at most, either way.
const MOST_LEVEL: u32 = 8;
/// Bytes on the graphics card of all pictures that are kept, beside the one in use, where there is
/// room for so many ([`share`]).
const KEPT: u64 = 512 << 20;
/// How long an answer of [`share`] counts.
const LOOK_AGAIN: Duration = Duration::from_millis(500);
/// What was drawn so long ago is not being looked at.
const RESTS: Duration = Duration::from_secs(2);
/// States of documents that are kept worked out.
const STATES: usize = 32;
/// Blocks that are looked for at a time.
const AT_A_TIME: usize = 512;

/// Draws photo documents ([`bae_render::PHOTO_PROVIDER`]).
pub struct PhotoProvider {
    blocks: OpenBlocks,
    /// The last one used last.
    states: Mutex<Vec<Arc<Picture>>>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for PhotoProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoProvider").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Shared {
    drawn: Mutex<Kept>,
    /// Blocks that are being looked for.
    wanted: Arc<Mutex<FxHashSet<BlockName>>>,
}

/// The pictures on the graphics card.
#[derive(Default)]
struct Kept {
    of: FxHashMap<Key, Drawn>,
    clock: u64,
    /// When one was drawn last.
    drawn: Option<Instant>,
    /// What [`share`] said, and when.
    share: Option<(u64, Instant)>,
}

/// What the pictures may take now, of which there are `held` bytes: what the rest of BAE and the
/// other programs leave on the card, by the limit that all of BAE goes by ([`memory`]).
fn share(held: u64) -> u64 {
    let most = memory::scaled(KEPT);
    memory::room_for_pictures(held, 0).map_or(most, |room| room.min(most))
}

impl GivesWay for Shared {
    fn give_way(&self) {
        let mut kept = self.drawn.lock();
        // (A frame that is kept may still have one: that is not the only one who has it.)
        if kept.drawn.is_none_or(|at| at.elapsed() >= RESTS) {
            kept.of.clear();
        }
    }
}

/// What a picture is of, whatever is painted there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    source: PrimPath,
    take: Take,
    mask: PixelMask,
    color: Arc<FootageColor>,
    level: u32,
}

#[derive(Clone)]
struct Drawn {
    gpu: Arc<GpuContext>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// All there is to see of the document, and what of it is in the texture: layer pixels.
    bounds: IRect,
    rect: IRect,
    /// The squares that are done, by what they are of ([`Plan::stamp_from`]). A new texture is
    /// empty, and so are those that are not here.
    squares: FxHashMap<[i32; 2], Option<u64>>,
    /// Somebody has it: it stays as it is.
    given: bool,
    used: u64,
}

impl PhotoProvider {
    /// `blocks`: of the open project.
    pub fn new(blocks: OpenBlocks) -> Self {
        let shared: Arc<Shared> = Arc::default();
        let holder: Weak<Shared> = Arc::downgrade(&shared);
        memory::holds(holder);
        PhotoProvider {
            blocks,
            states: Mutex::default(),
            shared,
        }
    }

    /// Bytes of its pictures on the graphics card.
    pub fn held(&self) -> u64 {
        self.shared.drawn.lock().of.values().map(Drawn::bytes).sum()
    }
}

impl GivesWay for PhotoProvider {
    fn give_way(&self) {
        self.shared.give_way();
    }
}

impl SourceProvider for PhotoProvider {
    fn id(&self) -> &str {
        PHOTO_PROVIDER
    }

    fn source(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        let mut states = self.states.lock();
        if let Some(at) = states.iter().position(|p| p.hash == content.hash) {
            let known = states.remove(at);
            states.push(known.clone());
            return Ok(known);
        }
        drop(states);
        let photo = content.data.downcast_ref::<PhotoRef>().ok_or_else(|| {
            let provider = &content.provider;
            RenderError::Other(format!("{}: no photo for `{provider}`", content.prim))
        })?;
        let blocks = self.blocks.get();
        let picture = Arc::new(Picture::of(
            photo,
            content.hash,
            blocks,
            self.shared.clone(),
        ));
        let mut states = self.states.lock();
        if states.len() >= STATES {
            states.remove(0);
        }
        states.push(picture.clone());
        Ok(picture)
    }
}

/// A document, or a layer of it, at one state of the project.
struct Picture {
    hash: u64,
    /// `None`: it is gone.
    plan: Option<Plan>,
    /// Of the layer that shows it, in the document.
    origin: [i32; 2],
    size: [u32; 2],
    /// Layer pixels.
    bounds: IRect,
    /// `None`: the colors are as they are.
    to: Option<ColorTransform>,
    /// Its level is 0.
    key: Key,
    blocks: Option<Blocks>,
    shared: Arc<Shared>,
}

/// What the squares of a picture are made of.
struct Square {
    at: [i32; 2],
    texels: [u32; 2],
    bytes: Vec<f16>,
    missing: Vec<BlockName>,
}

impl Picture {
    fn of(of: &PhotoRef, hash: u64, blocks: Option<Blocks>, shared: Arc<Shared>) -> Self {
        let (stage, source) = (&*of.of.stage, &of.of.source);
        let canvas = photo(stage, source);
        let plan = canvas.as_ref().and_then(|shown| match &shown.layer {
            Some(layer) => Plan::of_layer(stage, &shown.photo, layer, of.take, of.mask),
            None => Plan::of(stage, &shown.photo),
        });
        let (origin, size) = (of.origin, of.size);
        let seen = match (&plan, canvas) {
            (Some(plan), Some(shown)) if shown.layer.is_some() && of.take == Take::Content => {
                plan.bounds()
            }
            (Some(_), Some(shown)) => {
                let to = |i: usize| shown.origin[i].saturating_add_unsigned(shown.size[i]);
                Some([shown.origin, [to(0), to(1)]])
            }
            _ => None,
        };
        let bounds = seen.map_or(IRect::from_size(0, 0), |[from, to]| {
            IRect::new(from[0], from[1], to[0], to[1]).offset(-origin[0], -origin[1])
        });
        Picture {
            hash,
            plan,
            origin,
            size,
            bounds,
            to: of.color.of_drawing(),
            key: Key {
                source: source.clone(),
                take: of.take,
                mask: of.mask,
                color: of.color.clone(),
                level: 0,
            },
            blocks,
            shared,
        }
    }

    /// What of it is drawn for `request`, and how much smaller: `2^level` pixels are one.
    fn part(&self, request: &SourceRequest, most: u32) -> (IRect, u32) {
        let all = self.bounds;
        let fits = |rect: &IRect, level: u32| {
            let [w, h] = texels(rect, level);
            w <= most && h <= most && u64::from(w) * u64::from(h) <= WHOLE
        };
        if fits(&all, 0) {
            return (all, 0);
        }
        let mut level = 0;
        while level < MOST_LEVEL && request.scale * f64::from(2u32 << level) <= 1.0 {
            level += 1;
        }
        if fits(&all, level) {
            return (all, level);
        }
        // (All squares that are touched.)
        let near = |v: i32, from: i32| from + (v - from).div_euclid(SIDE_) * SIDE_;
        let far = |v: i32, from: i32| near(v + SIDE_ - 1, from);
        let roi = request.roi.intersect(&all);
        let rect = IRect::new(
            near(roi.x0, all.x0),
            near(roi.y0, all.y0),
            far(roi.x1, all.x0),
            far(roi.y1, all.y0),
        );
        let rect = rect.intersect(&all);
        while level < MOST_LEVEL && texels(&rect, level).iter().any(|n| *n > most) {
            level += 1;
        }
        (rect, level)
    }

    /// The square `at` of the grid that begins where the picture does: layer pixels.
    fn square(&self, at: [i32; 2]) -> IRect {
        let from = [
            self.bounds.x0 + at[0] * SIDE_,
            self.bounds.y0 + at[1] * SIDE_,
        ];
        IRect::new(from[0], from[1], from[0] + SIDE_, from[1] + SIDE_).intersect(&self.bounds)
    }

    /// Where the square's corner is in the document.
    fn corner(&self, at: [i32; 2]) -> [i32; 2] {
        let rect = self.square(at);
        [rect.x0 + self.origin[0], rect.y0 + self.origin[1]]
    }

    fn squares(&self, rect: &IRect) -> impl Iterator<Item = [i32; 2]> {
        let of = |v: i32, from: i32| (v - from).div_euclid(SIDE_);
        let xs = of(rect.x0, self.bounds.x0)..=of(rect.x1 - 1, self.bounds.x0);
        let ys = of(rect.y0, self.bounds.y0)..=of(rect.y1 - 1, self.bounds.y0);
        ys.flat_map(move |y| xs.clone().map(move |x| [x, y]))
    }

    /// `waits`: for what is on the disk only.
    fn make(&self, plan: &Plan, at: [i32; 2], level: u32, waits: bool) -> Square {
        let rect = self.square(at);
        let mut find = |name: BlockName| {
            let blocks = self.blocks.as_ref()?;
            match waits {
                true => blocks.read(name).ok(),
                false => blocks.get(name),
            }
        };
        let mut made = plan.floats_from(self.corner(at), &mut find);
        if let Some(to) = &self.to {
            for [r, g, b, a] in made.pixels.iter_mut().filter(|p| p[3] > 0.0) {
                let by = 1.0 / *a;
                [*r, *g, *b] = to.apply([*r * by, *g * by, *b * by]).map(|v| v * *a);
            }
        }
        let texels = texels(&rect, level);
        let [width, height] = texels.map(|n| n as usize);
        let inside = [rect.width() as usize, rect.height() as usize];
        let every = 1usize << level;
        let side = SIDE_ as usize;
        let mut floats: Vec<[f32; 4]> = Vec::with_capacity(width * height);
        for y in 0..height {
            if level == 0 {
                floats.extend_from_slice(&made.pixels[y * side..][..width]);
                continue;
            }
            let rows = y * every..((y + 1) * every).min(inside[1]);
            floats.extend((0..width).map(|x| {
                let columns = x * every..((x + 1) * every).min(inside[0]);
                let count = (rows.len() * columns.len()) as f32;
                let mut sum = [0.0f32; 4];
                for pixel in (rows.clone()).flat_map(|r| &made.pixels[r * side..][columns.clone()])
                {
                    (0..4).for_each(|c| sum[c] += pixel[c]);
                }
                sum.map(|v| v / count)
            }));
        }
        let mut bytes = vec![f16::ZERO; floats.len() * 4];
        bytes.convert_from_f32_slice(floats.as_flattened());
        Square {
            at,
            texels,
            bytes,
            missing: made.missing,
        }
    }

    /// Looks for blocks that are not in memory, and has the comp drawn again when they are.
    fn want(&self, missing: Vec<BlockName>) {
        let Some(blocks) = &self.blocks else {
            return;
        };
        let wanted = &self.shared.wanted;
        let new: Vec<BlockName> = {
            let mut all = wanted.lock();
            let new = missing.into_iter().filter(|name| all.insert(*name));
            new.take(AT_A_TIME).collect()
        };
        if new.is_empty() {
            return;
        }
        let (wanted, all) = (wanted.clone(), blocks.clone());
        blocks.want(&new, move || {
            wanted.lock().retain(|name| all.get(*name).is_none());
            bae_render::pixels_came();
            bae_gpu::warm_up::request_redraw();
        });
    }

    fn draw(
        &self,
        gpu: &Arc<GpuContext>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let empty = || RenderError::Other("nothing of the photo document is there".into());
        let plan = self.plan.as_ref().ok_or_else(empty)?;
        let (mut rect, level) = self.part(request, gpu.limits().max_texture_dimension_2d);
        let key = Key {
            level,
            ..self.key.clone()
        };
        let mut kept = self.shared.drawn.lock();
        kept.clock += 1;
        let now = kept.clock;
        // (One that nobody has yet is gone on with: by one thread.)
        let before = match kept.of.get_mut(&key) {
            Some(drawn) if drawn.given => {
                drawn.used = now;
                Some(drawn.clone())
            }
            Some(_) => kept.of.remove(&key),
            None => None,
        };
        drop(kept);
        let before = before.filter(|d| Arc::ptr_eq(&d.gpu, gpu) && d.bounds == self.bounds);
        if let Some(drawn) = &before
            && drawn.rect.contains(&rect)
        {
            rect = drawn.rect;
        }
        let of = |at: [i32; 2]| plan.stamp_from(self.corner(at));
        let done = |at: &[i32; 2], stamp: &Option<u64>| {
            let known = before
                .as_ref()
                .filter(|d| d.rect.contains(&self.square(*at)));
            known
                .and_then(|d| d.squares.get(at))
                .copied()
                .unwrap_or(None)
                == *stamp
        };
        let squares: Vec<_> = self.squares(&rect).map(|at| (at, of(at))).collect();
        let anew: Vec<_> = (squares.iter().copied())
            .filter(|(at, stamp)| !done(at, stamp))
            .collect();
        let mut drawn = match before {
            Some(drawn) if drawn.rect == rect && (anew.is_empty() || !drawn.given) => drawn,
            before => self.sheet(gpu, rect, level, before)?,
        };
        let waits = !bae_render::is_interactive_thread();
        let made: Vec<Square> = (anew.par_iter())
            .map(|(at, _)| self.make(plan, *at, level, waits))
            .collect();
        // Blocks that are nowhere so far: the picture is without them until they come.
        let nowhere: FxHashSet<BlockName> = match made.iter().all(|s| s.missing.is_empty()) {
            true => FxHashSet::default(),
            false => (self.blocks.iter().flat_map(|b| b.missing())).collect(),
        };
        let mut missing = Vec::new();
        let mut late = false;
        for (square, (at, stamp)) in made.into_iter().zip(&anew) {
            debug_assert_eq!(square.at, *at);
            missing.extend_from_slice(&square.missing);
            if !waits && square.missing.iter().any(|name| !nowhere.contains(name)) {
                late = true;
                continue;
            }
            drawn.put(gpu, &square, self.square(*at), level);
            // (Not what it should be: it is made again next time.)
            let is = stamp.map(|s| if square.missing.is_empty() { s } else { !s });
            drawn.squares.insert(*at, is);
        }
        if !missing.is_empty() {
            missing.sort_unstable();
            missing.dedup();
            self.want(missing);
        }
        drawn.used = now;
        drawn.given = !late;
        let image = drawn.image(level);
        self.shared.drawn.lock().keep(key, drawn);
        match late {
            true => Err(RenderError::WarmingUp("a photo document".into())),
            false => Ok(image),
        }
    }

    /// A new texture for `rect`, with what is in `before` of it.
    fn sheet(
        &self,
        gpu: &Arc<GpuContext>,
        rect: IRect,
        level: u32,
        before: Option<Drawn>,
    ) -> Result<Drawn, RenderError> {
        let [width, height] = texels(&rect, level);
        let limit = gpu.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > limit || height > limit {
            return Err(RenderError::TooLarge {
                width,
                height,
                limit,
            });
        }
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("bae-photo.layer"),
            size: extent([width, height]),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut squares = FxHashMap::default();
        if let Some(before) = before {
            let both = before.rect.intersect(&rect);
            if !both.is_empty() {
                let at = |of: &IRect| {
                    let from = [both.x0 - of.x0, both.y0 - of.y0].map(|v| v as u32 >> level);
                    wgpu::Origin3d {
                        x: from[0],
                        y: from[1],
                        z: 0,
                    }
                };
                let copy = |texture, origin| wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                };
                let mut encoder = gpu.device().create_command_encoder(&Default::default());
                encoder.copy_texture_to_texture(
                    copy(&before.texture, at(&before.rect)),
                    copy(&texture, at(&rect)),
                    extent(texels(&both, level)),
                );
                // (At once: what is written into the new one comes after it.)
                gpu.queue().submit([encoder.finish()]);
                squares = before.squares;
                squares.retain(|at, _| both.contains(&self.square(*at)));
            }
        }
        Ok(Drawn {
            gpu: gpu.clone(),
            texture,
            view,
            bounds: self.bounds,
            rect,
            squares,
            given: false,
            used: 0,
        })
    }
}

/// How many pixels of a texture `rect` takes; `2^level` of it are one.
fn texels(rect: &IRect, level: u32) -> [u32; 2] {
    rect.size().map(|n| n.div_ceil(1 << level))
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

impl Drawn {
    /// `rect`: where the square is, in layer pixels.
    fn put(&self, gpu: &GpuContext, square: &Square, rect: IRect, level: u32) {
        let [x, y] = [rect.x0 - self.rect.x0, rect.y0 - self.rect.y0].map(|v| v as u32 >> level);
        let to = wgpu::TexelCopyTextureInfo {
            texture: &self.texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(square.texels[0] * PIXEL_BYTES as u32),
            rows_per_image: None,
        };
        let bytes = bytemuck::cast_slice(&square.bytes);
        gpu.queue()
            .write_texture(to, bytes, layout, extent(square.texels));
    }

    fn image(&self, level: u32) -> GpuImage {
        GpuImage::new(
            self.texture.clone(),
            self.view.clone(),
            self.rect,
            bae_render::ImageAlpha::Premultiplied,
            f64::from(1u32 << level),
        )
    }

    fn bytes(&self) -> u64 {
        u64::from(self.texture.width()) * u64::from(self.texture.height()) * PIXEL_BYTES
    }
}

impl Kept {
    /// Keeps it; what was not used for longest goes.
    fn keep(&mut self, key: Key, drawn: Drawn) {
        let now = Instant::now();
        self.drawn = Some(now);
        self.of.insert(key.clone(), drawn);
        let mut all: u64 = self.of.values().map(Drawn::bytes).sum();
        let (share, _) = match self.share {
            Some(known) if now - known.1 < LOOK_AGAIN => known,
            _ => *self.share.insert((share(all), now)),
        };
        while all > share {
            let others = self.of.iter().filter(|(k, _)| **k != key);
            let Some(oldest) = others.min_by_key(|(_, d)| d.used).map(|(k, _)| k.clone()) else {
                return;
            };
            all -= self.of.remove(&oldest).map_or(0, |d| d.bytes());
        }
    }
}

impl LayerSource for Picture {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn bounds(&self) -> IRect {
        self.bounds
    }

    fn content_hash(&self, _: Time) -> u64 {
        self.hash
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        self.draw(ctx.gpu, request)
    }
}

//! One frame's vector rasters drawn in one Vello pass ([`VectorBatch`]).
//!
//! Text and shapes are rasterized at their layer's whole transform, as in AE,
//! so a layer that moves or turns is drawn again each frame. Drawn one by one,
//! each such layer ran Vello's whole pipeline and submission (with the CPU
//! waiting for command buffers): 60 moving text layers took 90% of a frame.
//! Batched, the frame's rasters are packed into atlases, each clipped to its
//! own slot, and every atlas is one Vello render; each slot is then copied to
//! a texture of its own (the image a source hands out is never written again:
//! the renderer's pool reuses a texture only once every image of it is gone)
//! and remembered in the source's [`RenderMemo`], where its `render` finds it.

use std::sync::Arc;

use bae_gpu::{GpuContext, wgpu};
use bae_render::{BatchTarget, FrameBatch, GpuImage, IRect, ImageAlpha};
use kurbo::{Affine, Rect};
use rustc_hash::FxHashMap;
use vello::peniko;

use crate::load::Load;
use crate::render::{RenderMemo, VELLO_FORMAT, VectorBackend, VectorDraw, VelloRenderer};

/// Longest atlas side (texels): well inside every GPU's texture limit and
/// Vello's buffers for one render.
const ATLAS_SIDE: u32 = 4096;
/// Slots start and end on Vello's 16-texel tiles: rasters sharing a tile
/// came out wrong in places (whole tiles of a glyph missing or doubled).
const TILE: u32 = 16;
/// Texels left free after each slot: composites read slots in place, and the
/// filter there must not reach the next one.
const PART_GAP: u32 = 2;

/// A raster a source needs this frame.
struct Job {
    draw: Arc<dyn VectorDraw>,
    memo: Arc<RenderMemo>,
    /// Layer pixels, as for [`VelloRenderer::render_region`].
    roi: IRect,
    scale: f64,
    /// Texels.
    size: [u32; 2],
    /// The raster `memo` keeps from an earlier frame: nothing to draw.
    kept: Option<GpuImage>,
    /// Sources of this frame that asked for it (equal drawings at the same
    /// sub-texel transform share a memo).
    uses: u32,
    /// Those of one group have atlases of their own ([`FrameBatch::end_group`]).
    group: u32,
}

/// Where a job goes in an atlas.
struct Slot {
    job: usize,
    at: [u32; 2],
}

impl Slot {
    /// Its texels in the atlas.
    fn viewport(&self, job: &Job) -> Rect {
        let [x, y] = self.at.map(f64::from);
        let [w, h] = job.size.map(f64::from);
        Rect::new(x, y, x + w, y + h)
    }
}

struct Atlas {
    size: [u32; 2],
    slots: Vec<Slot>,
}

/// The frame's vector rasters (a [`FrameBatch`]).
#[derive(Default)]
pub struct VectorBatch {
    jobs: Vec<Job>,
    /// Where a job is by its memo, `roi` and `scale` (bits).
    index: FxHashMap<(usize, IRect, u64), usize>,
    group: u32,
}

/// Counts the batches drawn ([`RenderMemo::give_once`]).
static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl VectorBatch {
    /// Draws `roi` (layer pixels) of `draw` at `scale` with the batch, into
    /// `memo` (as [`VelloRenderer::render_region`] would), unless `memo`
    /// already holds it: that raster is then held for this frame, or those
    /// drawn with the batch could push it out before its layer is drawn.
    pub fn add(
        &mut self,
        gpu: &Arc<GpuContext>,
        draw: Arc<dyn VectorDraw>,
        memo: &Arc<RenderMemo>,
        roi: IRect,
        scale: f64,
    ) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let size = [
            (f64::from(roi.width()) * scale).ceil() as u32,
            (f64::from(roi.height()) * scale).ceil() as u32,
        ];
        if size[0] == 0 || size[1] == 0 {
            return;
        }
        // (Its memo lives as long as the job does.)
        let key = (Arc::as_ptr(memo) as usize, roi, scale.to_bits());
        if let Some(&job) = self.index.get(&key) {
            self.jobs[job].uses += 1;
            return;
        }
        self.index.insert(key, self.jobs.len());
        self.jobs.push(Job {
            draw,
            kept: memo.kept(gpu, roi, scale),
            memo: memo.clone(),
            roi,
            scale,
            size,
            uses: 1,
            group: self.group,
        });
    }
}

/// Shelf packing: tallest first, left to right, a new atlas when one is full and for every
/// group: where a raster is in its atlas is in the last bits of its pixels.
/// Jobs larger than an atlas are left to render on their own.
fn pack(jobs: &[Job]) -> Vec<Atlas> {
    let mut order: Vec<usize> = (0..jobs.len())
        .filter(|&i| {
            jobs[i]
                .size
                .iter()
                .all(|&v| v.div_ceil(TILE) * TILE <= ATLAS_SIDE)
        })
        .collect();
    order.sort_by_key(|&i| (jobs[i].group, std::cmp::Reverse(jobs[i].size[1])));
    let mut group = None;
    let mut atlases: Vec<Atlas> = Vec::new();
    let (mut x, mut y, mut shelf) = (0u32, 0u32, 0u32);
    for i in order {
        // At least `PART_GAP` free texels after each slot: composites draw
        // the slots where they are.
        let [w, h] = jobs[i].size.map(|v| (v + PART_GAP).div_ceil(TILE) * TILE);
        if x + w > ATLAS_SIDE {
            (x, y) = (0, y + shelf);
            shelf = 0;
        }
        if group.replace(jobs[i].group) != Some(jobs[i].group) || y + h > ATLAS_SIDE {
            atlases.push(Atlas {
                size: [0, 0],
                slots: Vec::new(),
            });
            (x, y, shelf) = (0, 0, 0);
        }
        let atlas = atlases.last_mut().expect("pushed");
        atlas.slots.push(Slot { job: i, at: [x, y] });
        atlas.size = [atlas.size[0].max(x + w), atlas.size[1].max(y + h)];
        x += w;
        shelf = shelf.max(h);
    }
    atlases
}

/// Adds the rasters of `slots` to `scene`, each where it is in the atlas.
fn encode(scene: &mut vello::Scene, jobs: &[Job], slots: &[Slot]) {
    for slot in slots {
        let job = &jobs[slot.job];
        let viewport = slot.viewport(job);
        // Glyphs reaching past the region stay out of the next slot.
        scene.push_clip_layer(peniko::Fill::NonZero, Affine::IDENTITY, &viewport);
        let to_texels = Affine::translate((viewport.x0, viewport.y0))
            * Affine::scale(job.scale)
            * Affine::translate((-f64::from(job.roi.x0), -f64::from(job.roi.y0)));
        job.draw.encode(scene, to_texels, viewport);
        scene.pop_layer();
    }
}

/// An atlas in as many renders as Vello has room for it, each raster where it was (that is in
/// the last bits of its pixels). What is too much on its own is left to its layer.
fn cut(jobs: &[Job], atlas: Atlas) -> Vec<Atlas> {
    let size = atlas.size;
    let mut pieces: Vec<Atlas> = Vec::new();
    let mut load = Load::default();
    let mut one = vello::Scene::new();
    for slot in atlas.slots {
        one.reset();
        encode(&mut one, jobs, std::slice::from_ref(&slot));
        let at = slot.viewport(&jobs[slot.job]);
        let more = Load::of(one.encoding(), [at.x0, at.y0, at.x1, at.y1]);
        if !more.fits(size) {
            continue;
        }
        load = load.plus(more);
        if pieces.is_empty() || !load.fits(size) {
            let slots = Vec::new();
            pieces.push(Atlas { size, slots });
            load = more;
        }
        pieces.last_mut().expect("pushed").slots.push(slot);
    }
    pieces
}

impl FrameBatch for VectorBatch {
    fn end_group(&mut self) {
        self.group += 1;
    }

    fn flush(&mut self, target: &mut BatchTarget<'_>) {
        let gpu = &target.gpu().clone();
        let mut jobs = std::mem::take(&mut self.jobs);
        self.index.clear();
        let turn = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        jobs.retain_mut(|job| {
            let Some(image) = job.kept.take() else {
                return true;
            };
            job.memo
                .give_once(turn, job.roi, job.scale, image, job.uses);
            false
        });
        if jobs.is_empty() {
            return;
        }
        // Whatever is not drawn here renders on its own, as before.
        let Ok(renderer) = VelloRenderer::shared(gpu) else {
            return;
        };
        if renderer.backend() != VectorBackend::Gpu {
            return;
        }
        let mut scene = vello::Scene::new();
        for whole in pack(&jobs) {
            scene.reset();
            encode(&mut scene, &jobs, &whole.slots);
            let [w, h] = whole.size.map(f64::from);
            let load = Load::of(scene.encoding(), [0.0, 0.0, w, h]);
            #[cfg(test)]
            tests::USED.with(|used| used.set(load.used(whole.size)));
            let fits = load.fits(whole.size);
            let pieces = if fits { vec![whole] } else { cut(&jobs, whole) };
            for atlas in pieces {
                if !fits {
                    scene.reset();
                    encode(&mut scene, &jobs, &atlas.slots);
                }
                #[cfg(test)]
                tests::DRAWN.with(|n| n.set(n.get() + 1));
                // Atlases and rasters come from the renderer's texture pool: the
                // next frame reuses them instead of making new textures.
                let [w, h] = atlas.size;
                let Ok(texture) =
                    target.allocate(VELLO_FORMAT, IRect::from_size(w, h), 1.0, [w, h])
                else {
                    continue;
                };
                if renderer
                    .render_into(gpu, &scene, &texture.view, w, h)
                    .is_err()
                {
                    continue;
                }
                let mut encoder =
                    gpu.device()
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("bae-vector.batch"),
                        });
                let mut images = Vec::with_capacity(atlas.slots.len());
                for slot in &atlas.slots {
                    let job = &jobs[slot.job];
                    if !job.memo.drawn_again(job.roi, job.scale) {
                        // Drawn for the first time at this transform (a moving
                        // layer is, every frame): the frame's composite draws
                        // its slot of the atlas, no copy and nothing kept.
                        let mut part = texture.part(slot.at, job.roi, 1.0 / job.scale);
                        part.alpha = ImageAlpha::Straight;
                        job.memo.give_once(turn, job.roi, job.scale, part, job.uses);
                        continue;
                    }
                    let size = wgpu::Extent3d {
                        width: job.size[0],
                        height: job.size[1],
                        depth_or_array_layers: 1,
                    };
                    let Ok(mut own) =
                        target.allocate(VELLO_FORMAT, job.roi, 1.0 / job.scale, job.size)
                    else {
                        continue;
                    };
                    own.alpha = ImageAlpha::Straight;
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &texture.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: slot.at[0],
                                y: slot.at[1],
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
                        size,
                    );
                    images.push((slot.job, own));
                }
                gpu.queue().submit([encoder.finish()]);
                for (i, image) in images {
                    let job = &jobs[i];
                    job.memo.remember(gpu, job.roi, job.scale, &image);
                    // This frame has it even if the ones after it push it out.
                    job.memo
                        .give_once(turn, job.roi, job.scale, image, job.uses);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// Renders of Vello for the frame's batches.
        pub(crate) static DRAWN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// How much of its room the last of them took.
        pub(crate) static USED: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
        /// Rasters drawn on their own, outside the frame's batch.
        pub(crate) static ALONE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// Turning squares that take each other's angle a frame later (so their
    /// rasters are kept), more of them than the kept rasters may hold: what a
    /// frame finds or draws in its batch, its layers get. They used to be
    /// pushed out by the rest of the batch, then drawn again one by one.
    #[test]
    fn a_frame_of_more_rasters_than_are_kept_is_drawn_in_one_batch() {
        use crate::{
            BlendMode, Brush, Composite, Direction, FillRule, Paint, PaintKind, PathItem,
            PathSource, RectShape, ShapeGroup, ShapeItem, VectorScene,
        };
        use bae_render::{
            CustomContent, LayerContent, RenderComp, RenderLayer, RenderRequest, Renderer,
            RendererConfig,
        };
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        if VectorBackend::for_adapter(&gpu) != VectorBackend::Gpu {
            return;
        }
        let mut renderer = Renderer::with_config(
            gpu,
            RendererConfig {
                frame_cache_bytes: 0,
                layer_cache: false,
                ..RendererConfig::default()
            },
        );
        renderer
            .providers_mut()
            .register(Arc::new(crate::render::ShapeProvider::new()));
        let square = ShapeGroup::new()
            .with(ShapeItem::Path(PathItem {
                source: PathSource::Rect(RectShape {
                    size: [100.0, 100.0],
                    position: [0.0, 0.0],
                    roundness: 0.0,
                }),
                direction: Direction::Normal,
            }))
            .with(ShapeItem::Paint(Paint {
                kind: PaintKind::Fill(FillRule::NonZero),
                brush: Brush::Solid([1.0, 0.5, 0.2, 1.0]),
                opacity: 1.0,
                blend: BlendMode::Normal,
                composite: Composite::Below,
            }));
        let scene = Arc::new(VectorScene::from_group(&square));
        let path = bae_model::PrimPath::new("/comps/C").unwrap();
        ALONE.with(|n| n.set(0));
        for frame in 0..4 {
            let mut comp = RenderComp::new(path.clone(), 256, 256);
            for i in 0..20 {
                let prim = path.child(&format!("l{i}")).unwrap();
                let mut layer = RenderLayer::new(
                    prim.clone(),
                    LayerContent::Custom(CustomContent {
                        provider: crate::SHAPE_PROVIDER.to_owned(),
                        prim,
                        size: None,
                        hash: scene.content_hash(),
                        data: scene.clone(),
                    }),
                );
                layer.transform = glam::DAffine2::from_scale_angle_translation(
                    glam::DVec2::ONE,
                    0.1 + 0.05 * f64::from(i + frame),
                    glam::DVec2::new(128.0, 128.0),
                );
                comp.layers.push(layer);
            }
            renderer
                .render_frame(&comp, &RenderRequest::full())
                .expect("the frame");
            assert_eq!(ALONE.with(std::cell::Cell::get), 0, "frame {frame}");
        }
    }

    /// Equal shapes in space, each at its own distance from a camera that moves, are drawn
    /// together: each has its own size in a frame, and none of them the size of the frame
    /// before. They were drawn one by one, a thousand of them in 220 ms.
    #[test]
    fn shapes_in_space_are_drawn_in_one_batch() {
        use crate::{
            BlendMode, Brush, Composite, Direction, FillRule, Paint, PaintKind, PathItem,
            PathSource, RectShape, ShapeGroup, ShapeItem, VectorScene,
        };
        use bae_render::{
            Camera, CustomContent, LayerContent, OutputAlpha, RenderComp, RenderLayer,
            RenderRequest, Renderer, RendererConfig,
        };
        use glam::{DMat4, DVec3};
        const ZOOM: f64 = 1000.0;
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        if VectorBackend::for_adapter(&gpu) != VectorBackend::Gpu {
            return;
        }
        let mut renderer = Renderer::with_config(
            gpu,
            RendererConfig {
                frame_cache_bytes: 0,
                layer_cache: false,
                ..RendererConfig::default()
            },
        );
        renderer
            .providers_mut()
            .register(Arc::new(crate::render::ShapeProvider::new()));
        let shape = ShapeGroup::new()
            .with(ShapeItem::Path(PathItem {
                source: PathSource::Rect(RectShape {
                    size: [90.0, 60.0],
                    position: [0.0, 0.0],
                    roundness: 20.0,
                }),
                direction: Direction::Normal,
            }))
            .with(ShapeItem::Paint(Paint {
                kind: PaintKind::Fill(FillRule::NonZero),
                brush: Brush::Solid([1.0, 0.5, 0.2, 1.0]),
                opacity: 1.0,
                blend: BlendMode::Normal,
                composite: Composite::Below,
            }));
        let scene = Arc::new(VectorScene::from_group(&shape));
        let path = bae_model::PrimPath::new("/comps/C").unwrap();
        // Side by side in a comp of 500 x 400, however far away.
        let comp = |layers: std::ops::Range<i32>, frame: i32| {
            let mut comp = RenderComp::new(path.clone(), 500, 400);
            let camera = DVec3::new(250.0, 200.0, -ZOOM);
            comp.camera = Some(Camera::new(DMat4::from_translation(camera), ZOOM));
            for i in layers {
                let prim = path.child(&format!("l{i}")).unwrap();
                let mut layer = RenderLayer::new(
                    prim.clone(),
                    LayerContent::Custom(CustomContent {
                        provider: crate::SHAPE_PROVIDER.to_owned(),
                        prim,
                        size: None,
                        hash: scene.content_hash(),
                        data: scene.clone(),
                    }),
                );
                let z = f64::from(i * 90 + frame * 13);
                let at = [
                    f64::from(i % 5) * 100.0 + 50.0,
                    f64::from(i / 5) * 100.0 + 50.0,
                ];
                let far = (ZOOM + z) / ZOOM;
                layer.matrix_3d = Some(DMat4::from_translation(DVec3::new(
                    camera.x + (at[0] - camera.x) * far,
                    camera.y + (at[1] - camera.y) * far,
                    z,
                )));
                comp.layers.push(layer);
            }
            comp
        };
        let draw = |renderer: &mut Renderer, comp: &RenderComp| {
            let frame = renderer
                .render_frame(comp, &RenderRequest::full())
                .expect("the frame");
            let draws = frame.stats.draw_calls;
            let picture = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
            (picture.data, draws)
        };
        ALONE.with(|n| n.set(0));
        for frame in 0..3 {
            let (all, draws) = draw(&mut renderer, &comp(0..20, frame));
            assert_eq!(ALONE.with(std::cell::Cell::get), 0, "frame {frame}");
            // From one atlas, without a copy each. (On a Mac the images of one texture are
            // drawn in one call, apart from one that is drawn texel for texel.)
            if cfg!(target_os = "macos") {
                assert!(draws <= 3, "frame {frame}: {draws} draws");
            }
            // Each as it is without the others.
            for i in [0, 7, 19] {
                let (one, _) = draw(&mut renderer, &comp(i..i + 1, frame));
                let mut texels = 0;
                for (a, b) in all.as_chunks::<4>().0.iter().zip(one.as_chunks::<4>().0) {
                    if b[3] > 0 {
                        texels += 1;
                        let apart = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
                        assert!(apart <= Some(2), "frame {frame}, shape {i}: {a:?} {b:?}");
                    }
                }
                assert!(texels > 500, "frame {frame}, shape {i}: {texels}");
            }
        }
    }

    /// A renderer that keeps nothing of the frame before; `None` where Vello does not draw.
    fn drawing_all() -> Option<bae_render::Renderer> {
        let gpu = bae_gpu::testing::shared_context()?;
        if VectorBackend::for_adapter(&gpu) != VectorBackend::Gpu {
            return None;
        }
        let config = bae_render::RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..bae_render::RendererConfig::default()
        };
        let mut renderer = bae_render::Renderer::with_config(gpu, config);
        renderer
            .providers_mut()
            .register(Arc::new(crate::render::ShapeProvider::new()));
        Some(renderer)
    }

    /// `count` layers of `stars` stars each, over each other and turned, somewhere in a
    /// picture of `size`; `more` says what else the `k`th is.
    fn starry(
        size: [u32; 2],
        count: usize,
        stars: usize,
        more: &dyn Fn(usize, &mut bae_render::RenderLayer),
    ) -> bae_render::RenderComp {
        use crate::{Brush, DrawItem, FillDraw, FillRule, StrokeDraw, StrokeStyle, VectorScene};
        use bae_render::{CustomContent, LayerContent, RenderComp, RenderLayer};
        let root = bae_model::PrimPath::new("/comps/C").unwrap();
        let mut comp = RenderComp::new(root.clone(), size[0], size[1]);
        for k in 0..count {
            let color = [
                0.2 + 0.1 * (k % 8) as f32,
                0.9 - 0.1 * (k % 7) as f32,
                0.4,
                1.0,
            ];
            let items = (0..stars).flat_map(|i| {
                let around = 8.0 * (i as f64).sqrt();
                let (sin, cos) = (i as f64 * 2.4).sin_cos();
                let path = crate::load::tests::star(around * cos, around * sin, 90.0, i as f64);
                [
                    DrawItem::Fill(FillDraw {
                        path: path.clone(),
                        transform: Affine::IDENTITY,
                        rule: FillRule::NonZero,
                        brush: Brush::Solid(color),
                        opacity: 0.8,
                    }),
                    DrawItem::Stroke(StrokeDraw {
                        path,
                        transform: Affine::IDENTITY,
                        style: StrokeStyle {
                            width: 5.0,
                            ..StrokeStyle::default()
                        },
                        brush: Brush::Solid([0.1, 0.1, 0.5, 1.0]),
                        opacity: 1.0,
                        outline: None,
                    }),
                ]
            });
            let scene = Arc::new(VectorScene {
                items: items.collect(),
            });
            let prim = root.child(&format!("l{k}")).unwrap();
            let mut layer = RenderLayer::new(
                prim.clone(),
                LayerContent::Custom(CustomContent {
                    provider: crate::SHAPE_PROVIDER.to_owned(),
                    prim,
                    size: None,
                    hash: scene.content_hash(),
                    data: scene,
                }),
            );
            let at = glam::DVec2::new(
                (k * 97 % 300) as f64 / 300.0 * f64::from(size[0]),
                (k * 61 % 200) as f64 / 200.0 * f64::from(size[1]),
            );
            layer.transform =
                glam::DAffine2::from_scale_angle_translation(glam::DVec2::ONE, 0.13 * k as f64, at);
            more(k, &mut layer);
            comp.layers.push(layer);
        }
        comp
    }

    /// `comp` drawn with batches filled to `full`: its pixels, how many renders of Vello they
    /// took and how many layers were drawn on their own.
    fn filled_to(
        full: f64,
        renderer: &mut bae_render::Renderer,
        comp: &bae_render::RenderComp,
        resolution: bae_render::Resolution,
    ) -> (Vec<u8>, u32, u32) {
        use crate::load::tests::FILLED;
        let before = FILLED.with(|f| f.replace(full));
        DRAWN.with(|n| n.set(0));
        ALONE.with(|n| n.set(0));
        let request = bae_render::RenderRequest {
            resolution,
            ..bae_render::RenderRequest::full()
        };
        let frame = renderer.render_frame(comp, &request).expect("the frame");
        let picture = renderer
            .read_rgba8(&frame, bae_render::OutputAlpha::Straight)
            .unwrap();
        FILLED.with(|f| f.set(before));
        let count =
            |n: &'static std::thread::LocalKey<std::cell::Cell<u32>>| n.with(std::cell::Cell::get);
        (picture.data, count(&DRAWN), count(&ALONE))
    }

    /// The same picture. Vello adds up the lines of a tile in the order the GPU comes to them:
    /// drawn twice in one way, a few values in a million are one step off.
    fn same(a: &[u8], b: &[u8], what: &str) {
        assert_eq!(a.len(), b.len(), "{what}");
        assert!(a.iter().any(|v| *v > 0), "{what}: nothing is drawn");
        let off = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
        let (most, count) = off.fold((0, 0), |(most, n), d| (d.max(most), n + usize::from(d > 0)));
        assert!(
            most <= 1 && count <= 20 + a.len() / 100_000,
            "{what}: {count} of {} values differ, by {most} at most",
            a.len()
        );
    }

    /// Forty layers cut into many renders make the picture of one render, and of each layer
    /// on its own.
    fn cut_makes_no_difference(more: &dyn Fn(usize, &mut bae_render::RenderLayer)) {
        use bae_render::Resolution;
        let Some(mut renderer) = drawing_all() else {
            return;
        };
        for (size, resolution) in [
            ([600, 400], Resolution::Full),
            ([600, 400], Resolution::Half),
            ([7680, 4320], Resolution::Full),
        ] {
            let what = format!("{size:?} {resolution:?}");
            let comp = starry(size, 40, 1, more);
            let mut draw = |full| filled_to(full, &mut renderer, &comp, resolution);
            // The first frame of a comp makes its textures, later ones use them again: that is
            // in the last bits too, cut or not.
            draw(0.85);
            let (whole, renders, alone) = draw(0.85);
            assert_eq!(alone, 0, "{what}: none is drawn on its own");
            let (cut, cuts, alone) = draw(0.005);
            assert_eq!(alone, 0, "{what}: none is drawn on its own");
            assert!(cuts > renders + 2, "{what}: {renders} and {cuts} renders");
            same(&whole, &cut, &what);
            // Room for not even one: the batch leaves them all to their layers.
            let (_, none, alone) = draw(0.000_1);
            assert_eq!((none, alone > 0), (0, true), "{what}");
        }
    }

    /// As many layers as one render has room for, and one more: all there in both, as when
    /// each is drawn on its own.
    #[test]
    fn a_batch_as_full_as_it_gets_is_drawn() {
        use bae_render::Resolution;
        let Some(mut renderer) = drawing_all() else {
            return;
        };
        for (size, resolution) in [
            ([3840, 2160], Resolution::Full),
            ([3840, 2160], Resolution::Half),
            ([7680, 4320], Resolution::Full),
        ] {
            let what = format!("{size:?} {resolution:?}");
            let mut draw = |full, count| {
                let comp = starry(size, count, 60, &|_, _| ());
                filled_to(full, &mut renderer, &comp, resolution)
            };
            draw(0.85, 1);
            let each = USED.with(std::cell::Cell::get);
            let mut count = (0.85 / each) as usize;
            while draw(0.85, count).1 > 1 {
                count -= 1;
            }
            while draw(0.85, count + 1).1 == 1 {
                count += 1;
            }
            for (count, renders) in [(count, 1), (count + 1, 2)] {
                let what = format!("{count} layers, {what}");
                let (picture, drawn, alone) = draw(0.85, count);
                assert_eq!((drawn, alone), (renders, 0), "{what}");
                let (apart, drawn, alone) = draw(1.5 * each, count);
                // (Two small ones may share a render.)
                assert!(drawn as usize + 3 > count && alone == 0, "{what}: {drawn}");
                same(&picture, &apart, &what);
            }
        }
    }

    /// A layer that is too much for a render of its own is drawn in parts. One that is too much
    /// for a render in one spot is missing, the others are there; and each frame says so, one that comes from a cache and one with the comp in it too.
    #[test]
    fn a_layer_that_is_too_much_is_said_to_be_missing() {
        use bae_render::{LayerContent, OutputAlpha, RenderComp, RenderLayer, RenderRequest};
        let Some(mut renderer) = drawing_all() else {
            return;
        };
        let gpu = bae_gpu::testing::shared_context().unwrap();
        let mut keeping = bae_render::Renderer::new(gpu);
        let shapes = Arc::new(crate::render::ShapeProvider::new());
        keeping.providers_mut().register(shapes);
        let size = [1920, 1080];
        let mut comp = starry(size, 3, 1, &|_, _| ());
        let crowd = |n| starry(size, 1, n, &|_, _| ()).layers[0].content.clone();
        comp.layers[1].content = crowd(9000);
        let frame = keeping.render_frame(&comp, &RenderRequest::full()).unwrap();
        assert!(frame.effect_failures.is_empty(), "drawn in parts");
        comp.layers[1].content = crowd(60_000);
        comp.layers[1].transform = glam::DAffine2::from_scale(glam::DVec2::splat(0.02));
        let crowded = comp.layers[1].path.clone();
        let missing = |frame: &bae_render::RenderedFrame| {
            let said = frame.effect_failures.iter();
            said.map(|f| (f.effect.clone(), f.message.clone()))
                .collect::<Vec<_>>()
        };
        let told = vec![(
            crowded.as_str().to_owned(),
            bae_render::TOO_MANY_SHAPES.to_owned(),
        )];
        let request = RenderRequest::full();
        let mut outer = RenderComp::new(bae_model::PrimPath::new("/comps/O").unwrap(), 1920, 1080);
        outer.layers = vec![RenderLayer::new(
            outer.path.child("l").unwrap(),
            LayerContent::Comp(Arc::new(comp.clone())),
        )];
        for frame in 0..3 {
            for comp in [&mut comp, &mut outer] {
                comp.time = bae_model::Time::from_flicks(frame);
                let frame = keeping.render_frame(comp, &request).expect("the frame");
                assert_eq!(missing(&frame), told, "{} {frame:?}", comp.path);
            }
        }
        assert_eq!(bae_render::source::undrawn_layer(), Some(crowded));
        let mut picture = |comp: &RenderComp| {
            let frame = renderer.render_frame(comp, &request).expect("the frame");
            let pixels = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
            (missing(&frame).len(), pixels.data)
        };
        let (_, _) = picture(&comp);
        let (one, with) = picture(&comp);
        comp.layers.remove(1);
        let (none, without) = picture(&comp);
        assert_eq!((one, none), (1, 0));
        same(&with, &without, "the other layers");
    }

    #[test]
    fn a_cut_batch_keeps_the_order_of_its_layers() {
        cut_makes_no_difference(&|_, _| ());
    }

    #[test]
    fn a_cut_batch_keeps_blending_modes() {
        use bae_render::BlendMode;
        cut_makes_no_difference(&|k, layer| {
            layer.blend_mode = match k % 4 {
                1 => BlendMode::Multiply,
                2 => BlendMode::Screen,
                3 => BlendMode::Difference,
                _ => BlendMode::Normal,
            };
        });
    }

    #[test]
    fn a_cut_batch_keeps_masks_and_mattes() {
        cut_makes_no_difference(&|k, layer| {
            if k % 3 == 1 {
                layer.masks.push(bae_render::RenderMask {
                    path: layer.path.child("m").unwrap(),
                    shape: bae_render::fixture::rect_path(-60.0, -40.0, 120.0, 90.0),
                    mode: bae_render::MaskMode::Add,
                    inverted: k % 2 == 0,
                    opacity: 0.7,
                    feather: [6.0; 2],
                    expansion: 0.0,
                    linear_falloff: false,
                    motion: Vec::new(),
                });
            }
            if k % 5 == 4 {
                layer.track_matte = Some(bae_render::TrackMatte {
                    layer: k - 1,
                    mode: match k % 2 {
                        0 => bae_render::TrackMatteMode::Alpha,
                        _ => bae_render::TrackMatteMode::LumaInverted,
                    },
                });
            }
        });
    }

    #[test]
    fn a_cut_batch_keeps_layers_in_space() {
        cut_makes_no_difference(&|k, layer| {
            if k % 2 == 1 {
                let at = layer.transform.translation.extend(k as f64);
                layer.matrix_3d =
                    Some(glam::DMat4::from_translation(at) * glam::DMat4::from_rotation_y(0.4));
            }
        });
    }

    /// Hands its input on, as an effect of a plug-in or as one of BAE's.
    struct HandsOn(bae_model::EffectDef);

    impl bae_render::Effect for HandsOn {
        fn def(&self) -> &bae_model::EffectDef {
            &self.0
        }

        fn render(
            &self,
            _: &mut bae_render::EncodeContext<'_>,
            _: &bae_render::EffectParams<'_>,
            input: &GpuImage,
            _: IRect,
        ) -> Result<GpuImage, bae_render::RenderError> {
            Ok(input.clone())
        }
    }

    /// What a plug-in gets of a shape is the same to the last bit whatever is drawn beside
    /// it: a comp's other shapes, or the frames drawn ahead. (Sapphire's S_Brush made other
    /// strokes of a step's difference in two pixels.)
    #[test]
    fn a_plug_in_gets_the_same_shape_whatever_is_drawn_with_it() {
        use crate::{
            BlendMode, Brush, Composite, Direction, FillRule, Paint, PaintKind, PathItem,
            PathSource, RectShape, ShapeGroup, ShapeItem, VectorScene,
        };
        use bae_render::{
            CustomContent, LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest,
            Renderer, RendererConfig,
        };
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        if VectorBackend::for_adapter(&gpu) != VectorBackend::Gpu {
            return;
        }
        let config = RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..RendererConfig::default()
        };
        let mut renderer = Renderer::with_config(gpu.clone(), config);
        let providers = renderer.providers_mut();
        providers.register(Arc::new(crate::render::ShapeProvider::new()));
        let def = bae_model::EffectDef {
            match_name: "test.plug-in".into(),
            name: "Plug-in".into(),
            category: String::new(),
            plugin: Some(bae_model::effect::PluginRef {
                id: "test".into(),
                version: "1".into(),
            }),
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        };
        renderer.effects_mut().register(Arc::new(HandsOn(def)));
        let shape = |side: f64| {
            let group = ShapeGroup::new()
                .with(ShapeItem::Path(PathItem {
                    source: PathSource::Rect(RectShape {
                        size: [side, side * 0.8],
                        position: [0.0, 0.0],
                        roundness: 23.0,
                    }),
                    direction: Direction::Normal,
                }))
                .with(ShapeItem::Paint(Paint {
                    kind: PaintKind::Fill(FillRule::NonZero),
                    brush: Brush::Solid([1.0, 0.5, 0.2, 1.0]),
                    opacity: 1.0,
                    blend: BlendMode::Normal,
                    composite: Composite::Below,
                }));
            Arc::new(VectorScene::from_group(&group))
        };
        let path = bae_model::PrimPath::new("/comps/C").unwrap();
        let layer = |name: &str, side: f64, turned: f64, at: [f64; 2]| {
            let prim = path.child(name).unwrap();
            let scene = shape(side);
            let content = CustomContent {
                provider: crate::SHAPE_PROVIDER.to_owned(),
                prim: prim.clone(),
                size: None,
                hash: scene.content_hash(),
                data: scene,
            };
            let mut layer = RenderLayer::new(prim, LayerContent::Custom(content));
            let (one, at) = (glam::DVec2::ONE, glam::DVec2::from_array(at));
            layer.transform = glam::DAffine2::from_scale_angle_translation(one, turned, at);
            layer
        };
        // The left half of the comp, with the shape a plug-in gets.
        let mut left = |frame: u32, others: u32| {
            let mut comp = RenderComp::new(path.clone(), 640, 320);
            for i in 0..others {
                let at = [480.0, 60.0 + 40.0 * f64::from(i)];
                let name = format!("other{i}");
                comp.layers
                    .push(layer(&name, 230.0 + f64::from(i), 0.02, at));
            }
            let t = f64::from(frame);
            let at = [140.0 + 4.0 * t, 150.0 - 0.2 * t];
            let mut own = layer("own", 170.0, 0.3 + 0.07 * t, at);
            own.effects.push(RenderEffect {
                path: own.path.child("fx").unwrap(),
                effect: "test.plug-in".into(),
                enabled: true,
                params: Vec::new(),
            });
            comp.layers.push(own);
            let drawn = renderer
                .render_frame(&comp, &RenderRequest::full())
                .unwrap();
            let pixels = bae_render::testing::read_pixels(&gpu, &drawn.image).unwrap();
            let rows = pixels.chunks(640).flat_map(|row| row[..320].to_vec());
            rows.collect::<Vec<[f32; 4]>>()
        };
        let mut other = 0;
        for frame in 0..12 {
            let alone = left(frame, 0);
            assert!(alone.iter().any(|p| p[3] > 0.9), "frame {frame}");
            let beside = left(frame, 5);
            other += alone.iter().zip(&beside).filter(|(a, b)| a != b).count();
        }
        assert_eq!(other, 0, "pixels that are not the same");
    }

    fn job(w: u32, h: u32) -> Job {
        Job {
            draw: Arc::new(crate::scene::VectorScene::default()),
            memo: Arc::default(),
            roi: IRect::from_size(w, h),
            scale: 1.0,
            size: [w, h],
            kept: None,
            uses: 1,
            group: 0,
        }
    }

    /// A group is packed as if there were nothing else.
    #[test]
    fn a_group_has_atlases_of_its_own() {
        let mut jobs: Vec<Job> = (0..30).map(|i| job(20 + 9 * i, 200 - 5 * i)).collect();
        jobs.iter_mut().take(10).for_each(|job| job.group = 1);
        let atlases = pack(&jobs);
        let alone = pack(&jobs[..10]);
        assert_eq!([atlases.len(), alone.len()], [2, 1]);
        let slots = |a: &Atlas| -> Vec<_> { a.slots.iter().map(|s| (s.job, s.at)).collect() };
        assert_eq!(slots(&atlases[1]), slots(&alone[0]));
        assert_eq!(atlases[1].size, alone[0].size);
    }

    #[test]
    fn slots_do_not_overlap_and_stay_in_their_atlas() {
        let jobs: Vec<Job> = (0..300)
            .map(|i| job(20 + (i * 37) % 600, 10 + (i * 53) % 300))
            .chain([job(5000, 10)])
            .collect();
        let atlases = pack(&jobs);
        let placed: usize = atlases.iter().map(|a| a.slots.len()).sum();
        assert_eq!(placed, 300, "the one wider than an atlas renders alone");
        for atlas in &atlases {
            assert!(atlas.size[0] <= ATLAS_SIDE && atlas.size[1] <= ATLAS_SIDE);
            let rects: Vec<[u32; 4]> = atlas
                .slots
                .iter()
                .map(|s| {
                    let [w, h] = jobs[s.job].size;
                    [s.at[0], s.at[1], s.at[0] + w, s.at[1] + h]
                })
                .collect();
            for (r, s) in rects.iter().zip(&atlas.slots) {
                assert!(r[2] <= atlas.size[0] && r[3] <= atlas.size[1]);
                assert!(s.at[0] % TILE == 0 && s.at[1] % TILE == 0, "on a tile");
            }
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
                    assert!(apart, "{a:?} {b:?}");
                }
            }
        }
    }
}

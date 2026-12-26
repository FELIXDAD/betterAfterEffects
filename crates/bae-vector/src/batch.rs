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
        for atlas in pack(&jobs) {
            let mut scene = vello::Scene::new();
            for slot in &atlas.slots {
                let job = &jobs[slot.job];
                let [x, y] = slot.at.map(f64::from);
                let viewport =
                    Rect::new(x, y, x + f64::from(job.size[0]), y + f64::from(job.size[1]));
                // Glyphs reaching past the region stay out of the next slot.
                scene.push_clip_layer(peniko::Fill::NonZero, Affine::IDENTITY, &viewport);
                let to_texels = Affine::translate((x, y))
                    * Affine::scale(job.scale)
                    * Affine::translate((-f64::from(job.roi.x0), -f64::from(job.roi.y0)));
                job.draw.encode(&mut scene, to_texels, viewport);
                scene.pop_layer();
            }
            // Atlases and rasters come from the renderer's texture pool: the
            // next frame reuses them instead of making new textures.
            let [w, h] = atlas.size;
            let Ok(texture) = target.allocate(VELLO_FORMAT, IRect::from_size(w, h), 1.0, [w, h])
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
                let Ok(mut own) = target.allocate(VELLO_FORMAT, job.roi, 1.0 / job.scale, job.size)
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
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

//! Mask execution (see [`crate::mask`]): the masks of a frame are rasterised and
//! feathered in shared atlas pages, so all masks of a page cost three render
//! passes (coverage, resolve + horizontal feather, vertical feather) plus one
//! accumulator pass for layers with several masks – instead of three per mask.
//!
//! Every mask of the frame is drawn before its first node. Those of many large
//! layers would take more memory than the layers themselves: a frame with more
//! than is kept for the next ([`stay`]) draws each part's masks with that part
//! ([`super::steps`]), and their pages are free again after it.
//!
//! Each raster (and each accumulator) is a region of a page with a one-texel
//! zero gutter around it; draws are scissored to their region and reads stay in
//! it, so regions never see each other.
//!
//! Everything is computed in region-local texels, so a region's texels do not
//! depend on where the atlas put it. The feathered pages stay for the next
//! frame ([`Kept`]): a raster whose inputs are the same bit for bit is not
//! drawn again but kept in place (same layout) or copied to its new region,
//! so a layer that only moves (its masks live in layer space) rasterises and
//! feathers nothing, and every frame is what drawing it from scratch gives.

use super::{ExecCtx, MaskBuffers};
use crate::error::RenderError;
use crate::gpu::{EdgeData, MASK_ACCUM_FORMAT, MASK_FORMAT, MaskBlend, MaskPassData};
use crate::graph::{MaskNode, MaskRaster, NodeKind, RenderGraph};
use std::hash::{Hash, Hasher};

use crate::mask::{Expansion, MASK_EVEN_ODD, OutlineTile, kernel_norm, kernel_radius};
use crate::pool::TexturePool;
use crate::source::GpuImage;
use crate::{IRect, MaskMode};
use bae_gpu::wgpu;

/// Where a mask node's output lives.
#[derive(Clone)]
pub(super) struct MaskOut {
    /// The atlas page (the region is part of it).
    pub image: GpuImage,
    /// Texel offset of the region in the page.
    pub origin: [f64; 2],
    /// Region size in texels.
    pub texels: [f64; 2],
    /// Layer pixel at the corner of the mask's texel (0, 0) (of the whole
    /// raster or accumulator; the region holds its window).
    pub px_origin: [f64; 2],
    /// Layer pixels per texel along x and y.
    pub scale: [f64; 2],
    /// The window's first texel (the region's texel (0, 0)).
    pub window: [f64; 2],
}

/// A region of an atlas page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    page: usize,
    origin: [u32; 2],
    size: [u32; 2],
}

/// Texels of a page, unless one region has more. What a page is drawn through
/// (coverage, resolve) takes three times its memory, and is made once for all
/// pages.
pub(super) const PAGE_TEXELS: u64 = 4096 * 4096;

/// Texels of a page on a card with memory of its own, of which `room` bytes are free: a
/// quarter of them, at most, for what it is drawn through. Every page is two or three
/// passes and waits for the one before, so there should be few. (It doubles: frames that
/// have a little more or less room than the last use the same textures.)
pub(super) fn page_texels(room: u64) -> u64 {
    let times = room / (4 * 6 * PAGE_TEXELS);
    PAGE_TEXELS << times.max(1).ilog2()
}

/// Shelf packing (tallest first) with a one-texel gutter around every region.
/// Returns the places (in input order) and the page sizes (all as wide), of
/// `most` texels each unless one region has more.
fn pack(sizes: &[[u32; 2]], limit: u32, most: u64) -> (Vec<Place>, Vec<[u32; 2]>) {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i][1]));
    let max_w = sizes.iter().map(|s| s[0]).max().unwrap_or(1);
    let area: f64 = sizes
        .iter()
        .map(|s| f64::from(s[0] + 1) * f64::from(s[1] + 1))
        .sum();
    let width = (area.min(most as f64).sqrt().ceil() as u32)
        .max(max_w + 2)
        .max(256)
        .min(limit);
    let max_h = sizes.iter().map(|s| s[1]).max().unwrap_or(1);
    let height = (most / u64::from(width)) as u32;
    let height = height.max(max_h + 2).min(limit);
    let mut places = vec![Place::default(); sizes.len()];
    let mut pages = vec![[width, 1u32]];
    let (mut x, mut y, mut shelf) = (1u32, 1u32, 0u32);
    for i in order {
        let [w, h] = sizes[i];
        if x + w + 1 > width {
            y += shelf + 1;
            x = 1;
            shelf = 0;
        }
        if y + h + 1 > height {
            pages.push([width, 1]);
            x = 1;
            y = 1;
            shelf = 0;
        }
        let page = pages.len() - 1;
        places[i] = Place {
            page,
            origin: [x, y],
            size: [w, h],
        };
        x += w + 1;
        shelf = shelf.max(h);
        pages[page][1] = pages[page][1].max(y + h + 1);
    }
    (places, pages)
}

fn rect_of(place: &Place) -> [f32; 4] {
    [
        place.origin[0] as f32,
        place.origin[1] as f32,
        place.size[0] as f32,
        place.size[1] as f32,
    ]
}

/// One scissored draw of a pass: target region, record (or edge range).
#[derive(Clone, Copy)]
struct Draw {
    scissor: Place,
    first: u32,
    count: u32,
    blend: MaskBlend,
    /// Source page for the bind group (index into the pass's sources).
    source: usize,
}

/// Draws of an accumulator page that follow one another in a pass. A mask's
/// difference from what is merged before it reads that: a copy of its layer's
/// region is made first.
#[derive(Default)]
struct Round {
    copied: Vec<Place>,
    draws: Vec<Draw>,
}

/// The texels of `node`'s accumulator at `place` that the raster `r` reaches:
/// its window and the texel around it that a bilinear sample blends into.
fn part_of(node: &MaskNode, r: &MaskRaster, place: &Place) -> Option<Place> {
    let corner = [node.rect.x0, node.rect.y0].map(f64::from);
    let own = [r.rect.x0, r.rect.y0].map(f64::from);
    let mut part = *place;
    for i in 0..2 {
        // Raster texels → layer pixels → accumulator texels → its window's.
        let at = |texel: f64| {
            (own[i] + texel * r.pixel_scale[i] - corner[i]) / node.pixel_scale
                - f64::from(node.window[i])
        };
        let size = f64::from(place.size[i]);
        let lo = at(f64::from(r.window[i]) - 1.0).floor().clamp(0.0, size) as u32;
        let hi = at(f64::from(r.window[i + 2]) + 1.0).ceil().clamp(0.0, size) as u32;
        if hi <= lo {
            return None;
        }
        part.origin[i] += lo;
        part.size[i] = hi - lo;
    }
    Some(part)
}

/// The texels a mask node takes: those of its rasters and, with several, of what
/// they are merged into (a part's rasters are all drawn before that).
pub(super) fn texels_of(node: &MaskNode) -> u64 {
    let [x0, y0, x1, y1] = node.window;
    let merged = u64::from(x1 - x0) * u64::from(y1 - y0);
    let rasters: u64 = node.rasters.iter().map(area).sum();
    rasters + if node.is_single() { 0 } else { merged }
}

/// The texels of a mask node's largest raster.
pub(super) fn largest_texels(node: &MaskNode) -> u64 {
    node.rasters.iter().map(area).max().unwrap_or(0)
}

fn area(raster: &MaskRaster) -> u64 {
    raster.texels().map(u64::from).iter().product()
}

/// Whether the frame's masks are few enough to be drawn all at once and kept
/// for the next frame ([`Kept`]).
pub(super) fn stay(graph: &RenderGraph, needed: &[bool]) -> bool {
    let texel = u64::from(MASK_FORMAT.block_copy_size(None).unwrap_or(2));
    let bytes: u64 = (graph.nodes.iter().zip(needed))
        .filter(|(_, needed)| **needed)
        .map(|(node, _)| match &node.kind {
            NodeKind::Mask(m) => m.rasters.iter().map(area).sum::<u64>() * texel,
            _ => 0,
        })
        .sum();
    // Tests draw small frames in parts.
    let most = crate::testing::frame_budget().unwrap_or(MAX_KEPT_BYTES);
    bytes <= most.min(MAX_KEPT_BYTES)
}

/// Encodes the mask nodes `nodes` of `graph`: their images are then in
/// [`ExecCtx::mask_outs`]. `page`: [`super::steps::mask_page`]. `stay`: they are all
/// of the frame's, and kept for the next.
#[allow(clippy::too_many_arguments)]
pub(super) fn encode(
    ctx: &mut ExecCtx<'_>,
    encoder: &mut wgpu::CommandEncoder,
    pool: &mut TexturePool,
    buffers: &mut MaskBuffers,
    graph: &RenderGraph,
    nodes: impl Iterator<Item = usize>,
    page: u64,
    stay: bool,
) -> Result<(), RenderError> {
    let nodes: Vec<(usize, &MaskNode)> = nodes
        .filter_map(|i| match &graph.nodes[i].kind {
            NodeKind::Mask(m) if !m.rasters.is_empty() => Some((i, m)),
            _ => None,
        })
        .collect();
    if nodes.is_empty() {
        return Ok(());
    }
    let batch = buffers.batches;
    buffers.batches += 1;
    if buffers.records.len() == batch {
        buffers.records.push(Default::default());
    }
    let gpu = ctx.gpu.clone();
    let device = gpu.device();
    let limit = device.limits().max_texture_dimension_2d;

    // Rasters, packed.
    let rasters: Vec<(usize, &MaskRaster)> = nodes
        .iter()
        .flat_map(|(n, m)| m.rasters.iter().map(move |r| (*n, r)))
        .collect();
    let sizes: Vec<[u32; 2]> = rasters
        .iter()
        .map(|(_, r)| r.texels().map(|v| v.clamp(1, limit - 2)))
        .collect();
    let (places, pages) = pack(&sizes, limit, page);
    let page_image = |pool: &mut TexturePool, format, size: [u32; 2]| {
        pool.acquire_texels(
            device,
            format,
            IRect::from_size(size[0], size[1]),
            1.0,
            size,
        )
    };

    // What the frame before drew. A raster with the same inputs (bit for
    // bit) is not drawn again: in place when the atlas has the same layout,
    // else copied from the kept page to its new region (a region's texels do
    // not depend on where it is).
    let inputs: Vec<RasterInputs> = rasters
        .iter()
        .zip(&sizes)
        .map(|((_, r), size)| RasterInputs::of(r, *size))
        .collect();
    let kept = buffers.kept.take();
    let found: Vec<Option<usize>> = match &kept {
        Some(k) => inputs
            .iter()
            .enumerate()
            .map(|(i, input)| k.find(i, input))
            .collect(),
        None => vec![None; rasters.len()],
    };
    let matched = found.iter().any(Option::is_some);
    let idle = match &kept {
        Some(k) if !matched => k.idle + 1,
        _ => 0,
    };
    let (old_pages, in_place) = match kept {
        Some(k) if k.pages_in_budget() => {
            let in_place = k.places == places && k.pages == pages;
            (k.feathered.map(|f| (f.0, k.places, f.1)), in_place)
        }
        _ => (None, false),
    };
    // Per raster: `None` to draw it, else where its texels are (page, region).
    let reuse: Vec<Option<(GpuImage, Place)>> = match &old_pages {
        Some((images, old_places, _)) => found
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let j = (*f)?;
                (!in_place || j == i).then(|| {
                    let place = old_places[j];
                    (images[place.page].clone(), place)
                })
            })
            .collect(),
        None => vec![None; rasters.len()],
    };
    let fresh: Vec<bool> = reuse.iter().map(Option::is_none).collect();
    // Pages with a raster to draw, those with one feathered from top to bottom
    // (on the others that pass would change nothing), and those keeping some
    // of their texels.
    let mut dirty = vec![false; pages.len()];
    let mut soft = vec![false; pages.len()];
    let mut keeps = vec![false; pages.len()];
    for ((place, fresh), (_, r)) in places.iter().zip(&fresh).zip(&rasters) {
        if *fresh {
            dirty[place.page] = true;
            soft[place.page] |= kernel_radius(r.sigma[1]) > 0;
        } else if in_place {
            keeps[place.page] = true;
        }
    }
    let (feathered, charge) = match old_pages {
        Some((images, _, charge)) if in_place => (images, Some(charge)),
        _ => {
            let mut feathered = Vec::with_capacity(pages.len());
            for size in &pages {
                feathered.push(page_image(pool, MASK_FORMAT, *size)?);
            }
            (feathered, None)
        }
    };
    // What the pages are drawn through, one after the other.
    let height = (pages.iter().zip(&dirty))
        .filter(|(_, dirty)| **dirty)
        .map(|(size, _)| size[1])
        .max();
    let through = match height {
        Some(height) => {
            let size = [pages[0][0], height];
            let accum = page_image(pool, MASK_ACCUM_FORMAT, size)?;
            let resolved = match soft.contains(&true) {
                true => Some(page_image(pool, MASK_FORMAT, size)?),
                false => None,
            };
            Some((accum, resolved))
        }
        None => None,
    };

    // Edges (atlas texels) and pass records. Outline tiles draw with the
    // edges; the segments they test follow all draws in the buffer.
    let mut edges: Vec<EdgeData> = Vec::new();
    let mut segments: Vec<EdgeData> = Vec::new();
    let mut records: Vec<MaskPassData> = Vec::new();
    let mut edge_draws: Vec<Vec<Draw>> = (0..pages.len()).map(|_| Vec::new()).collect();
    let mut h_draws: Vec<Vec<Draw>> = (0..pages.len()).map(|_| Vec::new()).collect();
    let mut v_draws: Vec<Vec<Draw>> = (0..pages.len()).map(|_| Vec::new()).collect();
    let rule = u32::from(MASK_EVEN_ODD);
    for (((_, r), place), _) in rasters
        .iter()
        .zip(&places)
        .zip(&fresh)
        .filter(|(_, fresh)| **fresh)
    {
        let (accum, _) = through.as_ref().expect("a dirty page");
        let [ox, oy] = place.origin.map(|v| v as f32);
        let lo = [r.window[0] as f32, r.window[1] as f32];
        let size = {
            let [w, h] = accum.texture_size();
            [w as f32, h as f32]
        };
        let first = edges.len() as u32;
        // Edges stay in the whole raster's texels; the page holds the window.
        edges.extend(r.edges.iter().map(|e| EdgeData {
            p0: e.p0,
            p1: e.p1,
            origin: [ox - lo[0], oy - lo[1]],
            size,
            xmax: r.xmax,
            chan: 0,
            weight: e.weight,
            _pad: 0.0,
        }));
        let ps = r.pixel_scale.map(|v| v as f32);
        let base = segments.len() as u32;
        edges.extend(r.outline.tiles.iter().map(|t| EdgeData {
            p0: [t.texels[0] as f32, t.texels[1] as f32],
            p1: [t.texels[2] as f32, t.texels[3] as f32],
            origin: [ox - lo[0], oy - lo[1]],
            size,
            xmax: r.outline.distance,
            chan: 2,
            // Made absolute below.
            weight: (base + t.segments[0]) as f32,
            _pad: t.segments[1] as f32,
        }));
        segments.extend(r.outline.segments.iter().map(|s| EdgeData {
            p0: [s[0], s[1]],
            p1: [s[2], s[3]],
            origin: ps,
            chan: 3,
            ..EdgeData::default()
        }));
        let count = (edges.len() as u32) - first;
        if count > 0 {
            edge_draws[place.page].push(Draw {
                scissor: *place,
                first,
                count,
                blend: MaskBlend::Replace,
                source: 0,
            });
        }
        let [sx, sy] = r.sigma;
        let expansion = match r.expansion {
            Expansion::None => 0,
            Expansion::Grow => 1,
            Expansion::Shrink => 2,
        };
        let map = [1.0, 1.0, 0.0, 0.0];
        let origin = [ox, oy, 0.0, 0.0];
        let window = [lo[0], lo[1], lo[0], lo[1]];
        h_draws[place.page].push(Draw {
            scissor: *place,
            first: records.len() as u32,
            count: 1,
            blend: MaskBlend::Replace,
            source: place.page,
        });
        records.push(MaskPassData {
            map,
            origin,
            window,
            blur: [1.0, 0.0, sx, kernel_radius(sx) as f32],
            value: [0.0, 1.0, kernel_norm(sx), 0.0],
            mode: [0, rule, expansion, 0],
            src_rect: rect_of(place),
        });
        v_draws[place.page].push(Draw {
            scissor: *place,
            first: records.len() as u32,
            count: 1,
            blend: MaskBlend::Replace,
            source: place.page,
        });
        records.push(MaskPassData {
            map,
            origin,
            window,
            blur: [0.0, 1.0, sy, kernel_radius(sy) as f32],
            value: [0.0, 1.0, kernel_norm(sy), 0.0],
            mode: [1, 0, 0, 0],
            src_rect: rect_of(place),
        });
    }

    // Accumulators of layers with several masks, packed into their own pages.
    let multi: Vec<(usize, &MaskNode)> = nodes
        .iter()
        .filter(|(_, m)| !m.is_single())
        .copied()
        .collect();
    let acc_sizes: Vec<[u32; 2]> = multi
        .iter()
        .map(|(_, m)| {
            let [x0, y0, x1, y1] = m.window;
            [x1 - x0, y1 - y0].map(|v| v.clamp(1, limit - 2))
        })
        .collect();
    let (acc_places, acc_pages) = pack(&acc_sizes, limit, page);
    let acc_pages = if multi.is_empty() {
        Vec::new()
    } else {
        acc_pages
    };
    let mut acc_images = Vec::with_capacity(acc_pages.len());
    for size in &acc_pages {
        acc_images.push(page_image(pool, MASK_FORMAT, *size)?);
    }
    let mut acc_rounds: Vec<Vec<Round>> =
        (acc_pages.iter()).map(|_| vec![Round::default()]).collect();
    for ((n, m), place) in multi.iter().zip(&acc_places) {
        let ps = m.pixel_scale;
        let [ax, ay] = place.origin.map(f64::from);
        let first_raster = rasters
            .iter()
            .position(|(rn, _)| rn == n)
            .expect("rasters of a mask node");
        if m.init > 0.0 {
            // Start from 1: a constant draw (value 1 + 0 · sample).
            acc_rounds[place.page][0].draws.push(Draw {
                scissor: *place,
                first: records.len() as u32,
                count: 1,
                blend: MaskBlend::Replace,
                source: places[first_raster].page,
            });
            records.push(MaskPassData {
                map: [1.0, 1.0, 0.0, 0.0],
                origin: [ax as f32, ay as f32, 0.0, 0.0],
                window: [m.window[0] as f32, m.window[1] as f32, 0.0, 0.0],
                value: [1.0, 0.0, 1.0, 0.0],
                mode: [2, 0, 0, 0],
                src_rect: rect_of(&places[first_raster]),
                ..MaskPassData::default()
            });
        }
        let mut round = 0;
        for (k, r) in m.rasters.iter().enumerate() {
            let rp = &places[first_raster + k];
            let [sx, sy] = r.pixel_scale;
            // Where it is 0 most modes leave what is there: only its own part
            // is drawn, a small one of the layer as a rule.
            let own = match r.mode {
                MaskMode::Intersect | MaskMode::Darken => *place,
                _ if r.value[0] != 0.0 => *place,
                _ => match part_of(m, r, place) {
                    Some(part) => part,
                    None => continue,
                },
            };
            // (From nothing, the first is what it is.)
            let differs = r.mode == MaskMode::Difference && k > 0;
            let rounds = &mut acc_rounds[place.page];
            if differs {
                round += 1;
                if rounds.len() == round {
                    rounds.push(Round::default());
                }
                rounds[round].copied.push(own);
            }
            rounds[round].draws.push(Draw {
                scissor: own,
                first: records.len() as u32,
                count: 1,
                blend: match r.mode {
                    _ if differs => MaskBlend::Replace,
                    MaskMode::None | MaskMode::Difference => MaskBlend::Mode(MaskMode::Add),
                    mode => MaskBlend::Mode(mode),
                },
                source: rp.page,
            });
            // Accumulator texel → layer px → raster texel (both in their
            // regions).
            records.push(MaskPassData {
                map: [
                    (ps / sx) as f32,
                    (ps / sy) as f32,
                    (f64::from(m.rect.x0 - r.rect.x0) / sx) as f32,
                    (f64::from(m.rect.y0 - r.rect.y0) / sy) as f32,
                ],
                origin: [ax as f32, ay as f32, 0.0, 0.0],
                window: [
                    m.window[0] as f32,
                    m.window[1] as f32,
                    r.window[0] as f32,
                    r.window[1] as f32,
                ],
                value: [r.value[0], r.value[1], 1.0, 0.0],
                mode: [if differs { 3 } else { 2 }, 0, 0, 0],
                src_rect: rect_of(rp),
                ..MaskPassData::default()
            });
        }
        ctx.mask_outs[*n] = Some(MaskOut {
            image: acc_images[place.page].clone(),
            origin: [ax, ay],
            texels: place.size.map(f64::from),
            px_origin: [f64::from(m.rect.x0), f64::from(m.rect.y0)],
            scale: [ps, ps],
            window: [f64::from(m.window[0]), f64::from(m.window[1])],
        });
    }
    for ((n, r), place) in rasters.iter().zip(&places) {
        if ctx.mask_outs[*n].is_none() {
            ctx.mask_outs[*n] = Some(MaskOut {
                image: feathered[place.page].clone(),
                origin: place.origin.map(f64::from),
                texels: place.size.map(f64::from),
                px_origin: [f64::from(r.rect.x0), f64::from(r.rect.y0)],
                scale: r.pixel_scale,
                window: [f64::from(r.window[0]), f64::from(r.window[1])],
            });
        }
    }

    let drawn = edges.len() as u32;
    for e in edges.iter_mut().filter(|e| e.chan == 2) {
        e.weight += drawn as f32;
    }
    edges.append(&mut segments);

    // Upload.
    let queue = gpu.queue();
    // (Of its own for every batch: what is written goes before the next
    // submission, whichever batch it is for.)
    let [edge_buffer, pass_buffer] = &mut buffers.records[batch];
    let edge_buffer = edge_buffer
        .ensure(
            device,
            "bae-render.mask-edges",
            (edges.len() * std::mem::size_of::<EdgeData>()) as u64,
        )
        .clone();
    let pass_buffer = pass_buffer
        .ensure(
            device,
            "bae-render.mask-passes",
            (records.len() * std::mem::size_of::<MaskPassData>()) as u64,
        )
        .clone();
    if !edges.is_empty() {
        queue.write_buffer(&edge_buffer, 0, bytemuck::cast_slice(&edges));
    }
    queue.write_buffer(&pass_buffer, 0, bytemuck::cast_slice(&records));

    // Encode: per page coverage, resolve + x feather, y feather; then the
    // accumulators.
    let dummy = ctx.pipelines.dummy.clone();
    let masks = ctx.pipelines.masks();
    // `under`: what a difference is from. `load`: keep the target's texels
    // outside the draws (else cleared).
    let run = |ctx: &mut ExecCtx<'_>,
               encoder: &mut wgpu::CommandEncoder,
               target: &GpuImage,
               sources: &[&wgpu::TextureView],
               under: &wgpu::TextureView,
               draws: &[Draw],
               edges_pass: bool,
               load: bool| {
        let mut slot = masks.lock();
        let pipelines = slot.get_or_insert_with(|| crate::gpu::MaskPipelines::new(device));
        let groups: Vec<wgpu::BindGroup> = sources
            .iter()
            .map(|view| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bae-render.mask"),
                    layout: &pipelines.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: edge_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: pass_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(&pipelines.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(under),
                        },
                    ],
                })
            })
            .collect();
        let edges_pipeline = pipelines.edges.clone();
        let mut pipeline_of = |blend| pipelines.pass(device, blend).clone();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae-render.mask"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if load {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        ctx.passes += 1;
        let mut current: Option<(MaskBlend, usize)> = None;
        for d in draws {
            if edges_pass {
                if current.is_none() {
                    pass.set_pipeline(&edges_pipeline);
                    pass.set_bind_group(0, &groups[0], &[]);
                    current = Some((MaskBlend::Replace, 0));
                }
            } else {
                if current.map(|c| c.0) != Some(d.blend) {
                    pass.set_pipeline(&pipeline_of(d.blend));
                }
                if current.map(|c| c.1) != Some(d.source) {
                    pass.set_bind_group(0, &groups[d.source], &[]);
                }
                current = Some((d.blend, d.source));
            }
            pass.set_scissor_rect(
                d.scissor.origin[0],
                d.scissor.origin[1],
                d.scissor.size[0],
                d.scissor.size[1],
            );
            let vertices = if edges_pass { 0..6 } else { 0..3 };
            pass.draw(vertices, d.first..d.first + d.count);
            ctx.draw_calls += 1;
        }
    };
    for page in 0..pages.len() {
        match &through {
            Some((accum, resolved)) if dirty[page] => {
                run(
                    ctx,
                    encoder,
                    accum,
                    &[&dummy],
                    &dummy,
                    &edge_draws[page],
                    true,
                    false,
                );
                let h: Vec<Draw> = h_draws[page]
                    .iter()
                    .map(|d| Draw { source: 0, ..*d })
                    .collect();
                let mut last = (&accum.view, h);
                if soft[page]
                    && let Some(resolved) = resolved
                {
                    run(
                        ctx,
                        encoder,
                        resolved,
                        &[&accum.view],
                        &dummy,
                        &last.1,
                        false,
                        false,
                    );
                    let v = v_draws[page].iter().map(|d| Draw { source: 0, ..*d });
                    last = (&resolved.view, v.collect());
                }
                run(
                    ctx,
                    encoder,
                    &feathered[page],
                    &[last.0],
                    &dummy,
                    &last.1,
                    false,
                    keeps[page],
                );
            }
            // Nothing drawn on a new page: its gutters still start at zero.
            _ if !in_place => run(
                ctx,
                encoder,
                &feathered[page],
                &[&dummy],
                &dummy,
                &[],
                false,
                false,
            ),
            _ => {}
        }
        if in_place {
            continue;
        }
        for (reuse, place) in reuse.iter().zip(&places) {
            if let Some((image, from)) = reuse
                && place.page == page
            {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &image.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: from.origin[0],
                            y: from.origin[1],
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &feathered[page].texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: place.origin[0],
                            y: place.origin[1],
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: place.size[0],
                        height: place.size[1],
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }
    // The pages copied from go back to the pool (the copies are recorded).
    drop(reuse);
    let sources: Vec<&wgpu::TextureView> = feathered.iter().map(|f| &f.view).collect();
    for (page, rounds) in acc_rounds.iter().enumerate() {
        let merged = &acc_images[page];
        let under = match rounds.len() {
            1 => None,
            _ => Some(page_image(pool, MASK_FORMAT, acc_pages[page])?),
        };
        for (i, round) in rounds.iter().enumerate() {
            for place in &round.copied {
                let at = |texture| wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: place.origin[0],
                        y: place.origin[1],
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                };
                let under = under.as_ref().expect("made for the second round");
                encoder.copy_texture_to_texture(
                    at(&merged.texture),
                    at(&under.texture),
                    wgpu::Extent3d {
                        width: place.size[0],
                        height: place.size[1],
                        depth_or_array_layers: 1,
                    },
                );
            }
            run(
                ctx,
                encoder,
                merged,
                &sources,
                under.as_ref().map_or(&dummy, |u| &u.view),
                &round.draws,
                false,
                i > 0,
            );
        }
    }

    // Keep this frame's inputs, and its pages while rasters are reused.
    let drawn = fresh.iter().filter(|f| **f).count();
    buffers.drawn += drawn;
    buffers.reused += rasters.len() - drawn;
    if stay {
        let (kept, short) = Kept::new(inputs, places, pages, feathered, charge, idle);
        buffers.kept = Some(kept);
        buffers.short = short;
    }
    Ok(())
}

/// Bytes of a feathered mask page.
fn page_bytes(page: &GpuImage) -> u64 {
    let [w, h] = page.texture_size();
    u64::from(w) * u64::from(h) * u64::from(MASK_FORMAT.block_copy_size(None).unwrap_or(2))
}

/// Most bytes of feathered mask pages kept for the next frame.
const MAX_KEPT_BYTES: u64 = 256 << 20;

/// Frames in a row in which no raster had the inputs of one in the frame
/// before, after which the pages are no longer kept (masks animating
/// everywhere); they are again once a raster repeats.
const KEEP_IDLE_FRAMES: u32 = 3;

/// What the frame before drew: the inputs of every raster, and its feathered
/// pages while rasters are being reused.
pub(super) struct Kept {
    inputs: Vec<RasterInputs>,
    /// Raster indices by input hash.
    by_hash: rustc_hash::FxHashMap<u64, Vec<usize>>,
    /// Region of each raster.
    places: Vec<Place>,
    /// Page sizes as packed.
    pages: Vec<[u32; 2]>,
    /// The pages, and their bytes in the budget of retained GPU memory.
    feathered: Option<(Vec<GpuImage>, crate::cache::RetainedGpuBytes)>,
    /// Frames in a row whose rasters all differed from the frame before's.
    idle: u32,
}

impl Kept {
    /// Keeps the pages unless the rasters stopped repeating, the pages are
    /// larger than [`MAX_KEPT_BYTES`] or they do not fit the GPU memory budget
    /// (`charge`: theirs already, when kept from the frame before). Also
    /// returns the bytes the budget lacked (0 when it was not short).
    fn new(
        inputs: Vec<RasterInputs>,
        places: Vec<Place>,
        pages: Vec<[u32; 2]>,
        images: Vec<GpuImage>,
        charge: Option<crate::cache::RetainedGpuBytes>,
        idle: u32,
    ) -> (Self, u64) {
        let mut by_hash: rustc_hash::FxHashMap<u64, Vec<usize>> = Default::default();
        for (i, input) in inputs.iter().enumerate() {
            by_hash.entry(input.hash).or_default().push(i);
        }
        let bytes: u64 = images.iter().map(page_bytes).sum();
        let mut short = 0;
        let feathered = if idle < KEEP_IDLE_FRAMES && bytes <= MAX_KEPT_BYTES {
            match charge.or_else(|| crate::cache::RetainedGpuBytes::claim(bytes)) {
                Some(charge) => Some((images, charge)),
                None => {
                    short = bytes;
                    None
                }
            }
        } else {
            None
        };
        (
            Self {
                inputs,
                by_hash,
                places,
                pages,
                feathered,
                idle,
            },
            short,
        )
    }

    /// The raster of the frame before with the same inputs as raster
    /// `index` of this frame: the one at the same index first (rasters with
    /// the same inputs on several layers keep their places).
    fn find(&self, index: usize, input: &RasterInputs) -> Option<usize> {
        if self.inputs.get(index) == Some(input) {
            return Some(index);
        }
        self.by_hash
            .get(&input.hash)?
            .iter()
            .copied()
            .find(|&i| self.inputs[i] == *input)
    }

    /// Bytes of the pages kept.
    pub(super) fn bytes(&self) -> u64 {
        self.feathered
            .as_ref()
            .map_or(0, |(images, _)| images.iter().map(page_bytes).sum())
    }

    /// The pages are kept and still fit the GPU memory budget.
    fn pages_in_budget(&self) -> bool {
        self.feathered.is_some() && crate::cache::RetainedGpuBytes::within_budget()
    }
}

/// Everything a feathered raster's texels are made from: the passes that
/// draw it read nothing else, and nothing about where the atlas puts it.
/// Mode, inversion and opacity apply where the raster is read; the fill rule
/// is fixed ([`MASK_EVEN_ODD`]). Compared bit for bit.
struct RasterInputs {
    /// Edges as `[p0, p1, weight]` bits.
    edges: Vec<[u32; 5]>,
    /// The expansion outline: distance and pixel scale bits, tiles, segments.
    outline: ([u32; 3], Vec<OutlineTile>, Vec<[u32; 4]>),
    xmax: u32,
    texels: [u32; 2],
    /// The window's first texel (the texels are the whole raster's there).
    window: [u32; 2],
    sigma: [u32; 2],
    expansion: Expansion,
    hash: u64,
}

impl RasterInputs {
    fn of(r: &MaskRaster, texels: [u32; 2]) -> Self {
        let edges: Vec<[u32; 5]> = r
            .edges
            .iter()
            .map(|e| [e.p0[0], e.p0[1], e.p1[0], e.p1[1], e.weight].map(f32::to_bits))
            .collect();
        let o = &r.outline;
        let outline = (
            [
                o.distance.to_bits(),
                (r.pixel_scale[0] as f32).to_bits(),
                (r.pixel_scale[1] as f32).to_bits(),
            ],
            o.tiles.clone(),
            o.segments.iter().map(|s| s.map(f32::to_bits)).collect(),
        );
        let xmax = r.xmax.to_bits();
        let sigma = r.sigma.map(f32::to_bits);
        let window = [r.window[0], r.window[1]];
        let mut h = rustc_hash::FxHasher::default();
        (&edges, &outline, xmax, texels, window, sigma, r.expansion).hash(&mut h);
        Self {
            edges,
            outline,
            xmax,
            texels,
            window,
            sigma,
            expansion: r.expansion,
            hash: h.finish(),
        }
    }
}

impl PartialEq for RasterInputs {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
            && self.texels == other.texels
            && self.window == other.window
            && self.expansion == other.expansion
            && self.xmax == other.xmax
            && self.sigma == other.sigma
            && self.edges == other.edges
            && self.outline == other.outline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_keeps_gutters_and_spills_into_pages() {
        let sizes = [[100, 50], [30, 80], [100, 50], [10, 10]];
        let (places, pages) = pack(&sizes, 8192, PAGE_TEXELS);
        assert_eq!(pages.len(), 1);
        for (i, a) in places.iter().enumerate() {
            assert!(a.origin[0] >= 1 && a.origin[1] >= 1);
            assert!(a.origin[0] + a.size[0] < pages[0][0]);
            assert!(a.origin[1] + a.size[1] < pages[0][1]);
            for b in &places[i + 1..] {
                // At least one texel of gutter between any two regions.
                let apart = a.origin[0] + a.size[0] < b.origin[0]
                    || b.origin[0] + b.size[0] < a.origin[0]
                    || a.origin[1] + a.size[1] < b.origin[1]
                    || b.origin[1] + b.size[1] < a.origin[1];
                assert!(apart, "{a:?} {b:?}");
            }
        }
        let (places, pages) = pack(&[[200, 150]; 3], 320, PAGE_TEXELS);
        assert!(pages.len() >= 2, "{pages:?}");
        assert!(places.iter().all(|p| p.origin[1] + p.size[1] < 320));
        // Many: pages of as many texels, or as large as one that has more.
        let (_, pages) = pack(&[[900, 500]; 40], 16384, 2 << 20);
        assert!(pages.len() > 8);
        assert!(pages.iter().all(|[w, h]| w * h <= 2 << 20), "{pages:?}");
        let (_, pages) = pack(&[[3000, 2000]; 2], 16384, 2 << 20);
        assert_eq!(pages, [[3002, 2002]; 2]);
    }

    #[test]
    fn a_card_with_room_has_few_pages() {
        const GIB: u64 = 1 << 30;
        // Next to no room, some, an eighth of 28 GB.
        let pages = [0, GIB / 2, GIB, 7 * GIB / 2].map(|room| page_texels(room) / PAGE_TEXELS);
        assert_eq!(pages, [1, 1, 2, 8]);
        // 200 masks that cover 2400 x 1400 of 4K layers each.
        let count = |page| pack(&[[2400, 1400]; 200], 16384, page).1.len();
        assert_eq!([count(PAGE_TEXELS), count(8 * PAGE_TEXELS)], [100, 7]);
    }
}

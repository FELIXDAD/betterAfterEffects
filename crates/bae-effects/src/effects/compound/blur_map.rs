//! Compound Blur (AE 26.2.1, read off lines, points and noise from 16 to
//! 1000 px wide): the layer is halved again and again, and each pixel takes
//! the size its radius asks for, between the two nearest.

use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError};

use crate::{
    EffectTarget,
    gpu::{self, Resource, UniformWriter},
    params::Params,
};

use super::{Pass, image_grid};

const LEVEL: bae_gpu::Wgsl = crate::wgsl!("blur_level.wgsl");
const LEVEL_LABEL: &str = "bae.effects.compound-blur-level";
const LEVEL_BYTES: u32 = 96;
const SOURCE: bae_gpu::Wgsl = crate::wgsl!("blur_map.wgsl");
const LABEL: &str = "bae.effects.compound-blur";
/// The sizes of a layer 8192 px high.
const MAX_LEVELS: usize = 11;
const BYTES: u32 = 128 + 32 * (MAX_LEVELS as u32 + 1);

/// One size of the layer: `cells` over all of it (rounded down from half of
/// the one before), of which a render needs `rect`.
#[derive(Clone, Copy)]
struct Level {
    cells: [i32; 2],
    rect: IRect,
}

/// The sizes `radius` render pixels need in a layer of `size`, the layer
/// itself first. Radius 1 is the first half, 3 the second, 7 the third; AE
/// stops at the last with more than two to four pixels on its short side.
fn levels(size: [i32; 2], radius: f64, roi: IRect) -> Vec<Level> {
    let short = f64::from(size[0].min(size[1]).max(1));
    let deepest = (short.log2().ceil() - 2.).clamp(0., MAX_LEVELS as f64);
    let count = (1. + radius).log2().ceil().max(1.).min(deepest) as usize;
    let mut out = vec![Level {
        cells: size,
        rect: roi,
    }];
    for _ in 0..count {
        let cells = out[out.len() - 1].cells.map(|n| n / 2);
        // The cells on both sides of the pixels' centres.
        let near = |p: i32, axis: usize| {
            ((f64::from(p) + 0.5) * f64::from(cells[axis]) / f64::from(size[axis]) - 0.5).floor()
                as i32
        };
        let rect = IRect::new(
            near(roi.x0, 0),
            near(roi.y0, 1),
            near(roi.x1 - 1, 0) + 2,
            near(roi.y1 - 1, 1) + 2,
        );
        out.push(Level { cells, rect });
    }
    // Each cell reads its own, and its neighbours', part of the size before.
    for i in (1..out.len()).rev() {
        let (Level { cells, rect }, before) = (out[i], out[i - 1].cells);
        let step = |axis: usize| f64::from(before[axis]) / f64::from(cells[axis]);
        let lo = |c: i32, axis| (f64::from(c - 1) * step(axis)).floor() as i32;
        let hi = |c: i32, axis| (f64::from(c + 1) * step(axis)).ceil() as i32;
        let read = IRect::new(
            lo(rect.x0, 0),
            lo(rect.y0, 1),
            hi(rect.x1, 0),
            hi(rect.y1, 1),
        );
        out[i - 1].rect = out[i - 1].rect.union(&read);
    }
    out
}

fn moved(r: IRect, by: [i32; 2]) -> IRect {
    IRect::new(r.x0 + by[0], r.y0 + by[1], r.x1 + by[0], r.y1 + by[1])
}

/// `layer`, `roi` and `radius` in render pixels.
pub(super) fn input_roi(radius: f64, layer: IRect, roi: IRect) -> IRect {
    if radius <= 0. || roi.is_empty() || layer.is_empty() {
        return roi;
    }
    let [w, h] = layer.size();
    let local = moved(roi, [-layer.x0, -layer.y0]);
    let read = levels([w as i32, h as i32], radius, local)[0].rect;
    moved(read, [layer.x0, layer.y0])
}

/// Leaves out the cells the source does not reach and those beyond the layer:
/// AE has none there. (A source that goes past the layer has its own.)
fn filled(source: IRect, levels: &mut [Level]) {
    let size = levels[0].cells;
    let mut ink = source;
    for i in 1..levels.len() {
        let (before, Level { cells, rect }) = (levels[i - 1].cells, levels[i]);
        let at = |v: i32, axis: usize| f64::from(v) * f64::from(cells[axis]);
        let lo = |v: i32, axis| (at(v, axis) / f64::from(before[axis])).floor() as i32 - 1;
        let hi = |v: i32, axis| (at(v, axis) / f64::from(before[axis])).ceil() as i32 + 1;
        ink = IRect::new(lo(ink.x0, 0), lo(ink.y0, 1), hi(ink.x1, 0), hi(ink.y1, 1));
        let past = IRect::new(
            (at(source.x0, 0) / f64::from(size[0])).floor() as i32,
            (at(source.y0, 1) / f64::from(size[1])).floor() as i32,
            (at(source.x1, 0) / f64::from(size[0])).ceil() as i32,
            (at(source.y1, 1) / f64::from(size[1])).ceil() as i32,
        );
        ink = ink.intersect(&IRect::new(0, 0, cells[0], cells[1]).union(&past));
        let part = rect.intersect(&ink);
        levels[i].rect = if part.is_empty() {
            IRect::new(rect.x0, rect.y0, rect.x0 + 1, rect.y0 + 1)
        } else {
            part
        };
    }
}

pub(super) fn encode(
    target: &mut dyn EffectTarget,
    pass: &Pass,
    source: &GpuImage,
    map: &GpuImage,
    params: Params<'_>,
) -> Result<GpuImage, RenderError> {
    let radius = params.f(2) / pass.grid;
    let origin = [pass.layer.x0, pass.layer.y0];
    let back = origin.map(|v| -v);
    let [w, h] = pass.layer.size();
    let mut levels = levels([w as i32, h as i32], radius, moved(pass.roi, back));
    if levels.len() == 1 {
        return Ok(source.clone());
    }
    let rt = gpu::runtime(target.gpu());
    // A source of another density, or between the render's pixels.
    let rect = image_grid::pixel_rect(source.rect, 1. / pass.grid);
    let aligned = source.pixel_scale == pass.grid
        && image_grid::pixel_rect(rect, pass.grid) == source.rect
        && rect.size() == source.texel_size();
    let (source, grid) = if aligned {
        (source.clone(), pass.grid)
    } else {
        let read = moved(levels[0].rect, origin).intersect(&rect);
        if read.is_empty() {
            return Ok(source.clone());
        }
        (
            image_grid::sample_grid(target, source, read, pass.grid)?,
            1.,
        )
    };
    filled(moved(rect, back), &mut levels);

    // The odd sizes in one image and the even ones in another, below each
    // other: each is read while the other is written.
    let mut at = vec![0; levels.len()];
    let mut sheets = [[0u32; 2]; 2];
    for (i, level) in levels.iter().enumerate().skip(1) {
        let [w, h] = level.rect.size();
        let sheet = &mut sheets[i % 2];
        at[i] = sheet[1] as i32;
        *sheet = [sheet[0].max(w), sheet[1] + h];
    }
    let odd = target.allocate(IRect::from_size(sheets[1][0], sheets[1][1]), 1.)?;
    let even = if sheets[0][1] == 0 {
        odd.clone()
    } else {
        target.allocate(IRect::from_size(sheets[0][0], sheets[0][1]), 1.)?
    };
    let sheet = |i: usize| if i % 2 == 1 { &odd } else { &even };
    let kernel =
        image_grid::kernel_with_inputs(&rt, target.format(), LEVEL_LABEL, LEVEL, LEVEL_BYTES, 1)?;
    for i in 1..levels.len() {
        let (before, level) = (levels[i - 1], levels[i]);
        let mut u = UniformWriter::with_size(LEVEL_BYTES as usize);
        image_grid::image_coords(&mut u, 0, &source, grid);
        u.i32s(32, &image_grid::rect4(before.rect))
            .i32s(48, &image_grid::rect4(level.rect))
            .i32s(64, &before.cells)
            .i32s(72, &level.cells)
            .i32s(80, &origin)
            .i32s(88, &[if i == 1 { -1 } else { at[i - 1] }, at[i]]);
        let offset = gpu::push_uniform(&rt, &u);
        let input = if i == 1 { &source } else { sheet(i - 1) };
        let group = rt.bind_group(
            &kernel,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::View(&sheet(i).view),
            ],
        );
        gpu::dispatch(
            target.compute_pass(),
            &kernel,
            &group,
            &[offset],
            level.rect.size(),
        );
    }

    let kernel = image_grid::kernel_with_inputs(&rt, target.format(), LABEL, SOURCE, BYTES, 4)?;
    let out = target.allocate(image_grid::pixel_rect(pass.roi, pass.grid), pass.grid)?;
    let mut u = UniformWriter::with_size(BYTES as usize);
    image_grid::image_coords(&mut u, 0, map, pass.grid);
    image_grid::image_coords(&mut u, 32, &source, grid);
    u.i32s(64, &image_grid::rect4(pass.roi))
        .i32s(80, &image_grid::rect4(pass.layer))
        .f32(96, radius as f32)
        .u32(100, levels.len() as u32 - 1)
        .u32(104, if params.b(3) { 3 } else { 2 })
        .u32(108, u32::from(params.b(4)))
        .u32(112, params.p.store() as u32);
    for (i, level) in levels.iter().enumerate() {
        let scale = [0, 1]
            .map(|axis| (f64::from(level.cells[axis]) / f64::from(levels[0].cells[axis])) as f32);
        u.i32s(128 + 32 * i, &image_grid::rect4(level.rect))
            .f32s(144 + 32 * i, &scale)
            .i32s(152 + 32 * i, &[at[i], 0]);
    }
    let offset = gpu::push_uniform(&rt, &u);
    let group = rt.bind_group(
        &kernel,
        &[
            Resource::Uniform,
            Resource::View(&map.view),
            Resource::View(&source.view),
            Resource::View(&odd.view),
            Resource::View(&even.view),
            Resource::View(&out.view),
        ],
    );
    gpu::dispatch(
        target.compute_pass(),
        &kernel,
        &group,
        &[offset],
        pass.roi.size(),
    );
    Ok(out)
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    image_grid::kernel_with_inputs(rt, format, LEVEL_LABEL, LEVEL, LEVEL_BYTES, 1)?;
    image_grid::kernel_with_inputs(rt, format, LABEL, SOURCE, BYTES, 4)?;
    Ok(())
}

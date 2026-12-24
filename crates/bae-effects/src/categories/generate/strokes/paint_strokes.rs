//! AE's Paint effect (`ADBE Paint`): the Brush, Clone Stamp and Eraser strokes
//! painted in the Layer panel. The comp conversion hands over the strokes
//! visible at the frame (`bae_render::paint`); each is a row of brush dabs
//! along its path. All of them go on in one pass, newest on top, split where
//! the Clone Stamp needs another image to read, and in very heavy paintings.

use std::hash::Hasher as _;
use std::ops::Range;
use std::sync::{Arc, Weak};

use bae_gpu::wgpu::{self, util::DeviceExt};
use bae_model::Time;
use bae_model::Value;
use bae_render::effect::LayerDependency;
use bae_render::paint::{self, CloneTime, Dab, Erase, Stroke, Tool};
use bae_render::{EffectParams, GpuImage, IRect, RenderError};
use glam::{DMat2, DVec2, IVec2};
use parking_lot::Mutex;

use super::Generator;
use super::paint::{ONLY, Paint};
use crate::effects::image_grid;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::{Builtin, EffectTarget, catalog::DefBuilder};

const LABEL: &str = "bae.effects.paint_dabs";
const TILE: u32 = 32;
const UNIFORM_SIZE: u32 = 128;
/// The shader's stroke kinds.
const BRUSH: u32 = 0;
const CLONE: u32 = 1;
const ERASE_LAYER: u32 = 2;
const ERASE_PAINT: u32 = 3;
const ERASE_LAST: u32 = 4;
/// The shader's number for the mode that takes the layer away.
const SILHOUETTE_LUMA: u32 = 100;
/// Bytes of a stroke and of a dab in the shader's buffers.
const STROKE: usize = 64;
const DAB: usize = 64;
/// The most dabs of one pass, and entries of its tiles (a dab in each tile it
/// reaches): the buffers stay well within every GPU's limit, and a pass short.
const PASS_DABS: usize = 1 << 19;
const PASS_ENTRIES: usize = 1 << 22;

/// The edge of a dab `radius` grid pixels wide, as AE 26.2.1's stamps have
/// it (measured from 1 to 120 px brushes).
struct Edge {
    /// Where it is half gone, and its width from whole to nothing.
    middle: f64,
    width: f64,
    /// What moving the stamp by parts of a pixel adds, in pixels: a blur,
    /// and small brushes come out smaller.
    blur: f64,
    shift: f64,
}

impl Edge {
    fn new(radius: f64, hardness: f64) -> Self {
        let diameter = 2.0 * radius;
        // The thinnest brushes have no soft edge.
        let hardness = if diameter <= 3.0 { 1.0 } else { hardness };
        // The softest brush reaches 0.65 of its radius further.
        let outer = radius * (1.65 - 0.65 * hardness);
        let width = outer * (1.0 - hardness);
        let shift = if diameter <= 3.0 {
            -0.2 * diameter
        } else {
            (-0.6 + 0.25 * (diameter - 3.0)).min(-0.1)
        };
        Self {
            middle: hardness * outer + width / 3.0,
            width,
            blur: 1.6 + (diameter.clamp(1.5, 3.2) - 1.6) * hardness,
            shift: shift * hardness,
        }
    }

    /// How far a dab goes whose brush is stretched `stretch` times.
    fn reach(&self, stretch: f64) -> f64 {
        (self.middle + self.width) * stretch + self.blur
    }
}

pub(crate) fn paint_effect() -> Builtin {
    // AE: Paint on Transparent, then the Strokes group (ADBE Paint Group),
    // which holds the strokes; here they are `PaintStroke` prims, not a
    // parameter group (an accepted AE difference).
    let def = DefBuilder::new(paint::PAINT_EFFECT, "Paint", "Generate")
        .checkbox(1, "Paint on Transparent", "在透明背景上绘画", false)
        .ae_match_name("ADBE Paint On Transparent");
    Generator::Paint.builtin(def, "paint", "绘画")
}

/// A stroke's blend mode as `generated_blend.wgsl` numbers it (a mode it has
/// not: Normal).
fn blend(mode: usize) -> u32 {
    match bae_model::schema::BLEND_MODES.get(mode).copied() {
        Some("add") => 4,
        Some("multiply") => 5,
        Some("screen") => 6,
        Some("overlay") => 7,
        Some("soft_light") => 8,
        Some("hard_light") => 9,
        Some("color_dodge") => 11,
        Some("color_burn") => 12,
        Some("darken") => 14,
        Some("lighten") => 15,
        Some("difference") => 16,
        Some("exclusion") => 17,
        Some("hue") => 19,
        Some("saturation") => 20,
        Some("color") => 21,
        Some("luminosity") => 22,
        Some("linear_burn") => 23,
        Some("linear_dodge") => 24,
        Some("linear_light") => 25,
        Some("vivid_light") => 26,
        Some("pin_light") => 27,
        Some("hard_mix") => 28,
        Some("silhouette_luma") => SILHOUETTE_LUMA,
        _ => 2,
    }
}

/// Strokes laid out for the shader: the strokes, their dabs, and the dabs of
/// each tile of `roi`.
struct Geometry {
    strokes: Vec<u8>,
    dabs: Vec<u8>,
    tiles: Vec<Vec<u32>>,
    /// The dabs in all tiles, counted.
    entries: usize,
    columns: u32,
    roi: IRect,
}

fn bytes(values: impl IntoIterator<Item = f32>) -> impl Iterator<Item = u8> {
    values.into_iter().flat_map(f32::to_le_bytes)
}

impl Geometry {
    fn new(roi: IRect) -> Self {
        let [columns, rows] = roi.size().map(|v| v.div_ceil(TILE));
        Self {
            strokes: Vec::new(),
            dabs: Vec::new(),
            tiles: vec![Vec::new(); (columns * rows) as usize],
            entries: 0,
            columns,
            roi,
        }
    }

    /// Adds `s`; `grid`: layer pixels per grid pixel.
    fn add(&mut self, s: &Stroke, grid: f64) {
        let index = (self.strokes.len() / STROKE) as u32;
        let first = self.dabs.len();
        for dab in self.affordable(s, grid) {
            let brush = s.brush(dab.roundness);
            // Collapsed to nothing (a scale of 0).
            if brush.determinant().abs() < 1e-9 {
                continue;
            }
            let center = s.transform.transform_point2(dab.center) / grid;
            let radius = dab.radius / grid;
            let edge = Edge::new(radius, s.hardness);
            let reach = edge.reach(largest(brush));
            let n = (self.dabs.len() / DAB) as u32;
            if !self.bin(n, center, reach) {
                continue;
            }
            let m = brush.inverse().as_mat2();
            self.dabs.extend(bytes([center.x as f32, center.y as f32]));
            self.dabs.extend(index.to_le_bytes());
            self.dabs.extend([0; 4]);
            self.dabs.extend(bytes(m.to_cols_array()));
            let numbers = [dab.flow, dab.opacity, edge.middle, edge.width];
            let pixels = [edge.blur, edge.shift, 0.0, 0.0];
            self.dabs.extend(bytes(numbers.map(|v| v as f32)));
            self.dabs.extend(bytes(pixels.map(|v| v as f32)));
        }
        if self.dabs.len() == first {
            return;
        }
        let kind = match (s.tool, s.erase) {
            (Tool::Brush, _) => BRUSH,
            (Tool::Clone, _) => CLONE,
            (Tool::Eraser, Erase::LayerAndPaint) => ERASE_LAYER,
            (Tool::Eraser, Erase::PaintOnly) => ERASE_PAINT,
            (Tool::Eraser, Erase::LastStroke) => ERASE_LAST,
        };
        let [r, g, b, _] = s.color;
        self.strokes.extend(bytes([r, g, b, s.opacity as f32]));
        for n in [kind, blend(s.mode), u32::from(s.channels), 0] {
            self.strokes.extend(n.to_le_bytes());
        }
        // A pixel's place on the path, then in the source, on the grid.
        let place = if s.transform.matrix2.determinant() == 0.0 {
            glam::DAffine2::IDENTITY
        } else {
            s.transform.inverse()
        };
        let origin = ((place.translation + s.clone_offset) / grid).as_vec2();
        self.strokes
            .extend(bytes(place.matrix2.as_mat2().to_cols_array()));
        self.strokes.extend(bytes([origin.x, origin.y, 0.0, 0.0]));
    }

    /// Whether another stroke would better go into a pass of its own.
    fn full(&self) -> bool {
        self.dabs.len() / DAB > PASS_DABS || self.entries > PASS_ENTRIES
    }

    /// The dabs of `s`, further apart where a huge brush with a tiny step
    /// would fill more tiles than a pass has room for.
    fn affordable(&self, s: &Stroke, grid: f64) -> Vec<Dab> {
        let mut dabs = s.dabs();
        let mut apart = 0.0;
        for _ in 0..4 {
            let entries: f64 = dabs.iter().map(|d| self.tiles_of(s, d, grid)).sum();
            let over = entries / PASS_ENTRIES as f64;
            if over <= 1.0 {
                break;
            }
            let steps = dabs.windows(2).map(|d| d[0].center.distance(d[1].center));
            let mean = steps.sum::<f64>() / (dabs.len() - 1).max(1) as f64;
            apart = mean.max(apart) * over * 1.1;
            dabs = s.dabs_apart(apart);
        }
        dabs
    }

    /// About how many tiles `dab` is put in.
    fn tiles_of(&self, s: &Stroke, dab: &Dab, grid: f64) -> f64 {
        let center = s.transform.transform_point2(dab.center) / grid;
        let edge = Edge::new(dab.radius / grid, s.hardness);
        let reach = edge.reach(largest(s.brush(dab.roundness)));
        self.range(center, reach).map_or(0.0, |(lo, hi)| {
            let size = hi - lo + IVec2::ONE;
            f64::from(size.x) * f64::from(size.y)
        })
    }

    /// The first and the last tile around `center`, `reach` pixels each way.
    fn range(&self, center: DVec2, reach: f64) -> Option<(IVec2, IVec2)> {
        let origin = DVec2::new(f64::from(self.roi.x0), f64::from(self.roi.y0));
        let rows = self.tiles.len() as i32 / self.columns.max(1) as i32;
        let at = |p: DVec2| ((p - origin) / f64::from(TILE)).floor().as_ivec2();
        let lo = at(center - reach).max(IVec2::ZERO);
        let hi = at(center + reach).min(IVec2::new(self.columns as i32 - 1, rows - 1));
        (center.is_finite() && lo.x <= hi.x && lo.y <= hi.y).then_some((lo, hi))
    }

    /// Puts dab `n` in the tiles it can reach; whether there are any.
    fn bin(&mut self, n: u32, center: DVec2, reach: f64) -> bool {
        let tile = f64::from(TILE);
        let origin = DVec2::new(f64::from(self.roi.x0), f64::from(self.roi.y0));
        let Some((lo, hi)) = self.range(center, reach) else {
            return false;
        };
        let mut any = false;
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let corner = origin + DVec2::new(f64::from(x), f64::from(y)) * tile;
                let nearest = center.clamp(corner, corner + tile);
                if nearest.distance_squared(center) <= reach * reach {
                    self.tiles[(y * self.columns as i32 + x) as usize].push(n);
                    self.entries += 1;
                    any = true;
                }
            }
        }
        any
    }
}

/// The most `m` stretches a length.
fn largest(m: DMat2) -> f64 {
    let (a, b) = (m.x_axis, m.y_axis);
    let sum = a.length_squared() + b.length_squared();
    let det = m.determinant();
    ((sum + (sum * sum - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt()
}

/// One pass on the GPU: its dabs, strokes and the dabs of each tile.
struct Buffers {
    dabs: wgpu::Buffer,
    strokes: wgpu::Buffer,
    bins: wgpu::Buffer,
    columns: u32,
}

impl Buffers {
    fn bytes(&self) -> u64 {
        [&self.dabs, &self.strokes, &self.bins]
            .map(wgpu::Buffer::size)
            .iter()
            .sum()
    }

    /// `None`: nothing of the pass is in its rectangle.
    fn new(rt: &gpu::Runtime, batch: Geometry) -> Result<Option<Self>, RenderError> {
        if batch.strokes.is_empty() {
            return Ok(None);
        }
        let mut bins = vec![0u32; batch.tiles.len() * 2];
        for (i, tile) in batch.tiles.into_iter().enumerate() {
            bins[2 * i] = bins.len() as u32;
            bins[2 * i + 1] = tile.len() as u32;
            bins.extend(tile);
        }
        let bins: Vec<u8> = bins.into_iter().flat_map(u32::to_le_bytes).collect();
        let buffer = |data: &[u8]| {
            if data.len() as u64 > rt.device.limits().max_storage_buffer_binding_size {
                return Err(RenderError::Other(
                    "paint geometry exceeds the GPU buffer limit".into(),
                ));
            }
            Ok(rt
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(LABEL),
                    contents: data,
                    usage: wgpu::BufferUsages::STORAGE,
                }))
        };
        Ok(Some(Self {
            dabs: buffer(&batch.dabs)?,
            strokes: buffer(&batch.strokes)?,
            bins: buffer(&bins)?,
            columns: batch.columns,
        }))
    }
}

/// The batches laid out last: strokes that do not change from frame to frame
/// (most) are laid out once.
#[derive(Default)]
pub(super) struct Laid(Mutex<Vec<(Key, Arc<[Buffers]>)>>);

/// Which strokes (a hash of all the effect's, and the batch's range), where.
struct Key {
    runtime: Weak<gpu::Runtime>,
    strokes: u64,
    range: Range<usize>,
    grid: u64,
    roi: IRect,
}

impl Laid {
    /// Batches kept, and bytes of them: the last one in any case. (A pass has up
    /// to 48 MB.)
    const KEPT: usize = 8;
    const MOST: u64 = 96 << 20;

    fn get(
        &self,
        rt: &Arc<gpu::Runtime>,
        key: Key,
        lay: impl FnOnce() -> Vec<Geometry>,
    ) -> Result<Arc<[Buffers]>, RenderError> {
        let mut laid = self.0.lock();
        let same = |k: &Key| {
            k.runtime.ptr_eq(&key.runtime)
                && (k.strokes, &k.range, k.grid, k.roi)
                    == (key.strokes, &key.range, key.grid, key.roi)
        };
        if let Some(i) = laid.iter().position(|(k, _)| same(k)) {
            let hit = laid.remove(i);
            let buffers = hit.1.clone();
            laid.push(hit);
            return Ok(buffers);
        }
        // Other frames may be laid out meanwhile.
        drop(laid);
        let passes = lay().into_iter();
        let buffers: Arc<[Buffers]> = passes
            .filter_map(|pass| Buffers::new(rt, pass).transpose())
            .collect::<Result<_, _>>()?;
        let mut laid = self.0.lock();
        let bytes = |buffers: &[Buffers]| buffers.iter().map(Buffers::bytes).sum::<u64>();
        while !laid.is_empty()
            && (laid.len() >= Self::KEPT
                || laid.iter().map(|(_, b)| bytes(&b[..])).sum::<u64>() + bytes(&buffers[..])
                    > Self::MOST)
        {
            laid.remove(0);
        }
        laid.push((key, buffers.clone()));
        Ok(buffers)
    }
}

/// A hash of the strokes as the comp conversion packed them.
fn hash(packed: Option<&Value>) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    if let Some(Value::FloatList(v)) = packed {
        v.iter().for_each(|x| h.write_u64(x.to_bits()));
    }
    h.finish()
}

/// The layer with the strokes `p` carries painted on it (or on transparent).
pub(super) fn render(
    ctx: &mut dyn EffectTarget,
    p: &EffectParams<'_>,
    laid: &Laid,
    on_transparent: bool,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let strokes = paint::strokes_of(p.effect);
    let mut image = input.clone();
    if on_transparent {
        image = Paint::new(ONLY, 0, 0.0).render(ctx, p, &image, roi)?;
    }
    // A Clone Stamp stroke starts a batch of its own where it reads another
    // image than the ones before it: the source, and the strokes from there.
    let mut batches: Vec<(Option<GpuImage>, Vec<usize>)> = vec![(None, Vec::new())];
    for (i, s) in strokes.iter().enumerate() {
        if s.tool == Tool::Clone {
            // Another layer or time: its image from the renderer.
            let other = clone_dependency(p, s).and_then(|d| ctx.effect_layer(&d).cloned());
            if other.is_none() && s.clones_elsewhere() {
                continue;
            }
            let reads = batches.last().and_then(|b| b.0.as_ref());
            let same = matches!((reads, &other), (Some(a), Some(b)) if a.view == b.view);
            if !same {
                batches.push((other, Vec::new()));
            }
        }
        if let Some((_, batch)) = batches.last_mut() {
            batch.push(i);
        }
    }
    let grid = image_grid::grid_scale(p, input);
    let rt = gpu::runtime(ctx.gpu());
    let strokes_hash = hash(p.effect.param(paint::STROKES_PARAM));
    for (source, batch) in batches {
        let (Some(first), Some(last)) = (batch.first(), batch.last()) else {
            continue;
        };
        let key = Key {
            runtime: Arc::downgrade(&rt),
            strokes: strokes_hash,
            range: *first..last + 1,
            grid: grid.to_bits(),
            roi,
        };
        let buffers = laid.get(&rt, key, || {
            lay(batch.iter().map(|i| &strokes[*i]), grid, roi)
        })?;
        // No source: this layer, with the paint so far.
        let source = source.unwrap_or_else(|| image.clone());
        for pass in buffers.iter() {
            image = draw(ctx, p, [&image, input, &source], pass, roi)?;
        }
    }
    Ok(image)
}

/// The passes `strokes` are drawn in: one, unless there are very many dabs.
/// An eraser of the last stroke stays in the pass of that stroke.
fn lay<'a>(strokes: impl Iterator<Item = &'a Stroke>, grid: f64, roi: IRect) -> Vec<Geometry> {
    let mut passes = vec![Geometry::new(roi)];
    for s in strokes {
        let with_last = s.tool == Tool::Eraser && s.erase == Erase::LastStroke;
        if !with_last && passes.last().is_some_and(Geometry::full) {
            passes.push(Geometry::new(roi));
        }
        if let Some(pass) = passes.last_mut() {
            pass.add(s, grid);
        }
    }
    passes
}

/// `image` with a pass of strokes on it; `original` is the layer before any
/// paint, `source` what the Clone Stamp reads.
fn draw(
    target: &mut dyn EffectTarget,
    p: &EffectParams<'_>,
    [image, original, source]: [&GpuImage; 3],
    pass: &Buffers,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let grid = image_grid::grid_scale(p, image);
    let rt = gpu::runtime(target.gpu());
    let pipeline = kernel(&rt, target.format())?;
    let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
    let mut u = UniformWriter::with_size(UNIFORM_SIZE as usize);
    image_grid::image_coords(&mut u, 0, image, grid);
    image_grid::image_coords(&mut u, 32, original, grid);
    image_grid::image_coords(&mut u, 64, source, grid);
    u.i32s(96, &image_grid::rect4(roi))
        .u32(112, pass.columns)
        .u32(116, p.store() as u32);
    let offset = gpu::push_uniform(&rt, &u);
    let group = rt.bind_group(
        &pipeline,
        &[
            Resource::Uniform,
            Resource::View(&image.view),
            Resource::View(&out.view),
            Resource::Buffer(&pass.dabs),
            Resource::Buffer(&pass.bins),
            Resource::Buffer(&pass.strokes),
            Resource::View(&original.view),
            Resource::View(&source.view),
        ],
    );
    let mut pass = target
        .encoder()
        .begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(LABEL),
            timestamp_writes: None,
        });
    gpu::dispatch(&mut pass, &pipeline, &group, &[offset], roi.size());
    Ok(out)
}

pub(super) fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
) -> Result<Arc<Kernel>, RenderError> {
    rt.kernel(
        &KernelKey {
            owner: LABEL.into(),
            entry: "main".into(),
            variant: gpu::format_key(format),
        },
        || {
            Ok(KernelSource {
                label: LABEL,
                wgsl: [
                    image_grid::CHANNEL_MATH,
                    crate::common::STORED,
                    bae_gpu::wgsl!("../../../shaders/image_grid.wgsl"),
                    bae_gpu::wgsl!("../../../shaders/generated_blend.wgsl"),
                    bae_gpu::wgsl!("dabs.wgsl"),
                ]
                .concat()
                .replace("bae_unpremultiply", "fx_unpremult")
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
                entry: "main",
                bindings: vec![
                    (0, Binding::Uniform(UNIFORM_SIZE)),
                    (1, Binding::Texture),
                    (2, Binding::Storage(format)),
                    (3, Binding::ReadBuffer),
                    (4, Binding::ReadBuffer),
                    (5, Binding::ReadBuffer),
                    (6, Binding::Texture),
                    (7, Binding::Texture),
                ],
                workgroup: [8, 8, 1],
            })
        },
    )
}

/// What a Clone Stamp stroke reading another layer or time needs rendered:
/// the source layer (or this one, before the Paint effect) at the Source
/// Time Shift or the locked Source Time. `None` when it reads the image being
/// painted.
pub(super) fn clone_dependency(p: &EffectParams<'_>, s: &Stroke) -> Option<LayerDependency> {
    if !s.clones_elsewhere() {
        return None;
    }
    // Layer time → comp time of the layer painted on.
    let offset = p.comp_time - p.time;
    let time = match s.clone_time {
        CloneTime::Now => p.comp_time,
        CloneTime::Shift(d) => p.comp_time + d,
        CloneTime::Locked(t) => t + offset,
    };
    let time = time.max(Time::ZERO);
    Some(match &s.clone_source {
        Some(layer) => LayerDependency::source(layer.clone(), time),
        None => {
            let own = p.effect.path.parent()?.parent()?;
            LayerDependency::before_effect(own, time, p.effect.path.clone())
        }
    })
}

/// Paint on Transparent.
pub(super) fn on_transparent(v: crate::params::Params<'_>) -> bool {
    matches!(v.value(1), Some(Value::Bool(true)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing of a dab is past the tiles it is put in.
    #[test]
    fn a_dab_ends_within_its_reach() {
        for radius in [0.5, 1.5, 4.0, 60.0] {
            for hardness in [0.0, 0.5, 1.0] {
                let edge = Edge::new(radius, hardness);
                let width = edge.width.hypot(edge.blur);
                let end = edge.middle + edge.shift - 0.333 * width + width;
                assert!(end <= edge.reach(1.0), "{radius} {hardness}");
            }
        }
    }

    /// Very many strokes go in several passes, each within the limits; a
    /// huge brush with a tiny step lays fewer dabs; a last-stroke eraser
    /// stays with its stroke.
    #[test]
    fn heavy_paintings_take_several_passes() {
        let line = |to: f64| bae_model::BezierPath {
            vertices: vec![[0.0, 500.0], [to, 500.0]],
            in_tangents: vec![[0.0; 2]; 2],
            out_tangents: vec![[0.0; 2]; 2],
            ..Default::default()
        };
        let roi = IRect::new(0, 0, 3840, 2160);
        let fine = Stroke {
            path: line(3800.0),
            diameter: 4.0,
            spacing: 0.01,
            ..Default::default()
        };
        let one = lay([&fine].into_iter(), 1.0, roi);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].dabs.len() / DAB, 15_200);
        let mut many = vec![fine.clone(); 80];
        many.push(Stroke {
            tool: Tool::Eraser,
            erase: Erase::LastStroke,
            ..fine
        });
        let passes = lay(many.iter(), 1.0, roi);
        let strokes: Vec<usize> = passes.iter().map(|p| p.strokes.len() / STROKE).collect();
        assert_eq!(strokes.iter().sum::<usize>(), 81);
        assert!(
            strokes.len() > 1 && strokes.iter().all(|n| *n > 0),
            "{strokes:?}"
        );
        for p in &passes {
            assert!(p.dabs.len() / DAB <= PASS_DABS + 2 * 15_200);
        }
        let huge = Stroke {
            path: line(3800.0),
            diameter: 2000.0,
            roundness: 0.01,
            spacing: 0.01,
            ..Default::default()
        };
        let passes = lay([&huge].into_iter(), 1.0, roi);
        assert!(passes[0].entries <= PASS_ENTRIES + PASS_ENTRIES / 8);
        assert!(passes[0].entries > PASS_ENTRIES / 4);
    }

    #[test]
    fn a_brush_reaches_as_far_as_it_is_stretched() {
        assert!((largest(DMat2::from_diagonal(DVec2::new(3.0, 0.5))) - 3.0).abs() < 1e-9);
        let turned = DMat2::from_angle(0.7) * DMat2::from_diagonal(DVec2::new(1.0, 2.0));
        assert!((largest(turned) - 2.0).abs() < 1e-9);
    }
}

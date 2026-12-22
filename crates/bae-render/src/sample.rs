//! Layer pixels read back for `sampleImage` expressions without waiting for the
//! GPU ([`bae_anim::ImageSamples`] explains the round trip;
//! [`crate::Renderer::read_samples`] starts it).

use std::sync::Arc;

use bae_anim::{ImageSamples, LayerPixels, SampleKey};
use bae_gpu::transfer::{ImageData, PendingReadback};
use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimPath, Time};

use crate::error::RenderError;
use crate::geom::IRect;
use crate::input::{LayerContent, RenderComp};
use crate::request::BitDepth;

/// One sampled layer image being read back.
#[derive(Debug)]
struct Job {
    readback: PendingReadback,
    reads: Reads,
}

/// What a read-back is for.
#[derive(Debug)]
struct Reads {
    generation: u64,
    /// Layer pixels the read-back texels cover (full resolution).
    rect: IRect,
    keys: Vec<SampleKey>,
    /// The read-back is all of the layer: kept for its next samples.
    whole: bool,
    /// See [`LayerImage::visible`].
    visible: f32,
}

/// Read-backs in flight.
#[derive(Debug, Default)]
pub(crate) struct SampleJobs {
    jobs: Vec<Job>,
}

impl SampleJobs {
    pub(crate) fn push(
        &mut self,
        generation: u64,
        readback: PendingReadback,
        rect: IRect,
        keys: Vec<SampleKey>,
        whole: bool,
        depth: BitDepth,
    ) {
        let reads = Reads {
            generation,
            rect,
            keys,
            whole,
            visible: match depth {
                BitDepth::Bpc8 => 0.5 / 255.0,
                BitDepth::Bpc16 => 0.5 / 32768.0,
                BitDepth::Float32 => 0.0,
            },
        };
        self.jobs.push(Job { readback, reads });
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Stores the values of finished read-backs; true when any arrived.
    pub(crate) fn finish(&mut self, samples: &ImageSamples) -> bool {
        let before = self.jobs.len();
        self.jobs.retain(|job| match job.readback.try_finish() {
            None => true,
            Some(result) => {
                fill(samples, &job.reads, result.ok());
                false
            }
        });
        self.jobs.len() != before
    }

    /// Waits for every read-back and stores the values.
    pub(crate) fn wait(
        &mut self,
        gpu: &GpuContext,
        samples: &ImageSamples,
    ) -> Result<(), RenderError> {
        for job in std::mem::take(&mut self.jobs) {
            let data = job.readback.wait(gpu)?;
            fill(samples, &job.reads, Some(data));
        }
        Ok(())
    }
}

/// The values of `reads` from its `data` (transparent black when the read-back
/// failed).
fn fill(samples: &ImageSamples, reads: &Reads, data: Option<ImageData>) {
    let image = data.map(|data| LayerImage::new(data, reads.rect, reads.visible, reads.whole));
    for key in &reads.keys {
        let rgba = image.as_ref().map_or([0.0; 4], |i| i.average(key.area()));
        samples.fulfil(reads.generation, key.clone(), rgba);
    }
    if reads.whole
        && let (Some(image), Some(key)) = (image, reads.keys.first())
    {
        samples.store_image(reads.generation, key.source(), Arc::new(image));
    }
}

/// A layer that draws nothing: every sample of it is transparent.
#[derive(Debug)]
pub(crate) struct NoPixels;

impl LayerPixels for NoPixels {
    fn average(&self, _: [f64; 4]) -> [f32; 4] {
        [0.0; 4]
    }

    fn bytes(&self) -> usize {
        0
    }
}

/// Pixels per side of the squares [`LayerImage`] keeps sums of.
const BLOCK: u32 = 32;

/// Premultiplied texels read back from the GPU, covering `rect` (layer pixels).
#[derive(Debug)]
struct LayerImage {
    data: ImageData,
    rect: IRect,
    /// Fainter texels are transparent: AE's 8 and 16 bpc layers have no such
    /// alpha (the far tail of a blur, the last trace of an edge).
    visible: f32,
    /// The sum of each [`BLOCK`]-sized square of texels, row by row: an area of
    /// thousands of pixels a side is averaged from them. Empty when the image
    /// is not kept for more samples.
    blocks: Vec<[f64; 4]>,
}

impl LayerImage {
    fn new(data: ImageData, rect: IRect, visible: f32, blocks: bool) -> Self {
        let mut image = Self {
            data,
            rect,
            visible,
            blocks: Vec::new(),
        };
        if blocks {
            let (w, h) = (image.data.width, image.data.height);
            let columns = w.div_ceil(BLOCK) as usize;
            image.blocks = vec![[0.0; 4]; columns * h.div_ceil(BLOCK) as usize];
            for y in 0..h {
                let row = (y / BLOCK) as usize * columns;
                for x in 0..w {
                    let p = image.texel(x, y);
                    let sum = &mut image.blocks[row + (x / BLOCK) as usize];
                    for (s, p) in sum.iter_mut().zip(p) {
                        *s += f64::from(p);
                    }
                }
            }
        }
        image
    }
}

impl LayerImage {
    fn texel(&self, x: u32, y: u32) -> [f32; 4] {
        let p = texel(&self.data, x, y);
        if p[3] < self.visible { [0.0; 4] } else { p }
    }
}

/// Every pixel any of `keys` touches, in layer pixels (a zero-size area takes
/// the pixel under its centre).
pub(crate) fn region(keys: &[SampleKey]) -> IRect {
    let mut out: Option<IRect> = None;
    for key in keys {
        let [x0, y0, x1, y1] = pixels(key.area());
        let r = IRect { x0, y0, x1, y1 };
        out = Some(match out {
            None => r,
            Some(o) => IRect {
                x0: o.x0.min(r.x0),
                y0: o.y0.min(r.y0),
                x1: o.x1.max(r.x1),
                y1: o.y1.max(r.y1),
            },
        });
    }
    out.unwrap_or(IRect {
        x0: 0,
        y0: 0,
        x1: 1,
        y1: 1,
    })
}

/// The area actually averaged: `area`, or the pixel under its centre along an
/// axis where it has no extent.
fn effective(area: [f64; 4]) -> [f64; 4] {
    let [mut l, mut t, mut r, mut b] = area;
    if r <= l {
        l = ((l + r) / 2.0).floor();
        r = l + 1.0;
    }
    if b <= t {
        t = ((t + b) / 2.0).floor();
        b = t + 1.0;
    }
    [l, t, r, b]
}

fn pixels(area: [f64; 4]) -> [i32; 4] {
    let [l, t, r, b] = effective(area);
    let clamp = |v: f64| v.clamp(-1e9, 1e9) as i32;
    [
        clamp(l.floor()),
        clamp(t.floor()),
        clamp(r.ceil()),
        clamp(b.ceil()),
    ]
}

impl LayerPixels for LayerImage {
    /// AE's sampleImage value: the alpha-weighted average colour of `area` and
    /// its average alpha.
    fn average(&self, area: [f64; 4]) -> [f32; 4] {
        let (data, rect) = (&self.data, self.rect);
        let [l, t, r, b] = effective(area);
        let [x0, y0, x1, y1] = pixels(area);
        let total = (r - l) * (b - t);
        // Texels of the image under the area.
        let side = |v: i32, origin: i32, size: u32| {
            (i64::from(v) - i64::from(origin)).clamp(0, i64::from(size)) as u32
        };
        let (tx0, tx1) = (
            side(x0, rect.x0, data.width),
            side(x1.min(rect.x1), rect.x0, data.width),
        );
        let (ty0, ty1) = (
            side(y0, rect.y0, data.height),
            side(y1.min(rect.y1), rect.y0, data.height),
        );
        // How much of texel column `x` (row `y`) lies in the area.
        let wx = |x: u32| {
            let x = f64::from(rect.x0) + f64::from(x);
            (r.min(x + 1.0) - l.max(x)).max(0.0)
        };
        let wy = |y: u32| {
            let y = f64::from(rect.y0) + f64::from(y);
            (b.min(y + 1.0) - t.max(y)).max(0.0)
        };
        let columns = data.width.div_ceil(BLOCK) as usize;
        let mut sum = [0.0f64; 4];
        let mut y = ty0;
        while y < ty1 {
            let row_end = ((y / BLOCK + 1) * BLOCK).min(data.height);
            let mut x = tx0;
            while x < tx1 {
                let column_end = ((x / BLOCK + 1) * BLOCK).min(data.width);
                let covered = !self.blocks.is_empty()
                    && x % BLOCK == 0
                    && y % BLOCK == 0
                    && column_end <= tx1
                    && row_end <= ty1
                    && [wx(x), wx(column_end - 1), wy(y), wy(row_end - 1)] == [1.0; 4];
                if covered {
                    let block = self.blocks[(y / BLOCK) as usize * columns + (x / BLOCK) as usize];
                    for (s, b) in sum.iter_mut().zip(block) {
                        *s += b;
                    }
                } else {
                    for ty in y..row_end.min(ty1) {
                        let wy = wy(ty);
                        for tx in x..column_end.min(tx1) {
                            let w = wx(tx) * wy;
                            for (s, p) in sum.iter_mut().zip(self.texel(tx, ty)) {
                                *s += f64::from(p) * w;
                            }
                        }
                    }
                }
                x = column_end;
            }
            y = row_end;
        }
        let alpha = sum[3] / total;
        let straight = |c: f64| if sum[3] > 0.0 { c / sum[3] } else { 0.0 };
        [
            straight(sum[0]) as f32,
            straight(sum[1]) as f32,
            straight(sum[2]) as f32,
            alpha as f32,
        ]
    }

    fn bytes(&self) -> usize {
        self.data.data.len() + std::mem::size_of_val(self.blocks.as_slice())
    }
}

fn texel(data: &ImageData, x: u32, y: u32) -> [f32; 4] {
    let p = data.pixel(x, y);
    match data.format {
        wgpu::TextureFormat::Rgba16Float => std::array::from_fn(|c| {
            half::f16::from_bits(u16::from_le_bytes([p[2 * c], p[2 * c + 1]])).to_f32()
        }),
        wgpu::TextureFormat::Rgba32Float => std::array::from_fn(|c| {
            f32::from_le_bytes([p[4 * c], p[4 * c + 1], p[4 * c + 2], p[4 * c + 3]])
        }),
        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => {
            std::array::from_fn(|c| f32::from(p[c]) / 255.0)
        }
        _ => [0.0; 4],
    }
}

/// The comp `path` at `time` holding `layer`, inside `comp` (itself or a
/// nested comp; a preview of fewer layers does not count, nor one whose layers
/// are placed elsewhere).
pub(crate) fn find_comp<'a>(
    comp: &'a RenderComp,
    path: &PrimPath,
    time: Time,
    layer: &PrimPath,
) -> Option<&'a RenderComp> {
    if comp.path == *path
        && comp.time == time
        && !comp.placed
        && comp.layers.iter().any(|l| l.path == *layer)
    {
        return Some(comp);
    }
    comp.layers.iter().find_map(|l| match &l.content {
        LayerContent::Comp(nested) => find_comp(nested, path, time, layer),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×1 image: opaque red, then transparent.
    fn image() -> ImageData {
        let mut data = Vec::new();
        for px in [[1.0f32, 0.0, 0.0, 1.0], [0.0; 4]] {
            for c in px {
                data.extend_from_slice(&c.to_le_bytes());
            }
        }
        ImageData {
            width: 2,
            height: 1,
            format: wgpu::TextureFormat::Rgba32Float,
            bytes_per_row: 32,
            data,
        }
    }

    #[test]
    fn alpha_weighted_area_average() {
        let rect = IRect {
            x0: 10,
            y0: 0,
            x1: 12,
            y1: 1,
        };
        let average = |area| LayerImage::new(image(), rect, 0.0, false).average(area);
        // Exactly the red pixel.
        assert_eq!(average([10.0, 0.0, 11.0, 1.0]), [1.0, 0.0, 0.0, 1.0]);
        // Half red, half transparent: the colour stays red, alpha halves.
        assert_eq!(average([10.5, 0.0, 11.5, 1.0]), [1.0, 0.0, 0.0, 0.5]);
        // Outside the read-back: transparent.
        assert_eq!(average([20.0, 0.0, 21.0, 1.0]), [0.0; 4]);
        // No extent: the pixel under the centre.
        assert_eq!(average([10.5, 0.5, 10.5, 0.5]), [1.0, 0.0, 0.0, 1.0]);
    }

    /// Large areas of a kept image add up block sums: the same values as
    /// texel by texel, whole blocks inside, partial ones along the edges and
    /// anything beyond the image.
    #[test]
    fn block_sums_average_like_texels() {
        let (w, h) = (100u32, 70u32);
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let a = ((x * 7 + y * 13) % 5) as f32 / 4.0;
                for c in [a * 0.25, a * x as f32 / 100.0, 0.0, a] {
                    data.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        let data = ImageData {
            width: w,
            height: h,
            format: wgpu::TextureFormat::Rgba32Float,
            bytes_per_row: w * 16,
            data,
        };
        let rect = IRect {
            x0: -20,
            y0: 5,
            x1: 80,
            y1: 75,
        };
        let texels = LayerImage::new(data.clone(), rect, 0.2, false);
        let blocks = LayerImage::new(data, rect, 0.2, true);
        for area in [
            [-20.0, 5.0, 80.0, 75.0],
            [-3000.0, -3000.0, 3000.0, 3000.0],
            [-19.5, 6.25, 70.75, 74.0],
            [12.0, 37.0, 44.0, 69.0],
            [12.5, 37.5, 13.0, 38.0],
            [80.0, 75.0, 90.0, 90.0],
        ] {
            let (a, b) = (texels.average(area), blocks.average(area));
            let close = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
            assert!(close, "{area:?}: {a:?} and {b:?}");
        }
    }
}

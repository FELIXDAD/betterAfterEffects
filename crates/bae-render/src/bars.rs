//! What AE draws for footage it cannot show (its file is missing, or BAE
//! cannot read it): colour bars at the item's own size with the item's name
//! at the top left, white on black. Measured on AE 26 at 320 × 180,
//! 640 × 360, 1920 × 1080 and 3840 × 2160: the bars match to ±2 of 255.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::Time;
use parking_lot::Mutex;

use crate::IRect;
use crate::error::RenderError;
use crate::source::{EncodeContext, GpuImage, ImageAlpha, LayerSource, SourceRequest};

/// Provider ID of the bars with the item's name ([`PlaceholderRef`] in
/// [`CustomContent::data`](crate::CustomContent::data)); bae-text registers
/// it to write the name. Without it the bars are drawn without a name.
pub const PLACEHOLDER_PROVIDER: &str = "bae.placeholder";

/// AE's size for an item whose size is not known (File ▸ Import ▸
/// Placeholder).
pub const PLACEHOLDER_SIZE: [u32; 2] = [640, 480];

/// The bars of one item.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlaceholderRef {
    /// The item's name, written at the top left.
    pub name: String,
    /// The item's size in pixels.
    pub size: [u32; 2],
}

/// The name as a provider draws it: the black box at the bars' top left,
/// `size[0] × size[1]` pixels, with the coverage of the white text in it
/// (row-major).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Label {
    pub size: [u32; 2],
    pub coverage: Vec<u8>,
}

/// Where AE writes the name on bars `height` pixels tall: 36-pixel type
/// with its baseline 41.5 pixels down and 4 pixels in, in a black box 50
/// pixels tall that ends 4 pixels after the text. Bars under 360 pixels
/// tall get it scaled down with their height; taller ones the same size
/// (AE 26 at 1920 × 1080 and 3840 × 2160: a 50-pixel box).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelMetrics {
    pub font_size: f32,
    pub baseline: f32,
    pub margin: f32,
    /// The black box's height.
    pub height: u32,
}

impl LabelMetrics {
    pub fn new(bars_height: u32) -> Self {
        let h = (bars_height as f32).min(360.0);
        Self {
            font_size: h / 10.0,
            baseline: h * 41.5 / 360.0,
            margin: h * 4.0 / 360.0,
            height: ((h * 5.0 / 36.0).round() as u32).clamp(1, bars_height.max(1)),
        }
    }
}

const BARS: [[u8; 3]; 7] = [
    [204, 204, 204],
    [255, 255, 0],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [0, 0, 255],
];

const STRIP: [[u8; 3]; 7] = [
    [0, 0, 255],
    [19, 19, 19],
    [255, 0, 255],
    [19, 19, 19],
    [0, 255, 255],
    [19, 19, 19],
    [204, 204, 204],
];

/// The bars' colour at pixel `(x, y)` of `size`: seven bars over the top
/// two thirds, a strip of seven under them down to three quarters, two
/// grey ramps (white to black over the left three fifths and the rest)
/// down to seven eighths, and a grey scale of 21 steps (black, eleven
/// greys from dark to white, black) at the bottom.
fn bar_color([w, h]: [u32; 2], x: u32, y: u32) -> [u8; 3] {
    let (w, h, x, y) = (u64::from(w), u64::from(h), u64::from(x), u64::from(y));
    let column = ((x + 1) * 7 / w).min(6) as usize;
    if y < 2 * h / 3 {
        return BARS[column];
    }
    if y < 3 * h / 4 {
        return STRIP[column];
    }
    let grey = |v: u64| [v as u8; 3];
    if y < 7 * h / 8 {
        let split = 3 * w / 5;
        return if x < split {
            grey(255 - 255 * x / split.max(1))
        } else {
            grey(255 - 255 * (x - split) / (w - split).max(1))
        };
    }
    match (x + 1) * 21 / w {
        step @ 1..=11 => grey(255 * step / 11),
        _ => grey(0),
    }
}

/// AE's colour bars, `size` pixels: opaque 8-bit RGBA as a picture file
/// would hold it, row-major, with `label` over the top left.
pub fn color_bars(size: [u32; 2], label: Option<&Label>) -> Vec<[u8; 4]> {
    let [w, h] = size;
    let mut pixels = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = bar_color(size, x, y);
            pixels.push([r, g, b, 255]);
        }
    }
    if let Some(label) = label {
        let [lw, lh] = label.size;
        for y in 0..lh.min(h) {
            for x in 0..lw.min(w) {
                let c = label
                    .coverage
                    .get((y * lw + x) as usize)
                    .copied()
                    .unwrap_or(0);
                pixels[(y * w + x) as usize] = [c, c, c, 255];
            }
        }
    }
    pixels
}

/// The longest side of the bars' texture, and its most texels (8K).
const LONGEST: f64 = 16_384.0;
const MOST: f64 = 8192.0 * 4320.0;
/// The longest side the bars cover.
const FARTHEST: u32 = 1 << 24;

/// Colour bars as a layer source (a still): uploaded once, on first use.
pub struct ColorBars {
    size: [u32; 2],
    label: Option<Label>,
    hash: u64,
    image: Mutex<Option<GpuImage>>,
}

impl std::fmt::Debug for ColorBars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ColorBars")
            .field("size", &self.size)
            .field("label", &self.label.as_ref().map(|l| l.size))
            .finish_non_exhaustive()
    }
}

impl ColorBars {
    /// Bars `size` pixels large (at least one), with `label`.
    pub fn new(size: [u32; 2], label: Option<Label>) -> Self {
        use std::hash::{Hash, Hasher};
        let size = size.map(|v| v.max(1));
        let mut hasher = rustc_hash::FxHasher::default();
        "bae.color_bars".hash(&mut hasher);
        size.hash(&mut hasher);
        label.hash(&mut hasher);
        Self {
            size,
            label,
            hash: hasher.finish(),
            image: Mutex::new(None),
        }
    }

    /// The bars of `placeholder` without its name.
    pub fn unlabeled(placeholder: &PlaceholderRef) -> Arc<dyn LayerSource> {
        Arc::new(Self::new(placeholder.size, None))
    }
}

impl LayerSource for ColorBars {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn content_hash(&self, _time: Time) -> u64 {
        self.hash
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let mut image = self.image.lock();
        if let Some(image) = image.as_ref() {
            return Ok(image.clone());
        }
        // Larger ones (a damaged project can say four billion pixels) are a
        // smaller picture shown larger, without the name.
        let [width, height] = self.size.map(f64::from);
        let step = (width.max(height) / LONGEST)
            .max((width * height / MOST).sqrt())
            .ceil() as u32;
        let [w, h] = self.size.map(|v| v.div_ceil(step.max(1)));
        let label = self.label.as_ref().filter(|_| step <= 1);
        let data: Vec<u8> = color_bars([w, h], label)
            .iter()
            .flat_map(|p| p.map(|v| half::f16::from_f32(f32::from(v) / 255.0).to_bits()))
            .flat_map(u16::to_le_bytes)
            .collect();
        let texture = bae_gpu::transfer::create_texture_with_data(
            ctx.gpu,
            &wgpu::TextureDescriptor {
                label: Some("bae-render.color_bars"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: crate::pool::POOL_USAGE,
                view_formats: &[],
            },
            &data,
        )?;
        let mut bars = GpuImage::from_texture(texture, ImageAlpha::Opaque);
        if step > 1 {
            let [w, h] = self.size.map(|v| v.min(FARTHEST));
            bars.rect = IRect::from_size(w, h);
            bars.pixel_scale = f64::from(step);
        }
        *image = Some(bars.clone());
        Ok(bars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_are_aes() {
        // Samples of AE 26's placeholder at 640 × 360.
        let size = [640, 360];
        let at = |x, y| bar_color(size, x, y);
        assert_eq!(at(10, 100), [204, 204, 204]);
        assert_eq!(at(100, 100), [255, 255, 0]);
        assert_eq!(at(630, 100), [0, 0, 255]);
        assert_eq!(at(100, 250), [19, 19, 19]);
        assert_eq!(at(0, 280), [255; 3]);
        assert_eq!(at(384, 280), [255; 3]);
        assert_eq!(at(639, 290), [1; 3]);
        assert_eq!(at(10, 330), [0; 3]);
        assert_eq!(at(40, 330), [23; 3]);
        assert_eq!(at(350, 330), [255; 3]);
        assert_eq!(at(400, 330), [0; 3]);
    }

    #[test]
    fn the_label_is_drawn_over_the_top_left() {
        let label = Label {
            size: [4, 2],
            coverage: vec![0, 255, 0, 255, 0, 0, 0, 0],
        };
        let pixels = color_bars([20, 10], Some(&label));
        assert_eq!(pixels[0], [0, 0, 0, 255]);
        assert_eq!(pixels[1], [255, 255, 255, 255]);
        assert_eq!(pixels[20], [0, 0, 0, 255]);
        // Under the label: the bars.
        assert_eq!(pixels[2 * 20], [204, 204, 204, 255]);
    }

    #[test]
    fn the_label_scales_down_with_short_bars_only() {
        let m = LabelMetrics::new(360);
        assert_eq!(m.height, 50);
        assert!((m.font_size - 36.0).abs() < 0.01);
        assert_eq!(LabelMetrics::new(180).height, 25);
        assert_eq!(LabelMetrics::new(1080), m);
        assert_eq!(LabelMetrics::new(2160), m);
    }
}

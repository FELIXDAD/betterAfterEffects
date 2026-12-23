//! Shared GPU test harness: images as f32 pixels, upload/readback, running a
//! built-in effect through a `Standalone` target, comparisons.
//!
//! GPU tests skip (with a note) when the machine has no usable adapter; set
//! `BAE_REQUIRE_GPU=1` to make that a failure.

#![allow(dead_code)]

use std::sync::Arc;

use bae_effects::{Builtin, Standalone};
use bae_gpu::GpuContext;
use bae_gpu::transfer;
use bae_gpu::wgpu;
use bae_model::{ParamKind, PrimPath, Value};
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderEffect};

pub const F32: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
pub const F16: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// One GPU context per test binary: the built-in effects are process-wide
/// statics and cache pipelines (bae-plugin's per format, not per device).
pub fn context() -> Option<Arc<GpuContext>> {
    static CONTEXT: std::sync::OnceLock<Option<Arc<GpuContext>>> = std::sync::OnceLock::new();
    CONTEXT.get_or_init(create_context).clone()
}

/// Software and virtual adapters (CI: WARP on Windows, the paravirtual GPU
/// on macOS runners) implement `pow` / `exp2` / `sin` and float rounding with
/// less precision than hardware; tolerances are scaled by this factor there.
pub fn tolerance_scale(gpu: &GpuContext) -> f32 {
    match gpu.adapter_info().device_type {
        wgpu::DeviceType::Cpu | wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => 4.0,
        _ => 1.0,
    }
}

/// Whether a processor does the drawing (WARP on the Windows CI): tests over
/// every effect, minutes of compiling shaders alone, then try fewer settings.
pub fn software(gpu: &GpuContext) -> bool {
    gpu.adapter_info().device_type == wgpu::DeviceType::Cpu
}

fn create_context() -> Option<Arc<GpuContext>> {
    let ctx = bae_gpu::testing::shared_context()?;
    if tolerance_scale(&ctx) > 1.0 {
        eprintln!(
            "GPU tests on software/virtual adapter {:?} ({:?}): tolerances x{}",
            ctx.adapter_info().name,
            ctx.adapter_info().device_type,
            tolerance_scale(&ctx)
        );
    }
    Some(ctx)
}

/// An RGBA image (premultiplied unless stated) as f32 pixels covering `rect`.
#[derive(Clone, Debug)]
pub struct Pixels {
    pub rect: IRect,
    pub data: Vec<[f32; 4]>,
}

impl Pixels {
    pub fn new(rect: IRect, f: impl Fn(i32, i32) -> [f32; 4]) -> Self {
        let mut data = Vec::with_capacity(rect.area() as usize);
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                data.push(f(x, y));
            }
        }
        Self { rect, data }
    }

    /// Transparent outside the rect (AE semantics).
    pub fn get(&self, x: i32, y: i32) -> [f32; 4] {
        let r = self.rect;
        if x < r.x0 || y < r.y0 || x >= r.x1 || y >= r.y1 {
            return [0.0; 4];
        }
        self.data[((y - r.y0) as usize) * r.width() as usize + (x - r.x0) as usize]
    }

    /// Clamped to the rect (Repeat Edge Pixels).
    pub fn get_clamped(&self, x: i32, y: i32) -> [f32; 4] {
        let r = self.rect;
        self.get(x.clamp(r.x0, r.x1 - 1), y.clamp(r.y0, r.y1 - 1))
    }

    /// Applies `f` to every pixel.
    pub fn map(&self, f: impl Fn([f32; 4]) -> [f32; 4]) -> Self {
        Self {
            rect: self.rect,
            data: self.data.iter().map(|c| f(*c)).collect(),
        }
    }

    pub fn upload(&self, gpu: &GpuContext, format: wgpu::TextureFormat) -> GpuImage {
        let [w, h] = self.rect.size();
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("test input"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: bae_effects::IMAGE_USAGE,
            view_formats: &[],
        });
        let bytes: Vec<u8> = match format {
            F32 => self
                .data
                .iter()
                .flatten()
                .flat_map(|x| x.to_le_bytes())
                .collect(),
            F16 => self
                .data
                .iter()
                .flatten()
                .flat_map(|x| half::f16::from_f32(*x).to_le_bytes())
                .collect(),
            other => panic!("{other:?}"),
        };
        transfer::upload_texture(
            gpu,
            &texture,
            transfer::TextureRegion::full(&texture),
            &bytes,
        )
        .unwrap();
        Standalone::image(texture, self.rect, ImageAlpha::Premultiplied)
    }

    pub fn download(gpu: &GpuContext, image: &GpuImage) -> Self {
        let data = transfer::read_texture(gpu, &image.texture).unwrap();
        let w = image.rect.width() as usize;
        let mut out = Vec::with_capacity(image.rect.area() as usize);
        for y in 0..image.rect.height() as usize {
            for x in 0..w {
                let px = data.pixel(x as u32, y as u32);
                let c: [f32; 4] = match data.format {
                    F32 => std::array::from_fn(|k| {
                        f32::from_le_bytes(px[4 * k..4 * k + 4].try_into().unwrap())
                    }),
                    F16 => std::array::from_fn(|k| {
                        half::f16::from_le_bytes(px[2 * k..2 * k + 2].try_into().unwrap()).to_f32()
                    }),
                    other => panic!("{other:?}"),
                };
                out.push(c);
            }
        }
        Self {
            rect: image.rect,
            data: out,
        }
    }
}

/// Largest absolute channel difference over `rect` (pixels outside an image's
/// rect count as transparent) and where it occurs.
pub fn max_diff(got: &Pixels, want: &Pixels, rect: IRect) -> (f32, (i32, i32), usize) {
    let mut worst = (0.0f32, (0, 0), 0);
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let (g, w) = (got.get(x, y), want.get(x, y));
            for k in 0..4 {
                let d = (g[k] - w[k]).abs();
                if d > worst.0 || d.is_nan() {
                    worst = (d, (x, y), k);
                }
            }
        }
    }
    worst
}

pub fn assert_close(got: &Pixels, want: &Pixels, rect: IRect, tol: f32, what: &str) {
    let tol = context().map_or(1.0, |g| tolerance_scale(&g)) * tol;
    let (d, (x, y), k) = max_diff(got, want, rect);
    if d <= tol && !d.is_nan() {
        return;
    }
    // Extent of the mismatch, for diagnosis.
    let (mut n, mut bbox) = (0, IRect::EMPTY);
    for yy in rect.y0..rect.y1 {
        for xx in rect.x0..rect.x1 {
            let (g, w) = (got.get(xx, yy), want.get(xx, yy));
            if (0..4).any(|c| (g[c] - w[c]).abs() > tol || g[c].is_nan()) {
                n += 1;
                let r = IRect::new(xx, yy, xx + 1, yy + 1);
                bbox = if bbox.is_empty() { r } else { bbox.union(&r) };
            }
        }
    }
    panic!(
        "{what}: max diff {d} > {tol} at ({x}, {y}) channel {k}: got {:?}, want {:?}; {n} pixels differ within {bbox:?} (rect {rect:?})",
        got.get(x, y),
        want.get(x, y)
    );
}

pub fn instance(match_name: &str, params: Vec<(u32, Value)>) -> RenderEffect {
    RenderEffect {
        path: PrimPath::new("/comps/main/layers/a/effects/fx").unwrap(),
        effect: match_name.to_owned(),
        enabled: true,
        params,
    }
}

/// Renders `fx` on `input` for `roi` at `scale` and reads the result back.
pub fn run(
    gpu: &Arc<GpuContext>,
    format: wgpu::TextureFormat,
    fx: &Builtin,
    params: Vec<(u32, Value)>,
    input: &Pixels,
    roi: IRect,
    scale: f64,
) -> Pixels {
    run_depth(gpu, format, fx, params, input, roi, scale, true)
}

/// [`run`] with explicit depth semantics: `float` = 32 bpc (no clamping),
/// `false` = 8 / 16 bpc (AE's default project).
#[allow(clippy::too_many_arguments)]
pub fn run_depth(
    gpu: &Arc<GpuContext>,
    format: wgpu::TextureFormat,
    fx: &Builtin,
    params: Vec<(u32, Value)>,
    input: &Pixels,
    roi: IRect,
    scale: f64,
    float: bool,
) -> Pixels {
    let inst = instance(&fx.info.match_name, params);
    let p = EffectParams {
        scale,
        float,
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), format);
    let image = input.upload(gpu, format);
    let out = fx.render(&mut target, &p, &image, roi).unwrap();
    target.finish().unwrap();
    Pixels::download(gpu, &out)
}

pub fn builtin(match_name: &str) -> &'static Builtin {
    bae_effects::get(match_name).unwrap_or_else(|| panic!("no built-in {match_name}"))
}

/// A deterministic test image: colour ramps, a hard-edged shape, partial
/// alpha, and a few HDR values (premultiplied).
pub fn test_image(rect: IRect) -> Pixels {
    Pixels::new(rect, |x, y| {
        let fx = (x - rect.x0) as f32 / rect.width().max(1) as f32;
        let fy = (y - rect.y0) as f32 / rect.height().max(1) as f32;
        let hash =
            (x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663)).rem_euclid(1000) as f32 / 1000.0;
        let r = fx;
        let g = fy;
        let b = hash;
        let mut a = if (x / 7 + y / 5) % 4 == 0 { 0.5 } else { 1.0 };
        if (x + y) % 11 == 0 {
            a = 0.0;
        }
        let hdr = if x % 13 == 0 && y % 9 == 0 { 2.5 } else { 1.0 };
        [r * hdr * a, g * a, b * a, a]
    })
}

pub fn unpremultiply(c: [f32; 4]) -> [f32; 4] {
    if c[3] <= 0.0 {
        [0.0; 4]
    } else {
        [c[0] / c[3], c[1] / c[3], c[2] / c[3], c[3]]
    }
}

pub fn premultiply(c: [f32; 4]) -> [f32; 4] {
    [c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]]
}

pub fn color(c: [f64; 4]) -> Value {
    Value::Color(c)
}

/// xorshift64*, uniform in [0, 1).
pub struct Rng(pub u64);

impl Rng {
    /// The same numbers every time for effect `match_name`.
    pub fn of(match_name: &str) -> Self {
        Self(match_name.bytes().fold(0x9E37_79B9_7F4A_7C15, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
        }))
    }

    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn within(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// Every control but a few at some other value, points in a layer of `size`.
pub fn values(fx: &Builtin, rng: &mut Rng, size: [f64; 2]) -> Vec<(u32, Value)> {
    let mut out = Vec::new();
    for p in &fx.def().params {
        if rng.next() < 0.25 {
            continue;
        }
        let point = |rng: &mut Rng| size.map(|s| rng.within(-0.1, 1.1) * s);
        let value = match &p.kind {
            ParamKind::Slider {
                slider_min,
                slider_max,
                integer,
                ..
            } => {
                // As often near the low end as anywhere else.
                let t = rng.next();
                let t = if rng.next() < 0.5 { t * t * t } else { t };
                // Particle Playground's grid: 800 × 800 large particles take a
                // software adapter half an hour.
                let grid = fx.info.match_name == "ADBE Playgnd" && matches!(p.id, 132 | 133);
                let slider_max = if grid { 20. } else { *slider_max };
                let v = slider_min + (slider_max - slider_min) * t;
                if *integer {
                    Value::Int(v.round() as i64)
                } else {
                    Value::Float(v)
                }
            }
            ParamKind::Angle => Value::Float(rng.within(-400.0, 400.0)),
            ParamKind::Checkbox => Value::Bool(rng.next() < 0.5),
            ParamKind::Color => Value::Color([rng.next(), rng.next(), rng.next(), 1.0]),
            ParamKind::Point => Value::Vec2(point(rng)),
            ParamKind::Point3d => {
                let [x, y] = point(rng);
                Value::Vec3([x, y, rng.within(-100.0, 100.0)])
            }
            ParamKind::Popup { options } => {
                Value::Int(1 + (rng.next() * options.len() as f64) as i64)
            }
            _ => continue,
        };
        out.push((p.id, value));
    }
    if fx.info.match_name == "ADBE Playgnd" {
        // Not millions of dots, each as large as the layer: half an hour on a
        // software adapter.
        for (id, value) in &mut out {
            let most: f64 = match id {
                103 => 200.0,                        // a second
                134 | 135 => 30.0,                   // across and down
                102 | 110 | 136 | 202 | 231 => 12.0, // radii
                _ => continue,
            };
            match value {
                Value::Float(v) => *v = v.clamp(-most, most),
                Value::Int(v) => *v = (*v).clamp(-most as i64, most as i64),
                _ => {}
            }
        }
    }
    out
}

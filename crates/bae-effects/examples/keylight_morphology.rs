//! GPU time of Keylight's screen-matte morphology on a 4K frame.
//!
//! ```sh
//! cargo run -p bae-effects --example keylight_morphology
//! ```
//!
//! Screen Shrink/Grow, Despot Black and Despot White at radii 1, 10, 100 and
//! 1000 px on a 3840 x 2160 green screen (Rgba16Float, Screen Matte view).
//! Each entry is the time per frame of frames submitted back to back until
//! the GPU is idle (encoding included, as in `benches/effects.rs`), less the
//! same frame without morphology.

use std::sync::Arc;
use std::time::Instant;

use bae_effects::Standalone;
use bae_gpu::wgpu;
use bae_gpu::{GpuContext, GpuContextDescriptor};
use bae_model::{PrimPath, Value};
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderEffect};

const SIZE: [u32; 2] = [3840, 2160];

/// Discs and bars of foreground (soft and hard edges) and specks on green.
fn input(gpu: &GpuContext) -> GpuImage {
    let [w, h] = SIZE;
    let mut bytes = Vec::with_capacity((w * h * 8) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (f64::from(x % 640) - 320., f64::from(y % 540) - 270.);
            let disc = ((200. - (fx * fx + fy * fy).sqrt()) / 6.).clamp(0., 1.);
            let bar = f64::from((x / 37) % 9 == 0 && y > h / 2);
            let speck = f64::from((x * 7 + y * 13) % 997 == 0);
            let cover = disc.max(bar).max(speck);
            let c = [
                0.8 * cover + 0.1 * (1. - cover),
                0.4 * cover + 0.8 * (1. - cover),
                0.3 * cover + 0.2 * (1. - cover),
                1.,
            ];
            for v in c {
                bytes.extend_from_slice(&half::f16::from_f64(v).to_le_bytes());
            }
        }
    }
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("keylight morphology input"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: bae_effects::IMAGE_USAGE,
        view_formats: &[],
    });
    bae_gpu::transfer::upload_texture(
        gpu,
        &texture,
        bae_gpu::transfer::TextureRegion::full(&texture),
        &bytes,
    )
    .unwrap();
    Standalone::image(texture, IRect::from_size(w, h), ImageAlpha::Premultiplied)
}

/// Milliseconds per frame with `params`: five frames submitted back to back,
/// wall time until the GPU is idle, divided by five; the median of three runs.
fn frame(gpu: &Arc<GpuContext>, image: &GpuImage, params: Vec<(u32, Value)>) -> f64 {
    let fx = bae_effects::get("Keylight 906").unwrap();
    let inst = RenderEffect {
        path: PrimPath::new("/comps/bench/layers/a/effects/fx").unwrap(),
        effect: "Keylight 906".to_owned(),
        enabled: true,
        params,
    };
    let p = EffectParams::new(&inst);
    let roi = image.rect;
    let mut target = Standalone::new(gpu.clone(), wgpu::TextureFormat::Rgba16Float);
    for _ in 0..2 {
        let _ = fx.render(&mut target, &p, image, roi).unwrap();
        target.finish().unwrap();
    }
    gpu.wait_idle().unwrap();
    let mut times = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        for _ in 0..5 {
            let _ = fx.render(&mut target, &p, image, roi).unwrap();
            target.submit();
        }
        target.finish().unwrap();
        gpu.wait_idle().unwrap();
        times.push(start.elapsed().as_secs_f64() * 1e3 / 5.);
    }
    times.sort_by(f64::total_cmp);
    times[1]
}

fn main() {
    let gpu = GpuContext::new_headless(GpuContextDescriptor::default().with_env()).unwrap();
    println!("adapter: {}", gpu.adapter_info().name);
    let image = input(&gpu);
    let base = vec![(4, Value::Color([0.1, 0.8, 0.2, 1.])), (2, Value::Int(5))];
    // Radii from the command line, 1 10 100 1000 by default.
    let mut radii: Vec<f64> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    if radii.is_empty() {
        radii = vec![1., 10., 100., 1000.];
    }
    let none = frame(&gpu, &image, base.clone());
    println!("no morphology: {none:.2} ms");
    let head: String = radii.iter().map(|r| format!(" r = {r} |")).collect();
    println!("| operation |{head}");
    println!("|---|{}", "---:|".repeat(radii.len()));
    for (label, id, sign) in [
        ("Screen Grow", 15, 1.),
        ("Screen Shrink", 15, -1.),
        ("Despot Black", 17, 1.),
        ("Despot White", 18, 1.),
    ] {
        let mut row = format!("| {label} |");
        for &r in &radii {
            let mut params = base.clone();
            params.push((id, Value::Float(sign * r)));
            let ms = frame(&gpu, &image, params) - none;
            row += &format!(" {ms:.2} ms |");
        }
        println!("{row}");
    }
}

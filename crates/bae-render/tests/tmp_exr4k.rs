//! 4K EXR sequence: decoded, uploaded and drawn, a frame after the other, then again from the frame cache.
#![cfg(feature = "media")]
use bae_media::export::{EncodeSettings, ExrCompression, VideoCodec};
use bae_media::{AlphaMode, ColorInfo, CpuFrame, PixelAspect, PixelFormat};
use bae_model::{FrameRate, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, BitDepth, CompEvaluator, RenderRequest, Renderer};
use std::time::Instant;

#[test]
fn exr4k() {
    let gpu = bae_gpu::testing::shared_context().unwrap();
    let dir = std::path::PathBuf::from("/private/tmp/bae-opus-roto/exr4k");
    std::fs::create_dir_all(&dir).unwrap();
    let (w, h, n) = (3840u32, 2160u32, 24usize);
    let rate = FrameRate::from_fps(240.0);
    for i in 0..n {
        let path = dir.join(format!("f_{i:04}.exr"));
        if path.exists() {
            continue;
        }
        let mut s = EncodeSettings::new(&path, VideoCodec::Exr(ExrCompression::Zip), w, h, rate);
        s.alpha = AlphaMode::Opaque;
        let mut data = Vec::with_capacity((w * h * 16) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = ((x + 8 * i as u32) % 512) as f32 / 256.0;
                let u = ((y * 7 + x * 3) % 97) as f32 / 97.0;
                for c in [v, u, v * u, 1.0f32] {
                    data.extend_from_slice(&c.to_ne_bytes());
                }
            }
        }
        let f = CpuFrame {
            width: w,
            height: h,
            format: PixelFormat::Rgba32Float,
            data,
            alpha: AlphaMode::Opaque,
            color: ColorInfo::linear_bt709(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        bae_media::export::write_image_file(&s, &path, &f).unwrap();
    }
    let mut scene = SceneBuilder::new();
    let comp = scene
        .comp("main", w, h, rate, rate.frame_to_time(n as i64))
        .unwrap();
    let asset = scene
        .footage_asset("seq", &dir.join("f_0000.exr"), None, Some([w, h]))
        .unwrap();
    scene
        .set(&asset, "kind", Value::Enum("sequence".into()))
        .unwrap();
    scene
        .set(&asset, "frame_rate", Value::FrameRate(rate))
        .unwrap();
    scene.layer(&comp, "seq", "footage", Some(&asset)).unwrap();
    for depth in [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32] {
        let mut renderer = Renderer::new(gpu.clone());
        renderer.set_frame_cache_budget(0);
        renderer.set_layer_cache(None);
        let mut eval = AnimEvaluator::new(None);
        let request = RenderRequest {
            depth,
            ..RenderRequest::full()
        };
        for pass in ["decoded", "cached 1", "cached 2", "cached 3"] {
            let mut times = Vec::new();
            let all = Instant::now();
            for i in 0..n as i64 {
                let start = Instant::now();
                let rc = eval
                    .evaluate(scene.stage(), &comp, rate.frame_to_time(i))
                    .unwrap();
                let frame = renderer.render_frame(&rc, &request).unwrap();
                assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
                gpu.device()
                    .poll(bae_gpu::wgpu::PollType::wait_indefinitely())
                    .unwrap();
                times.push(start.elapsed().as_secs_f64() * 1e3);
            }
            let total = all.elapsed().as_secs_f64();
            times.sort_by(f64::total_cmp);
            println!(
                "EXR4K {depth:?} {pass}: median {:.2} ms, most {:.2} ms, {:.1} frames/s",
                times[n / 2],
                times[n - 1],
                n as f64 / total
            );
        }
    }
}

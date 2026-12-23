//! Draws pictures with BAE's Deep Glow: `deep_glow_tool JOBS`, each line of JOBS
//! `IN W H OUT TIMES id=value ...` (raw f32 RGBA, premultiplied).
use bae_effects::{Standalone, TargetEffect, effects::deep_glow::DeepGlow};
use bae_gpu::{transfer, wgpu};
use bae_model::{PrimPath, Value};
use bae_render::{Effect, EffectParams, IRect, ImageAlpha, RenderEffect};

fn main() {
    let gpu = bae_gpu::testing::shared_context().expect("a GPU");
    let jobs = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    // The installed version's parameters (an `EffectDef`).
    let def = std::fs::read_to_string(std::env::var("DEEP_GLOW_DEF").unwrap()).unwrap();
    let fx = DeepGlow::of(&serde_json::from_str(&def).unwrap()).unwrap();
    let f = wgpu::TextureFormat::Rgba16Float;
    let mut last = (String::new(), None);
    for job in jobs.lines() {
        let w: Vec<&str> = job.split(' ').collect();
        let (width, height): (u32, u32) = (w[1].parse().unwrap(), w[2].parse().unwrap());
        let rect = IRect::from_size(width, height);
        if last.0 != w[0] {
            let bytes = std::fs::read(w[0]).unwrap();
            let half: Vec<u8> = bytes
                .chunks_exact(4)
                .flat_map(|b| {
                    half::f16::from_f32(f32::from_le_bytes(b.try_into().unwrap())).to_le_bytes()
                })
                .collect();
            let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: f,
                usage: bae_effects::IMAGE_USAGE,
                view_formats: &[],
            });
            transfer::upload_texture(
                &gpu,
                &texture,
                transfer::TextureRegion::full(&texture),
                &half,
            )
            .unwrap();
            last = (w[0].to_owned(), Some(texture));
        }
        let image = Standalone::image(last.1.clone().unwrap(), rect, ImageAlpha::Premultiplied);
        let params = w[5..]
            .iter()
            .map(|p| {
                let (id, v) = p.split_once('=').unwrap();
                let c: Vec<f64> = v.split(',').map(|v| v.parse().unwrap()).collect();
                let v = if c.len() > 1 {
                    Value::Color([c[0], c[1], c[2], 1.0])
                } else {
                    Value::Float(c[0])
                };
                (id.parse().unwrap(), v)
            })
            .collect();
        let inst = RenderEffect {
            path: PrimPath::new("/c/l/fx").unwrap(),
            effect: "PEDG2".into(),
            enabled: true,
            params,
        };
        let p = EffectParams {
            float: true,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), f);
        let times: usize = w[4].parse().unwrap();
        let mut ms = Vec::new();
        for _ in 0..times.max(1) {
            let start = std::time::Instant::now();
            // Several frames in a batch: the GPU's clock is up, and waiting is a small part.
            for _ in 0..if times > 1 { 20 } else { 1 } {
                let out = fx.encode(&mut target, &p, &image, rect).unwrap();
                target.submit();
                last_out(out);
            }
            target.finish().unwrap();
            ms.push(start.elapsed().as_secs_f64() * 1000.0 / if times > 1 { 20.0 } else { 1.0 });
        }
        ms.sort_by(f64::total_cmp);
        if times > 1 {
            println!(
                "{} {}x{} {:.2} ms a frame (least {:.2})",
                w[5..].join(" "),
                width,
                height,
                ms[ms.len() / 2],
                ms[0]
            );
        }
        if w[3] != "-" {
            let out = fx.encode(&mut target, &p, &image, rect).unwrap();
            target.finish().unwrap();
            let data = transfer::read_texture(&gpu, &out.texture).unwrap();
            let mut bytes = Vec::with_capacity((width * height * 16) as usize);
            for y in 0..height {
                for x in 0..width {
                    let px = data.pixel(x, y);
                    for k in 0..4 {
                        bytes.extend(
                            half::f16::from_le_bytes([px[2 * k], px[2 * k + 1]])
                                .to_f32()
                                .to_le_bytes(),
                        );
                    }
                }
            }
            std::fs::write(w[3], bytes).unwrap();
        }
        let _ = fx.def();
    }
}

fn last_out<T>(_: T) {}

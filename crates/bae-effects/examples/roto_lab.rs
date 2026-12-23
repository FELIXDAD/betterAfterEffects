//! Object Matte against a true matte: `roto_lab <movie> <gt dir> <mode> [args]`.
//! Prints overlap, edge error and frame time per frame.
#![allow(warnings, clippy::all, clippy::pedantic)]
use bae_model::{PrimPath, Time, Value};
use bae_render::{
    FootageRef, LayerContent, OutputAlpha, RenderComp, RenderEffect, RenderError, RenderLayer,
    RenderRequest, Renderer, Resolution, graph::CompFrames,
};
use std::time::Instant;

#[path = "/private/tmp/bae-opus-roto/frames.rs"]
mod frames;

const CLIP: &str = "/comps/main/layers/clip";
fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}
struct Frames<F>(F);
impl<F: Fn(Time) -> RenderComp> CompFrames for Frames<F> {
    fn comp_at(&mut self, _: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(Some((self.0)(time)))
    }
}
/// The strokes the tracking worker drew in AE 26.2.1 (layer pixels).
fn strokes(radius: f64) -> Vec<f64> {
    // CLICK=x,y,r[;x,y,r...]: dabs instead, layer pixels.
    if let Ok(v) = std::env::var("CLICK") {
        let mut out = Vec::new();
        for dab in v.split(';') {
            let v: Vec<f64> = dab.split(',').map(|v| v.parse().unwrap()).collect();
            bae_vision::append_stroke(&mut out, Time::ZERO, v[2], &[[v[0], v[1]]]);
        }
        return out;
    }
    // LOAD=file: the numbers of a real project, six a line (SKIP=n: not the last n).
    if let Ok(v) = std::env::var("LOAD") {
        let mut out: Vec<f64> = std::fs::read_to_string(v).unwrap().split_whitespace().map(|v| v.parse().unwrap()).collect();
        let skip: usize = std::env::var("SKIP").map_or(0, |v| v.parse().unwrap());
        out.truncate(out.len() - skip * 6);
        return out;
    }
    // MUL: a larger copy of the clip.
    let mul = std::env::var("MUL").map_or(1., |v| v.parse().unwrap());
    let s = |x: f64, y: f64| [(x - 514.) / 0.474 * mul, (y - 123.) / 0.474 * mul];
    let all: [(&[[f64; 2]], f64); 6] = [
        (&[[800., 500.]], 1.),
        (
            &[
                [810., 230.],
                [790., 330.],
                [840., 480.],
                [720., 520.],
                [900., 560.],
                [660., 560.],
            ],
            1.,
        ),
        (&[[905., 410.], [930., 500.], [943., 590.]], 1.),
        (&[[760., 210.], [742., 260.], [748., 310.]], 1.),
        (&[[712., 260.], [716., 300.], [716., 345.]], -1.),
        (
            &[[725., 390.], [670., 430.], [645., 520.], [640., 590.]],
            1.,
        ),
    ];
    let n: usize = std::env::var("STROKES").map_or(6, |v| v.parse().unwrap());
    let mut out = Vec::new();
    for (points, sign) in all.iter().take(n) {
        // Dragged at an even speed: a point every quarter radius.
        let mut line: Vec<[f64; 2]> = vec![s(points[0][0], points[0][1])];
        for w in points.windows(2) {
            let (a, b) = (s(w[0][0], w[0][1]), s(w[1][0], w[1][1]));
            let len = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
            let n = (len / (radius / 4.).max(1.)).ceil().max(1.) as usize;
            for i in 1..=n {
                let t = i as f64 / n as f64;
                line.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        bae_vision::append_stroke(&mut out, Time::ZERO, sign * radius, &line);
    }
    out
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = |k: &str, d: f64| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let gpu = bae_gpu::testing::shared_context().expect("gpu");
    let mut r = Renderer::with_config(
        gpu.clone(),
        bae_render::RendererConfig {
            frame_cache_bytes: (env("CACHE_MB", 0.) as u64) << 20,
            layer_cache: false,
            ..Default::default()
        },
    );
    bae_effects::register(&mut bae_model::EffectRegistry::new(), r.effects_mut());
    let (w, h) = (env("W", 1920.) as u32, env("H", 1012.) as u32);
    let step = Time::from_seconds(1.).0 / 24;
    let radius = env("RADIUS", 12.5);
    let data = std::cell::RefCell::new(strokes(radius));
    let mode = env("MODE", 0.);
    let modes = vec![mode; data.borrow().len() / bae_vision::SEGMENT_LEN];
    let version = env("VERSION", 4.) as i64;
    let file = std::path::PathBuf::from(&args[0]);
    let scene = |t: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), w, h);
        comp.time = t;
        comp.frame_rate = bae_model::FrameRate::new(24, 1);
        let mut layer = RenderLayer::new(
            path(CLIP),
            LayerContent::Footage(FootageRef {
                asset: path("/assets/clip"),
                name: "clip".into(),
                psd_layer: None,
                file_revision: 0,
                file: Some(file.clone()),
                size: None,
                alphabetical: false,
                source_time: t,
                sequence: None,
                blend: None,
                proxy_of: None,
                color: Default::default(),
            }),
        );
        layer.time = t;
        let mut params = vec![
            (1, Value::Int(version)),
            (0, Value::FloatList(data.borrow().clone())),
            (
                bae_vision::SPAN,
                bae_vision::span_value(&[bae_vision::Span {
                    start: Time::ZERO,
                    base: Time::ZERO,
                    end: Time(step * 100_000),
                }]),
            ),
        ];
        if mode != 0. {
            params.push((bae_vision::STROKE_MODES, Value::FloatList(modes.clone())));
        }
        layer.effects.push(RenderEffect {
            path: path(&format!("{CLIP}/effects/roto")),
            enabled: true,
            effect: bae_vision::ROTO.into(),
            params,
        });
        comp.layers.push(layer);
        comp
    };
    let mut request = RenderRequest::full();
    if env("SCALE", 1.) != 1. {
        request.resolution = Resolution::Half;
    }
    let list: Vec<i64> = args[2]
        .split(',')
        .flat_map(|p| match p.split_once('-') {
            Some((a, b)) => (a.parse().unwrap()..=b.parse().unwrap()).collect::<Vec<i64>>(),
            None => vec![p.parse().unwrap()],
        })
        .collect();
    let out = args.get(3);
    let bake_scene = |t: Time| {
        let mut comp = scene(t);
        comp.layers[0].effects[0]
            .params
            .push((bae_vision::BAKE, Value::Bool(true)));
        comp
    };
    if let Ok(kind) = std::env::var("FREEZE") {
        let dir = tempfile::tempdir().unwrap();
        let sixteen = env("SIXTEEN", 0.) != 0.;
        r.yield_to_ui(true);
        let bake = |r: &mut Renderer, n: u64| loop {
            let comp = bake_scene(Time(step * n as i64));
            let f = r
                .render_frame_with(&comp, &request, Some(&mut Frames(&bake_scene)))
                .map_err(|e| e.to_string())?;
            if !f.incomplete {
                return Ok::<_, String>(f);
            }
        };
        for _ in 0..3 {
            bake(&mut r, 0).unwrap();
        }
        let started = Instant::now();
        let count = list.len() as u64;
        if kind == "new" {
            frames::write(&mut r, dir.path(), 0..count, sixteen, bake, |_| Ok(())).unwrap();
        } else {
            for n in 0..count {
                let frame = bake(&mut r, n).unwrap();
                let (w, h, depth, data) = if sixteen {
                    let mut rb = bae_render::ExportReadback::new(gpu.clone(), 1);
                    rb.submit(
                        &mut r,
                        &frame,
                        OutputAlpha::Straight,
                        bae_render::ReadbackFormat::Rgba16Float,
                        0,
                    );
                    let read = rb.wait_next().unwrap().unwrap();
                    let mut data = Vec::with_capacity(read.data.len());
                    for s in read.data.as_chunks::<2>().0 {
                        let v = half::f16::from_ne_bytes(*s).to_f32();
                        let v = (v.clamp(0., 1.) * 65535. + 0.5) as u16;
                        data.extend_from_slice(&v.to_be_bytes());
                    }
                    (read.width, read.height, png::BitDepth::Sixteen, data)
                } else {
                    let px = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
                    (px.width, px.height, png::BitDepth::Eight, px.data)
                };
                let file = std::fs::File::create(frames::frame_path(dir.path(), n)).unwrap();
                let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(depth);
                let mut writer = enc.write_header().unwrap();
                writer.write_image_data(&data).unwrap();
                writer.finish().unwrap();
            }
        }
        let secs = started.elapsed().as_secs_f64();
        let bytes: u64 = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|f| f.unwrap().metadata().unwrap().len())
            .sum();
        println!(
            "freeze {kind}: {count} frames in {secs:.2} s, {:.1} fps, {:.1} MB",
            count as f64 / secs,
            bytes as f64 / 1e6
        );
        return;
    }
    // CORRECT=<frame>: strokes on the largest errors there, like a user's.
    if let Ok(at) = std::env::var("CORRECT") {
        let at: i64 = at.parse().unwrap();
        for _ in 0..env("FIXES", 3.) as usize {
            let comp = scene(Time(step * at));
            let f = r
                .render_frame_with(&comp, &request, Some(&mut Frames(&scene)))
                .unwrap();
            let img = r.read_rgba8(&f, OutputAlpha::Straight).unwrap();
            let gt = std::fs::read(format!("{}/{at:03}.gray", args[1])).unwrap();
            let (w, h) = (1920usize, 1012usize);
            // Distance to the nearest pixel that is not this kind of error.
            let mut best = (0i32, 0usize, true);
            for missing in [true, false] {
                let bad = |i: usize| {
                    let (a, g) = (img.data[i * 4 + 3] > 127, gt[i] > 127);
                    a != g && g == missing
                };
                let mut d: Vec<i32> = (0..w * h)
                    .map(|i| if bad(i) { 1 << 20 } else { 0 })
                    .collect();
                for y in 0..h {
                    for x in 0..w {
                        let i = y * w + x;
                        let up = if y > 0 { d[i - w] } else { 0 };
                        let left = if x > 0 { d[i - 1] } else { 0 };
                        d[i] = d[i].min(up + 1).min(left + 1);
                    }
                }
                for y in (0..h).rev() {
                    for x in (0..w).rev() {
                        let i = y * w + x;
                        let down = if y + 1 < h { d[i + w] } else { 0 };
                        let right = if x + 1 < w { d[i + 1] } else { 0 };
                        d[i] = d[i].min(down + 1).min(right + 1);
                        if d[i] > best.0 {
                            best = (d[i], i, missing);
                        }
                    }
                }
            }
            let (d, i, missing) = best;
            let (x, y) = ((i % w) as f64, (i / w) as f64);
            println!("correct at {x},{y}: depth {d}, missing {missing}");
            let radius = (f64::from(d) * 0.5).clamp(2., 12.);
            bae_vision::append_stroke(
                &mut data.borrow_mut(),
                Time(step * at),
                if missing { radius } else { -radius },
                &[[x, y]],
            );
        }
    }
    // AGAIN=n: that many strokes more on the first frame, each shown.
    if let Ok(n) = std::env::var("AGAIN") {
        let mut times = Vec::new();
        for k in 0..n.parse::<usize>().unwrap() + 2 {
            let started = Instant::now();
            loop {
                let f = r.render_frame_with(&scene(Time::ZERO), &request, Some(&mut Frames(&scene))).unwrap();
                if !f.incomplete { break; }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            gpu.wait_idle().unwrap();
            if k > 1 { times.push(started.elapsed().as_secs_f64() * 1e3); }
            if k == 1 { bae_effects::lab_report(false); }
            bae_vision::append_stroke(&mut data.borrow_mut(), Time::ZERO, radius, &[[900. + k as f64, 700.]]);
        }
        times.sort_by(f64::total_cmp);
        println!("stroke median {:.1} ms best {:.1} worst {:.1}", times[times.len() / 2], times[0], times[times.len() - 1]);
        if std::env::var("LAB_TRACE").is_ok() { bae_effects::lab_report(true); }
        return;
    }
    let (mut sum_iou, mut sum_edge, mut worst) = (0., 0., 1f64);
    let mut times = Vec::new();
    let mut encode = Vec::new();
    for &n in &list {
        let comp = scene(Time(step * n));
        let started = Instant::now();
        let frame = loop {
            let f = r
                .render_frame_with(&comp, &request, Some(&mut Frames(&scene)))
                .unwrap();
            if !f.incomplete {
                break f;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        encode.push(started.elapsed().as_secs_f64() * 1e3);
        gpu.wait_idle().unwrap();
        let ms = started.elapsed().as_secs_f64() * 1e3;
        times.push(ms);
        if times.len() == 1 { bae_effects::lab_report(std::env::var("LAB_TRACE").is_ok_and(|v| v == "2")); }
        assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
        if env("NOREAD", 0.) != 0. {
            println!("{n:3} {ms:7.1} ms");
            continue;
        }
        let img = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        if let Some(dir) = out {
            bae_render::png_out::write_rgba8(
                &std::path::Path::new(dir).join(format!("f{}.png", 1000 + n)),
                &img,
            )
            .unwrap();
        }
        let gt = std::fs::read(format!("{}/{n:03}.gray", args[1])).unwrap();
        let (gw, gh) = (1920usize, 1012usize);
        let alpha = |x: usize, y: usize| {
            let (x, y) = (x * img.width as usize / gw, y * img.height as usize / gh);
            img.data[(y * img.width as usize + x) * 4 + 3]
        };
        let (mut inter, mut union, mut xor, mut per, mut miss, mut extra, mut g_sum) =
            (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut mae = 0u64;
        for y in 0..gh {
            for x in 0..gw {
                let gv = gt[y * gw + x];
                let av = alpha(x, y);
                let (a, g) = (av > 127, gv > 127);
                inter += u64::from(a && g);
                union += u64::from(a || g);
                xor += u64::from(a != g);
                miss += u64::from(g && !a);
                extra += u64::from(a && !g);
                g_sum += u64::from(g);
                mae += u64::from(av.abs_diff(gv));
                if x + 1 < gw {
                    per += u64::from(g != (gt[y * gw + x + 1] > 127));
                }
                if y + 1 < gh {
                    per += u64::from(g != (gt[(y + 1) * gw + x] > 127));
                }
            }
        }
        let iou = inter as f64 / union.max(1) as f64;
        let edge = xor as f64 / per as f64;
        sum_iou += iou;
        sum_edge += edge;
        worst = worst.min(iou);
        println!(
            "{n:3} IoU {iou:.4} edge {edge:6.2} px  mae {:.4} missing {:.3} extra {:.3}  {ms:7.1} ms",
            mae as f64 / (gw * gh) as f64 / 255.,
            miss as f64 / g_sum as f64,
            extra as f64 / g_sum as f64,
        );
    }
    let n = list.len() as f64;
    times.sort_by(f64::total_cmp);
    encode.sort_by(f64::total_cmp);
    println!("encode median {:.1} ms", encode[encode.len() / 2]);
    println!(
        "mean IoU {:.4} worst {worst:.4} edge {:.2} px  median {:.1} ms  max {:.1} ms  segments {}",
        sum_iou / n,
        sum_edge / n,
        times[times.len() / 2],
        times[times.len() - 1],
        data.borrow().len() / 6,
    );
    if std::env::var("LAB_TRACE").is_ok() { bae_effects::lab_report(true); }
}

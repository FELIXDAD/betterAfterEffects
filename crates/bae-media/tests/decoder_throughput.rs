//! Throughput from an opened 4K source to converted working textures.
//! Each playhead has its own demux cursor. Include the final GPU drain.
#![cfg(any(windows, target_os = "macos"))]
#[cfg(windows)]
use bae_gpu::WarmUp;
use bae_gpu::wgpu;
use bae_media::*;
use std::{
    sync::{Arc, Barrier},
    time::{Duration, Instant},
};
#[test]
#[ignore = "20 seconds of 4K decoding, needs BAE_BENCH_VIDEO and an idle GPU"]
fn multistream() {
    let path = std::path::PathBuf::from(std::env::var_os("BAE_BENCH_VIDEO").unwrap());
    let n = std::env::var("BAE_BENCH_STREAMS")
        .unwrap_or_else(|_| "1".into())
        .parse::<usize>()
        .unwrap();
    assert!((1..=10).contains(&n));
    let seconds = std::env::var("BAE_BENCH_SECONDS").map_or(20, |s| s.parse().unwrap());
    let ctx = bae_gpu::testing::shared_context().unwrap();
    let gpu = Arc::new(MediaGpu::new(ctx.clone()));
    #[cfg(windows)]
    bae_media::media_foundation::DecoderWarmUp
        .run(&ctx)
        .unwrap();
    let barrier = Arc::new(Barrier::new(n));
    let mut sources = Vec::new();
    for i in 0..n {
        let mut src = MediaFormats::builtin()
            .open(&path, &OpenOptions::default())
            .unwrap();
        let v = src.info().video.as_ref().unwrap();
        let frames = v.frame_count.unwrap() as i64;
        assert!(frames > 3);
        assert_eq!(v.width, 3840);
        let start = (i as i64 * 7) % frames;
        for f in 0..3 {
            let out = src
                .decode_gpu(&FrameRequest::new((start + f) % frames), &gpu)
                .unwrap();
            assert_eq!(out.width(), 3840);
        }
        sources.push((src, frames, (start + 3) % frames));
    }
    ctx.device()
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    println!(
        "READY backend={} n={n} {:?}",
        sources[0].0.info().format,
        bae_media::timing::decoders()
    );

    let _ = bae_media::timing::take();
    let mut handles = Vec::new();
    for (mut src, frames, mut index) in sources {
        let ctx = ctx.clone();
        let gpu = gpu.clone();
        let barrier = barrier.clone();
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            let begin = Instant::now();
            let mut count = 0;
            while begin.elapsed() < Duration::from_secs(seconds) {
                let frame = src.decode_gpu(&FrameRequest::new(index), &gpu).unwrap();
                count += 1;
                index = (index + 1) % frames;
                if count % 3 == 0 {
                    let last = ctx.queue().submit(std::iter::empty());
                    ctx.device()
                        .poll(wgpu::PollType::Wait {
                            submission_index: Some(last),
                            timeout: Some(Duration::from_secs(5)),
                        })
                        .unwrap();
                }
                drop(frame);
            }
            let last = ctx.queue().submit(std::iter::empty());
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(last),
                    timeout: Some(Duration::from_secs(5)),
                })
                .unwrap();
            // Hold all sources until the other playheads finish timing.
            (count as f64 / begin.elapsed().as_secs_f64(), src)
        }));
    }
    let results = handles
        .into_iter()
        .map(|h| h.join().unwrap())
        .collect::<Vec<_>>();
    let fps = results.iter().map(|r| r.0).collect::<Vec<_>>();
    println!(
        "DONE {fps:.2?} total={:.2} {:?}",
        fps.iter().sum::<f64>(),
        bae_media::timing::take().map(|(k, v)| (k.name(), v.count, v.mean().as_secs_f64() * 1000.))
    );
}

/// Use the 90-frame AVC sample from generate-decoder-samples.py --throughput.
#[cfg(windows)]
#[test]
#[ignore = "needs the generated 4K benchmark and an idle GPU"]
fn random_access() {
    let path = std::path::PathBuf::from(std::env::var_os("BAE_BENCH_VIDEO").unwrap());
    let hardware = std::env::var_os("BAE_BENCH_SOFTWARE").is_none();
    bae_media::media_foundation::set_hardware_decoding(hardware);
    let ctx = bae_gpu::testing::shared_context().unwrap();
    let gpu = MediaGpu::new(ctx.clone());
    bae_media::media_foundation::DecoderWarmUp
        .run(&ctx)
        .unwrap();
    let mut source = MediaFormats::builtin()
        .open(&path, &Default::default())
        .unwrap();
    let wait = || {
        ctx.device()
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap()
    };
    let first = source.decode_gpu(&FrameRequest::new(0), &gpu).unwrap();
    assert_eq!(first.width(), 3840);
    wait();
    drop(first);
    let _ = bae_media::timing::take();
    let start = Instant::now();
    for i in 1..=80 {
        let frame = source.decode_gpu(&FrameRequest::new(i), &gpu).unwrap();
        if i % 3 == 0 {
            wait();
        }
        drop(frame);
    }
    wait();
    let fps = 80. / start.elapsed().as_secs_f64();
    let mut times = Vec::new();
    for i in 0..50 {
        let start = Instant::now();
        let frame = source
            .decode_gpu(&FrameRequest::new((i * 37 + 9) % 89), &gpu)
            .unwrap();
        wait();
        times.push(start.elapsed().as_secs_f64() * 1000.);
        drop(frame);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{:?} sequence {fps:.2} fps, seek median {:.1} ms, max {:.1} ms",
        bae_media::timing::decoders(),
        (times[24] + times[25]) * 0.5,
        times[49]
    );
}

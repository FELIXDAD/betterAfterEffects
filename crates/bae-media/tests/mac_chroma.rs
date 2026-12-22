//! Sequential VideoToolbox playback into working textures, including the GPU drain.
#![cfg(target_os = "macos")]

use bae_media::{FrameRequest, MediaGpu, MediaSource, apple::AvSource};
use std::time::Instant;

#[test]
#[ignore = "set BAE_BENCH_VIDEO to a 4K 4:2:2 10-bit clip with at least 120 frames"]
fn mac_422_playback() {
    let path = std::path::PathBuf::from(std::env::var_os("BAE_BENCH_VIDEO").unwrap());
    let ctx = bae_gpu::testing::shared_context().unwrap();
    let gpu = MediaGpu::new(ctx.clone());
    let mut src = AvSource::open(&path).unwrap();
    let v = src.info().video.as_ref().unwrap();
    assert_eq!((v.width, v.height, v.bit_depth), (3840, 2160, 10));
    let decode = |src: &mut AvSource, index| {
        let frame = src.decode_gpu(&FrameRequest::new(index), &gpu).unwrap();
        assert_eq!((frame.width(), frame.height()), (3840, 2160));
        drop(frame);
        ctx.poll();
    };
    for index in 0..8 {
        decode(&mut src, index);
    }
    ctx.wait_idle().unwrap();
    let start = Instant::now();
    for index in 8..120 {
        decode(&mut src, index);
    }
    ctx.wait_idle().unwrap();
    println!(
        "4K 422 10-bit {:.2} fps",
        112. / start.elapsed().as_secs_f64()
    );
}

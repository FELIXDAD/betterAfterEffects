//! #1138: frames of 10-bit HEVC (BT.709 and BT.2020 PQ) and 8-bit H.264
//! decoded by bae-media, compared pixel by pixel with the same frames
//! rendered by After Effects (16 bpc project, no color management, 16-bit
//! PNG): the GPU path (what rendering and export use) and the CPU path
//! (panels). The clips and the AE renders stay outside the repository:
//! `tests/ae/hevc10_clips.sh <dir>` makes the clips, `tests/ae/hevc10_render.jsx`
//! renders frame 1 of each in AE (`aectl run`), then
//! `BAE_AE_HEVC_DIR=<dir> cargo test -p bae-media --test ae_hevc10 -- --ignored --nocapture`.

#![cfg(target_vendor = "apple")]

mod common;

use bae_media::{CpuFrame, FrameRequest, MediaSource as _};

const CLIPS: [&str; 6] = [
    "natural-hevc10-709",
    "natural-hevc10-pq",
    "natural-h264-709",
    "pattern-hevc10-709",
    "pattern-hevc10-pq",
    "pattern-h264-709",
];

/// An AE render: RGB in 0..1 per pixel.
fn read_png16(path: &std::path::Path) -> (u32, u32, Vec<[f32; 3]>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.bit_depth, png::BitDepth::Sixteen, "{}", path.display());
    let channels = info.color_type.samples();
    let px = buf[..info.buffer_size()]
        .chunks_exact(2 * channels)
        .map(|p| {
            std::array::from_fn(|c| {
                f32::from(u16::from_be_bytes([p[2 * c], p[2 * c + 1]])) / 65535.0
            })
        })
        .collect();
    (info.width, info.height, px)
}

#[derive(Default)]
struct Stats {
    n: usize,
    sum: f64,
    signed: [f64; 3],
    max: f32,
    at: (u32, u32),
    over: usize,
}

impl Stats {
    fn add(&mut self, x: u32, y: u32, d: [f32; 3]) {
        self.n += 1;
        let worst = d.iter().fold(0f32, |m, v| m.max(v.abs()));
        self.sum += d.iter().map(|v| f64::from(v.abs())).sum::<f64>() / 3.0;
        for c in 0..3 {
            self.signed[c] += f64::from(d[c]);
        }
        if worst > self.max {
            self.max = worst;
            self.at = (x, y);
        }
        if worst > 2.0 / 255.0 {
            self.over += 1;
        }
    }

    fn line(&self) -> String {
        let n = self.n.max(1) as f64;
        format!(
            "{:7} px  mean {:.5}  max {:.4} at {:?}  > 2/255: {:.2}%  mean signed R {:+.5} G {:+.5} B {:+.5}",
            self.n,
            self.sum / n,
            self.max,
            self.at,
            100.0 * self.over as f64 / n,
            self.signed[0] / n,
            self.signed[1] / n,
            self.signed[2] / n
        )
    }
}

/// `frame` against AE's `ae` (`w` wide): flat areas (AE's 3x3 neighbourhood
/// varies by less than a 10-bit step) and edges.
fn compare(frame: &CpuFrame, ae: &[[f32; 3]], w: u32, h: u32) -> (Stats, Stats) {
    let ae_at = |x: u32, y: u32| ae[(y * w + x) as usize];
    let (mut flat, mut edge) = (Stats::default(), Stats::default());
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let a = ae_at(x, y);
            let b = frame.pixel_f32(x, y);
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let mut lo = [f32::MAX; 3];
            let mut hi = [f32::MIN; 3];
            for dy in 0..3 {
                for dx in 0..3 {
                    let n = ae_at(x + dx - 1, y + dy - 1);
                    for c in 0..3 {
                        lo[c] = lo[c].min(n[c]);
                        hi[c] = hi[c].max(n[c]);
                    }
                }
            }
            if (0..3).all(|c| hi[c] - lo[c] < 2.0 / 1023.0) {
                flat.add(x, y, d);
            } else {
                edge.add(x, y, d);
            }
        }
    }
    (flat, edge)
}

#[test]
#[ignore = "needs After Effects renders (BAE_AE_HEVC_DIR)"]
fn decoded_frames_match_after_effects() {
    let Some(dir) = std::env::var_os("BAE_AE_HEVC_DIR") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let gpu = common::gpu().map(bae_media::MediaGpu::new);
    for name in CLIPS {
        let (w, h, ae) = read_png16(&dir.join("ae").join(format!("{name}_00001.png")));
        let mut source =
            bae_media::apple::AvSource::open(&dir.join(format!("{name}.mp4"))).unwrap();
        let request = FrameRequest::new(1);
        let mut frames = vec![("CPU", source.decode_cpu(&request).unwrap())];
        if let Some(gpu) = &gpu {
            let frame = source.decode_gpu(&request, gpu).unwrap();
            frames.push(("GPU", gpu.read_back(&frame).unwrap()));
        }
        for (path, frame) in &frames {
            assert_eq!((frame.width, frame.height), (w, h), "{name}");
            let (flat, edge) = compare(frame, &ae, w, h);
            println!(
                "{name} {path} ({:?} {:?}):",
                frame.format, frame.color.transfer
            );
            println!("  flat {}", flat.line());
            println!("  edge {}", edge.line());
        }
    }
}

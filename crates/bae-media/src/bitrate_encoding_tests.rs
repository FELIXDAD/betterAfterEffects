//! AE's Bitrate Encoding on this system's encoders, measured: the bits of
//! every second of a movie whose picture stands still for two seconds, is
//! full of grain for two, and so on. VBR, 1 pass follows the picture; CBR
//! holds the rate.

use crate::{
    AlphaMode, ColorInfo, CpuFrame, EncodeSettings, FrameRate, MediaEncoders, MediaError,
    PixelAspect, PixelFormat, VideoCodec,
};

const RATE: u64 = 4_000_000;
const FPS: u32 = 30;
const SECONDS: u32 = 12;
const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

/// Whether the picture of this second is full of grain.
fn busy(second: u32) -> bool {
    second / 2 % 2 == 1
}

fn frame(index: u32) -> CpuFrame {
    let mut seed = 0x2545_f491_u32.wrapping_mul(index + 1) | 1;
    let noise = busy(index / FPS);
    let mut data = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let still = [
                96,
                (y * 176 / HEIGHT) as u8 + 30,
                (x * 176 / WIDTH) as u8 + 30,
            ];
            let [b, g, r] = if noise {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                // Grain of ±20 levels, new in every frame: more than the
                // rate carries at full quality, not more than it can carry.
                let grain = seed.to_le_bytes();
                [0, 1, 2].map(|c| still[c] + grain[c] % 41 - 20)
            } else {
                still
            };
            data.extend_from_slice(&[b, g, r, 255]);
        }
    }
    CpuFrame {
        width: WIDTH,
        height: HEIGHT,
        format: PixelFormat::Bgra8,
        data,
        alpha: AlphaMode::Opaque,
        color: ColorInfo::srgb(),
        pixel_aspect: PixelAspect::SQUARE,
    }
}

/// The movie in `codec`; whether the encoder took the constant bit rate,
/// and the kbit of every second. `None`: no such encoder here.
fn kbit_per_second(codec: VideoCodec, bits: u8, constant: bool) -> Option<(bool, Vec<u64>)> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rate.mp4");
    let mut settings = EncodeSettings::new(&path, codec, WIDTH, HEIGHT, FrameRate::FPS_30);
    settings.bit_depth = bits;
    settings.bit_rate = Some(RATE);
    settings.constant_bit_rate = constant;
    let mut encoder = match MediaEncoders::builtin().create(&settings) {
        Ok(encoder) => encoder,
        Err(MediaError::Unsupported(reason)) if codec != VideoCodec::H264 || cfg!(windows) => {
            eprintln!("SKIP {codec:?} {bits} bit: {reason}");
            return None;
        }
        Err(error) => panic!("{codec:?}: {error}"),
    };
    let taken = encoder.settings().constant_bit_rate;
    for index in 0..FPS * SECONDS {
        encoder.push_frame(&frame(index)).unwrap();
    }
    let output = encoder.finish().unwrap();
    assert_eq!(output.frames, u64::from(FPS * SECONDS));
    let moov = crate::mp4::read_moov(&path).expect("moov");
    let sizes = crate::mp4::video_sample_sizes(&moov).expect("sample sizes");
    let times: Vec<_> = crate::mp4::video_samples(&moov)
        .expect("sample times")
        .collect();
    assert_eq!(sizes.len(), (FPS * SECONDS) as usize);
    assert_eq!(times.len(), sizes.len());
    // By the second a frame is shown in (the file has them in the order
    // they are decoded in, a keyframe before the frames shown before it).
    let mut seconds = vec![0; SECONDS as usize];
    for (bytes, time) in sizes.iter().zip(&times) {
        let shown = (time.presentation + 5_000_000 / i64::from(FPS)) / 10_000_000;
        seconds[shown.clamp(0, i64::from(SECONDS) - 1) as usize] += u64::from(*bytes);
    }
    let seconds = seconds.iter().map(|bytes| bytes * 8 / 1000).collect();
    Some((taken, seconds))
}

/// The mean of the seconds that are busy, or still.
fn mean(seconds: &[u64], of_busy: bool) -> u64 {
    let picked: Vec<u64> = (0..)
        .zip(seconds)
        .filter(|(second, _)| busy(*second) == of_busy)
        .map(|(_, kbit)| *kbit)
        .collect();
    picked.iter().sum::<u64>() / picked.len() as u64
}

#[test]
fn vbr_follows_the_picture_and_cbr_keeps_the_rate() {
    let target = RATE / 1000;
    let mut movies = Vec::new();
    for (codec, bits) in [
        (VideoCodec::H264, 8),
        (VideoCodec::Hevc, 8),
        (VideoCodec::Hevc, 10),
    ] {
        let Some((variable_taken, variable)) = kbit_per_second(codec, bits, false) else {
            continue;
        };
        let (taken, constant) = kbit_per_second(codec, bits, true).expect("the same encoder");
        eprintln!("{codec:?} {bits} bit at {target} kbit/s, kbit of every second:");
        eprintln!("  VBR, 1 pass {variable:?}");
        eprintln!("  CBR {constant:?} (taken by the encoder: {taken})");
        assert!(!variable_taken);
        movies.push((codec, variable, taken.then_some(constant)));
    }
    for (codec, variable, constant) in movies {
        // VBR: next to nothing for the still picture, the bits go to the
        // grain.
        assert!(
            mean(&variable, true) >= 8 * mean(&variable, false),
            "{codec:?} VBR: {variable:?}"
        );
        let Some(constant) = constant else {
            eprintln!("SKIP: this {codec:?} encoder has no constant bit rate");
            continue;
        };
        let all = constant.iter().sum::<u64>() / u64::from(SECONDS);
        if cfg!(target_vendor = "apple") {
            // Apple's encoders fill the still picture up to the rate, from
            // the start, and what a cut to the grain takes above the rate
            // they take back in the seconds after it: the movie as a whole
            // has the rate.
            assert!(
                constant[0] + constant[1] >= target,
                "{codec:?} CBR, still picture: {constant:?}"
            );
            assert!(
                all * 10 >= target * 7 && all * 10 <= target * 13,
                "{codec:?} CBR: {constant:?}"
            );
        } else {
            // Media Foundation's leave the still picture small.
            let grain = mean(&constant, true);
            assert!(
                grain * 2 >= target && all * 10 <= target * 13,
                "{codec:?} CBR: {constant:?}"
            );
        }
    }
}

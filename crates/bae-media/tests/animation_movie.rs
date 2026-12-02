//! Animation movies (AE's Lossless output modules) read back: every sound
//! frame with the normal audio source, the pictures through footage import
//! (BAE's own Animation decoder on every system), and on macOS AVFoundation's
//! view of the video track (size, frame count, rate, alpha; macOS has no
//! Animation decoder).
use bae_media::audio::time_to_sample;
use bae_media::export::AudioEncodeSettings;
use bae_media::{
    AlphaMode, AudioBuffer, AudioSource, CpuFrame, EncodeSettings, FileAudio, FrameRate,
    FrameRequest, MediaEncoders, MediaFormats, MediaKind, OpenOptions, PixelFormat, VideoCodec,
};

const W: u32 = 160;
const H: u32 = 96;

/// Frame `f`: red rising with `f`, left half opaque, right half transparent.
fn frame(f: u8, settings: &EncodeSettings) -> CpuFrame {
    let mut data = Vec::with_capacity((W * H * 4) as usize);
    for _ in 0..H {
        for x in 0..W {
            let alpha = if x < W / 2 { 255 } else { 0 };
            data.extend_from_slice(&[f * 8, 64, 200, alpha]);
        }
    }
    CpuFrame {
        width: W,
        height: H,
        format: PixelFormat::Rgba8,
        data,
        pixel_aspect: settings.pixel_aspect,
        alpha: AlphaMode::Straight,
        color: settings.color.clone(),
    }
}

/// Writes 30 frames at 29.97 fps with sound; returns the sound frames.
fn write(path: &std::path::Path, alpha: AlphaMode) -> usize {
    let rate = FrameRate::FPS_29_97;
    let mut settings =
        EncodeSettings::new(path, VideoCodec::Animation, W, H, rate).with_alpha(alpha);
    settings.audio = Some(AudioEncodeSettings {
        codec: "pcm_s24le".into(),
        ..AudioEncodeSettings::aac_stereo()
    });
    let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
    let mut sound = 0;
    for f in 0..30 {
        let start = time_to_sample(rate.frame_to_time(f), 48_000);
        let end = time_to_sample(rate.frame_to_time(f + 1), 48_000);
        let samples: Vec<f32> = (start..end)
            .flat_map(|s| {
                let tone = (std::f32::consts::TAU * 440.0 * s as f32 / 48_000.0).sin();
                [0.5 * tone, 0.1 * tone]
            })
            .collect();
        sound += samples.len() / 2;
        writer
            .push_audio(&AudioBuffer {
                sample_rate: 48_000,
                channels: 2,
                samples,
            })
            .unwrap();
        writer.push_frame(&frame(f as u8, &settings)).unwrap();
    }
    let output = writer.finish().unwrap();
    assert_eq!(output.frames, 30);
    assert_eq!(output.files, [path.to_owned()]);
    sound
}

#[test]
fn animation_movies_need_a_mov_and_pcm_sound() {
    let rate = FrameRate::FPS_24;
    let mut settings = EncodeSettings::new("a.mp4", VideoCodec::Animation, W, H, rate);
    assert!(settings.validate().is_err());
    settings.path = "a.mov".into();
    assert!(settings.validate().is_ok());
    settings.audio = Some(AudioEncodeSettings::aac_stereo());
    assert!(settings.validate().is_err());
    settings.audio.as_mut().unwrap().codec = "pcm_s24le".into();
    assert!(settings.validate().is_ok());
    // Odd sizes are fine (no chroma subsampling).
    settings.width = 33;
    assert!(settings.validate().is_ok());
}

#[test]
fn animation_movie_reads_back_with_its_track_and_sound() {
    let dir = tempfile::tempdir().unwrap();
    for alpha in [AlphaMode::Straight, AlphaMode::Opaque] {
        let path = dir.path().join(format!("lossless-{alpha:?}.mov"));
        let sound = write(&path, alpha);
        let mut audio = FileAudio::open(&path).unwrap();
        let pcm = audio.read(0, 60_000).unwrap();
        assert_eq!((pcm.sample_rate, pcm.channels), (48_000, 2));
        assert_eq!(pcm.frames(), sound, "every sound frame");
        let mut energy = [0f64; 2];
        for pair in pcm.samples[8000..32000].as_chunks::<2>().0 {
            for (sum, &sample) in energy.iter_mut().zip(pair) {
                *sum += f64::from(sample).powi(2);
            }
        }
        assert!(
            energy[0] > 100.0 && (20.0..30.0).contains(&(energy[0] / energy[1])),
            "{energy:?}"
        );
        // Imported like any footage: BAE's Animation decoder takes the file.
        let mut source = MediaFormats::builtin()
            .open(&path, &OpenOptions::default())
            .unwrap();
        let info = source.info().clone();
        assert_eq!(
            (info.format.as_str(), info.kind),
            ("quicktime-animation", MediaKind::Movie)
        );
        assert_eq!(info.audio.len(), 1, "the sound is found too");
        let video = info.video.clone().unwrap();
        assert_eq!((video.width, video.height), (W, H));
        assert_eq!(video.frame_count, Some(30));
        assert_eq!(video.frame_rate, Some(FrameRate::FPS_29_97));
        assert_eq!(video.alpha.has_alpha(), alpha.has_alpha(), "{alpha:?}");
        // Any frame on demand: the last, back to an early one, then the next.
        let at = |x: u32| ((H / 2 * W + x) * 4) as usize;
        for f in [29u8, 3, 4] {
            let frame = source.decode_cpu(&FrameRequest::new(i64::from(f))).unwrap();
            assert_eq!((frame.width, frame.height), (W, H));
            assert_eq!(frame.data[at(10)..at(10) + 4], [f * 8, 64, 200, 255]);
            let clear = frame.data[at(W - 10) + 3];
            assert_eq!(clear, if alpha.has_alpha() { 0 } else { 255 }, "{alpha:?}");
        }
        assert!(source.decode_cpu(&FrameRequest::new(30)).is_err());
        assert_eq!(source.sync_frames().map(|s| s.len()), Some(30));
        #[cfg(target_os = "macos")]
        {
            use bae_media::MediaSource;
            let source = bae_media::apple::AvSource::open(&path).unwrap();
            let system = source.info().video.clone().unwrap();
            assert_eq!(
                (
                    system.width,
                    system.height,
                    system.frame_count,
                    system.frame_rate
                ),
                (
                    video.width,
                    video.height,
                    video.frame_count,
                    video.frame_rate
                )
            );
            assert_eq!(system.alpha.has_alpha(), alpha.has_alpha(), "{alpha:?}");
        }
    }
}

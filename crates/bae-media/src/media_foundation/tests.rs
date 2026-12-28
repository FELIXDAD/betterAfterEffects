use super::*;
use crate::trim::{TrimMode, TrimRequest, Trimmer, gop_start, next_gop_start};
use crate::{
    EncodeSettings, MediaEncoders, MediaFormats, MediaGpu, OpenOptions, PixelFormat, Time,
    TimeRange, VideoCodec,
};
use std::time::Instant;

fn hardware() -> bool {
    match Platform::new() {
        Ok(_) => {}
        Err(MediaError::Unsupported(reason)) => {
            eprintln!("SKIP: {reason}");
            return false;
        }
        Err(e) => panic!("{e}"),
    }
    use windows::Win32::Graphics::Direct3D11::ID3D11VideoDevice;
    let video = platform::video_device().and_then(|device| device.cast::<ID3D11VideoDevice>());
    match video {
        // SAFETY: query the profiles on this live D3D11 device.
        Ok(device) if unsafe { device.GetVideoDecoderProfileCount() } > 0 => true,
        Ok(_) => {
            eprintln!("SKIP: D3D11 adapter has no DXVA decode profiles");
            false
        }
        Err(e) => {
            eprintln!("SKIP: no hardware D3D11 video device ({e})");
            false
        }
    }
}

#[test]
fn software_reader_preserves_colors_when_seeking_h264_and_hevc() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    match Platform::new() {
        Ok(_) => {}
        Err(MediaError::Unsupported(_)) => return,
        Err(e) => panic!("{e}"),
    }
    for codec in ["h264", "hevc", "hevc10"] {
        let path = dir.join(format!("{codec}-192x128.mp4"));
        let mut source = match Source::open_with_hardware(&path, false) {
            Err(MediaError::HevcDecoderUnavailable) if codec != "h264" => continue,
            result => result.unwrap(),
        };
        for index in [0, 21, 4] {
            let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
            assert_picture(&frame, index);
            let [r, g, b, _] = frame.pixel_f32(110, 60);
            assert!(
                r > 0.85 && g < 0.15 && b < 0.15,
                "{codec} frame {index}: {r} {g} {b}"
            );
        }
    }
}

#[test]
fn hevc_seeks_return_leading_pictures_and_the_end_of_the_last_gop() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    if let Err(MediaError::Unsupported(_)) = Platform::new() {
        return;
    }
    for use_dxva in [false, true] {
        if use_dxva && !hardware() {
            continue;
        }
        for (codec, bits) in [("hevc", 8), ("hevc10", 10)] {
            let path = dir.join(format!("{codec}-open-gop.mp4"));
            let mut source = match Source::open_with_hardware(&path, use_dxva) {
                Err(MediaError::HevcDecoderUnavailable) => continue,
                result => result.unwrap(),
            };
            assert_eq!(source.info.video.as_ref().unwrap().bit_depth, bits);
            for index in [0, 29, 19, 18, 19, 20, 28, 27, 10, 9] {
                let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
                let gray = frame.pixel_f32(0, 0)[0] * 255.0;
                let expected = (24 + 7 * index) as f32;
                assert!(
                    (gray - expected).abs() < 3.0,
                    "{codec} frame {index}, hardware={use_dxva}: {gray}"
                );
            }
        }
    }
}

#[test]
fn ntsc_timestamps_round_trip() {
    for n in [0, 1, 2, 17, 30_000, 500_000] {
        assert_eq!(
            frame_index(timestamp(n, FrameRate::FPS_29_97), FrameRate::FPS_29_97),
            n
        );
    }
    assert_eq!(timestamp(30_000, FrameRate::FPS_29_97), 10_010_000_000);
}

fn assert_picture(frame: &CpuFrame, index: i64) {
    let top = (24 + index * 41 % 208) as f32;
    for (y, expected) in [(0, top), (frame.height - 1, 255.0 - top)] {
        let px = frame.pixel_f32(0, y);
        for channel in &px[..3] {
            assert!(
                (channel * 255.0 - expected).abs() < 6.0,
                "frame {index}, y={y}: {px:?} expected {expected}"
            );
        }
    }
}

#[test]
fn failed_preroll_copy_keeps_the_current_and_next_picture() {
    if !hardware() {
        return;
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
    let Some(_ctx) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut source = Source::open_with_hardware(&path, true).unwrap();
    let first = source.sample(0).unwrap();
    if texture(&first, source.layout).unwrap().is_none()
        || crate::memory::gpu_memory().is_none()
        || crate::memory::under_pressure()
    {
        eprintln!("SKIP: requires a DXVA texture and available GPU memory");
        return;
    }
    drop(first);
    // Make the optional copy reject the NV12 surface, without changing the
    // reader's media type. Neither the seek nor a subsequent read should fail.
    let layout = source.layout;
    source.layout.bits = 10;
    source.read_picture(9, true).unwrap();
    assert!(source.preroll.is_none());
    source.layout = layout;
    for index in [9, 10, 3] {
        assert_picture(
            &source.decode_cpu(&FrameRequest::new(index)).unwrap(),
            index,
        );
    }
}

#[test]
fn forward_scrub_keeps_the_warm_reader() {
    if !hardware() {
        return;
    }
    let Some(ctx) = bae_gpu::testing::shared_context() else {
        return;
    };
    let gpu = MediaGpu::new(ctx);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
    let library = crate::MediaLibrary::new(
        MediaFormats::builtin(),
        std::sync::Arc::new(crate::FrameCache::new(1 << 20)),
    );
    let options = OpenOptions::default();
    let info = library.info(&path, &options).unwrap();
    let rate = info.video.unwrap().frame_rate.unwrap();
    for index in [0, 47] {
        let frame = library
            .frame_at(
                &path,
                &options,
                &FrameRequest::new(index),
                rate.frame_to_time(index),
                &gpu,
            )
            .unwrap();
        assert_picture(&gpu.read_back(&frame).unwrap(), index);
        assert_eq!(library.decoder_count(&path, &options), 1);
    }
}

#[test]
fn dxva_preroll_rewinds_without_moving_the_playhead() {
    if !hardware() {
        return;
    }
    let Some(ctx) = bae_gpu::testing::shared_context() else {
        return;
    };
    let gpu = MediaGpu::new(ctx);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
    let mut source = Source::open_with_hardware(&path, true).unwrap();
    let first = source.decode_gpu(&FrameRequest::new(9), &gpu).unwrap();
    assert_picture(&gpu.read_back(&first).unwrap(), 9);
    if source.shared_picture.is_none()
        || crate::memory::gpu_memory().is_none()
        || crate::memory::under_pressure()
    {
        eprintln!("SKIP: requires DXVA sharing and available GPU memory");
        return;
    }
    let layout = source.layout;
    let pictures = source.preroll.as_mut().unwrap();
    // Adjacent pictures share storage but address different array slices.
    let (one, a) = pictures.get(1, layout).unwrap();
    let (two, b) = pictures.get(2, layout).unwrap();
    assert_eq!(one, two);
    assert_ne!(a, b);
    assert!(pictures.get(9, layout).is_some());
    let before = timing::thread_events();
    // Re-use the ring several times, including a different delivery, then
    // request the original picture again and resume the physical reader.
    let mut next = 10;
    for index in [8, 7, 6, 5, 4, 3, 8, 9, 10, 9] {
        let mut request = FrameRequest::new(index);
        if index == 7 {
            request.downscale = 2;
        }
        let frame = source.decode_gpu(&request, &gpu).unwrap();
        let pixels = gpu.read_back(&frame).unwrap();
        assert_eq!(pixels.width, 192 / u32::from(request.downscale));
        assert_picture(&pixels, index);
        if index == 10 {
            next = 11;
        }
        assert_eq!(source.next, Some(next));
    }
    let after = timing::thread_events();
    assert_eq!((after.seeks, after.passed), (before.seeks, before.passed));
}

#[test]
fn seek_across_gops_and_resume_playback() {
    if !hardware() {
        return;
    }
    for codec in ["h264", "hevc", "hevc10"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/{codec}-192x128.mp4"));
        let mut source = match MediaFormats::builtin().open(&path, &OpenOptions::default()) {
            Err(reason @ MediaError::HevcDecoderUnavailable) => {
                eprintln!("SKIP HEVC: {reason}");
                continue;
            }
            result => result.unwrap(),
        };
        let video = source.info().video.as_ref().unwrap();
        assert_eq!(video.frame_count, Some(48));
        if codec == "h264" {
            let audio = &source.info().audio[0];
            assert_eq!(
                (audio.codec.as_str(), audio.channels, audio.sample_rate),
                ("aac", 1, 48_000)
            );
            assert_eq!(audio.frame_count, Some(144_000));
        }
        assert_eq!(video.frame_rate, Some(FrameRate::FPS_29_97));
        for index in [0, 1, 2, 30, 9, 10, 47, 12, 12, 0] {
            let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
            assert_picture(&frame, index);
            let [r, g, b, _] = frame.pixel_f32(110, 60);
            assert!(r > 0.85 && g < 0.15 && b < 0.15, "{codec}: {r} {g} {b}");
        }
        if let Some(ctx) = bae_gpu::testing::shared_context() {
            let gpu = MediaGpu::new(ctx);
            let texture = source.decode_gpu(&FrameRequest::new(21), &gpu).unwrap();
            assert_picture(&gpu.read_back(&texture).unwrap(), 21);
        }
    }
}

#[test]
fn encode_then_reopen_mp4_and_quicktime() {
    if !hardware() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for codec in [VideoCodec::H264, VideoCodec::Hevc] {
        if !encoder_available(codec) {
            eprintln!("SKIP: no {codec:?} encoder");
            continue;
        }
        for (ext, audio) in [
            ("mp4", None),
            ("mov", None),
            ("mov", Some("aac")),
            ("MOV", Some("pcm_s24le")),
        ] {
            let path = dir.path().join(format!("视频 {codec:?}.{ext}"));
            let mut settings = EncodeSettings::new(&path, codec, 320, 240, FrameRate::FPS_29_97);
            settings.audio = audio.map(|codec| crate::export::AudioEncodeSettings {
                codec: codec.into(),
                ..crate::export::AudioEncodeSettings::aac_stereo()
            });
            let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
            for index in 0..24 {
                if audio.is_some() {
                    writer
                        .push_audio(&crate::AudioBuffer {
                            sample_rate: 48000,
                            channels: 2,
                            samples: vec![0.25; 3200],
                        })
                        .unwrap();
                }
                let top = (24 + index * 41 % 208) as u8;
                let half = 320 * 120;
                let mut data = [top, top, top, 255].repeat(half);
                data.extend([255 - top, 255 - top, 255 - top, 255].repeat(half));
                writer
                    .push_frame(&CpuFrame {
                        width: 320,
                        height: 240,
                        format: PixelFormat::Bgra8,
                        data,
                        alpha: AlphaMode::Opaque,
                        color: ColorInfo::srgb(),
                        pixel_aspect: PixelAspect::SQUARE,
                    })
                    .unwrap();
            }
            writer.end_audio().unwrap();
            let output = writer.finish().unwrap();
            assert_eq!(output.frames, 24);
            assert_eq!(output.files, std::slice::from_ref(&path));
            assert_eq!(output.stats.bytes, std::fs::metadata(&path).unwrap().len());
            if ext != "mp4" {
                let movie = std::fs::read(&path).unwrap();
                assert_eq!(&movie[8..12], b"qt  ");
                let moov = crate::mp4::find(&movie, b"moov").unwrap();
                let tracks: Vec<_> = crate::mp4::children(moov)
                    .filter(|(k, _)| k == b"trak")
                    .collect();
                assert_eq!(tracks.len(), 1 + usize::from(audio.is_some()));
                if let Some(sound) = audio {
                    let stsd =
                        crate::mp4::find_path(tracks[1].1, &[b"mdia", b"minf", b"stbl", b"stsd"])
                            .unwrap();
                    assert_eq!(
                        &stsd[12..16],
                        if sound == "aac" { b"mp4a" } else { b"lpcm" }
                    );
                }
            }
            let mut reader = match Source::open(&path) {
                Err(reason @ MediaError::HevcDecoderUnavailable) => {
                    eprintln!("SKIP HEVC readback: {reason}");
                    continue;
                }
                result => result.unwrap(),
            };
            assert_eq!(reader.info.video.as_ref().unwrap().frame_count, Some(24));
            let video = reader.info.video.as_ref().unwrap();
            assert_eq!((video.width, video.height), (320, 240));
            assert_eq!(video.color.primaries, settings.color.primaries);
            assert_eq!(video.color.transfer, settings.color.transfer);
            assert_eq!(video.color.matrix, settings.color.matrix);
            for index in [0, 22, 2, 3] {
                assert_picture(
                    &reader.decode_cpu(&FrameRequest::new(index)).unwrap(),
                    index,
                );
            }
        }
    }
}

#[test]
fn cancelling_quicktime_leaves_the_destination_untouched() {
    if !media_foundation() || !encoder_available(VideoCodec::H264) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.mov");
    std::fs::write(&path, b"original").unwrap();
    let settings = EncodeSettings::new(&path, VideoCodec::H264, 320, 240, FrameRate::FPS_30);
    MediaEncoders::builtin().create(&settings).unwrap().abort();
    assert_eq!(std::fs::read(&path).unwrap(), b"original");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

fn media_foundation() -> bool {
    match Platform::new() {
        Ok(_) => true,
        Err(MediaError::Unsupported(reason)) => {
            eprintln!("SKIP: {reason}");
            false
        }
        Err(e) => panic!("{e}"),
    }
}

fn trim_request(source: &Path, output: &Path, rate: FrameRate, mode: TrimMode) -> TrimRequest {
    TrimRequest {
        source: source.to_owned(),
        output: output.to_owned(),
        range: TimeRange::new(rate.frame_to_time(13), rate.frame_to_time(27)),
        handles: Time::from_flicks(0),
        mode,
        reencode_codec: None,
    }
}

/// Output frame `i` of a trimmed clip shows source frame `first + i`.
fn check_clip(path: &Path, first: i64, count: u64) {
    let mut clip = Source::open_with_hardware(path, false).unwrap();
    let video = clip.info.video.as_ref().unwrap();
    assert_eq!(video.frame_count, Some(count), "{}", path.display());
    for i in [0, 1, count as i64 / 2, count as i64 - 1] {
        let frame = clip.decode_cpu(&FrameRequest::new(i)).unwrap();
        assert_picture(&frame, first + i);
    }
}

#[test]
fn trim_encoded_movie_on_gops_or_exactly() {
    if !media_foundation() || !encoder_available(VideoCodec::H264) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("src.mp4");
    let rate = FrameRate::FPS_25;
    let mut settings = EncodeSettings::new(&source, VideoCodec::H264, 320, 240, rate);
    settings.keyframe_interval = Some(10);
    let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
    for index in 0..40 {
        let top = (24 + index * 41 % 208) as u8;
        let half = 320 * 120;
        let mut data = [top, top, top, 255].repeat(half);
        data.extend([255 - top, 255 - top, 255 - top, 255].repeat(half));
        writer
            .push_frame(&CpuFrame {
                width: 320,
                height: 240,
                format: PixelFormat::Bgra8,
                data,
                alpha: AlphaMode::Opaque,
                color: ColorInfo::srgb(),
                pixel_aspect: PixelAspect::SQUARE,
            })
            .unwrap();
    }
    writer.finish().unwrap();
    let original = std::fs::read(&source).unwrap();
    let sync = Source::open_with_hardware(&source, false)
        .unwrap()
        .sync_frames()
        .unwrap();
    assert_eq!(sync[0], 0);
    assert!(
        sync.len() >= 4 && sync.windows(2).all(|w| w[1] > w[0] && w[1] - w[0] <= 10),
        "{sync:?}"
    );

    let clip = dir.path().join("clip.mp4");
    let result = MfTrimmer
        .trim(&trim_request(&source, &clip, rate, TrimMode::Passthrough))
        .unwrap();
    let first = gop_start(&sync, 13).unwrap();
    let end = next_gop_start(&sync, 26).unwrap_or(40);
    assert!(result.passthrough);
    assert_eq!(
        (result.first_frame, result.frame_count),
        (first, (end - first) as u64)
    );
    assert_eq!(
        result.source_range,
        TimeRange::new(rate.frame_to_time(first), rate.frame_to_time(end))
    );
    check_clip(&clip, first, (end - first) as u64);
    let clip_sync = Source::open_with_hardware(&clip, false)
        .unwrap()
        .sync_frames()
        .unwrap();
    let expected: Vec<i64> = sync
        .iter()
        .filter(|&&k| k >= first && k < end)
        .map(|k| k - first)
        .collect();
    assert_eq!(clip_sync, expected);

    // Exact frames, into a new folder, over an existing file.
    let exact = dir.path().join("exact/clip.mov");
    std::fs::create_dir_all(exact.parent().unwrap()).unwrap();
    std::fs::write(&exact, b"old").unwrap();
    let result = MfTrimmer
        .trim(&trim_request(&source, &exact, rate, TrimMode::Reencode))
        .unwrap();
    assert!(!result.passthrough);
    assert_eq!((result.first_frame, result.frame_count), (13, 14));
    check_clip(&exact, 13, 14);

    // The source is never written, not even when named as the output.
    assert!(
        MfTrimmer
            .trim(&trim_request(&source, &source, rate, TrimMode::Reencode))
            .is_err()
    );
    assert_eq!(std::fs::read(&source).unwrap(), original);
}

#[test]
fn trim_b_frames_and_audio_by_passthrough() {
    if !media_foundation() {
        return;
    }
    // Two B-frames, GOP 12, AAC, picture starting 0.5 s into the movie.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
    let original = std::fs::read(&fixture).unwrap();
    let mut source = Source::open_with_hardware(&fixture, false).unwrap();
    assert_eq!(source.sync_frames(), Some(vec![0, 12, 24, 36]));
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("clip.mov");
    let rate = FrameRate::FPS_29_97;
    let result = MfTrimmer
        .trim(&trim_request(
            &fixture,
            &clip,
            rate,
            TrimMode::PreferPassthrough,
        ))
        .unwrap();
    assert!(result.passthrough);
    assert_eq!((result.first_frame, result.frame_count), (12, 24));
    check_clip(&clip, 12, 24);
    let mut copy = Source::open_with_hardware(&clip, false).unwrap();
    assert_eq!(copy.info.audio[0].codec, "aac");
    assert_eq!(copy.sync_frames(), Some(vec![0, 12]));
    assert_eq!(std::fs::read(&fixture).unwrap(), original);
}

#[test]
fn h264_422_10_checks_chroma_and_both_bit_depths() {
    // High 4:2:2, SPS id 0, chroma format 2, depth minus eight 2 and 2.
    let mut sps = [0, 0, 0, 1, 0x67, 122, 0, 51, 0xb6, 0xc0];
    assert!(h264_422_10_sps(&sps));
    assert!(!h264_422_10_sps(&sps[..9]));
    sps[9] = 0x00;
    assert!(!h264_422_10_sps(&sps));
    sps[8] = 0xbc; // 4:2:2, 8-bit
    assert!(!h264_422_10_sps(&sps));
    sps[8] = 0xa6; // 4:2:0, 10-bit
    sps[9] = 0xc0;
    assert!(!h264_422_10_sps(&sps));
}

#[test]
fn h264_422_10_uses_the_component_or_reports_the_missing_decoder_at_open() {
    if let Err(MediaError::Unsupported(_)) = Platform::new() {
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let path = dir.join("h264-422-10.mp4");
    let library = crate::MediaLibrary::new(
        MediaFormats::builtin(),
        std::sync::Arc::new(crate::FrameCache::new(1 << 20)),
    );
    let options = OpenOptions::default();
    if crate::component::installed() {
        let info = library.info(&path, &options).unwrap();
        assert_eq!(info.format, "ffmpeg");
        let mut direct = MediaFormats::builtin().open(&path, &options).unwrap();
        let frame = direct.decode_cpu(&crate::FrameRequest::new(0)).unwrap();
        assert_eq!(frame.format, crate::PixelFormat::Rgba16);
        assert!(frame.data.iter().any(|&v| v != 0));
        return;
    }
    let error = library.info(&path, &options).unwrap_err();
    assert!(
        matches!(error, MediaError::UnsupportedH264422TenBit),
        "{error}"
    );
    assert_eq!(library.open_error(&path, None), Some(error.to_string()));
    let direct = MediaFormats::builtin().open(&path, &options).err().unwrap();
    assert_eq!(direct.to_string(), error.to_string());
    library
        .info(&dir.join("h264-192x128.mp4"), &options)
        .unwrap();
}

#[test]
fn unavailable_hevc_has_a_distinct_import_error() {
    let missing = windows::core::Error::from_hresult(MF_E_TOPO_CODEC_NOT_FOUND);
    assert!(matches!(
        decode_error(true, missing.clone()),
        MediaError::HevcDecoderUnavailable
    ));
    assert!(matches!(
        decode_error(false, missing),
        MediaError::Platform { .. }
    ));
}

#[test]
#[ignore = "set BAE_MF_BENCH to a 48-frame MP4 made by tests/fixtures/generate_mf.py"]
fn benchmark_upload() {
    let path = std::env::var_os("BAE_MF_BENCH").unwrap();
    let mut source = Source::open(Path::new(&path)).unwrap();
    let ctx = bae_gpu::testing::shared_context().unwrap();
    let gpu = MediaGpu::new(ctx.clone());
    eprintln!(
        "{} / {:?}",
        ctx.adapter_info().name,
        ctx.adapter_info().backend
    );
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    let request = FrameRequest::new(0);
    gpu.upload(&frame, &request).unwrap();
    ctx.wait_idle().unwrap();
    let start = Instant::now();
    for _ in 1..48 {
        gpu.upload(&frame, &request).unwrap();
        ctx.wait_idle().unwrap();
    }
    eprintln!(
        "upload: {:.2} ms/frame",
        start.elapsed().as_secs_f64() * 1000.0 / 47.0
    );
    for mode in ["sequential", "seek"] {
        source.decode_gpu(&FrameRequest::new(0), &gpu).unwrap();
        ctx.wait_idle().unwrap();
        let start = Instant::now();
        for n in 1..48 {
            let index = if mode == "seek" { n * 17 % 48 } else { n };
            source.decode_gpu(&FrameRequest::new(index), &gpu).unwrap();
            ctx.wait_idle().unwrap();
        }
        eprintln!(
            "{mode}: {:.2} ms/frame",
            start.elapsed().as_secs_f64() * 1000.0 / 47.0
        );
    }
}

/// A fixture by every way Windows has of naming it, the plain one first; those that
/// this computer does not have are left out.
fn by_every_name(fixture: &str) -> Vec<std::path::PathBuf> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let local = fixtures.join(fixture);
    let local = local.to_str().unwrap().replace('/', "\\");
    let (drive, rest) = local.split_once(':').unwrap();
    // The share Windows makes of every drive, for administrators.
    let share = format!(r"localhost\{drive}${rest}");
    let names = [
        local.clone(),
        format!(r"\\?\{local}"),
        format!(r"\\{share}"),
        format!("//{}", share.replace('\\', "/")),
        format!(r"\\?\UNC\{share}"),
    ];
    let there = |path: &std::path::PathBuf| {
        let error = std::fs::File::open(path).err();
        if let Some(error) = &error {
            eprintln!("SKIP: {}: {error}", path.display());
        }
        error.is_none()
    };
    let found: Vec<_> = names.into_iter().map(Into::into).filter(there).collect();
    assert!(found.len() >= 2, "{found:?}");
    found
}

/// The same movie by each of its names: on a share it was colour bars, and BAE asked for
/// the decoder component.
#[test]
fn movies_open_on_shares_and_by_long_paths() {
    if let Err(MediaError::Unsupported(_)) = Platform::new() {
        return;
    }
    for path in by_every_name("h264-192x128.mp4") {
        let mut source = Source::open_with_hardware(&path, false)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for index in [21, 4] {
            let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
            assert_picture(&frame, index);
        }
    }
}

/// So does the sound that Media Foundation reads: the same by each of its names, also
/// that of a stream, which nothing but its content says what it is.
#[test]
fn sound_opens_on_shares_and_by_long_paths() {
    use crate::AudioSource as _;
    if let Err(MediaError::Unsupported(_)) = Platform::new() {
        return;
    }
    for name in ["sound/he-aac-said.m4a", "sound/he-aac.aac"] {
        let heard: Vec<_> = by_every_name(name)
            .iter()
            .map(|path| {
                let sound = sound::Decoder::open(path, None);
                assert!(sound.is_ok(), "{}: {:?}", path.display(), sound.err());
                let mut sound = crate::FileAudio::open(path).unwrap();
                assert_eq!(sound.info().sample_rate, 44_100);
                sound.read(0, 100_000).unwrap().samples
            })
            .collect();
        assert!(heard[0].len() > 120_000, "{name}: {}", heard[0].len());
        assert!(heard.iter().all(|h| *h == heard[0]), "{name}");
    }
}

/// A file that is not found is not a file in need of another decoder.
#[test]
fn a_file_that_is_not_there_is_said_to_be_missing() {
    let Ok(platform) = Platform::new() else {
        return;
    };
    let attrs = platform.attributes().unwrap();
    for path in [r"C:\nowhere\none.mp4", r"\\?\C:\nowhere\none.mp4"] {
        let error = platform.open_reader(Path::new(path), &attrs).err();
        let found = |e: &MediaError| matches!(e, MediaError::Io { .. });
        assert!(error.as_ref().is_some_and(found), "{path}: {error:?}");
    }
}

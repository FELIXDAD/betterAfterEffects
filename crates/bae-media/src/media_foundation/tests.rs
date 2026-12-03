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
fn encode_then_reopen_mp4() {
    if !hardware() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for codec in [VideoCodec::H264, VideoCodec::Hevc] {
        if !encoder_available(codec) {
            eprintln!("SKIP: no {codec:?} encoder");
            continue;
        }
        let path = dir.path().join(format!("{codec:?}.mp4"));
        let settings = EncodeSettings::new(&path, codec, 320, 240, FrameRate::FPS_29_97);
        let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
        for index in 0..24 {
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
        assert_eq!(writer.finish().unwrap().frames, 24);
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
    assert!(media_foundation() && encoder_available(VideoCodec::H264));
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("src.mp4");
    let rate = FrameRate::FPS_25;
    let (width, height) = if std::env::var_os("BAE_PROBE_PADDED").is_some() {
        (322, 242)
    } else {
        (320, 240)
    };
    if let Some(external) = std::env::var_os("BAE_TEST_EXTERNAL_SOURCE") {
        let root = std::env::var_os("GITHUB_WORKSPACE").unwrap();
        std::fs::copy(Path::new(&root).join(external), &source).unwrap();
    } else {
        let mut settings = EncodeSettings::new(&source, VideoCodec::H264, width, height, rate);
        settings.keyframe_interval = Some(10);
        let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
        for index in 0..40 {
            let top = (24 + index * 41 % 208) as u8;
            let half = (width * height / 2) as usize;
            let mut data = [top, top, top, 255].repeat(half);
            data.extend([255 - top, 255 - top, 255 - top, 255].repeat(half));
            writer
                .push_frame(&CpuFrame {
                    width,
                    height,
                    format: PixelFormat::Bgra8,
                    data,
                    alpha: AlphaMode::Opaque,
                    color: ColorInfo::srgb(),
                    pixel_aspect: PixelAspect::SQUARE,
                })
                .unwrap();
        }
        writer.finish().unwrap();
    }
    eprintln!("PROBE initial source frame 10 {:?}", raw(&source, 10));
    eprintln!("PROBE initial source frame 13 {:?}", raw(&source, 13));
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

    fn read(path: &Path, count: i64) -> Vec<CpuFrame> {
        let mut source = Source::open_with_hardware(path, false).unwrap();
        eprintln!(
            "PROBE {:?}: {:?}",
            path.file_name().unwrap(),
            source.info.video.as_ref().unwrap().color
        );
        (0..count)
            .map(|i| source.decode_cpu(&FrameRequest::new(i)).unwrap())
            .collect()
    }
    fn probes(frame: &CpuFrame) -> [[u8; 4]; 4] {
        [(0, 0), (0, frame.height - 1), (100, 60), (100, 180)]
            .map(|(x, y)| frame.pixel_f32(x, y).map(|v| (255.0 * v).round() as u8))
    }
    fn raw(path: &Path, index: i64) -> [[u8; 3]; 4] {
        let mut src = Source::open_with_hardware(path, false).unwrap();
        let sample = src.sample(index).unwrap();
        let pixels = src.pixels(&sample).unwrap();
        let ly = src.layout;
        assert_eq!(ly.bits, 8);
        let video = src.info.video.as_ref().unwrap();
        eprintln!(
            "PROBE display={}x{} coded={}x{}",
            video.width, video.height, ly.width, ly.height
        );
        [
            (0, 0),
            (0, video.height as usize - 1),
            (100, 60),
            (100, 180),
        ]
        .map(|(x, y): (usize, usize)| {
            let uv = ly.luma_len() + (y / 2 * ly.chroma_size().0 as usize + x / 2) * 2;
            [
                pixels[y * ly.width as usize + x],
                pixels[uv],
                pixels[uv + 1],
            ]
        })
    }
    let input_frames = read(&source, 40);
    let passthrough_frames = read(&clip, (end - first) as i64);
    assert!(
        passthrough_frames
            .iter()
            .enumerate()
            .all(|(i, f)| f.data == input_frames[first as usize + i].data)
    );
    eprintln!("PROBE passthrough frames {first}..{end} identical to decoded source");

    // Exact frames, into a new folder, over an existing file.
    let exact = dir.path().join("exact/clip.mov");
    std::fs::create_dir_all(exact.parent().unwrap()).unwrap();
    std::fs::write(&exact, b"old").unwrap();
    let result = MfTrimmer
        .trim(&trim_request(&source, &exact, rate, TrimMode::Reencode))
        .unwrap();
    assert!(!result.passthrough);
    assert_eq!((result.first_frame, result.frame_count), (13, 14));
    eprintln!("PROBE exact initial frame {:?}", raw(&exact, 0));
    if let Some(dest) = std::env::var_os("BAE_TEST_EXTERNAL_OUTPUT") {
        let root = std::env::var_os("GITHUB_WORKSPACE").unwrap();
        std::fs::copy(&exact, Path::new(&root).join(dest)).unwrap();
    }
    let mut previous = None;
    for trial in 0..3 {
        if trial > 0 {
            MfTrimmer
                .trim(&trim_request(&source, &exact, rate, TrimMode::Reencode))
                .unwrap();
        }
        let outputs = read(&exact, 14);
        let mut max_to_input = 0;
        let mut max_to_ideal = 0;
        let mut min_to_neighbor = u8::MAX;
        for (i, output) in outputs.iter().enumerate() {
            let n = 13 + i;
            assert_picture(output, n as i64);
            let input = &input_frames[n];
            let ideal_top = (24 + n * 41 % 208) as u8;
            let ideal_bottom = 255 - ideal_top;
            let worst = input
                .data
                .iter()
                .zip(&output.data)
                .map(|(&a, &b)| a.abs_diff(b))
                .max()
                .unwrap();
            let errors = probes(output)
                .into_iter()
                .zip([ideal_top, ideal_bottom, ideal_top, ideal_bottom])
                .flat_map(|(rgba, ideal)| [rgba[0], rgba[1], rgba[2]].map(|v| v.abs_diff(ideal)))
                .max()
                .unwrap();
            max_to_input = max_to_input.max(worst);
            max_to_ideal = max_to_ideal.max(errors);
            for neighbor in [n - 1, n + 1] {
                min_to_neighbor = min_to_neighbor
                    .min(probes(output)[0][1].abs_diff(probes(&input_frames[neighbor])[0][1]));
            }
            if trial == 0 || i == 0 {
                eprintln!(
                    "PROBE trial={trial} output={i} source={n} ideal={ideal_top}/{ideal_bottom} input={:?} output={:?} max_input_delta={worst}",
                    probes(input),
                    probes(output)
                );
            }
        }
        let same = previous.as_ref().is_none_or(|prev: &Vec<CpuFrame>| {
            prev.iter().zip(&outputs).all(|(a, b)| a.data == b.data)
        });
        eprintln!(
            "PROBE trial={trial} frames=14 same_as_previous={same} max_input_delta={max_to_input} max_ideal_delta={max_to_ideal} min_adjacent_frame_green_delta={min_to_neighbor}"
        );
        eprintln!(
            "PROBE trial={trial} nv12 source13={:?} exact0={:?}",
            raw(&source, 13),
            raw(&exact, 0)
        );
        assert!(same, "different decoded frames on trial {trial}");
        assert!(min_to_neighbor >= 30);
        check_clip(&exact, 13, 14);
        previous = Some(outputs);
    }

    // The source is never written, not even when named as the output.
    assert!(
        MfTrimmer
            .trim(&trim_request(&source, &source, rate, TrimMode::Reencode))
            .is_err()
    );
    assert_eq!(std::fs::read(&source).unwrap(), original);
}

#[test]
fn exact_trim_padded_native_planes() {
    let root = std::path::PathBuf::from(std::env::var_os("GITHUB_WORKSPACE").unwrap());
    let input = root.join("external.mp4");
    let mut reader = Source::open_with_hardware(&input, false).unwrap();
    let frame = reader.decode_cpu(&FrameRequest::new(13)).unwrap();
    let sample = reader.sample(13).unwrap();
    let data = reader.pixels(&sample).unwrap();
    let layout = reader.layout;
    assert_eq!((frame.width, frame.height), (322, 242));
    assert!(layout.width > frame.width && layout.height > frame.height);
    let uv_stride = 2 * layout.chroma_size().0 as usize;
    let uv_at = |row| {
        let offset = layout.luma_len() + row * uv_stride;
        &data[offset..offset + 2]
    };
    eprintln!(
        "PROBE source coded={}x{} visible={}x{} bottom RGB={:?} last visible UV={:?} first padded UV={:?}",
        layout.width,
        layout.height,
        frame.width,
        frame.height,
        frame.pixel_f32(0, frame.height - 1),
        uv_at(120usize),
        uv_at(121usize)
    );
    for trial in 0..3 {
        let output = root.join(format!("result{trial}.mp4"));
        let request = trim_request(&input, &output, FrameRate::FPS_25, TrimMode::Reencode);
        let result = MfTrimmer.trim(&request).unwrap();
        assert!(!result.passthrough);
        assert_eq!((result.first_frame, result.frame_count), (13, 14));
    }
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

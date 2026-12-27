//! Decoding into `Rgba16Float` GPU textures: upload, alpha conversion, readback
//! and the frame cache. Skipped (with a note) on machines without a GPU adapter;
//! `BAE_REQUIRE_GPU=1` turns that into a failure.

mod common;

use bae_media::{
    AlphaMode, FrameCache, FrameRequest, MediaFormats, MediaGpu, OpenOptions, WORKING_FORMAT,
    source_id_for,
};
use common::{assert_close, gpu, write_png, write_png_with};

fn exr_fixture(path: &std::path::Path) {
    use exr::prelude::{Image, SpecificChannels, Vec2, WritableImage as _, f16};
    let channels = SpecificChannels::rgba(|_: Vec2<usize>| {
        (
            f16::from_f32(1.0),
            f16::from_f32(2.0),
            f16::from_f32(4.0),
            f16::from_f32(0.5),
        )
    });
    Image::from_channels((5, 3), channels)
        .write()
        .to_file(path)
        .unwrap();
}

#[test]
fn straight_png_becomes_premultiplied_half_float() {
    let Some(ctx) = gpu() else { return };
    let media = MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    write_png(
        &path,
        2,
        1,
        png::ColorType::Rgba,
        &[255, 0, 0, 128, 0, 255, 255, 255],
    );
    let mut source = MediaFormats::builtin()
        .open(&path, &OpenOptions::default())
        .unwrap();

    let frame = source.decode_gpu(&FrameRequest::new(0), &media).unwrap();
    assert_eq!(frame.texture.format(), WORKING_FORMAT);
    assert_eq!((frame.width(), frame.height()), (2, 1));
    assert_eq!(frame.alpha, AlphaMode::Premultiplied);
    let pixels = media.read_back(&frame).unwrap();
    let a = 128.0 / 255.0;
    assert_close(pixels.pixel_f32(0, 0), [a, 0.0, 0.0, a], 2e-3);
    assert_close(pixels.pixel_f32(1, 0), [0.0, 1.0, 1.0, 1.0], 1e-3);

    // Straight output keeps the color.
    let frame = source
        .decode_gpu(&FrameRequest::new(0).straight(), &media)
        .unwrap();
    assert_eq!(frame.alpha, AlphaMode::Straight);
    let pixels = media.read_back(&frame).unwrap();
    assert_close(pixels.pixel_f32(0, 0), [1.0, 0.0, 0.0, a], 2e-3);

    // "Ignore alpha" makes it opaque.
    let frame = source
        .decode_gpu(
            &FrameRequest {
                alpha_override: Some(AlphaMode::Ignore),
                ..FrameRequest::new(0)
            },
            &media,
        )
        .unwrap();
    assert_eq!(frame.alpha, AlphaMode::Opaque);
    let pixels = media.read_back(&frame).unwrap();
    assert_close(pixels.pixel_f32(0, 0), [1.0, 0.0, 0.0, 1.0], 1e-3);
}

#[test]
fn sixteen_bit_png_keeps_precision() {
    let Some(ctx) = gpu() else { return };
    let media = MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep.png");
    // 0x8000 / 65535 needs more than 8 bits to round-trip.
    write_png_with(
        &path,
        1,
        1,
        png::ColorType::Rgb,
        png::BitDepth::Sixteen,
        &[0x80, 0x00, 0x00, 0x01, 0xFF, 0xFF],
        |_| {},
    );
    let mut source = MediaFormats::builtin()
        .open(&path, &OpenOptions::default())
        .unwrap();
    let frame = source.decode_gpu(&FrameRequest::new(0), &media).unwrap();
    assert_eq!(frame.alpha, AlphaMode::Opaque);
    let pixels = media.read_back(&frame).unwrap();
    assert_close(
        pixels.pixel_f32(0, 0),
        [32768.0 / 65535.0, 1.0 / 65535.0, 1.0, 1.0],
        1e-4,
    );
}

#[test]
fn exr_uploads_without_clamping() {
    let Some(ctx) = gpu() else { return };
    let media = MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hdr.exr");
    exr_fixture(&path);
    let mut source = MediaFormats::builtin()
        .open(&path, &OpenOptions::default())
        .unwrap();

    // Premultiplied → premultiplied: direct upload.
    let frame = source.decode_gpu(&FrameRequest::new(0), &media).unwrap();
    assert_eq!(frame.alpha, AlphaMode::Premultiplied);
    let pixels = media.read_back(&frame).unwrap();
    assert_close(pixels.pixel_f32(4, 2), [1.0, 2.0, 4.0, 0.5], 1e-3);

    // Straight output divides by alpha.
    let frame = source
        .decode_gpu(&FrameRequest::new(0).straight(), &media)
        .unwrap();
    let pixels = media.read_back(&frame).unwrap();
    assert_close(pixels.pixel_f32(0, 0), [2.0, 4.0, 8.0, 0.5], 1e-2);
}

#[test]
fn lazy_exr_channels_are_charged_and_released_once() {
    let Some(ctx) = gpu() else { return };
    let media = MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lazy.exr");
    exr_fixture(&path);
    let mut source = MediaFormats::builtin()
        .open(&path, &OpenOptions::default())
        .unwrap();
    let request = FrameRequest::new(0);
    let key = bae_media::FrameKey::new(source_id_for(&path), &request);
    let frame = source.decode_gpu(&request, &media).unwrap();
    let base = frame.byte_size();
    let cache = FrameCache::new(base * 3);
    cache.insert(key, frame.clone(), true);
    let channels = frame.channels.as_ref().unwrap();
    channels.planes(&[0]).unwrap();
    assert!(frame.byte_size() > base);
    cache.remove_source(key.source);
    assert_eq!(cache.stats().bytes, 0);

    // No lookup or stats call between growing the frame and cutting the budget.
    cache.insert(key, frame.clone(), true);
    let second = FrameCache::new(base * 3);
    second.insert(key, frame.clone(), true);
    channels.planes(&[1]).unwrap();
    assert_eq!(second.stats().bytes, frame.byte_size());
    second.clear();
    cache.set_budget(base);
    assert!(!cache.contains(&key));
    assert_eq!(cache.stats().bytes, 0);

    cache.set_budget(base * 3);
    cache.insert(key, frame.clone(), true);
    cache.needs([(key, base)], None);
    let first = frame.byte_size();
    let other = cache.get(&key).unwrap();
    std::thread::spawn(move || {
        other.channels.unwrap().planes(&[1, 2]).unwrap();
    })
    .join()
    .unwrap();
    let grown = frame.byte_size();
    assert!(grown > first);
    assert_eq!(cache.stats().bytes, grown);
    assert_eq!(cache.stats().needed, grown);
    cache.insert(key, frame.clone(), true);
    assert_eq!(cache.stats().bytes, grown);
    // An old clone must not charge a replacement under the same key.
    let replacement = source.decode_gpu(&request, &media).unwrap();
    second.insert(key, frame.clone(), true);
    second.insert(key, replacement, true);
    cache.set_budget(grown);
    channels.planes(&[3]).unwrap();
    assert!(frame.byte_size() > grown);
    assert_eq!(second.stats().bytes, base);
    assert_eq!(cache.stats().bytes, frame.byte_size());
    cache.needs([], None);
    assert!(!cache.contains(&key));
    assert_eq!(cache.stats().bytes, 0);
    cache.set_budget(frame.byte_size());
    cache.insert(key, frame, true);
    assert!(cache.get(&key).is_some());
    cache.clear();
    assert_eq!(cache.stats().bytes, 0);
}

#[test]
fn frame_cache_serves_repeats() {
    let Some(ctx) = gpu() else { return };
    let media = MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    for i in 1..=3_u8 {
        common::write_solid_png(
            &dir.path().join(format!("c_{i:03}.png")),
            8,
            8,
            [i * 50, 0, 0, 255],
        );
    }
    let first = dir.path().join("c_001.png");
    let mut source = MediaFormats::builtin()
        .open(&first, &OpenOptions::sequence(bae_media::FrameRate::FPS_25))
        .unwrap();
    let id = source_id_for(&first);
    // Budget for exactly two 8×8 half-float frames.
    let cache = FrameCache::new(2 * 8 * 8 * 8);

    // The cached frame, or decoded and cached.
    let mut frame = |index: i64| {
        let request = FrameRequest::new(index);
        let key = bae_media::FrameKey::new(id, &request);
        cache.get(&key).unwrap_or_else(|| {
            let frame = source.decode_gpu(&request, &media).unwrap();
            cache.insert(key, frame.clone(), false);
            frame
        })
    };
    let a = frame(0);
    let again = frame(0);
    assert_eq!(
        a.texture, again.texture,
        "second request is served from the cache"
    );
    frame(1);
    // Touch 0 so that 1 is the least recently used, then add 2.
    frame(0);
    let c = frame(2);
    let stats = cache.stats();
    assert_eq!((stats.frames, stats.hits, stats.misses), (2, 2, 3));
    assert!(cache.contains(&bae_media::FrameKey::new(id, &FrameRequest::new(0))));
    assert!(!cache.contains(&bae_media::FrameKey::new(id, &FrameRequest::new(1))));

    let pixels = media.read_back(&c).unwrap();
    assert_close(pixels.pixel_f32(3, 3), [150.0 / 255.0, 0.0, 0.0, 1.0], 1e-3);

    cache.remove_source(id);
    assert_eq!(cache.stats().frames, 0);
}

/// [`FrameRequest::full_floats`]: files of 32-bit floats keep their numbers, past the
/// 65504 half floats end at and past their 11 bits, whole, as part of a sequence and with
/// alpha taken in; others come as ever. What a frame is planned with is what it takes.
#[test]
fn full_floats_are_those_of_the_file() {
    use bae_media::export::{EncodeSettings, ExrCompression, TiffCompression, VideoCodec};
    use bae_media::{ColorInfo, CpuFrame, FrameRate, MediaLibrary, PixelAspect, PixelFormat};
    let Some(ctx) = gpu() else { return };
    let media = std::sync::Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    // Two halves of 0.5 are one, for the downscaled frame.
    let depths = [
        0.5, 0.5, 60017., 60017., 60033., 60033., 1475000., 1475000., -3e9, -3e9,
    ];
    let write = |name: &str, codec, bits: u8, alpha: f32| {
        let path = dir.path().join(name);
        let size = [depths.len() as u32, 2];
        let mut settings = EncodeSettings::new(&path, codec, size[0], size[1], FrameRate::FPS_30);
        settings.bit_depth = bits;
        settings.alpha = AlphaMode::Premultiplied;
        let pixels = [depths, depths].concat();
        let pixels = pixels.iter().flat_map(|v| [*v, *v, *v, alpha]);
        let frame = CpuFrame {
            width: size[0],
            height: size[1],
            format: PixelFormat::Rgba32Float,
            data: pixels.flat_map(f32::to_ne_bytes).collect(),
            alpha: AlphaMode::Premultiplied,
            color: ColorInfo::linear_bt709(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        bae_media::export::write_image_file(&settings, &path, &frame).unwrap();
        path
    };
    let exr = VideoCodec::Exr(ExrCompression::None);
    let tiff = VideoCodec::Tiff(TiffCompression::None);
    let full = |compact: bool, downscale: u8| FrameRequest {
        compact,
        downscale,
        full_floats: true,
        ..FrameRequest::new(0)
    };
    let still = OpenOptions::default();
    let moving = OpenOptions::sequence(FrameRate::FPS_30);
    let cases = [
        (write("a.exr", exr, 32, 1.), still, full(true, 1), true),
        (write("b.exr", exr, 32, 0.5), still, full(true, 1), true),
        (write("s_01.exr", exr, 32, 1.), moving, full(false, 1), true),
        (write("t_01.exr", exr, 32, 1.), moving, full(false, 2), true),
        (write("c.tif", tiff, 32, 1.), still, full(true, 1), true),
        (
            write("u_01.tif", tiff, 32, 1.),
            moving,
            full(false, 2),
            true,
        ),
        (write("h.exr", exr, 16, 1.), still, full(true, 1), false),
        (
            write("v_01.exr", exr, 16, 1.),
            moving,
            full(false, 1),
            false,
        ),
    ];
    for (path, options, request, wide) in cases {
        let library = MediaLibrary::new(
            MediaFormats::builtin(),
            std::sync::Arc::new(FrameCache::new(0)),
        );
        let time = bae_model::Time::ZERO;
        for request in [
            request,
            FrameRequest {
                full_floats: false,
                ..request
            },
        ] {
            let case = format!("{} {request:?}", path.display());
            let frame = library
                .frame_at(&path, &options, &request, time, &media)
                .unwrap();
            let keeps = wide && request.full_floats;
            let format = match keeps {
                true => bae_gpu::wgpu::TextureFormat::Rgba32Float,
                false => WORKING_FORMAT,
            };
            assert_eq!(frame.texture.format(), format, "{case}");
            let texels = u64::from(frame.width()) * u64::from(frame.height());
            let planned = library.loose_bytes(&path, &options, &request, time);
            assert_eq!(planned, texels * if keeps { 16 } else { 8 }, "{case}");
            let pixels = media.read_back(&frame).unwrap();
            let d = usize::from(request.downscale);
            for x in 0..depths.len() / d {
                let depth = depths[x * d];
                let shown = pixels.pixel_f32(x as u32, 0);
                if keeps {
                    assert_eq!(shown[0], depth, "{case}: {x}");
                    continue;
                }
                // One of the two half floats beside it (graphics cards round either way).
                let held = depth.clamp(-65504., 65504.);
                if !wide && held != depth {
                    // (A file of half floats has infinity there.)
                    continue;
                }
                assert_eq!(
                    half::f16::from_f32(shown[0]).to_f32(),
                    shown[0],
                    "{case}: {x}"
                );
                let off = (shown[0] - held).abs();
                assert!(
                    off < 32. && off <= held.abs() / 1024.,
                    "{case}: {x}: {shown:?}"
                );
            }
        }
    }
}

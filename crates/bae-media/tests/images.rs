//! Still-image and image-sequence decoding on the CPU, with fixtures generated
//! in code.

mod common;

use std::path::Path;

use bae_media::{
    AlphaMode, ColorPrimaries, FrameRate, FrameRequest, MediaError, MediaFormats, MediaKind,
    OpenOptions, PixelAspect, PixelFormat, SampleType, Time, TransferFunction,
};
use common::{assert_close, write_png, write_png_with, write_solid_png};

fn open(path: &Path) -> Box<dyn bae_media::MediaSource> {
    MediaFormats::builtin()
        .open(path, &OpenOptions::default())
        .unwrap()
}

#[test]
fn png_rgba8_straight_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rgba.png");
    let data = [
        255, 0, 0, 255, 0, 255, 0, 128, //
        0, 0, 255, 0, 10, 20, 30, 40,
    ];
    write_png(&path, 2, 2, png::ColorType::Rgba, &data);
    let mut source = open(&path);
    let info = source.info().clone();
    assert_eq!(info.kind, MediaKind::Still);
    assert_eq!(info.format, "png");
    let video = info.video.unwrap();
    assert_eq!((video.width, video.height, video.bit_depth), (2, 2, 8));
    assert_eq!(video.alpha, AlphaMode::Straight);
    assert_eq!(video.frame_count, None);
    // Any frame index shows the still.
    let frame = source.decode_cpu(&FrameRequest::new(42)).unwrap();
    assert_eq!(frame.format, PixelFormat::Rgba8);
    assert_eq!(frame.data, data);
    assert_eq!(source.frame_at(Time::from_seconds(10.0)), 0);
}

/// A PNG that BAE just wrote is not decoded: its pixels are still there. Not once the file is another.
#[test]
fn a_png_that_was_just_written_is_not_decoded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("written.png");
    let decoded = || {
        let frame = open(&path).decode_cpu(&FrameRequest::new(0)).unwrap();
        assert_eq!(
            (frame.format, frame.alpha),
            (PixelFormat::Rgba8, AlphaMode::Straight)
        );
        ([frame.width, frame.height], frame.data)
    };
    write_png(&path, 1, 1, png::ColorType::Rgba, &[1, 2, 3, 4]);
    // (Other pixels than the file's, to tell the two apart.)
    let pixels = vec![5, 6, 7, 8];
    bae_media::still::just_written(&path, [1, 1], pixels.clone().into());
    assert_eq!(decoded(), ([1, 1], pixels.clone()));
    assert_eq!(decoded(), ([1, 1], pixels), "whoever else shows it");
    let other = [9; 16];
    write_png(&path, 2, 2, png::ColorType::Rgba, &other);
    assert_eq!(decoded(), ([2, 2], other.to_vec()));
}

#[test]
fn png_gray16_palette_and_tags() {
    let dir = tempfile::tempdir().unwrap();

    // 16-bit gray → RGBA16, opaque.
    let gray = dir.path().join("gray16.png");
    write_png_with(
        &gray,
        2,
        1,
        png::ColorType::Grayscale,
        png::BitDepth::Sixteen,
        &[0x12, 0x34, 0xFF, 0xFF],
        |e| e.set_source_srgb(png::SrgbRenderingIntent::Perceptual),
    );
    let mut source = open(&gray);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.bit_depth, 16);
    assert_eq!(video.alpha, AlphaMode::Opaque);
    assert_eq!(video.color.transfer, TransferFunction::Srgb);
    assert_eq!(video.color.primaries, ColorPrimaries::Bt709);
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_eq!(frame.format, PixelFormat::Rgba16);
    let v = f32::from(0x1234_u16) / 65535.0;
    assert_close(frame.pixel_f32(0, 0), [v, v, v, 1.0], 1e-6);
    assert_close(frame.pixel_f32(1, 0), [1.0; 4], 1e-6);

    // Palette with tRNS → RGBA8 with alpha; gamma tag; non-square pixels.
    let pal = dir.path().join("palette.png");
    write_png_with(
        &pal,
        2,
        1,
        png::ColorType::Indexed,
        png::BitDepth::Eight,
        &[0, 1],
        |e| {
            e.set_palette(vec![255, 0, 0, 0, 0, 255]);
            e.set_trns(vec![255, 0]);
            e.set_source_gamma(png::ScaledFloat::new(1.0 / 2.2));
            e.set_pixel_dims(Some(png::PixelDimensions {
                xppu: 10,
                yppu: 11,
                unit: png::Unit::Unspecified,
            }));
        },
    );
    let mut source = open(&pal);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.alpha, AlphaMode::Straight);
    assert_eq!(video.color.transfer, TransferFunction::Gamma(2.2));
    assert_eq!(video.pixel_aspect, PixelAspect::new(11, 10));
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_eq!(frame.data, [255, 0, 0, 255, 0, 0, 255, 0]);
}

#[test]
fn jpeg_decodes_to_rgba() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    let rgb: Vec<u8> = (0..16 * 8).flat_map(|_| [200_u8, 100, 50]).collect();
    image::save_buffer_with_format(
        &path,
        &rgb,
        16,
        8,
        image::ExtendedColorType::Rgb8,
        image::ImageFormat::Jpeg,
    )
    .unwrap();
    let mut source = open(&path);
    assert_eq!(source.info().format, "jpeg");
    let video = source.info().video.clone().unwrap();
    assert_eq!((video.width, video.height), (16, 8));
    assert_eq!(video.alpha, AlphaMode::Opaque);
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_eq!(frame.format, PixelFormat::Rgba8);
    assert_close(
        frame.pixel_f32(5, 5),
        [200.0 / 255.0, 100.0 / 255.0, 50.0 / 255.0, 1.0],
        3.0 / 255.0,
    );
}

#[test]
fn webp_lossless_with_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sprite.webp");
    let rgba: Vec<u8> = (0..3 * 2)
        .flat_map(|i| [i as u8 * 40, 255 - i as u8 * 40, 7, 60 + i as u8])
        .collect();
    image::save_buffer_with_format(
        &path,
        &rgba,
        3,
        2,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::WebP,
    )
    .unwrap();
    let mut source = open(&path);
    assert_eq!(source.info().format, "webp");
    assert_eq!(
        source.info().video.as_ref().unwrap().alpha,
        AlphaMode::Straight
    );
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_eq!(frame.data, rgba);
}

#[test]
fn exr_half_premultiplied_linear() {
    use exr::prelude::{Image, SpecificChannels, Vec2, WritableImage as _, f16};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("render.exr");
    let channels = SpecificChannels::rgba(|pos: Vec2<usize>| {
        (
            f16::from_f32(pos.x() as f32 * 0.5),
            f16::from_f32(pos.y() as f32 * 2.0),
            f16::from_f32(4.0),
            f16::from_f32(0.5),
        )
    });
    let mut image = Image::from_channels((3, 2), channels);
    image.attributes.pixel_aspect = 2.0;
    image.write().to_file(&path).unwrap();

    let mut source = open(&path);
    let info = source.info().clone();
    assert_eq!(info.format, "exr");
    let video = info.video.unwrap();
    assert_eq!((video.width, video.height), (3, 2));
    assert_eq!(video.sample_type, SampleType::Half);
    assert_eq!(video.alpha, AlphaMode::Premultiplied);
    assert_eq!(video.color.transfer, TransferFunction::Linear);
    assert_eq!(video.pixel_aspect, PixelAspect::new(2, 1));
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_eq!(frame.format, PixelFormat::Rgba16Float);
    // HDR values (> 1) survive.
    assert_close(frame.pixel_f32(2, 1), [1.0, 2.0, 4.0, 0.5], 1e-3);
}

/// NaN and infinity in every kind of file (bae-media/src/still/finite.rs has
/// the pixels measured in AE).
#[test]
fn exr_pixels_are_finite_like_ae() {
    use exr::prelude::{
        Blocks, Compression, Encoding, Image, Layer, LayerAttributes, LineOrder, SpecificChannels,
        Vec2, WritableImage as _, f16,
    };

    const BROKEN: f32 = f32::INFINITY;
    let dir = tempfile::tempdir().unwrap();
    // Wide and high enough for the blocks to be read by several threads.
    let size = (600, 500);
    let sample = |p: Vec2<usize>| match (p.0 * 7 + p.1) % 5 {
        0 => (f32::NAN, 0.5, 0.5, 0.75),
        1 => (0.5, BROKEN, 0.5, 1.0),
        2 => (BROKEN, BROKEN, BROKEN, 1.0),
        3 => (0.5, 0.5, 0.5, f32::NAN),
        _ => (1e10, -1e10, 2.0, 1.0),
    };
    let shown = |p: Vec2<usize>| match (p.0 * 7 + p.1) % 5 {
        0 => [0.0, 0.0, 0.0, 0.75],
        1 => [0.0, 65504.0, 0.0, 1.0],
        2 => [0.0, 0.0, 0.0, 1.0],
        3 => [0.0; 4],
        _ => [65504.0, -65504.0, 2.0, 1.0],
    };
    // Half files hold no 1e10, only infinity.
    let half = |v: f32| {
        f16::from_f32(if v.is_finite() {
            v.clamp(-65504.0, 65504.0)
        } else {
            v
        })
    };
    let tiles = Blocks::Tiles(Vec2(64, 48));
    for (compression, blocks) in [
        (Compression::ZIP16, Blocks::ScanLines),
        (Compression::ZIP1, Blocks::ScanLines),
        (Compression::Uncompressed, Blocks::ScanLines),
        (Compression::ZIP16, tiles),
    ] {
        for halves in [true, false] {
            let path = dir.path().join("broken.exr");
            let encoding = Encoding {
                compression,
                blocks,
                line_order: LineOrder::Increasing,
            };
            let attributes = LayerAttributes::default();
            let written = if halves {
                let pixels = SpecificChannels::rgba(|p| {
                    let (r, g, b, a) = sample(p);
                    (half(r), half(g), half(b), half(a))
                });
                Image::from_layer(Layer::new(size, attributes, encoding, pixels))
                    .write()
                    .to_file(&path)
            } else {
                let pixels = SpecificChannels::rgba(sample);
                Image::from_layer(Layer::new(size, attributes, encoding, pixels))
                    .write()
                    .to_file(&path)
            };
            written.unwrap();
            let frame = open(&path).decode_cpu(&FrameRequest::new(0)).unwrap();
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let got = frame.pixel_f32(x as u32, y as u32);
                    let want = shown(Vec2(x, y));
                    assert_eq!(got, want, "{compression:?} {halves} at {x}, {y}");
                }
            }
        }
    }
}

/// A row is searched for them several bytes at a time: one that has a single
/// NaN, at each place of a row that is no multiple of eight or sixteen wide.
#[test]
fn a_single_nan_in_a_row_of_an_exr_is_found() {
    use exr::prelude::{
        Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2, WritableImage as _, f16,
    };

    let (dir, width) = (tempfile::tempdir().unwrap(), 45);
    let path = dir.path().join("one.exr");
    let level =
        |p: Vec2<usize>| [f16::from_f32(p.0 as f32 / 64.0), f16::NAN][usize::from(p.0 == p.1)];
    let one = f16::ONE;
    let pixels = SpecificChannels::rgb(|p| (one, level(p), one));
    let (attributes, encoding) = (LayerAttributes::default(), Encoding::SMALL_LOSSLESS);
    let layer = Layer::new((width, width), attributes, encoding, pixels);
    Image::from_layer(layer).write().to_file(&path).unwrap();
    let frame = open(&path).decode_cpu(&FrameRequest::new(0)).unwrap();
    for i in 0..width * width {
        let (x, y) = (i % width, i / width);
        let want = if x == y {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [1.0, x as f32 / 64.0, 1.0, 1.0]
        };
        assert_eq!(frame.pixel_f32(x as u32, y as u32), want, "{x}, {y}");
    }
}

#[test]
fn exr_image_is_the_root_rgba_like_ae() {
    use exr::prelude::{
        AnyChannel, AnyChannels, Encoding, FlatSamples, Image, Layer, LayerAttributes, SmallVec,
        WritableImage as _, f16,
    };

    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, root: bool| {
        let path = dir.path().join(name);
        let plane = |v: f32| FlatSamples::F16(vec![f16::from_f32(v); 4]);
        let mut list: SmallVec<[AnyChannel<FlatSamples>; 4]> = ["R", "G", "B", "A"]
            .iter()
            .zip([0.25, 0.5, 0.75, 1.0])
            .map(|(c, v)| AnyChannel::new(format!("ViewLayer.Combined.{c}").as_str(), plane(v)))
            .collect();
        if root {
            list.extend(["R", "G", "B"].map(|c| AnyChannel::new(c, plane(2.0))));
        }
        let layer = Layer::new(
            (2, 2),
            LayerAttributes::default(),
            Encoding::FAST_LOSSLESS,
            AnyChannels::sort(list),
        );
        Image::from_layer(layer).write().to_file(&path).unwrap();
        path
    };
    // Blender's multilayer EXR has no root RGBA: AE shows opaque black, the
    // Combined pass only comes through EXtractoR.
    let mut source = open(&write("blender.exr", false));
    assert_eq!(
        source.info().video.as_ref().unwrap().alpha,
        AlphaMode::Opaque
    );
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_close(frame.pixel_f32(1, 1), [0.0, 0.0, 0.0, 1.0], 1e-3);
    // With root channels next to the passes, those are the image.
    let mut source = open(&write("root.exr", true));
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_close(frame.pixel_f32(1, 1), [2.0, 2.0, 2.0, 1.0], 1e-3);
}

#[test]
fn format_is_sniffed_not_guessed_from_extension() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("actually_png.jpg");
    write_solid_png(&path, 1, 1, [1, 2, 3, 255]);
    assert_eq!(open(&path).info().format, "png");

    let junk = dir.path().join("notes.txt");
    std::fs::write(&junk, b"hello").unwrap();
    let err = MediaFormats::builtin()
        .open(&junk, &OpenOptions::default())
        .unwrap_err();
    assert!(matches!(err, MediaError::UnsupportedFormat(_)), "{err}");
}

#[test]
fn image_sequence_with_gap() {
    let dir = tempfile::tempdir().unwrap();
    for (number, value) in [(1, 10_u8), (2, 20), (3, 30), (5, 50)] {
        write_solid_png(
            &dir.path().join(format!("shot_{number:04}.png")),
            4,
            4,
            [value, 0, 0, 255],
        );
    }
    let options = OpenOptions::sequence(FrameRate::FPS_24);
    let formats = MediaFormats::builtin();
    let mut source = formats
        .open(&dir.path().join("shot_0003.png"), &options)
        .unwrap();
    let info = source.info().clone();
    assert_eq!(info.kind, MediaKind::ImageSequence);
    let seq = info.sequence.unwrap();
    assert_eq!((seq.first, seq.last), (1, 5));
    assert_eq!(seq.missing, vec![4]);
    assert_eq!(seq.pattern, "shot_####.png");
    let video = info.video.unwrap();
    assert_eq!(video.frame_rate, Some(FrameRate::FPS_24));
    assert_eq!(video.frame_count, Some(5));

    // Index 2 is file 0003; frame accuracy against the time axis.
    let t = FrameRate::FPS_24.frame_to_time(2);
    assert_eq!(source.frame_at(t), 2);
    let frame = source.decode_cpu(&FrameRequest::new(2)).unwrap();
    assert_eq!(frame.pixel(0, 0), [30, 0, 0, 255]);
    let frame = source.decode_cpu(&FrameRequest::new(4)).unwrap();
    assert_eq!(frame.pixel(0, 0), [50, 0, 0, 255]);

    let missing = source.decode_cpu(&FrameRequest::new(3)).unwrap_err();
    assert!(
        matches!(missing, MediaError::MissingFrame { number: 4, .. }),
        "{missing}"
    );
    let out = source.decode_cpu(&FrameRequest::new(5)).unwrap_err();
    assert!(matches!(out, MediaError::FrameOutOfRange { .. }), "{out}");

    // Single mode opens just the file.
    let single = formats
        .open(&dir.path().join("shot_0003.png"), &OpenOptions::default())
        .unwrap();
    assert_eq!(single.info().kind, MediaKind::Still);
}

fn save_tiff(path: &Path, data: &[u8], width: u32, height: u32, color: image::ExtendedColorType) {
    image::save_buffer_with_format(path, data, width, height, color, image::ImageFormat::Tiff)
        .unwrap();
}

/// Adds (or replaces) an `ExtraSamples` tag in a little-endian TIFF: writes a
/// new first IFD at the end of the file with the tag inserted in order.
fn set_extra_samples(path: &Path, value: u16) {
    let mut bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..4], b"II*\0");
    let ifd = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(bytes[ifd..ifd + 2].try_into().unwrap()) as usize;
    let mut entries: Vec<[u8; 12]> = (0..count)
        .map(|i| {
            bytes[ifd + 2 + i * 12..ifd + 14 + i * 12]
                .try_into()
                .unwrap()
        })
        .filter(|e: &[u8; 12]| u16::from_le_bytes([e[0], e[1]]) != 338)
        .collect();
    let mut tag = [0_u8; 12];
    tag[0..2].copy_from_slice(&338_u16.to_le_bytes());
    tag[2..4].copy_from_slice(&3_u16.to_le_bytes()); // SHORT
    tag[4..8].copy_from_slice(&1_u32.to_le_bytes());
    tag[8..10].copy_from_slice(&value.to_le_bytes());
    entries.push(tag);
    entries.sort_by_key(|e| u16::from_le_bytes([e[0], e[1]]));
    if bytes.len() % 2 == 1 {
        bytes.push(0);
    }
    let new_ifd = bytes.len() as u32;
    bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for entry in &entries {
        bytes.extend_from_slice(entry);
    }
    bytes.extend_from_slice(&0_u32.to_le_bytes()); // no next IFD
    bytes[4..8].copy_from_slice(&new_ifd.to_le_bytes());
    std::fs::write(path, bytes).unwrap();
}

/// The GPU keeps half floats of what is decoded.
#[test]
fn float_tiff_pixels_are_finite() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.tif");
    let pixels = [
        [f32::NAN, 0.5, 0.5, 0.75],
        [0.5, f32::INFINITY, 0.5, 1.0],
        [1e10, -1e10, 0.1, 1.0],
    ];
    let bytes = bytemuck::cast_slice(&pixels);
    save_tiff(&path, bytes, 3, 1, image::ExtendedColorType::Rgba32F);
    let frame = open(&path).decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_eq!(
        [0, 1, 2].map(|x| frame.pixel_f32(x, 0)),
        [
            [0.0, 0.0, 0.0, 0.75],
            [0.0, 65504.0, 0.0, 1.0],
            [65504.0, -65504.0, 0.1, 1.0],
        ]
    );
}

#[test]
fn tiff_depths_and_alpha_modes() {
    let dir = tempfile::tempdir().unwrap();

    // 8-bit RGBA without `ExtraSamples` (the image crate writes none):
    // unlabeled, straight (AE 26).
    let rgba8 = dir.path().join("a.tif");
    let pixels = [200_u8, 100, 50, 128, 10, 20, 30, 255];
    save_tiff(&rgba8, &pixels, 2, 1, image::ExtendedColorType::Rgba8);
    let mut source = open(&rgba8);
    assert_eq!(source.info().format, "tiff");
    let video = source.info().video.clone().unwrap();
    assert_eq!(
        (
            video.width,
            video.bit_depth,
            video.alpha,
            video.alpha_unlabeled
        ),
        (2, 8, AlphaMode::Straight, true)
    );
    assert_eq!(
        source.decode_cpu(&FrameRequest::new(0)).unwrap().data,
        pixels
    );

    // Associated alpha → premultiplied, labeled.
    set_extra_samples(&rgba8, 1);
    let mut source = open(&rgba8);
    let video = source.info().video.clone().unwrap();
    assert_eq!(
        (video.alpha, video.alpha_unlabeled),
        (AlphaMode::Premultiplied, false)
    );
    // Stored values are delivered as stored (tagged premultiplied, not divided).
    assert_eq!(
        source.decode_cpu(&FrameRequest::new(0)).unwrap().data,
        pixels
    );

    // Tagged "unspecified" (0, what AE writes over premultiplied pixels):
    // unlabeled, straight unless File ▸ Import is told otherwise (AE 26).
    set_extra_samples(&rgba8, 0);
    let mut source = open(&rgba8);
    let video = source.info().video.clone().unwrap();
    assert_eq!(
        (video.alpha, video.alpha_unlabeled),
        (AlphaMode::Straight, true)
    );
    // The unspecified alpha sample is kept (decoders tend to drop it).
    assert_eq!(
        source.decode_cpu(&FrameRequest::new(0)).unwrap().data,
        pixels
    );
    // Unassociated: straight, labeled.
    set_extra_samples(&rgba8, 2);
    let video = open(&rgba8).info().video.clone().unwrap();
    assert_eq!(
        (video.alpha, video.alpha_unlabeled),
        (AlphaMode::Straight, false)
    );

    // 16-bit RGB keeps precision.
    let rgb16 = dir.path().join("deep.tiff");
    let samples: Vec<u8> = [0x8000_u16, 1, 0xFFFF]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    save_tiff(&rgb16, &samples, 1, 1, image::ExtendedColorType::Rgb16);
    let mut source = open(&rgb16);
    let video = source.info().video.clone().unwrap();
    assert_eq!((video.bit_depth, video.alpha), (16, AlphaMode::Opaque));
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_eq!(frame.format, PixelFormat::Rgba16);
    assert_close(
        frame.pixel_f32(0, 0),
        [32768.0 / 65535.0, 1.0 / 65535.0, 1.0, 1.0],
        1e-6,
    );

    // 32-bit float RGBA: HDR values survive, reported linear.
    let float = dir.path().join("hdr.tif");
    let samples: Vec<u8> = [2.5_f32, 0.5, 0.25, 1.0]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    save_tiff(&float, &samples, 1, 1, image::ExtendedColorType::Rgba32F);
    let mut source = open(&float);
    let video = source.info().video.clone().unwrap();
    assert_eq!(
        (video.bit_depth, video.sample_type),
        (32, SampleType::Float)
    );
    assert_eq!(video.color.transfer, TransferFunction::Linear);
    let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
    assert_close(frame.pixel_f32(0, 0), [2.5, 0.5, 0.25, 1.0], 1e-6);
}

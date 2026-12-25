//! A frame that reads more pictures than the graphics card may keep: the same frame as
//! with room for all of them, a few at a time, and from memory after the first one. And
//! one whose layers show one picture that is converted into the working space: its texture
//! is theirs together.

#![cfg(feature = "media")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_media::{FrameCache, MediaFormats, MediaLibrary};
use bae_model::{FrameRate, PrimPath};
use bae_render::{
    FootageRef, LayerContent, OutputAlpha, RenderComp, RenderLayer, RenderPurpose, RenderRequest,
    Renderer, testing,
};

const SIZE: [u32; 2] = [320, 180];
/// Of a picture on the card: as the file has it. A frame is twice as large.
const BYTES: u64 = 320 * 180 * 4;
const PICTURES: usize = 12;
/// What is kept in memory is counted for the whole program: one test at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// Transparent but for a bar of its own.
fn write(path: &Path, i: usize) {
    let image = image::RgbaImage::from_fn(SIZE[0], SIZE[1], |x, y| {
        let inside = (y as usize / 12) == i || (x as usize / 20) == i;
        match inside {
            true => image::Rgba([(i * 20) as u8, 255 - (i * 17) as u8, 90, 200]),
            false => image::Rgba([0; 4]),
        }
    });
    image.save(path).unwrap();
}

/// Their opacity changes from frame to frame: no layer is the same twice.
fn comp(files: &[PathBuf], frame: i64) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), SIZE[0], SIZE[1]);
    comp.time = FrameRate::FPS_30.frame_to_time(frame);
    // Two of them show twice.
    for (i, file) in files.iter().chain([&files[5], &files[9]]).enumerate() {
        let mut layer = RenderLayer::new(
            p(&format!("/comps/main/layers/p{i}")),
            LayerContent::Footage(FootageRef {
                asset: p(&format!("/assets/p{i}")),
                name: format!("p{i}"),
                psd_layer: None,
                file_revision: 0,
                file: Some(file.clone()),
                size: None,
                alphabetical: false,
                range: None,
                source_time: comp.time,
                sequence: None,
                blend: None,
                pass: None,
                proxy_of: None,
                color: Default::default(),
            }),
        );
        layer.opacity = 0.5 + 0.1 * frame as f32;
        comp.layers.push(layer);
    }
    comp
}

/// `files` as layers of a project of 32 bits per channel with a linearized working space.
fn converted(files: &[PathBuf], frame: i64) -> RenderComp {
    let working = bae_color::WorkingSpace::managed(bae_color::builtin::REC709).linearized(true);
    let mut comp = comp(files, frame);
    comp.layers.truncate(files.len());
    comp.working_space = working.clone();
    for (i, layer) in comp.layers.iter_mut().enumerate() {
        // Each somewhere else, half of it outside for some.
        layer.transform =
            glam::DAffine2::from_translation(glam::DVec2::new(12.0 * i as f64, -9.0 * i as f64));
        if let LayerContent::Footage(footage) = &mut layer.content {
            footage.color = Arc::new(bae_render::FootageColor {
                working: working.clone(),
                ..Default::default()
            });
        }
    }
    comp
}

fn renderer(gpu: &Arc<GpuContext>, most: u64) -> Renderer {
    let mut renderer = Renderer::new(gpu.clone());
    // As playback does: it may wait for the GPU.
    renderer.yield_to_ui(true);
    let cache = FrameCache::new(most.min(2 * BYTES)).at_most(most);
    let library = MediaLibrary::new(MediaFormats::builtin(), Arc::new(cache));
    renderer.set_media_library(Arc::new(library));
    renderer
}

fn draw(renderer: &mut Renderer, files: &[PathBuf], frame: i64) -> Vec<u8> {
    let request = RenderRequest {
        purpose: RenderPurpose::Preview,
        ..Default::default()
    };
    let frame = renderer
        .render_frame(&comp(files, frame), &request)
        .unwrap();
    assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    renderer
        .read_rgba8(&frame, OutputAlpha::Straight)
        .unwrap()
        .data
}

#[test]
fn pictures_beyond_the_cards_memory_are_drawn_a_few_at_a_time() {
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (0..PICTURES)
        .map(|i| {
            let file = dir.path().join(format!("p{i:02}.png"));
            write(&file, i);
            file
        })
        .collect();
    let mut enough = renderer(&gpu, 100 * BYTES);
    let expected: Vec<_> = (0..4).map(|n| draw(&mut enough, &files, n)).collect();
    assert_eq!(testing::last_frame_plan().parts, 0);

    // Four stay, the others are drawn with a few at a time.
    let mut few = renderer(&gpu, 4 * BYTES);
    testing::with_frame_budget(4 * BYTES, || {
        for (n, expected) in expected.iter().enumerate() {
            assert!(draw(&mut few, &files, n as i64) == *expected, "frame {n}");
            let plan = testing::last_frame_plan();
            assert!(plan.parts > 0 && plan.expected <= 6 * BYTES, "{plan:?}");
            let stats = few.media_library().cache().stats();
            assert_eq!((stats.frames, stats.bytes), (4, 4 * BYTES));
            // Those the card does not keep are not read from their files again.
            for file in &files[4..] {
                let _ = std::fs::remove_file(file);
            }
        }
    });
    // In memory as they were decoded: those the card does not keep,
    // and where it has memory of its own the others, too.
    let copies = if cfg!(target_vendor = "apple") {
        PICTURES - 4
    } else {
        PICTURES
    };
    assert_eq!(bae_media::pictures::bytes(), copies as u64 * BYTES);
}

/// A hundred layers of one 4K picture took 13 GB of textures in such a project, one for
/// each, and were not expected to take any in the first frame: opening it asked for 26 GB of
/// a card of 24 (the viewer draws with two renderers).
#[test]
fn layers_of_one_picture_share_what_it_is_converted_into() {
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // A row of texels is 256 bytes more or less: sizes are in steps of 64.
    const TEXTURE: u64 = 320 * 192 * 16;
    let dir = tempfile::tempdir().unwrap();
    let write = |name: String| {
        let file = dir.path().join(name);
        write(&file, 3);
        file
    };
    let one = vec![write("one.png".into()); PICTURES];
    let each: Vec<PathBuf> = (0..PICTURES).map(|i| write(format!("{i}.png"))).collect();
    let request = RenderRequest {
        purpose: RenderPurpose::Preview,
        format: bae_render::WorkFormat::Rgba32Float,
        depth: bae_render::BitDepth::Float32,
        ..Default::default()
    };
    let draw = |renderer: &mut Renderer, files: &[PathBuf], frame: i64| {
        let drawn = renderer
            .render_frame(&converted(files, frame), &request)
            .unwrap();
        assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
        let plan = testing::last_frame_plan();
        let picture = renderer.read_rgba8(&drawn, OutputAlpha::Straight).unwrap();
        (picture.data, plan)
    };
    let mut apart = renderer(&gpu, 100 * BYTES);
    let expected: Vec<_> = (0..3).map(|n| draw(&mut apart, &each, n)).collect();
    assert!(expected[1].1.expected >= PICTURES as u64 * TEXTURE);

    let mut together = renderer(&gpu, 100 * BYTES);
    testing::with_frame_budget(6 * TEXTURE, || {
        for (n, (picture, _)) in expected.iter().enumerate() {
            let (drawn, plan) = draw(&mut together, &one, n as i64);
            assert!(drawn == *picture, "frame {n}");
            if n == 0 {
                // Nobody knows yet that it is converted: it may be.
                assert!(plan.parts > 0 && plan.expected <= 8 * TEXTURE, "{plan:?}");
            } else {
                assert!(plan.parts == 0 && plan.expected <= 3 * TEXTURE, "{plan:?}");
            }
        }
    });
    assert!(together.pool_stats().most <= 8 * TEXTURE);
}

/// A picture that shows a few pixels large is drawn from sums of its texels, up to 22 MB of
/// them for a 4K picture, which each layer had for itself and nothing counted: a frame of a
/// thousand small layers took 22 GB, and on a Mac more passes than the device survives.
#[test]
fn pictures_a_few_pixels_large_share_what_they_are_drawn_from() {
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // The frame, and the sums of a picture: 80 x 45 of 4 x 4 texels, up to a power of two.
    const FRAME: u64 = 320 * 192 * 8;
    const SUMS: u64 = 128 * 64 * 16 * 4 / 3;
    const ROOM: u64 = FRAME + 4 * SUMS;
    let dir = tempfile::tempdir().unwrap();
    let write = |name: String| {
        let file = dir.path().join(name);
        write(&file, 3);
        file
    };
    let one = vec![write("one.png".into()); PICTURES];
    let each: Vec<PathBuf> = (0..PICTURES).map(|i| write(format!("{i}.png"))).collect();
    let request = RenderRequest {
        purpose: RenderPurpose::Preview,
        ..Default::default()
    };
    let draw = |renderer: &mut Renderer, files: &[PathBuf], frame: i64| {
        let mut comp = comp(files, frame);
        for (i, layer) in comp.layers.iter_mut().enumerate() {
            let at = glam::DVec2::new(20.3 + 19.7 * i as f64, 30.6 + 7.1 * i as f64);
            layer.transform = glam::DAffine2::from_scale_angle_translation(
                glam::DVec2::splat(0.0125),
                0.1 * i as f64,
                at,
            );
        }
        let drawn = renderer.render_frame(&comp, &request).unwrap();
        assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
        let plan = testing::last_frame_plan();
        let picture = renderer.read_rgba8(&drawn, OutputAlpha::Straight).unwrap();
        (picture.data, plan, drawn.stats.passes)
    };
    let mut free = renderer(&gpu, 100 * BYTES);
    let expected: Vec<_> = (0..3).map(|n| draw(&mut free, &each, n)).collect();
    for (picture, plan, passes) in &expected {
        assert!(picture.iter().any(|&v| v != 0));
        assert_eq!(plan.parts, 0);
        assert!(plan.expected >= PICTURES as u64 * SUMS, "{plan:?}");
        // One for the sums of all, however many levels they have, and the frame's own.
        assert!(*passes <= 4, "{passes}");
    }
    testing::with_frame_budget(ROOM, || {
        let mut together = renderer(&gpu, 100 * BYTES);
        let mut apart = renderer(&gpu, 100 * BYTES);
        for (n, (picture, ..)) in expected.iter().enumerate() {
            let (drawn, plan, _) = draw(&mut together, &one, n as i64);
            assert!(drawn == *picture, "one, frame {n}");
            assert!(plan.parts == 0 && plan.expected <= ROOM, "{plan:?}");
            let (drawn, plan, _) = draw(&mut apart, &each, n as i64);
            assert!(drawn == *picture, "each, frame {n}");
            assert!(plan.parts > 0 && plan.expected <= ROOM + SUMS, "{plan:?}");
        }
    });
}

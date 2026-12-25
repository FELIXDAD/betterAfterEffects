//! A frame that reads more pictures than the graphics card may keep: the same frame as
//! with room for all of them, a few at a time, and from memory after the first one.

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

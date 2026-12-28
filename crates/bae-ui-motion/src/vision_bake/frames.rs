//! The frames of a generated sequence, from the GPU to their PNG files side by
//! side with the rendering: the GPU draws the next frames while the ones before
//! are read back, and several threads compress and write them.
use bae_render::export::{ExportReadback, MappedFrame, ReadFrame, ReadbackFormat};
use bae_render::{OutputAlpha, READBACK_DEPTH, RenderedFrame, Renderer};
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

/// Pixels held by the threads together (staging buffers and their copies).
const MEMORY: usize = 512 << 20;

/// The file of frame `n` (counted from 0) of the sequence in `dir`.
pub(super) fn frame_path(dir: &Path, n: u64) -> PathBuf {
    dir.join(format!("frame_{n:08}.png"))
}

/// Threads that compress and write frames of `size` in `format`: one per
/// core but two (the renderer's and the UI's), fewer for large frames.
fn threads(size: [u32; 2], format: ReadbackFormat) -> usize {
    let cores = std::thread::available_parallelism().map_or(4, usize::from);
    let frame = size[0] as usize * size[1] as usize * format.bytes_per_pixel() as usize;
    cores
        .saturating_sub(2)
        .min(MEMORY / (frame * 2).max(1))
        .clamp(1, 8)
}

/// Runs `render` for the frames in `order` and writes each one to `dir`.
/// `done` hears how many files are finished. The first error, of a frame or a
/// file, ends it. `sixteen`: 16-bit PNGs, else 8-bit ones.
pub(super) fn write(
    renderer: &mut Renderer,
    dir: &Path,
    order: impl IntoIterator<Item = u64>,
    sixteen: bool,
    mut render: impl FnMut(&mut Renderer, u64) -> Result<RenderedFrame, String>,
    done: impl Fn(u64) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let format = if sixteen {
        ReadbackFormat::Rgba16Float
    } else {
        ReadbackFormat::Rgba8
    };
    let mut readback = ExportReadback::new(renderer.gpu().clone(), READBACK_DEPTH);
    let failed = Mutex::new(None::<String>);
    let finished = AtomicU64::new(0);
    // Handed from hand to hand: a frame waits in its staging buffer only
    // while every thread is busy.
    let (frames, queue) = mpsc::sync_channel::<MappedFrame>(0);
    let queue = Mutex::new(queue);
    let work = || {
        loop {
            // Not in the loop's head: the lock would be held during the work.
            let next = queue.lock().unwrap().recv();
            let Ok(frame) = next else { return };
            let tag = frame.tag;
            let result = frame
                .into_frame()
                .map_err(|e| e.to_string())
                .and_then(|frame| encode(&frame_path(dir, tag), frame))
                .and_then(|()| done(finished.fetch_add(1, Ordering::Relaxed) + 1));
            if let Err(error) = result {
                failed.lock().unwrap().get_or_insert(error);
            }
        }
    };
    let result = std::thread::scope(|scope| {
        // Dropped at the end, also on an error: the threads then finish what
        // they have and stop.
        let frames = frames;
        let mut started = 0;
        let mut take = |readback: &mut ExportReadback| -> Result<(), String> {
            let Some(frame) = readback.wait_next_mapped() else {
                return Ok(());
            };
            let frame = frame.map_err(|e| e.to_string())?;
            if started < threads([frame.width, frame.height], format) {
                std::thread::Builder::new()
                    .name("vision-frames".into())
                    .spawn_scoped(scope, work)
                    .map_err(|e| e.to_string())?;
                started += 1;
            }
            frames.send(frame).map_err(|e| e.to_string())
        };
        for n in order {
            if let Some(error) = failed.lock().unwrap().take() {
                return Err(error);
            }
            let frame = render(renderer, n)?;
            if readback.is_full() {
                take(&mut readback)?;
            }
            readback
                .submit(renderer, &frame, OutputAlpha::Straight, format, n)
                .map_err(|e| e.to_string())?;
        }
        while !readback.is_empty() {
            take(&mut readback)?;
        }
        Ok(())
    });
    result?;
    failed.into_inner().unwrap().map_or(Ok(()), Err)
}

fn encode(path: &Path, frame: ReadFrame) -> Result<(), String> {
    let (depth, data) = if frame.format == ReadbackFormat::Rgba16Float {
        (png::BitDepth::Sixteen, half_to_png16(&frame.data))
    } else {
        (png::BitDepth::Eight, frame.data)
    };
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(depth);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&data).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}

/// Half-float RGBA samples (native endian) as 16-bit PNG samples: clamped to
/// 0–1, big-endian. A plain loop: the generic per-pixel conversion took
/// seconds per HD frame in debug builds.
fn half_to_png16(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for sample in data.as_chunks::<2>().0 {
        let value = half::f16::from_ne_bytes(*sample).to_f32();
        let v = (value.clamp(0., 1.) * 65535. + 0.5) as u16;
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::PrimPath;
    use bae_render::{LayerContent, RenderComp, RenderLayer, RenderRequest};

    fn frame(renderer: &mut Renderer, n: u64) -> Result<RenderedFrame, String> {
        let path = |s: &str| PrimPath::new(s).unwrap();
        let mut comp = RenderComp::new(path("/comps/main"), 4, 4);
        comp.layers.push(RenderLayer::new(
            path("/comps/main/layers/solid"),
            LayerContent::Solid {
                color: [n as f32 / 255., 0., 0., 1.],
                width: 4,
                height: 4,
            },
        ));
        renderer
            .render_frame(&comp, &RenderRequest::full())
            .map_err(|e| e.to_string())
    }

    /// Every frame lands in its own file whatever the order they are drawn
    /// in; an error of a frame or of a file ends the run with that error.
    #[test]
    fn frames_keep_their_files_and_errors_end_the_run() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut renderer = Renderer::new(gpu);
        let dir = tempfile::tempdir().unwrap();
        let order = [5, 6, 7, 8, 9, 10, 11, 4, 3, 2, 1, 0];
        let files = AtomicU64::new(0);
        let done = |n: u64| {
            files.fetch_max(n, Ordering::Relaxed);
            Ok(())
        };
        write(&mut renderer, dir.path(), order, false, frame, done).unwrap();
        assert_eq!(files.into_inner(), 12);
        for n in 0..12 {
            let (w, h, data) = bae_render::png_out::read_rgba8(&frame_path(dir.path(), n)).unwrap();
            assert_eq!((w, h, &data[..4]), (4, 4, &[n as u8, 0, 0, 255][..]));
        }

        let broken = |renderer: &mut Renderer, n| match n {
            6 => Err("no frame".to_owned()),
            n => frame(renderer, n),
        };
        let result = write(&mut renderer, dir.path(), 0..40, true, broken, |_| Ok(()));
        assert_eq!(result, Err("no frame".to_owned()));
        let missing = dir.path().join("missing");
        let result = write(&mut renderer, &missing, 0..40, true, frame, |_| Ok(()));
        assert!(result.is_err());
    }
}

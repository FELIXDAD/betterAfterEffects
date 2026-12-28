//! Pipelined export (ARCHITECTURE §5: GPU→CPU readback during export is
//! asynchronous and does not block rendering): [`export_frames`] renders a
//! comp to PNG / TIFF / EXR sequences or movies ([`ExportSettings`]) for
//! `bae render` and the render queue.
//!
//! [`ExportReadback`] converts each rendered frame into the encoder's pixel
//! format on the GPU (the output pass, into a reused target), copies it into
//! one of a few reused staging buffers and maps it without waiting. The caller
//! keeps rendering; when every staging buffer is busy it collects the oldest
//! frame, waiting only for *that* frame's submission. With bae-media's
//! parallel sequence writer behind it, `bae render` overlaps all stages:
//!
//! ```text
//! evaluators   eval N, eval N+1, eval N+2 (bounded, ordered handoff)
//! main thread          render N ─ convert+copy N ─ collect N−2 (copy out) ─► encoder queue
//! GPU                    … frame N−1 … frame N …
//! encoders     compress + write N−3, N−4, … on every core (bounded queue)
//! ```

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use bae_gpu::transfer::padded_bytes_per_row;
use bae_gpu::{GpuContext, GpuError, wgpu};
use bae_model::{FrameRate, PrimPath, Stage, Time};
use parking_lot::Mutex;

use crate::RenderComp;
use crate::error::RenderError;
use crate::eval::CompEvaluator;
use crate::renderer::{
    OUTPUT_PARAMS_SIZE, OutputAlpha, RenderedFrame, Renderer, output_params_cropped,
};
#[cfg(feature = "media")]
use crate::request::BitDepth;
use crate::request::RenderRequest;
use crate::source::GpuImage;

#[cfg(feature = "media")]
mod audio_blocks;
mod prepare;
mod replaced;
#[cfg(feature = "media")]
use audio_blocks::ExportAudio;
pub use replaced::existing_files;

#[cfg(feature = "media")]
fn export_wav(
    evaluator: &dyn CompEvaluator,
    job: &ExportJob<'_>,
    cancel: Option<&AtomicBool>,
    on_frame: &mut dyn FnMut(&ExportedFrame),
) -> Result<ExportReport, RenderError> {
    let started = Instant::now();
    let mut report = ExportReport::default();
    let mut audio = ExportAudio::new(job, evaluator);
    let io_error = |source: std::io::Error| RenderError::Write {
        path: job.settings.path.clone(),
        source,
    };
    let format = job.settings.audio;
    let pcm = bae_media::pcm::Pcm::from_bits(format.bits).unwrap_or(bae_media::pcm::Pcm::Int16);
    let mut wav = bae_media::wav::WavWriter::create_with(
        &job.settings.path,
        format.rate,
        format.channels.clamp(1, 2),
        pcm,
    )
    .map_err(io_error)?;
    for (index, &(frame, time)) in job.times.iter().enumerate() {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            report.stopped = true;
            return Ok(report);
        }
        audio.frame(index, |samples| {
            wav.write_interleaved(samples).map_err(io_error)
        })?;
        let entry = ExportedFrame {
            index,
            frame,
            time,
            file: job.settings.path.clone(),
            width: 0,
            height: 0,
            eval: Duration::ZERO,
            render: Duration::ZERO,
            draws: 0,
            draw_calls: 0,
        };
        on_frame(&entry);
        report.frames.push(entry);
    }
    if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
        report.stopped = true;
        return Ok(report);
    }
    report.stats.bytes = wav.finish().map_err(io_error)?;
    report.stats.files = 1;
    report.stats.frames = report.frames.len();
    report.stats.wall = started.elapsed();
    Ok(report)
}

/// Staging buffers in flight by default: the GPU works on one frame while the
/// previous one is mapped and the one before is copied out.
pub const READBACK_DEPTH: usize = 3;

/// Pixel layout of read-back frames (rows tightly packed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReadbackFormat {
    /// 8-bit RGBA (PNG, TIFF).
    Rgba8,
    /// 8-bit BGRA (movie encoders).
    Bgra8,
    /// Half-float RGBA (EXR half, 16-bit integer outputs).
    Rgba16Float,
    /// Float RGBA (EXR float, 32-bpc work buffers).
    Rgba32Float,
}

impl ReadbackFormat {
    /// The render target format of the output pass.
    pub fn texture_format(self) -> wgpu::TextureFormat {
        match self {
            ReadbackFormat::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
            ReadbackFormat::Bgra8 => wgpu::TextureFormat::Bgra8Unorm,
            ReadbackFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
            ReadbackFormat::Rgba32Float => wgpu::TextureFormat::Rgba32Float,
        }
    }

    /// Bytes per pixel.
    pub fn bytes_per_pixel(self) -> u32 {
        match self {
            ReadbackFormat::Rgba8 | ReadbackFormat::Bgra8 => 4,
            ReadbackFormat::Rgba16Float => 8,
            ReadbackFormat::Rgba32Float => 16,
        }
    }

    /// Float formats keep colour outside `[0, alpha]` (32-bpc super-whites).
    pub fn is_float(self) -> bool {
        matches!(
            self,
            ReadbackFormat::Rgba16Float | ReadbackFormat::Rgba32Float
        )
    }
}

/// A frame read back by [`ExportReadback`].
#[derive(Debug)]
pub struct ReadFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Layout of [`Self::data`].
    pub format: ReadbackFormat,
    /// How alpha was written.
    pub alpha: OutputAlpha,
    /// Pixels, rows tightly packed.
    pub data: Vec<u8>,
    /// The tag given to [`ExportReadback::submit`] (e.g. the frame index).
    pub tag: u64,
    /// Time the caller waited for the GPU (render, conversion, copy) and the
    /// mapping; zero when the frame was ready.
    pub wait: Duration,
    /// Time copying the pixels out of the staging buffer.
    pub copy: Duration,
}

struct Staging {
    buffer: wgpu::Buffer,
    size: u64,
}

/// A read-back frame still in its mapped staging buffer. [`Self::into_frame`]
/// copies the pixels out, on any thread (the export loop hands this to the
/// encoder thread, keeping the copy off the render thread); the buffer then
/// goes back to its [`ExportReadback`] for reuse.
pub struct MappedFrame {
    staging: Option<Staging>,
    recycle: std::sync::mpsc::Sender<Staging>,
    padded_bytes_per_row: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Layout of the pixels.
    pub format: ReadbackFormat,
    /// How alpha was written.
    pub alpha: OutputAlpha,
    /// The tag given to [`ExportReadback::submit`].
    pub tag: u64,
    /// Time the caller waited for the GPU and the mapping.
    pub wait: Duration,
}

impl std::fmt::Debug for MappedFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MappedFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("tag", &self.tag)
            .finish_non_exhaustive()
    }
}

impl MappedFrame {
    #[cfg(feature = "media")]
    fn write_to(self, encoder: &mut dyn bae_media::Encoder) -> Result<Duration, RenderError> {
        #[cfg(target_os = "macos")]
        {
            let staging = self.staging.as_ref().expect("present until consumed");
            let view = staging
                .buffer
                .get_mapped_range(..)
                .map_err(|e| GpuError::Map(e.to_string()))?;
            if encoder
                .push_mapped_rows(
                    self.format.into(),
                    self.alpha.into(),
                    [self.width, self.height],
                    self.padded_bytes_per_row as usize,
                    &view,
                )
                .map_err(media_error)?
            {
                // The encoder consumed shared Metal storage directly.
                return Ok(Duration::ZERO);
            }
        }
        let frame = self.into_frame()?;
        let elapsed = frame.copy;
        let frame = cpu_frame(frame, encoder.settings());
        encoder.push_frame_owned(frame).map_err(media_error)?;
        Ok(elapsed)
    }

    /// Copies the pixels out (rows tightly packed) and returns the staging
    /// buffer for reuse.
    pub fn into_frame(mut self) -> Result<ReadFrame, RenderError> {
        let staging = self.staging.take().expect("present until consumed");
        let started = Instant::now();
        let unpadded = (self.width * self.format.bytes_per_pixel()) as usize;
        let padded = self.padded_bytes_per_row as usize;
        let rows = self.height as usize;
        let data = staging
            .buffer
            .get_mapped_range(..)
            .map_err(|e| GpuError::Map(e.to_string()))
            .map(|view| {
                let mut data = Vec::with_capacity(unpadded * rows);
                if padded == unpadded {
                    data.extend_from_slice(&view[..unpadded * rows]);
                } else {
                    for row in view.chunks(padded).take(rows) {
                        data.extend_from_slice(&row[..unpadded]);
                    }
                }
                data
            });
        staging.buffer.unmap();
        let _ = self.recycle.send(staging);
        Ok(ReadFrame {
            width: self.width,
            height: self.height,
            format: self.format,
            alpha: self.alpha,
            data: data?,
            tag: self.tag,
            wait: self.wait,
            copy: started.elapsed(),
        })
    }
}

impl Drop for MappedFrame {
    fn drop(&mut self) {
        if let Some(staging) = self.staging.take() {
            staging.buffer.unmap();
            let _ = self.recycle.send(staging);
        }
    }
}

struct InFlight {
    staging: Staging,
    submission: wgpu::SubmissionIndex,
    mapped: Arc<Mutex<Option<Result<(), String>>>>,
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    format: ReadbackFormat,
    alpha: OutputAlpha,
    tag: u64,
}

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    format: ReadbackFormat,
    size: [u32; 2],
}

/// The conversion of `stage`'s rendered frames into output files, as AE's
/// default output module colour settings (Output Profile "Working Space",
/// Convert To Linear Light "On for 32 bpc"): files with integer channels get
/// the working space's curve (a linearized project's linear 0.5 is written
/// as 188 of 255 in sRGB), `float` ones (EXR, 32-bit TIFF) its linear form
/// (sRGB 0.5 is written as 0.2140; with no working space 0.5 to the working
/// gamma, 0.1895). `None` when the buffers already hold the output's values.
pub fn output_color(stage: &Stage, float: bool) -> Option<bae_color::ColorTransform> {
    output_color_in(stage, float, "")
}

/// [`output_color`] into the Output Color Space `chosen` of a project OCIO manages the colours
/// of: a colour space of its configuration, or a display and view (`display/view`). Empty: the
/// working space.
pub fn output_color_in(
    stage: &Stage,
    float: bool,
    chosen: &str,
) -> Option<bae_color::ColorTransform> {
    let working = crate::input::project_working_space(stage);
    if let Some(config) = &working.ocio {
        let config = bae_color::ocio::config(config).ok()?;
        let to = config.into_output(&working.space.as_ref()?.name, chosen);
        return to.filter(|t| !t.is_identity());
    }
    let context = bae_color::ColorContext::new(working);
    let transform = if float {
        context.linear_output_transform()
    } else {
        context.output_transform(&context.default_output_space()?)
    };
    transform.ok().filter(|t| !t.is_identity())
}

/// Asynchronous readback of rendered frames for export, with reused output
/// targets and staging buffers. Frames come out in submission order.
pub struct ExportReadback {
    gpu: Arc<GpuContext>,
    depth: usize,
    free: Vec<Staging>,
    /// Buffers coming back from [`MappedFrame`]s (possibly other threads).
    recycle: std::sync::mpsc::Sender<Staging>,
    recycled: std::sync::mpsc::Receiver<Staging>,
    in_flight: VecDeque<InFlight>,
    target: Option<Target>,
    uniform: wgpu::Buffer,
    params: Option<[u8; OUTPUT_PARAMS_SIZE as usize]>,
    /// Output Module Resize and Crop ([`Self::set_geometry`]).
    resize: Option<ExportResize>,
    crop: [i32; 4],
    resampler: Option<Resampler>,
    /// [`Self::set_output_color`].
    color: Option<OutputColor>,
}

/// Frames converted from the buffers' colour space to the output's.
struct OutputColor {
    prepared: crate::color_pass::Prepared,
    passes: Arc<crate::color_pass::ColorPasses>,
    /// The converted frame (reused while frames keep their size).
    target: Option<GpuImage>,
}

impl OutputColor {
    /// `image` in the output's colour space, for a file of `output` pixels.
    fn convert(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        image: &GpuImage,
        output: wgpu::TextureFormat,
    ) -> GpuImage {
        use wgpu::TextureFormat::{Rgba8Unorm, Rgba16Float, Rgba32Float};
        let [w, h] = image.texel_size();
        // Linear light in whole numbers would lose the dark colours.
        let format = match image.texture.format() {
            Rgba8Unorm if matches!(output, Rgba16Float | Rgba32Float) => Rgba16Float,
            format => format,
        };
        if !self
            .target
            .as_ref()
            .is_some_and(|t| t.texture_size() == [w, h] && t.texture.format() == format)
        {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bae-render.export.color"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.target = Some(GpuImage::new(
                texture,
                view,
                image.rect,
                image.alpha,
                image.pixel_scale,
            ));
        }
        let mut out = self.target.clone().expect("just made");
        out.rect = image.rect;
        out.alpha = image.alpha;
        out.pixel_scale = image.pixel_scale;
        self.passes
            .convert_into(device, encoder, image, &out, &self.prepared);
        out
    }
}

impl std::fmt::Debug for ExportReadback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportReadback")
            .field("depth", &self.depth)
            .field("in_flight", &self.in_flight.len())
            .finish_non_exhaustive()
    }
}

impl ExportReadback {
    /// A readback keeping up to `depth` (at least 1) frames in flight
    /// ([`READBACK_DEPTH`] is a good default).
    pub fn new(gpu: Arc<GpuContext>, depth: usize) -> Self {
        let uniform = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("bae-render.export.output"),
            size: OUTPUT_PARAMS_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (recycle, recycled) = std::sync::mpsc::channel();
        Self {
            gpu,
            depth: depth.max(1),
            free: Vec::new(),
            recycle,
            recycled,
            in_flight: VecDeque::new(),
            target: None,
            uniform,
            params: None,
            resize: None,
            crop: [0; 4],
            resampler: None,
            color: None,
        }
    }

    /// Frames are converted with `transform` from the buffers' colour space
    /// to the output's (`None`: written as they are).
    pub fn set_output_color(&mut self, transform: Option<&bae_color::ColorTransform>) {
        self.color = transform.map(|t| OutputColor {
            prepared: crate::color_pass::Prepared::new(self.gpu.device(), self.gpu.queue(), t),
            passes: crate::gpu::Shared::get(&self.gpu).input_color.clone(),
            target: None,
        });
    }

    /// Frames are scaled to `resize` (when set), then `crop` ([top, left,
    /// bottom, right] pixels; negative values add transparent ones) is taken
    /// off, as AE's Output Module Resize and Crop.
    pub fn set_geometry(&mut self, resize: Option<ExportResize>, crop: [i32; 4]) {
        self.resize = resize;
        self.crop = crop;
    }

    /// Frames submitted and not yet collected.
    pub fn len(&self) -> usize {
        self.in_flight.len()
    }

    /// `true` when nothing is in flight.
    pub fn is_empty(&self) -> bool {
        self.in_flight.is_empty()
    }

    /// `true` when `depth` frames are in flight on the GPU: collect one before
    /// the next [`Self::submit`]. (Frames collected as [`MappedFrame`]s hold
    /// their buffer until copied out; more buffers are made meanwhile.)
    pub fn is_full(&self) -> bool {
        self.in_flight.len() >= self.depth
    }

    /// Converts `frame` to `format` with `alpha` on the GPU and starts copying
    /// it to the CPU. Returns without waiting; `frame` may be dropped (the GPU
    /// orders the copy before any later reuse of its texture).
    ///
    /// Where the graphics card has no memory for it, nothing is started: the buffer the
    /// pixels go to may be that of an earlier frame, and would be written as this one.
    pub fn submit(
        &mut self,
        renderer: &mut Renderer,
        frame: &RenderedFrame,
        alpha: OutputAlpha,
        format: ReadbackFormat,
        tag: u64,
    ) -> Result<(), RenderError> {
        let device = self.gpu.device();
        let faults = bae_gpu::Faults::begin();
        let rendered = frame.image.texel_size();
        let resize = self
            .resize
            .filter(|r| r.size != rendered && r.size[0] > 0 && r.size[1] > 0);
        let [sw, sh] = resize.map_or(rendered, |r| r.size);
        let [top, left, bottom, right] = self.crop.map(i64::from);
        let w = (i64::from(sw) - left - right).clamp(1, 1 << 15) as u32;
        let h = (i64::from(sh) - top - bottom).clamp(1, 1 << 15) as u32;
        if !self
            .target
            .as_ref()
            .is_some_and(|t| t.format == format && t.size == [w, h])
        {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bae-render.export.output"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: format.texture_format(),
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.target = Some(Target {
                texture,
                view,
                format,
                size: [w, h],
            });
        }
        // Ordered before this submission, after the earlier ones that read it.
        let params = output_params_cropped(
            alpha,
            format.is_float(),
            [self.crop[1], self.crop[0]],
            [sw, sh],
        );
        if self.params != Some(params) {
            self.gpu.queue().write_buffer(&self.uniform, 0, &params);
            self.params = Some(params);
        }

        let padded = padded_bytes_per_row(w * format.bytes_per_pixel());
        let size = u64::from(padded) * u64::from(h);
        self.free.extend(self.recycled.try_iter());
        let staging = match self.free.iter().position(|s| s.size == size) {
            Some(i) => self.free.swap_remove(i),
            None => Staging {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("bae-render.export.staging"),
                    size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                size,
            },
        };
        // Buffers of another size are not coming back.
        self.free.retain(|s| s.size == size);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae-render.export"),
        });
        let image = match resize {
            Some(r) => {
                let key = (frame.image.texture.format(), rendered, r);
                if self.resampler.as_ref().is_none_or(|s| s.key != key) {
                    self.resampler = Some(Resampler::new(&self.gpu, key));
                }
                let resampler = self.resampler.as_ref().expect("just made");
                resampler.record(device, &mut encoder, &frame.image)
            }
            None => frame.image.clone(),
        };
        let image = match &mut self.color {
            Some(color) => color.convert(device, &mut encoder, &image, format.texture_format()),
            None => image,
        };
        let target = self.target.as_ref().expect("just ensured");
        renderer.record_output(
            &mut encoder,
            &image,
            &target.view,
            format.texture_format(),
            &self.uniform,
        );
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let submission = self.gpu.queue().submit([encoder.finish()]);
        crate::testing::refuse_output_memory();
        if faults.any() {
            // None of what was made for it is kept.
            self.target = None;
            self.params = None;
            self.resampler = None;
            if let Some(color) = &mut self.color {
                color.target = None;
            }
            self.free.clear();
            return Err(crate::renderer::no_memory());
        }
        let mapped: Arc<Mutex<Option<Result<(), String>>>> = Arc::default();
        let callback = mapped.clone();
        staging
            .buffer
            .map_async(wgpu::MapMode::Read, .., move |result| {
                *callback.lock() = Some(result.map_err(|e| e.to_string()));
            });
        self.in_flight.push_back(InFlight {
            staging,
            submission,
            mapped,
            width: w,
            height: h,
            padded_bytes_per_row: padded,
            format,
            alpha,
            tag,
        });
        Ok(())
    }

    /// The oldest frame if its copy has finished (polls the device without
    /// blocking), copied out.
    pub fn try_next(&mut self) -> Option<Result<ReadFrame, RenderError>> {
        Some(self.try_next_mapped()?.and_then(MappedFrame::into_frame))
    }

    /// The oldest frame, waiting for its submission only (later frames keep
    /// the GPU busy meanwhile), copied out.
    pub fn wait_next(&mut self) -> Option<Result<ReadFrame, RenderError>> {
        Some(self.wait_next_mapped()?.and_then(MappedFrame::into_frame))
    }

    /// Like [`Self::try_next`], but leaves the pixels in the staging buffer.
    pub fn try_next_mapped(&mut self) -> Option<Result<MappedFrame, RenderError>> {
        let front = self.in_flight.front()?;
        if front.mapped.lock().is_none() {
            let _ = self.gpu.device().poll(wgpu::PollType::Poll);
            if front.mapped.lock().is_none() {
                return None;
            }
        }
        let item = self.in_flight.pop_front()?;
        Some(self.mapped(item, Duration::ZERO))
    }

    /// Like [`Self::wait_next`], but leaves the pixels in the staging buffer.
    pub fn wait_next_mapped(&mut self) -> Option<Result<MappedFrame, RenderError>> {
        let item = self.in_flight.pop_front()?;
        let started = Instant::now();
        // Not `poll(Wait)`: that holds the device lock the UI's presents need
        // for the whole frame (see `GpuContext::wait_until`).
        let _ = &item.submission;
        if let Err(error) = self.gpu.wait_until(|| item.mapped.lock().is_some()) {
            return Some(Err(error.into()));
        }
        Some(self.mapped(item, started.elapsed()))
    }

    fn mapped(&self, item: InFlight, wait: Duration) -> Result<MappedFrame, RenderError> {
        let status = item.mapped.lock().take().expect("collected after mapping");
        // A failed mapping leaves the buffer unmapped; it is dropped.
        status.map_err(GpuError::Map)?;
        Ok(MappedFrame {
            staging: Some(item.staging),
            recycle: self.recycle.clone(),
            padded_bytes_per_row: item.padded_bytes_per_row,
            width: item.width,
            height: item.height,
            format: item.format,
            alpha: item.alpha,
            tag: item.tag,
            wait,
        })
    }
}

/// An encoder (bae-media) on its own thread behind a short bounded queue, so
/// the render loop never runs encoder code: frames arrive still in their
/// staging buffers and are copied out here, a movie encoder works on frame N
/// while the GPU renders N+1, and image sequences dispatch to their writer
/// threads from here.
#[cfg(feature = "media")]
pub(crate) struct EncoderThread {
    sender: Option<std::sync::mpsc::SyncSender<MappedFrame>>,
    handle: Option<std::thread::JoinHandle<Result<EncoderOutput, RenderError>>>,
}

/// Preferences ▸ Output ▸ Segment Video-Only Movies At
/// ([`ExportSettings::segment_bytes`]): when the movie's file is full, the
/// next one's encoder.
#[cfg(feature = "media")]
struct Segments {
    limit: u64,
    encoders: bae_media::MediaEncoders,
    /// The first file's settings.
    settings: bae_media::EncodeSettings,
    /// Number of the next file (AE starts at 2: `name (2).mov`).
    next: u32,
}

#[cfg(feature = "media")]
impl Segments {
    /// The next file's encoder when `current` has frames and its file has
    /// reached the limit (a frame is never split, as in AE).
    fn next_after(
        &mut self,
        current: &dyn bae_media::Encoder,
    ) -> Option<Result<Box<dyn bae_media::Encoder>, RenderError>> {
        if current.frames_written() == 0 || current.bytes_written() < self.limit {
            return None;
        }
        let first = &self.settings.path;
        let stem = first.file_stem().unwrap_or_default().to_string_lossy();
        let mut name = format!("{stem} ({})", self.next);
        if let Some(ext) = first.extension() {
            name.push('.');
            name.push_str(&ext.to_string_lossy());
        }
        self.next += 1;
        // The next file goes on where this one stops.
        let done = current.frames_written();
        let rate = self.settings.frame_rate;
        if let Some(start) = &mut self.settings.start_timecode {
            let frame = start.to_frame_number(rate) + done;
            *start = bae_media::time::Timecode::from_frame_number(frame, rate, start.drop_frame);
        }
        self.settings.frames = self.settings.frames.map(|n| n.saturating_sub(done));
        let settings = bae_media::EncodeSettings {
            path: first.with_file_name(name),
            ..self.settings.clone()
        };
        Some(self.encoders.create(&settings).map_err(media_error))
    }
}

/// `later` written after `earlier` (the files of a segmented movie).
#[cfg(feature = "media")]
fn merged(
    earlier: Option<bae_media::EncodeOutput>,
    mut later: bae_media::EncodeOutput,
) -> bae_media::EncodeOutput {
    let Some(mut out) = earlier else {
        return later;
    };
    out.files.append(&mut later.files);
    out.frames += later.frames;
    out.stats.encode += later.stats.encode;
    out.stats.write += later.stats.write;
    out.stats.bytes += later.stats.bytes;
    out
}

/// What the encoder thread did.
#[cfg(feature = "media")]
pub(crate) struct EncoderOutput {
    pub output: bae_media::EncodeOutput,
    /// Copying frames out of staging buffers.
    pub copy: Duration,
}

#[cfg(feature = "media")]
impl EncoderThread {
    /// Frames queued ahead of the encoder thread.
    const QUEUE: usize = 2;

    /// Frames that were written stay written when the export stops or fails
    /// (AE keeps the frames rendered before Stop): on an error the encoder is
    /// finished, not aborted, so complete files are kept.
    /// An error when the system has no thread to give (the export fails;
    /// release builds abort on a panic).
    fn spawn(
        mut encoder: Box<dyn bae_media::Encoder>,
        mut audio: Option<ExportAudio>,
        mut segments: Option<Segments>,
    ) -> Result<Self, RenderError> {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<MappedFrame>(Self::QUEUE);
        let handle = std::thread::Builder::new()
            .name("bae-render.encode".into())
            .spawn(move || {
                let mut copy = Duration::ZERO;
                let mut written: Option<bae_media::EncodeOutput> = None;
                for (index, mapped) in receiver.iter().enumerate() {
                    // A full movie segment: the frame starts the next file.
                    if let Some(next) = segments.as_mut().and_then(|s| s.next_after(&*encoder)) {
                        let full = std::mem::replace(&mut encoder, next?);
                        let done = full.finish().map_err(media_error)?;
                        written = Some(merged(written, done));
                    }
                    // The audio leads the video it accompanies (#793).
                    let pushed = match &mut audio {
                        Some(track) => track.push_ahead_of(index, &mut *encoder),
                        None => Ok(()),
                    }
                    .and_then(|()| mapped.write_to(&mut *encoder))
                    .map(|elapsed| copy += elapsed);
                    if let Err(error) = pushed {
                        // Wait for the frames before this one; keep them.
                        let _ = encoder.finish();
                        return Err(error);
                    }
                }
                let output = merged(written, encoder.finish().map_err(media_error)?);
                Ok(EncoderOutput { output, copy })
            })
            .map_err(|e| RenderError::Other(format!("cannot start the encoder thread: {e}")))?;
        Ok(Self {
            sender: Some(sender),
            handle: Some(handle),
        })
    }

    /// Queues a frame (blocks while the encoder is behind). After an encoder
    /// error, returns that error.
    pub(crate) fn push(&mut self, frame: MappedFrame) -> Result<(), RenderError> {
        let sender = self.sender.as_ref().expect("open until finish");
        if sender.send(frame).is_ok() {
            return Ok(());
        }
        // The thread stopped on an error: report it.
        self.sender = None;
        Err(self
            .join()
            .err()
            .unwrap_or_else(|| RenderError::Other("encoder stopped".into())))
    }

    /// Waits for every queued frame to be written.
    pub(crate) fn finish(mut self) -> Result<EncoderOutput, RenderError> {
        self.sender = None;
        self.join()
    }

    /// Stops after an error: waits for the queued frames, keeps what was
    /// written.
    pub(crate) fn close(mut self) {
        self.sender = None;
        let _ = self.join();
    }

    fn join(&mut self) -> Result<EncoderOutput, RenderError> {
        let handle = self
            .handle
            .take()
            .ok_or_else(|| RenderError::Other("encoder already finished".into()))?;
        handle
            .join()
            .unwrap_or_else(|_| Err(RenderError::Other("encoder thread panicked".into())))
    }
}

#[cfg(feature = "media")]
impl Drop for EncoderThread {
    fn drop(&mut self) {
        if self.handle.is_some() {
            self.sender = None;
            let _ = self.join();
        }
    }
}

// ---- output settings ----------------------------------------------------------

/// Output format of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExportFormat {
    /// PNG sequence (8 or 16 bit).
    #[default]
    Png,
    /// TIFF sequence (8 or 16 bit; uncompressed by default, as AE).
    Tiff,
    /// JPEG sequence (8 bit, no alpha).
    Jpeg,
    /// OpenEXR sequence (half or float, premultiplied).
    Exr,
    /// Stereo 48 kHz PCM WAV.
    Wav,
    /// H.264 movie.
    H264,
    /// HEVC movie.
    Hevc,
    /// H.264 in a QuickTime container.
    QuickTimeH264,
    /// HEVC in a QuickTime container.
    QuickTimeHevc,
    /// Standard ProRes 422 movie.
    ProRes422,
    /// ProRes 422 HQ movie (macOS).
    ProRes,
    /// ProRes 4444 movie with alpha (macOS).
    ProRes4444,
    /// Apple Animation in a QuickTime container (AE's "Lossless" output
    /// modules; every platform).
    QuickTimeAnimation,
}

/// The quality JPEG files are written with when none is given.
#[cfg_attr(not(feature = "media"), allow(dead_code))]
const JPEG_QUALITY: u8 = 90;

impl ExportFormat {
    /// Names accepted by [`Self::parse`] (`bae render --format`).
    pub const NAMES: [&'static str; 13] = [
        "png",
        "tiff",
        "jpeg",
        "exr",
        "h264",
        "hevc",
        "mov-h264",
        "mov-hevc",
        "prores422",
        "prores",
        "prores4444",
        "mov-animation",
        "wav",
    ];

    /// From a name in [`Self::NAMES`] or a file extension.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "wav" => Self::Wav,
            "png" => Self::Png,
            "tiff" | "tif" => Self::Tiff,
            "jpeg" | "jpg" => Self::Jpeg,
            "exr" => Self::Exr,
            "h264" | "mp4" => Self::H264,
            "hevc" => Self::Hevc,
            "mov-h264" => Self::QuickTimeH264,
            "mov-hevc" => Self::QuickTimeHevc,
            "prores422" => Self::ProRes422,
            "prores" | "mov" => Self::ProRes,
            "prores4444" => Self::ProRes4444,
            "mov-animation" => Self::QuickTimeAnimation,
            _ => return None,
        })
    }

    /// From an output file's extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        Self::parse(&ext)
    }

    /// The name in [`Self::NAMES`].
    pub fn name(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Png => "png",
            Self::Tiff => "tiff",
            Self::Jpeg => "jpeg",
            Self::Exr => "exr",
            Self::H264 => "h264",
            Self::Hevc => "hevc",
            Self::QuickTimeH264 => "mov-h264",
            Self::QuickTimeHevc => "mov-hevc",
            Self::ProRes422 => "prores422",
            Self::ProRes => "prores",
            Self::ProRes4444 => "prores4444",
            Self::QuickTimeAnimation => "mov-animation",
        }
    }

    /// File extension.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Png => "png",
            Self::Tiff => "tif",
            Self::Jpeg => "jpg",
            Self::Exr => "exr",
            Self::H264 | Self::Hevc => "mp4",
            Self::ProRes
            | Self::ProRes422
            | Self::ProRes4444
            | Self::QuickTimeH264
            | Self::QuickTimeHevc
            | Self::QuickTimeAnimation => "mov",
        }
    }

    /// Whether the output can carry alpha (the output module offers RGB +
    /// Alpha). MP4 cannot: AE 26's H.264 output is RGB only (measured), and
    /// AVFoundation puts HEVC with alpha only into QuickTime movies.
    pub fn carries_alpha(self) -> bool {
        match self {
            #[cfg(feature = "media")]
            Self::QuickTimeHevc => bae_media::VideoCodec::Hevc.supports_alpha(),
            // Without the media feature nothing writes movies.
            #[cfg(not(feature = "media"))]
            Self::QuickTimeHevc => false,
            Self::Wav
            | Self::Jpeg
            | Self::H264
            | Self::Hevc
            | Self::QuickTimeH264
            | Self::ProRes422
            | Self::ProRes => false,
            _ => true,
        }
    }

    /// The output module writes a QuickTime container.
    pub fn is_quicktime(self) -> bool {
        self.extension() == "mov"
    }

    /// One file per frame.
    pub fn is_image(self) -> bool {
        matches!(self, Self::Png | Self::Tiff | Self::Jpeg | Self::Exr)
    }

    /// The compression used when none is given.
    pub fn default_compression(self) -> &'static str {
        match self {
            Self::Png => "fast",
            Self::Tiff => "none",
            Self::Jpeg => "90",
            Self::Exr => "zip",
            _ => "default",
        }
    }
}

/// Output Module Resize: frames scaled to `size` before Crop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExportResize {
    /// Output size in pixels.
    pub size: [u32; 2],
    /// Resize Quality High (AE's bicubic, filtered when shrinking) or Low
    /// (bilinear).
    pub high_quality: bool,
}

/// One axis at a time, scales a premultiplied working image on the GPU
/// (`gpu/resample.wgsl`) into two reused textures.
struct Resampler {
    /// Texture format, rendered size, resize.
    key: (wgpu::TextureFormat, [u32; 2], ExportResize),
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    across: wgpu::Buffer,
    down: wgpu::Buffer,
    /// Scaled across: new width, rendered height.
    mid: GpuImage,
    out: GpuImage,
}

impl Resampler {
    fn new(gpu: &GpuContext, key: (wgpu::TextureFormat, [u32; 2], ExportResize)) -> Self {
        let device = gpu.device();
        let (format, [sw, sh], resize) = key;
        let [dw, dh] = resize.size;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.export.resample"),
            source: wgpu::ShaderSource::Wgsl(crate::packed::wgsl!("gpu/resample.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.export.resample"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.export.resample"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bae-render.export.resample"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_resample"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let params = |src: [u32; 2], axis: u32, scale: f32| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bae-render.export.resample"),
                size: 32,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut bytes = [0u8; 32];
            bytes[0..4].copy_from_slice(&(src[0] as i32).to_ne_bytes());
            bytes[4..8].copy_from_slice(&(src[1] as i32).to_ne_bytes());
            bytes[8..12].copy_from_slice(&axis.to_ne_bytes());
            bytes[12..16].copy_from_slice(&u32::from(resize.high_quality).to_ne_bytes());
            bytes[16..20].copy_from_slice(&scale.to_ne_bytes());
            gpu.queue().write_buffer(&buffer, 0, &bytes);
            buffer
        };
        let across = params([sw, sh], 0, sw as f32 / dw.max(1) as f32);
        let down = params([dw, sh], 1, sh as f32 / dh.max(1) as f32);
        let texture = |size: [u32; 2]| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bae-render.export.resample"),
                size: wgpu::Extent3d {
                    width: size[0].max(1),
                    height: size[1].max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            GpuImage::from_texture(texture, crate::source::ImageAlpha::Premultiplied)
        };
        Self {
            key,
            pipeline,
            layout,
            across,
            down,
            mid: texture([dw, sh]),
            out: texture([dw, dh]),
        }
    }

    /// Records the two passes scaling `source`; returns the scaled image.
    fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &GpuImage,
    ) -> GpuImage {
        self.pass(device, encoder, &source.view, &self.mid, &self.across);
        self.pass(device, encoder, &self.mid.view, &self.out, &self.down);
        self.out.clone()
    }

    fn pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        input: &wgpu::TextureView,
        target: &GpuImage,
        params: &wgpu::Buffer,
    ) {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.export.resample"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(input),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae-render.export.resample"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// AE's Output Audio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AudioOutput {
    /// Always a sound track (silent when the comp has no audio).
    On,
    /// A sound track when the comp has audio.
    #[default]
    Auto,
    Off,
}

/// The sound an export writes (AE's Output Audio, sample rate, bit depth and
/// channels).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExportAudioFormat {
    pub output: AudioOutput,
    /// Samples per second.
    pub rate: u32,
    /// 8, 16, 24 or 32 (float) bits for uncompressed sound; AAC ignores it.
    pub bits: u16,
    /// 1 (mono: left and right mixed down) or 2.
    pub channels: u16,
}

impl Default for ExportAudioFormat {
    /// AE's: 48 kHz, 16 Bit, Stereo, Auto.
    fn default() -> Self {
        Self {
            output: AudioOutput::Auto,
            rate: 48_000,
            bits: 16,
            channels: 2,
        }
    }
}

/// How an export writes alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExportAlpha {
    /// RGB + straight alpha (EXR: premultiplied, which EXR requires).
    #[default]
    Straight,
    /// RGB + premultiplied alpha.
    Premultiplied,
    /// RGB over the comp background, no alpha (always for codecs without
    /// alpha, like AE's "RGB" output).
    Background,
    /// Straight colour, no alpha (AE's RGB output with Straight (Unmatted)
    /// colour): edges keep their full colour.
    Unmatted,
    /// The alpha channel as an opaque grey image (AE's "Alpha" channels).
    AlphaOnly,
}

impl ExportAlpha {
    /// The output pass's alpha for a comp with `background` (straight RGBA).
    pub fn output(self, background: [f32; 4]) -> OutputAlpha {
        match self {
            ExportAlpha::Straight => OutputAlpha::Straight,
            ExportAlpha::Premultiplied => OutputAlpha::Premultiplied,
            ExportAlpha::Background => {
                OutputAlpha::Over([background[0], background[1], background[2]])
            }
            ExportAlpha::Unmatted => OutputAlpha::Unmatted,
            ExportAlpha::AlphaOnly => OutputAlpha::AlphaGray,
        }
    }
}

/// What an export writes and how (AE's output module).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportSettings {
    /// Format.
    pub format: ExportFormat,
    /// Output file; for sequences a pattern whose first run of `#` in the file
    /// name is the frame number (`out_####.png`, AE's `out_[####].png`), else
    /// `_####` is added.
    pub path: PathBuf,
    /// Format-specific compression: png `none | fastest | fast | balanced |
    /// high | 0-9`, tiff `none | lzw | deflate`, jpeg its quality `1-100`, exr `none | rle | zips | zip |
    /// piz | pxr24 | b44 | b44a | dwaa | dwab`. `None`:
    /// [`ExportFormat::default_compression`].
    pub compression: Option<String>,
    /// Bits per channel: png 8 or 16, tiff 8, 16 or 32 (float), exr 16 or
    /// 32. `None`: 8, EXR 16 (32 for 32-bpc projects).
    pub bits: Option<u8>,
    /// Number of the first file of an image sequence, the next ones counting
    /// up from it; `None`: the comp frame number (AE's Use Comp Frame
    /// Number).
    pub start_number: Option<i64>,
    /// Output Color Space ([`output_color_in`]); empty: the working space.
    pub color_space: String,
    /// Encoder threads for image sequences; `None`: one per core.
    pub threads: Option<usize>,
    /// Maximum number of GPU frames awaiting readback.
    pub frames_in_flight: usize,
    /// Alpha.
    pub alpha: ExportAlpha,
    /// Movies: average bit rate in bits per second (AE's H.264 "target
    /// bitrate"); `None`: the encoder's default. Ignored for image sequences.
    pub bit_rate: Option<u64>,
    /// H.264 / HEVC with a `bit_rate`: AE's Bitrate Encoding ▸ CBR, the
    /// rate held all the time, instead of VBR, 1 pass (the average).
    pub constant_bit_rate: bool,
    /// Write uncompressed audio to QuickTime instead of AAC.
    pub pcm_audio: bool,
    /// Sound: output, rate, bits and channels.
    pub audio: ExportAudioFormat,
    /// Output Module Resize.
    pub resize: Option<ExportResize>,
    /// Output Module Crop: pixels taken off the top, left, bottom and right
    /// of the (resized) frame; negative values add transparent pixels.
    pub crop: [i32; 4],
    /// Duration mixed at a time for movie sound and standalone WAV.
    pub audio_block: Time,
    /// ProRes in the media engine where there is one (Preferences ▸ Export
    /// ▸ Enable Hardware Accelerated Encoding for ProRes).
    pub hardware_prores: bool,
    /// Preferences ▸ Output ▸ Segment Video-Only Movies At: a movie without
    /// sound goes on in a new file once its file reaches this many bytes
    /// (AE's names: `name.mov`, `name (2).mov`, `name (3).mov` …). Movies
    /// with sound are not split (AE).
    pub segment_bytes: Option<u64>,
    /// Stop with an error at a frame whose footage is there but cannot be
    /// read ([`RenderError::UnreadableFootage`]). Off, its colour bars are
    /// written and [`ExportReport::failed_footage`] says so, as it always
    /// does for footage that is missing.
    pub stop_at_unreadable: bool,
}

impl ExportSettings {
    /// Settings with defaults for `format` writing to `path`.
    pub fn new(format: ExportFormat, path: impl Into<PathBuf>) -> Self {
        Self {
            format,
            path: path.into(),
            compression: None,
            bits: None,
            start_number: None,
            color_space: String::new(),
            threads: None,
            frames_in_flight: READBACK_DEPTH,
            alpha: ExportAlpha::default(),
            bit_rate: None,
            constant_bit_rate: false,
            pcm_audio: format.is_quicktime(),
            audio: ExportAudioFormat {
                output: if format == ExportFormat::Wav {
                    AudioOutput::On
                } else {
                    AudioOutput::Auto
                },
                ..ExportAudioFormat::default()
            },
            resize: None,
            crop: [0; 4],
            audio_block: Time::ONE_SECOND,
            hardware_prores: false,
            segment_bytes: None,
            stop_at_unreadable: false,
        }
    }

    /// The crop applied to frames rendered at `rendered` pixels: the output
    /// module's, and for H.264 and HEVC, which need even sizes, the last
    /// column or row of an odd one (AE writes 641 × 359 as 640 × 358).
    fn final_crop(&self, rendered: [u32; 2]) -> [i32; 4] {
        let [w, h] = self.resize.map_or(rendered, |r| r.size);
        let [top, left, mut bottom, mut right] = self.crop;
        if matches!(
            self.format,
            ExportFormat::H264
                | ExportFormat::Hevc
                | ExportFormat::QuickTimeH264
                | ExportFormat::QuickTimeHevc
        ) {
            let odd = |size: u32, crop: [i32; 2]| {
                let left = i64::from(size) - i64::from(crop[0]) - i64::from(crop[1]);
                i32::from(left > 1 && left % 2 == 1)
            };
            bottom += odd(h, [top, bottom]);
            right += odd(w, [left, right]);
        }
        [top, left, bottom, right]
    }

    /// The size written for frames rendered at `rendered` pixels: resized,
    /// then cropped (AE's Final Size); `None` when the crop leaves nothing.
    pub fn final_size(&self, rendered: [u32; 2]) -> Option<[u32; 2]> {
        let [w, h] = self.resize.map_or(rendered, |r| r.size);
        let [top, left, bottom, right] = self.final_crop(rendered).map(i64::from);
        let w = i64::from(w) - left - right;
        let h = i64::from(h) - top - bottom;
        let ok = |v: i64| (1..=1 << 15).contains(&v);
        (ok(w) && ok(h)).then_some([w as u32, h as u32])
    }

    /// Checks the options (before any rendering).
    pub fn validate(&self, rate: FrameRate, request: &RenderRequest) -> Result<(), RenderError> {
        #[cfg(feature = "media")]
        {
            let pcm = |bits: u16| bae_media::pcm::Pcm::from_bits(bits).is_some();
            if self.format == ExportFormat::Wav {
                if self.bits.is_some_and(|b| !pcm(u16::from(b)))
                    || !pcm(self.audio.bits)
                    || !(1..=2).contains(&self.audio.channels)
                    || self.audio.rate == 0
                    || self
                        .compression
                        .as_deref()
                        .is_some_and(|c| !matches!(c, "none" | "default"))
                {
                    return Err(RenderError::Other(
                        "WAV is mono or stereo 8, 16, 24 or 32-bit uncompressed PCM".into(),
                    ));
                }
                return Ok(());
            }
            encode_settings(
                self,
                request.depth == BitDepth::Float32,
                &explicit_pattern(&self.path),
                [2, 2],
                rate,
                0,
            )
            .map(|_| ())
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = (rate, request);
            if self.format == ExportFormat::Png
                && self.compression.as_deref().is_none_or(|c| c == "fast")
                && self.bits.is_none_or(|b| b == 8)
            {
                Ok(())
            } else {
                Err(RenderError::Other(
                    "this build writes 8-bit PNG only (bae-render without the `media` feature)"
                        .into(),
                ))
            }
        }
    }
}

/// Replaces the first run of `#` in the file name with the zero-padded frame
/// number (AE's `[####]` loses its brackets), or appends `_NNNN` before the
/// extension when there is none. Same naming as bae-media's sequence writer.
pub fn frame_file(pattern: &Path, frame: i64) -> PathBuf {
    let name = pattern
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let number = |width: usize| {
        if frame < 0 {
            format!("-{:0width$}", frame.unsigned_abs())
        } else {
            format!("{frame:0width$}")
        }
    };
    if let Some(start) = name.find('#') {
        let end = start + name[start..].chars().take_while(|&c| c == '#').count();
        let (mut prefix, mut suffix) = (&name[..start], &name[end..]);
        if prefix.ends_with('[') && suffix.starts_with(']') {
            prefix = &prefix[..prefix.len() - 1];
            suffix = &suffix[1..];
        }
        return pattern.with_file_name(format!("{prefix}{}{suffix}", number(end - start)));
    }
    let stem = pattern
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = pattern
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "png".into());
    pattern.with_file_name(format!("{stem}_{}.{ext}", number(4)))
}

/// The file name has a run of `#` (`name_####.png`, `name_[####].png`): it
/// names numbered frames, even when only one frame is rendered (AE).
pub fn has_frame_run(pattern: &Path) -> bool {
    pattern
        .file_name()
        .is_some_and(|n| n.to_string_lossy().contains('#'))
}

/// `pattern` with an explicit `####` run when its file name has none, so
/// bae-media numbers files exactly like [`frame_file`].
#[cfg_attr(not(feature = "media"), allow(dead_code))]
pub fn explicit_pattern(pattern: &Path) -> PathBuf {
    if has_frame_run(pattern) {
        return pattern.to_owned();
    }
    let stem = pattern
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = pattern
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "png".into());
    pattern.with_file_name(format!("{stem}_####.{ext}"))
}

/// Encoders available to an export (bae-media's, or nothing without it).
#[cfg(feature = "media")]
pub type Encoders = bae_media::MediaEncoders;
/// Encoders available to an export (bae-media's, or nothing without it).
#[cfg(not(feature = "media"))]
pub type Encoders = ();

/// A bae-media error as a render error: failed writes keep their I/O error
/// ([`RenderError::Write`]), everything else its message.
#[cfg(feature = "media")]
fn media_error(error: bae_media::MediaError) -> RenderError {
    match error {
        bae_media::MediaError::Write { path, source } => RenderError::Write { path, source },
        bae_media::MediaError::Unanswered { path } => RenderError::Unanswered { path },
        bae_media::MediaError::EncodeSize {
            codec,
            width,
            height,
        } => RenderError::EncodeSize {
            codec,
            size: [width, height],
        },
        error => RenderError::Other(error.to_string()),
    }
}

/// bae-media encoder settings for `settings` writing `size` frames to `path`.
#[cfg(feature = "media")]
fn encode_settings(
    settings: &ExportSettings,
    float_project: bool,
    path: &Path,
    size: [u32; 2],
    rate: FrameRate,
    start_number: i64,
) -> Result<bae_media::EncodeSettings, RenderError> {
    use bae_media::{
        AlphaMode, EncodeSettings, ExrCompression, PngCompression, ProResProfile, TiffCompression,
        VideoCodec,
    };
    let level = settings.compression.as_deref();
    let bad = |what: &str| {
        RenderError::Other(format!(
            "bad compression `{}` for {what}",
            level.unwrap_or("")
        ))
    };
    let format = settings.format;
    let codec = match format {
        ExportFormat::Wav => return Err(RenderError::Other("WAV uses the audio encoder".into())),
        ExportFormat::Png => VideoCodec::Png,
        ExportFormat::Tiff => VideoCodec::Tiff(match level {
            None | Some("none") => TiffCompression::None,
            Some("lzw") => TiffCompression::Lzw,
            Some("deflate" | "zip") => TiffCompression::Deflate,
            Some(_) => return Err(bad("tiff (none | lzw | deflate)")),
        }),
        ExportFormat::Jpeg => VideoCodec::Jpeg(
            level
                .map_or(Some(JPEG_QUALITY), |l| {
                    l.parse().ok().filter(|q| (1..=100).contains(q))
                })
                .ok_or_else(|| bad("jpeg (quality 1-100)"))?,
        ),
        ExportFormat::Exr => VideoCodec::Exr(match level {
            None => ExrCompression::default(),
            Some("none") => ExrCompression::None,
            Some("rle") => ExrCompression::Rle,
            Some("zips") => ExrCompression::Zips,
            Some("zip") => ExrCompression::Zip,
            Some("piz") => ExrCompression::Piz,
            Some("pxr24") => ExrCompression::Pxr24,
            Some("b44") => ExrCompression::B44,
            Some("b44a") => ExrCompression::B44a,
            Some("dwaa") => ExrCompression::Dwaa,
            Some("dwab") => ExrCompression::Dwab,
            Some(_) => {
                return Err(bad(
                    "exr (none | rle | zips | zip | piz | pxr24 | b44 | b44a | dwaa | dwab)",
                ));
            }
        }),
        ExportFormat::H264 | ExportFormat::QuickTimeH264 => VideoCodec::H264,
        ExportFormat::Hevc | ExportFormat::QuickTimeHevc => VideoCodec::Hevc,
        ExportFormat::ProRes422 => VideoCodec::ProRes(ProResProfile::Standard),
        ExportFormat::ProRes => VideoCodec::ProRes(ProResProfile::Hq),
        ExportFormat::ProRes4444 => VideoCodec::ProRes(ProResProfile::P4444),
        ExportFormat::QuickTimeAnimation => VideoCodec::Animation,
    };
    let mut encode = EncodeSettings::new(path, codec, size[0], size[1], rate);
    encode.hardware_prores = settings.hardware_prores;
    match (format, level) {
        (ExportFormat::Png, Some(level)) => {
            encode.png_compression =
                match level {
                    "none" => PngCompression::None,
                    "fastest" => PngCompression::Fastest,
                    "fast" => PngCompression::Fast,
                    "balanced" => PngCompression::Balanced,
                    "high" => PngCompression::High,
                    n => PngCompression::Level(n.parse().ok().filter(|n| *n <= 9).ok_or_else(
                        || bad("png (none | fastest | fast | balanced | high | 0-9)"),
                    )?),
                };
        }
        (format, Some(_)) if !format.is_image() => {
            return Err(RenderError::Other(
                "compression applies to png, tiff, jpeg and exr".into(),
            ));
        }
        _ => {}
    }
    if let Some(bits) = settings.bits {
        encode.bit_depth = bits;
    } else if format == ExportFormat::Exr && float_project {
        encode.bit_depth = 32;
    }
    encode.alpha = match settings.alpha {
        ExportAlpha::Straight => AlphaMode::Straight,
        ExportAlpha::Premultiplied => AlphaMode::Premultiplied,
        ExportAlpha::Background | ExportAlpha::Unmatted | ExportAlpha::AlphaOnly => {
            AlphaMode::Opaque
        }
    };
    if encode.has_alpha() && !format.carries_alpha() {
        // RGB output shows the comp background, like AE.
        encode.alpha = AlphaMode::Opaque;
    }
    if format == ExportFormat::Exr && encode.alpha == AlphaMode::Straight {
        // OpenEXR colour is premultiplied by definition (AE offers nothing else).
        encode.alpha = AlphaMode::Premultiplied;
    }
    encode.threads = settings.threads;
    if !format.is_image() {
        encode.bit_rate = settings.bit_rate;
        encode.constant_bit_rate = settings.constant_bit_rate;
    }
    encode.start_number = start_number;
    encode.validate().map_err(media_error)?;
    Ok(encode)
}

// ---- where frames go ------------------------------------------------------------

/// Where read-back frames go.
enum Sink {
    /// A bae-media encoder on its own thread (image sequences, movies).
    #[cfg(feature = "media")]
    Encoder {
        thread: EncoderThread,
        settings: bae_media::EncodeSettings,
        format: ReadbackFormat,
        alpha: ExportAlpha,
        /// Image sequences: file naming.
        pattern: Option<bae_media::export::SequencePattern>,
        /// A constant bit rate was asked for and the encoder has none.
        no_constant_bit_rate: bool,
    },
    /// One image file, written on this thread.
    #[cfg(feature = "media")]
    Image {
        settings: bae_media::EncodeSettings,
        path: PathBuf,
        format: ReadbackFormat,
        alpha: ExportAlpha,
        stats: bae_media::EncodeStats,
    },
    /// PNG without bae-media (8-bit RGBA, on this thread).
    #[cfg(not(feature = "media"))]
    Png {
        pattern: PathBuf,
        sequence: bool,
        alpha: ExportAlpha,
        encode: Duration,
        bytes: u64,
        /// Written so far (removed on abort).
        files: Vec<PathBuf>,
    },
}

/// What a sink wrote.
#[derive(Clone, Copy, Debug, Default)]
struct SinkReport {
    files: usize,
    encode: Duration,
    write: Duration,
    bytes: u64,
    threads: usize,
    /// Copying frames out of staging buffers on the encoder thread.
    copy: Duration,
    /// A constant bit rate was asked for and the encoder has none.
    no_constant_bit_rate: bool,
}

/// The timecode the composition shows at the first frame of `job`, which a
/// QuickTime movie starts with (AE).
#[cfg(feature = "media")]
fn start_timecode(job: &ExportJob<'_>) -> Option<bae_media::time::Timecode> {
    let comp = job.stage.prim(job.comp)?;
    let shown = |attr| comp.value(attr).cloned();
    let start = shown("display_start_time").and_then(|v| v.as_time());
    let frame = job
        .rate
        .time_to_frame(start.unwrap_or(Time::ZERO) + job.times.first()?.1);
    Some(bae_media::time::Timecode::from_frame_number(
        u64::try_from(frame).unwrap_or(0),
        job.rate,
        shown("drop_frame").and_then(|v| v.as_bool()) == Some(true),
    ))
}

impl Sink {
    /// The sink for frames of `size` (texels) whose first file is numbered
    /// `first`.
    fn create(
        evaluator: &dyn CompEvaluator,
        job: &ExportJob<'_>,
        sequence: bool,
        size: [u32; 2],
        first: i64,
        float_work: bool,
    ) -> Result<Sink, RenderError> {
        let settings = job.settings;
        #[cfg(feature = "media")]
        {
            let float_project = job.request.depth == BitDepth::Float32;
            let readback = |format: bae_media::PixelFormat| {
                use bae_media::PixelFormat;
                match format {
                    PixelFormat::Rgba8 => ReadbackFormat::Rgba8,
                    PixelFormat::Bgra8 => ReadbackFormat::Bgra8,
                    PixelFormat::Rgba16Float => ReadbackFormat::Rgba16Float,
                    // 16-bit integers from half floats are exact for RGBA16F
                    // work buffers; RGBA32F ones need float.
                    PixelFormat::Rgba16 if !float_work => ReadbackFormat::Rgba16Float,
                    PixelFormat::Rgba16 | PixelFormat::Rgba32Float => ReadbackFormat::Rgba32Float,
                }
            };
            // The output pass writes the alpha the encoder wants (EXR is
            // premultiplied, codecs without alpha get the background unless
            // asked for unmatted colour or the alpha itself).
            let alpha_for = |encode: &bae_media::EncodeSettings| match encode.alpha {
                bae_media::AlphaMode::Straight => ExportAlpha::Straight,
                bae_media::AlphaMode::Premultiplied => ExportAlpha::Premultiplied,
                _ => match settings.alpha {
                    a @ (ExportAlpha::Unmatted | ExportAlpha::AlphaOnly) => a,
                    _ => ExportAlpha::Background,
                },
            };
            if settings.format.is_image() && !sequence {
                let encode = encode_settings(
                    settings,
                    float_project,
                    &settings.path,
                    size,
                    job.rate,
                    first,
                )?;
                return Ok(Sink::Image {
                    format: readback(bae_media::export::sequence_input_format(&encode).0),
                    alpha: alpha_for(&encode),
                    path: settings.path.clone(),
                    settings: encode,
                    stats: bae_media::EncodeStats::default(),
                });
            }
            let path = if settings.format.is_image() {
                explicit_pattern(&settings.path)
            } else {
                settings.path.clone()
            };
            let mut encode =
                encode_settings(settings, float_project, &path, size, job.rate, first)?;
            if settings.format.is_quicktime() {
                encode.start_timecode = start_timecode(job);
                encode.frames = Some(job.times.len() as u64);
            }
            let output = settings.audio.output;
            let audio = if settings.format.is_image() || output == AudioOutput::Off {
                None
            } else {
                // On: a silent track when the comp has no audio.
                let track = ExportAudio::new(job, evaluator);
                (output == AudioOutput::On || !track.is_empty()).then_some(track)
            };
            if audio.is_some() {
                let format = settings.audio;
                // Animation movies are written without a platform encoder:
                // their sound is always PCM.
                let pcm = (settings.pcm_audio && settings.format.is_quicktime())
                    || settings.format == ExportFormat::QuickTimeAnimation;
                let codec = if pcm {
                    bae_media::pcm::Pcm::from_bits(format.bits)
                        .unwrap_or(bae_media::pcm::Pcm::Int16)
                        .codec()
                } else {
                    "aac"
                };
                encode.audio = Some(bae_media::export::AudioEncodeSettings {
                    sample_rate: format.rate,
                    channels: format.channels.clamp(1, 2),
                    codec: codec.into(),
                });
            }
            let builtin;
            let encoders = match job.encoders {
                Some(encoders) => encoders,
                None => {
                    builtin = bae_media::MediaEncoders::builtin();
                    &builtin
                }
            };
            let encoder = encoders.create(&encode).map_err(media_error)?;
            let no_constant_bit_rate =
                encode.constant_bit_rate && !encoder.settings().constant_bit_rate;
            let format = encoder
                .input_format()
                .map_or(ReadbackFormat::Rgba8, |(format, _)| readback(format));
            let segments = settings
                .segment_bytes
                .filter(|_| !settings.format.is_image() && audio.is_none())
                .map(|limit| Segments {
                    limit,
                    encoders: encoders.clone(),
                    settings: encode.clone(),
                    next: 2,
                });
            Ok(Sink::Encoder {
                pattern: settings
                    .format
                    .is_image()
                    .then(|| bae_media::export::SequencePattern::parse(&path)),
                thread: EncoderThread::spawn(encoder, audio, segments)?,
                alpha: alpha_for(&encode),
                settings: encode,
                format,
                no_constant_bit_rate,
            })
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = (evaluator, size, first, float_work);
            settings.validate(job.rate, job.request)?;
            Ok(Sink::Png {
                pattern: settings.path.clone(),
                sequence,
                alpha: settings.alpha,
                encode: Duration::ZERO,
                bytes: 0,
                files: Vec::new(),
            })
        }
    }

    /// Pixel layout to read back.
    fn readback_format(&self) -> ReadbackFormat {
        match self {
            #[cfg(feature = "media")]
            Sink::Encoder { format, .. } | Sink::Image { format, .. } => *format,
            #[cfg(not(feature = "media"))]
            Sink::Png { .. } => ReadbackFormat::Rgba8,
        }
    }

    /// Alpha the output pass writes.
    fn alpha(&self) -> ExportAlpha {
        match self {
            #[cfg(feature = "media")]
            Sink::Encoder { alpha, .. } | Sink::Image { alpha, .. } => *alpha,
            #[cfg(not(feature = "media"))]
            Sink::Png { alpha, .. } => *alpha,
        }
    }

    /// The file frame `frame` goes to.
    fn file(&self, frame: Option<i64>) -> PathBuf {
        match self {
            #[cfg(feature = "media")]
            Sink::Encoder {
                pattern, settings, ..
            } => match (pattern, frame) {
                (Some(pattern), Some(frame)) => pattern.path_for(frame),
                _ => settings.path.clone(),
            },
            #[cfg(feature = "media")]
            Sink::Image { path, .. } => path.clone(),
            #[cfg(not(feature = "media"))]
            Sink::Png {
                pattern, sequence, ..
            } => match frame {
                Some(frame) if *sequence => frame_file(pattern, frame),
                _ => pattern.clone(),
            },
        }
    }

    /// Hands a frame over to `file`. Returns the time spent waiting for the
    /// encoder and copying out on this thread.
    fn push(
        &mut self,
        frame: MappedFrame,
        file: &Path,
    ) -> Result<(Duration, Duration), RenderError> {
        match self {
            #[cfg(feature = "media")]
            Sink::Encoder { thread, .. } => {
                let _ = file;
                let started = Instant::now();
                thread.push(frame)?;
                Ok((started.elapsed(), Duration::ZERO))
            }
            #[cfg(feature = "media")]
            Sink::Image {
                settings, stats, ..
            } => {
                let frame = frame.into_frame()?;
                let copy = frame.copy;
                *stats = bae_media::export::write_image_file(
                    settings,
                    file,
                    &cpu_frame(frame, settings),
                )
                .map_err(media_error)?;
                Ok((Duration::ZERO, copy))
            }
            #[cfg(not(feature = "media"))]
            Sink::Png {
                encode,
                bytes,
                files,
                ..
            } => {
                let frame = frame.into_frame()?;
                let copy = frame.copy;
                let started = Instant::now();
                let image = bae_gpu::transfer::ImageData {
                    width: frame.width,
                    height: frame.height,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    bytes_per_row: frame.width * 4,
                    data: frame.data,
                };
                files.push(file.to_owned());
                crate::png_out::write_rgba8(file, &image).map_err(|e| match e {
                    RenderError::Io(source) => RenderError::Write {
                        path: file.to_owned(),
                        source,
                    },
                    e => RenderError::Other(format!("{}: {e}", file.display())),
                })?;
                *encode += started.elapsed();
                *bytes += std::fs::metadata(file).map_or(0, |m| m.len());
                Ok((Duration::ZERO, copy))
            }
        }
    }

    /// Waits for everything to be written.
    fn finish(self, frames: usize) -> Result<SinkReport, RenderError> {
        #[cfg(not(feature = "media"))]
        let _ = frames;
        match self {
            #[cfg(feature = "media")]
            Sink::Encoder {
                thread,
                no_constant_bit_rate,
                ..
            } => {
                let EncoderOutput { output, copy } = thread.finish()?;
                // Movie encoders do not count bytes: take the file sizes.
                let bytes = match output.stats.bytes {
                    0 => output
                        .files
                        .iter()
                        .filter_map(|f| std::fs::metadata(f).ok())
                        .map(|m| m.len())
                        .sum(),
                    bytes => bytes,
                };
                Ok(SinkReport {
                    files: output.files.len(),
                    encode: output.stats.encode,
                    write: output.stats.write,
                    bytes,
                    threads: output.stats.threads,
                    copy,
                    no_constant_bit_rate,
                })
            }
            #[cfg(feature = "media")]
            Sink::Image { stats, .. } => Ok(SinkReport {
                files: frames,
                encode: stats.encode,
                write: stats.write,
                bytes: stats.bytes,
                threads: 1,
                copy: Duration::ZERO,
                no_constant_bit_rate: false,
            }),
            #[cfg(not(feature = "media"))]
            Sink::Png {
                encode,
                bytes,
                files,
                ..
            } => Ok(SinkReport {
                files: files.len(),
                encode,
                write: Duration::ZERO,
                bytes,
                threads: 1,
                copy: Duration::ZERO,
                no_constant_bit_rate: false,
            }),
        }
    }

    /// Stops after an error, keeping every file written so far.
    fn close(self) {
        match self {
            #[cfg(feature = "media")]
            Sink::Encoder { thread, .. } => thread.close(),
            #[cfg(feature = "media")]
            Sink::Image { .. } => {}
            #[cfg(not(feature = "media"))]
            Sink::Png { .. } => {}
        }
    }
}

/// A read-back frame as bae-media's frame type.
#[cfg(feature = "media")]
impl From<ReadbackFormat> for bae_media::PixelFormat {
    fn from(value: ReadbackFormat) -> Self {
        match value {
            ReadbackFormat::Rgba8 => Self::Rgba8,
            ReadbackFormat::Bgra8 => Self::Bgra8,
            ReadbackFormat::Rgba16Float => Self::Rgba16Float,
            ReadbackFormat::Rgba32Float => Self::Rgba32Float,
        }
    }
}

#[cfg(feature = "media")]
impl From<OutputAlpha> for bae_media::AlphaMode {
    fn from(value: OutputAlpha) -> Self {
        match value {
            OutputAlpha::Straight => Self::Straight,
            OutputAlpha::Premultiplied => Self::Premultiplied,
            OutputAlpha::Over(_) | OutputAlpha::Unmatted | OutputAlpha::AlphaGray => Self::Opaque,
        }
    }
}

#[cfg(feature = "media")]
fn cpu_frame(frame: ReadFrame, settings: &bae_media::EncodeSettings) -> bae_media::CpuFrame {
    bae_media::CpuFrame {
        width: frame.width,
        height: frame.height,
        format: frame.format.into(),
        data: frame.data,
        alpha: frame.alpha.into(),
        color: settings.color.clone(),
        pixel_aspect: settings.pixel_aspect,
    }
}

// ---- the export loop --------------------------------------------------------------

/// How often [`ExportJob::preview`] gets a picture.
pub const PREVIEW_INTERVAL: Duration = Duration::from_millis(33);

/// [`ExportJob::preview`]: a frame's time and an 8-bit picture of it.
pub type ExportPreview<'a> = dyn Fn(Time, &crate::OutputTarget) + Sync + 'a;

/// What to export.
#[derive(Clone, Copy)]
pub struct ExportJob<'a> {
    /// The project.
    pub stage: &'a Stage,
    /// The comp.
    pub comp: &'a PrimPath,
    /// Frames in output order: comp frame number (`None` for a free time) and
    /// comp time. More than one frame makes a sequence.
    pub times: &'a [(Option<i64>, Time)],
    /// The comp's frame rate (movies, sequence timecode).
    pub rate: FrameRate,
    /// Resolution, ROI, depth.
    pub request: &'a RenderRequest,
    /// Output.
    pub settings: &'a ExportSettings,
    /// Encoders (the app's registry); `None`: bae-media's built-in ones.
    pub encoders: Option<&'a Encoders>,
    /// Preview Output During Render Queue Output (AE): called at most every
    /// [`PREVIEW_INTERVAL`] with a frame's time and an 8-bit picture of it,
    /// always the same target, drawn again in place.
    pub preview: Option<&'a ExportPreview<'a>>,
}

/// A frame handed to the encoder.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedFrame {
    /// Index in [`ExportJob::times`].
    pub index: usize,
    /// Comp frame number.
    pub frame: Option<i64>,
    /// Comp time.
    pub time: Time,
    /// The file it goes to (the movie for movies).
    pub file: PathBuf,
    /// Size in pixels.
    pub width: u32,
    /// Size in pixels.
    pub height: u32,
    /// Time the submitting thread spent evaluating or waiting for a
    /// prepared frame, including synchronous image sampling.
    pub eval: Duration,
    /// Graph build and GPU command encoding (CPU).
    pub render: Duration,
    /// Layer draws.
    pub draws: usize,
    /// GPU draw calls.
    pub draw_calls: usize,
}

/// Where an export's time went. `eval` … `drain` are the render thread's wall
/// time; `encode` and `write` are summed over the encoder threads (they run in
/// parallel, so they can exceed `wall`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExportStats {
    /// Frames exported.
    pub frames: usize,
    /// Evaluating the comp.
    pub eval: Duration,
    /// Building render graphs, encoding and submitting GPU commands.
    pub render: Duration,
    /// Waiting for the GPU (render, output conversion, copy) and the mapping.
    pub readback_wait: Duration,
    /// Copying frames out of the staging buffers (on the encoder thread for
    /// sequences and movies, so not on the render thread's critical path).
    pub readback_copy: Duration,
    /// Waiting for the encoder (its queue was full).
    pub encoder_stall: Duration,
    /// After the last frame: waiting for the encoder to finish.
    pub drain: Duration,
    /// Encoder: pixel conversion and compression.
    pub encode: Duration,
    /// Encoder: file writes.
    pub write: Duration,
    /// Files written.
    pub files: usize,
    /// Bytes written.
    pub bytes: u64,
    /// Encoder threads.
    pub encoder_threads: usize,
    /// First frame to last byte written.
    pub wall: Duration,
}

/// What an export produced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportReport {
    /// Every frame, in order.
    pub frames: Vec<ExportedFrame>,
    /// Timing.
    pub stats: ExportStats,
    /// Things not rendered faithfully (deduplicated).
    pub warnings: Vec<String>,
    /// Effects that could not render some frames and were left out of them
    /// (an AE plug-in that failed or crashed): those frames show the layer
    /// without the effect. Each is also among the warnings.
    pub failed_effects: Vec<FailedEffect>,
    /// Effects that drew some frames with fewer pictures than their settings
    /// ask for, as GPU memory has no room for more. Each is also among the
    /// warnings.
    pub short_effects: Vec<ShortEffect>,
    /// Footage that could not be read in some frames and was drawn as colour
    /// bars (a missing file, a codec the system lacks, a frame the decoder
    /// failed on). Each is also among the warnings.
    pub failed_footage: Vec<FailedFootage>,
    /// Stopped through the cancel flag: `frames` are the ones rendered before
    /// (all written), the rest of the range was not rendered.
    pub stopped: bool,
    /// Bitrate Encoding ▸ CBR was asked for and this computer's encoder has
    /// no constant bit rate: the movie is VBR. Also among the warnings
    /// ([`NO_CONSTANT_BIT_RATE`]).
    pub no_constant_bit_rate: bool,
}

/// The warning of an export whose encoder has no constant bit rate
/// ([`ExportReport::no_constant_bit_rate`]).
pub const NO_CONSTANT_BIT_RATE: &str =
    "this computer's encoder has no constant bit rate: the movie was written as VBR";

/// An effect left out of some frames of an export ([`ExportReport`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FailedEffect {
    /// The effect's name; the layer's path where the message is
    /// [`crate::error::TOO_MANY_SHAPES`].
    pub effect: String,
    /// What went wrong.
    pub message: String,
    /// The frames (frame numbers, or positions in the export when it has
    /// none) that show the layer without it.
    pub frames: Vec<i64>,
}

impl FailedEffect {
    /// The warning that says so: `effect “Swarm” could not render frames
    /// 0–2, 15 and was left out of them: SMART_RENDER failed (515)`.
    pub fn warning(&self) -> String {
        if self.message == crate::error::TOO_MANY_SHAPES {
            let frames = frames_text(&self.frames);
            return format!(
                "layer {} is missing in {frames}: {}",
                self.effect, self.message
            );
        }
        format!(
            "effect “{}” could not render {} and was left out of them: {}",
            self.effect,
            frames_text(&self.frames),
            self.message
        )
    }
}

/// An effect that drew some frames of an export with fewer pictures than its
/// settings ask for ([`ExportReport`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortEffect {
    /// The effect, the fewest pictures it had in a frame and the most it
    /// asked for.
    pub shortage: crate::effect::EffectShortage,
    /// The frames (frame numbers, or positions in the export).
    pub frames: Vec<i64>,
}

impl ShortEffect {
    /// The warning that says so: `effect “Echo” used 43 of the 60
    /// pictures its settings ask for on frames 0–2: GPU memory has no room
    /// for more`.
    pub fn warning(&self) -> String {
        format!(
            "effect “{}” used {} of the {} pictures its settings ask for on {}: GPU memory has \
             no room for more",
            self.shortage.name,
            self.shortage.used,
            self.shortage.asked,
            frames_text(&self.frames)
        )
    }
}

/// `frame 3`, `frames 0–2, 15`: runs of frames as spans.
fn frames_text(frames: &[i64]) -> String {
    let noun = if frames.len() == 1 { "frame" } else { "frames" };
    format!("{noun} {}", frame_spans(frames))
}

/// `0–2, 15`: runs of frames as spans.
pub fn frame_spans(frames: &[i64]) -> String {
    let mut spans: Vec<(i64, i64)> = Vec::new();
    for &f in frames {
        match spans.last_mut() {
            Some((_, end)) if *end + 1 == f => *end = f,
            _ => spans.push((f, f)),
        }
    }
    spans
        .iter()
        .map(|&(a, b)| {
            if a == b {
                a.to_string()
            } else {
                format!("{a}–{b}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Footage drawn as colour bars in some frames of an export
/// ([`ExportReport`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FailedFootage {
    /// The file (or the footage item's name when it has no file).
    pub file: String,
    /// The layers it was drawn for.
    pub layers: Vec<PrimPath>,
    /// What went wrong (the decoder's reason).
    pub message: String,
    /// The frames (frame numbers, or positions in the export) that show
    /// the bars.
    pub frames: Vec<i64>,
}

impl FailedFootage {
    /// The warning that says so: `footage “clip.mov” (layer /comps/A/layers/B)
    /// could not be read on frames 0–2, 15 and colour bars were drawn: …`.
    pub fn warning(&self) -> String {
        let layers = if self.layers.is_empty() {
            String::new()
        } else {
            let names: Vec<&str> = self.layers.iter().map(PrimPath::as_str).collect();
            format!(" (layer {})", names.join(", "))
        };
        format!(
            "footage “{}”{layers} could not be read on {} and colour bars were drawn: {}",
            self.file,
            frames_text(&self.frames),
            self.message
        )
    }
}

/// A frame submitted for readback, not yet handed to the sink.
struct Pending {
    comp: RenderComp,
    /// [`bae_gpu::stopped_submissions`] before it was drawn.
    stopped: u64,
    index: usize,
    frame: Option<i64>,
    time: Time,
    eval: Duration,
    render: Duration,
    draws: usize,
    draw_calls: usize,
}

/// Footage drawn as colour bars: by file and reason, the layers and the
/// frames.
type Bars = std::collections::BTreeMap<(String, String), (Vec<PrimPath>, Vec<i64>)>;

struct Run<'f> {
    /// [`ExportSettings::start_number`].
    start_number: Option<i64>,
    readback: ExportReadback,
    sink: Option<Sink>,
    pending: VecDeque<Pending>,
    /// The system stopped some of the GPU's work since the oldest pending
    /// frame was drawn: [`redraw`] them.
    stopped: bool,
    /// How often in a row that was.
    stops: u32,
    bars: Bars,
    stats: ExportStats,
    frames: Vec<ExportedFrame>,
    on_frame: &'f mut dyn FnMut(&ExportedFrame),
}

impl Run<'_> {
    /// Notes the footage of `rendered`, frame `number`, that is colour bars;
    /// an error where the export is to stop at it.
    fn note_bars(
        &mut self,
        rendered: &RenderedFrame,
        number: i64,
        settings: &ExportSettings,
    ) -> Result<(), RenderError> {
        for f in &rendered.footage_failures {
            if settings.stop_at_unreadable && !f.missing {
                return Err(RenderError::UnreadableFootage {
                    file: f.file.clone(),
                    frame: number,
                    message: f.message.clone(),
                });
            }
            let (layers, frames) = self
                .bars
                .entry((f.file.clone(), f.message.clone()))
                .or_default();
            if let Some(layer) = &f.layer
                && !layers.contains(layer)
            {
                layers.push(layer.clone());
            }
            // A frame drawn again comes after later ones.
            if let Err(at) = frames.binary_search(&number) {
                frames.insert(at, number);
            }
        }
        Ok(())
    }

    /// Hands a read-back frame to the sink.
    fn collect(&mut self, done: MappedFrame) -> Result<(), RenderError> {
        let pending = self
            .pending
            .pop_front()
            .ok_or_else(|| RenderError::Other("readback returned an unexpected frame".into()))?;
        self.stats.readback_wait += done.wait;
        if pending.stopped != bae_gpu::stopped_submissions() {
            self.stopped = true;
            self.pending.push_front(pending);
            return Ok(());
        }
        self.stops = 0;
        let sink = self.sink.as_mut().expect("created with the first frame");
        // A set Starting # counts the written frames up from it.
        let number = match self.start_number {
            Some(start) => Some(start + pending.index as i64),
            None => pending.frame,
        };
        let file = sink.file(number);
        let (width, height) = (done.width, done.height);
        let (stall, copy) = sink.push(done, &file)?;
        self.stats.encoder_stall += stall;
        self.stats.readback_copy += copy;
        let frame = ExportedFrame {
            index: pending.index,
            frame: pending.frame,
            time: pending.time,
            file,
            width,
            height,
            eval: pending.eval,
            render: pending.render,
            draws: pending.draws,
            draw_calls: pending.draw_calls,
        };
        (self.on_frame)(&frame);
        self.frames.push(frame);
        Ok(())
    }

    /// Collects the oldest frame, waiting for it.
    fn wait_one(&mut self) -> Result<(), RenderError> {
        let done = (self.readback.wait_next_mapped())
            .ok_or_else(|| RenderError::Other("a frame was not read back".into()))?;
        self.collect(done?)
    }

    /// Collects the frames that are ready, without waiting.
    fn collect_ready(&mut self) -> Result<(), RenderError> {
        while !self.stopped
            && let Some(done) = self.readback.try_next_mapped()
        {
            self.collect(done?)?;
        }
        Ok(())
    }

    /// Starts reading `rendered` back, `pending`'s picture. Without memory for that all that
    /// is only kept for later goes first; then the export stops.
    fn submit(
        &mut self,
        renderer: &mut Renderer,
        rendered: &RenderedFrame,
        pending: Pending,
    ) -> Result<(), RenderError> {
        let sink = self.sink.as_ref().expect("created with the first frame");
        let alpha = sink.alpha().output(pending.comp.background);
        let format = sink.readback_format();
        let tag = pending.index as u64;
        let first = (self.readback).submit(renderer, rendered, alpha, format, tag);
        if let Err(RenderError::NoMemory(_)) = first {
            renderer.make_room()?;
            (self.readback).submit(renderer, rendered, alpha, format, tag)?;
        } else {
            first?;
        }
        self.pending.push_back(pending);
        Ok(())
    }
}

/// Renders frame `index` of `job`. Effects reading other frames evaluate them
/// with the same evaluator; effects that render ahead see the frames to come.
fn render_frame(
    renderer: &mut Renderer,
    evaluator: &mut dyn CompEvaluator,
    job: &ExportJob<'_>,
    comp: &RenderComp,
    index: usize,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<RenderedFrame, RenderError> {
    let mut frames = Ahead {
        inner: crate::eval::EvaluatorFrames {
            stage: job.stage,
            evaluator,
        },
        next: job.times[index + 1..]
            .iter()
            .take(MAX_AHEAD)
            .map(|(_, t)| *t)
            .collect(),
    };
    let mut draw = || renderer.render_frame_with(comp, job.request, Some(&mut frames));
    let Some(cancel) = cancel.cloned() else {
        return complete_frame(draw);
    };
    // What takes long asks whether to go on. A frame given up is none.
    let flag = cancel.clone();
    let wanted = move || !flag.load(std::sync::atomic::Ordering::Relaxed);
    crate::effect::with_frame_wanted(Arc::new(wanted.clone()), || {
        complete_frame(|| {
            let frame = draw()?;
            wanted().then_some(frame).ok_or(RenderError::Canceled)
        })
    })
}

/// Hands frames to the sink until at most `left` are pending; the ones the
/// system stopped the GPU on are drawn again first.
fn collect(
    run: &mut Run<'_>,
    renderer: &mut Renderer,
    evaluator: &mut dyn CompEvaluator,
    job: &ExportJob<'_>,
    left: usize,
) -> Result<(), RenderError> {
    loop {
        run.collect_ready()?;
        if run.stopped {
            redraw(run, renderer, evaluator, job)?;
        } else if run.pending.len() <= left {
            return Ok(());
        } else {
            run.wait_one()?;
        }
    }
}

/// Draws the pending frames again: some of what the GPU had for them is
/// missing.
fn redraw(
    run: &mut Run<'_>,
    renderer: &mut Renderer,
    evaluator: &mut dyn CompEvaluator,
    job: &ExportJob<'_>,
) -> Result<(), RenderError> {
    run.stops += 1;
    if run.stops > bae_gpu::DRAWN_AGAIN {
        return Err(GpuError::Stopped.into());
    }
    let first = run.pending.front().and_then(|p| p.frame);
    tracing::warn!("the system stopped GPU work: drawing again from frame {first:?}");
    while run.readback.wait_next_mapped().is_some() {}
    run.readback.params = None;
    run.stopped = false;
    for mut pending in std::mem::take(&mut run.pending) {
        pending.stopped = bae_gpu::stopped_submissions();
        let rendered = render_frame(renderer, evaluator, job, &pending.comp, pending.index, None)?;
        let number = pending.frame.unwrap_or(pending.index as i64);
        run.note_bars(&rendered, number, job.settings)?;
        run.submit(renderer, &rendered, pending)?;
    }
    Ok(())
}

/// How long an export waits for what a frame lacks.
const UNFINISHED: Duration = Duration::from_secs(60);

/// A frame with everything in it. The preview shows a frame before a shader
/// is compiled or a file is open and draws it again; an export writes it
/// once, so it draws until nothing is missing, or fails.
fn complete_frame(
    render: impl FnMut() -> Result<RenderedFrame, RenderError>,
) -> Result<RenderedFrame, RenderError> {
    until_complete(UNFINISHED, render, |frame| frame.incomplete)
}

/// [`complete_frame`]: `render`s until nothing is missing, for `wait` from the first
/// time something was. How long a frame takes to draw does not count against it.
fn until_complete<F>(
    wait: Duration,
    mut render: impl FnMut() -> Result<F, RenderError>,
    incomplete: impl Fn(&F) -> bool,
) -> Result<F, RenderError> {
    let mut since = None;
    loop {
        let frame = render()?;
        if !incomplete(&frame) {
            return Ok(frame);
        }
        if since.get_or_insert_with(Instant::now).elapsed() > wait {
            return Err(RenderError::Other(
                "a part of the picture did not get ready".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Frames effects may render ahead of the one being rendered.
const MAX_AHEAD: usize = 8;

/// The export's other frames: the evaluator's, and the times it renders
/// next ([`crate::graph::CompFrames::next_times`]).
struct Ahead<'a> {
    inner: crate::eval::EvaluatorFrames<'a>,
    next: Vec<Time>,
}

impl crate::graph::CompFrames for Ahead<'_> {
    fn parameter_keys(&self, effect: &PrimPath, ids: &[u32]) -> Vec<crate::effect::ParameterKeys> {
        self.inner.parameter_keys(effect, ids)
    }

    fn document(&self) -> u64 {
        self.inner.document()
    }

    fn comp_facts(&self, comp: &PrimPath) -> Option<crate::effect::CompFacts> {
        self.inner.comp_facts(comp)
    }

    fn layer_properties(&self, layer: &PrimPath, time: Time) -> Vec<crate::effect::LayerProperty> {
        self.inner.layer_properties(layer, time)
    }

    fn ae_id(&self, layer: &PrimPath) -> Option<u32> {
        self.inner.ae_id(layer)
    }

    fn layer_facts(&self, layer: &PrimPath) -> Option<crate::effect::LayerFacts> {
        self.inner.layer_facts(layer)
    }

    fn layer_curves(&self, layer: &PrimPath) -> Option<crate::effect::LayerCurves> {
        self.inner.layer_curves(layer)
    }

    fn comp_sound(
        &self,
        layer: &PrimPath,
        known: Option<&Arc<crate::effect::CompSound>>,
    ) -> Option<Arc<crate::effect::CompSound>> {
        self.inner.comp_sound(layer, known)
    }

    fn expressed(&mut self, layer: &PrimPath, attr: &str, time: Time) -> Option<bae_model::Value> {
        self.inner.expressed(layer, attr, time)
    }

    fn layer_tree(&self, layer: &PrimPath, time: Time) -> Option<crate::effect::TreeNode> {
        self.inner.layer_tree(layer, time)
    }

    fn animated_controls(&self, effect: &PrimPath, ids: &[u32]) -> bool {
        self.inner.animated_controls(effect, ids)
    }

    fn moves(&self, mask: &PrimPath) -> bool {
        self.inner.moves(mask)
    }

    fn parameters_at(
        &mut self,
        effect: &crate::RenderEffect,
        ids: &[u32],
        frame: &crate::graph::EffectFrame,
        times: &[Time],
    ) -> Vec<crate::effect::ParameterSample> {
        self.inner.parameters_at(effect, ids, frame, times)
    }

    fn scalar_track(
        &mut self,
        effect: &PrimPath,
        id: u32,
        frame: &crate::graph::EffectFrame,
    ) -> Option<Arc<crate::effect::ScalarTrack>> {
        self.inner.scalar_track(effect, id, frame)
    }

    fn comp_at(
        &mut self,
        comp: &PrimPath,
        time: Time,
    ) -> Result<Option<crate::RenderComp>, RenderError> {
        self.inner.comp_at(comp, time)
    }

    fn comp_beyond(
        &mut self,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<Option<crate::RenderComp>, RenderError> {
        self.inner.comp_beyond(comp, time, layer)
    }

    fn next_times(&self) -> &[Time] {
        &self.next
    }
}

/// Of `depth` frames under way, how many may be left when the next is drawn: while memory
/// is tight and nothing else gives way (`bae_media::memory`), so many that there are two;
/// none while Windows has some of it moved out of the graphics card.
fn left_under_way(depth: usize) -> usize {
    #[cfg(feature = "media")]
    if bae_media::memory::moved_away() {
        return 0;
    }
    #[cfg(feature = "media")]
    if bae_media::memory::still_tight() {
        return (depth - 1).min(1);
    }
    depth - 1
}

/// Exports `job`: evaluates and renders each frame, reads it back
/// asynchronously ([`ExportReadback`], [`READBACK_DEPTH`] in flight) and hands
/// it to the encoder on its own thread (bae-media's sequence writer compresses
/// and writes on every core). `on_frame` is called, in order, as each frame
/// is handed over. Setting `cancel` stops rendering new frames, and the one that
/// is being rendered where an effect takes long
/// ([`crate::effect::frame_wanted`]): the frames already rendered are still
/// written and the report says `stopped` (AE keeps the frames rendered before
/// Stop). On an error the files written so far
/// are kept and the error names the frame (render errors) or the file (write
/// errors).
pub fn export_frames(
    renderer: &mut Renderer,
    evaluator: &mut dyn CompEvaluator,
    job: &ExportJob<'_>,
    cancel: Option<&Arc<AtomicBool>>,
    on_frame: &mut dyn FnMut(&ExportedFrame),
) -> Result<ExportReport, RenderError> {
    renderer.set_continuous(true);
    let mut export = || export_continuous(renderer, evaluator, job, cancel, on_frame);
    // What macOS' decoders and encoders leave with this thread goes with the
    // export: a render queue makes all of its movies on one (#1787).
    #[cfg(all(target_vendor = "apple", feature = "media"))]
    let report = bae_media::apple::autoreleasepool(|_| export());
    #[cfg(not(all(target_vendor = "apple", feature = "media")))]
    let report = export();
    renderer.set_continuous(false);
    report
}

fn export_continuous(
    renderer: &mut Renderer,
    evaluator: &mut dyn CompEvaluator,
    job: &ExportJob<'_>,
    cancel: Option<&Arc<AtomicBool>>,
    on_frame: &mut dyn FnMut(&ExportedFrame),
) -> Result<ExportReport, RenderError> {
    let started = Instant::now();
    replaced::check_sources(&*evaluator, job)?;
    #[cfg(feature = "media")]
    if job.settings.format == ExportFormat::Wav {
        job.settings.validate(job.rate, job.request)?;
        return export_wav(&*evaluator, job, cancel.map(|c| &**c), on_frame);
    }
    // More than one frame, or one comp frame whose image file name has a `#`
    // run (AE numbers it too, #207); otherwise a single still image.
    let sequence = job.times.len() > 1
        || (job.settings.format.is_image()
            && has_frame_run(&job.settings.path)
            && job.times.first().is_some_and(|(frame, _)| frame.is_some()));
    let float_work = renderer.work_format(job.request) == wgpu::TextureFormat::Rgba32Float;
    let depth = job.settings.frames_in_flight.clamp(1, READBACK_DEPTH);
    let mut readback = ExportReadback::new(renderer.gpu().clone(), depth);
    let float_output = job.settings.format == ExportFormat::Exr
        || (job.settings.format == ExportFormat::Tiff && job.settings.bits == Some(32));
    let space = &job.settings.color_space;
    readback.set_output_color(output_color_in(job.stage, float_output, space).as_ref());
    let mut run = Run {
        start_number: job.settings.start_number,
        readback,
        sink: None,
        pending: VecDeque::with_capacity(depth + 1),
        stopped: false,
        stops: 0,
        bars: Bars::new(),
        stats: ExportStats::default(),
        frames: Vec::with_capacity(job.times.len()),
        on_frame,
    };
    let mut warnings: Vec<String> = Vec::new();
    let mut failures: std::collections::BTreeMap<crate::effect::EffectFailure, Vec<i64>> =
        std::collections::BTreeMap::new();
    let mut short_effects: Vec<ShortEffect> = Vec::new();
    let mut stopped = false;
    // sampleImage: export waits for the sampled pixels (the preview never does).
    let mut samples = Arc::new(bae_anim::ImageSamples::new());
    evaluator.set_image_samples(Some(samples.clone()));
    let result = std::thread::scope(|scope| -> Result<(), RenderError> {
        if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
            stopped = true;
            return Ok(());
        }
        let start = job.times.first().map_or(Time::ZERO, |(_, time)| *time);
        let coming = renderer.coming_footage(job.request, start);
        let prepared = prepare::workers(scope, evaluator, job, depth, coming)?;
        let mut preview_target = None;
        let mut previewed: Option<Instant> = None;
        for (index, (frame, time)) in job.times.iter().enumerate() {
            if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
                stopped = true;
                break;
            }
            let at = |error: RenderError| match (frame, error) {
                (&Some(frame), RenderError::NoMemory(who)) => {
                    RenderError::NoMemoryAt { frame, who }
                }
                (Some(f), error) => RenderError::Other(format!("frame {f}: {error}")),
                (None, error) => error,
            };
            let t0 = Instant::now();
            let mut early_warnings = Vec::new();
            let mut rc = if prepared.is_empty() {
                evaluator.evaluate(job.stage, job.comp, *time).map_err(at)?
            } else {
                let next = (prepared.frame(index))
                    .ok_or_else(|| at(RenderError::Other("frame worker stopped".into())))?
                    .map_err(at)?;
                samples = next.samples;
                evaluator.set_image_samples(Some(samples.clone()));
                early_warnings = next.warnings;
                next.comp
            };
            // Layers sampled by expressions: drawn, read back, evaluated again (a
            // few rounds for samples of layers whose own pixels use samples).
            for tries in 0.. {
                let stopped = bae_gpu::stopped_submissions();
                let mut read = false;
                for _ in 0..bae_anim::SAMPLE_ROUNDS {
                    if !samples.has_requests() {
                        break;
                    }
                    read = true;
                    let mut frames = crate::eval::EvaluatorFrames {
                        stage: job.stage,
                        evaluator: &mut *evaluator,
                    };
                    renderer
                        .read_samples(&samples, &rc, job.request, Some(&mut frames))
                        .map_err(at)?;
                    renderer.wait_samples(&samples).map_err(at)?;
                    rc = evaluator.evaluate(job.stage, job.comp, *time).map_err(at)?;
                }
                if !read || stopped == bae_gpu::stopped_submissions() {
                    break;
                }
                // What was read may be missing.
                if tries == bae_gpu::DRAWN_AGAIN {
                    return Err(GpuError::Stopped.into());
                }
                samples.clear();
                rc = evaluator.evaluate(job.stage, job.comp, *time).map_err(at)?;
            }
            let eval = t0.elapsed();
            // Back-pressure belongs before submitting the next frame. A full
            // staging ring already represents the requested in-flight limit.
            collect(&mut run, renderer, evaluator, job, left_under_way(depth))?;
            let t1 = Instant::now();
            let submissions = bae_gpu::stopped_submissions();
            let rendered = match render_frame(renderer, evaluator, job, &rc, index, cancel) {
                Err(RenderError::Canceled) => {
                    stopped = true;
                    break;
                }
                frame => frame.map_err(at)?,
            };
            for f in &rendered.effect_failures {
                failures
                    .entry(f.clone())
                    .or_default()
                    .push(frame.unwrap_or(index as i64));
            }
            let number = frame.unwrap_or(index as i64);
            for s in &rendered.effect_shortages {
                let known = short_effects.iter_mut().find(|e| e.shortage.path == s.path);
                match known {
                    Some(e) => {
                        e.shortage.used = e.shortage.used.min(s.used);
                        e.shortage.asked = e.shortage.asked.max(s.asked);
                        if e.frames.last() != Some(&number) {
                            e.frames.push(number);
                        }
                    }
                    None => short_effects.push(ShortEffect {
                        shortage: s.clone(),
                        frames: vec![number],
                    }),
                }
            }
            run.note_bars(&rendered, number, job.settings)?;
            let render = t1.elapsed();
            run.stats.eval += eval;
            run.stats.render += render;
            if let Some(preview) = job.preview
                && previewed.is_none_or(|t| t.elapsed() >= PREVIEW_INTERVAL)
            {
                let target = renderer.output_texture(
                    &rendered,
                    OutputAlpha::Premultiplied,
                    preview_target.take(),
                );
                preview(*time, &target);
                preview_target = Some(target);
                previewed = Some(Instant::now());
            }
            for w in early_warnings
                .into_iter()
                .chain(evaluator.take_warnings())
                .chain(rendered.warnings.iter().cloned())
            {
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
            if run.sink.is_none() {
                let rendered_size = rendered.image.texel_size();
                run.readback
                    .set_geometry(job.settings.resize, job.settings.final_crop(rendered_size));
                let size = job.settings.final_size(rendered_size).ok_or_else(|| {
                    RenderError::Other("the output module's crop leaves no pixels".into())
                })?;
                run.sink = Some(Sink::create(
                    &*evaluator,
                    job,
                    sequence,
                    size,
                    job.settings
                        .start_number
                        .unwrap_or_else(|| frame.unwrap_or_default()),
                    float_work,
                )?);
            }
            let pending = Pending {
                comp: rc,
                stopped: submissions,
                index,
                frame: *frame,
                time: *time,
                eval,
                render,
                draws: rendered.stats.draws,
                draw_calls: rendered.stats.draw_calls,
            };
            run.submit(renderer, &rendered, pending).map_err(at)?;
            drop(rendered);
            let left = if depth == 1 { 0 } else { depth };
            collect(&mut run, renderer, evaluator, job, left)?;
        }
        // Frames already rendered (in flight on the GPU) are written too.
        collect(&mut run, renderer, evaluator, job, 0)
    });
    if let Err(error) = result {
        if let Some(sink) = run.sink.take() {
            sink.close();
        }
        return Err(error);
    }
    let drain = Instant::now();
    let written = match run.sink.take() {
        Some(sink) => sink.finish(job.times.len())?,
        None => SinkReport::default(),
    };
    let mut stats = run.stats;
    stats.drain = drain.elapsed();
    stats.frames = run.frames.len();
    stats.readback_copy += written.copy;
    stats.encode = written.encode;
    stats.write = written.write;
    stats.files = written.files;
    stats.bytes = written.bytes;
    stats.encoder_threads = written.threads;
    stats.wall = started.elapsed();
    let failed_effects: Vec<FailedEffect> = failures
        .into_iter()
        .map(|(f, frames)| FailedEffect {
            effect: f.effect,
            message: f.message,
            frames,
        })
        .collect();
    warnings.extend(failed_effects.iter().map(FailedEffect::warning));
    warnings.extend(short_effects.iter().map(ShortEffect::warning));
    let failed_footage: Vec<FailedFootage> = run
        .bars
        .into_iter()
        .map(|((file, message), (layers, frames))| FailedFootage {
            file,
            layers,
            message,
            frames,
        })
        .collect();
    // The per-frame sentences of the bars say it again: the summary replaces
    // them.
    warnings.retain(|w| !w.contains("colour bars are drawn"));
    warnings.extend(failed_footage.iter().map(FailedFootage::warning));
    if written.no_constant_bit_rate {
        warnings.push(NO_CONSTANT_BIT_RATE.to_owned());
    }
    Ok(ExportReport {
        frames: run.frames,
        stats,
        warnings,
        failed_effects,
        short_effects,
        failed_footage,
        stopped,
        no_constant_bit_rate: written.no_constant_bit_rate,
    })
}

#[cfg(test)]
mod ahead_tests {
    use super::*;

    /// A frame that takes longer to draw than an export waits, and once lacks something, is
    /// drawn again and good; one that always lacks something fails.
    #[test]
    fn drawing_does_not_count_as_waiting() {
        let wait = Duration::from_millis(20);
        let mut drawn = 0;
        let slow = || {
            std::thread::sleep(2 * wait);
            drawn += 1;
            Ok(drawn)
        };
        assert_eq!(until_complete(wait, slow, |n| *n < 2).unwrap(), 2);
        assert!(until_complete(wait, || Ok(()), |()| true).is_err());
    }

    /// An effect that looks at the comp's layers (an AE plug-in) is told the
    /// same of them in an export as in a frame on its own.
    #[test]
    fn an_export_says_all_of_the_layers() {
        let mut scene = crate::fixture::SceneBuilder::new();
        let rate = bae_model::FrameRate::FPS_30;
        let comp = scene.comp("main", 40, 24, rate, Time::ONE_SECOND).unwrap();
        let red = [1.0, 0.0, 0.0, 1.0];
        scene
            .solid_layer(&comp, "red", red, [40, 24], [0.0; 2])
            .unwrap();
        let stage = scene.into_stage();
        let mut evaluator = crate::AnimEvaluator::new(None);
        let rc = evaluator.evaluate(&stage, &comp, Time::ZERO).unwrap();
        let frames = Ahead {
            inner: crate::eval::EvaluatorFrames {
                stage: &stage,
                evaluator: &mut evaluator,
            },
            next: Vec::new(),
        };
        let told =
            crate::graph::scene_layers(&rc, Some(&frames), crate::effect::LayerDetail::Trees);
        assert!(told[0].facts.as_ref().unwrap().source.is_some());
        assert!(told[0].tree.is_some());
        let own =
            crate::graph::scene_layers(&rc, Some(&frames.inner), crate::effect::LayerDetail::Trees);
        assert_eq!(told, own);
    }
}

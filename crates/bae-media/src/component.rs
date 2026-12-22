//! In-process optional decoder. Resolve only the pinned ABI in BAE's data
//! directory. No system search, external executable or temporary movie.
use crate::{
    AlphaMode, ColorInfo, CpuFrame, FrameRate, FrameRequest, GpuFrame, MediaError, MediaFormat,
    MediaGpu, MediaInfo, MediaKind, MediaSource, PixelAspect, SampleType, VideoInfo,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};
const BRIDGE_SLOTS: usize = 3;
const LOOKAHEAD: usize = 2;

mod admission;
#[cfg(windows)]
mod cuda;
mod ffi;
#[cfg(all(windows, target_arch = "x86_64"))]
mod install;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use install::install;
mod pixels;
mod queue;
mod reader;
mod sound;
use reader::Reader;
pub(crate) use sound::Sound;
/// Directory for the separately installed shared libraries.
pub fn directory() -> Option<PathBuf> {
    bae_platform::dirs::AppDirs::resolve()
        .ok()
        .map(|d| d.data.join("Decoders").join("ffmpeg"))
}
/// Every required library and entry point must be available at the expected ABI.
pub fn installed() -> bool {
    ffi::api().is_some()
}

const MOVIES: &[&str] = &[
    "mp4", "mov", "m4v", "qt", "3gp", "mkv", "avi", "webm", "wmv", "mxf", "mts", "m2ts", "ts",
    "gif", "mpg", "mpeg", "vob", "m1v", "m2v", "flv", "dv", "dif", "h263", "263", "ogv",
];
pub(crate) fn supports(path: &Path) -> bool {
    crate::audio::is_audio_file(path)
        || path
            .extension()
            .is_some_and(|ext| MOVIES.iter().any(|s| ext.eq_ignore_ascii_case(s)))
}
fn dimensions(path: &Path, w: i32, h: i32) -> Result<(u32, u32), MediaError> {
    if !(1..=32768).contains(&w)
        || !(1..=32768).contains(&h)
        || i64::from(w) * i64::from(h) > 134_217_728
    {
        return Err(MediaError::decode(path, "invalid video dimensions"));
    }
    Ok((w as u32, h as u32))
}
fn metadata(reader: &Reader) -> Result<MediaInfo, MediaError> {
    let s = reader.stream();
    let p = reader.params();
    let (width, height) = dimensions(&reader.path, p.width, p.height)?;
    let rate = if s.rate.valid() { s.rate } else { s.guessed };
    if !rate.valid() {
        return Err(MediaError::decode(&reader.path, "unknown frame rate"));
    }
    let count = if s.frames > 0 {
        Some(s.frames as u64)
    } else {
        reader
            .duration(s)
            .map(|v| (v * rate.seconds()).round().max(1.) as u64)
    };
    let aspect = if p.aspect.valid() {
        PixelAspect::new(p.aspect.num as u32, p.aspect.den as u32)
    } else {
        PixelAspect::new(1, 1)
    };
    let pixel = pixels::descriptor(reader.api, p.format)?;
    let depth = pixel.planes[0].bits as u8;
    let rgb = pixel.flags & 32 != 0;
    let video = VideoInfo {
        width,
        height,
        frame_rate: Some(FrameRate::new(rate.num as u32, rate.den as u32)),
        frame_count: count,
        pixel_aspect: aspect,
        bit_depth: depth,
        sample_type: SampleType::UInt,
        alpha: if pixel.flags & 128 != 0 {
            AlphaMode::Straight
        } else {
            AlphaMode::Opaque
        },
        alpha_unlabeled: false,
        matte: [0; 3],
        color: ColorInfo::from_cicp(
            p.primaries as u8,
            p.transfer as u8,
            if rgb { 0 } else { p.matrix as u8 },
            rgb || p.range == 2,
        ),
        codec: reader.name(p),
    };
    Ok(MediaInfo {
        path: reader.path.clone(),
        kind: MediaKind::Movie,
        format: "ffmpeg".into(),
        video: Some(video),
        audio: reader.audio_tracks(),
        timecode: None,
        sequence: None,
    })
}
#[derive(Debug)]
pub(crate) struct Movies;
impl MediaFormat for Movies {
    fn id(&self) -> &str {
        "ffmpeg"
    }
    fn extensions(&self) -> &[&str] {
        MOVIES
    }
    fn sniff(&self, _: &[u8]) -> bool {
        false
    }
    fn priority(&self) -> i32 {
        -1
    }
    fn is_image(&self) -> bool {
        false
    }
    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let cancel = Arc::new(AtomicBool::new(false));
        #[cfg(windows)]
        let try_hw = crate::media_foundation::hardware_enabled();
        #[cfg(not(windows))]
        let try_hw = cfg!(target_os = "macos");
        let reader = Reader::open(
            path,
            0,
            if crate::memory::decoder_pressure() == bae_platform::memory::Pressure::Critical {
                reader::Mode::Compact
            } else if try_hw {
                reader::Mode::Auto
            } else {
                reader::Mode::Software
            },
            cancel,
        )?;
        let info = metadata(&reader)?;
        let orientation = crate::mp4::read_moov(path)
            .as_deref()
            .and_then(crate::mp4::orientation)
            .unwrap_or_default();
        let display = crate::orientation::Display::new(&info, orientation);
        let video = info.video.as_ref().unwrap();
        Ok(Box::new(Movie {
            queue: queue::Queue::new(reader, video.frame_rate.unwrap(), video.frame_count),
            info,
            display,
            #[cfg(windows)]
            bridge: None,
        }))
    }
}
struct Movie {
    queue: queue::Queue,
    info: MediaInfo,
    display: crate::orientation::Display,
    #[cfg(windows)]
    bridge: Option<cuda::Bridge>,
}
impl Movie {
    fn get(&mut self, index: i64) -> Result<reader::Image, MediaError> {
        crate::source::check_index(&self.info, index)?;
        self.queue.get(index)
    }
    fn cpu_picture<'a>(
        &'a self,
        img: &'a mut reader::Image,
    ) -> Result<pixels::Picture<'a>, MediaError> {
        crate::timing::note_decoder(
            match img.frame().format {
                ffi::CUDA => "FFmpeg NVDEC readback",
                ffi::VIDEOTOOLBOX => "FFmpeg VideoToolbox",
                _ => "FFmpeg software",
            }
            .into(),
        );
        img.download()?;
        pixels::Picture::new(
            img.api,
            img.frame(),
            self.info.video.as_ref().unwrap(),
            self.display.orientation,
        )
    }
}
impl MediaSource for Movie {
    fn native_read_ahead(&self) -> u64 {
        if self.queue.compact() {
            0
        } else {
            LOOKAHEAD as u64
        }
    }

    fn conserve_memory(&mut self) -> Result<(), MediaError> {
        if self.queue.compact() {
            return Ok(());
        }
        let video = self.info.video.as_ref().unwrap();
        let cancel = self.queue.cancel();
        cancel.store(false, std::sync::atomic::Ordering::Release);
        let reader = Reader::open(&self.info.path, 0, reader::Mode::Compact, cancel)?;
        self.queue = queue::Queue::new(reader, video.frame_rate.unwrap(), video.frame_count);
        #[cfg(windows)]
        {
            self.bridge = None;
        }
        Ok(())
    }

    fn info(&self) -> &MediaInfo {
        self.display.info(&self.info)
    }
    fn interrupt_handle(&self) -> Option<Arc<AtomicBool>> {
        Some(self.queue.cancel())
    }
    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        let mut img = self.get(request.index)?;
        self.cpu_picture(&mut img)?.cpu()
    }
    fn decode_gpu(
        &mut self,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        let mut img = self.get(request.index)?;
        #[cfg(windows)]
        if img.frame().format == ffi::CUDA {
            let frame = img.frame();
            let video = self.info.video.as_ref().unwrap();
            let result = (|| {
                if self.bridge.is_none() {
                    self.bridge = Some(cuda::Bridge::new(gpu, img.api, frame)?);
                }
                self.bridge.as_mut().unwrap().convert(
                    gpu,
                    request,
                    frame,
                    video,
                    self.display.orientation,
                )
            })();
            match result {
                Ok(out) => {
                    crate::timing::note_decoder("FFmpeg NVDEC D3D12".into());
                    return Ok(out);
                }
                Err(e) => {
                    tracing::warn!("Direct CUDA handoff unavailable: {e}");
                    self.bridge = None;
                    // Avoid a device-to-host transfer on every subsequent
                    // frame when the renderer uses a different adapter.
                    let reader = Reader::open(
                        &self.info.path,
                        0,
                        reader::Mode::Software,
                        self.queue.cancel(),
                    )?;
                    self.queue =
                        queue::Queue::new(reader, video.frame_rate.unwrap(), video.frame_count);
                    img = self.get(request.index)?;
                }
            }
        }
        self.cpu_picture(&mut img)?.gpu(request, gpu)
    }
}

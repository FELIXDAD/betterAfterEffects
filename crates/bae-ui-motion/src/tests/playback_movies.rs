//! Playing a comp of many movies that lie on a slow drive: how often each of
//! their frames is read and decoded, and whether playback stays steady when
//! the drive is too slow for real time.
//!
//! The movies are made up ([`Slow`]): reading one takes its turn on a link all
//! of them share, and what is read is counted. Everything above is what the
//! viewer uses.

use super::Harness;
use crate::gpu_preview::{PreviewEffects, PreviewSources};
use crate::playback::PlaybackPreview;
use bae_gpu::{GpuContext, GpuContextDescriptor, viewport::ViewportTextureRegistry};
use bae_media::{
    AlphaMode, ColorInfo, CpuFrame, FrameCache, FrameRequest, GpuFrame, MediaError, MediaFormat,
    MediaFormats, MediaGpu, MediaInfo, MediaKind, MediaLibrary, MediaSource, PixelAspect,
    SampleType, VideoInfo,
};
use bae_model::{FrameRate, PrimPath, Time, TimeRange, Value};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RATE: FrameRate = FrameRate::FPS_30;

/// The drive: so many bytes a second, one read after another.
struct Link {
    rate: f64,
    free: Mutex<Instant>,
}

impl Link {
    fn read(&self, bytes: u64) {
        let done = {
            let mut free = self.free.lock().unwrap();
            *free = (*free).max(Instant::now()) + Duration::from_secs_f64(bytes as f64 / self.rate);
            *free
        };
        std::thread::sleep(done.saturating_duration_since(Instant::now()));
    }
}

/// A movie format: `<name>.slow`, and pictures `<name>.still` ([`Self::still`] pixels
/// wide and high).
#[derive(Clone)]
struct Slow {
    link: Arc<Link>,
    /// Bytes a frame takes in the file, and how long decoding it takes.
    bytes: u64,
    decode: Duration,
    size: [u32; 2],
    frames: u64,
    still: u32,
    /// How often each frame was read.
    reads: Arc<Mutex<HashMap<(PathBuf, i64), u32>>>,
}

impl MediaFormat for Slow {
    fn id(&self) -> &str {
        "slow"
    }

    fn extensions(&self) -> &[&str] {
        &["slow", "still"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(b"slow")
    }

    fn is_image(&self) -> bool {
        false
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        Ok(Box::new(SlowSource {
            format: self.clone(),
            info: self.info(path),
        }))
    }
}

impl Slow {
    fn info(&self, path: &Path) -> MediaInfo {
        let still = path.extension().is_some_and(|e| e == "still");
        let [width, height] = if still { [self.still; 2] } else { self.size };
        MediaInfo {
            path: path.to_owned(),
            kind: if still {
                MediaKind::Still
            } else {
                MediaKind::Movie
            },
            format: "slow".into(),
            video: Some(VideoInfo {
                width,
                height,
                pixel_aspect: PixelAspect::SQUARE,
                frame_rate: (!still).then_some(RATE),
                frame_count: (!still).then_some(self.frames),
                bit_depth: 12,
                sample_type: SampleType::UInt,
                color: ColorInfo::srgb(),
                alpha: AlphaMode::Straight,
                alpha_unlabeled: false,
                matte: [0; 3],
                codec: "slow".into(),
            }),
            audio: Vec::new(),
            timecode: None,
            sequence: None,
        }
    }
}

struct SlowSource {
    format: Slow,
    info: MediaInfo,
}

impl MediaSource for SlowSource {
    fn info(&self) -> &MediaInfo {
        &self.info
    }

    fn decode_cpu(&mut self, _: &FrameRequest) -> Result<CpuFrame, MediaError> {
        Err(MediaError::Unsupported("only on the GPU".into()))
    }

    fn decode_gpu(
        &mut self,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        let format = &self.format;
        let frame = (self.info.path.clone(), request.index);
        *format.reads.lock().unwrap().entry(frame).or_default() += 1;
        format.link.read(format.bytes);
        std::thread::sleep(format.decode);
        let video = self.info.video.as_ref().unwrap();
        let [width, height] =
            [video.width, video.height].map(|n| n.div_ceil(u32::from(request.downscale.max(1))));
        Ok(GpuFrame {
            channels: None,
            part: None,
            ink: None,
            texture: gpu.create_frame_texture(width, height)?,
            alpha: AlphaMode::Premultiplied,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        })
    }
}

fn path(v: &serde_json::Value) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

fn number(name: &str, default: f64) -> f64 {
    std::env::var(name).map_or(default, |v| v.parse().unwrap())
}

/// A comp of `shots` one after another, `movies` in each, playing.
struct Play {
    worker: PlaybackPreview,
    h: Harness,
    comp: PrimPath,
    slow: Slow,
    registry: Arc<ViewportTextureRegistry>,
    range: TimeRange,
    library: Arc<MediaLibrary>,
    _media: Arc<MediaGpu>,
    _dir: tempfile::TempDir,
}

impl Play {
    /// The last shot has `stills`, too.
    fn new(slow: Slow, shots: u32, [movies, stills]: [u32; 2], cache: u64) -> Option<Self> {
        // Its own: every renderer on it reads footage with this library.
        let gpu = GpuContext::new_headless(GpuContextDescriptor {
            validation: false,
            ..GpuContextDescriptor::default().with_env()
        })
        .ok()?;
        let formats = MediaFormats::from_formats([Arc::new(slow.clone()) as Arc<dyn MediaFormat>]);
        let library = Arc::new(MediaLibrary::new(formats, Arc::new(FrameCache::new(cache))));
        let media = bae_render::footage::share_library(&gpu, &library);
        let dir = tempfile::tempdir().unwrap();
        let mut h = Harness::new();
        let mut modules = bae_app::AppBuilder::new();
        modules.add_module(bae_effects::EffectsModule);
        let mut app = modules.build();
        h.resources.insert(PreviewEffects(app.registry()));
        h.resources.insert(PreviewSources(app.registry()));
        let [width, height] = slow.size;
        let length = RATE.frame_to_time(slow.frames as i64 * i64::from(shots));
        let comp = path(
            &h.run(
                "comp.create",
                json!({"name": "Movies", "width": width, "height": height, "fps": 30,
                    "duration": length}),
            )["path"],
        );
        for s in 0..shots {
            let stills = if s + 1 == shots { stills } else { 0 };
            for m in 0..movies + stills {
                let kind = if m < movies { "slow" } else { "still" };
                let file = dir.path().join(format!("{s}-{m}.{kind}"));
                std::fs::write(&file, b"slow").unwrap();
                let attrs = slow.info(&file).asset_attributes();
                let attrs: std::collections::BTreeMap<_, _> = attrs.into_iter().collect();
                let item = h.run(
                    "item.import",
                    json!({"files": [{"path": file, "attrs": attrs}]}),
                );
                let layer = h.run(
                    "layer.create",
                    json!({"comp": comp, "kind": "footage", "source": item["items"][0],
                        "start": RATE.frame_to_time(slow.frames as i64 * i64::from(s))}),
                );
                h.run(
                    "attr.set",
                    json!({"path": layer["path"], "attr": "transform:opacity",
                        "value": Value::Float(50.0)}),
                );
            }
        }
        let registry = Arc::new(ViewportTextureRegistry::new());
        let worker = PlaybackPreview::new(gpu, registry.clone());
        Some(Self {
            worker,
            h,
            comp,
            slow,
            registry,
            range: TimeRange::new(Time::ZERO, length),
            library,
            _media: media,
            _dir: dir,
        })
    }

    /// Whether the picture of `frame` is there.
    fn shows(&mut self, frame: i64, resolution: u32) -> bool {
        for e in self.registry.snapshot() {
            if e.texture.is_some() && e.display_handle.is_none() {
                self.registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        let time = RATE.frame_to_time(frame);
        let shown = self.worker.poll(
            &self.h.stage,
            &self.h.resources,
            &self.comp,
            time,
            RATE,
            self.range,
            false,
            0,
            [resolution; 2],
            false,
            &self.h.ctx,
        );
        shown.is_some_and(|(_, at, _)| at == time)
    }

    fn reads(&self) -> (u32, usize, u32) {
        let reads = self.slow.reads.lock().unwrap();
        let most = reads.values().copied().max().unwrap_or(0);
        (reads.values().sum(), reads.len(), most)
    }
}

/// `BAE_MOVIES=10 BAE_SHOTS=3 BAE_LINK=250 BAE_CACHE=1938 BAE_MB=1 BAE_DECODE=15
/// BAE_LENGTH=90 BAE_STILLS=0 BAE_STILL=8000 BAE_PLAY_RES=2 BAE_DRAW=0 cargo test -p bae-ui-motion --lib
/// movies_on_a_slow_drive -- --ignored --nocapture`: 4K movies, `BAE_MB` in the file
/// for each frame, drawn at half size; each frame takes `BAE_DRAW` ms more to draw.
#[test]
#[ignore = "measurement"]
fn movies_on_a_slow_drive() {
    let slow = Slow {
        link: Arc::new(Link {
            rate: number("BAE_LINK", 250.0) * 1e6,
            free: Mutex::new(Instant::now()),
        }),
        bytes: (number("BAE_MB", 1.0) * 1e6) as u64,
        decode: Duration::from_secs_f64(number("BAE_DECODE", 15.0) / 1e3),
        size: [
            number("BAE_WIDTH", 3840.0) as u32,
            number("BAE_HEIGHT", 2160.0) as u32,
        ],
        frames: number("BAE_LENGTH", 90.0) as u64,
        still: number("BAE_STILL", 8000.0) as u32,
        reads: Arc::default(),
    };
    let shots = number("BAE_SHOTS", 3.0);
    let layers = [("BAE_MOVIES", 10.0), ("BAE_STILLS", 0.0)].map(|(k, v)| number(k, v) as u32);
    let cache = (number("BAE_CACHE", 1938.0) as u64) << 20;
    let resolution = number("BAE_PLAY_RES", 2.0) as u32;
    let length = slow.frames as i64 * shots as i64;
    let mut play = Play::new(slow, shots as u32, layers, cache).expect("a GPU");
    play.worker
        .set_ram_budget((number("BAE_RAM", 1024.0) as u64) << 20);
    let drawing = Duration::from_secs_f64(number("BAE_DRAW", 0.0) / 1e3);
    play.worker.slow_down(drawing);
    while !play.shows(0, resolution) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let start = Instant::now();
    let (mut frame, mut due) = (0, start);
    // The frames that came late, and by how much.
    let mut late = Vec::new();
    let mut second = (Instant::now(), 0, play.reads());
    while frame < length {
        if Instant::now() >= due && play.shows(frame, resolution) {
            let behind = due.elapsed().as_millis();
            if frame > 0 && behind > 34 {
                late.push(format!("{frame}: {behind} ms"));
            }
            frame += 1;
            due = (due + Duration::from_secs_f64(1.0 / 30.0)).max(Instant::now());
        }
        if second.0.elapsed() >= Duration::from_secs(1) {
            let (all, frames, most) = play.reads();
            let stats = play.library.cache().stats();
            println!(
                "{:5.1} s: at frame {frame:4}, {:3} shown, {:4} reads ({:4} of them again, one {most} times), {} decoders, {} MiB of decoded frames, {} kept in RAM",
                start.elapsed().as_secs_f64(),
                frame - second.1,
                all - second.2.0,
                (all - second.2.0) as i64 - (frames - second.2.1) as i64,
                play.library.decoders().0,
                stats.bytes >> 20,
                play.worker.cached_in_ram(),
            );
            second = (Instant::now(), frame, (all, frames, most));
        }
        assert!(start.elapsed() < Duration::from_secs(240), "too slow");
        std::thread::sleep(
            due.saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(1), Duration::from_millis(8)),
        );
    }
    let (all, frames, most) = play.reads();
    println!(
        "{length} frames in {:.1} s, {:.1} a second; {frames} frames of movies read {all} times, one {most} times",
        start.elapsed().as_secs_f64(),
        length as f64 / start.elapsed().as_secs_f64(),
    );
    println!("came late: {}", late.join(", "));
}

/// A shot of many pictures begins: they were decoded while the frames before it
/// played, and none of them twice.
#[test]
fn the_pictures_of_a_shot_are_ready_before_it_plays() {
    const SHOT: i64 = 45;
    const STILLS: usize = 12;
    let slow = Slow {
        link: Arc::new(Link {
            rate: 1e12,
            free: Mutex::new(Instant::now()),
        }),
        bytes: 1,
        decode: Duration::from_millis(5),
        size: [160, 90],
        frames: SHOT as u64,
        still: 160,
        reads: Arc::default(),
    };
    let Some(mut play) = Play::new(slow, 2, [1, STILLS as u32], 64 << 20) else {
        return;
    };
    // Room for a few frames: those drawn ahead do not get to the next shot.
    play.worker.set_ram_budget(8 * 160 * 90 * 4);
    let read = |play: &Play| {
        let reads = play.slow.reads.lock().unwrap();
        let stills = reads.iter().filter(|((path, _), _)| {
            let kind = path.extension().and_then(|e| e.to_str());
            kind == Some("still")
        });
        stills.map(|(_, n)| *n).collect::<Vec<u32>>()
    };
    let deadline = super::hang_deadline();
    for frame in 0..=20 {
        while !play.shows(frame, 1) {
            assert!(Instant::now() < deadline, "frame {frame}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    while read(&play).len() < STILLS {
        assert!(play.shows(20, 1) || Instant::now() < deadline);
        assert!(Instant::now() < deadline, "{:?}", read(&play));
        std::thread::sleep(Duration::from_millis(1));
    }
    let drawn = |play: &Play| play.worker.saved_in_ram(RATE.frame_to_time(SHOT));
    assert!(!drawn(&play), "the shot was drawn already");
    // The playhead jumps back: the room is free at once, and later they come again.
    let ready = |play: &Play| play.library.cache().stats().needed >= STILLS as u64 * 160 * 160 * 8;
    assert!(ready(&play));
    play.shows(3, 1);
    assert!(!ready(&play));
    // (On to frames that were not drawn yet: pictures are looked for with a frame that is
    // drawn, and up to 20, and some after it, they may all be in RAM still.)
    for frame in 3..=32 {
        while !play.shows(frame, 1) {
            assert!(Instant::now() < deadline, "frame {frame}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    while !ready(&play) {
        assert!(Instant::now() < deadline, "not looked for again");
        play.shows(32, 1);
        std::thread::sleep(Duration::from_millis(1));
    }
    play.worker.stop();
    assert!(!ready(&play));
    for frame in 21..SHOT + 10 {
        while !play.shows(frame, 1) {
            assert!(Instant::now() < deadline, "frame {frame}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(read(&play), [1; STILLS]);
}

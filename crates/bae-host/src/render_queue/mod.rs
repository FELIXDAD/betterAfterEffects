//! The render queue (AE: Composition ▸ Add to Render Queue): what is in it, its templates,
//! file names and what scripts see of it, and the thread that renders it one item after
//! another through the export pipeline ([`bae_render::export_frames`]: async readback,
//! parallel encoders), with progress and cancel. The panel is `bae_ui_motion::render_queue`.
//!
//! The stage is snapshotted when Render is pressed (later edits do not affect the running
//! render, as in AE), and the worker has its own renderer on the shared GPU context. The queue
//! is runtime state of the app ([`SharedRenderQueue`] resource), not project data.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use bae_anim::LayerQuality;
use bae_app::{Registry, Resources};
use bae_gpu::GpuContext;
use bae_i18n::tr;
use bae_model::{FrameRate, PrimPath, Stage, Time};
use bae_motion::query::{self, CompInfo};
use bae_platform::disk::WriteProblem;
use bae_render::{
    AnimEvaluator, ExportAlpha, ExportFormat, ExportJob, ExportSettings, LayerSwitchUse, ProxyUse,
    RenderError, RenderPurpose, RenderRequest, Renderer, RendererConfig, SourceProvider, SwitchUse,
    existing_files, export_frames,
};

mod claims;
pub mod filenames;
mod log;
pub mod scripting;
pub mod templates;
pub mod zh;
pub use log::{LogMode, RenderLog};
pub use templates::{Library, Purpose, Span, Store, Template};

/// The menu never waits for Media Foundation enumeration on the UI thread.
pub fn ui_format_available(format: ExportFormat) -> bool {
    #[cfg(windows)]
    if let Some(codec) = mf_codec(format) {
        return bae_media::media_foundation::cached_encoder_availability(codec) == Some(true);
    }
    format_available(format)
}

/// See [`RenderQueue::repaint`].
#[derive(Clone)]
pub struct Repaint(pub Arc<dyn Fn(bool) + Send + Sync>);

impl std::fmt::Debug for Repaint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Repaint")
    }
}

/// Enter / Return in the Render Queue panel: Render.
pub const START: &str = "motion.comp.start_rendering";

pub const NO_LOG: &str = "The render log could not be written: {error}";

/// Formats offered in the panel and by `bae render --format`.
/// WAV comes last, as in AE's Format menu.
pub const FORMATS: &[ExportFormat] = &[
    ExportFormat::Png,
    ExportFormat::Tiff,
    ExportFormat::Jpeg,
    ExportFormat::Exr,
    ExportFormat::H264,
    ExportFormat::Hevc,
    #[cfg(any(windows, target_os = "macos"))]
    ExportFormat::QuickTimeH264,
    #[cfg(any(windows, target_os = "macos"))]
    ExportFormat::QuickTimeHevc,
    #[cfg(target_os = "macos")]
    ExportFormat::ProRes422,
    ExportFormat::ProRes,
    ExportFormat::ProRes4444,
    ExportFormat::QuickTimeAnimation,
    ExportFormat::Wav,
];

/// Available render presets use the composition's work area. Field rendering
/// and multi-machine output require export modes the renderer does not provide.
/// The last: Motion Blur and Frame Blending, the same in each (AE 26.2.1).
pub const RS_TEMPLATES: [(&str, Option<QueueResolution>, ProxyUse, SwitchUse); 5] = [
    (
        "Best Settings",
        Some(QueueResolution::Full),
        ProxyUse::None,
        SwitchUse::Checked,
    ),
    ("DV Settings", None, ProxyUse::None, SwitchUse::Checked),
    (
        "Multi-Machine Settings",
        None,
        ProxyUse::None,
        SwitchUse::Checked,
    ),
    (
        "Current Settings",
        Some(QueueResolution::Current),
        ProxyUse::Current,
        SwitchUse::Current,
    ),
    (
        "Draft Settings",
        Some(QueueResolution::Half),
        ProxyUse::Current,
        SwitchUse::Off,
    ),
];

/// Render Settings ▸ Motion Blur and Frame Blending, in AE's menu order.
pub const SWITCH_USES: [(SwitchUse, &str); 3] = [
    (SwitchUse::Current, "Current Settings"),
    (SwitchUse::Checked, "On for Checked Layers"),
    (SwitchUse::Off, "Off for All Layers"),
];

/// The menu entry of `v`.
pub fn label_of<T: PartialEq>(entries: &[(T, &'static str)], v: &T) -> &'static str {
    entries.iter().find(|(e, _)| e == v).map_or("", |(_, l)| l)
}

/// Render Settings ▸ Quality, in AE's menu order.
pub const QUALITIES: [(Option<LayerQuality>, &str); 4] = [
    (None, "Current Settings"),
    (Some(LayerQuality::Best), "Best"),
    (Some(LayerQuality::Draft), "Draft"),
    (Some(LayerQuality::Wireframe), "Wireframe"),
];

/// Render Settings ▸ Effects, the same.
pub const EFFECT_USES: [(SwitchUse, &str); 3] = [
    (SwitchUse::Current, "Current Settings"),
    (SwitchUse::Checked, "All On"),
    (SwitchUse::Off, "All Off"),
];

/// Render Settings ▸ Solo Switches and Guide Layers.
pub const LAYER_USES: [(bool, &str); 2] = [(true, "Current Settings"), (false, "All Off")];

/// Render Settings ▸ Proxy Use, in AE's menu order.
pub const PROXY_USES: [(ProxyUse, &str); 4] = [
    (ProxyUse::Current, "Current Settings"),
    (ProxyUse::All, "Use All Proxies"),
    (ProxyUse::CompsOnly, "Use Comp Proxies Only"),
    (ProxyUse::None, "Use No Proxies"),
];

/// What BAE writes for an Output Module template: format, channels, video
/// bit rate.
pub type OmSettings = (ExportFormat, Channels, f64);

/// AE 26's Output Module templates in its menu order and what BAE writes for
/// them (`None`: greyed, a format BAE does not write).
pub const OM_TEMPLATES: [(&str, Option<OmSettings>); 12] = [
    ("Multi-Machine Sequence", None),
    (
        "TIFF Sequence with Alpha",
        Some((
            ExportFormat::Tiff,
            Channels::RgbAlpha,
            DEFAULT_BIT_RATE_MBPS,
        )),
    ),
    ("AIFF 48kHz", None),
    (
        "H.264 - Match Render Settings - 40 Mbps",
        Some((ExportFormat::H264, Channels::Rgb, 40.0)),
    ),
    (
        "H.264 - Match Render Settings - 15 Mbps",
        Some((ExportFormat::H264, Channels::Rgb, 15.0)),
    ),
    (
        "H.264 - Match Render Settings - 5 Mbps",
        Some((ExportFormat::H264, Channels::Rgb, 5.0)),
    ),
    ("Photoshop", None),
    (
        "High Quality with Alpha",
        Some((
            ExportFormat::ProRes4444,
            Channels::RgbAlpha,
            DEFAULT_BIT_RATE_MBPS,
        )),
    ),
    // AE 26: QuickTime Animation ('rle '), every frame a key frame.
    (
        "Lossless with Alpha",
        Some((
            ExportFormat::QuickTimeAnimation,
            Channels::RgbAlpha,
            DEFAULT_BIT_RATE_MBPS,
        )),
    ),
    // AE 26: QuickTime Animation, the alpha channel as grey, no sound.
    (
        "Alpha Only",
        Some((
            ExportFormat::QuickTimeAnimation,
            Channels::Alpha,
            DEFAULT_BIT_RATE_MBPS,
        )),
    ),
    (
        "Lossless",
        Some((
            ExportFormat::QuickTimeAnimation,
            Channels::Rgb,
            DEFAULT_BIT_RATE_MBPS,
        )),
    ),
    // AE 26: Apple ProRes 422 ('apcn').
    (
        "High Quality",
        Some((
            ExportFormat::ProRes422,
            Channels::Rgb,
            DEFAULT_BIT_RATE_MBPS,
        )),
    ),
];

/// AE's Pre-Render Default output module (Edit ▸ Templates ▸ Output
/// Module), what Composition ▸ Pre-render… queues: Lossless in AE 26.2.1
/// (its preferences' "Pre-render OM Index" names 无损, and a Pre-render
/// item gets that output module).
pub const PRE_RENDER_TEMPLATE: &str = "Lossless";

/// What the Pre-Render Default output module writes.
fn pre_render_settings() -> OmSettings {
    OM_TEMPLATES
        .iter()
        .find(|(name, _)| *name == PRE_RENDER_TEMPLATE)
        .and_then(|(_, settings)| *settings)
        .expect("Lossless is a built-in template")
}

/// The Output Module template an item's settings match, if any.
pub fn om_template(item: &QueueOutput) -> Option<&'static str> {
    if !item.plain() {
        return None;
    }
    OM_TEMPLATES.iter().find_map(|(name, t)| {
        let (f, c, rate) = (*t)?;
        let rate_matches = !has_bit_rate(f) || (item.bit_rate_mbps - rate).abs() < 1e-6;
        (item.format == f && item.channels == c && rate_matches).then_some(*name)
    })
}

#[cfg(windows)]
pub fn mf_codec(format: ExportFormat) -> Option<bae_media::VideoCodec> {
    match format {
        ExportFormat::H264 | ExportFormat::QuickTimeH264 => Some(bae_media::VideoCodec::H264),
        ExportFormat::Hevc | ExportFormat::QuickTimeHevc => Some(bae_media::VideoCodec::Hevc),
        _ => None,
    }
}

/// Formats the host can encode.
pub fn format_available(format: ExportFormat) -> bool {
    #[cfg(windows)]
    if let Some(codec) = mf_codec(format) {
        return bae_media::media_foundation::encoder_available(codec);
    }
    // Animation movies are written by BAE itself on every platform.
    format == ExportFormat::Wav
        || format == ExportFormat::QuickTimeAnimation
        || format.is_image()
        || cfg!(target_os = "macos")
}

#[cfg(windows)]
pub fn probe_movie_formats() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if let Err(err) = std::thread::Builder::new()
            .name("bae-output-formats".into())
            .spawn(|| {
                for format in [ExportFormat::H264, ExportFormat::Hevc] {
                    format_available(format);
                    bae_gpu::warm_up::request_redraw();
                }
            })
        {
            tracing::warn!("could not start output format detection: {err}");
        }
    });
}

/// The output's channels (AE output module "Channels").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channels {
    /// Color over the comp background (or unmatted), no alpha.
    Rgb,
    /// The alpha channel as a grey image.
    Alpha,
    /// Color and alpha (premultiplied or straight, see
    /// [`QueueOutput::straight`]).
    RgbAlpha,
}

/// Bits per channel a new output module of `format` writes: 8 (Millions of
/// Colors), EXR half float (its 32-bit float option off, as in AE).
pub fn default_bits(format: ExportFormat) -> u8 {
    if format == ExportFormat::Exr { 16 } else { 8 }
}

/// The depths AE offers for `format` (bits per channel; EXR's Floating
/// Point is 16 or 32 per its options): Millions of Colors (8), Trillions of
/// Colors (16), Floating Point (32). HEVC's 10 is its Main 10 profile,
/// picked in its Format Options (the Depth menu shows Millions of Colors).
pub fn depths(format: ExportFormat) -> &'static [u8] {
    match format {
        ExportFormat::Png => &[8, 16],
        ExportFormat::Tiff => &[8, 16, 32],
        ExportFormat::Exr => &[16, 32],
        ExportFormat::Hevc | ExportFormat::QuickTimeHevc => &[8, 10],
        ExportFormat::Wav => &[],
        _ => &[8],
    }
}

/// The Color a format fixes when it writes alpha: PNG stores straight
/// alpha, OpenEXR premultiplied (AE greys the menu).
pub fn fixed_straight(format: ExportFormat, channels: Channels) -> Option<bool> {
    match (format, channels) {
        (ExportFormat::Png, Channels::RgbAlpha) => Some(true),
        (ExportFormat::Exr, Channels::RgbAlpha) => Some(false),
        _ => None,
    }
}

/// AE's OpenEXR compressions: (name in its menu, `bae render` name); Piz is
/// the default.
pub const EXR_COMPRESSIONS: [(&str, &str); 10] = [
    ("None", "none"),
    ("RLE", "rle"),
    ("Zip", "zips"),
    ("Zip16", "zip"),
    ("Piz", "piz"),
    ("PXR24", "pxr24"),
    ("B44", "b44"),
    ("B44A", "b44a"),
    ("DWAA", "dwaa"),
    ("DWAB", "dwab"),
];

/// A new JPEG output module's quality.
pub const DEFAULT_JPEG_QUALITY: f64 = 9.0;

/// The JPEG Options quality, 0 to 10 as AE's, an output module's
/// `compression` holds (`q7`); `None` for another format's compression.
pub fn jpeg_quality(compression: Option<&str>) -> Option<u8> {
    let quality = compression?.strip_prefix('q')?.parse().ok()?;
    (quality <= 10).then_some(quality)
}

/// A new OpenEXR output module's compression (AE: Piz).
pub const DEFAULT_EXR_COMPRESSION: &str = "piz";

/// Whether `format` can carry an alpha channel.
pub fn supports_alpha(format: ExportFormat) -> bool {
    format.carries_alpha()
}

/// The channels a new output module of `format` starts with: RGB, as AE's
/// output module (transparent areas flattened over the comp background,
/// black by default, #225); ProRes 4444 RGB + Alpha, as AE's "High Quality
/// with Alpha" template.
pub fn default_channels(format: ExportFormat) -> Channels {
    match format {
        ExportFormat::ProRes4444 => Channels::RgbAlpha,
        _ => Channels::Rgb,
    }
}

/// A new output module's format: AE's Movie Default, "H.264 - Match Render
/// Settings - 15 Mbps" (systems without an H.264 encoder: PNG Sequence).
pub const DEFAULT_FORMAT: ExportFormat = if cfg!(any(target_os = "macos", windows)) {
    ExportFormat::H264
} else {
    ExportFormat::Png
};

/// Target bit rate of a new H.264 / HEVC output module, in Mbps (AE 26's
/// Movie Default "H.264 - Match Render Settings - 15 Mbps").
pub const DEFAULT_BIT_RATE_MBPS: f64 = 15.0;

/// Whether `format` has a target bit rate option.
pub fn has_bit_rate(format: ExportFormat) -> bool {
    matches!(
        format,
        ExportFormat::H264
            | ExportFormat::Hevc
            | ExportFormat::QuickTimeH264
            | ExportFormat::QuickTimeHevc
    )
}

/// The resolution selected in Render Settings or a render template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum QueueResolution {
    Current,
    #[default]
    Full,
    Half,
    Third,
    Quarter,
}

impl QueueResolution {
    pub const ALL: [Self; 5] = [
        Self::Current,
        Self::Full,
        Self::Half,
        Self::Third,
        Self::Quarter,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Current => "Current Settings",
            Self::Full => "Full",
            Self::Half => "Half",
            Self::Third => "Third",
            Self::Quarter => "Quarter",
        }
    }

    pub fn resolve(self, current: u32) -> bae_render::Resolution {
        use bae_render::Resolution;
        match self {
            Self::Current => Resolution::Custom(current),
            Self::Full => Resolution::Full,
            Self::Half => Resolution::Half,
            Self::Third => Resolution::Third,
            Self::Quarter => Resolution::Quarter,
        }
    }
}

/// State of a queued item.
#[derive(Clone, Debug, PartialEq)]
pub enum ItemStatus {
    /// Waiting for Render.
    Queued,
    /// Being rendered: frames handed to the encoder so far.
    Rendering {
        /// Frames done.
        done: usize,
        /// Frames in the range.
        total: usize,
    },
    /// Finished.
    Done {
        /// Files written.
        files: usize,
        /// The first file (shown in Finder / Explorer).
        first: PathBuf,
        /// Wall time.
        seconds: f64,
        /// What some frames lack: effects left out of them, footage drawn
        /// as colour bars because it could not be read (shown under the
        /// item, "Done (with Warnings)").
        warnings: Vec<String>,
    },
    /// Failed with this message.
    Failed(String),
    /// Stopped by the user; the frames rendered before are kept (AE).
    Stopped {
        /// Frames written.
        done: usize,
        /// Frames in the range.
        total: usize,
        /// The first file written, if any.
        first: Option<PathBuf>,
    },
}

/// AE's Post-Render Action: what happens to the rendered file once the
/// item is Done. Nothing happens after a failed or stopped render (AE
/// 26.2.1). It acts on the first output module's file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PostRender {
    #[default]
    None,
    /// The output becomes a footage item.
    Import,
    /// The output becomes a footage item and the layers using this project
    /// item (the rendered comp by default) show it instead.
    ImportReplace(PrimPath),
    /// The output becomes this project item's proxy.
    SetProxy(PrimPath),
}

/// One comp in the queue.
#[derive(Clone, Debug)]
pub struct QueueItem {
    /// Unique within the queue.
    pub id: u64,
    /// The comp.
    pub comp: PrimPath,
    /// Its name when queued.
    pub comp_name: String,
    /// Its frame rate.
    pub rate: FrameRate,
    /// Render Settings ▸ Frame Rate ▸ Use this frame rate; `None`: the comp's.
    pub frame_rate: Option<FrameRate>,
    /// Its value while it is off (AE's Best Settings have 30 there).
    pub other_rate: FrameRate,
    /// Frames left out after each one rendered, which lasts as long as all of
    /// them (scripts: `skipFrames`).
    pub skip: u32,
    /// Render Settings ▸ Skip existing files ([`claims`]).
    pub skip_existing: bool,
    /// All destinations, in the order shown under this render item.
    pub outputs: Vec<QueueOutput>,
    pub log: LogMode,
    pub log_file: Option<PathBuf>,
    pub render_template: Option<String>,
    /// First and last frame (comp frames, inclusive).
    pub start: i64,
    /// Last frame (inclusive).
    pub end: i64,
    /// Render Settings ▸ Time Span and the frames it was when last looked at
    /// ([`QueueItem::follow`]).
    pub span: (Span, (i64, i64)),
    /// The rendered size, independent of the output module.
    pub resolution: QueueResolution,
    /// Render Settings ▸ Proxy Use (Best Settings: none).
    pub proxy_use: ProxyUse,
    /// Render Settings ▸ Motion Blur (Best Settings: On for Checked Layers).
    pub motion_blur: SwitchUse,
    /// Render Settings ▸ Frame Blending, the same.
    pub frame_blending: SwitchUse,
    /// Render Settings ▸ Quality, Effects, Solo Switches, Guide Layers.
    pub layers: LayerSwitchUse,
    /// Output Module ▸ Post-Render Action, run once the item is Done (File
    /// ▸ Create Proxy: Set Proxy; Composition ▸ Pre-render…: Import &
    /// Replace Usage).
    pub post_render: PostRender,
    /// Current state.
    pub status: ItemStatus,
    /// The Render column's check box: unchecked items stay in the queue but
    /// are not rendered (AE: Unqueued).
    pub render: bool,
    pub comment: String,
    pub notify: bool,
    pub label: usize,
    /// When its render started (AE's Started column).
    pub started: Option<std::time::SystemTime>,
    pub cancel: Arc<AtomicBool>,
}

impl QueueItem {
    /// Render Settings ▸ Time Span. Frames set by themselves are a custom one.
    pub fn time_span(&self) -> Span {
        let (span, frames) = &self.span;
        if *frames == (self.start, self.end) {
            return span.clone();
        }
        Span::frames(self.rate, (self.start, self.end))
    }

    pub fn set_time_span(&mut self, span: Span, comp: &CompInfo) {
        self.rate = comp.frame_rate;
        (self.start, self.end) = span.range(comp);
        self.span = (span, (self.start, self.end));
    }

    /// Takes the comp as it is now: until it renders, an item on the work
    /// area or the whole comp renders what that is by then, not what it was
    /// when the comp was queued, and a custom time span keeps its times at
    /// another frame rate (AE 26.2.1).
    pub fn follow(&mut self, comp: &CompInfo) {
        if self.status != ItemStatus::Queued {
            return;
        }
        let span = self.time_span();
        self.set_time_span(span, comp);
        self.comp_name.clone_from(&comp.name);
    }

    /// Frames rendered of the range.
    pub fn frame_count(&self) -> usize {
        if self.end < self.start {
            return 0;
        }
        self.frames((self.start, self.end)).count as usize
    }

    /// The frames rendered of the comp frames `range`.
    pub fn frames(&self, range: (i64, i64)) -> Frames {
        Frames::of(self.rate, self.frame_rate, range).skipping(self.skip)
    }
}

/// The frames a render item writes of a range of comp frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frames {
    pub rate: FrameRate,
    /// The time of the first one.
    pub from: Time,
    /// Its number.
    pub first: i64,
    pub count: i64,
    /// At the comp's own frame rate.
    pub own: bool,
}

impl Frames {
    /// Comp frames `start..=end` at `comp` frames per second written at
    /// `other` (the comp's when `None`). As AE 26.2.1 (measured): from the
    /// range's start in steps of that rate, the number of frames rounded up,
    /// numbered from the frame the start has at that rate, rounded down.
    pub fn of(comp: FrameRate, other: Option<FrameRate>, (start, end): (i64, i64)) -> Self {
        let from = comp.frame_to_time(start);
        match other.filter(|rate| *rate != comp) {
            None => Self {
                rate: comp,
                from,
                first: start,
                count: end - start + 1,
                own: true,
            },
            Some(rate) => Self {
                rate,
                from,
                first: rate.time_to_frame(from),
                count: rate.time_to_frame(comp.frame_to_time(end + 1) - from - Time(1)) + 1,
                own: false,
            },
        }
    }

    /// One of every `skip + 1`, which lasts as long as these did, numbered on
    /// from the first (AE).
    pub fn skipping(self, skip: u32) -> Self {
        let every = skip.saturating_add(1);
        if every == 1 {
            return self;
        }
        Self {
            rate: FrameRate::new(self.rate.num, self.rate.den.saturating_mul(every)),
            count: (self.count.max(0) + i64::from(skip)) / i64::from(every),
            own: false,
            ..self
        }
    }

    /// Number and comp time of each.
    pub fn times(&self) -> Vec<(Option<i64>, Time)> {
        (0..self.count)
            .map(|i| {
                let time = if self.own {
                    self.rate.frame_to_time(self.first + i)
                } else {
                    self.from + self.rate.frame_to_time(i)
                };
                (Some(self.first + i), time)
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct QueueOutput {
    pub naming: filenames::Naming,
    pub template: Option<String>,
    /// Output format.
    pub format: ExportFormat,
    /// Output file; for sequences a pattern (`name_[####].png`).
    pub output: String,
    /// Channels written.
    pub channels: Channels,
    /// H.264 / HEVC target bit rate in Mbps.
    pub bit_rate_mbps: f64,
    /// QuickTime PCM audio, or AAC when unchecked.
    pub pcm_audio: bool,
    /// Bits per channel (see [`depths`]).
    pub bits: u8,
    /// Color: Straight (Unmatted) instead of Premultiplied (Matted); some
    /// formats fix it ([`fixed_straight`]).
    pub straight: bool,
    /// TIFF `lzw`, an OpenEXR compression ([`EXR_COMPRESSIONS`]); `None`:
    /// the format's default (TIFF uncompressed, EXR Piz).
    pub compression: Option<String>,
    /// Starting # of an image sequence; `None`: Use Comp Frame Number.
    pub start_number: Option<i64>,
    /// Resize and Crop.
    pub geometry: OutputGeometry,
    /// Output Audio, sample rate, bit depth and channels.
    pub audio: QueueAudio,
    /// The `output` the system's save dialog asked about replacing: Render
    /// does not ask again.
    pub replace_agreed: Option<String>,
}

/// AE's Output Audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OutputAudio {
    /// Always (a silent track when the comp has no audio).
    On,
    /// When the comp has audio.
    Auto,
    Off,
}

/// An output module's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueueAudio {
    pub output: OutputAudio,
    /// Samples per second ([`audio_rates`]).
    pub rate: u32,
    /// [`AUDIO_BITS`].
    pub bits: u16,
    /// 1 (Mono) or 2 (Stereo).
    pub channels: u16,
}

impl QueueAudio {
    /// AE's: 48 kHz, 16 Bit, Stereo; Output On for a sound file, else Auto.
    pub fn for_format(format: ExportFormat) -> Self {
        Self {
            output: if format == ExportFormat::Wav {
                OutputAudio::On
            } else {
                OutputAudio::Auto
            },
            rate: 48_000,
            bits: 16,
            channels: 2,
        }
    }

    pub fn export(self) -> bae_render::export::ExportAudioFormat {
        use bae_render::export::AudioOutput;
        bae_render::export::ExportAudioFormat {
            output: match self.output {
                OutputAudio::On => AudioOutput::On,
                OutputAudio::Auto => AudioOutput::Auto,
                OutputAudio::Off => AudioOutput::Off,
            },
            rate: self.rate,
            bits: self.bits,
            channels: self.channels,
        }
    }
}

/// AE's Audio Bit Depth choices (32 Bit is float).
pub const AUDIO_BITS: [u16; 3] = [8, 16, 32];

/// The sample rates AE offers for `format`'s sound: AAC (H.264, QuickTime
/// without PCM) takes fewer (Windows' encoder only 44.1 and 48 kHz).
pub fn audio_rates(format: ExportFormat, pcm_audio: bool) -> &'static [u32] {
    let aac = matches!(format, ExportFormat::H264 | ExportFormat::Hevc)
        || (format.is_quicktime() && format != ExportFormat::QuickTimeAnimation && !pcm_audio);
    if aac && cfg!(windows) {
        &[44_100, 48_000]
    } else if aac {
        &[16_000, 22_050, 24_000, 32_000, 44_100, 48_000]
    } else {
        &[
            8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000,
        ]
    }
}

/// An output module's Resize and Crop (AE keeps their values while they are
/// off).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OutputGeometry {
    /// Resize on.
    pub resize: bool,
    /// Resize to, pixels; `None`: the rendered size.
    pub size: Option<[u32; 2]>,
    /// The Composition Settings preset picked in Resize to (`None`: Custom).
    pub preset: Option<usize>,
    pub lock_aspect: bool,
    /// Resize Quality High (else Low).
    pub high_quality: bool,
    /// Crop on.
    pub crop: bool,
    /// Use Region of Interest (the edges come from the viewer's).
    pub roi: bool,
    /// Pixels taken off the top, left, bottom and right; negative ones add.
    pub edges: [i32; 4],
}

impl Default for OutputGeometry {
    fn default() -> Self {
        Self {
            resize: false,
            size: None,
            preset: None,
            lock_aspect: true,
            high_quality: true,
            crop: false,
            roi: false,
            edges: [0; 4],
        }
    }
}

impl QueueOutput {
    /// A new output module of `format` writing `output`.
    pub fn new(format: ExportFormat, output: String, naming: filenames::Naming) -> Self {
        Self {
            naming,
            template: None,
            format,
            output,
            channels: default_channels(format),
            bit_rate_mbps: DEFAULT_BIT_RATE_MBPS,
            pcm_audio: true,
            bits: default_bits(format),
            straight: false,
            compression: None,
            start_number: None,
            geometry: OutputGeometry::default(),
            audio: QueueAudio::for_format(format),
            replace_agreed: None,
        }
    }

    /// Writes `path`, picked in the system's save dialog (it asks before a
    /// file is replaced).
    pub fn set_picked(&mut self, path: &Path) {
        self.output = path.to_string_lossy().into_owned();
        self.replace_agreed = Some(self.output.clone());
    }

    /// The Color written: the format's when it fixes one.
    pub fn is_straight(&self) -> bool {
        fixed_straight(self.format, self.channels).unwrap_or(self.straight)
    }

    /// Depth, Color, compression and numbering are AE's defaults (what its
    /// built-in templates keep).
    pub fn plain(&self) -> bool {
        self.bits == default_bits(self.format)
            && !self.straight
            && self.compression.is_none()
            && self.start_number.is_none()
            && !self.geometry.resize
            && !self.geometry.crop
            && (self.format.is_image() || self.audio == QueueAudio::for_format(self.format))
    }
    /// Switches the format, the output's extension and its frame numbering
    /// with it (a movie is one file, a sequence numbers its files), and the
    /// channels to the format's default.
    pub fn set_format(&mut self, format: ExportFormat) {
        let from = self.format;
        self.format = format;
        self.channels = default_channels(format);
        self.bits = default_bits(format);
        self.compression = None;
        // A sound file always writes sound; leaving one, back to Auto.
        if format == ExportFormat::Wav {
            self.audio.output = OutputAudio::On;
        } else if from == ExportFormat::Wav {
            self.audio.output = OutputAudio::Auto;
        }
        if !audio_rates(format, self.pcm_audio).contains(&self.audio.rate) {
            self.audio.rate = 48_000;
        }
        let path = Path::new(&self.output);
        if !path.extension().is_some_and(|e| {
            ExportFormat::parse(&e.to_string_lossy().to_ascii_lowercase()).is_some()
        }) {
            return;
        }
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = match (from.is_image(), format.is_image()) {
            (true, false) => without_frame_run(&stem),
            (false, true) if !stem.contains('#') => format!("{stem}_[####]"),
            _ => stem,
        };
        self.output = path
            .with_file_name(format!("{stem}.{}", format.extension()))
            .to_string_lossy()
            .into_owned();
    }
}

/// The render queue (shared between the panel, the menu action and the
/// worker thread).
#[derive(Debug, Default)]
pub struct RenderQueue {
    pub items: Vec<QueueItem>,
    pub next_id: u64,
    pub started_since_autosave: bool,
    pub running: bool,
    /// Items of the running render (queued when Render was pressed; later ones
    /// wait for the next Render, the snapshot does not have their edits).
    pub batch: Vec<u64>,
    pub sequence_files_per_folder: Option<usize>,
    pub audio_block: Option<[u32; 4]>,
    pub render_threads: Option<usize>,
    /// Export ▸ Play Sound When Render Finishes, when the batch started.
    pub sound_when_done: bool,
    /// Export ▸ Enable Hardware Accelerated Encoding for ProRes, when the
    /// batch started.
    pub hardware_prores: bool,
    /// Preferences ▸ Output ▸ Segment Video-Only Movies At (bytes), when the
    /// batch started.
    pub movie_segment_bytes: Option<u64>,
    /// Preferences ▸ Output ▸ Preview Output During Render Queue Output, when
    /// the batch started.
    pub preview_output: bool,
    /// The frame rendering now, for its comp's viewer.
    pub preview: Option<RenderPreview>,
    /// Draws the window again, and with `true` asks for the user: an item that says so is done.
    pub repaint: Option<Repaint>,
    /// The render items selected in the Render Queue panel (Composition >
    /// Add Output Module works on them).
    pub selected: Vec<u64>,
    /// Why Render did not start.
    pub error: Option<String>,
    /// The saved templates, with those new items begin with.
    templates: Arc<OnceLock<Arc<Store>>>,
}

impl RenderQueue {
    /// Gives the item `id` the templates chosen for `purpose` in Edit ▸ Templates, else
    /// AE's Render Settings; `spans`: its time span stays.
    fn begin_with(&mut self, id: u64, comp: &CompInfo, purpose: Purpose, spans: bool) {
        let library = self.templates.get().and_then(|s| s.snapshot());
        let library = library.as_deref();
        let Some(item) = self.item_mut(id) else {
            return;
        };
        let span = item.time_span();
        let chosen = library.and_then(|l| l.render_defaults.get(&purpose));
        if !chosen.is_some_and(|name| templates::apply_render(item, comp, library, name)) {
            templates::apply_render(item, comp, None, purpose.render_settings());
        }
        if spans {
            item.set_time_span(span, comp);
        }
        if let Some(name) = library.and_then(|l| l.output_defaults.get(&purpose)) {
            templates::apply_output(&mut item.outputs[0], library, name);
        }
    }

    /// The format a new item for `purpose` is written in.
    pub fn format_for(&self, purpose: Purpose) -> ExportFormat {
        let library = self.templates.get().and_then(|s| s.snapshot());
        let chosen = library.as_ref().and_then(|l| {
            let name = l.output_defaults.get(&purpose)?;
            templates::output_format(Some(l), name)
        });
        chosen.unwrap_or(match purpose {
            Purpose::Movie | Purpose::Preview => DEFAULT_FORMAT,
            Purpose::PreRender => pre_render_settings().0,
            Purpose::Frame | Purpose::MovieProxy | Purpose::StillProxy => ExportFormat::Png,
        })
    }

    /// The render items selected in the Render Queue panel.
    pub fn selected(&self) -> &[u64] {
        &self.selected
    }

    /// Composition > Add Output Module: a module more on each selected item
    /// that is not rendering (a copy of its first, AE).
    pub fn add_output_to_selected(&mut self) {
        for id in self.selected.clone() {
            self.add_output(id);
        }
    }

    /// The items in order.
    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    /// Mutable access to an item (output settings of queued items).
    pub fn item_mut(&mut self, id: u64) -> Option<&mut QueueItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Apply the output preference to the item just added from the workbench.
    pub fn assign_output(&mut self, automatic: bool) {
        let Some((item, previous)) = self.items.split_last_mut() else {
            return;
        };
        let Some(module) = item.outputs.first_mut() else {
            return;
        };
        if !automatic {
            module.output.clear();
            return;
        }
        let Some(last) = previous
            .iter()
            .rev()
            .flat_map(|i| i.outputs.first())
            .find(|o| !o.output.trim().is_empty())
        else {
            return;
        };
        let last_path = Path::new(&last.output);
        let dir = if last.output.ends_with(['/', '\\']) {
            last_path
        } else {
            last_path.parent().unwrap_or(Path::new(""))
        };
        let current = Path::new(&module.output);
        let filename = current.file_name().unwrap_or_default().to_string_lossy();
        let split = filename
            .find('#')
            .map(|i| filename[..i].trim_end_matches(['[', '_']).len())
            .unwrap_or_else(|| {
                current
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .len()
            });
        let (prefix, suffix) = filename.split_at(split);
        let mut candidate = dir.join(filename.as_ref());
        let mut copy = 1;
        while previous
            .iter()
            .flat_map(|i| &i.outputs)
            .any(|o| Path::new(&o.output) == candidate)
        {
            candidate = dir.join(format!("{prefix}_{copy}{suffix}"));
            copy += 1;
        }
        module.output = candidate.to_string_lossy().into_owned();
    }

    /// Whether the worker is rendering.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// The name of the comp rendering now, or next.
    pub fn rendering(&self) -> Option<String> {
        let mut items = self.items.iter().filter(|_| self.running);
        let now = items
            .clone()
            .find(|i| matches!(i.status, ItemStatus::Rendering { .. }));
        now.or_else(|| items.find(|i| self.batch.contains(&i.id)))
            .map(|i| i.comp_name.clone())
    }

    /// Stops the running render; what it wrote is kept.
    pub fn stop(&mut self) {
        let now = |i: &&mut QueueItem| matches!(i.status, ItemStatus::Rendering { .. });
        for item in self.items.iter_mut().filter(now) {
            item.cancel.store(true, Ordering::Relaxed);
        }
        // The rest stays queued.
        self.batch.clear();
    }

    /// A render started for this document since the last auto-save poll.
    pub fn take_render_start(&mut self) -> bool {
        std::mem::take(&mut self.started_since_autosave)
    }

    /// Queues `comp` over its work area with AE's default output module, in a folder
    /// named after the comp under `output_dir`. Returns the item id.
    pub fn add(&mut self, comp: &CompInfo, output_dir: &Path) -> u64 {
        let id = self.add_with_format(comp, output_dir, DEFAULT_FORMAT);
        self.begin_with(id, comp, Purpose::Movie, false);
        id
    }

    pub fn add_with_format(
        &mut self,
        comp: &CompInfo,
        output_dir: &Path,
        format: ExportFormat,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let name = sanitize(&comp.name);
        let output = output_dir
            .join(&name)
            .join(default_file_name(&name, format));
        let (start, end) = Span::WorkArea.range(comp);
        self.items.push(QueueItem {
            id,
            comp: comp.path.clone(),
            comp_name: comp.name.clone(),
            rate: comp.frame_rate,
            frame_rate: None,
            other_rate: FrameRate::FPS_30,
            skip: 0,
            skip_existing: false,
            render_template: None,
            outputs: vec![QueueOutput::new(
                format,
                output.to_string_lossy().into_owned(),
                filenames::Naming::in_comp_folder(output_dir),
            )],
            log: LogMode::Errors,
            log_file: None,
            start,
            end,
            span: (Span::WorkArea, (start, end)),
            resolution: QueueResolution::Full,
            proxy_use: ProxyUse::None,
            motion_blur: SwitchUse::Checked,
            frame_blending: SwitchUse::Checked,
            layers: LayerSwitchUse::BEST,
            post_render: PostRender::None,
            status: ItemStatus::Queued,
            render: true,
            comment: String::new(),
            notify: false,
            label: 0,
            started: None,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        id
    }

    /// Composition ▸ Save Frame As ▸ File… (Cmd/Ctrl+Alt+S): `comp`'s frame
    /// `frame` as one still at Current Settings, named like AE's ("Comp 1
    /// (0;00;01;00).png").
    pub fn add_frame(&mut self, comp: &CompInfo, output_dir: &Path, frame: i64) -> u64 {
        let id = self.add_still(comp, output_dir, frame);
        self.begin_with(id, comp, Purpose::Frame, true);
        id
    }

    fn add_still(&mut self, comp: &CompInfo, output_dir: &Path, frame: i64) -> u64 {
        let id = self.add_with_format(comp, output_dir, ExportFormat::Png);
        let base = comp.frame_rate.as_f64().round().max(1.0) as i64;
        let f = frame.max(0);
        let (secs, ff) = (f / base, f % base);
        let code = format!(
            "{};{:02};{:02};{:02}",
            secs / 3600,
            secs / 60 % 60,
            secs % 60,
            ff
        );
        if let Some(item) = self.item_mut(id) {
            let format = ExportFormat::Png;
            item.outputs[0].output = output_dir
                .join(format!(
                    "{} ({code}).{}",
                    sanitize(&comp.name),
                    format.extension()
                ))
                .to_string_lossy()
                .into_owned();
            item.outputs[0].naming.pattern = None;
            item.set_time_span(Span::frames(comp.frame_rate, (f, f)), comp);
        }
        id
    }

    /// File ▸ Create Proxy ▸ Still… / Movie…: `comp` at Best Settings, a movie at Draft
    /// Settings, into `output`, lossless with alpha (PNG; a numbered
    /// sequence for a movie, the whole comp); once rendered it becomes the
    /// comp's proxy (AE's Post-Render Action: Set Proxy). `still`: the frame.
    pub fn add_proxy(&mut self, comp: &CompInfo, output: &Path, still: Option<i64>) -> u64 {
        let dir = output.parent().unwrap_or(Path::new(""));
        let id = match still {
            Some(frame) => self.add_still(comp, dir, frame),
            None => self.add_with_format(comp, dir, ExportFormat::Png),
        };
        let output = match still {
            Some(_) => output.to_owned(),
            None if output.to_string_lossy().contains("[#") => output.to_owned(),
            None => {
                let stem = output.file_stem().unwrap_or_default().to_string_lossy();
                output.with_file_name(format!("{stem}_[####].png"))
            }
        };
        if let Some(item) = self.item_mut(id) {
            if still.is_none() {
                item.set_time_span(Span::Composition, comp);
            }
            item.post_render = PostRender::SetProxy(comp.path.clone());
            let module = &mut item.outputs[0];
            module.set_picked(&output);
            module.naming.pattern = None;
            module.channels = Channels::RgbAlpha;
        }
        let purpose = match still {
            Some(_) => Purpose::StillProxy,
            None => Purpose::MovieProxy,
        };
        self.begin_with(id, comp, purpose, true);
        id
    }

    /// Composition ▸ Pre-render…: `comp` into `output`, the file picked in
    /// Output Movie To, with AE 26.2.1's Pre-Render Default templates (Best
    /// Settings, so the work area; the Lossless output module) and
    /// Post-Render Action ▸ Import & Replace Usage of the comp.
    pub fn add_pre_render(&mut self, comp: &CompInfo, output: &Path) -> u64 {
        let (format, channels, rate) = pre_render_settings();
        let id = self.add_with_format(comp, output.parent().unwrap_or(Path::new("")), format);
        if let Some(item) = self.item_mut(id) {
            let module = &mut item.outputs[0];
            module.channels = channels;
            module.bit_rate_mbps = rate;
            module.set_picked(output);
            module.naming.pattern = None;
            item.post_render = PostRender::ImportReplace(comp.path.clone());
        }
        self.begin_with(id, comp, Purpose::PreRender, false);
        self.keep_picked(id, output);
        id
    }

    /// `output` was picked for the item `id`, whose module may have another format now.
    fn keep_picked(&mut self, id: u64, output: &Path) {
        let module = self.item_mut(id).map(|item| &mut item.outputs[0]);
        if let Some(module) = module
            && Path::new(&module.output) == output
        {
            module.set_picked(output);
        }
    }

    /// Composition ▸ Save Current Preview…: `comp`'s frames `start..=end`
    /// at `resolution` into `output`, in the default movie format (AE's
    /// Save Current Preview Default output module); a sequence numbers its
    /// files.
    pub fn add_preview(
        &mut self,
        comp: &CompInfo,
        output: &Path,
        (start, end): (i64, i64),
        resolution: QueueResolution,
    ) -> u64 {
        let dir = output.parent().unwrap_or(Path::new(""));
        let id = self.add_with_format(comp, dir, DEFAULT_FORMAT);
        self.begin_with(id, comp, Purpose::Preview, true);
        if let Some(item) = self.item_mut(id) {
            let span = Span::frames(comp.frame_rate, (start, end.max(start)));
            item.set_time_span(span, comp);
            item.resolution = resolution;
            let module = &mut item.outputs[0];
            let output = if module.format.is_image() && !output.to_string_lossy().contains("[#") {
                let stem = output.file_stem().unwrap_or_default().to_string_lossy();
                output.with_file_name(format!("{stem}_[####].{}", module.format.extension()))
            } else {
                output.to_owned()
            };
            module.set_picked(&output);
            module.naming.pattern = None;
        }
        id
    }

    /// Removes an item that is not rendering.
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items
            .retain(|i| i.id != id || matches!(i.status, ItemStatus::Rendering { .. }));
        self.items.len() != before
    }

    /// Empties the queue for another project (AE: the render queue belongs to
    /// the project). A running render is stopped; the worker finishes the
    /// frame it is on and finds nothing left.
    pub fn clear(&mut self) {
        self.started_since_autosave = false;
        for item in &self.items {
            item.cancel.store(true, Ordering::Relaxed);
        }
        self.items.clear();
        self.batch.clear();
        if let Some(ctx) = &self.repaint {
            (ctx.0)(false);
        }
    }

    pub fn duplicate(&mut self, id: u64, keep_names: bool) {
        let Some(index) = self.items.iter().position(|it| it.id == id) else {
            return;
        };
        let mut copy = self.items[index].clone();
        copy.id = self.next_id;
        self.next_id += 1;
        copy.render = true;
        copy.started = None;
        copy.log_file = None;
        copy.cancel = Arc::default();
        copy.status = ItemStatus::Queued;
        if !keep_names {
            let mut used = self.output_names();
            for out in &mut copy.outputs {
                out.output = unique_name(&out.output, &used);
                out.naming.pattern = None;
                used.insert(output_key(Path::new(&out.output)));
            }
        }
        self.items.insert(index + 1, copy);
    }

    pub fn output_names(&self) -> std::collections::HashSet<String> {
        self.items
            .iter()
            .flat_map(|i| i.outputs.iter().map(|o| output_key(Path::new(&o.output))))
            .collect()
    }

    pub fn add_output(&mut self, id: u64) {
        let used = self.output_names();
        if let Some(it) = self.item_mut(id)
            && !matches!(it.status, ItemStatus::Rendering { .. })
        {
            let mut module = it.outputs[0].clone();
            module.output = unique_name(&module.output, &used);
            module.naming.pattern = None;
            it.outputs.push(module);
        }
    }

    /// Stops a rendering item; a queued one is canceled and leaves the
    /// running render (queued again, it waits for the next Render).
    pub fn cancel(&mut self, id: u64) {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.cancel.store(true, Ordering::Relaxed);
            if item.status == ItemStatus::Queued {
                item.status = ItemStatus::Stopped {
                    done: 0,
                    total: item.frame_count(),
                    first: None,
                };
                self.batch.retain(|b| *b != id);
            }
        }
    }

    /// Puts a finished, failed or canceled item back in the queue.
    pub fn requeue(&mut self, id: u64) {
        if let Some(item) = self.item_mut(id)
            && !matches!(item.status, ItemStatus::Rendering { .. })
        {
            item.status = ItemStatus::Queued;
            item.cancel = Arc::new(AtomicBool::new(false));
        }
    }

    /// Every waiting item takes its comp as it is now ([`QueueItem::follow`]).
    pub fn follow(&mut self, stage: &Stage) {
        for item in &mut self.items {
            if let Some(comp) = bae_motion::query::comp_info(stage, &item.comp) {
                item.follow(&comp);
            }
        }
    }

    /// Items waiting for Render.
    pub fn queued(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.status == ItemStatus::Queued && i.render)
            .count()
    }

    /// Starts a render of the items queued now. `false` when already
    /// rendering or nothing is queued.
    pub fn begin(&mut self) -> bool {
        if self.running || self.queued() == 0 {
            return false;
        }
        self.running = true;
        self.batch = self
            .items
            .iter()
            .filter(|i| i.status == ItemStatus::Queued && i.render)
            .map(|i| i.id)
            .collect();
        true
    }

    /// Takes the next item of the running render. `comp_frames` gives a
    /// comp's frame count: the progress counts the frames that will render
    /// (the range limited to the comp) from the start (issue #157).
    pub fn take_next(&mut self, comp_frames: &dyn Fn(&PrimPath) -> Option<i64>) -> Option<Job> {
        let batch = &mut self.batch;
        let item = self
            .items
            .iter_mut()
            .find(|i| i.status == ItemStatus::Queued && batch.contains(&i.id))?;
        batch.retain(|id| *id != item.id);
        // A missing comp or a range outside it renders nothing (and fails).
        let total = comp_frames(&item.comp)
            .and_then(|frames| limited_range(item.start, item.end, frames))
            .map_or(0, |range| item.frames(range).count as usize);
        let total = total * item.outputs.len();
        item.status = ItemStatus::Rendering { done: 0, total };
        for output in &mut item.outputs {
            output.replace_agreed = None;
        }
        item.started = Some(std::time::SystemTime::now());
        Some(Job {
            id: item.id,
            comp: item.comp.clone(),
            rate: item.rate,
            frame_rate: item.frame_rate,
            skip: item.skip,
            skip_existing: item.skip_existing,
            outputs: item.outputs.clone(),
            log: item.log,
            sequence_files_per_folder: self.sequence_files_per_folder,
            audio_block: self.audio_block.map(|[h, m, s, frames]| {
                let seconds = f64::from(h) * 3600.0 + f64::from(m) * 60.0 + f64::from(s);
                Time::from_seconds(seconds) + item.rate.frame_to_time(i64::from(frames))
            }),
            render_threads: self.render_threads,
            hardware_prores: self.hardware_prores,
            movie_segment_bytes: self.movie_segment_bytes,
            preview_output: self.preview_output,
            start: item.start,
            end: item.end,
            resolution: item.resolution,
            proxy_use: item.proxy_use,
            motion_blur: item.motion_blur,
            frame_blending: item.frame_blending,
            layers: item.layers,
            cancel: item.cancel.clone(),
        })
    }

    pub fn set_status(&mut self, id: u64, status: ItemStatus) {
        if let Some(item) = self.item_mut(id) {
            item.status = status;
        }
        if let Some(ctx) = &self.repaint {
            (ctx.0)(false);
        }
    }
}

/// The frame the render queue is rendering now, as an 8-bit picture
/// (Preview Output During Render Queue Output).
#[derive(Clone, Debug)]
pub struct RenderPreview {
    pub comp: PrimPath,
    pub time: Time,
    pub view: bae_gpu::wgpu::TextureView,
    pub size: [u32; 2],
    pub rect: bae_render::IRect,
}

impl RenderQueue {
    /// The frame rendering now when it is of `comp`.
    pub fn preview_of(&self, comp: &PrimPath) -> Option<RenderPreview> {
        self.preview
            .clone()
            .filter(|p| p.comp == *comp && self.running)
    }

    /// As while it renders `preview`; `None`: as when it is done.
    #[doc(hidden)]
    pub fn render_for_test(&mut self, preview: Option<RenderPreview>) {
        self.running = preview.is_some();
        self.preview = preview;
    }
}

/// Desktop feedback for a single render batch (including when the window is minimized).
#[derive(Debug, Clone, Copy)]
pub enum RenderEvent {
    Progress(u8),
    Finished { succeeded: bool },
}

#[derive(Clone)]
pub struct RenderFeedback(pub Arc<dyn Fn(RenderEvent) + Send + Sync>);

/// The frame the render queue renders now when it is of `comp` and the
/// queue shows its output (Preview Output During Render Queue Output).
pub fn preview_of(resources: &Resources, comp: &PrimPath) -> Option<RenderPreview> {
    resources
        .get::<SharedRenderQueue>()?
        .lock()
        .preview_of(comp)
}

/// Whether the render queue renders now.
pub fn rendering(resources: &Resources) -> bool {
    resources
        .get::<SharedRenderQueue>()
        .is_some_and(|queue| queue.lock().is_running())
}

/// The queue as an app resource.
#[derive(Clone, Debug)]
pub struct SharedRenderQueue(Arc<Mutex<RenderQueue>>, Arc<OnceLock<Arc<Store>>>);

impl Default for SharedRenderQueue {
    fn default() -> Self {
        let queue = RenderQueue::default();
        let templates = queue.templates.clone();
        Self(Arc::new(Mutex::new(queue)), templates)
    }
}

impl SharedRenderQueue {
    /// New items begin with the templates chosen in `store`.
    pub fn use_templates(&self, store: &Arc<Store>) {
        self.1.get_or_init(|| store.clone());
    }

    /// Locks the queue.
    pub fn lock(&self) -> MutexGuard<'_, RenderQueue> {
        self.0.lock().unwrap()
    }
}

/// The app's queue (a per-thread one where the app has none: tests).
pub fn shared(resources: &Resources) -> SharedRenderQueue {
    let queue = resources.get::<SharedRenderQueue>().cloned();
    let queue = queue.unwrap_or_else(|| {
        thread_local! {
            static LOCAL: SharedRenderQueue = SharedRenderQueue::default();
        }
        LOCAL.with(Clone::clone)
    });
    if let Some(store) = resources.get::<Arc<Store>>() {
        queue.use_templates(store);
    }
    queue
}

/// Where new items write: the user's Movies (macOS) / Videos (Windows)
/// folder, else the home folder, else the current directory.
pub fn default_output_dir() -> PathBuf {
    output_dir_from(
        bae_platform::dirs::videos_dir(),
        bae_platform::dirs::home_dir(),
    )
}

/// The user's videos folder (Windows: the Videos known folder, even when the
/// user moved it, #216; macOS: ~/Movies), else the home folder.
pub fn output_dir_from(videos: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    videos.or(home).unwrap_or_else(|| PathBuf::from("."))
}

/// Keep a sequence's trailing frame token when assigning a unique destination.
pub fn output_key(path: &Path) -> String {
    let name = path.to_string_lossy();
    if cfg!(windows) {
        name.replace('/', "\\").to_lowercase()
    } else {
        name.into_owned()
    }
}

pub fn unique_name(output: &str, used: &std::collections::HashSet<String>) -> String {
    if output.is_empty() {
        return String::new();
    }
    let path = Path::new(output);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let before_number = stem.find('#').map_or(stem.as_ref(), |start| {
        stem[..start]
            .trim_end_matches('[')
            .trim_end_matches(['_', '-', ' ', '.'])
    });
    let (prefix, suffix) = stem.split_at(before_number.len());
    for i in 1.. {
        let mut name = format!("{prefix}_{i}{suffix}");
        if let Some(ext) = path.extension() {
            name.push('.');
            name.push_str(&ext.to_string_lossy());
        }
        let candidate = path.with_file_name(name).to_string_lossy().into_owned();
        if !used.contains(&output_key(Path::new(&candidate))) && !Path::new(&candidate).exists() {
            return candidate;
        }
    }
    unreachable!()
}

/// A file-name-safe version of a comp name.
pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() {
        "comp".into()
    } else {
        cleaned
    }
}

/// What the worker renders for one item.
#[derive(Clone, Debug)]
pub struct Job {
    pub id: u64,
    pub comp: PrimPath,
    /// The comp's.
    pub rate: FrameRate,
    /// Another one to write at.
    pub frame_rate: Option<FrameRate>,
    /// Frames left out after each ([`Frames::skipping`]).
    pub skip: u32,
    pub skip_existing: bool,
    pub outputs: Vec<QueueOutput>,
    pub log: LogMode,
    pub sequence_files_per_folder: Option<usize>,
    pub audio_block: Option<Time>,
    pub render_threads: Option<usize>,
    pub hardware_prores: bool,
    pub movie_segment_bytes: Option<u64>,
    pub preview_output: bool,
    pub start: i64,
    pub end: i64,
    pub resolution: QueueResolution,
    pub proxy_use: ProxyUse,
    pub motion_blur: SwitchUse,
    pub frame_blending: SwitchUse,
    pub layers: LayerSwitchUse,
    pub cancel: Arc<AtomicBool>,
}

pub fn render_threads(prefs: &bae_prefs::Preferences, cores: usize) -> usize {
    if !prefs.bool("memory_cpu.enable_multi_frame_rendering") {
        return 1;
    }
    let reserved = prefs
        .int("memory_cpu.reserved_cpu_power_percent")
        .clamp(0, 90) as usize;
    (cores.saturating_mul(100 - reserved) / 100).max(1)
}

/// The export settings of a job's output module; `threads` from Memory &
/// CPU (multi-frame rendering).
pub fn export_settings(
    job: &QueueOutput,
    output: PathBuf,
    threads: Option<usize>,
    audio_block: Option<Time>,
) -> ExportSettings {
    let mut settings = ExportSettings::new(job.format, output);
    // Colour bars nobody asked for do not belong in the movie.
    settings.stop_at_unreadable = true;
    if let Some(duration) = audio_block {
        settings.audio_block = duration;
    }
    if let Some(threads) = threads {
        settings.threads = Some(threads);
        settings.frames_in_flight = threads.min(bae_render::export::READBACK_DEPTH);
    }
    settings.pcm_audio = job.pcm_audio && job.format.is_quicktime();
    if !job.format.is_image() {
        settings.audio = job.audio.export();
        if job.format == ExportFormat::Wav {
            settings.audio.output = bae_render::export::AudioOutput::On;
        }
    }
    let alpha = supports_alpha(job.format);
    settings.alpha = match job.channels {
        Channels::RgbAlpha if alpha && job.is_straight() => ExportAlpha::Straight,
        Channels::RgbAlpha if alpha => ExportAlpha::Premultiplied,
        Channels::Alpha if alpha => ExportAlpha::AlphaOnly,
        _ if job.is_straight() => ExportAlpha::Unmatted,
        _ => ExportAlpha::Background,
    };
    if depths(job.format).len() > 1 && depths(job.format).contains(&job.bits) {
        settings.bits = Some(job.bits);
    }
    settings.compression = match job.format {
        ExportFormat::Tiff => job.compression.clone().filter(|c| c == "lzw"),
        ExportFormat::Jpeg => jpeg_quality(job.compression.as_deref())
            .map(|quality| (quality * 10).max(1).to_string()),
        ExportFormat::Exr => Some(
            job.compression
                .clone()
                .filter(|c| EXR_COMPRESSIONS.iter().any(|(_, n)| n == c))
                .unwrap_or_else(|| DEFAULT_EXR_COMPRESSION.into()),
        ),
        _ => None,
    };
    if job.format.is_image() {
        settings.start_number = job.start_number;
    }
    let g = &job.geometry;
    if g.resize
        && let Some(size) = g.size
    {
        settings.resize = Some(bae_render::export::ExportResize {
            size,
            high_quality: g.high_quality,
        });
    }
    if g.crop {
        settings.crop = g.edges;
    }
    if has_bit_rate(job.format) {
        settings.bit_rate = Some((job.bit_rate_mbps.clamp(0.1, 800.0) * 1e6) as u64);
    }
    settings
}

/// A movie's file name stem from a sequence pattern's: the frame number run
/// (`_[####]`, `####`) goes.
pub fn without_frame_run(stem: &str) -> String {
    let Some(start) = stem.find('#') else {
        return stem.to_owned();
    };
    let end = start + stem[start..].chars().take_while(|&c| c == '#').count();
    let (mut prefix, mut suffix) = (&stem[..start], &stem[end..]);
    if prefix.ends_with('[') && suffix.starts_with(']') {
        prefix = &prefix[..prefix.len() - 1];
        suffix = &suffix[1..];
    }
    let prefix = if suffix.is_empty() {
        prefix.trim_end_matches(['_', '-', ' ', '.'])
    } else {
        prefix
    };
    let joined = format!("{prefix}{suffix}");
    if joined.is_empty() {
        "output".into()
    } else {
        joined
    }
}

/// The file an output folder gets: `name_[####].png` for a sequence,
/// `name.mp4` for a movie.
pub fn default_file_name(comp: &str, format: ExportFormat) -> String {
    let name = sanitize(comp);
    if format.is_image() {
        format!("{name}_[####].{}", format.extension())
    } else {
        format!("{name}.{}", format.extension())
    }
}

/// The part of `start..=end` a comp of `frames` frames renders: AE limits the
/// range to the comp. `None` when nothing of it is inside.
pub fn limited_range(start: i64, end: i64, frames: i64) -> Option<(i64, i64)> {
    let (start, end) = (start.max(0), end.min(frames - 1));
    (start <= end).then_some((start, end))
}

/// What the status of a failed render says (#302). A file the render could not
/// write because of the disk (full, no permission, read-only, a missing folder)
/// is explained in the UI language, naming the file, never with the system's
/// or the encoder's text (`os error 28`, `AVAssetWriter: …`); other errors
/// keep their message (the queue's own are already in the UI language). The
/// error as reported goes to the render log. `tr` is the UI's translation
/// (tests pass their own).
pub fn failure_message(error: &RenderError, tr: fn(&'static str) -> &'static str) -> String {
    match error {
        RenderError::Write { path, source } => {
            write_failure(path, WriteProblem::from_error(source), tr)
        }
        RenderError::OutputIsSource { path } => tr(
            "The file “{file}” cannot be overwritten because it is used in this render. Choose another file name.",
        )
        .replace("{file}", &path.display().to_string()),
        RenderError::Unanswered { path } => tr(
            "The system's video encoder stopped answering. What was rendered is in “{file}”, but the end of the movie is missing. Restart BAE before you render again.",
        )
        .replace("{file}", &path.display().to_string()),
        RenderError::EncodeSize { codec, size } => tr(if *codec == "HEVC" {
            "{codec} could not be encoded at {size}. Choose ProRes, or a smaller size in the output module."
        } else {
            "{codec} could not be encoded at {size}. Choose HEVC or ProRes, or a smaller size in the output module."
        })
        .replace("{codec}", codec)
        .replace("{size}", &format!("{} × {}", size[0], size[1])),
        RenderError::UnreadableFootage {
            file,
            frame,
            message,
        } => tr(UNREADABLE)
            .replace("{frame}", &frame.to_string())
            .replace("{file}", file)
            .replace("{reason}", message),
        RenderError::Gpu(bae_gpu::GpuError::Stopped) => tr(GPU_STOPPED).to_owned(),
        error => error.to_string(),
    }
}

/// The sentences for `path` the render could not write: which file or
/// folder, why, and what to do about it.
pub fn write_failure(
    path: &Path,
    problem: WriteProblem,
    tr: fn(&'static str) -> &'static str,
) -> String {
    let file = path.display().to_string();
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| file.clone(), |p| p.display().to_string());
    match problem {
        WriteProblem::DiskFull => tr(
            "There is not enough disk space to write “{file}”. Free up some space or choose another output folder.",
        )
        .replace("{file}", &file),
        // An existing file that is read-only, or a folder that is.
        WriteProblem::NoPermission if path.is_file() => tr(
            "You don't have permission to replace “{file}”. Choose another file name, or make the file writable.",
        )
        .replace("{file}", &file),
        WriteProblem::NoPermission => tr(
            "You don't have permission to write to “{folder}”. Choose another output folder.",
        )
        .replace("{folder}", &folder),
        WriteProblem::FolderMissing => {
            tr("The folder “{folder}” does not exist. Choose another output folder.")
                .replace("{folder}", &folder)
        }
        WriteProblem::InUse => {
            tr("“{file}” is in use by another program. Close it there, then render again.")
                .replace("{file}", &file)
        }
        WriteProblem::PathTooLong => tr(
            "The path “{file}” is too long. Choose a shorter output folder or file name.",
        )
        .replace("{file}", &file),
        WriteProblem::Other => tr("“{file}” could not be written. The render log has the details.")
            .replace("{file}", &file),
    }
}

pub fn render_job(
    renderer: &mut Renderer,
    evaluator: &mut AnimEvaluator,
    stage: &Stage,
    job: &Job,
    progress: &mut dyn FnMut(usize, usize),
    preview: Option<&bae_render::export::ExportPreview<'_>>,
) -> Result<ItemStatus, RenderError> {
    let started = Instant::now();
    evaluator.set_proxy_use(job.proxy_use);
    evaluator.set_motion_blur(job.motion_blur);
    evaluator.set_frame_blending(job.frame_blending);
    evaluator.set_layer_switches(job.layers);
    let info = bae_motion::query::comp_info(stage, &job.comp)
        .ok_or_else(|| RenderError::Other(tr("The composition no longer exists.").to_owned()))?;
    // AE limits the range to the comp.
    let Some(range) = limited_range(job.start, job.end, info.frame_count()) else {
        return Err(RenderError::Other(
            tr("The frames are outside the composition (0–{last}).")
                .replace("{last}", &(info.frame_count() - 1).to_string()),
        ));
    };
    let frames = Frames::of(job.rate, job.frame_rate, range).skipping(job.skip);
    let times = frames.times();
    // The progress counts the frames actually rendered (the limited range).
    let total = times.len();
    // A `#` run in the name numbers the frames, one frame too (#207);
    // export_frames decides, like `bae render`.
    let request = RenderRequest {
        resolution: job.resolution.resolve(comp_resolution(stage, &job.comp)),
        purpose: RenderPurpose::Final,
        depth: render_depth(stage),
        ..RenderRequest::default()
    };
    let destinations = job
        .outputs
        .iter()
        .map(|o| {
            let path = output_path(Path::new(&o.output), o.format, &info.name)?;
            let mut settings =
                export_settings(o, path.clone(), job.render_threads, job.audio_block);
            settings.hardware_prores = job.hardware_prores;
            settings.segment_bytes = job.movie_segment_bytes;
            settings.validate(frames.rate, &request)?;
            Ok((path, settings))
        })
        .collect::<Result<Vec<_>, RenderError>>()?;
    let mut names = std::collections::HashSet::new();
    if destinations
        .iter()
        .any(|(p, _)| !names.insert(output_key(p)))
    {
        return Err(RenderError::Other(
            tr("Output modules must use different files.").to_owned(),
        ));
    }
    let total = total * destinations.len();
    let mut first = None;
    let mut done = 0;
    let mut files = 0;
    let mut warnings: Vec<String> = Vec::new();
    let gpu = renderer.gpu().clone();
    if !gpu_runs_work(&gpu) {
        return Err(gpu_stopped());
    }
    // Checked every few seconds while rendering: a render whose frames the
    // GPU no longer draws stops instead of writing black frames.
    let mut checked = Instant::now();
    let gpu_failed = AtomicBool::new(false);
    progress(0, total);
    let per_output = times.len();
    for (path, mut settings) in destinations {
        // Preferences > Output: sequences split into folders of N files.
        let segment = job
            .sequence_files_per_folder
            .filter(|limit| settings.format.is_image() && *limit < per_output);
        let segment_name = segment.map(|_| {
            let pattern = bae_render::export::explicit_pattern(&path);
            let stem =
                without_frame_run(&pattern.file_stem().unwrap_or_default().to_string_lossy());
            (pattern, stem)
        });
        // Skip existing files: the frames keep their numbers whichever of
        // them are left to render.
        let skip = job.skip_existing && settings.format.is_image();
        let mut numbered = std::borrow::Cow::Borrowed(&times);
        if skip {
            if let Some(start) = settings.start_number.take() {
                for ((number, _), n) in numbered.to_mut().iter_mut().zip(start..) {
                    *number = Some(n);
                }
            }
            if per_output > 1 || bae_render::has_frame_run(&settings.path) {
                settings.path = bae_render::export::explicit_pattern(&settings.path);
            }
        } else if job.skip_existing && path.is_file() {
            // AE: a movie cannot go on in a file that is there.
            return Err(RenderError::Other(
                tr("The file “{file}” already exists. Turn off Skip existing files, or choose another file name.")
                    .replace("{file}", &path.display().to_string()),
            ));
        }
        let start_number = settings.start_number;
        let chunk_len = segment.unwrap_or(per_output);
        let mut share = claims::Share::new();
        for (index, chunk) in numbered.chunks(chunk_len).enumerate() {
            if let Some((pattern, stem)) = &segment_name {
                // Starting # counts on through the folders.
                settings.start_number = start_number.map(|n| n + (index * chunk_len) as i64);
                settings.path = pattern
                    .with_file_name(format!("{stem}_{:04}", index + 1))
                    .join(pattern.file_name().unwrap());
            }
            let mut left = chunk;
            while !left.is_empty() {
                let began = Instant::now();
                // The files of frames that do not get written go when it
                // ends.
                let claimed = skip
                    .then(|| claims::Claims::take(&settings.path, left, share.frames()))
                    .transpose()?;
                let (others, count) = claimed
                    .as_ref()
                    .map_or((0, left.len()), |(_, others, taken)| (*others, *taken));
                // Frames others have count as done.
                if others > 0 {
                    done += others;
                    progress(done, total);
                    let number = left[0].0.unwrap_or_default();
                    first.get_or_insert_with(|| bae_render::frame_file(&settings.path, number));
                }
                let (part, later) = left[others..].split_at(count);
                left = later;
                if part.is_empty() {
                    if job.cancel.load(Ordering::Relaxed) {
                        return Ok(ItemStatus::Stopped { done, total, first });
                    }
                    continue;
                }
                let report = export_frames(
                    renderer,
                    evaluator,
                    &ExportJob {
                        stage,
                        comp: &job.comp,
                        times: part,
                        rate: frames.rate,
                        request: &request,
                        settings: &settings,
                        encoders: None,
                        preview,
                    },
                    Some(&job.cancel),
                    &mut |frame| {
                        progress(done + frame.index + 1, total);
                        if checked.elapsed() >= GPU_CHECK_INTERVAL {
                            checked = Instant::now();
                            if !gpu_runs_work(&gpu) {
                                gpu_failed.store(true, Ordering::Relaxed);
                                job.cancel.store(true, Ordering::Relaxed);
                            }
                        }
                    },
                );
                let report = match report {
                    // Footage cannot be read without a GPU either.
                    Err(RenderError::UnreadableFootage { .. }) if !gpu_runs_work(&gpu) => {
                        return Err(gpu_stopped());
                    }
                    report => report?,
                };
                if gpu_failed.load(Ordering::Relaxed) || !gpu_runs_work(&gpu) {
                    return Err(gpu_stopped());
                }
                if first.is_none() {
                    first = report.frames.first().map(|f| f.file.clone());
                }
                done += report.frames.len();
                files += report.stats.files;
                // Frames that lack an effect or show colour bars for footage
                // that could not be read: not a clean render.
                for w in report
                    .failed_effects
                    .iter()
                    .map(|f| failed_effect(stage, f))
                    .chain(
                        report
                            .failed_footage
                            .iter()
                            .map(|f| failed_footage(stage, f)),
                    )
                    .chain(report.short_effects.iter().map(|e| short_effect(stage, e)))
                {
                    if !warnings.contains(&w) {
                        warnings.push(w);
                    }
                }
                if report.stopped {
                    return Ok(ItemStatus::Stopped { done, total, first });
                }
                share.took(began.elapsed());
            }
        }
    }
    Ok(ItemStatus::Done {
        files,
        first: first.unwrap_or_default(),
        seconds: started.elapsed().as_secs_f64(),
        warnings,
    })
}

/// The warning for footage that was drawn as colour bars.
pub fn failed_footage(stage: &Stage, failed: &bae_render::FailedFootage) -> String {
    let names = failed.layers.iter();
    let layers: Vec<String> = names
        .map(|layer| bae_motion::query::display_name_of(stage, layer))
        .collect();
    let file = Path::new(&failed.file).file_name();
    let text = match failed.message == bae_render::FILE_IS_MISSING {
        true => tr(BARS_MISSING).to_owned(),
        false => tr(BARS_UNREADABLE).replace("{why}", tr(&failed.message)),
    };
    text.replace("{file}", &file.unwrap_or_default().to_string_lossy())
        .replace("{layers}", &layers.join(", "))
        .replace("{frames}", &bae_render::frame_spans(&failed.frames))
}

pub const BARS_MISSING: &str =
    "The file of “{file}” is missing: colour bars were rendered (layer {layers}, frames {frames})";
pub const BARS_UNREADABLE: &str = "“{file}” could not be read: colour bars were rendered (layer {layers}, frames {frames}): {why}";

/// The warning for an effect left out of frames.
pub fn failed_effect(stage: &Stage, failed: &bae_render::FailedEffect) -> String {
    if failed.message == bae_render::TOO_MANY_SHAPES {
        let layer = PrimPath::new(&failed.effect);
        let layer = layer.map(|l| bae_motion::query::display_name_of(stage, &l));
        return tr(
            "Layer “{layer}” has too many shapes to be drawn. It is missing in frames {frames}",
        )
        .replace("{layer}", layer.as_deref().unwrap_or(&failed.effect))
        .replace("{frames}", &bae_render::frame_spans(&failed.frames));
    }
    let Some(memory) = bae_aex::effect::memory_taken(&failed.message) else {
        return failed.warning();
    };
    tr("Effect “{effect}” took {memory} of memory and was stopped before the computer ran out. Frames {frames} were rendered without it: try smaller settings")
        .replace("{effect}", &failed.effect)
        .replace("{memory}", memory)
        .replace("{frames}", &bae_render::frame_spans(&failed.frames))
}

/// The warning for an effect that drew frames with fewer pictures than its
/// settings ask for.
pub fn short_effect(stage: &Stage, short: &bae_render::ShortEffect) -> String {
    let shortage = &short.shortage;
    tr("Effect “{effect}” used {used} of the {asked} pictures its settings ask for (frames {frames}): GPU memory has no room for more")
        .replace("{effect}", &crate::effect_names::instance_name(stage, &shortage.path))
        .replace("{used}", &shortage.used.to_string())
        .replace("{asked}", &shortage.asked.to_string())
        .replace("{frames}", &bae_render::frame_spans(&short.frames))
}

/// How often a render checks that the GPU still draws ([`gpu_runs_work`]).
pub const GPU_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the GPU still runs the work it is given: one pixel cleared to a
/// known colour and read back. After a command buffer runs past the GPU's
/// time limit, macOS ignores every later submission of the process ("Ignored
/// (for causing prior/excessive GPU errors)") while wgpu reports no loss:
/// every frame would read back as transparent black.
pub fn gpu_runs_work(gpu: &GpuContext) -> bool {
    use bae_gpu::wgpu;
    if gpu.is_lost() {
        return false;
    }
    let device = gpu.device();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("render queue GPU check"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("render queue GPU check"),
    });
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("render queue GPU check"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 1.0,
                    g: 0.0,
                    b: 1.0,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    gpu.queue().submit([encoder.finish()]);
    bae_gpu::transfer::read_texture(gpu, &texture)
        .is_ok_and(|image| image.pixel(0, 0) == [255, 0, 255, 255])
}

/// The render's error when the GPU no longer draws ([`gpu_runs_work`]).
pub fn gpu_stopped() -> RenderError {
    RenderError::Other(tr(GPU_STOPPED).to_owned())
}

pub const UNREADABLE: &str = "The render stopped at frame {frame}: the footage “{file}” could not be read ({reason}). Check the file, or import it again, then render again.";

pub const GPU_STOPPED: &str = "The GPU stopped drawing, so the frames would come out black. Save the project and restart BAE, then render again.";

/// The output file to write (AE rules):
/// - an empty one is refused (it would land in the process's working
///   directory, `/` for an app started from Finder);
/// - a folder (ending in a separator, or an existing directory) gets
///   `<comp>_[####].<ext>` inside it;
/// - the format decides the extension: a missing one is added, another image
///   or movie extension is replaced (the panel says so,
///   [`extension_follows_format`]).
pub fn output_path(
    output: &Path,
    format: ExportFormat,
    comp: &str,
) -> Result<PathBuf, RenderError> {
    let text = output.as_os_str().to_string_lossy();
    if text.trim().is_empty() {
        return Err(RenderError::Other(
            tr("Choose where to render: Output To is empty.").to_owned(),
        ));
    }
    if text.ends_with(['/', '\\']) || output.is_dir() || output.file_name().is_none() {
        return Ok(output.join(default_file_name(comp, format)));
    }
    let known = output
        .extension()
        .and_then(|e| ExportFormat::parse(&e.to_string_lossy().to_ascii_lowercase()));
    Ok(match known {
        Some(f) if f == format => output.to_owned(),
        Some(_) => output.with_extension(format.extension()),
        None => {
            let mut name = output.file_name().unwrap_or_default().to_os_string();
            name.push(".");
            name.push(format.extension());
            output.with_file_name(name)
        }
    })
}

/// The extension the output will get when the typed one does not match the
/// format (`None` when it matches or there is none yet).
pub fn extension_follows_format(output: &str, format: ExportFormat) -> Option<&'static str> {
    let ext = Path::new(output.trim()).extension()?;
    let typed = ExportFormat::parse(&ext.to_string_lossy().to_ascii_lowercase())?;
    (typed.extension() != format.extension()).then(|| format.extension())
}

/// What an output module writes: its file (a pattern for a sequence) and the
/// numbers of the frames.
pub struct Written {
    pub format: ExportFormat,
    pub path: PathBuf,
    pub numbers: std::ops::Range<i64>,
}

impl Written {
    /// `None` without an output file.
    pub fn of(output: &QueueOutput, comp: &str, frames: Frames) -> Option<Self> {
        let path = output_path(Path::new(&output.output), output.format, comp).ok()?;
        let first = output
            .start_number
            .filter(|_| output.format.is_image())
            .unwrap_or(frames.first);
        Some(Self {
            format: output.format,
            path,
            numbers: first..first + frames.count,
        })
    }

    /// Both write the same file (parts of one sequence do not).
    pub fn meets(&self, other: &Self) -> bool {
        output_key(&self.path) == output_key(&other.path)
            && (!self.format.is_image()
                || (self.numbers.start < other.numbers.end
                    && other.numbers.start < self.numbers.end))
    }
}

impl RenderQueue {
    /// The files that are there already and that Render would write over,
    /// but for those the save dialog asked about.
    pub fn existing_files(&self, stage: &Stage) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for item in &self.items {
            // Skip existing files writes over none.
            if item.status != ItemStatus::Queued || !item.render || item.skip_existing {
                continue;
            }
            let Some(info) = bae_motion::query::comp_info(stage, &item.comp) else {
                continue;
            };
            let Some(range) = limited_range(item.start, item.end, info.frame_count()) else {
                continue;
            };
            for output in &item.outputs {
                let Some(w) = Written::of(output, &info.name, item.frames(range)) else {
                    continue;
                };
                let asked = output.replace_agreed.as_deref().map(Path::new);
                for file in existing_files(w.format, &w.path, w.numbers) {
                    if asked != Some(file.as_path()) && !found.contains(&file) {
                        found.push(file);
                    }
                }
            }
        }
        found
    }
}

pub fn provider_list(registry: &Registry<dyn SourceProvider>) -> Vec<Arc<dyn SourceProvider>> {
    registry
        .snapshot()
        .iter()
        .map(|e| e.item().clone())
        .collect()
}

/// The worker: renders queued items until none is left.
pub fn run_worker(
    queue: &SharedRenderQueue,
    snapshot: &crate::snapshot::PreviewSnapshot,
    gpu: Arc<GpuContext>,
    providers: &[Arc<dyn SourceProvider>],
    effects: Option<&Registry<dyn bae_render::Effect>>,
    mut evaluator: AnimEvaluator,
    feedback: Option<&RenderFeedback>,
) {
    let report = |event| {
        if let Some(feedback) = feedback {
            (feedback.0)(event);
        }
    };
    let _awake = bae_platform::KeepAwake::new("BAE renders the render queue");
    let mut last_percent = 0;
    let mut completed = 0usize;
    let mut succeeded = true;
    let count = queue.lock().batch.len().max(1);
    report(RenderEvent::Progress(0));
    let stage = snapshot.restore();
    let mut renderer = Renderer::with_config(
        gpu,
        RendererConfig {
            frame_cache_bytes: 0,
            batch: true,
            ..RendererConfig::default()
        },
    );
    // Rendering in the background: the UI keeps getting the GPU.
    renderer.yield_to_ui(true);
    for provider in providers {
        renderer.providers_mut().register(provider.clone());
    }
    if let Some(effects) = effects {
        renderer.sync_effects(effects);
    }
    let comp_frames = |comp: &PrimPath| {
        let stage = stage.as_ref().ok()?;
        bae_motion::query::comp_info(stage, comp).map(|c| c.frame_count())
    };
    // What this render wrote: a later item does not write over it.
    let mut written: Vec<Written> = Vec::new();
    loop {
        let Some(job) = queue.lock().take_next(&comp_frames) else {
            break;
        };
        let mut log = RenderLog::new(&job);
        if let Some(error) = &log.failed {
            // (The panel shows it; it renders all the same.)
            let text = tr(NO_LOG).replace("{error}", error);
            queue.lock().error = Some(text);
        }
        // The error as reported, for the render log when the status words it
        // differently (#302).
        let mut cause = None;
        let status = match &stage {
            Err(error) => {
                cause = Some(error.clone());
                ItemStatus::Failed(
                    tr("The project could not be prepared for rendering.").to_owned(),
                )
            }
            Ok(stage) => {
                let mut progress = |done: usize, total: usize| {
                    let percent = ((100 * completed + done.saturating_mul(100) / total.max(1))
                        / count)
                        .min(100) as u8;
                    if percent != last_percent {
                        report(RenderEvent::Progress(percent));
                        last_percent = percent;
                    }
                    log.progress(&job, done, total);
                    let mut q = queue.lock();
                    q.set_status(job.id, ItemStatus::Rendering { done, total });
                };
                // Preview Output During Render Queue Output: the comp's
                // viewer shows the frames as they render (AE).
                let comp = job.comp.clone();
                let show = |time: Time, target: &bae_render::OutputTarget| {
                    let mut q = queue.lock();
                    q.preview = Some(RenderPreview {
                        comp: comp.clone(),
                        time,
                        view: target.view().clone(),
                        size: target.size(),
                        rect: target.rect(),
                    });
                    if let Some(ctx) = &q.repaint {
                        (ctx.0)(false);
                    }
                };
                let preview = job
                    .preview_output
                    .then_some(&show as &bae_render::export::ExportPreview<'_>);
                let writes: Vec<Written> = bae_motion::query::comp_info(stage, &job.comp)
                    .and_then(|info| {
                        let range = limited_range(job.start, job.end, info.frame_count())?;
                        let frames = Frames::of(job.rate, job.frame_rate, range);
                        Some((info.name, frames.skipping(job.skip)))
                    })
                    .into_iter()
                    .flat_map(|(name, frames)| {
                        job.outputs
                            .iter()
                            .filter_map(move |o| Written::of(o, &name, frames))
                    })
                    .collect();
                let taken = writes
                    .iter()
                    .filter(|_| !job.skip_existing)
                    .find(|w| written.iter().any(|o| o.meets(w)));
                let result = match taken {
                    Some(taken) => Err(RenderError::Other(
                        tr("Another item of this render just wrote “{file}”. Choose another file name.")
                            .replace("{file}", &taken.path.display().to_string()),
                    )),
                    None => render_job(
                        &mut renderer,
                        &mut evaluator,
                        stage,
                        &job,
                        &mut progress,
                        preview,
                    ),
                };
                if result.is_ok() {
                    written.extend(writes);
                }
                match result {
                    Ok(status) => status,
                    Err(error) => {
                        let message = failure_message(&error, tr);
                        cause = Some(error.to_string());
                        ItemStatus::Failed(message)
                    }
                }
            }
        };
        completed += 1;
        succeeded &= matches!(status, ItemStatus::Done { .. });
        if let Some(cause) = &cause {
            tracing::warn!("rendering {} failed: {cause}", job.comp);
        }
        let log_file = log.finish(&job, &status, cause.as_deref());
        let mut q = queue.lock();
        if let Some(it) = q.item_mut(job.id) {
            it.log_file = log_file;
        }
        if q.items()
            .iter()
            .any(|item| item.id == job.id && item.notify)
            && let Some(ctx) = &q.repaint
        {
            (ctx.0)(true);
        }
        q.set_status(job.id, status);
    }
    let mut q = queue.lock();
    let finished = succeeded && completed == count;
    report(RenderEvent::Finished {
        succeeded: finished,
    });
    if finished && q.sound_when_done {
        bae_platform::alert_sound();
    }
    q.running = false;
    q.batch.clear();
    q.preview = None;
    if let Some(ctx) = &q.repaint {
        (ctx.0)(false);
    }
}

/// The format's name in AE's output module (translated with `tr`).
pub fn format_label(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Png => "PNG Sequence",
        ExportFormat::Tiff => "TIFF Sequence",
        ExportFormat::Jpeg => "JPEG Sequence",
        ExportFormat::Wav => "Waveform Audio (WAV)",
        ExportFormat::Exr => "OpenEXR Sequence",
        ExportFormat::H264 => "H.264",
        ExportFormat::Hevc => "HEVC",
        ExportFormat::QuickTimeH264 => "QuickTime (H.264)",
        ExportFormat::QuickTimeHevc => "QuickTime (HEVC)",
        ExportFormat::ProRes422 => "QuickTime (Apple ProRes 422)",
        ExportFormat::ProRes => "QuickTime (Apple ProRes 422 HQ)",
        ExportFormat::ProRes4444 => "QuickTime (Apple ProRes 4444)",
        ExportFormat::QuickTimeAnimation => "QuickTime (Animation)",
    }
}

/// AE's names for the channels (the same in its Chinese UI).
pub fn channels_label(channels: Channels) -> &'static str {
    match channels {
        Channels::Rgb => "RGB",
        Channels::Alpha => "Alpha",
        Channels::RgbAlpha => "RGB + Alpha",
    }
}

/// What the project's frames render at (its color depth).
pub fn render_depth(stage: &bae_model::Stage) -> bae_render::BitDepth {
    bae_render::BitDepth::of_bits(bae_motion::project_settings::bit_depth(stage))
}

/// The comp's resolution as a pixel step (Composition Settings > Resolution:
/// 1 Full, 2 Half, 3 Third, 4 Quarter, more Custom).
pub fn comp_resolution(stage: &bae_model::Stage, comp: &PrimPath) -> u32 {
    comp_steps(stage, comp)[0]
}

/// The comp's resolution as pixel steps (horizontal, vertical).
pub fn comp_steps(stage: &bae_model::Stage, comp: &PrimPath) -> [u32; 2] {
    match stage
        .prim(comp)
        .and_then(|v| query::static_value(&v, "resolution"))
    {
        Some(bae_model::Value::Vec2([h, v])) => [(h as u32).max(1), (v as u32).max(1)],
        _ => [1, 1],
    }
}

//! Render Queue (AE: Composition ▸ Add to Render Queue, Cmd/Ctrl+M; Window ▸
//! Render Queue): comps queued with an output format, path and frame range
//! (the work area by default), rendered one after another on a background
//! thread through 04's export pipeline ([`bae_render::export_frames`]: async
//! readback, parallel encoders), with progress, cancel and "show in Finder".
//!
//! Rendering never blocks the UI: the stage is snapshotted when Render is
//! pressed (later edits do not affect the running render, as in AE), and the
//! worker has its own renderer on the shared GPU context. The queue is runtime
//! state of the app ([`SharedRenderQueue`] resource), not project data.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use bae_anim::LayerQuality;
use bae_app::{Registry, Resources};
use bae_gpu::GpuContext;
use bae_model::{FrameRate, PrimPath, Stage, Time};
use bae_motion::query::CompInfo;
use bae_platform::disk::WriteProblem;
use bae_render::{
    AnimEvaluator, ExportAlpha, ExportFormat, ExportJob, ExportSettings, LayerSwitchUse, ProxyUse,
    RenderError, RenderPurpose, RenderRequest, Renderer, RendererConfig, SourceProvider, SwitchUse,
    existing_files, export_frames,
};
use bae_ui::Accessible as _;
use bae_ui::theme::color;
use bae_ui::{Panel, PanelContext, TabInfo, tr};

use crate::gpu_preview::{PreviewEffects, PreviewSources};
use crate::panel_columns::{Column, Columns};

mod chrome;
mod claims;
mod filenames;
mod item_menu;
mod output_picker;
pub(crate) use filenames::add as add_to_queue;
pub mod ae_templates;
pub(crate) mod scripting;
pub(crate) mod templates;
use item_menu::{ItemAction, LogMode, RenderLog};
use templates::{Library, NameDialog, Template};
pub(crate) use templates::{Purpose, Span, Store};

/// Formats offered in the panel and by `bae render --format`.
/// WAV comes last, as in AE's Format menu.
pub const FORMATS: &[ExportFormat] = &[
    ExportFormat::Png,
    ExportFormat::Tiff,
    ExportFormat::Jpeg,
    ExportFormat::Targa,
    ExportFormat::Dpx,
    ExportFormat::Cineon,
    ExportFormat::Psd,
    #[cfg(windows)]
    ExportFormat::Avi,
    ExportFormat::Exr,
    ExportFormat::H264,
    ExportFormat::Hevc,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    ExportFormat::QuickTimeH264,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    ExportFormat::QuickTimeHevc,
    ExportFormat::ProRes422,
    ExportFormat::ProRes,
    ExportFormat::ProResLt,
    ExportFormat::ProResProxy,
    ExportFormat::ProRes4444,
    ExportFormat::ProRes4444Xq,
    ExportFormat::QuickTimeAnimation,
    ExportFormat::Gif,
    ExportFormat::Aiff,
    ExportFormat::M4a,
    ExportFormat::Mp3,
    ExportFormat::Wav,
];

/// Available render presets use the composition's work area. Field rendering
/// and multi-machine output require export modes the renderer does not provide.
/// The last: Motion Blur and Frame Blending, the same in each (AE 26.2.1).
const RS_TEMPLATES: [(&str, Option<QueueResolution>, ProxyUse, SwitchUse); 5] = [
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
pub(crate) const SWITCH_USES: [(SwitchUse, &str); 3] = [
    (SwitchUse::Current, "Current Settings"),
    (SwitchUse::Checked, "On for Checked Layers"),
    (SwitchUse::Off, "Off for All Layers"),
];

/// The menu entry of `v`.
fn label_of<T: PartialEq>(entries: &[(T, &'static str)], v: &T) -> &'static str {
    entries.iter().find(|(e, _)| e == v).map_or("", |(_, l)| l)
}

/// Render Settings ▸ Quality, in AE's menu order.
pub(crate) const QUALITIES: [(Option<LayerQuality>, &str); 4] = [
    (None, "Current Settings"),
    (Some(LayerQuality::Best), "Best"),
    (Some(LayerQuality::Draft), "Draft"),
    (Some(LayerQuality::Wireframe), "Wireframe"),
];

/// Render Settings ▸ Effects, the same.
pub(crate) const EFFECT_USES: [(SwitchUse, &str); 3] = [
    (SwitchUse::Current, "Current Settings"),
    (SwitchUse::Checked, "All On"),
    (SwitchUse::Off, "All Off"),
];

/// Render Settings ▸ Solo Switches and Guide Layers.
pub(crate) const LAYER_USES: [(bool, &str); 2] = [(true, "Current Settings"), (false, "All Off")];

/// Render Settings ▸ Proxy Use, in AE's menu order.
pub(crate) const PROXY_USES: [(ProxyUse, &str); 4] = [
    (ProxyUse::Current, "Current Settings"),
    (ProxyUse::All, "Use All Proxies"),
    (ProxyUse::CompsOnly, "Use Comp Proxies Only"),
    (ProxyUse::None, "Use No Proxies"),
];

/// What BAE writes for an Output Module template: format, channels, video
/// bit rate.
type OmSettings = (ExportFormat, Channels, f64);

/// AE 26's Output Module templates in its menu order and what BAE writes for
/// them (`None`: greyed, a format BAE does not write).
const OM_TEMPLATES: [(&str, Option<OmSettings>); 12] = [
    ("Multi-Machine Sequence", None),
    (
        "TIFF Sequence with Alpha",
        Some((
            ExportFormat::Tiff,
            Channels::RgbAlpha,
            DEFAULT_BIT_RATE_MBPS,
        )),
    ),
    (
        "AIFF 48kHz",
        Some((ExportFormat::Aiff, Channels::Rgb, DEFAULT_BIT_RATE_MBPS)),
    ),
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

/// What `item`'s Render Settings are, line by line: a label and its value.
pub(crate) fn render_summary(item: &QueueItem) -> Vec<(&'static str, String)> {
    let layers = item.layers;
    let of = |set: SwitchUse| label_of(&SWITCH_USES, &set);
    let span = match item.time_span() {
        Span::WorkArea => tr("Work Area Only").to_owned(),
        Span::Composition => tr("Length of Comp").to_owned(),
        Span::Custom(..) => format!("{} – {}", item.start, item.end),
    };
    let mut lines = vec![
        (
            "Quality:",
            tr(label_of(&QUALITIES, &layers.quality)).to_owned(),
        ),
        (
            "Resolution:",
            match item.resolution {
                QueueResolution::Custom([x, y]) => format!("{} ({x} × {y})", tr("Custom")),
                r => tr(r.label()).to_owned(),
            },
        ),
        (
            "Color Depth:",
            tr(label_of(&RENDER_DEPTHS, &item.depth)).to_owned(),
        ),
        (
            "Proxy Use:",
            tr(label_of(&PROXY_USES, &item.proxy_use)).to_owned(),
        ),
        (
            "Effects:",
            tr(label_of(&EFFECT_USES, &layers.effects)).to_owned(),
        ),
        (
            "Solo Switches:",
            tr(label_of(&LAYER_USES, &layers.solo)).to_owned(),
        ),
        (
            "Guide Layers:",
            tr(label_of(&LAYER_USES, &layers.guides)).to_owned(),
        ),
        ("Frame Blending:", tr(of(item.frame_blending)).to_owned()),
        ("Motion Blur:", tr(of(item.motion_blur)).to_owned()),
        ("Time Span:", span),
    ];
    if let Some(rate) = item.frame_rate {
        let rate = crate::dialogs::fields::trimmed(rate.as_f64(), 2);
        lines.push(("Frame Rate:", rate));
    }
    lines
}

/// The same of an output module.
pub(crate) fn output_summary(module: &QueueOutput) -> Vec<(&'static str, String)> {
    let mut lines = vec![
        ("Format:", tr(format_label(module.format)).to_owned()),
        ("Channels:", channels_label(module.channels).to_owned()),
    ];
    if has_bit_rate(module.format) {
        lines.push(("Target Bitrate:", format!("{} Mbps", module.bit_rate_mbps)));
    }
    if module.geometry.resize
        && let Some([w, h]) = module.geometry.size
    {
        lines.push(("Size:", format!("{w} x {h}")));
    }
    if module.format.carries_audio() {
        let audio = module.audio;
        lines.push(("Audio:", format!("{} kHz", f64::from(audio.rate) / 1000.0)));
    }
    lines
}

/// AE's Pre-Render Default output module (Edit ▸ Templates ▸ Output
/// Module), what Composition ▸ Pre-render… queues: Lossless in AE 26.2.1
/// (its preferences' "Pre-render OM Index" names 无损, and a Pre-render
/// item gets that output module).
const PRE_RENDER_TEMPLATE: &str = "Lossless";

/// What the Pre-Render Default output module writes.
fn pre_render_settings() -> OmSettings {
    OM_TEMPLATES
        .iter()
        .find(|(name, _)| *name == PRE_RENDER_TEMPLATE)
        .and_then(|(_, settings)| *settings)
        .expect("Lossless is a built-in template")
}

/// Composition ▸ Pre-render…: asks where, in AE's Output Movie To dialog
/// (the comp's name, a QuickTime movie), then queues `comp` with
/// [`RenderQueue::add_pre_render`]. Cancel queues nothing (AE 26.2.1).
/// Returns whether it queued.
pub(crate) fn pre_render(cx: &PanelContext<'_>, comp: &CompInfo) -> bool {
    let format = shared(cx.resources).lock().format_for(Purpose::PreRender);
    let request = bae_ui::files::SaveRequest {
        title: tr("Output Movie To").to_owned(),
        filters: vec![(
            tr(format_label(format)).to_owned(),
            vec![format.extension().to_owned()],
        )],
        directory: Some(default_output_dir()),
        file_name: format!("{}.{}", sanitize(&comp.name), format.extension()),
    };
    let Some(path) = cx
        .resources
        .get::<bae_ui::files::SharedFilePicker>()
        .and_then(|picker| picker.0.save(&request))
    else {
        return false;
    };
    shared(cx.resources).lock().add_pre_render(comp, &path);
    true
}

/// The Output Module template an item's settings match, if any.
fn om_template(item: &QueueOutput) -> Option<&'static str> {
    if !item.plain() {
        return None;
    }
    OM_TEMPLATES.iter().find_map(|(name, t)| {
        let (f, c, rate) = (*t)?;
        let rate_matches = !has_bit_rate(f) || (item.bit_rate_mbps - rate).abs() < 1e-6;
        (item.format == f && item.channels == c && rate_matches).then_some(*name)
    })
}

enum TemplatePick {
    Name(String),
    Custom,
    Save,
}

/// The template arrow as AE lays it out: the current template first, a
/// separator, the others in AE's order (user templates after the built-ins),
/// Custom..., a separator and Make Template.... No check marks.
fn template_menu(
    ui: &mut egui::Ui,
    id: egui::Id,
    label: &str,
    items: Vec<(&str, bool)>,
    selected: Option<&str>,
    can_save: bool,
) -> Option<TemplatePick> {
    let resp = chrome::chevron_box(ui, label);
    let mut picked = None;
    bae_ui::native_menu::show_popup(egui::Popup::menu(&resp).id(id), &mut |ui| {
        let current = items.iter().find(|(name, _)| Some(*name) == selected);
        let others = items.iter().filter(|(name, _)| Some(*name) != selected);
        if let Some(&(name, _)) = current {
            if ui.button(name).clicked() {
                picked = Some(TemplatePick::Name(name.to_owned()));
                ui.close();
            }
            ui.separator();
        }
        for &(name, enabled) in others {
            if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
                picked = Some(TemplatePick::Name(name.to_owned()));
                ui.close();
            }
        }
        if ui.button(tr("Custom...")).clicked() {
            picked = Some(TemplatePick::Custom);
            ui.close();
        }
        ui.separator();
        if ui
            .add_enabled(can_save, egui::Button::new(tr("Make Template...")))
            .clicked()
        {
            picked = Some(TemplatePick::Save);
            ui.close();
        }
    });
    picked
}

#[cfg(windows)]
fn mf_codec(format: ExportFormat) -> Option<bae_media::VideoCodec> {
    match format {
        ExportFormat::H264 | ExportFormat::QuickTimeH264 => Some(bae_media::VideoCodec::H264),
        ExportFormat::Hevc | ExportFormat::QuickTimeHevc => Some(bae_media::VideoCodec::Hevc),
        _ => None,
    }
}

/// Formats the host can encode.
pub fn format_available(format: ExportFormat) -> bool {
    if format == ExportFormat::Avi {
        return cfg!(windows);
    }
    if matches!(format, ExportFormat::M4a | ExportFormat::Mp3) {
        #[cfg(windows)]
        return bae_media::media_foundation::audio_available(format == ExportFormat::Mp3, false);
        #[cfg(not(windows))]
        return cfg!(target_os = "macos") && format == ExportFormat::M4a;
    }
    #[cfg(target_os = "macos")]
    if matches!(format, ExportFormat::Hevc | ExportFormat::QuickTimeHevc) {
        return !bae_media::apple::AvWriterFormat::hevc_encoder_missing();
    }
    #[cfg(windows)]
    if let Some(codec) = mf_codec(format) {
        return bae_media::media_foundation::encoder_available(codec);
    }
    // Animation movies are written by BAE itself on every platform, ProRes where the system
    // has no encoder.
    matches!(format, ExportFormat::Installed(_))
        || format.is_audio()
        || format == ExportFormat::Gif
        || format == ExportFormat::QuickTimeAnimation
        || format.is_prores()
        || format.is_image()
        || cfg!(any(target_os = "macos", target_os = "linux"))
}

/// What this computer lacks to write `format`, though it is offered
/// ([`format_available`]): English, for [`tr`]. Linux writes movies with the
/// `ffmpeg` of its distribution, which not everybody has.
#[cfg(target_os = "linux")]
pub(crate) fn cannot_encode(format: ExportFormat) -> Option<&'static str> {
    use bae_media::VideoCodec;
    let codec = match format {
        ExportFormat::H264 | ExportFormat::QuickTimeH264 => VideoCodec::H264,
        ExportFormat::Hevc | ExportFormat::QuickTimeHevc => VideoCodec::Hevc,
        _ => return None,
    };
    bae_media::missing_encoder(codec, bae_gpu::warm_up::request_redraw)
}

#[cfg(windows)]
fn probe_movie_formats() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if let Err(err) = std::thread::Builder::new()
            .name("bae-output-formats".into())
            .spawn(|| {
                for format in [
                    ExportFormat::H264,
                    ExportFormat::Hevc,
                    ExportFormat::M4a,
                    ExportFormat::Mp3,
                ] {
                    format_available(format);
                    bae_gpu::warm_up::request_redraw();
                }
            })
        {
            tracing::warn!("could not start output format detection: {err}");
        }
    });
}

/// The menu never waits for Media Foundation enumeration on the UI thread.
pub(crate) fn ui_format_available(format: ExportFormat) -> bool {
    #[cfg(windows)]
    if matches!(format, ExportFormat::M4a | ExportFormat::Mp3) {
        return bae_media::media_foundation::audio_available(format == ExportFormat::Mp3, true);
    }
    #[cfg(windows)]
    if let Some(codec) = mf_codec(format) {
        return bae_media::media_foundation::cached_encoder_availability(codec) == Some(true);
    }
    format_available(format)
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
    depths(format).first().copied().unwrap_or(8)
}

/// The depths AE offers for `format` (bits per channel; EXR's Floating
/// Point is 16 or 32 per its options): Millions of Colors (8), Trillions of
/// Colors (16), Floating Point (32). HEVC's 10 is its Main 10 profile,
/// picked in its Format Options (the Depth menu shows Millions of Colors).
pub fn depths(format: ExportFormat) -> &'static [u8] {
    match format {
        ExportFormat::Dpx | ExportFormat::Cineon => &[10],
        ExportFormat::Png => &[8, 16],
        ExportFormat::Tiff => &[8, 16, 32],
        ExportFormat::Exr => &[16, 32],
        ExportFormat::Hevc | ExportFormat::QuickTimeHevc => &[8, 10],
        f if f.is_audio() => &[],
        _ => &[8],
    }
}

/// The Color a format fixes when it writes alpha: PNG stores straight
/// alpha, OpenEXR premultiplied (AE greys the menu).
pub fn fixed_straight(format: ExportFormat, channels: Channels) -> Option<bool> {
    match (format, channels) {
        (ExportFormat::Png | ExportFormat::Psd, Channels::RgbAlpha) => Some(true),
        (ExportFormat::Exr, Channels::RgbAlpha) => Some(false),
        _ => None,
    }
}

/// After Effects takes the movie for one with straight colour (nothing in it says which), so
/// that soft edges come out dark there: ProRes 4444 as its own template writes it.
pub fn read_as_straight(format: ExportFormat, channels: Channels, straight: bool) -> bool {
    matches!(
        format,
        ExportFormat::ProRes4444 | ExportFormat::ProRes4444Xq
    ) && channels == Channels::RgbAlpha
        && !straight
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
pub(crate) const DEFAULT_JPEG_QUALITY: f64 = 9.0;

/// The JPEG Options quality, 0 to 10 as AE's, an output module's
/// `compression` holds (`q7`); `None` for another format's compression.
pub(crate) fn jpeg_quality(compression: Option<&str>) -> Option<u8> {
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
        ExportFormat::ProRes4444 | ExportFormat::ProRes4444Xq => Channels::RgbAlpha,
        _ => Channels::Rgb,
    }
}

/// A new output module's format: AE's Movie Default, "H.264 - Match Render
/// Settings - 15 Mbps" (systems without an H.264 encoder: PNG Sequence).
pub(crate) const DEFAULT_FORMAT: ExportFormat = if cfg!(target_os = "android") {
    ExportFormat::Png
} else {
    ExportFormat::H264
};

/// Target bit rate of a new H.264 / HEVC output module, in Mbps (AE 26's
/// Movie Default "H.264 - Match Render Settings - 15 Mbps").
pub const DEFAULT_BIT_RATE_MBPS: f64 = 15.0;

/// Whether `format` has the Bitrate Encoding option, CBR or VBR, 1 pass
/// (AE's H.264 Options; its QuickTime Options have none).
pub fn has_bitrate_encoding(format: ExportFormat) -> bool {
    matches!(format, ExportFormat::H264 | ExportFormat::Hevc)
}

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
pub(crate) enum QueueResolution {
    Current,
    #[default]
    Full,
    Half,
    Third,
    Quarter,
    Custom([u32; 2]),
}

impl QueueResolution {
    pub(crate) const ALL: [Self; 5] = [
        Self::Current,
        Self::Full,
        Self::Half,
        Self::Third,
        Self::Quarter,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Current => "Current Settings",
            Self::Full => "Full",
            Self::Half => "Half",
            Self::Third => "Third",
            Self::Quarter => "Quarter",
            Self::Custom(_) => "Custom...",
        }
    }

    pub(crate) fn from_steps(steps: [u32; 2]) -> Option<Self> {
        match steps {
            [0, 0] => Some(Self::Current),
            [x, y] if x == y && x <= 4 => Some(Self::ALL[x as usize]),
            [1..=99, 1..=99] => Some(Self::Custom(steps)),
            _ => None,
        }
    }

    pub(crate) fn steps(self, current: [u32; 2]) -> [u32; 2] {
        match self {
            Self::Current => current,
            Self::Full => [1; 2],
            Self::Half => [2; 2],
            Self::Third => [3; 2],
            Self::Quarter => [4; 2],
            Self::Custom(steps) => steps.map(|n| n.clamp(1, 99)),
        }
    }

    pub(crate) fn size(self, current: [u32; 2], info: &CompInfo) -> [u32; 2] {
        let [x, y] = self.steps(current);
        [info.width.div_ceil(x), info.height.div_ceil(y)]
    }
}

pub(crate) const RENDER_DEPTHS: [(Option<u8>, &str); 4] = [
    (None, "Current Settings"),
    (Some(8), "8 bits per channel"),
    (Some(16), "16 bits per channel"),
    (Some(32), "32 bits per channel"),
];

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
        /// as colour bars because it could not be read; and a movie that
        /// is VBR where CBR was asked for (shown under the item, "Done
        /// (with Warnings)").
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
pub(crate) enum PostRender {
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
    pub(crate) frame_rate: Option<FrameRate>,
    /// Its value while it is off (AE's Best Settings have 30 there).
    pub(crate) other_rate: FrameRate,
    /// Frames left out after each one rendered, which lasts as long as all of
    /// them (scripts: `skipFrames`).
    pub(crate) skip: u32,
    /// Render Settings ▸ Skip existing files ([`claims`]).
    pub(crate) skip_existing: bool,
    /// All destinations, in the order shown under this render item.
    pub outputs: Vec<QueueOutput>,
    log: LogMode,
    log_file: Option<PathBuf>,
    render_template: Option<String>,
    /// First and last frame (comp frames, inclusive).
    pub start: i64,
    /// Last frame (inclusive).
    pub end: i64,
    /// Render Settings ▸ Time Span and the frames it was when last looked at
    /// ([`QueueItem::follow`]).
    span: (Span, (i64, i64)),
    /// The rendered size, independent of the output module.
    pub(crate) resolution: QueueResolution,
    pub(crate) depth: Option<u8>,
    /// Render Settings ▸ Proxy Use (Best Settings: none).
    pub(crate) proxy_use: ProxyUse,
    /// Render Settings ▸ Motion Blur (Best Settings: On for Checked Layers).
    pub(crate) motion_blur: SwitchUse,
    /// Render Settings ▸ Frame Blending, the same.
    pub(crate) frame_blending: SwitchUse,
    /// Render Settings ▸ Quality, Effects, Solo Switches, Guide Layers.
    pub(crate) layers: LayerSwitchUse,
    /// Output Module ▸ Post-Render Action, run once the item is Done (File
    /// ▸ Create Proxy: Set Proxy; Composition ▸ Pre-render…: Import &
    /// Replace Usage).
    pub(crate) post_render: PostRender,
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
    /// Where that render wrote its outputs, one for each: the panel shows these, whatever the
    /// disk has become since.
    written: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
}

impl QueueItem {
    /// Render Settings ▸ Time Span. Frames set by themselves are a custom one.
    pub(crate) fn time_span(&self) -> Span {
        let (span, frames) = &self.span;
        if *frames == (self.start, self.end) {
            return span.clone();
        }
        Span::frames(self.rate, (self.start, self.end))
    }

    pub(crate) fn set_time_span(&mut self, span: Span, comp: &CompInfo) {
        self.rate = comp.frame_rate;
        (self.start, self.end) = span.range(comp);
        self.span = (span, (self.start, self.end));
    }

    /// Takes the comp as it is now: until it renders, an item on the work
    /// area or the whole comp renders what that is by then, not what it was
    /// when the comp was queued, and a custom time span keeps its times at
    /// another frame rate (AE 26.2.1).
    pub(crate) fn follow(&mut self, comp: &CompInfo) {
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
    fn frames(&self, range: (i64, i64)) -> Frames {
        Frames::of(self.rate, self.frame_rate, range).skipping(self.skip)
    }
}

/// The frames a render item writes of a range of comp frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frames {
    rate: FrameRate,
    /// The time of the first one.
    from: Time,
    /// Its number.
    first: i64,
    count: i64,
    /// At the comp's own frame rate.
    own: bool,
}

impl Frames {
    /// Comp frames `start..=end` at `comp` frames per second written at
    /// `other` (the comp's when `None`). As AE 26.2.1 (measured): from the
    /// range's start in steps of that rate, the number of frames rounded up,
    /// numbered from the frame the start has at that rate, rounded down.
    fn of(comp: FrameRate, other: Option<FrameRate>, (start, end): (i64, i64)) -> Self {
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
    fn skipping(self, skip: u32) -> Self {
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
    fn times(&self) -> Vec<(Option<i64>, Time)> {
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
    naming: filenames::Naming,
    template: Option<String>,
    /// Output format.
    pub format: ExportFormat,
    /// Flattened settings for the selected movie module.
    pub(crate) writer_options: Vec<u8>,
    /// Output file; for sequences a pattern (`name_[####].png`).
    pub output: String,
    /// Channels written.
    pub channels: Channels,
    /// H.264 / HEVC target bit rate in Mbps.
    pub bit_rate_mbps: f64,
    /// Bitrate Encoding ▸ CBR instead of VBR, 1 pass (the formats of
    /// [`has_bitrate_encoding`]).
    pub constant_bit_rate: bool,
    /// QuickTime PCM audio, or AAC when unchecked.
    pub pcm_audio: bool,
    /// Bits per channel (see [`depths`]).
    pub bits: u8,
    /// Color: Straight (Unmatted) instead of Premultiplied (Matted); some
    /// formats fix it ([`fixed_straight`]).
    pub straight: bool,
    /// TIFF `lzw`, Targa `rle`, an OpenEXR compression ([`EXR_COMPRESSIONS`]); `None`:
    /// the format's default (TIFF and Targa uncompressed, EXR Piz).
    pub compression: Option<String>,
    /// Starting # of an image sequence; `None`: Use Comp Frame Number.
    pub start_number: Option<i64>,
    /// Output Color Space, in a project OCIO manages the colors of
    /// ([`bae_render::export::ExportSettings::color_space`]); empty: the working space.
    pub color_space: String,
    pub preserve_rgb: bool,
    pub embed_profile: bool,
    pub output_profile: String,
    pub linear_light: Option<bool>,
    /// Resize and Crop.
    pub geometry: OutputGeometry,
    /// Output Audio, sample rate, bit depth and channels.
    pub audio: QueueAudio,
    /// The `output` the system's save dialog asked about replacing: Render
    /// does not ask again.
    replace_agreed: Option<String>,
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
            output: if format.is_audio() {
                OutputAudio::On
            } else {
                OutputAudio::Auto
            },
            rate: 48_000,
            bits: 16,
            channels: 2,
        }
    }

    fn export(self) -> bae_render::export::ExportAudioFormat {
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
    if matches!(format, ExportFormat::Mp3 | ExportFormat::M4a) {
        return &[44100, 48000];
    }
    let aac = matches!(format, ExportFormat::H264 | ExportFormat::Hevc)
        || (format.is_quicktime() && !format.only_pcm() && !pcm_audio);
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
    fn new(format: ExportFormat, output: String, naming: filenames::Naming) -> Self {
        Self {
            naming,
            template: None,
            format,
            writer_options: Vec::new(),
            output,
            channels: default_channels(format),
            bit_rate_mbps: DEFAULT_BIT_RATE_MBPS,
            constant_bit_rate: false,
            pcm_audio: true,
            bits: default_bits(format),
            straight: false,
            compression: None,
            start_number: None,
            color_space: String::new(),
            preserve_rgb: false,
            embed_profile: false,
            output_profile: String::new(),
            linear_light: None,
            geometry: OutputGeometry::default(),
            audio: QueueAudio::for_format(format),
            replace_agreed: None,
        }
    }

    /// Writes `path`, picked in the system's save dialog (it asks before a
    /// file is replaced).
    fn set_picked(&mut self, path: &Path) {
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
            && self.color_space.is_empty()
            && !self.preserve_rgb
            && !self.embed_profile
            && self.output_profile.is_empty()
            && self.linear_light.is_none()
            && !self.geometry.resize
            && !self.geometry.crop
            && (self.format.is_image() || self.audio == QueueAudio::for_format(self.format))
            && !self.holds_bit_rate()
    }

    /// The movie is written at a constant bit rate (CBR).
    pub fn holds_bit_rate(&self) -> bool {
        self.constant_bit_rate && has_bitrate_encoding(self.format)
    }

    /// Switches the format, the output's extension and its frame numbering
    /// with it (a movie is one file, a sequence numbers its files), and the
    /// channels to the format's default.
    pub fn set_format(&mut self, format: ExportFormat) {
        let from = self.format;
        if from != format {
            self.writer_options.clear();
        }
        self.format = format;
        self.channels = default_channels(format);
        self.bits = default_bits(format);
        self.compression = None;
        // A sound file always writes sound; leaving one, back to Auto.
        if format.is_audio() {
            if format != ExportFormat::Wav {
                self.audio.bits = 16;
            }
            self.audio.output = OutputAudio::On;
        } else if from.is_audio() {
            self.audio.output = OutputAudio::Auto;
        }
        if format == ExportFormat::Avi {
            self.audio.bits = 16;
        }
        if !audio_rates(format, self.pcm_audio).contains(&self.audio.rate) {
            self.audio.rate = 48_000;
        }
        let path = Path::new(&self.output);
        if !path
            .extension()
            .is_some_and(|e| known_extension(e).is_some())
        {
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
    items: Vec<QueueItem>,
    next_id: u64,
    started_since_autosave: bool,
    running: bool,
    /// Items of the running render (queued when Render was pressed; later ones
    /// wait for the next Render, the snapshot does not have their edits).
    batch: Vec<u64>,
    sequence_files_per_folder: Option<usize>,
    audio_block: Option<[u32; 4]>,
    render_threads: Option<usize>,
    /// Export ▸ Play Sound When Render Finishes, when the batch started.
    sound_when_done: bool,
    /// Export ▸ Enable Hardware Accelerated Encoding for ProRes, when the
    /// batch started.
    hardware_prores: bool,
    /// Preferences ▸ Output ▸ Segment Video-Only Movies At (bytes), when the
    /// batch started.
    movie_segment_bytes: Option<u64>,
    /// Preferences ▸ Output ▸ Preview Output During Render Queue Output, when
    /// the batch started.
    preview_output: bool,
    /// The frame rendering now, for its comp's viewer.
    preview: Option<RenderPreview>,
    repaint: Option<egui::Context>,
    /// The render items selected in the Render Queue panel (Composition >
    /// Add Output Module works on them).
    selected: Vec<u64>,
    /// Why Render did not start.
    error: Option<String>,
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
    pub(crate) fn format_for(&self, purpose: Purpose) -> ExportFormat {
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
    pub(super) fn assign_output(&mut self, automatic: bool) {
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

    fn add_with_format(&mut self, comp: &CompInfo, output_dir: &Path, format: ExportFormat) -> u64 {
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
            written: Vec::new(),
            start,
            end,
            span: (Span::WorkArea, (start, end)),
            resolution: QueueResolution::Full,
            depth: None,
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
    pub(crate) fn add_proxy(&mut self, comp: &CompInfo, output: &Path, still: Option<i64>) -> u64 {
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
    pub(crate) fn add_pre_render(&mut self, comp: &CompInfo, output: &Path) -> u64 {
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
    pub(crate) fn add_preview(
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
            ctx.request_repaint();
        }
    }

    fn duplicate(&mut self, id: u64, keep_names: bool) {
        let Some(index) = self.items.iter().position(|it| it.id == id) else {
            return;
        };
        let mut copy = self.items[index].clone();
        copy.id = self.next_id;
        self.next_id += 1;
        copy.render = true;
        copy.started = None;
        copy.log_file = None;
        copy.written.clear();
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

    fn output_names(&self) -> std::collections::HashSet<String> {
        self.items
            .iter()
            .flat_map(|i| i.outputs.iter().map(|o| output_key(Path::new(&o.output))))
            .collect()
    }

    fn add_output(&mut self, id: u64) {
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
    pub(crate) fn follow(&mut self, stage: &Stage) {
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
    fn begin(&mut self) -> bool {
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
    fn take_next(&mut self, comp_frames: &dyn Fn(&PrimPath) -> Option<i64>) -> Option<Job> {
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
        item.written.clear();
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
            depth: item.depth,
            proxy_use: item.proxy_use,
            motion_blur: item.motion_blur,
            frame_blending: item.frame_blending,
            layers: item.layers,
            cancel: item.cancel.clone(),
        })
    }

    fn set_status(&mut self, id: u64, status: ItemStatus) {
        if let Some(item) = self.item_mut(id) {
            item.status = status;
        }
        if let Some(ctx) = &self.repaint {
            ctx.request_repaint();
        }
    }
}

/// The frame the render queue is rendering now, as an 8-bit picture
/// (Preview Output During Render Queue Output).
#[derive(Clone, Debug)]
pub(crate) struct RenderPreview {
    pub comp: PrimPath,
    pub time: Time,
    pub view: bae_gpu::wgpu::TextureView,
    pub size: [u32; 2],
    pub rect: bae_render::IRect,
}

impl RenderQueue {
    /// The frame rendering now when it is of `comp`.
    pub(crate) fn preview_of(&self, comp: &PrimPath) -> Option<RenderPreview> {
        self.preview
            .clone()
            .filter(|p| p.comp == *comp && self.running)
    }

    /// As while it renders `preview`; `None`: as when it is done.
    #[cfg(test)]
    pub(crate) fn render_for_test(&mut self, preview: Option<RenderPreview>) {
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
pub(crate) fn preview_of(resources: &Resources, comp: &PrimPath) -> Option<RenderPreview> {
    resources
        .get::<SharedRenderQueue>()?
        .lock()
        .preview_of(comp)
}

/// Whether the render queue renders now.
pub(crate) fn rendering(resources: &Resources) -> bool {
    resources
        .get::<SharedRenderQueue>()
        .is_some_and(|queue| queue.lock().is_running())
}

/// The active frame counter for the Info and Flowchart panels.
pub(crate) fn panel_progress(resources: &Resources, stage: &Stage) -> Option<String> {
    if !crate::prefs::current(resources)
        .bool("appearance.show_rendering_progress_in_info_flowchart")
    {
        return None;
    }
    let queue = resources.get::<SharedRenderQueue>()?.lock();
    queue.items().iter().find_map(|item| {
        let ItemStatus::Rendering { done, total } = item.status else {
            return None;
        };
        Some(format!(
            "{} {}  {done}/{total}",
            tr("Rendering"),
            bae_motion::query::display_name_of(stage, &item.comp)
        ))
    })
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
    pub(crate) fn use_templates(&self, store: &Arc<Store>) {
        self.1.get_or_init(|| store.clone());
    }

    /// Locks the queue.
    pub fn lock(&self) -> MutexGuard<'_, RenderQueue> {
        self.0.lock().unwrap()
    }
}

/// The app's queue (a per-thread one where the app has none: tests).
pub(crate) fn shared(resources: &Resources) -> SharedRenderQueue {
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
fn output_dir_from(videos: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    videos.or(home).unwrap_or_else(|| PathBuf::from("."))
}

/// Keep a sequence's trailing frame token when assigning a unique destination.
fn output_key(path: &Path) -> String {
    let name = path.to_string_lossy();
    if cfg!(windows) {
        name.replace('/', "\\").to_lowercase()
    } else {
        name.into_owned()
    }
}

fn unique_name(output: &str, used: &std::collections::HashSet<String>) -> String {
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
pub(crate) fn sanitize(name: &str) -> String {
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
pub(crate) struct Job {
    id: u64,
    comp: PrimPath,
    /// The comp's.
    rate: FrameRate,
    /// Another one to write at.
    frame_rate: Option<FrameRate>,
    /// Frames left out after each ([`Frames::skipping`]).
    skip: u32,
    skip_existing: bool,
    outputs: Vec<QueueOutput>,
    log: LogMode,
    sequence_files_per_folder: Option<usize>,
    audio_block: Option<Time>,
    render_threads: Option<usize>,
    hardware_prores: bool,
    movie_segment_bytes: Option<u64>,
    preview_output: bool,
    start: i64,
    end: i64,
    depth: Option<u8>,
    resolution: QueueResolution,
    proxy_use: ProxyUse,
    motion_blur: SwitchUse,
    frame_blending: SwitchUse,
    layers: LayerSwitchUse,
    cancel: Arc<AtomicBool>,
}

fn render_threads(prefs: &bae_prefs::Preferences, cores: usize) -> usize {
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
fn export_settings(
    job: &QueueOutput,
    output: PathBuf,
    threads: Option<usize>,
    audio_block: Option<Time>,
) -> ExportSettings {
    let mut settings = ExportSettings::new(job.format, output);
    settings.writer_options.clone_from(&job.writer_options);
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
    if job.format.carries_audio() {
        settings.audio = job.audio.export();
        if job.format.is_audio() {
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
        ExportFormat::Gif | ExportFormat::M4a | ExportFormat::Mp3 => job.compression.clone(),
        ExportFormat::Tiff => job.compression.clone().filter(|c| c == "lzw"),
        ExportFormat::Targa => job.compression.clone().filter(|c| c == "rle"),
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
    settings.color_space.clone_from(&job.color_space);
    settings.preserve_rgb = job.preserve_rgb;
    settings.embed_profile = job.embed_profile;
    settings.output_profile.clone_from(&job.output_profile);
    settings.linear_light = job.linear_light;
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
        settings.constant_bit_rate = job.holds_bit_rate();
    }
    settings
}

/// A movie's file name stem from a sequence pattern's: the frame number run
/// (`_[####]`, `####`) goes.
fn without_frame_run(stem: &str) -> String {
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
fn default_file_name(comp: &str, format: ExportFormat) -> String {
    let name = sanitize(comp);
    if format.is_image() {
        format!("{name}_[####].{}", format.extension())
    } else {
        format!("{name}.{}", format.extension())
    }
}

/// The part of `start..=end` a comp of `frames` frames renders: AE limits the
/// range to the comp. `None` when nothing of it is inside.
pub(crate) fn limited_range(start: i64, end: i64, frames: i64) -> Option<(i64, i64)> {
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
pub(crate) fn failure_message(error: &RenderError, tr: fn(&'static str) -> &'static str) -> String {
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
        RenderError::UnverifiedMovie { path } => tr(UNVERIFIED_MOVIE)
            .replace("{file}", &path.display().to_string()),
        RenderError::RejectedBitRate => tr(REJECTED_BIT_RATE).to_owned(),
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
        RenderError::LayerTooLarge {
            layer,
            frame: Some(frame),
            size,
            limit,
        } => tr(LAYER_TOO_LARGE)
            .replace("{frame}", &frame.to_string())
            .replace("{layer}", layer.name())
            .replace("{size}", &format!("{} × {}", size[0], size[1]))
            .replace("{limit}", &limit.to_string()),
        RenderError::NoMemoryAt { frame, .. } => {
            tr(NO_MEMORY).replace("{frame}", &frame.to_string())
        }
        #[cfg(target_os = "linux")]
        RenderError::NoEncoder(why) => tr(why).to_owned(),
        error => error.to_string(),
    }
}

/// The sentences for `path` the render could not write: which file or
/// folder, why, and what to do about it.
fn write_failure(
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

pub(crate) fn render_job(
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
    let [x, y] = job
        .resolution
        .steps(crate::viewer::comp_steps(stage, &job.comp));
    // Match the viewer: composite at the finer step, then integrate rectangular
    // cells in working space before applying any output module settings.
    let grid = (x != y).then(|| {
        bae_render::DisplayGrid::new(
            bae_render::IRect::from_size(info.width, info.height),
            [x, y],
        )
    });
    let request = RenderRequest {
        resolution: bae_render::Resolution::Custom(x.min(y)),
        roi: grid.map(|g| g.rect()),
        purpose: RenderPurpose::Final,
        depth: job
            .depth
            .map(bae_render::BitDepth::of_bits)
            .unwrap_or_else(|| crate::project::render_depth(stage)),
        ..RenderRequest::default()
    };
    let destinations = job
        .outputs
        .iter()
        .map(|o| {
            let path = output_path(Path::new(&o.output), o.format, &info.name)?;
            let mut settings =
                export_settings(o, path.clone(), job.render_threads, job.audio_block);
            settings.grid = grid;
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
    let mut warnings: Vec<String> = crate::fonts_used::missing_fonts(stage, &job.comp)
        .iter()
        .map(|font| missing_font(stage, font))
        .collect();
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
                for w in report_warnings(stage, &report) {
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

/// What an export says under its item when it is done: frames that lack an
/// effect, show colour bars for footage that could not be read or lack characters
/// of a text (not a clean render), and a movie that is VBR where CBR was asked for.
fn report_warnings(stage: &Stage, report: &bae_render::ExportReport) -> Vec<String> {
    let effects = report.failed_effects.iter();
    let footage = report.failed_footage.iter();
    let short = report.short_effects.iter();
    let text = report.undrawn_text.iter();
    effects
        .map(|f| failed_effect(stage, f))
        .chain(footage.map(|f| failed_footage(stage, f)))
        .chain(short.map(|e| short_effect(stage, e)))
        .chain(text.map(|t| undrawn_text(stage, t)))
        .chain(
            report
                .bit_rate_limit
                .map(|limit| limit.message(tr(bae_render::export::BitRateLimit::WARNING.0))),
        )
        .chain(
            report
                .no_constant_bit_rate
                .then(|| tr(NO_CONSTANT_BIT_RATE).to_owned()),
        )
        .collect()
}

const UNVERIFIED_MOVIE: &str =
    "The movie header could not be verified. The file was kept at “{file}”.";
const REJECTED_BIT_RATE: &str = "The encoder could not write a movie at this bit rate. Choose a lower bit rate or another codec.";
const NO_CONSTANT_BIT_RATE: &str =
    "This computer's encoder has no constant bit rate: the movie was exported as VBR";

/// The warning for footage that was drawn as colour bars.
pub(crate) fn failed_footage(stage: &Stage, failed: &bae_render::FailedFootage) -> String {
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

/// The warning for text drawn with another font.
fn missing_font(stage: &Stage, font: &bae_package::FontUse) -> String {
    let names = font.users.iter();
    let layers: Vec<String> = names
        .map(|layer| bae_motion::query::display_name_of(stage, layer))
        .collect();
    tr(FONT_MISSING)
        .replace("{font}", &font.name)
        .replace("{layers}", &layers.join(", "))
}

/// The warning for characters that are missing in the picture of a text layer.
pub(crate) fn undrawn_text(stage: &Stage, text: &bae_render::UndrawnText) -> String {
    let layer = bae_motion::query::display_name_of(stage, &text.layer);
    tr(TEXT_UNDRAWN)
        .replace("{characters}", &text.characters)
        .replace("{font}", &text.font)
        .replace("{layer}", &layer)
}

const TEXT_UNDRAWN: &str = "“{characters}” is missing in the picture: the font “{font}” has no outlines for it (layer {layer})";
const FONT_MISSING: &str =
    "The font “{font}” is not on this computer: another one was drawn (layer {layers})";
const BARS_MISSING: &str =
    "The file of “{file}” is missing: colour bars were rendered (layer {layers}, frames {frames})";
const BARS_UNREADABLE: &str = "“{file}” could not be read: colour bars were rendered (layer {layers}, frames {frames}): {why}";

const STYLES_LACK: &str =
    "No graphics card: some styles of layer “{layer}” are missing in frames {frames}";
const COARSER: &str = "Layer “{layer}” is less sharp in frames {frames}: it needs a larger picture than the graphics card has room for";
const WITHOUT_OWN_BLUR: &str = "Effect “{effect}” was drawn without the motion blur it makes itself (frames {frames}): the plug-in stopped when it drew it. How the layer moves is blurred as before";

/// The warning for an effect left out of frames.
fn failed_effect(stage: &Stage, failed: &bae_render::FailedEffect) -> String {
    if failed.message == bae_render::TOO_MANY_SHAPES {
        let layer = PrimPath::new(&failed.effect);
        let layer = layer.map(|l| bae_motion::query::display_name_of(stage, &l));
        return tr(
            "Layer “{layer}” has too many shapes to be drawn. It is missing in frames {frames}",
        )
        .replace("{layer}", layer.as_deref().unwrap_or(&failed.effect))
        .replace("{frames}", &bae_render::frame_spans(&failed.frames));
    }
    let about = match &*failed.message {
        bae_render::STYLES_NEED_A_CARD => Some(STYLES_LACK),
        bae_render::DRAWN_COARSER => Some(COARSER),
        _ => None,
    };
    if let Some(about) = about {
        let layer = PrimPath::new(&failed.effect);
        let layer = layer.map(|l| bae_motion::query::display_name_of(stage, &l));
        return tr(about)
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
fn short_effect(stage: &Stage, short: &bae_render::ShortEffect) -> String {
    let shortage = &short.shortage;
    if shortage.own_blur {
        return tr(WITHOUT_OWN_BLUR)
            .replace(
                "{effect}",
                &crate::effects::instance_name(stage, &shortage.path),
            )
            .replace("{frames}", &bae_render::frame_spans(&short.frames));
    }
    tr("Effect “{effect}” used {used} of the {asked} pictures its settings ask for (frames {frames}): GPU memory has no room for more")
        .replace("{effect}", &crate::effects::instance_name(stage, &shortage.path))
        .replace("{used}", &shortage.used.to_string())
        .replace("{asked}", &shortage.asked.to_string())
        .replace("{frames}", &bae_render::frame_spans(&short.frames))
}

/// How often a render checks that the GPU still draws ([`gpu_runs_work`]).
const GPU_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the GPU still runs the work it is given: one pixel cleared to a
/// known colour and read back. After a command buffer runs past the GPU's
/// time limit, macOS ignores every later submission of the process ("Ignored
/// (for causing prior/excessive GPU errors)") while wgpu reports no loss:
/// every frame would read back as transparent black.
fn gpu_runs_work(gpu: &GpuContext) -> bool {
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
fn gpu_stopped() -> RenderError {
    RenderError::Other(tr(GPU_STOPPED).to_owned())
}

const UNREADABLE: &str = "The render stopped at frame {frame}: the footage “{file}” could not be read ({reason}). Check the file, or import it again, then render again.";

const LAYER_TOO_LARGE: &str = "The render stopped at frame {frame}: layer “{layer}” needs an image of {size}, and this graphics card makes them up to {limit} on a side. Make the layer or its effects smaller, or render at a lower resolution.";
const NO_MEMORY: &str = "There is not enough graphics memory for frame {frame}, so the render stopped there. Close other programs that use the graphics card, render at a lower resolution, or turn off Enable Multi-Frame Rendering in Preferences > Memory & CPU, then render again.";
const GPU_STOPPED: &str = "The GPU stopped drawing, so the frames would come out black. Save the project and restart BAE, then render again.";

// Only for replacing a suffix. A matching extension never chooses a module.
fn known_extension(ext: &std::ffi::OsStr) -> Option<ExportFormat> {
    let ext = ext.to_str()?;
    ExportFormat::parse(&ext.to_ascii_lowercase())
        .or_else(|| ExportFormat::writers().find(|f| ext.eq_ignore_ascii_case(f.extension())))
}

/// The output file to write (AE rules):
/// - an empty one is refused (it would land in the process's working
///   directory, `/` for an app started from Finder);
/// - a folder (ending in a separator, or an existing directory) gets
///   `<comp>_[####].<ext>` inside it;
/// - one that is not a whole path is in the folder outputs begin in, not in the program's;
/// - the format decides the extension: a missing one is added, another image
///   or movie extension is replaced (the panel says so,
///   [`extension_follows_format`]).
fn output_path(output: &Path, format: ExportFormat, comp: &str) -> Result<PathBuf, RenderError> {
    output_path_if(output, format, comp, Path::is_dir)
}

/// [`output_path`] with what the disk says of a path: whether it is a folder.
fn output_path_if(
    output: &Path,
    format: ExportFormat,
    comp: &str,
    is_folder_there: impl Fn(&Path) -> bool,
) -> Result<PathBuf, RenderError> {
    let text = output.as_os_str().to_string_lossy();
    if text.trim().is_empty() {
        return Err(RenderError::Other(
            tr("Choose where to render: Output To is empty.").to_owned(),
        ));
    }
    let is_folder = text.ends_with(['/', '\\']);
    let whole;
    let output = if output.is_absolute() || output.has_root() {
        output
    } else {
        whole = default_output_dir().join(output);
        &whole
    };
    if is_folder || output.file_name().is_none() || is_folder_there(output) {
        return Ok(output.join(default_file_name(comp, format)));
    }
    let known = output.extension().and_then(known_extension);
    Ok(match known {
        Some(f)
            if f == format
                || (matches!(format, ExportFormat::Installed(_))
                    && f.extension() == format.extension()) =>
        {
            output.to_owned()
        }
        Some(_) => output.with_extension(format.extension()),
        None => {
            let mut name = output.file_name().unwrap_or_default().to_os_string();
            name.push(".");
            name.push(format.extension());
            output.with_file_name(name)
        }
    })
}

/// Asks the disk whether a path is a folder (in tests: something that counts).
#[derive(Clone)]
struct Disk(Arc<dyn Fn(&Path) -> bool + Send + Sync>);

impl Default for Disk {
    fn default() -> Self {
        Self(Arc::new(Path::is_dir))
    }
}

impl std::fmt::Debug for Disk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Disk")
    }
}

/// Where an output will go, for the panel. That is drawn many times a second and must not wait
/// for a disk: a share that is gone takes seconds to answer. It is asked once for each output,
/// format, comp and state, on a thread of its own; until it has answered the path counts as
/// that of a file.
#[derive(Debug, Default)]
struct Place {
    of: Option<(
        String,
        ExportFormat,
        String,
        std::mem::Discriminant<ItemStatus>,
    )>,
    answer: Arc<OnceLock<bool>>,
    answered: bool,
    /// The whole path; `None` without an output.
    path: Option<PathBuf>,
}

impl Place {
    fn follow(
        &mut self,
        module: &QueueOutput,
        comp: &str,
        state: std::mem::Discriminant<ItemStatus>,
        disk: &Disk,
        ctx: &egui::Context,
    ) {
        let same = self.of.as_ref().is_some_and(|(output, format, name, of)| {
            *output == module.output && *format == module.format && name == comp && *of == state
        });
        let given = Path::new(&module.output);
        let find = |folder: bool, asked: &mut Option<PathBuf>| {
            let there = std::cell::RefCell::new(None);
            let path = output_path_if(given, module.format, comp, |path| {
                *there.borrow_mut() = Some(path.to_owned());
                folder
            });
            *asked = there.into_inner();
            path.ok()
        };
        if !same {
            let mut asked = None;
            self.path = find(false, &mut asked);
            self.of = Some((module.output.clone(), module.format, comp.to_owned(), state));
            self.answer = Arc::default();
            // (Nothing to ask when the text says it.)
            self.answered = asked.is_none();
            if let Some(path) = asked {
                let (disk, answer, ctx) = (disk.clone(), self.answer.clone(), ctx.clone());
                let asks = std::thread::Builder::new().name("bae-output-folder".into());
                let asks = asks.spawn(move || {
                    let _ = answer.set((disk.0)(&path));
                    ctx.request_repaint();
                });
                if let Err(error) = asks {
                    tracing::warn!("not asked what an output is: {error}");
                }
            }
        } else if !self.answered
            && let Some(&folder) = self.answer.get()
        {
            self.answered = true;
            if folder {
                self.path = find(true, &mut None);
            }
        }
    }

    /// The path when it is not where `output` says: that is a folder, or not a whole path.
    /// (Another extension is told by itself, [`extension_follows_format`].)
    fn other_than(&self, output: &str) -> Option<&Path> {
        let path = self.path.as_deref()?;
        (path.parent() != Path::new(output).parent()).then_some(path)
    }
}

/// The extension the output will get when the typed one does not match the
/// format (`None` when it matches or there is none yet).
fn extension_follows_format(output: &str, format: ExportFormat) -> Option<&'static str> {
    let ext = Path::new(output.trim()).extension()?;
    let typed = known_extension(ext)?;
    (typed.extension() != format.extension()).then(|| format.extension())
}

/// What an output module writes: its file (a pattern for a sequence) and the
/// numbers of the frames.
struct Written {
    format: ExportFormat,
    path: PathBuf,
    numbers: std::ops::Range<i64>,
}

impl Written {
    /// `None` without an output file.
    fn of(output: &QueueOutput, comp: &str, frames: Frames) -> Option<Self> {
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
    fn meets(&self, other: &Self) -> bool {
        output_key(&self.path) == output_key(&other.path)
            && (!self.format.is_image()
                || (self.numbers.start < other.numbers.end
                    && other.numbers.start < self.numbers.end))
    }
}

impl RenderQueue {
    /// The files that are there already and that Render would write over,
    /// but for those the save dialog asked about.
    fn existing_files(&self, stage: &Stage) -> Vec<PathBuf> {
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

/// Render: asks first where layer styles would be missing, and then as [`render_over`].
pub(crate) fn render(cx: &PanelContext<'_>) {
    let lacking = {
        let queue = shared(cx.resources);
        let mut queue = queue.lock();
        if queue.running {
            return;
        }
        queue.follow(cx.stage);
        let waiting = |i: &&QueueItem| i.status == ItemStatus::Queued && i.render;
        let comps = queue.items.iter().filter(waiting).map(|i| &i.comp);
        let layers = comps.flat_map(|comp| crate::styles_lacking::layers(cx.stage, comp));
        layers.collect::<std::collections::HashSet<_>>().len()
    };
    if lacking > 0 {
        crate::dialogs::styles_lacking::ask(cx, lacking);
    } else {
        render_over(cx);
    }
}

/// Renders: as AE, asks first when files would be written over.
pub(crate) fn render_over(cx: &PanelContext<'_>) {
    let existing = {
        let queue = shared(cx.resources);
        let mut queue = queue.lock();
        if queue.running {
            return;
        }
        queue.follow(cx.stage);
        queue.existing_files(cx.stage)
    };
    if existing.is_empty() {
        render_now(cx);
    } else {
        crate::dialogs::replace_files::ask(cx, &existing);
    }
}

/// Starts the queued items; the panel says when that fails.
pub(crate) fn render_now(cx: &PanelContext<'_>) {
    let queue = shared(cx.resources);
    let error = start(&queue, cx.stage, cx.resources).err();
    queue.lock().error = error;
}

/// Starts rendering the queued items on a background thread, one after
/// another. Does nothing when already rendering or nothing is queued.
pub fn start(
    queue: &SharedRenderQueue,
    stage: &Stage,
    resources: &Resources,
) -> Result<(), String> {
    let gpu = resources
        .get::<Arc<GpuContext>>()
        .cloned()
        .ok_or_else(|| tr("Rendering needs a GPU."))?;
    let providers: Vec<Arc<dyn SourceProvider>> = resources
        .get::<PreviewSources>()
        .map(|s| provider_list(&s.0))
        .unwrap_or_default();
    let effects = resources.get::<PreviewEffects>().map(|e| e.0.clone());
    let prefs = crate::prefs::current(resources);
    {
        let mut queue = queue.lock();
        queue.follow(stage);
        // Check the whole batch before the first item can replace a file.
        for item in queue
            .items
            .iter()
            .filter(|i| i.status == ItemStatus::Queued && i.render)
        {
            for module in &item.outputs {
                if module.format == ExportFormat::Wav {
                    continue;
                }
                let settings = export_settings(module, PathBuf::new(), None, None);
                if let Err(name) = settings.validate_output_target(stage) {
                    return Err(tr(
                        "Output color space “{name}” is unavailable. Choose another space.",
                    )
                    .replace("{name}", name));
                }
            }
        }
        if !queue.begin() {
            return Ok(());
        }
        queue.audio_block = bae_prefs::parse_timecode(prefs.str("audio.audio_block_duration"));
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        queue.render_threads = Some(render_threads(&prefs, cores));
        queue.sequence_files_per_folder = prefs
            .bool("export.segment_sequences_enabled")
            .then(|| prefs.int("export.segment_sequences_files").clamp(1, 99999) as usize);
        queue.sound_when_done = prefs.bool("export.play_sound_when_render_finishes");
        queue.hardware_prores = prefs.bool("export.enable_prores_hardware_encoding");
        queue.movie_segment_bytes =
            prefs
                .bool("export.segment_video_only_movies_enabled")
                .then(|| {
                    (prefs
                        .int("export.segment_video_only_movies_mb")
                        .clamp(1, 999_999) as u64)
                        << 20
                });
        queue.preview_output = prefs.bool("export.preview_output_during_render_queue");
    }
    let snapshot = crate::preview_snapshot::PreviewSnapshot::take(stage);
    let feedback = resources.get::<RenderFeedback>().cloned();
    let project = crate::common::project_place(resources);
    let worker_queue = queue.clone();
    let actions = resources.get::<bae_ui::Actions>().cloned();
    let batch = queue.lock().batch.clone();
    let worker = std::thread::Builder::new()
        .name("bae-render-queue".into())
        .spawn(move || {
            // No text goes to a file in another font because the fonts are still looked for.
            bae_text::read_font_names();
            let evaluator = AnimEvaluator::new(None)
                .with_assets(bae_render::AssetFiles::open(project.as_deref()))
                .only_seen();
            run_worker(
                &worker_queue,
                &snapshot,
                gpu,
                &providers,
                effects.as_deref(),
                evaluator,
                feedback.as_ref(),
            );
            let said = {
                let q = worker_queue.lock();
                let items = q.items.iter().filter(|item| batch.contains(&item.id));
                over(&items.collect::<Vec<_>>())
            };
            if let (Some(actions), Some(said)) = (actions, said) {
                let notice = bae_ui::action::ids::NOTICE;
                actions.send(bae_ui::Invocation::with_params(notice, said));
            }
        });
    let mut q = queue.lock();
    match worker {
        Ok(_) => {
            q.started_since_autosave = true;
            Ok(())
        }
        Err(error) => {
            q.running = false;
            q.batch.clear();
            Err(error.to_string())
        }
    }
}

fn provider_list(registry: &Registry<dyn SourceProvider>) -> Vec<Arc<dyn SourceProvider>> {
    registry
        .snapshot()
        .iter()
        .map(|e| e.item().clone())
        .collect()
}

/// The worker: renders queued items until none is left.
pub(crate) fn run_worker(
    queue: &SharedRenderQueue,
    snapshot: &crate::preview_snapshot::PreviewSnapshot,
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
    let mut failed = false;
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
            let text = tr(crate::why::NO_LOG).replace("{error}", error);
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
                        ctx.request_repaint();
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
                if let Some(item) = queue.lock().item_mut(job.id) {
                    item.written = writes.iter().map(|w| w.path.clone()).collect();
                }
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
        failed |= matches!(status, ItemStatus::Failed(_));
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
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        q.set_status(job.id, status);
    }
    let mut q = queue.lock();
    let finished = succeeded && completed == count;
    report(RenderEvent::Finished {
        succeeded: finished,
    });
    let sound = q.sound_when_done;
    q.running = false;
    q.batch.clear();
    q.preview = None;
    if let Some(ctx) = &q.repaint {
        ctx.request_repaint();
    }
    drop(q);
    if sound {
        if failed {
            bae_platform::RenderSound::Error.play();
        } else if finished {
            bae_platform::RenderSound::Complete.play();
        }
    }
}

/// "Show in Finder" in the platform's words.
fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Show in Folder"
    }
}

const COLUMNS: &[Column] = &[
    Column::new("Render", 69.0, true, false),
    Column::new("Label", 21.0, true, false),
    Column::new("#", 24.0, true, false),
    Column::new("Comp Name", 118.0, true, true),
    Column::new("Status", 100.0, true, false),
    Column::new("Started", 131.0, true, false),
    Column::new("Render Time", 129.0, true, false),
    Column::new("Comment", 132.0, false, false),
    Column::new("Notify", 78.0, true, false),
    Column::new("Comp Size", 90.0, false, false),
    Column::new("Frames", 54.0, false, false),
    Column::new("Duration", 88.0, false, false),
    Column::new("Estimated Time", 100.0, false, false),
];

/// File ▸ Create Proxy ▸ Still… / Movie…: asks where (a PNG), queues the
/// selected comp (or the active one) to render its proxy and shows the Render
/// Queue. A still is the comp's current frame.
pub(crate) fn create_proxy(cx: &mut PanelContext<'_>, session: &crate::SharedSession, still: bool) {
    let comp = {
        let s = session.lock();
        s.selected_items
            .iter()
            .find(|p| {
                cx.stage
                    .prim(p)
                    .is_some_and(|v| v.is_a(&bae_model::PrimType::COMP))
            })
            .cloned()
            .or_else(|| s.active_comp.clone())
    };
    let Some(info) = comp.and_then(|c| bae_motion::query::comp_info(cx.stage, &c)) else {
        crate::why::say(cx, "Create Proxy", crate::why::NO_COMP);
        return;
    };
    let name = sanitize(&info.name);
    let request = bae_ui::files::SaveRequest {
        title: tr("Create Proxy").to_owned(),
        filters: vec![(tr("PNG Sequence").to_owned(), vec!["png".to_owned()])],
        directory: Some(default_output_dir().join(&name)),
        file_name: format!("{name}_Proxy.png"),
    };
    let Some(path) = cx
        .resources
        .get::<bae_ui::files::SharedFilePicker>()
        .and_then(|picker| picker.0.save(&request))
    else {
        return;
    };
    let frame = still.then(|| {
        let t = session.lock().time(&info.path);
        info.frame_rate.time_to_frame(t)
    });
    shared(cx.resources).lock().add_proxy(&info, &path, frame);
    cx.open_panel("render_queue");
}

/// The Render Queue panel.
/// The Render Queue panel's own AE shortcuts (`RQOutlinePano`, `CPanoRender`).
pub(crate) mod keys {
    /// Enter / Return: Render.
    pub const START: &str = "motion.comp.start_rendering";
    /// Cmd/Ctrl+. or Esc: Stop.
    pub const STOP: &str = "motion.comp.stop_rendering";
    /// Down / Up (Shift adds): the next / previous render item.
    pub const SELECT_NEXT: &str = "motion.panel.select_next";
    pub const SELECT_PREVIOUS: &str = "motion.panel.select_previous";
    /// Right / Left: twirl the selected items open / closed.
    pub const TWIRL_OPEN: &str = "motion.panel.twirl_open";
    pub const TWIRL_CLOSED: &str = "motion.panel.twirl_closed";
}

impl RenderQueuePanel {
    /// Changes the selection of the items `order`.
    fn pick(
        &mut self,
        order: &[u64],
        change: impl FnOnce(&mut crate::pick::Picks<u64>, &mut Vec<u64>),
    ) {
        let is = |id: &&u64| self.views.get(*id).is_some_and(|v| v.selected);
        let mut selected: Vec<u64> = order.iter().filter(is).copied().collect();
        change(&mut self.picks, &mut selected);
        for id in order {
            self.views.entry(*id).or_default().selected = selected.contains(id);
        }
    }

    /// (selected, twirled closed) of a render item's row.
    #[cfg(test)]
    pub(crate) fn view_state(&self, id: u64) -> (bool, bool) {
        self.views
            .get(&id)
            .map_or((false, false), |v| (v.selected, v.collapsed))
    }

    /// Render, Stop, and moving and twirling the selection with the arrow keys.
    fn panel_key(&mut self, inv: &bae_ui::Invocation, cx: &PanelContext<'_>) -> bool {
        let queue = shared(cx.resources);
        match inv.id.as_str() {
            keys::START => {
                if !queue.lock().is_running() {
                    render(cx);
                }
            }
            keys::STOP => {
                queue.lock().stop();
            }
            keys::SELECT_NEXT | keys::SELECT_PREVIOUS => {
                let order: Vec<u64> = queue.lock().items.iter().map(|i| i.id).collect();
                let add = inv.params["add"].as_bool() == Some(true);
                let down = inv.id == keys::SELECT_NEXT;
                self.pick(&order, |picks, selected| {
                    picks.step(selected, &order, down, add);
                });
            }
            keys::TWIRL_OPEN | keys::TWIRL_CLOSED => {
                let open = inv.id == keys::TWIRL_OPEN;
                for v in self.views.values_mut().filter(|v| v.selected) {
                    v.collapsed = !open;
                }
            }
            _ => return false,
        }
        true
    }
}

#[derive(Debug, Default)]
pub struct RenderQueuePanel {
    columns: Columns,
    /// Twirl state of each render item.
    views: std::collections::HashMap<u64, ItemView>,
    picks: crate::pick::Picks<u64>,
    /// The Current Render twirl / Info.
    details: bool,
    naming: Option<(u64, Option<usize>, NameDialog)>,
    file_editor: Option<filenames::Editor>,
    disk: Disk,
}

impl Panel for RenderQueuePanel {
    fn on_action(&mut self, inv: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
        if let Some(id) = inv.params["queue_item"].as_u64() {
            let queue = shared(cx.resources);
            let mut queue = queue.lock();
            let Some(item) = queue.item_mut(id) else {
                return true;
            };
            let action = match inv.id.as_str() {
                crate::actions::ids::DUPLICATE
                    if inv.params["keep_names"].as_bool() == Some(true) =>
                {
                    ItemAction::DuplicateWithName
                }
                crate::actions::ids::DUPLICATE => ItemAction::Duplicate,
                "motion.comp.add_output_module" => ItemAction::AddOutput,
                "motion.layer.reveal_composition_in_project" => ItemAction::Reveal,
                _ => return false,
            };
            if action.enabled(
                matches!(item.status, ItemStatus::Rendering { .. }),
                cx.stage.has_prim(&item.comp),
            ) {
                match action {
                    ItemAction::Duplicate | ItemAction::DuplicateWithName => {
                        queue.duplicate(id, action == ItemAction::DuplicateWithName)
                    }
                    ItemAction::AddOutput => queue.add_output(id),
                    ItemAction::Reveal => {
                        crate::common::session(cx.resources).lock().selected_items =
                            vec![item.comp.clone()];
                        cx.open_panel("project");
                    }
                    // The panel runs these itself.
                    ItemAction::RevealOutput | ItemAction::RenderAgain | ItemAction::Remove => {}
                }
            }
            return true;
        }
        // Edit ▸ Clear (Delete): the selected render items, except one that
        // is rendering.
        if inv.id == crate::actions::ids::DELETE {
            let queue = shared(cx.resources);
            let mut queue = queue.lock();
            for (&id, _) in self.views.iter().filter(|(_, v)| v.selected) {
                queue.remove(id);
            }
            return true;
        }
        if self.panel_key(inv, cx) {
            return true;
        }
        // Edit ▸ Duplicate: the selected render items (AE).
        if inv.id == crate::actions::ids::DUPLICATE {
            let selected: Vec<u64> = {
                let of = |(id, v): (&u64, &ItemView)| v.selected.then_some(*id);
                self.views.iter().filter_map(of).collect()
            };
            if selected.is_empty() {
                crate::why::say(cx, &inv.id, crate::why::NO_RENDER_ITEM);
            }
            let queue = shared(cx.resources);
            for id in selected {
                queue.lock().duplicate(id, false);
            }
            return true;
        }
        if inv.id != CHOOSE_OUTPUT {
            // The commands of layers have none here (AE).
            return crate::item_keys::refuse(cx, &inv.id);
        }
        let (Some(id), Some(index)) = (
            inv.params["item"].as_u64(),
            inv.params["module"]
                .as_u64()
                .and_then(|i| usize::try_from(i).ok()),
        ) else {
            return true;
        };
        let queue = shared(cx.resources);
        let request = queue.lock().item_mut(id).and_then(|item| {
            let module = item.outputs.get(index)?;
            Some(module.output_request(&item.comp_name))
        });
        if let Some((request, folder, checked)) = request
            && let Some(picker) = cx.resources.get::<bae_ui::files::SharedFilePicker>()
            && let Some((path, folder)) = picker.0.save_output(&request, &folder, checked)
            && let Some(module) = queue
                .lock()
                .item_mut(id)
                .and_then(|i| i.outputs.get_mut(index))
            && !module.pick_output(&path, folder.as_deref())
        {
            cx.notice(tr("Enter a single valid folder name."));
        }
        true
    }

    fn menu(&mut self, ui: &mut egui::Ui, _cx: &mut PanelContext<'_>) {
        self.columns.menu(ui, COLUMNS);
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(serde_json::to_value(&self.columns).unwrap())
    }

    fn tab(&self, _cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Render Queue"))
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        // Inset from the panel's edges like the other panels (#228).
        let pad = bae_ui::theme::metrics::PANEL_PADDING as i8;
        egui::Frame::new()
            .inner_margin(egui::Margin::same(pad))
            .show(ui, |ui| self.contents(ui, cx));
    }
}

impl RenderQueuePanel {
    fn contents(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let queue = shared(cx.resources);
        let (running, queued) = {
            let mut q = queue.lock();
            q.repaint = Some(ui.ctx().clone());
            q.selected = q
                .items
                .iter()
                .map(|i| i.id)
                .filter(|id| self.views.get(id).is_some_and(|v| v.selected))
                .collect();
            (q.running, q.queued())
        };
        // Post-Render Action, once per finished item (none after a failed
        // or stopped render): Set Proxy (File ▸ Create Proxy), Import, and
        // Import & Replace Usage (Composition ▸ Pre-render…).
        let finished: Vec<(PostRender, PathBuf, FrameRate, bool)> = queue
            .lock()
            .items
            .iter_mut()
            .filter_map(|i| match &i.status {
                ItemStatus::Done { first, .. } if i.post_render != PostRender::None => {
                    let straight = i.outputs.first().is_some_and(QueueOutput::is_straight);
                    let action = std::mem::take(&mut i.post_render);
                    let rate = i.frames((i.start, i.end)).rate;
                    Some((action, first.clone(), rate, straight))
                }
                _ => None,
            })
            .collect();
        for (action, file, rate, straight) in finished {
            match action {
                PostRender::None => {}
                PostRender::Import => {
                    crate::import::import_rendered(cx, &file, rate, straight, None)
                }
                PostRender::ImportReplace(item) => {
                    crate::import::import_rendered(cx, &file, rate, straight, Some(&item))
                }
                PostRender::SetProxy(item) => crate::import::set_proxy_to(cx, &item, &file),
            }
        }
        let store = cx.resources.get::<Arc<Store>>();
        let library = store.and_then(|s| s.snapshot());
        if let (Some(editor), Some(store)) = (&mut self.file_editor, store)
            && editor.show(ui, cx, store, &queue)
        {
            self.file_editor = None;
        }
        let project = cx
            .resources
            .get::<bae_ui::files::ProjectFile>()
            .and_then(|p| p.named());
        if let Some((id, module, dialog)) = &mut self.naming
            && let Some(store) = store
            && dialog.show(ui, store)
        {
            if dialog.saved
                && let Some(item) = queue.lock().item_mut(*id)
            {
                let name = Some(dialog.name.trim().to_owned());
                if let Some(index) = module {
                    if let Some(output) = item.outputs.get_mut(*index) {
                        output.template = name;
                    }
                } else {
                    item.render_template = name;
                }
            }
            self.naming = None;
        }
        let current = {
            let q = queue.lock();
            q.items.iter().find_map(|i| match i.status {
                ItemStatus::Rendering { done, total } => Some((
                    i.comp_name.clone(),
                    i.started,
                    (
                        done,
                        total,
                        i.started
                            .and_then(|t| t.elapsed().ok())
                            .map_or(0.0, |d| d.as_secs_f64()),
                    ),
                )),
                _ => None,
            })
        };
        let progress = chrome::Progress {
            running,
            current: current.as_ref().map(|c| c.2),
            queued,
        };
        match chrome::current_render(ui, &progress, &mut self.details) {
            // `start` locks the queue itself.
            Some(chrome::BarAction::Render) => {
                render(cx);
            }
            Some(chrome::BarAction::Stop) => {
                queue.lock().stop();
            }
            None => {}
        }
        if self.details
            && let Some((comp, _, (done, total, _))) = &current
        {
            ui.label(format!("{comp}  ·  {done} / {total}"));
        }
        let error = queue.lock().error.clone();
        if let Some(error) = error {
            ui.colored_label(ui.visuals().error_fg_color, &error);
            if let Some(request) = crate::dialogs::logs::buttons(ui, &error, None) {
                request.run(ui.ctx(), cx.resources);
            }
        }
        let mut open = None;
        let mut q = queue.lock();
        let panel_width = ui.available_width();
        let visible: Vec<&Column> = COLUMNS.iter().filter(|c| self.columns.visible(c)).collect();
        // Current Render and its controls stay outside the item viewport.
        // Leave the footer its own space so the dock need not scroll the panel.
        ui.spacing_mut().item_spacing.y = 0.;
        let room = (ui.available_height() - chrome::FOOTER_H - 1.).max(0.);
        let items = egui::ScrollArea::both()
            .min_scrolled_height(0.)
            .max_height(room)
            .id_salt("queue_columns")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(panel_width);
                ui.spacing_mut().item_spacing.y = 0.0;
                let columns = &mut self.columns;
                chrome::header(ui, &visible, |resp, col| {
                    crate::common::context_menu(resp, &mut |ui| {
                        columns.header_menu(ui, COLUMNS, col)
                    });
                });
                if q.items.is_empty() {
                    ui.add_space(6.0);
                    ui.weak(tr(
                        "Add a composition with Composition > Add to Render Queue.",
                    ));
                    return ui.unique_id();
                }
                let mut command = None;
                let mut select = None;
                for (i, item) in q.items.iter_mut().enumerate() {
                    let comp = bae_motion::query::comp_info(cx.stage, &item.comp);
                    if let Some(comp) = &comp {
                        item.follow(comp);
                    }
                    let view = self.views.entry(item.id).or_default();
                    ui.push_id(item.id, |ui| {
                        item_ui(
                            ui,
                            i + 1,
                            item,
                            comp.as_ref(),
                            &visible,
                            library.as_deref(),
                            project.as_deref(),
                            view,
                            &self.disk,
                            &mut command,
                            &mut open,
                            &mut select,
                        );
                    });
                }
                if let Some((id, mods)) = select {
                    let order: Vec<u64> = q.items.iter().map(|i| i.id).collect();
                    self.pick(&order, |picks, selected| {
                        picks.click(selected, &order, &id, mods);
                    });
                }
                if let Some((id, action)) = command {
                    match action {
                        // On the queue itself: the global Duplicate is routed by
                        // focus and could duplicate the selected layers instead.
                        ItemAction::Duplicate | ItemAction::DuplicateWithName => {
                            q.duplicate(id, action == ItemAction::DuplicateWithName)
                        }
                        ItemAction::Remove => {
                            q.remove(id);
                        }
                        ItemAction::RenderAgain => q.requeue(id),
                        ItemAction::RevealOutput => {
                            if let Some(file) =
                                q.items.iter().find(|i| i.id == id).and_then(rendered_file)
                            {
                                bae_platform::reveal(file);
                            }
                        }
                        ItemAction::AddOutput | ItemAction::Reveal => cx.invoke_with(
                            action.action_id(),
                            serde_json::json!({ "queue_item": id }),
                        ),
                    }
                }
                ui.unique_id()
            });
        ui.ctx().accesskit_node_builder(items.inner, |node| {
            node.set_role(egui::accesskit::Role::ScrollView);
            node.set_scroll_x(items.state.offset.x.into());
            node.set_scroll_x_min(0.);
            node.set_scroll_x_max(
                (items.content_size.x - items.inner_rect.width())
                    .max(0.)
                    .into(),
            );
            node.set_scroll_y(items.state.offset.y.into());
            node.set_scroll_y_min(0.);
            node.set_scroll_y_max(
                (items.content_size.y - items.inner_rect.height())
                    .max(0.)
                    .into(),
            );
        });
        let live: std::collections::HashSet<u64> = q.items.iter().map(|i| i.id).collect();
        self.views.retain(|id, _| live.contains(id));
        if q.running {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // AE's batch footer, at the bottom of the panel.
        let rest = ui.available_height();
        if rest.is_finite() && rest > 30.0 {
            ui.add_space(rest - chrome::FOOTER_H - 1.0);
        }
        chrome::rule(ui);
        let started = current.as_ref().and_then(|c| c.1).map(crate::dates::moment);
        // (Nothing while nothing renders.)
        let ram = q.running.then(chrome::ram).flatten();
        chrome::footer(
            ui,
            if q.running { tr("Rendering") } else { "" },
            ram.as_deref(),
            started.as_deref(),
            current.as_ref().map(|c| c.2.2),
        );
        drop(q);
        // The item's settings links (the dialogs read the queue themselves).
        match open {
            Some((_, QueueLink::Logs(request))) => request.run(ui.ctx(), cx.resources),
            Some((id, QueueLink::RenderSettings)) => crate::dialogs::render_settings(cx, id),
            Some((id, QueueLink::Output(module))) => crate::dialogs::output_module(cx, id, module),
            Some((_, QueueLink::NameFile(editor))) => self.file_editor = Some(editor),
            Some((_, QueueLink::DefaultNaming(pattern))) => {
                if let Some(store) = store
                    && let Err(e) = store.save("", &Template::DefaultFilename(pattern))
                {
                    queue.lock().error = Some(e);
                }
            }
            Some((id, QueueLink::Make(module, template))) => {
                self.naming = Some((id, module, NameDialog::new(template)));
            }
            Some((id, QueueLink::File(module))) => cx.invoke_with(
                CHOOSE_OUTPUT,
                serde_json::json!({"item": id, "module":module}),
            ),
            None => {}
        }
    }
}

enum QueueLink {
    Logs(crate::dialogs::logs::LogRequest),
    RenderSettings,
    Output(usize),
    File(usize),
    Make(Option<usize>, Template),
    NameFile(filenames::Editor),
    DefaultNaming(String),
}

const CHOOSE_OUTPUT: &str = "motion.render_queue.choose_output";

/// Twirl state of a render item's rows.
#[derive(Debug, Default)]
struct ItemView {
    /// The item's twirl is closed (AE adds items open).
    collapsed: bool,
    /// The item is selected (a click; Shift or Cmd/Ctrl adds). Delete removes
    /// the selected items.
    selected: bool,
    /// The Render Settings row's twirl is open.
    settings: bool,
    /// Output modules whose twirl is open.
    modules: std::collections::HashSet<usize>,
    /// Where the longest template name of its rows ends, from the row's left.
    links_end: f32,
    /// Where its outputs will go.
    places: Vec<Place>,
}

/// What to say when all of a render is over, wherever the user looks, and what to do about it:
/// nothing once every item was stopped by hand.
fn over(items: &[&QueueItem]) -> Option<serde_json::Value> {
    let failed: Vec<_> = (items.iter())
        .filter_map(|item| match &item.status {
            ItemStatus::Failed(why) => Some((item, why)),
            _ => None,
        })
        .collect();
    if let [(item, why), rest @ ..] = failed.as_slice() {
        let place = item.written.first().map(|p| p.display().to_string());
        let mut text = tr("“{file}” was not exported: {why}")
            .replace("{file}", place.as_deref().unwrap_or(&item.comp_name))
            .replace("{why}", why);
        if !rest.is_empty() {
            text += &tr(" ({n} more failed)").replace("{n}", &rest.len().to_string());
        }
        return Some(serde_json::json!({ "text": text, "stays": true, "action": {
            "label": tr("Render Queue"),
            "id": bae_ui::action::ids::SHOW_PANEL,
            "params": { "panel": "render_queue" },
        }}));
    }
    let done = items.iter().filter_map(|item| match &item.status {
        ItemStatus::Done { first, .. } => Some(first),
        _ => None,
    });
    let done: Vec<_> = done.collect();
    let last = done.last()?;
    let text = match done.len() {
        1 => tr("Exported to “{file}”.").to_owned(),
        n => tr("{n} exports are done. The last one is “{file}”.").replace("{n}", &n.to_string()),
    };
    Some(serde_json::json!({
        "text": text.replace("{file}", &last.display().to_string()), "stays": true, "action": {
            "label": tr(reveal_label()),
            "id": bae_ui::action::ids::REVEAL_FILE,
            "params": { "path": last },
        },
    }))
}

/// The file a finished (or stopped) render wrote first.
fn rendered_file(item: &QueueItem) -> Option<&Path> {
    match &item.status {
        ItemStatus::Done { first, .. } => Some(first),
        ItemStatus::Stopped { first, .. } => first.as_deref(),
        _ => None,
    }
}

/// Left edge (from the row's left) of the + and − buttons, as in AE; the Log
/// and Output To titles come after them.
const STEP_BOXES: f32 = 336.0;

/// Width of the widest of `titles` (row titles are right-aligned to it).
fn title_width(ui: &egui::Ui, titles: &[&str]) -> f32 {
    let font = chrome::bold(ui.ctx(), bae_ui::theme::metrics::FONT_SIZE);
    let width = |title: &&str| {
        let text = (*title).to_owned();
        let galley = ui
            .painter()
            .layout_no_wrap(text, font.clone(), egui::Color32::WHITE);
        galley.size().x
    };
    titles.iter().map(width).fold(0.0, f32::max) + 2.0
}

/// A Render Settings / Output Module row with a rule under it.
fn sub_row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui, f32) -> R) -> R {
    let width = ui.available_width();
    let left = ui.cursor().left();
    let inner = ui
        .allocate_ui_with_layout(
            egui::vec2(width, chrome::ROW_H),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_size(egui::vec2(width, chrome::ROW_H));
                ui.spacing_mut().item_spacing.x = 4.0;
                add(ui, left)
            },
        )
        .inner;
    chrome::rule(ui);
    inner
}

/// A right-aligned row title ("Render Settings:").
fn row_title(ui: &mut egui::Ui, text: &str, width: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, chrome::ROW_H),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let font = chrome::bold(ui.ctx(), bae_ui::theme::metrics::FONT_SIZE);
            ui.label(egui::RichText::new(text).font(font))
        },
    );
}

/// Moves the row's cursor to `x` (at least `gap` after what is there).
fn skip_to(ui: &mut egui::Ui, x: f32, gap: f32) {
    let at = ui.cursor().left();
    ui.add_space((x - at).max(gap));
}

/// `path` after `title`, in as many lines as it needs; a click shows it in its folder.
fn whole_path(ui: &mut egui::Ui, title: &str, path: &Path) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(18.0);
        ui.label(egui::RichText::new(title).color(color::TEXT_DIM));
        let link = ui.link(path.display().to_string());
        bae_ui::a11y::value_source(&link, bae_ui::a11y::VERBATIM_VALUE);
        if link.on_hover_text(tr(reveal_label())).clicked() {
            bae_platform::reveal_nearest(path.to_owned());
        }
    });
}

/// A twirled-open row's details, dim and indented under the row title.
fn details(ui: &mut egui::Ui, indent: f32, text: &str) {
    sub_row(ui, |ui, _| {
        ui.add_space(indent);
        ui.add(egui::Label::new(egui::RichText::new(text).color(color::TEXT_DIM)).truncate());
    });
}

#[allow(clippy::too_many_arguments)]
fn item_ui(
    ui: &mut egui::Ui,
    number: usize,
    item: &mut QueueItem,
    comp: Option<&CompInfo>,
    columns: &[&Column],
    library: Option<&Library>,
    project: Option<&Path>,
    view: &mut ItemView,
    disk: &Disk,
    command: &mut Option<(u64, ItemAction)>,
    open: &mut Option<(u64, QueueLink)>,
    select: &mut Option<(u64, egui::Modifiers)>,
) {
    let rendering = matches!(item.status, ItemStatus::Rendering { .. });
    let editable = matches!(
        item.status,
        ItemStatus::Queued | ItemStatus::Failed(_) | ItemStatus::Stopped { .. }
    );
    // Screen-reader names carry the item ("Render Item 1 “Comp 1” · Output To"):
    // two items show the same controls, possibly for the same comp (#128).
    let item_ctx = tr("Render Item {n} “{comp}”")
        .replace("{n}", &number.to_string())
        .replace("{comp}", &item.comp_name);
    let name = |what: &str| bae_ui::a11y::context(&[&item_ctx, tr(what)]);
    // Row titles: right-aligned, the left ones after the twirl, the right ones
    // ending where the Log / Output To fields start.
    let title_w = title_width(ui, &[tr("Render Settings:"), tr("Output Module:")]);
    let right_w = title_width(ui, &[tr("Log:"), tr("Output To:")]);
    let indent = 18.0 + 14.0 + 4.0 + title_w + 4.0;
    // The second group stays where AE has it unless a template's name is longer.
    let second = STEP_BOXES.max(view.links_end + 16.0);
    let mut links_end: f32 = 0.0;

    // AE's columns on a gray row; a right click opens the item menu.
    let width = columns
        .iter()
        .map(|c| c.width)
        .sum::<f32>()
        .max(ui.available_width());
    let (row, row_resp) =
        ui.allocate_exact_size(egui::vec2(width, chrome::ROW_H), egui::Sense::click());
    let row_resp = row_resp.labeled(egui::WidgetType::Other, &item_ctx);
    if row_resp.clicked() || (row_resp.secondary_clicked() && !view.selected) {
        let mods = match row_resp.clicked() {
            true => ui.input(|i| i.modifiers),
            false => egui::Modifiers::NONE,
        };
        *select = Some((item.id, mods));
    }
    ui.painter().rect_filled(row, 0.0, chrome::ITEM_ROW);
    let mut x = row.left();
    for col in columns {
        let cell = egui::Rect::from_min_size(
            egui::pos2(x, row.top()),
            egui::vec2(col.width, chrome::ROW_H),
        );
        x += col.width;
        let mut cell_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(cell)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        cell_ui.set_clip_rect(cell.intersect(ui.clip_rect()));
        let ui = &mut cell_ui;
        let text = match col.title {
            "Render" => {
                let mut expanded = !view.collapsed;
                ui.add_space(1.0);
                if chrome::twirl(
                    ui,
                    &mut expanded,
                    &bae_ui::a11y::context(&[&item_ctx, tr("Expand")]),
                )
                .changed()
                {
                    view.collapsed = !expanded;
                }
                ui.add_space((col.width / 2.0 - 21.0).max(4.0));
                ui.add_enabled_ui(!rendering, |ui| {
                    let mut render = item.render;
                    if bae_ui::widgets::checkbox(ui, &mut render, "")
                        .labeled_toggle(egui::WidgetType::Checkbox, &name("Render"), render)
                        .changed()
                    {
                        item.render = render;
                    }
                });
                continue;
            }
            "Label" => {
                ui.add_space(3.0);
                let (r, resp) =
                    ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::click());
                bae_ui::icons::swatch(ui.painter(), r.center(), 12.0, chrome::SWATCH_BORDER);
                bae_ui::icons::swatch(
                    ui.painter(),
                    r.center(),
                    10.0,
                    bae_ui::theme::label_color(item.label),
                );
                bae_ui::native_menu::show_popup(egui::Popup::menu(&resp), &mut |ui| {
                    for i in 0..bae_ui::theme::LABELS.len() {
                        if bae_ui::widgets::label_choice(
                            ui,
                            i,
                            Some(item.label),
                            &bae_ui::theme::label_name(i),
                        )
                        .clicked()
                        {
                            item.label = i;
                            ui.close();
                        }
                    }
                });
                continue;
            }
            "#" => number.to_string(),
            "Comp Name" => item.comp_name.clone(),
            "Status" => match &item.status {
                ItemStatus::Queued if item.outputs.iter().any(|o| o.output.trim().is_empty()) => {
                    tr("Needs Output").to_owned()
                }
                ItemStatus::Queued => {
                    tr(if item.render { "Queued" } else { "Unqueued" }).to_owned()
                }
                ItemStatus::Rendering { done, total } => {
                    format!("{} {done}/{total}", tr("Rendering"))
                }
                ItemStatus::Done { warnings, .. } if !warnings.is_empty() => {
                    tr("Done (with Warnings)").to_owned()
                }
                ItemStatus::Done { .. } => tr("Done").to_owned(),
                ItemStatus::Failed(_) => tr("Failed").to_owned(),
                ItemStatus::Stopped { done, total, .. } => tr("Stopped ({done}/{total} frames)")
                    .replace("{done}", &done.to_string())
                    .replace("{total}", &total.to_string()),
            },
            "Started" => item
                .started
                .map(crate::dates::moment)
                .unwrap_or_else(|| "-".to_owned()),
            "Render Time" => {
                let secs = match item.status {
                    ItemStatus::Done { seconds, .. } => Some(seconds),
                    ItemStatus::Rendering { .. } => item
                        .started
                        .and_then(|t| t.elapsed().ok())
                        .map(|t| t.as_secs_f64()),
                    _ => None,
                };
                secs.map_or_else(|| "-".to_owned(), |s| format!("{s:.1} s"))
            }
            "Estimated Time" => match item.status {
                ItemStatus::Rendering { done, total } if done > 0 => item
                    .started
                    .and_then(|t| t.elapsed().ok())
                    .map(|t| {
                        format!(
                            "{:.1} s",
                            t.as_secs_f64() * (total - done) as f64 / done as f64
                        )
                    })
                    .unwrap_or_default(),
                _ => String::new(),
            },
            "Comment" => {
                ui.add_space(4.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut item.comment)
                        .frame(egui::Frame::NONE)
                        .desired_width(col.width - 8.0),
                );
                bae_ui::dialog::select_on_entry(&r, &item.comment);
                continue;
            }
            "Notify" => {
                ui.add_space((col.width / 2.0 - 6.0).max(4.0));
                bae_ui::widgets::checkbox(ui, &mut item.notify, "");
                continue;
            }
            "Comp Size" => comp
                .map(|c| format!("{} × {}", c.width, c.height))
                .unwrap_or_default(),
            "Frames" => item.frame_count().to_string(),
            "Duration" => bae_ui::widgets::timecode(item.end - item.start + 1, item.rate.as_f64()),
            _ => unreachable!(),
        };
        // AE marks a selected item by its name.
        if view.selected && col.title == "Comp Name" {
            let field = cell.with_max_x(cell.right() - 1.0);
            ui.painter().rect_filled(field, 0.0, color::NAME_FIELD);
            ui.add_space(5.0);
            let font = chrome::bold(ui.ctx(), bae_ui::theme::metrics::FONT_SIZE);
            let text = egui::RichText::new(text).font(font);
            ui.add(egui::Label::new(text.color(color::NAME_TEXT)).truncate());
            continue;
        }
        ui.add_space(5.0);
        ui.add(egui::Label::new(text).truncate());
    }
    chrome::rule(ui);
    let has_comp = comp.is_some();
    let file = rendered_file(item).is_some();
    let rendered = !matches!(item.status, ItemStatus::Queued);
    crate::common::context_menu(&row_resp, &mut |ui| {
        if let Some(action) = ItemAction::menu(ui, rendered, |action| match action {
            ItemAction::Reveal => has_comp,
            ItemAction::RevealOutput => file,
            _ => !rendering,
        }) {
            *command = Some((item.id, action));
        }
    });
    if let ItemStatus::Failed(message) = &item.status {
        ui.colored_label(ui.visuals().error_fg_color, message);
        if let Some(request) = crate::dialogs::logs::buttons(ui, message, item.log_file.as_deref())
        {
            *open = Some((item.id, QueueLink::Logs(request)));
        }
        if let Some(path) = item.written.first() {
            whole_path(ui, tr("Not written:"), path);
        }
    }
    // AE has the name alone, and greys it: where it is, is what people ask.
    if let Some(path) = rendered_file(item) {
        whole_path(ui, tr("Saved to:"), path);
        for path in item.written.iter().skip(1) {
            whole_path(ui, tr("Saved to:"), path);
        }
    }
    if let ItemStatus::Done { warnings, .. } = &item.status {
        for w in warnings {
            ui.colored_label(ui.visuals().warn_fg_color, w);
        }
    }
    if view.collapsed {
        return;
    }

    // Render Settings: template arrow, link; Log.
    ui.add_enabled_ui(editable, |ui| {
        sub_row(ui, |ui, left| {
            ui.add_space(18.0);
            chrome::twirl(
                ui,
                &mut view.settings,
                &bae_ui::a11y::context(&[&item_ctx, tr("Render Settings"), tr("Expand")]),
            );
            row_title(ui, tr("Render Settings:"), title_w);
            let render = comp.map(|_| templates::Render::capture(item));
            let mut rs: Vec<_> = RS_TEMPLATES
                .iter()
                .map(|(label, resolution, ..)| (tr(label), resolution.is_some() && comp.is_some()))
                .collect();
            if let Some(lib) = library {
                rs.extend(lib.render.keys().map(|n| (n.as_str(), comp.is_some())));
            }
            let selected = render
                .as_ref()
                .and_then(|r| templates::render_name(item, r, library));
            let render_label = selected.unwrap_or_else(|| tr("Custom")).to_owned();
            let id = egui::Id::new(("rq-rs-templates", item.id));
            match template_menu(
                ui,
                id,
                &name("Render Settings Templates"),
                rs,
                selected,
                library.is_some() && render.is_some(),
            ) {
                Some(TemplatePick::Name(n)) => {
                    if let Some(comp) = comp {
                        templates::apply_render(item, comp, library, &n);
                    }
                }
                Some(TemplatePick::Custom) => *open = Some((item.id, QueueLink::RenderSettings)),
                Some(TemplatePick::Save) => {
                    if let Some(s) = render {
                        *open = Some((item.id, QueueLink::Make(None, Template::Render(s))));
                    }
                }
                None => {}
            }
            let link = bae_ui::widgets::link(ui, &render_label)
                .labeled(egui::WidgetType::Link, &name("Render Settings"));
            links_end = links_end.max(link.rect.right() - left);
            if link.clicked() {
                *open = Some((item.id, QueueLink::RenderSettings));
            }
            skip_to(ui, left + second + 36.0, 12.0);
            row_title(ui, tr("Log:"), right_w);
            let label = tr(LogMode::ALL.iter().find(|(m, _)| *m == item.log).unwrap().1);
            chrome::field_menu(ui, 114.0, label, &name("Log"), |ui| {
                for (mode, title) in LogMode::ALL {
                    if ui.radio_value(&mut item.log, mode, tr(title)).clicked() {
                        ui.close();
                    }
                }
            });
        });
    });
    if view.settings {
        details(
            ui,
            indent,
            &format!("{} {} – {}", tr("Time Span:"), item.start, item.end),
        );
        let layers = item.layers;
        let of = |set: SwitchUse| label_of(&SWITCH_USES, &set);
        for (title, set) in [
            ("Quality:", label_of(&QUALITIES, &layers.quality)),
            ("Effects:", label_of(&EFFECT_USES, &layers.effects)),
            ("Solo Switches:", label_of(&LAYER_USES, &layers.solo)),
            ("Guide Layers:", label_of(&LAYER_USES, &layers.guides)),
            ("Motion Blur:", of(item.motion_blur)),
            ("Frame Blending:", of(item.frame_blending)),
        ] {
            details(ui, indent, &format!("{} {}", tr(title), tr(set)));
        }
        if let Some(rate) = item.frame_rate {
            let rate = crate::dialogs::fields::trimmed(rate.as_f64(), 2);
            details(ui, indent, &format!("{} {rate}", tr("Frame Rate:")));
        }
    }
    if let Some(path) = &item.log_file {
        let link = ui.link(path.display().to_string());
        bae_ui::a11y::value_source(&link, bae_ui::a11y::VERBATIM_VALUE);
        if link.clicked() {
            bae_platform::reveal(path);
        }
    }

    // Output Modules: template arrow, link; + −, Output To.
    let id = item.id;
    let multiple = item.outputs.len() > 1;
    let count = item.outputs.len();
    let comp_name = item.comp_name.clone();
    let mut remove_output = None;
    let state = std::mem::discriminant(&item.status);
    view.places.resize_with(item.outputs.len(), Place::default);
    for (index, module) in item.outputs.iter_mut().enumerate() {
        // What was rendered is where it was written; the others are where they will be.
        let place = match editable {
            true => {
                let place = &mut view.places[index];
                place.follow(module, &comp_name, state, disk, ui.ctx());
                place.path.clone()
            }
            false => item.written.get(index).cloned(),
        };
        let place = place.as_deref();
        ui.push_id(("output_module", index), |ui| {
            let module_name =
                multiple.then(|| tr("Output Module {n}").replace("{n}", &(index + 1).to_string()));
            let name = |what: &str| match &module_name {
                Some(module) => bae_ui::a11y::context(&[&item_ctx, module, tr(what)]),
                None => name(what),
            };
            let mut twirled = view.modules.contains(&index);
            let follows = extension_follows_format(&module.output, module.format);
            ui.add_enabled_ui(editable, |ui| {
                sub_row(ui, |ui, left| {
                    ui.add_space(18.0);
                    if chrome::twirl(
                        ui,
                        &mut twirled,
                        &bae_ui::a11y::context(&[&name("Output Module"), tr("Expand")]),
                    )
                    .changed()
                    {
                        if twirled {
                            view.modules.insert(index);
                        } else {
                            view.modules.remove(&index);
                        }
                    }
                    row_title(ui, tr("Output Module:"), title_w);
                    let mut om: Vec<_> = OM_TEMPLATES
                        .iter()
                        .map(|(n, t)| (tr(n), t.is_some_and(|(f, ..)| ui_format_available(f))))
                        .collect();
                    if let Some(lib) = library {
                        om.extend(lib.outputs.iter().map(|(name, p)| {
                            (
                                name.as_str(),
                                p.settings().is_some_and(|(f, ..)| ui_format_available(f)),
                            )
                        }));
                    }
                    let entries = bae_ui::data::installed();
                    om.extend(entries.iter().filter_map(|e| {
                        let p = e.payload.downcast_ref::<templates::Output>()?;
                        Some((
                            e.name.as_str(),
                            p.settings().is_some_and(|(f, ..)| ui_format_available(f)),
                        ))
                    }));
                    let selected = templates::output_name(module, library);
                    let format = tr(format_label(module.format));
                    let output_label = match selected {
                        Some(name) if module.format == ExportFormat::Png => {
                            format!("{name} ({format})")
                        }
                        _ => selected.unwrap_or(format).to_owned(),
                    };
                    let popup_id = egui::Id::new(("rq-om-templates", id, index));
                    match template_menu(
                        ui,
                        popup_id,
                        &name("Output Module Templates"),
                        om,
                        selected,
                        library.is_some(),
                    ) {
                        Some(TemplatePick::Custom) => *open = Some((id, QueueLink::Output(index))),
                        Some(TemplatePick::Save) => {
                            *open = Some((
                                id,
                                QueueLink::Make(
                                    Some(index),
                                    Template::Output(templates::Output::capture(module)),
                                ),
                            ))
                        }
                        Some(TemplatePick::Name(name)) => {
                            templates::apply_output(module, library, &name);
                        }
                        None => {}
                    }
                    let header = bae_ui::widgets::link(ui, &output_label)
                        .labeled(egui::WidgetType::Link, &name("Output Module"));
                    if header.clicked() {
                        *open = Some((id, QueueLink::Output(index)));
                    }
                    // AE's Output Module header menu: Reveal (once the file
                    // exists) and Add Output Module.
                    crate::common::context_menu(&header, &mut |ui| {
                        let file = Path::new(&module.output);
                        if ui
                            .add_enabled(file.exists(), egui::Button::new(tr(reveal_label())))
                            .clicked()
                        {
                            bae_platform::reveal(file);
                            ui.close();
                        }
                        if ui.button(tr("Add Output Module")).clicked() {
                            *command = Some((id, ItemAction::AddOutput));
                            ui.close();
                        }
                    });
                    // AE: + after the last module adds one, − removes this one.
                    links_end = links_end.max(header.rect.right() - left);
                    skip_to(ui, left + second, 12.0);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if chrome::step_box(ui, true, index + 1 == count)
                        .labeled(egui::WidgetType::Button, &name("Add Output Module"))
                        .clicked()
                    {
                        *command = Some((id, ItemAction::AddOutput));
                    }
                    if chrome::step_box(ui, false, multiple)
                        .labeled(egui::WidgetType::Button, &name("Remove Output Module"))
                        .on_hover_text(tr("Remove Output Module"))
                        .clicked()
                    {
                        remove_output = Some(index);
                    }
                    ui.spacing_mut().item_spacing.x = 4.0;
                    skip_to(ui, left + second + 36.0, 4.0);
                    row_title(ui, tr("Output To:"), right_w);
                    if let Some(comp) = comp {
                        let button =
                            chrome::chevron_box(ui, &name("File Name and Location Templates"));
                        filenames::menu(
                            &button,
                            id,
                            index,
                            module,
                            &filenames::Context {
                                comp,
                                start: item.start,
                                end: item.end,
                                project,
                            },
                            library,
                            open,
                        );
                    }
                    let target_of = Path::new(&module.output);
                    let target = target_of
                        .file_name()
                        .map(|p| p.to_string_lossy())
                        .unwrap_or_default();
                    let file_link = if target.is_empty() {
                        // AE: "Not yet specified" in italics.
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr("Not yet specified"))
                                    .italics()
                                    .color(color::ACCENT),
                            )
                            .sense(egui::Sense::click()),
                        )
                    } else {
                        bae_ui::widgets::link(ui, target.as_ref())
                    }
                    .labeled_value(
                        egui::WidgetType::Link,
                        &name("Output To"),
                        &module.output,
                    );
                    // The path is the user's, not UI text to translate.
                    bae_ui::a11y::value_source(&file_link, bae_ui::a11y::FILE_NAME_VALUE);
                    if let Some(path) = place {
                        // (Its text is made while the pointer is on it.)
                        file_link.clone().on_hover_ui(|ui| {
                            ui.label(path.display().to_string());
                        });
                    }
                    if file_link.clicked() {
                        *open = Some((id, QueueLink::File(index)));
                    }
                });
            });
            if twirled {
                let mut text = format!(
                    "{} {}  ·  {} {}",
                    tr("Format:"),
                    tr(format_label(module.format)),
                    tr("Channels:"),
                    channels_label(module.channels)
                );
                if has_bit_rate(module.format) {
                    text += &format!(
                        "  ·  {} {} Mbps",
                        tr("Target Bitrate:"),
                        module.bit_rate_mbps
                    );
                    if module.holds_bit_rate() {
                        text += ", CBR";
                    }
                }
                details(ui, indent, &text);
            }
            if editable && let Some(path) = view.places[index].other_than(&module.output) {
                let text = tr("The file will be “{file}”.");
                details(
                    ui,
                    indent,
                    &text.replace("{file}", &path.display().to_string()),
                );
            }
            // AE: the format decides the extension.
            if let Some(extension) = follows {
                details(
                    ui,
                    indent,
                    &tr("The file will be saved as .{ext} to match the format.")
                        .replace("{ext}", extension),
                );
            }
        });
    }
    if view.links_end != links_end {
        view.links_end = links_end;
        ui.ctx().request_repaint();
    }
    if let Some(i) = remove_output {
        item.outputs.remove(i);
    }
}

/// The format's name in AE's output module (translated with `tr`).
pub(crate) fn format_label(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Installed(key) => key.writer().name(),
        ExportFormat::Png => "PNG Sequence",
        ExportFormat::Tiff => "TIFF Sequence",
        ExportFormat::Jpeg => "JPEG Sequence",
        ExportFormat::Targa => "Targa Sequence",
        ExportFormat::Dpx => "DPX/Cineon Sequence",
        ExportFormat::Cineon => "Cineon Sequence",
        ExportFormat::Psd => "Photoshop Sequence",
        ExportFormat::Avi => "AVI",
        ExportFormat::Aiff => "AIFF",
        ExportFormat::Mp3 => "MP3",
        ExportFormat::M4a => "AAC (M4A)",
        ExportFormat::Wav => "Waveform Audio (WAV)",
        ExportFormat::Exr => "OpenEXR Sequence",
        ExportFormat::H264 => "H.264",
        ExportFormat::Hevc => "HEVC",
        ExportFormat::QuickTimeH264 => "QuickTime (H.264)",
        ExportFormat::QuickTimeHevc => "QuickTime (HEVC)",
        ExportFormat::ProResProxy => "QuickTime (Apple ProRes 422 Proxy)",
        ExportFormat::ProResLt => "QuickTime (Apple ProRes 422 LT)",
        ExportFormat::ProRes422 => "QuickTime (Apple ProRes 422)",
        ExportFormat::ProRes => "QuickTime (Apple ProRes 422 HQ)",
        ExportFormat::ProRes4444 => "QuickTime (Apple ProRes 4444)",
        ExportFormat::ProRes4444Xq => "QuickTime (Apple ProRes 4444 XQ)",
        ExportFormat::QuickTimeAnimation => "QuickTime (Animation)",
        ExportFormat::Gif => "Animated GIF",
    }
}

/// AE's names for the channels (the same in its Chinese UI).
pub(crate) fn channels_label(channels: Channels) -> &'static str {
    match channels {
        Channels::Rgb => "RGB",
        Channels::Alpha => "Alpha",
        Channels::RgbAlpha => "RGB + Alpha",
    }
}

/// Chinese strings of this module (keys are the English text, see
/// `bae_ui::i18n`).
pub(crate) const ZH: &[(&str, &str)] = &[
    bae_render::export::BitRateLimit::WARNING,
    (
        BARS_MISSING,
        "“{file}”的文件丢失，渲染成了彩条（图层 {layers}，第 {frames} 帧）",
    ),
    (
        BARS_UNREADABLE,
        "“{file}”读不出来，渲染成了彩条（图层 {layers}，第 {frames} 帧）：{why}",
    ),
    (
        UNVERIFIED_MOVIE,
        "无法确认影片的文件头是否有效。文件已保留在“{file}”。",
    ),
    (
        REJECTED_BIT_RATE,
        "编码器不接受这个码率。请降低码率或换一个编码器。",
    ),
    (
        NO_CONSTANT_BIT_RATE,
        "这台电脑的编码器没有固定码率，已按 VBR 导出",
    ),
    (
        FONT_MISSING,
        "这台电脑没有字体“{font}”，用别的字体画的（图层 {layers}）",
    ),
    (
        TEXT_UNDRAWN,
        "“{characters}”画不出来：字体“{font}”里没有它的轮廓（图层 {layer}）",
    ),
    ("Duplicate (Render Item)", "复制"),
    ("Duplicate With File Name", "与文件名一起复制"),
    ("Remove Output Module", "移除输出模块"),
    ("Plus Settings", "增加设置"),
    ("Plus Per Frame Info", "增加每帧信息"),
    ("Not yet specified", "未指定"),
    ("Output Movie To", "将影片输出到"),
    (
        "Enter a single valid folder name.",
        "请输入一个有效的文件夹名。",
    ),
    (
        "Output modules must use different files.",
        "每个输出模块需要使用不同的文件。",
    ),
    (
        "Output color space “{name}” is unavailable. Choose another space.",
        "输出色彩空间“{name}”不可用，请重新选择。",
    ),
    ("Video Codec", "视频编解码器"),
    ("Save Frame As File", "帧另存为文件"),
    // AE 26's Render Queue (渲染队列) terms.
    ("Needs Output", "需要输出"),
    ("Current Render", "当前渲染"),
    ("(-- of --)", "(--/--)"),
    ("({done} of {total})", "({done}/{total})"),
    ("Message:", "消息:"),
    ("Elapsed:", "已用时间:"),
    ("Remaining:", "剩余时间:"),
    ("{used}% used of {total} GB", "已使用 {total} GB 的 {used}%"),
    ("Renders Started:", "渲染已开始:"),
    ("Total Time Elapsed:", "已用总时间:"),
    ("Output To:", "输出到:"),
    ("Target Bitrate:", "目标比特率:"),
    ("Unqueued", "未加入队列"),
    ("Comp Name", "合成名称"),
    ("Estimated Time", "估计时间"),
    ("Started", "已启动"),
    ("Notify", "通知"),
    ("Status", "状态"),
    ("Render Time:", "渲染时间:"),
    ("Render Settings", "渲染设置"),
    ("Log", "日志"),
    ("Output Module", "输出模块"),
    ("Output Module {n}", "输出模块 {n}"),
    ("Output Module:", "输出模块:"),
    ("Render Settings:", "渲染设置:"),
    ("Best Settings", "最佳设置"),
    ("DV Settings", "DV 设置"),
    ("Draft Settings", "草图设置"),
    ("Multi-Machine Settings", "多机设置"),
    ("Render Settings Templates", "渲染设置模板"),
    ("Output Module Templates", "输出模块模板"),
    ("Make Template...", "创建模板..."),
    ("File Name and Location Templates", "文件名称和位置模板"),
    ("Comp and Output Module Name", "合成和输出模块名称"),
    ("Project and Comp Name", "项目和合成名称"),
    ("Comp Name and Dimensions", "合成名称和尺寸"),
    ("Comp and Frame Range", "合成和帧范围"),
    ("Comp Name and Date/Time", "合成名称和日期/时间"),
    ("Comp Folder and Name", "合成文件夹和名称"),
    ("Comp Name and Aspect Ratio", "合成名称和长宽比"),
    ("Render Next to Project File", "项目文件旁边的渲染"),
    ("Add Property...", "添加属性..."),
    ("Template:", "模板:"),
    ("Please wait.", "请稍候。"),
    ("AIFF 48kHz", "AIFF 48kHz"),
    ("Alpha Only", "仅 Alpha"),
    (
        "H.264 - Match Render Settings - 15 Mbps",
        "H.264 - 匹配渲染设置 - 15 Mbps",
    ),
    (
        "H.264 - Match Render Settings - 40 Mbps",
        "H.264 - 匹配渲染设置 - 40 Mbps",
    ),
    (
        "H.264 - Match Render Settings - 5 Mbps",
        "H.264 - 匹配渲染设置 - 5 Mbps",
    ),
    ("High Quality", "高品质"),
    ("High Quality with Alpha", "具有 Alpha 的高品质"),
    ("Lossless", "无损"),
    ("Lossless with Alpha", "使用 Alpha 无损耗"),
    ("Multi-Machine Sequence", "多机序列"),
    ("Photoshop", "Photoshop"),
    ("TIFF Sequence with Alpha", "带有 Alpha 的 TIFF 序列"),
    ("Log:", "日志:"),
    ("Errors Only", "仅错误"),
    // Render Queue (AE 简体中文界面用词)
    ("Window", "窗口"),
    ("Render Queue", "渲染队列"),
    ("Add to Render Queue", "添加到渲染队列"),
    ("Add Output Module", "添加输出模块"),
    ("Render", "渲染"),
    ("Rendering", "正在渲染"),
    ("Queued", "已加入队列"),
    ("Done", "完成"),
    ("Done (with Warnings)", "完成（有警告）"),
    (
        WITHOUT_OWN_BLUR,
        "效果“{effect}”没有画它自己的运动模糊（第 {frames} 帧）：插件画那层模糊时出错停了。图层移动的模糊照旧",
    ),
    (
        "Effect “{effect}” used {used} of the {asked} pictures its settings ask for (frames {frames}): GPU memory has no room for more",
        "效果“{effect}”需要 {asked} 幅画面，显存放不下，只用了 {used} 幅（第 {frames} 帧）",
    ),
    (
        COARSER,
        "图层“{layer}”要的图太大，显卡放不下，第 {frames} 帧里它没有那么清楚",
    ),
    (
        LAYER_TOO_LARGE,
        "渲染停在了第 {frame} 帧：图层“{layer}”要一张 {size} 的图，这块显卡一边最多 {limit}。请把这个图层或它的效果改小，或者用低一档的分辨率渲染。",
    ),
    (
        STYLES_LACK,
        "没有显卡：图层“{layer}”的部分样式画不出来，第 {frames} 帧里没有",
    ),
    (
        "Layer “{layer}” has too many shapes to be drawn. It is missing in frames {frames}",
        "图层“{layer}”的图形太多，画不出来，第 {frames} 帧里没有它",
    ),
    (
        "Effect “{effect}” took {memory} of memory and was stopped before the computer ran out. Frames {frames} were rendered without it: try smaller settings",
        "效果“{effect}”占了 {memory} 内存，为了不拖垮电脑已被结束。第 {frames} 帧没有这个效果，请把参数改小再试",
    ),
    ("Failed", "失败"),
    ("Saved to:", "已保存到:"),
    ("Not written:", "没有写出:"),
    ("The file will be “{file}”.", "文件会写到“{file}”。"),
    (
        "“{file}” was not exported: {why}",
        "“{file}”没有导出：{why}",
    ),
    (" ({n} more failed)", "（另外还有 {n} 个失败）"),
    ("Exported to “{file}”.", "已导出到“{file}”。"),
    (
        "{n} exports are done. The last one is “{file}”.",
        "{n} 个都导出好了，最后一个是“{file}”。",
    ),
    (
        "Stopped ({done}/{total} frames)",
        "已停止（{done}/{total} 帧）",
    ),
    ("Stop", "停止"),
    ("Render Again", "重新渲染"),
    ("Format", "格式"),
    ("Output To", "输出到"),
    // Output module (AE 26 输出模块设置)
    ("PNG Sequence", "PNG 序列"),
    ("QuickTime (Animation)", "QuickTime (动画)"),
    ("TIFF Sequence", "TIFF 序列"),
    ("OpenEXR Sequence", "OpenEXR 序列"),
    ("Channels", "通道"),
    ("Target Bitrate", "目标比特率"),
    (
        "This format has no alpha channel.",
        "此格式没有 Alpha 通道。",
    ),
    (
        "H.264 4:2:2 10-bit requires the optional decoder component on Windows. Download it or convert to ProRes or H.264 4:2:0.",
        "Windows 系统解码器不支持 H.264 4:2:2 10 位。请下载解码组件，或转成 ProRes 或 H.264 4:2:0。",
    ),
    (
        "This H.265 (HEVC) video needs a decoder that this computer does not have.",
        "这台电脑没有 H.265（HEVC）的解码器。",
    ),
    #[cfg(target_os = "linux")]
    (
        "Exporting H.264 and HEVC needs FFmpeg, which is not installed. Install it and render again. Ubuntu, Debian: sudo apt install ffmpeg. Fedora: sudo dnf install ffmpeg. Arch: sudo pacman -S ffmpeg.",
        "导出 H.264 和 HEVC 要用到 FFmpeg，这台电脑还没装。装好后再渲染。Ubuntu、Debian：sudo apt install ffmpeg；Fedora：sudo dnf install ffmpeg；Arch：sudo pacman -S ffmpeg。",
    ),
    #[cfg(target_os = "linux")]
    (
        "The installed FFmpeg cannot write this format. Install a complete FFmpeg (on Fedora the one of RPM Fusion) and render again, or choose another format.",
        "装着的 FFmpeg 写不了这种格式。请换成完整的 FFmpeg（Fedora 用 RPM Fusion 里的）再渲染，或者改用别的格式。",
    ),
    #[cfg(target_os = "linux")]
    (
        "HEVC movies written on Linux have no alpha channel. Choose ProRes 4444, or no alpha channel.",
        "在 Linux 上导出的 HEVC 不带 Alpha 通道。请选 ProRes 4444，或者不要 Alpha 通道。",
    ),
    (
        "The system H.264 encoder is unavailable.",
        "系统 H.264 编码器不可用。",
    ),
    ("Frames", "帧"),
    ("Show in Finder", "在访达中显示"),
    ("Show in Explorer", "在资源管理器中显示"),
    ("Show in Folder", "在文件夹中显示"),
    ("Rendering needs a GPU.", "渲染需要 GPU。"),
    (
        "Choose where to render: Output To is empty.",
        "请选择渲染输出位置：“输出到”为空。",
    ),
    (
        "The frames are outside the composition (0–{last}).",
        "帧范围超出了合成（0–{last}）。",
    ),
    ("The composition no longer exists.", "合成已不存在。"),
    (
        "There is not enough graphics memory for frame {frame}, so the render stopped there. Close other programs that use the graphics card, render at a lower resolution, or turn off Enable Multi-Frame Rendering in Preferences > Memory & CPU, then render again.",
        "第 {frame} 帧显存不够，渲染停在了那里。关掉其他占用显卡的程序，或者降低渲染的分辨率，或者在“首选项 > 内存和 CPU”里关掉“启用多帧渲染”，再渲染一次。",
    ),
    (
        "The GPU stopped drawing, so the frames would come out black. Save the project and restart BAE, then render again.",
        "GPU 已停止绘制，渲染出来的帧会是全黑的。请保存项目、重新启动 BAE 后再渲染。",
    ),
    (
        "The render stopped at frame {frame}: the footage “{file}” could not be read ({reason}). Check the file, or import it again, then render again.",
        "渲染停在了第 {frame} 帧：素材“{file}”读不出来（{reason}）。请检查这个文件，或者重新导入，然后再渲染。",
    ),
    // A render that failed (#302): writing the output, preparing the project.
    (
        "There is not enough disk space to write “{file}”. Free up some space or choose another output folder.",
        "磁盘空间不足，无法写入“{file}”。请清出一些空间，或者换一个输出文件夹。",
    ),
    (
        "You don't have permission to replace “{file}”. Choose another file name, or make the file writable.",
        "没有权限替换“{file}”。请换一个文件名，或者把这个文件改成可写。",
    ),
    (
        "You don't have permission to write to “{folder}”. Choose another output folder.",
        "没有权限写入“{folder}”。请换一个输出文件夹。",
    ),
    (
        "The folder “{folder}” does not exist. Choose another output folder.",
        "文件夹“{folder}”不存在。请换一个输出文件夹。",
    ),
    (
        "The file “{file}” cannot be overwritten because it is used in this render. Choose another file name.",
        "由于文件“{file}”将用于渲染，因此无法被覆盖。请换一个文件名。",
    ),
    (
        "The system's video encoder stopped answering. What was rendered is in “{file}”, but the end of the movie is missing. Restart BAE before you render again.",
        "系统的视频编码器没有反应了。已经渲染的部分在“{file}”里，但影片缺少结尾。请先重启 BAE，再重新渲染。",
    ),
    (
        "{codec} could not be encoded at {size}. Choose HEVC or ProRes, or a smaller size in the output module.",
        "无法用 {codec} 编码 {size} 的画面。请改用 HEVC 或 ProRes，或者在输出模块里把尺寸改小。",
    ),
    (
        "{codec} could not be encoded at {size}. Choose ProRes, or a smaller size in the output module.",
        "无法用 {codec} 编码 {size} 的画面。请改用 ProRes，或者在输出模块里把尺寸改小。",
    ),
    (
        "Another item of this render just wrote “{file}”. Choose another file name.",
        "这次渲染里的另一项刚写过“{file}”。请换一个文件名。",
    ),
    (
        "The file “{file}” already exists. Turn off Skip existing files, or choose another file name.",
        "文件“{file}”已存在。请关掉“跳过现有文件”，或者换一个文件名。",
    ),
    (
        "“{file}” is in use by another program. Close it there, then render again.",
        "“{file}”正被别的程序占用。请在那个程序里关掉它，再重新渲染。",
    ),
    (
        "The path “{file}” is too long. Choose a shorter output folder or file name.",
        "路径“{file}”太长。请换一个短一些的输出文件夹或文件名。",
    ),
    (
        "“{file}” could not be written. The render log has the details.",
        "无法写入“{file}”。详情见渲染日志。",
    ),
    (
        "The project could not be prepared for rendering.",
        "无法准备要渲染的项目。",
    ),
    (
        "The file will be saved as .{ext} to match the format.",
        "文件会按格式保存为 .{ext}。",
    ),
    (
        "Add a composition with Composition > Add to Render Queue.",
        "用“合成 > 添加到渲染队列”添加合成。",
    ),
];

/// Registers this module's Chinese strings and panel (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    #[cfg(windows)]
    probe_movie_formats();
    bae_ui::i18n::register_table!(ZH);
    templates::register(app);
    crate::register_panel(
        app,
        "render_queue",
        bae_ui::PanelKind::new("Render Queue", |spawn| {
            Box::new(RenderQueuePanel {
                columns: spawn
                    .state
                    .and_then(|s| serde_json::from_value(s.clone()).ok())
                    .unwrap_or_default(),
                ..Default::default()
            })
        }),
    );
}

#[cfg(test)]
mod motion_blur_test;

#[cfg(test)]
mod tests {
    use bae_model::{Project, TimeRange, Value};

    use super::*;

    /// Composition ▸ Add Output Module: one module more on each render item
    /// selected in the panel, none on the others.
    #[test]
    fn add_output_module_on_the_selected_items() {
        let mut q = RenderQueue::default();
        let dir = Path::new("/tmp");
        let a = q.add(&comp_info("/comps/a", "A"), dir);
        let b = q.add(&comp_info("/comps/b", "B"), dir);
        q.selected = vec![b];
        q.add_output_to_selected();
        let outputs =
            |q: &RenderQueue, id| q.items.iter().find(|i| i.id == id).unwrap().outputs.len();
        assert_eq!((outputs(&q, a), outputs(&q, b)), (1, 2));
    }

    /// A layer that could not be drawn is named as the Timeline names it, with its frames; an
    /// effect that failed as before.
    #[test]
    fn a_layer_with_too_many_shapes_is_named() {
        let project = Project::new();
        let missing = |effect: &str, message: &str| bae_render::FailedEffect {
            effect: effect.into(),
            message: message.into(),
            frames: vec![0, 1, 2, 7],
        };
        let layer = missing("/comps/main/layers/Map", bae_render::TOO_MANY_SHAPES);
        assert_eq!(
            failed_effect(&project.stage, &layer),
            tr("Layer “{layer}” has too many shapes to be drawn. It is missing in frames {frames}")
                .replace("{layer}", "Map")
                .replace("{frames}", "0–2, 7")
        );
        let coarser = missing("/comps/main/layers/Map", bae_render::DRAWN_COARSER);
        let said = tr(COARSER)
            .replace("{layer}", "Map")
            .replace("{frames}", "0–2, 7");
        assert_eq!(failed_effect(&project.stage, &coarser), said);
        let effect = missing("Swarm", "SMART_RENDER failed (515)");
        assert_eq!(failed_effect(&project.stage, &effect), effect.warning());
    }

    fn comp_info(path: &str, name: &str) -> CompInfo {
        CompInfo {
            path: PrimPath::new(path).unwrap(),
            name: name.into(),
            width: 40,
            height: 24,
            pixel_aspect: 1.0,
            frame_rate: FrameRate::FPS_30,
            duration: Time::ONE_SECOND,
            // Frames 3–8: the work area's end is exclusive.
            work_area: TimeRange::new(
                FrameRate::FPS_30.frame_to_time(3),
                FrameRate::FPS_30.frame_to_time(9),
            ),
            bg_color: [0.0, 0.0, 0.0, 1.0],
            display_start: Time::ZERO,
        }
    }

    #[test]
    fn output_to_edits_one_subfolder_without_changing_the_filename() {
        use bae_ui::files::{FilePicker, OpenRequest, SaveRequest, SharedFilePicker};

        struct Pick {
            checked: bool,
            suggested: String,
            choice: Option<Option<String>>,
        }
        impl FilePicker for Pick {
            fn open(&self, _: &OpenRequest) -> Vec<PathBuf> {
                Vec::new()
            }
            fn save_output(
                &self,
                save: &SaveRequest,
                name: &str,
                checked: bool,
            ) -> Option<(PathBuf, Option<String>)> {
                assert_eq!(name, self.suggested);
                assert_eq!(checked, self.checked);
                assert_eq!(save.directory.as_deref(), Some(Path::new("out")));
                Some((Path::new("out").join(&save.file_name), self.choice.clone()?))
            }
        }

        let comp = comp_info("/comps/a", "Main: Shot");
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let stage = Stage::new();
        let queue = SharedRenderQueue::default();
        for (format, still) in [
            (ExportFormat::H264, false),
            (ExportFormat::Wav, false),
            (ExportFormat::Png, false),
            (ExportFormat::Png, true),
        ] {
            let id = if still {
                queue.lock().add_frame(&comp, Path::new("out"), 5)
            } else {
                queue
                    .lock()
                    .add_with_format(&comp, Path::new("out"), format)
            };
            queue.lock().add_output(id);
            let module = |index: usize| queue.lock().item_mut(id).unwrap().outputs[index].clone();
            let other = module(1).output;
            let file = PathBuf::from(module(0).output)
                .file_name()
                .unwrap()
                .to_owned();
            let choose = |checked, suggested: &str, choice: Option<Option<&str>>| {
                let mut resources = Resources::new();
                resources.insert(queue.clone());
                resources.insert(SharedFilePicker::new(Pick {
                    checked,
                    suggested: suggested.to_owned(),
                    choice: choice.map(|folder| folder.map(str::to_owned)),
                }));
                let panel = bae_ui::PanelId::new("render_queue");
                let mut requests = bae_ui::PanelRequests::default();
                let mut cx = PanelContext::new(
                    &panel,
                    "render_queue",
                    &stage,
                    &author,
                    &resources,
                    &mut requests,
                );
                let inv = bae_ui::Invocation::with_params(
                    CHOOSE_OUTPUT,
                    serde_json::json!({"item":id, "module":0}),
                );
                assert!(RenderQueuePanel::default().on_action(&inv, &mut cx));
                module(0)
            };
            let sub = choose(!still, "Main_ Shot", Some(Some("Delivery")));
            assert_eq!(
                Path::new(&sub.output),
                Path::new("out").join("Delivery").join(&file)
            );
            assert!(sub.replace_agreed.is_none());
            assert_eq!(choose(true, "Delivery", None).output, sub.output);
            for name in ["", "..", "a/b", r"a\b", "D:dir"] {
                assert_eq!(
                    choose(true, "Delivery", Some(Some(name))).output,
                    sub.output
                );
            }
            let direct = choose(true, "Delivery", Some(None));
            assert_eq!(Path::new(&direct.output), Path::new("out").join(&file));
            assert_eq!(direct.replace_agreed.as_ref(), Some(&direct.output));
            assert_eq!(choose(false, "Main_ Shot", None).output, direct.output);
            assert_eq!(module(1).output, other);
        }
    }

    #[test]
    fn output_names_expand_in_the_selected_module_and_keep_the_folder_stable() {
        let comp = comp_info("/comps/a", "Main: Shot");
        let mut queue = RenderQueue::default();
        let dir = Path::new("render-here");
        let id = queue.add_with_format(&comp, dir, ExportFormat::Png);
        queue.add_output(id);
        let item = queue.item_mut(id).unwrap();
        let first = item.outputs[0].output.clone();
        let module = &mut item.outputs[1];
        let mut ctx = filenames::Context {
            comp: &comp,
            start: 3,
            end: 8,
            project: None,
        };
        assert!(!ctx.apply(module, "[projectFolder]/[compName].[extension]"));
        // One of an older After Effects has a name before it has a file.
        ctx.project = Some(Path::new("Film (converted).aep"));
        assert!(!ctx.apply(module, "[projectFolder]/[compName].[extension]"));
        assert!(ctx.apply(module, "[projectName].[extension]"));
        assert!(
            module.output.contains("Film (converted)"),
            "{}",
            module.output
        );
        ctx.project = None;
        assert!(ctx.apply(module, "[compName]/[width]x[height].[extension]"));
        let named = module.output.clone();
        assert_eq!(
            Path::new(&named),
            dir.join("Main_ Shot").join("40x24_[####].png")
        );
        assert!(ctx.apply(module, "[compName]/[width]x[height].[extension]"));
        assert_eq!(module.output, named);
        let project = std::path::absolute("project/Test.bae").unwrap();
        ctx.project = Some(&project);
        assert!(ctx.apply(
            module,
            "[projectFolder]/[projectName]_[startFrame]-[endFrame].[extension]"
        ));
        assert_eq!(
            Path::new(&module.output),
            project.with_file_name("Test_3-8_[####].png")
        );
        assert_eq!(item.outputs[0].output, first);
    }

    #[test]
    fn output_preserve_rgb_is_per_module_and_old_templates_keep_their_pixels() {
        let new = || QueueOutput::new(ExportFormat::Tiff, "image.tif".into(), Default::default());
        let mut module = new();
        let mut saved = serde_json::to_value(templates::Output::capture(&module)).unwrap();
        let old: templates::Output = serde_json::from_value(saved.clone()).unwrap();
        assert!(saved.get("preserve_rgb").is_none());
        saved["preserve_rgb"] = serde_json::json!(true);
        let imported: templates::Output = serde_json::from_value(saved).unwrap();
        imported.apply(&mut module);
        assert!(!module.plain());
        assert!(!old.matches(&module));
        assert_eq!(
            serde_json::to_value(templates::Output::capture(&module)).unwrap()["preserve_rgb"],
            true
        );
        let legacy = export_settings(&new(), "image.tif".into(), None, None);
        let selected = export_settings(&module, "image.tif".into(), None, None);
        assert_ne!(selected, legacy);
        old.apply(&mut module);
        assert_eq!(
            export_settings(&module, "image.tif".into(), None, None),
            legacy
        );
    }

    #[test]
    fn output_linear_light_template_is_optional_and_resets_to_float_only() {
        let mut module =
            QueueOutput::new(ExportFormat::Png, "image.png".into(), Default::default());
        let baseline = export_settings(&module, "image.png".into(), None, None);
        let mut old = serde_json::to_value(templates::Output::capture(&module)).unwrap();
        assert!(old.get("linear_light").is_none());
        let legacy: templates::Output = serde_json::from_value(old.clone()).unwrap();
        for linear in [true, false] {
            old["linear_light"] = serde_json::json!(linear);
            let custom: templates::Output = serde_json::from_value(old.clone()).unwrap();
            custom.apply(&mut module);
            assert!(!legacy.matches(&module));
            assert_eq!(
                serde_json::to_value(templates::Output::capture(&module)).unwrap()["linear_light"],
                linear
            );
            assert_ne!(
                export_settings(&module, "image.png".into(), None, None),
                baseline
            );
        }
        legacy.apply(&mut module);
        assert!(module.plain());
        assert_eq!(
            export_settings(&module, "image.png".into(), None, None),
            baseline
        );
    }

    #[test]
    fn output_profile_does_not_replace_the_ocio_target_or_legacy_pixels() {
        let mut module =
            QueueOutput::new(ExportFormat::Png, "image.png".into(), Default::default());
        module.color_space = "ACES/Rec.709".into();
        let original = export_settings(&module, "image.png".into(), None, None);
        let mut old = serde_json::to_value(templates::Output::capture(&module)).unwrap();
        assert!(old.get("output_profile").is_none());
        let legacy: templates::Output = serde_json::from_value(old.clone()).unwrap();
        old["output_profile"] = serde_json::json!("image P3");
        let custom: templates::Output = serde_json::from_value(old).unwrap();
        custom.apply(&mut module);
        assert!(!legacy.matches(&module));
        assert_eq!(module.color_space, "ACES/Rec.709");
        assert_ne!(
            export_settings(&module, "image.png".into(), None, None),
            original
        );
        legacy.apply(&mut module);
        assert_eq!(
            export_settings(&module, "image.png".into(), None, None),
            original
        );
    }

    #[test]
    fn output_embedding_is_opt_in_and_old_templates_restore_identical_settings() {
        let mut module =
            QueueOutput::new(ExportFormat::Png, "image.png".into(), Default::default());
        let settings =
            |module: &QueueOutput| export_settings(module, "image.png".into(), None, None);
        let original = settings(&module);
        let mut old = serde_json::to_value(templates::Output::capture(&module)).unwrap();
        assert!(old.get("embed_profile").is_none());
        let legacy: templates::Output = serde_json::from_value(old.clone()).unwrap();
        old["embed_profile"] = serde_json::json!(true);
        let custom: templates::Output = serde_json::from_value(old).unwrap();
        custom.apply(&mut module);
        assert!(!legacy.matches(&module));
        assert!(custom.matches(&module));
        assert_ne!(settings(&module), original);
        legacy.apply(&mut module);
        assert!(module.plain());
        assert_eq!(settings(&module), original);
    }

    #[test]
    fn old_movie_templates_keep_the_encoder_defaults() {
        let mut module =
            QueueOutput::new(ExportFormat::ProRes, "file.mov".into(), Default::default());
        let mut saved = serde_json::to_value(templates::Output::capture(&module)).unwrap();
        saved.as_object_mut().unwrap().remove("embed_profile");
        module.embed_profile = true;
        let old: templates::Output = serde_json::from_value(saved).unwrap();
        old.apply(&mut module);
        let output = export_settings(&module, "file.mov".into(), None, None);
        assert!(!output.embed_profile);
        assert!(output.output_profile.is_empty() && output.linear_light.is_none());
    }

    /// Templates saved by the previous version are kept, not reset.
    #[test]
    fn version_1_templates_load() {
        use bae_platform::{SettingsFile, settings::LoadStatus};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("render-templates.json");
        std::fs::write(
            &file,
            r#"{"kind":"render-queue-templates","version":1,"data":{
                "render":{"Half":{"Custom":[0,352800000]}},
                "outputs":{"Mov":{"format":"prores","alpha":false,"mbps":20.0}},
                "names":{},"default_name":null}}"#,
        )
        .unwrap();
        let loaded = SettingsFile::<Library>::new(&file).load();
        assert_eq!(loaded.status, LoadStatus::Migrated { from: 1 });
        let render = &loaded.value.render["Half"];
        assert_eq!(render.span, Span::Custom(Time(0), Time(352_800_000)));
        assert_eq!(render.resolution, QueueResolution::Full);
        assert!(loaded.value.outputs["Mov"].pcm_audio);
    }

    /// CBR on an encoder without a constant bit rate: the item says under
    /// "Done (with Warnings)" that the movie is VBR, in the UI language.
    #[test]
    fn an_encoder_without_cbr_is_told_under_the_item() {
        let stage = Project::new().stage;
        let report = |no_constant_bit_rate| bae_render::ExportReport {
            no_constant_bit_rate,
            ..Default::default()
        };
        assert!(report_warnings(&stage, &report(false)).is_empty());
        let limit = bae_render::export::BitRateLimit {
            rate: bae_model::FrameRate::FPS_59_94,
            target: 199_000_000,
        };
        let limited = bae_render::ExportReport {
            bit_rate_limit: Some(limit),
            ..report(true)
        };
        let warnings = report_warnings(&stage, &limited);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("59.94") && warnings[0].contains("199 Mbps"));
        assert_eq!(
            report_warnings(&stage, &report(true)),
            [tr(NO_CONSTANT_BIT_RATE)]
        );
        let chinese = ZH.iter().find(|(en, _)| *en == NO_CONSTANT_BIT_RATE);
        assert_eq!(
            chinese.map(|(_, zh)| *zh),
            Some("这台电脑的编码器没有固定码率，已按 VBR 导出")
        );
    }

    /// Characters no picture has are named with their layer and font, in the UI language.
    #[test]
    fn missing_characters_are_told_under_the_item() {
        let stage = Project::new().stage;
        let report = bae_render::ExportReport {
            undrawn_text: vec![bae_render::UndrawnText {
                layer: PrimPath::new("/comps/a/layers/Title").unwrap(),
                font: "SomeFont".into(),
                characters: "宋体".into(),
            }],
            ..Default::default()
        };
        let said = report_warnings(&stage, &report);
        assert_eq!(said.len(), 1);
        for part in ["宋体", "SomeFont", "Title"] {
            assert!(said[0].contains(part), "{said:?}");
        }
        let (en, zh) = ZH.iter().find(|(en, _)| *en == TEXT_UNDRAWN).unwrap();
        for key in ["{characters}", "{font}", "{layer}"] {
            assert!(en.contains(key) && zh.contains(key));
        }
    }

    /// Bitrate Encoding is part of an output module template; templates
    /// saved before it are VBR, 1 pass.
    #[test]
    #[ignore = "owns the one-time startup list of movie modules"]
    fn installed_movie_module_round_trips_its_id_suffix_and_private_options() {
        use bae_media::export::MovieWriter;
        use bae_media::{EncodeSettings, Encoder, EncoderFormat, MediaEncoders, MediaError};

        struct TestWriter(&'static str, &'static str);
        impl EncoderFormat for TestWriter {
            fn id(&self) -> &str {
                self.0
            }
            fn supports(&self, _: &EncodeSettings) -> bool {
                true
            }
            fn create(&self, _: &EncodeSettings) -> Result<Box<dyn Encoder>, MediaError> {
                panic!("choosing a format must not create a file")
            }
        }

        impl MovieWriter for TestWriter {
            fn name(&self) -> &str {
                "Shared name"
            }
            fn extension(&self) -> &str {
                self.1
            }
            fn carries_alpha(&self) -> bool {
                self.1 == "b3o"
            }
        }

        let before = ExportFormat::parse("mov");
        let mut out = QueueOutput::new(
            ExportFormat::Png,
            "clip_[####].png".into(),
            Default::default(),
        );
        MediaEncoders::install_writers(vec![
            Arc::new(TestWriter("test/2", "b3o")),
            Arc::new(TestWriter("test/1", "mov")),
        ]);
        let a = ExportFormat::writers()
            .find(|f| f.name() == "test/1")
            .unwrap();
        let b = ExportFormat::writers()
            .find(|f| f.name() == "test/2")
            .unwrap();
        assert_eq!(ExportFormat::parse("test/2"), None);
        assert_eq!(ExportFormat::parse("mov"), before);
        assert_eq!(ExportFormat::parse("b3o"), None);
        assert_eq!(format_label(a), format_label(b));
        assert!(format_available(a) && format_available(b));
        assert!(!a.is_quicktime() && !a.carries_audio() && !a.carries_alpha());
        assert!(b.carries_alpha() && !b.carries_audio());
        out.set_format(b);
        assert_eq!(out.output, "clip.b3o");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(&out.output);
        assert_eq!(output_path(&path, b, "comp").unwrap(), path);
        out.writer_options = vec![255, 0, 7];
        out.preserve_rgb = true;
        out.embed_profile = true;
        out.output_profile = "Test: RGB".into();
        out.linear_light = Some(false);
        check_writer_library(&out);
        let saved = serde_json::to_string(&templates::Output::capture(&out)).unwrap();
        let template: templates::Output = serde_json::from_str(&saved).unwrap();
        assert!(template.matches(&out));
        out.set_format(a);
        assert_eq!(out.output, "clip.mov");
        assert!(out.writer_options.is_empty());
        assert!(!template.matches(&out));
        template.apply(&mut out);
        assert_eq!(out.format, b);
        assert_eq!(out.output, "clip.b3o");
        let job = export_settings(&out, path, None, None);
        assert_eq!(job.writer_options, [255, 0, 7]);
        out.writer_options[2] = 8;
        assert!(!template.matches(&out));
        let missing: templates::Output =
            serde_json::from_str(&saved.replace("test/2", "gone")).unwrap();
        missing.apply(&mut out);
        assert_eq!(out.writer_options[2], 8);
        assert!(!missing.matches(&out));
        out.set_format(ExportFormat::Png);
        assert_eq!(out.output, "clip_[####].png");
        assert!(out.writer_options.is_empty());
    }

    fn check_writer_library(out: &QueueOutput) {
        let native = QueueOutput::new(ExportFormat::Png, "frame.png".into(), Default::default());
        let mut library = Library::default();
        library
            .outputs
            .insert("Probe".into(), templates::Output::capture(out));
        library
            .outputs
            .insert("Still".into(), templates::Output::capture(&native));
        library
            .output_defaults
            .insert(Purpose::Movie, "Probe".into());
        library
            .output_defaults
            .insert(Purpose::Frame, "Still".into());
        let check = |lib: &Library| {
            assert_eq!(lib.output_defaults, library.output_defaults);
            assert_eq!(lib.outputs.len(), 2);
            assert!(lib.outputs["Still"].matches(&native));
            let mut restored = native.clone();
            assert!(templates::apply_output(&mut restored, Some(lib), "Probe"));
            assert_eq!(restored.format, out.format);
            assert_eq!(restored.writer_options, out.writer_options);
            assert!(templates::Output::capture(out).matches(&restored));
        };
        let mut legacy = serde_json::to_value(&library).unwrap();
        let format = legacy["outputs"]["Probe"]["format"].as_str().unwrap();
        assert!(format.starts_with("aeio:1:"));
        assert_eq!(legacy["outputs"]["Still"]["format"], "png");
        let entry = legacy["outputs"]["Probe"].as_object_mut().unwrap();
        for field in [
            "preserve_rgb",
            "embed_profile",
            "output_profile",
            "linear_light",
        ] {
            entry.remove(field);
        }
        check(&serde_json::from_value(legacy.clone()).unwrap());
        // A damaged or newer format must survive, without hiding other templates.
        legacy["outputs"]["Probe"]["format"] = "aeio:1:{".into();
        let unknown: Library = serde_json::from_value(legacy.clone()).unwrap();
        assert!(unknown.outputs["Probe"].settings().is_none());
        assert!(unknown.outputs["Still"].matches(&native));
        assert_eq!(serde_json::to_value(unknown).unwrap(), legacy);

        // Interchange with the actual older releases when run in the compatibility job.
        if let Some(path) = std::env::var_os("BAE_TEST_WRITE_WRITER_LIBRARY") {
            library.write(Path::new(&path)).unwrap();
        }
        if let Some(files) = std::env::var_os("BAE_TEST_READ_WRITER_LIBRARIES") {
            for path in std::env::split_paths(&files) {
                check(&Library::read(&path).unwrap());
            }
        }
    }

    #[test]
    fn output_templates_keep_the_bitrate_encoding() {
        let module = |constant| QueueOutput {
            constant_bit_rate: constant,
            ..QueueOutput::new(ExportFormat::H264, "/r/x.mp4".into(), Default::default())
        };
        let saved = serde_json::to_string(&templates::Output::capture(&module(true))).unwrap();
        let constant: templates::Output = serde_json::from_str(&saved).unwrap();
        assert!(constant.matches(&module(true)) && !constant.matches(&module(false)));
        let mut applied = module(false);
        constant.apply(&mut applied);
        assert!(applied.constant_bit_rate);
        let old: templates::Output =
            serde_json::from_str(r#"{"format":"h264","alpha":false,"mbps":15.0}"#).unwrap();
        assert!(old.matches(&module(false)) && !old.matches(&module(true)));
        old.apply(&mut applied);
        assert!(!applied.constant_bit_rate);
    }

    #[test]
    fn rectangular_templates_keep_the_legacy_library_readable() {
        #[derive(serde::Deserialize)]
        enum LegacyResolution {
            Full,
            Third,
        }
        #[derive(serde::Deserialize)]
        struct LegacyRender {
            resolution: LegacyResolution,
        }
        #[derive(serde::Deserialize)]
        struct LegacyLibrary {
            render: std::collections::BTreeMap<String, LegacyRender>,
        }

        let comp = comp_info("/comps/a", "A");
        let mut queue = RenderQueue::default();
        let id = queue.add(&comp, Path::new("output"));
        let item = queue.item_mut(id).unwrap();
        let mut library = Library::default();
        item.resolution = QueueResolution::Third;
        library
            .render
            .insert("old".into(), templates::Render::capture(item));
        item.resolution = QueueResolution::Custom([2, 3]);
        item.depth = Some(32);
        library
            .render
            .insert("new".into(), templates::Render::capture(item));
        let data = serde_json::to_string(&library).unwrap();
        let legacy: LegacyLibrary = serde_json::from_str(&data).unwrap();
        assert!(matches!(
            legacy.render["old"].resolution,
            LegacyResolution::Third
        ));
        assert!(matches!(
            legacy.render["new"].resolution,
            LegacyResolution::Full
        ));
        let restored: Library = serde_json::from_str(&data).unwrap();
        assert_eq!(library.render, restored.render);
    }

    #[test]
    fn user_templates_round_trip_and_apply_to_another_composition() {
        let source = comp_info("/comps/a", "A");
        let mut target = comp_info("/comps/b", "B");
        target.frame_rate = FrameRate::FPS_24;
        target.work_area = bae_model::TimeRange::new(Time::ZERO, Time::ONE_SECOND);
        let mut queue = RenderQueue::default();
        let id = queue.add(&source, Path::new("output"));
        let item = queue.item_mut(id).unwrap();
        assert_eq!(item.time_span().range(&target), (0, 23));
        item.start = 0;
        item.end = 14;
        item.resolution = QueueResolution::Third;
        let custom = templates::Render::capture(item);
        item.outputs[0].set_format(ExportFormat::Tiff);
        item.outputs[0].channels = Channels::RgbAlpha;
        let mut lib = Library::default();
        lib.render.insert("半秒".into(), custom);
        lib.outputs.insert(
            "带透明".into(),
            templates::Output::capture(&item.outputs[0]),
        );
        let restored: Library = serde_json::from_value(serde_json::to_value(lib).unwrap()).unwrap();
        item.resolution = QueueResolution::Full;
        restored.render["半秒"].apply(item, &target);
        assert_eq!((item.start, item.end), (0, 11));
        assert_eq!(item.resolution, QueueResolution::Third);
        assert_eq!(
            restored.outputs["带透明"].settings().unwrap(),
            (
                ExportFormat::Tiff,
                Channels::RgbAlpha,
                DEFAULT_BIT_RATE_MBPS
            )
        );
    }

    /// An item queued on the work area, or set to the whole comp, renders what
    /// that is when it renders; a custom time span keeps its times, also one
    /// that is the work area now; a rendered item keeps its frames (AE 26.2.1).
    #[test]
    fn a_queued_item_follows_its_comp() {
        let mut comp = comp_info("/comps/a", "A");
        let mut q = RenderQueue::default();
        let dir = Path::new("output");
        let [work, all, custom, equal, still, done] = [0; 6].map(|_| q.add(&comp, dir));
        let half = Time(Time::ONE_SECOND.0 / 2);
        let mut set = |id, span| q.item_mut(id).unwrap().set_time_span(span, &comp);
        set(all, Span::Composition);
        set(custom, Span::Custom(half, Time::ONE_SECOND));
        set(equal, Span::frames(FrameRate::FPS_30, (3, 8)));
        // Frames set by themselves are a custom span.
        (
            q.item_mut(still).unwrap().start,
            q.item_mut(still).unwrap().end,
        ) = (6, 6);
        q.item_mut(done).unwrap().status = ItemStatus::Failed(String::new());
        let ids = [work, all, custom, equal, still, done];
        let frames =
            |q: &mut RenderQueue| ids.map(|i| q.item_mut(i).map(|i| (i.start, i.end)).unwrap());
        let before = [(3, 8), (0, 29), (15, 29), (3, 8), (6, 6), (3, 8)];
        assert_eq!(frames(&mut q), before);
        let follow = |q: &mut RenderQueue, comp: &CompInfo| {
            for id in ids {
                q.item_mut(id).unwrap().follow(comp);
            }
        };
        follow(&mut q, &comp);
        assert_eq!(frames(&mut q), before);

        comp.work_area = TimeRange::new(Time::ZERO, half);
        comp.duration = Time(half.0 * 4);
        comp.name = "Renamed".into();
        follow(&mut q, &comp);
        assert_eq!(
            frames(&mut q),
            [(0, 14), (0, 59), (15, 29), (3, 8), (6, 6), (3, 8)]
        );
        // At half the frame rate a custom span is as long as before.
        comp.frame_rate = FrameRate::from_fps(15.0);
        follow(&mut q, &comp);
        assert_eq!(
            frames(&mut q),
            [(0, 6), (0, 29), (7, 14), (1, 3), (3, 3), (3, 8)]
        );
        let item = q.item_mut(work).unwrap();
        assert_eq!(
            (item.rate.as_f64(), item.comp_name.as_str()),
            (15.0, "Renamed")
        );
        assert_eq!(item.time_span(), Span::WorkArea);
    }

    /// Composition ▸ Pre-render… (AE 26.2.1): Best Settings over the work
    /// area, the Pre-Render Default output module (Lossless) into the file
    /// picked, and Post-Render Action ▸ Import & Replace Usage of the comp;
    /// Add to Render Queue has none.
    #[test]
    fn pre_render_queues_lossless_with_import_and_replace_usage() {
        let mut q = RenderQueue::default();
        let comp = comp_info("/comps/a", "Main");
        let plain = q.add(&comp, Path::new("/renders"));
        let id = q.add_pre_render(&comp, Path::new("/renders/Main.mov"));
        assert_eq!(q.item_mut(plain).unwrap().post_render, PostRender::None);
        let item = q.item_mut(id).unwrap();
        assert_eq!(
            item.post_render,
            PostRender::ImportReplace(comp.path.clone())
        );
        assert_eq!(om_template(&item.outputs[0]), Some("Lossless"));
        assert_eq!((item.start, item.end), (3, 8));
        assert_eq!(item.resolution, QueueResolution::Full);
        assert_eq!(item.proxy_use, ProxyUse::None);
        assert_eq!(
            Path::new(&item.outputs[0].output),
            Path::new("/renders/Main.mov")
        );
    }

    /// Save Frame As ▸ File…: one PNG of the current frame named like AE's;
    /// an Output Module template sets the format, channels and bit rate.
    #[test]
    fn save_frame_as_and_output_module_templates() {
        let mut q = RenderQueue::default();
        let id = q.add_frame(&comp_info("/comps/a", "Main"), Path::new("/renders"), 45);
        let item = q.item_mut(id).unwrap();
        assert_eq!((item.start, item.end), (45, 45));
        assert_eq!(item.resolution, QueueResolution::Current);
        assert_eq!(item.motion_blur, SwitchUse::Current);
        assert_eq!(item.layers, LayerSwitchUse::CURRENT);
        assert!(
            item.outputs[0].output.ends_with("Main (0;00;01;15).png"),
            "{}",
            item.outputs[0].output
        );
        // AE's Lossless is QuickTime Animation, not a PNG.
        assert_eq!(om_template(&item.outputs[0]), None);
        item.outputs[0].set_format(ExportFormat::QuickTimeAnimation);
        assert_eq!(om_template(&item.outputs[0]), Some("Lossless"));
        item.outputs[0].set_format(ExportFormat::Tiff);
        item.outputs[0].channels = Channels::RgbAlpha;
        assert_eq!(
            om_template(&item.outputs[0]),
            Some("TIFF Sequence with Alpha")
        );
    }

    #[test]
    fn status_header_can_hide_and_restore_while_comp_name_stays_visible() {
        let status = COLUMNS.iter().find(|c| c.title == "Status").unwrap();
        let name = COLUMNS.iter().find(|c| c.title == "Comp Name").unwrap();
        let mut columns = Columns::default();
        columns.toggle(status);
        assert!(!columns.visible(status));
        columns.toggle(status);
        columns.toggle(name);
        assert!(columns.visible(status) && columns.visible(name));
        assert!(ZH.contains(&(status.title, "状态")));
        assert!(crate::project::ZH.contains(&("Rename This...", "重命名此项...")));
    }

    /// Export ▸ Enable Hardware Accelerated Encoding for ProRes reaches the
    /// jobs of the batch (and from them the encoder settings).
    #[test]
    fn the_prores_hardware_preference_reaches_the_job() {
        for on in [true, false] {
            let mut q = RenderQueue::default();
            q.add(&comp_info("/comps/a", "A"), Path::new("/renders"));
            q.hardware_prores = on;
            assert!(q.begin());
            assert_eq!(q.take_next(&|_| Some(30)).unwrap().hardware_prores, on);
        }
    }

    #[test]
    fn unchecked_items_are_not_rendered() {
        let mut q = RenderQueue::default();
        let dir = Path::new("/renders");
        let a = q.add(&comp_info("/comps/a", "A"), dir);
        let b = q.add(&comp_info("/comps/b", "B"), dir);
        q.item_mut(a).unwrap().render = false;
        assert_eq!(q.queued(), 1);
        assert!(q.begin());
        let job = q.take_next(&|_| Some(30)).unwrap();
        assert_eq!(job.id, b, "A is unchecked (AE: Unqueued)");
        assert!(q.items()[1].started.is_some());
        assert!(q.take_next(&|_| Some(30)).is_none());
    }

    #[test]
    fn duplicate_and_add_output_keep_module_settings_and_allocate_independent_paths() {
        let mut queue = RenderQueue::default();
        let id = queue.add_with_format(
            &comp_info("/comps/a", "A"),
            Path::new("renders"),
            ExportFormat::Png,
        );
        queue.add_output(id);
        queue.items[0].outputs[1].set_format(ExportFormat::Tiff);
        let paths = |item: &QueueItem| {
            item.outputs
                .iter()
                .map(|output| output.output.clone())
                .collect::<Vec<_>>()
        };
        let original = paths(&queue.items[0]);
        assert_ne!(original[0], original[1]);
        queue.duplicate(id, false);
        let unique = paths(&queue.items[1]);
        assert!(
            unique
                .iter()
                .all(|path| !original.contains(path) && path.contains("[####]"))
        );
        queue.duplicate(id, true);
        assert_eq!(paths(&queue.items[1]), original);
        assert_eq!(queue.items[2].outputs[1].format, ExportFormat::Tiff);
    }

    #[test]
    fn queue_bookkeeping() {
        let mut q = RenderQueue::default();
        let dir = Path::new("/renders");
        let a = q.add(&comp_info("/comps/main", "Main: v2"), dir);
        let b = q.add(&comp_info("/comps/other", "Other"), dir);
        let item = &q.items()[0];
        assert_eq!((item.start, item.end, item.frame_count()), (3, 8, 6));
        let first = &item.outputs[0];
        if DEFAULT_FORMAT == ExportFormat::H264 {
            assert_eq!(first.format, ExportFormat::H264);
            assert_eq!(
                PathBuf::from(&first.output),
                dir.join("Main_ v2/Main_ v2.mp4")
            );
        } else {
            assert_eq!(first.format, ExportFormat::Png);
            assert_eq!(
                PathBuf::from(&first.output),
                dir.join("Main_ v2/Main_ v2_[####].png")
            );
        }
        q.item_mut(a).unwrap().outputs[0].set_format(ExportFormat::Tiff);
        assert!(q.items()[0].outputs[0].output.ends_with("_[####].tif"));
        assert_eq!(q.queued(), 2);

        // Taking a job marks it rendering; it cannot be removed meanwhile.
        assert!(q.begin());
        assert!(!q.begin(), "already rendering");
        let late = q.add(&comp_info("/comps/late", "Late"), dir);
        let job = q.take_next(&|_| Some(30)).unwrap();
        assert_eq!((job.id, job.start, job.end), (a, 3, 8));
        assert!(matches!(
            q.items()[0].status,
            ItemStatus::Rendering { done: 0, total: 6 }
        ));
        assert!(!q.remove(a));
        q.cancel(a);
        assert!(
            job.cancel.load(Ordering::Relaxed),
            "the worker sees the stop"
        );

        // A queued item that is stopped is canceled; it can be queued again.
        q.cancel(b);
        assert_eq!(
            q.items()[1].status,
            ItemStatus::Stopped {
                done: 0,
                total: 6,
                first: None
            }
        );
        q.requeue(b);
        assert_eq!(q.items()[1].status, ItemStatus::Queued);
        assert!(!q.items()[1].cancel.load(Ordering::Relaxed));
        // Queued after Render was pressed: waits for the next render.
        assert!(q.take_next(&|_| Some(30)).is_none());
        assert_eq!(q.items()[2].status, ItemStatus::Queued);
        assert!(q.remove(late));
        assert!(q.remove(b));
        assert_eq!(q.items().len(), 1);
        assert_eq!(sanitize("  ../a#b  "), "_a_b");
        assert_eq!(sanitize("..."), "comp");
    }

    /// This module's Chinese, without switching the UI language under other
    /// tests.
    fn zh(en: &'static str) -> &'static str {
        ZH.iter()
            .chain(crate::dialogs::replace_files::ZH)
            .find(|(key, _)| *key == en)
            .map_or(en, |(_, zh)| zh)
    }

    /// #302: a render that could not write its output says why in the UI
    /// language, naming the file, without the system's or encoder's text.
    #[test]
    fn write_failures_are_explained_in_the_ui_language() {
        use std::io::{Error, ErrorKind};
        let dir = tempfile::tempdir().unwrap();
        let movie = dir.path().join("满 盘.mov");
        let file = movie.display().to_string();
        let folder = dir.path().display().to_string();
        let write = |source: Error| RenderError::Write {
            path: movie.clone(),
            source,
        };
        let disk_full = (
            format!(
                "There is not enough disk space to write “{file}”. Free up some space or choose another output folder."
            ),
            format!("磁盘空间不足，无法写入“{file}”。请清出一些空间，或者换一个输出文件夹。"),
        );
        let no_permission = (
            format!(
                "You don't have permission to write to “{folder}”. Choose another output folder."
            ),
            format!("没有权限写入“{folder}”。请换一个输出文件夹。"),
        );
        let in_use = (
            format!("“{file}” is in use by another program. Close it there, then render again."),
            format!("“{file}”正被别的程序占用。请在那个程序里关掉它，再重新渲染。"),
        );
        let too_long = (
            format!("The path “{file}” is too long. Choose a shorter output folder or file name."),
            format!("路径“{file}”太长。请换一个短一些的输出文件夹或文件名。"),
        );
        let mut cases = vec![
            // How bae-media reports AVAssetWriter's AVErrorDiskFull.
            (
                write(Error::new(
                    ErrorKind::StorageFull,
                    "AVAssetWriter: cannot append a frame: Disk Full",
                )),
                disk_full.clone(),
            ),
            (
                write(Error::from(ErrorKind::QuotaExceeded)),
                disk_full.clone(),
            ),
            (
                write(Error::from(ErrorKind::PermissionDenied)),
                no_permission.clone(),
            ),
            (
                write(Error::from(ErrorKind::ReadOnlyFilesystem)),
                no_permission.clone(),
            ),
            (
                write(Error::from(ErrorKind::NotFound)),
                (
                    format!("The folder “{folder}” does not exist. Choose another output folder."),
                    format!("文件夹“{folder}”不存在。请换一个输出文件夹。"),
                ),
            ),
            (write(Error::from(ErrorKind::ResourceBusy)), in_use.clone()),
            (
                write(Error::from(ErrorKind::IsADirectory)),
                (
                    format!("“{file}” could not be written. The render log has the details."),
                    format!("无法写入“{file}”。详情见渲染日志。"),
                ),
            ),
        ];
        // As Windows reports them, for image sequences and (through
        // bae-media) for the movies Media Foundation writes.
        #[cfg(windows)]
        cases.extend([
            (write(Error::from_raw_os_error(112)), disk_full.clone()),
            (write(Error::from_raw_os_error(5)), no_permission.clone()),
            (write(Error::from_raw_os_error(32)), in_use.clone()),
            (write(Error::from_raw_os_error(206)), too_long.clone()),
        ]);
        // ENAMETOOLONG.
        #[cfg(target_os = "macos")]
        cases.push((write(Error::from_raw_os_error(63)), too_long.clone()));
        #[cfg(target_os = "linux")]
        cases.push((write(Error::from_raw_os_error(36)), too_long.clone()));
        for (error, (en, zh_text)) in cases {
            assert_eq!(failure_message(&error, |s| s), en, "{error}");
            assert_eq!(failure_message(&error, zh), zh_text, "{error}");
        }
        // ENOSPC as the system reports it for image sequences.
        #[cfg(unix)]
        {
            let error = write(Error::from_raw_os_error(28));
            assert!(error.to_string().contains("os error 28"), "{error}");
            for message in [failure_message(&error, |s| s), failure_message(&error, zh)] {
                assert!(message.contains(&file), "{message}");
                for raw in ["os error", "No space left", "cannot write"] {
                    assert!(!message.contains(raw), "{raw:?} in {message}");
                }
            }
        }
        // A read-only file that is already there: replacing it is refused.
        std::fs::write(&movie, b"x").unwrap();
        let error = write(Error::from(ErrorKind::PermissionDenied));
        assert_eq!(
            failure_message(&error, zh),
            format!("没有权限替换“{file}”。请换一个文件名，或者把这个文件改成可写。")
        );
        // Footage of the render is never written over.
        let error = RenderError::OutputIsSource {
            path: movie.clone(),
        };
        assert_eq!(
            failure_message(&error, zh),
            format!("由于文件“{file}”将用于渲染，因此无法被覆盖。请换一个文件名。")
        );
        let error = RenderError::Unanswered {
            path: movie.clone(),
        };
        assert!(failure_message(&error, zh).contains(&format!("已经渲染的部分在“{file}”里")));
        let error = RenderError::UnverifiedMovie {
            path: movie.clone(),
        };
        assert_eq!(
            failure_message(&error, zh),
            format!("无法确认影片的文件头是否有效。文件已保留在“{file}”。")
        );
        assert_eq!(
            failure_message(&RenderError::RejectedBitRate, zh),
            "编码器不接受这个码率。请降低码率或换一个编码器。"
        );
        let error = RenderError::EncodeSize {
            codec: "H.264",
            size: [9000, 9000],
        };
        assert_eq!(
            failure_message(&error, zh),
            "无法用 H.264 编码 9000 × 9000 的画面。请改用 HEVC 或 ProRes，或者在输出模块里把尺寸改小。"
        );
        let error = RenderError::LayerTooLarge {
            layer: PrimPath::new("/comps/main/layers/转场").unwrap(),
            frame: Some(385),
            size: [12290, 21740],
            limit: 16384,
        };
        assert_eq!(
            failure_message(&error, zh),
            "渲染停在了第 385 帧：图层“转场”要一张 12290 × 21740 的图，这块显卡一边最多 16384。请把这个图层或它的效果改小，或者用低一档的分辨率渲染。"
        );
        let error = RenderError::UnreadableFootage {
            file: file.clone(),
            frame: 12,
            message: "damaged".into(),
        };
        assert_eq!(
            failure_message(&error, |s| s),
            format!(
                "The render stopped at frame 12: the footage “{file}” could not be read (damaged). Check the file, or import it again, then render again."
            )
        );
        assert_eq!(
            failure_message(&error, zh),
            format!(
                "渲染停在了第 12 帧：素材“{file}”读不出来（damaged）。请检查这个文件，或者重新导入，然后再渲染。"
            )
        );
        // Other errors keep their message (the queue's own are translated).
        let own = RenderError::Other("Output modules must use different files.".into());
        assert_eq!(
            failure_message(&own, zh),
            "Output modules must use different files."
        );
    }

    /// #302: the render log keeps the error as reported when the status
    /// words it for the user.
    #[test]
    fn the_render_log_keeps_the_reported_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = RenderQueue::default();
        q.add_with_format(
            &comp_info("/comps/main", "Main"),
            dir.path(),
            ExportFormat::Png,
        );
        assert!(q.begin());
        let job = q.take_next(&|_| Some(30)).unwrap();
        let error = RenderError::Write {
            path: dir.path().join("满 盘.mov"),
            source: std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "AVAssetWriter: cannot append a frame: Disk Full",
            ),
        };
        let status = ItemStatus::Failed(failure_message(&error, |s| s));
        let log = RenderLog::new(&job)
            .finish(&job, &status, Some(&error.to_string()))
            .expect("a failed render writes its log");
        let text = std::fs::read_to_string(log).unwrap();
        assert!(text.contains("There is not enough disk space"), "{text}");
        assert!(
            text.contains("AVAssetWriter: cannot append a frame: Disk Full"),
            "{text}"
        );
    }

    /// The end of a render says where the files are, or why there are none, with a way there.
    #[test]
    fn the_end_of_a_render_says_where_the_files_are() {
        let dir = Path::new("/r");
        let mut q = RenderQueue::default();
        let ids = ["A", "B", "C"].map(|n| q.add(&comp_info(&format!("/comps/{n}"), n), dir));
        let done = |file: &str| ItemStatus::Done {
            files: 1,
            first: file.into(),
            seconds: 1.,
            warnings: Vec::new(),
        };
        let said = |q: &RenderQueue, n: usize| over(&q.items().iter().take(n).collect::<Vec<_>>());
        let stopped = ItemStatus::Stopped {
            done: 0,
            total: 6,
            first: None,
        };
        q.item_mut(ids[0]).unwrap().status = stopped;
        assert_eq!(said(&q, 1), None, "stopped by hand");

        q.item_mut(ids[0]).unwrap().status = done("/r/a.mp4");
        let one = said(&q, 1).unwrap();
        assert!(one["text"].as_str().unwrap().contains("/r/a.mp4"), "{one}");
        assert_eq!(one["action"]["id"], bae_ui::action::ids::REVEAL_FILE);
        assert_eq!(one["action"]["params"]["path"], "/r/a.mp4");

        q.item_mut(ids[1]).unwrap().status = done("/r/b.mp4");
        let two = said(&q, 2).unwrap();
        let text = two["text"].as_str().unwrap();
        assert!(text.contains('2') && text.contains("/r/b.mp4"), "{two}");

        // One that failed goes first, with the whole path and the reason.
        let item = q.item_mut(ids[2]).unwrap();
        item.status = ItemStatus::Failed("the disk is full".to_owned());
        item.written = vec!["/r/c.mp4".into()];
        let failed = said(&q, 3).unwrap();
        let text = failed["text"].as_str().unwrap();
        assert!(
            text.contains("/r/c.mp4") && text.contains("the disk is full"),
            "{failed}"
        );
        assert_eq!(failed["action"]["id"], bae_ui::action::ids::SHOW_PANEL);
        assert_eq!(failed["action"]["params"]["panel"], "render_queue");
    }

    /// The queue is drawn at once whatever the disk does, also with outputs on a share that is
    /// gone, and asks it once for each output, not once for each frame.
    #[test]
    fn drawing_the_queue_does_not_wait_for_a_disk() {
        let mut q = RenderQueue::default();
        let ids: Vec<u64> = (0..10)
            .map(|n| {
                let id = q.add(&comp_info("/comps/a", "A"), Path::new("/r"));
                q.item_mut(id).unwrap().outputs[0].output = format!("/share/{n}.mp4");
                id
            })
            .collect();
        // It answers once it is let go, and says nothing until then.
        let gone = Arc::new(Mutex::new(()));
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let disk = Disk(Arc::new({
            let (gone, asked) = (gone.clone(), asked.clone());
            move |_| {
                asked.fetch_add(1, Ordering::SeqCst);
                drop(gone.lock());
                false
            }
        }));
        let ctx = egui::Context::default();
        bae_ui::theme::apply(&ctx);
        let columns: Vec<&Column> = COLUMNS.iter().collect();
        let mut views = std::collections::HashMap::<u64, ItemView>::new();
        let mut draw = |q: &mut RenderQueue| {
            for _ in 0..100 {
                let mut drawn = ctx.run_ui(egui::RawInput::default(), |ui| {
                    for (i, item) in q.items.iter_mut().enumerate() {
                        let view = views.entry(item.id).or_default();
                        ui.push_id(item.id, |ui| {
                            item_ui(
                                ui,
                                i + 1,
                                item,
                                None,
                                &columns,
                                None,
                                None,
                                view,
                                &disk,
                                &mut None,
                                &mut None,
                                &mut None,
                            );
                        });
                    }
                });
                drawn.textures_delta.clear();
            }
        };
        let times = |n: usize| {
            let deadline = crate::tests::hang_deadline();
            while asked.load(Ordering::SeqCst) < n {
                assert!(Instant::now() < deadline, "asked {asked:?} times, not {n}");
                std::thread::yield_now();
            }
            assert_eq!(asked.load(Ordering::SeqCst), n);
        };
        let held = gone.lock();
        draw(&mut q);
        times(10);
        drop(held);
        draw(&mut q);
        times(10);
        // Another output is another question. What was rendered is none, nor what failed: that is
        // where the render wrote.
        q.item_mut(ids[0]).unwrap().outputs[0].output = "/share/other.mp4".to_owned();
        let item = q.item_mut(ids[1]).unwrap();
        item.written = vec!["/share/1.mp4".into()];
        item.status = ItemStatus::Done {
            files: 1,
            first: "/share/1.mp4".into(),
            seconds: 1.,
            warnings: Vec::new(),
        };
        draw(&mut q);
        times(11);
        assert!(over(&[&q.items()[1]]).is_some());
        times(11);
    }

    /// What was typed is told apart from where the file goes only when they differ. A folder that
    /// does not look like one is known once the disk has said so.
    #[test]
    fn another_place_than_the_one_given_is_told() {
        let mut q = RenderQueue::default();
        q.add(&comp_info("/comps/a", "A"), Path::new("/r"));
        let mut module = q.items()[0].outputs[0].clone();
        module.format = ExportFormat::H264;
        let disk = Disk(Arc::new(|path| path == Path::new("/r/films")));
        let (mut place, ctx) = (Place::default(), egui::Context::default());
        let state = std::mem::discriminant(&ItemStatus::Queued);
        let mut told = |output: &str| {
            module.output = output.to_owned();
            place.follow(&module, "A", state, &disk, &ctx);
            let at_once = place.other_than(output).map(Path::to_owned);
            let deadline = crate::tests::hang_deadline();
            while !place.answered {
                assert!(Instant::now() < deadline, "no answer for {output}");
                std::thread::yield_now();
                place.follow(&module, "A", state, &disk, &ctx);
            }
            (at_once, place.other_than(output).map(Path::to_owned))
        };
        let folder = Some(PathBuf::from("/r/out/A.mp4"));
        let videos = Some(default_output_dir().join("a.mp4"));
        assert_eq!(told("/r/a.mp4"), (None, None));
        assert_eq!(
            told("/r/a.mov"),
            (None, None),
            "the extension is told by itself"
        );
        assert_eq!(told("/r/out/"), (folder.clone(), folder));
        assert_eq!(told("a.mp4"), (videos.clone(), videos));
        assert_eq!(told(""), (None, None));
        assert_eq!(told("/r/films"), (None, Some("/r/films/A.mp4".into())));
    }

    /// Issue #110: an empty output is refused; a name without the format's
    /// extension gets it; one with an image or movie extension is kept.
    #[test]
    fn output_path_rules() {
        assert!(output_path(Path::new(""), ExportFormat::Png, "C").is_err());
        assert!(output_path(Path::new("  "), ExportFormat::Png, "C").is_err());
        let p = |s: &str, f| output_path(Path::new(s), f, "Comp 1").unwrap();
        assert_eq!(
            p("/r/noext_[####]", ExportFormat::Png),
            Path::new("/r/noext_[####].png")
        );
        assert_eq!(
            p("/r/v1.2_[####]", ExportFormat::Tiff),
            Path::new("/r/v1.2_[####].tif")
        );
        assert_eq!(
            p("/r/a_####.exr", ExportFormat::Exr),
            Path::new("/r/a_####.exr")
        );
        // The format decides the extension (AE).
        assert_eq!(
            p("/r/a_####.png", ExportFormat::Tiff),
            Path::new("/r/a_####.tif")
        );
        assert_eq!(
            p("/r/a_####.tiff", ExportFormat::Tiff),
            Path::new("/r/a_####.tiff")
        );
        // A folder: the comp's name inside it.
        assert_eq!(
            p("/r/out/", ExportFormat::Png),
            Path::new("/r/out/Comp 1_[####].png")
        );
        // Not a whole path: where outputs begin, not where the program runs.
        assert_eq!(
            p("films/a.mp4", ExportFormat::H264),
            default_output_dir().join("films/a.mp4")
        );
        assert_eq!(
            p("films/", ExportFormat::H264),
            default_output_dir().join("films/Comp 1.mp4")
        );
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            p(dir.path().to_str().unwrap(), ExportFormat::Exr),
            dir.path().join("Comp 1_[####].exr")
        );
        assert_eq!(
            extension_follows_format("/r/a.png", ExportFormat::Tiff),
            Some("tif")
        );
        assert_eq!(
            extension_follows_format("/r/a.tif", ExportFormat::Tiff),
            None
        );
        assert_eq!(extension_follows_format("/r/a", ExportFormat::Tiff), None);
    }

    /// Preview Output During Render Queue Output: the render hands out
    /// pictures of the frames as they render (the first at once, then at
    /// most every `PREVIEW_INTERVAL`), comp-sized, at their times.
    #[test]
    fn rendering_hands_out_preview_pictures() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
        q.item_mut(id).unwrap().outputs[0].output =
            dir.path().join("f_####.png").to_string_lossy().into_owned();
        q.preview_output = true;
        assert!(q.begin());
        let job = q
            .take_next(&|c| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count()))
            .unwrap();
        assert!(job.preview_output);
        let shown = std::sync::Mutex::new(Vec::new());
        let show = |time: Time, target: &bae_render::OutputTarget| {
            shown.lock().unwrap().push((time, target.size()));
        };
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        render_job(
            &mut renderer,
            &mut evaluator,
            &stage,
            &job,
            &mut |_, _| {},
            Some(&show),
        )
        .unwrap();
        let shown = shown.into_inner().unwrap();
        assert!(!shown.is_empty());
        assert_eq!(shown[0], (Time::ZERO, [40, 24]));
        assert!(shown.iter().all(|(t, _)| *t < Time::ONE_SECOND));
    }

    /// Stop keeps the frames rendered before it (AE): the item shows
    /// "Stopped (N/M frames)" and the N files are on disk.
    #[test]
    fn stop_keeps_the_rendered_frames() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
        q.item_mut(id).unwrap().outputs[0].output = dir
            .path()
            .join("stop/f_####.png")
            .to_string_lossy()
            .into_owned();
        assert!(q.begin());
        let job = q
            .take_next(&|c| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count()))
            .unwrap();
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let cancel = job.cancel.clone();
        let status = render_job(
            &mut renderer,
            &mut evaluator,
            &stage,
            &job,
            &mut |done, _| {
                if done == 5 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .unwrap();
        let ItemStatus::Stopped { done, total, first } = status else {
            panic!("{status:?}");
        };
        assert_eq!(total, 30);
        assert!((5..30).contains(&done), "{done}");
        assert_eq!(first, Some(dir.path().join("stop/f_0000.png")));
        let on_disk = std::fs::read_dir(dir.path().join("stop")).unwrap().count();
        assert_eq!(on_disk, done, "every rendered frame is kept");
    }

    /// The app's render queue renders on the app's `Arc<GpuContext>` resource and
    /// never creates a device of its own (one device per process, #154).
    #[test]
    fn start_renders_on_the_apps_gpu_context() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let queue = SharedRenderQueue::default();
        let id = {
            let mut q = queue.lock();
            let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            q.item_mut(id).unwrap().outputs[0].output =
                dir.path().join("f_####.png").to_string_lossy().into();
            id
        };
        let mut resources = Resources::new();
        resources.insert(gpu);
        let extra_before = GpuContext::extra_devices_created();
        start(&queue, &stage, &resources).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while queue.lock().is_running() {
            assert!(
                std::time::Instant::now() < deadline,
                "render queue timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let q = queue.lock();
        let item = q.items().iter().find(|i| i.id == id).unwrap();
        assert!(
            matches!(item.status, ItemStatus::Done { .. }),
            "{:?}",
            item.status
        );
        assert_eq!(GpuContext::extra_devices_created(), extra_before);
    }

    #[test]
    fn progress_counts_the_limited_range_from_the_start() {
        // #157: 1780–1900 of an 1800-frame comp renders 20 frames. The item
        // shows “0 / 20” as soon as the worker takes it, not “0 / 121” until
        // render_job has limited the range.
        let mut q = RenderQueue::default();
        let dir = Path::new("/renders");
        let add = |q: &mut RenderQueue, comp: &str, start: i64, end: i64| {
            let id = q.add(&comp_info(comp, "C"), dir);
            let item = q.item_mut(id).unwrap();
            (item.start, item.end) = (start, end);
            id
        };
        let past_end = add(&mut q, "/comps/long", 1780, 1900);
        let outside = add(&mut q, "/comps/long", 1900, 1950);
        let gone = add(&mut q, "/comps/deleted", 0, 10);
        let frames = |c: &PrimPath| (c.as_str() == "/comps/long").then_some(1800);
        assert!(q.begin());
        let status = |q: &RenderQueue, id: u64| {
            q.items()
                .iter()
                .find(|i| i.id == id)
                .unwrap()
                .status
                .clone()
        };
        for (id, total) in [(past_end, 20), (outside, 0), (gone, 0)] {
            let job = q.take_next(&frames).unwrap();
            assert_eq!(job.id, id);
            assert_eq!(status(&q, id), ItemStatus::Rendering { done: 0, total });
        }
        // render_job uses the same limits.
        assert_eq!(limited_range(1780, 1900, 1800), Some((1780, 1799)));
        assert_eq!(limited_range(-5, 3, 10), Some((0, 3)));
        assert_eq!(limited_range(10, 20, 10), None);
        assert_eq!(limited_range(4, 4, 10), Some((4, 4)));
    }

    /// #207: one frame of a `[####]` / `####` output is numbered (AE); a name
    /// without `#` stays a single image.
    #[test]
    fn one_frame_of_a_pattern_gets_its_number() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let outputs = ["a_[####].png", "b_####.png", "still.png"];
        for name in outputs {
            let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let item = q.item_mut(id).unwrap();
            item.outputs[0].output = dir.path().join(name).to_string_lossy().into_owned();
            (item.start, item.end) = (5, 5);
        }
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            let status = render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
            assert!(
                matches!(status, ItemStatus::Done { files: 1, .. }),
                "{status:?}"
            );
        }
        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["a_0005.png", "b_0005.png", "still.png"]);
    }

    #[test]
    fn wav_queue_writes_only_requested_samples_and_preserves_output_on_cancel() {
        use bae_media::{AudioSource, FileAudio};
        use bae_model::{AuthorId, CommandRegistry};
        use serde_json::json;
        let Some(gpu) = gpu() else { return };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.wav");
        let output = dir.path().join("mix.wav");
        let mut wav = bae_media::wav::WavWriter::create(&source, 48_000).unwrap();
        for pair in [[0.0, 0.0], [0.25, -0.5], [0.5, -0.25]] {
            wav.write(&vec![pair; 1600]).unwrap();
        }
        wav.finish().unwrap();
        let (mut stage, comp) = project();
        let mut registry = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut registry);
        let author = AuthorId::new("test:wav").unwrap();
        registry.execute(&mut stage,&author,"item.import",json!({"files":[{"path":source,"name":"source.wav","attrs":{"has_audio":{"type":"bool","value":true}}}]})).unwrap();
        let asset = stage
            .children(&PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap())
            .into_iter()
            .find(|p| bae_motion::query::display_name_of(&stage, p) == "source.wav")
            .unwrap();
        registry
            .execute(
                &mut stage,
                &author,
                "layer.create",
                json!({"comp":comp,"source":asset,"kind":"audio"}),
            )
            .unwrap();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut queue = RenderQueue::default();
        let id = queue.add(&info, dir.path());
        let item = queue.item_mut(id).unwrap();
        item.outputs[0].set_format(ExportFormat::Wav);
        item.outputs[0].output = output.to_string_lossy().into_owned();
        (item.start, item.end) = (1, 2);
        assert!(queue.begin());
        let job = queue.take_next(&|_| Some(info.frame_count())).unwrap();
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let status = render_job(
            &mut renderer,
            &mut evaluator,
            &stage,
            &job,
            &mut |_, _| {},
            None,
        )
        .unwrap();
        assert!(
            matches!(status, ItemStatus::Done { files: 1, .. }),
            "{status:?}"
        );
        let mut decoded = FileAudio::open(&output).unwrap();
        let pcm = decoded.read(0, 4800).unwrap();
        assert_eq!(
            (pcm.frames(), pcm.sample_rate, pcm.channels),
            (3200, 48000, 2)
        );
        assert_eq!(&pcm.samples[..2], &[0.25, -0.5]);
        assert_eq!(&pcm.samples[3198..3202], &[0.25, -0.5, 0.5, -0.25]);
        drop(decoded);
        let original = std::fs::read(&output).unwrap();
        let cancel = job.cancel.clone();
        let status = render_job(
            &mut renderer,
            &mut evaluator,
            &stage,
            &job,
            &mut |done, _| {
                if done == 1 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .unwrap();
        assert!(matches!(status, ItemStatus::Stopped { .. }));
        assert_eq!(std::fs::read(output).unwrap(), original);
    }

    #[test]
    fn default_output_dir_is_the_videos_folder() {
        let videos = PathBuf::from("D:/Media/Videos");
        let home = PathBuf::from("C:/Users/a");
        assert_eq!(
            output_dir_from(Some(videos.clone()), Some(home.clone())),
            videos
        );
        assert_eq!(output_dir_from(None, Some(home.clone())), home);
        assert_eq!(output_dir_from(None, None), PathBuf::from("."));
        // The system's own videos folder (Windows: the known folder, which
        // may live anywhere; macOS: ~/Movies).
        let dir = default_output_dir();
        assert_eq!(
            Some(dir.clone()),
            bae_platform::dirs::videos_dir().or(bae_platform::dirs::home_dir())
        );
        #[cfg(target_os = "macos")]
        assert_eq!(dir, bae_platform::dirs::home_dir().unwrap().join("Movies"));
        #[cfg(windows)]
        assert!(
            !dir.ends_with("Movies"),
            "{} is not the Videos known folder",
            dir.display()
        );
    }

    #[test]
    fn clearing_for_another_project_stops_and_empties() {
        let mut q = RenderQueue::default();
        q.add(&comp_info("/comps/a", "A"), Path::new("/r"));
        q.add(&comp_info("/comps/b", "B"), Path::new("/r"));
        assert!(q.begin());
        let job = q.take_next(&|_| Some(30)).unwrap();
        q.clear();
        assert!(q.items().is_empty());
        assert!(job.cancel.load(Ordering::Relaxed), "the running item stops");
        assert!(
            q.take_next(&|_| Some(30)).is_none(),
            "nothing left to render"
        );
    }

    #[test]
    fn movie_formats_channels_and_names() {
        for &f in FORMATS {
            if matches!(f, ExportFormat::M4a | ExportFormat::Mp3) {
                assert_eq!(format_available(f), ui_format_available(f));
                continue;
            }
            #[cfg(windows)]
            if let Some(codec) = mf_codec(f) {
                assert_eq!(
                    format_available(f),
                    bae_media::media_foundation::encoder_available(codec)
                );
                assert_eq!(ui_format_available(f), format_available(f));
                continue;
            }
            assert_eq!(
                format_available(f),
                f.is_audio()
                    || f == ExportFormat::Gif
                    || f == ExportFormat::Avi
                    || f == ExportFormat::QuickTimeAnimation
                    || f.is_prores()
                    || f.is_image()
                    || cfg!(any(target_os = "macos", target_os = "linux")),
                "{f:?}"
            );
        }
        assert!(!supports_alpha(ExportFormat::H264) && !supports_alpha(ExportFormat::ProRes));
        assert!(supports_alpha(ExportFormat::ProRes4444) && supports_alpha(ExportFormat::Png));
        // A sequence pattern becomes one movie file and back; the channels
        // follow the format's AE default.
        let mut q = RenderQueue::default();
        let id = q.add(&comp_info("/comps/main", "Main"), Path::new("/r"));
        let item = q.item_mut(id).unwrap();
        assert_eq!(item.outputs[0].bit_rate_mbps, DEFAULT_BIT_RATE_MBPS);
        let steps = [
            (ExportFormat::H264, "/r/Main/Main.mp4", Channels::Rgb),
            (
                ExportFormat::ProRes4444,
                "/r/Main/Main.mov",
                Channels::RgbAlpha,
            ),
            (ExportFormat::ProRes, "/r/Main/Main.mov", Channels::Rgb),
            (ExportFormat::Tiff, "/r/Main/Main_[####].tif", Channels::Rgb),
            (ExportFormat::Hevc, "/r/Main/Main.mp4", Channels::Rgb),
        ];
        for (format, output, channels) in steps {
            item.outputs[0].set_format(format);
            assert_eq!(
                PathBuf::from(&item.outputs[0].output),
                PathBuf::from(output),
                "{format:?}"
            );
            assert_eq!(item.outputs[0].channels, channels, "{format:?}");
        }
        assert_eq!(without_frame_run("shot_####_v2"), "shot__v2");
        assert_eq!(without_frame_run("f[###]"), "f");
        assert_eq!(without_frame_run("####"), "output");
        assert_eq!(
            output_path(Path::new("/r/out/"), ExportFormat::ProRes4444, "Comp 1").unwrap(),
            Path::new("/r/out/Comp 1.mov")
        );
    }

    #[test]
    fn reserves_cpu_capacity_for_other_applications() {
        let mut prefs = bae_prefs::Preferences::default();
        prefs.set("memory_cpu.reserved_cpu_power_percent", 25);
        assert_eq!(render_threads(&prefs, 16), 12);
        assert_eq!(render_threads(&prefs, 1), 1);
        prefs.set("memory_cpu.enable_multi_frame_rendering", false);
        assert_eq!(render_threads(&prefs, 16), 1);
    }

    #[test]
    fn output_module_maps_to_export_settings() {
        let module = |format, channels| QueueOutput {
            channels,
            bit_rate_mbps: 12.5,
            ..QueueOutput::new(format, "/r/x".into(), Default::default())
        };
        let map = |m: &QueueOutput| {
            export_settings(
                m,
                PathBuf::from("/r/x"),
                Some(1),
                Some(FrameRate::FPS_30.frame_to_time(12)),
            )
        };
        let s = |format, channels| map(&module(format, channels));
        let png = s(ExportFormat::Png, Channels::RgbAlpha);
        assert_eq!(png.audio_block, FrameRate::FPS_30.frame_to_time(12));
        assert_eq!((png.threads, png.frames_in_flight), (Some(1), 1));
        assert_eq!((png.alpha, png.bit_rate), (ExportAlpha::Straight, None));
        assert_eq!(
            s(ExportFormat::Png, Channels::Rgb).alpha,
            ExportAlpha::Background
        );
        // Bitrate Encoding: CBR where the format has the option.
        let constant = |format| {
            let mut module = module(format, Channels::Rgb);
            module.constant_bit_rate = true;
            (module.plain(), map(&module).constant_bit_rate)
        };
        assert!(!s(ExportFormat::H264, Channels::Rgb).constant_bit_rate);
        assert_eq!(constant(ExportFormat::H264), (false, true));
        assert_eq!(constant(ExportFormat::Hevc), (false, true));
        assert_eq!(constant(ExportFormat::QuickTimeH264), (true, false));
        assert_eq!(constant(ExportFormat::Png), (true, false));
        // H.264 has no alpha: RGB over the background whatever is asked.
        let h264 = s(ExportFormat::H264, Channels::RgbAlpha);
        assert_eq!(
            (h264.alpha, h264.bit_rate),
            (ExportAlpha::Background, Some(12_500_000))
        );
        // AE's Color: Premultiplied (Matted) unless Straight is picked; PNG
        // alpha is always straight, OpenEXR's premultiplied.
        let p4444 = s(ExportFormat::ProRes4444, Channels::RgbAlpha);
        assert_eq!(
            (p4444.alpha, p4444.bit_rate),
            (ExportAlpha::Premultiplied, None)
        );
        let mut straight = module(ExportFormat::QuickTimeAnimation, Channels::RgbAlpha);
        straight.straight = true;
        assert_eq!(map(&straight).alpha, ExportAlpha::Straight);
        // Only ProRes 4444 with premultiplied alpha is told of.
        for format in FORMATS.iter().copied() {
            let deep = matches!(
                format,
                ExportFormat::ProRes4444 | ExportFormat::ProRes4444Xq
            );
            assert_eq!(read_as_straight(format, Channels::RgbAlpha, false), deep);
            assert!(!read_as_straight(format, Channels::RgbAlpha, true));
            assert!(!read_as_straight(format, Channels::Rgb, false));
        }
        let mut exr = module(ExportFormat::Exr, Channels::RgbAlpha);
        exr.straight = true;
        assert_eq!(map(&exr).alpha, ExportAlpha::Premultiplied);
        // RGB with Straight colour: unmatted; Alpha: the alpha as grey.
        let mut unmatted = module(ExportFormat::Tiff, Channels::Rgb);
        unmatted.straight = true;
        assert_eq!(map(&unmatted).alpha, ExportAlpha::Unmatted);
        assert_eq!(
            s(ExportFormat::Png, Channels::Alpha).alpha,
            ExportAlpha::AlphaOnly
        );
        // Depth, compression and Starting #.
        let png = s(ExportFormat::Png, Channels::Rgb);
        assert_eq!(
            (png.bits, png.compression, png.start_number),
            (Some(8), None, None)
        );
        let mut deep = module(ExportFormat::Tiff, Channels::Rgb);
        (deep.bits, deep.compression, deep.start_number) = (16, Some("lzw".into()), Some(101));
        let deep = map(&deep);
        assert_eq!(
            (deep.bits, deep.compression.as_deref(), deep.start_number),
            (Some(16), Some("lzw"), Some(101))
        );
        let exr = s(ExportFormat::Exr, Channels::Rgb);
        assert_eq!(
            (exr.bits, exr.compression.as_deref()),
            (Some(16), Some("piz"))
        );
        // Movies have no Starting #.
        let mut movie = module(ExportFormat::H264, Channels::Rgb);
        movie.start_number = Some(5);
        assert_eq!(map(&movie).start_number, None);
        assert_eq!(map(&movie).bits, None);
        // HEVC: Main (8) or Main 10, with the target bit rate.
        for format in [ExportFormat::Hevc, ExportFormat::QuickTimeHevc] {
            let mut hevc = module(format, Channels::Rgb);
            hevc.bit_rate_mbps = 70.0;
            assert_eq!(map(&hevc).bits, Some(8));
            hevc.bits = 10;
            let hevc = map(&hevc);
            assert_eq!((hevc.bits, hevc.bit_rate), (Some(10), Some(70_000_000)));
        }
    }

    /// The same queued jobs use the system encoders on both desktops.
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn renders_available_movies() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let mut scene = bae_render::fixture::SceneBuilder::new();
        let comp = scene
            .comp("main", 320, 240, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let stage = Project::from_stage(scene.into_stage()).stage;
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let formats: Vec<_> = [
            ExportFormat::H264,
            ExportFormat::ProRes4444,
            ExportFormat::ProRes422,
            #[cfg(any(windows, target_os = "macos"))]
            ExportFormat::QuickTimeH264,
            #[cfg(any(windows, target_os = "macos"))]
            ExportFormat::QuickTimeHevc,
            ExportFormat::Hevc,
        ]
        .into_iter()
        .filter(|&format| format_available(format))
        .collect();
        if formats.is_empty() {
            eprintln!("SKIP: no system movie encoder");
            return;
        }
        for &format in &formats {
            let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let item = q.item_mut(id).unwrap();
            item.outputs[0].set_format(format);
            item.outputs[0].output = dir
                .path()
                .join(format!("m_{}.{}", format.name(), format.extension()))
                .to_string_lossy()
                .into_owned();
            (item.start, item.end) = (0, 9);
        }
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            let status = render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
            assert!(
                matches!(status, ItemStatus::Done { .. }),
                "{:?}: {status:?}",
                job.outputs[0].format
            );
        }
        for format in formats {
            let file = dir
                .path()
                .join(format!("m_{}.{}", format.name(), format.extension()));
            let len = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
            assert!(len > 0, "{} not written", file.display());
        }
    }

    /// JPEG Sequence: RGB over the background, the quality of JPEG Options.
    #[test]
    fn jpeg_sequences_are_written() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let queue = SharedRenderQueue::default();
        {
            let mut q = queue.lock();
            for (name, quality) in [("high", None), ("low", Some("q1"))] {
                let id = q.add_with_format(&info, dir.path(), ExportFormat::Jpeg);
                let item = q.item_mut(id).unwrap();
                (item.start, item.end) = (0, 1);
                let module = &mut item.outputs[0];
                assert_eq!(module.channels, Channels::Rgb);
                assert!(module.output.ends_with("_[####].jpg"), "{}", module.output);
                module.output = dir
                    .path()
                    .join(format!("{name}_[####].jpg"))
                    .to_string_lossy()
                    .into();
                module.compression = quality.map(str::to_owned);
            }
            // What is left of another format's options is not a quality.
            let stale = &mut q.items[0].outputs[0];
            stale.compression = Some("lzw".into());
            assert_eq!(
                export_settings(stale, "a.jpg".into(), None, None).compression,
                None
            );
            assert!(q.begin());
        }
        let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
        run_worker(
            &queue,
            &snapshot,
            gpu,
            &[],
            None,
            AnimEvaluator::new(None),
            None,
        );
        for item in queue.lock().items() {
            assert!(
                matches!(item.status, ItemStatus::Done { files: 2, .. }),
                "{:?}",
                item.status
            );
        }
        let read = |name: &str| std::fs::read(dir.path().join(name)).unwrap();
        for name in ["high_0000.jpg", "high_0001.jpg", "low_0001.jpg"] {
            assert_eq!(read(name)[..3], [0xFF, 0xD8, 0xFF], "{name}");
        }
        assert!(read("low_0001.jpg").len() <= read("high_0001.jpg").len());
        let mut source = bae_media::MediaFormats::builtin()
            .open(&dir.path().join("high_0000.jpg"), &Default::default())
            .unwrap();
        let frame = source.decode_cpu(&bae_media::FrameRequest::new(0)).unwrap();
        assert_eq!((frame.width, frame.height), (info.width, info.height));
    }

    /// #225: a new PNG item writes RGB (opaque, transparent areas over the
    /// comp background) like AE; RGB + Alpha keeps them transparent.
    #[test]
    fn png_defaults_to_rgb_and_rgb_alpha_keeps_transparency() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        for (name, channels) in [("rgb", None), ("alpha", Some(Channels::RgbAlpha))] {
            let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let item = q.item_mut(id).unwrap();
            assert_eq!(
                (item.outputs[0].format, item.outputs[0].channels),
                (ExportFormat::Png, Channels::Rgb)
            );
            if let Some(c) = channels {
                item.outputs[0].channels = c;
            }
            item.outputs[0].output = dir
                .path()
                .join(format!("{name}.png"))
                .to_string_lossy()
                .into_owned();
            (item.start, item.end) = (0, 0);
        }
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
        }
        // The fixture's solid covers the top-left 10×10 of a 40×24 comp; the
        // bottom-right corner is empty.
        let corner = |file: &str| {
            let (w, h, px) = bae_render::png_out::read_rgba8(&dir.path().join(file)).unwrap();
            let i = (((h - 1) * w + (w - 1)) * 4) as usize;
            px[i..i + 4].to_vec()
        };
        assert_eq!(corner("rgb.png"), [0, 0, 0, 255], "RGB: over black");
        assert_eq!(corner("alpha.png")[3], 0, "RGB + Alpha: transparent");
    }

    /// Bitrate Encoding reaches the encoder: a picture that stands still,
    /// rendered through the queue, is a small movie as VBR, 1 pass and has
    /// the whole rate as CBR.
    #[cfg(target_vendor = "apple")]
    #[test]
    fn bitrate_encoding_is_what_gets_written() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        // Macs without a constant bit rate in their encoder cap the rate
        // instead: nothing to tell apart here.
        let mut probe = bae_media::EncodeSettings::new(
            dir.path().join("probe.mp4"),
            bae_media::VideoCodec::H264,
            640,
            360,
            FrameRate::FPS_30,
        );
        (probe.bit_rate, probe.constant_bit_rate) = (Some(4_000_000), true);
        let encoder = bae_media::MediaEncoders::builtin().create(&probe).unwrap();
        let constant = encoder.settings().constant_bit_rate;
        encoder.abort();
        if !constant {
            eprintln!("SKIP: no constant bit rate in this H.264 encoder");
            return;
        }
        let mut b = bae_render::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 640, 360, FrameRate::FPS_30, Time::from_seconds(3.0))
            .unwrap();
        b.solid_layer(
            &comp,
            "red",
            [1.0, 0.0, 0.0, 1.0],
            [320, 180],
            [160.0, 90.0],
        )
        .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        for (name, constant) in [("vbr.mp4", false), ("cbr.mp4", true)] {
            let id = q.add_with_format(&info, dir.path(), ExportFormat::H264);
            let module = &mut q.item_mut(id).unwrap().outputs[0];
            module.output = dir.path().join(name).to_string_lossy().into_owned();
            (module.bit_rate_mbps, module.constant_bit_rate) = (4.0, constant);
        }
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            let status = render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
            assert!(matches!(status, ItemStatus::Done { .. }), "{status:?}");
        }
        let bytes = |name: &str| std::fs::metadata(dir.path().join(name)).unwrap().len();
        let (variable, constant) = (bytes("vbr.mp4"), bytes("cbr.mp4"));
        // Three seconds at 4 Mbps are 1.5 MB; the encoder starts below it.
        assert!(
            variable < 150_000 && (750_000..2_000_000).contains(&constant),
            "VBR {variable} bytes, CBR {constant} bytes"
        );
    }

    /// Output Module Channels, Depth, Color, Starting # and the TIFF / EXR
    /// options are what gets written: a half-transparent red solid rendered
    /// through the queue, read back from the files.
    #[test]
    fn output_module_options_are_written() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let mut b = bae_render::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 40, 24, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let solid = b
            .solid_layer(&comp, "red", [1.0, 0.0, 0.0, 1.0], [10, 10], [0.0, 0.0])
            .unwrap();
        b.set(&solid, "transform:opacity", Value::Float(50.0))
            .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let mut add = |name: &str, format, last: i64, set: &dyn Fn(&mut QueueOutput)| {
            let id = q.add_with_format(&info, dir.path(), format);
            let item = q.item_mut(id).unwrap();
            item.outputs[0].output = dir.path().join(name).to_string_lossy().into_owned();
            set(&mut item.outputs[0]);
            (item.start, item.end) = (0, last);
        };
        add("deep_[####].png", ExportFormat::Png, 1, &|m| {
            (m.bits, m.start_number) = (16, Some(100));
        });
        add("alpha.png", ExportFormat::Png, 0, &|m| {
            m.channels = Channels::Alpha
        });
        add("unmatted.tif", ExportFormat::Tiff, 0, &|m| {
            (m.straight, m.compression) = (true, Some("lzw".into()));
        });
        add("matted.tga", ExportFormat::Targa, 0, &|m| {
            (m.channels, m.compression) = (Channels::RgbAlpha, Some("rle".into()));
        });
        add("float.tif", ExportFormat::Tiff, 0, &|m| {
            (m.channels, m.bits) = (Channels::RgbAlpha, 32);
        });
        add("plain.exr", ExportFormat::Exr, 0, &|_| {});
        add("dwaa.exr", ExportFormat::Exr, 0, &|m| {
            (m.channels, m.bits, m.compression) = (Channels::RgbAlpha, 32, Some("dwaa".into()));
        });
        add("premul.mov", ExportFormat::QuickTimeAnimation, 0, &|m| {
            m.channels = Channels::RgbAlpha;
        });
        add("straight.mov", ExportFormat::QuickTimeAnimation, 0, &|m| {
            (m.channels, m.straight) = (Channels::RgbAlpha, true);
        });
        add("alpha.mov", ExportFormat::QuickTimeAnimation, 0, &|m| {
            m.channels = Channels::Alpha;
        });
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            let status = render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
            assert!(matches!(status, ItemStatus::Done { .. }), "{status:?}");
        }
        let file = |name: &str| dir.path().join(name);
        let bytes = |name: &str| std::fs::read(file(name)).unwrap();
        let decode = |name: &str| {
            let formats = bae_media::MediaFormats::from_formats(bae_media::builtin_formats());
            let mut source = formats
                .open(&file(name), &bae_media::OpenOptions::default())
                .unwrap();
            source.decode_cpu(&bae_media::FrameRequest::new(0)).unwrap()
        };
        let near = |got: [f32; 4], want: [f32; 4], what: &str| {
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.02),
                "{what}: {got:?}, want {want:?}"
            );
        };
        // Trillions of Colors, numbered from Starting # 100.
        let png = bytes("deep_0100.png");
        assert_eq!((png[24], png[25]), (16, 2), "16-bit RGB");
        assert!(file("deep_0101.png").exists() && !file("deep_0000.png").exists());
        // RGB, Premultiplied (Matted): over the black background.
        near(
            decode("deep_0100.png").pixel_f32(2, 2),
            [0.5, 0.0, 0.0, 1.0],
            "matted",
        );
        // Alpha: the alpha channel as grey.
        let alpha = bytes("alpha.png");
        assert_eq!((alpha[24], alpha[25]), (8, 2));
        near(
            decode("alpha.png").pixel_f32(2, 2),
            [0.5, 0.5, 0.5, 1.0],
            "alpha",
        );
        near(
            decode("alpha.png").pixel_f32(30, 20),
            [0.0, 0.0, 0.0, 1.0],
            "no alpha",
        );
        // RGB, Straight (Unmatted): the full colour; LZW.
        let tif = bytes("unmatted.tif");
        assert_eq!(tiff_tag(&tif, 259), Some(5), "LZW");
        near(
            decode("unmatted.tif").pixel_f32(2, 2),
            [1.0, 0.0, 0.0, 1.0],
            "unmatted",
        );
        // Targa: 32 bits, run-length coded, the first row at the top.
        let tga = bytes("matted.tga");
        assert_eq!((tga[2], tga[16], tga[17]), (10, 32, 0x28));
        near(
            decode("matted.tga").pixel_f32(2, 2),
            [0.5, 0.0, 0.0, 0.5],
            "targa",
        );
        // Floating Point+, premultiplied (associated) alpha, uncompressed.
        let tif = bytes("float.tif");
        assert_eq!(
            (
                tiff_tag(&tif, 258),
                tiff_tag(&tif, 339),
                tiff_tag(&tif, 338)
            ),
            (Some(32), Some(3), Some(1))
        );
        assert_eq!(tiff_tag(&tif, 259), Some(1));
        // OpenEXR: Piz and half float by default; DWAA and 32-bit float.
        let exr = bytes("plain.exr");
        assert_eq!(exr_attr(&exr, "compression"), Some(&[4u8][..]));
        assert_eq!(exr_channel_type(&exr), Some(1));
        let exr = bytes("dwaa.exr");
        assert_eq!(exr_attr(&exr, "compression"), Some(&[8u8][..]));
        assert_eq!(exr_channel_type(&exr), Some(2));
        near(
            decode("dwaa.exr").pixel_f32(2, 2),
            [0.5, 0.0, 0.0, 0.5],
            "exr",
        );
        // QuickTime Animation: premultiplied by default, straight on request;
        // Alpha Only writes the alpha as grey.
        assert!(
            decode("premul.mov").pixel_f32(2, 2)[0] < 0.6,
            "premultiplied"
        );
        assert!(decode("straight.mov").pixel_f32(2, 2)[0] > 0.95, "straight");
        near(
            decode("alpha.mov").pixel_f32(2, 2)[..3]
                .try_into()
                .map(|[r, g, b]: [f32; 3]| [r, g, b, 1.0])
                .unwrap(),
            [0.5, 0.5, 0.5, 1.0],
            "alpha movie",
        );
    }

    /// Output Module Resize (High and Low) and Crop (taking pixels off and
    /// adding transparent ones), rendered and read back.
    #[test]
    fn output_module_resize_and_crop_are_written() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let mut b = bae_render::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 40, 24, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        // Red on the left half, blue on the right.
        b.solid_layer(&comp, "red", [1.0, 0.0, 0.0, 1.0], [20, 24], [0.0, 0.0])
            .unwrap();
        b.solid_layer(&comp, "blue", [0.0, 0.0, 1.0, 1.0], [20, 24], [20.0, 0.0])
            .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let mut add = |name: &str, geometry: OutputGeometry| {
            let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let item = q.item_mut(id).unwrap();
            let m = &mut item.outputs[0];
            m.output = dir.path().join(name).to_string_lossy().into_owned();
            m.channels = Channels::RgbAlpha;
            m.geometry = geometry;
            (item.start, item.end) = (0, 0);
        };
        let resize = |high_quality| OutputGeometry {
            resize: true,
            size: Some([20, 12]),
            high_quality,
            ..OutputGeometry::default()
        };
        let crop = |edges| OutputGeometry {
            crop: true,
            edges,
            ..OutputGeometry::default()
        };
        add("high.png", resize(true));
        add("low.png", resize(false));
        add("crop.png", crop([4, 20, 0, 0]));
        add("grow.png", crop([-2, -3, 0, 0]));
        add(
            "both.png",
            OutputGeometry {
                crop: true,
                edges: [0, 10, 0, 0],
                ..resize(true)
            },
        );
        // Off: the values stay but nothing changes.
        add(
            "off.png",
            OutputGeometry {
                resize: false,
                crop: false,
                edges: [5; 4],
                ..resize(true)
            },
        );
        add("grid.png", OutputGeometry::default());
        let last = q.items.last_mut().unwrap();
        last.resolution = QueueResolution::Custom([3, 2]);
        last.depth = Some(32);
        assert_eq!(last.resolution.size([1, 1], &info), [14, 12]);
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            let status = render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
            assert!(matches!(status, ItemStatus::Done { .. }), "{status:?}");
        }
        let decode = |name: &str| {
            let formats = bae_media::MediaFormats::from_formats(bae_media::builtin_formats());
            let mut source = formats
                .open(&dir.path().join(name), &bae_media::OpenOptions::default())
                .unwrap();
            source.decode_cpu(&bae_media::FrameRequest::new(0)).unwrap()
        };
        let near = |got: [f32; 4], want: [f32; 4], what: &str| {
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.02),
                "{what}: {got:?}, want {want:?}"
            );
        };
        const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
        const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
        for name in ["high.png", "low.png"] {
            let f = decode(name);
            assert_eq!((f.width, f.height), (20, 12), "{name}");
            near(f.pixel_f32(2, 6), RED, name);
            near(f.pixel_f32(17, 6), BLUE, name);
            // The halves meet half way, softened by the filter.
            let [r, _, b, _] = f.pixel_f32(9, 6);
            assert!(r > 0.5 && b < 0.5, "{name}: {r} {b}");
        }
        let f = decode("crop.png");
        assert_eq!((f.width, f.height), (20, 20));
        near(f.pixel_f32(0, 0), BLUE, "crop");
        near(f.pixel_f32(19, 19), BLUE, "crop");
        let f = decode("grow.png");
        assert_eq!((f.width, f.height), (43, 26));
        assert_eq!(f.pixel_f32(1, 1)[3], 0.0, "added pixels are transparent");
        near(f.pixel_f32(3, 2), RED, "grow");
        near(f.pixel_f32(42, 25), BLUE, "grow");
        let f = decode("both.png");
        assert_eq!((f.width, f.height), (10, 12));
        near(f.pixel_f32(3, 6), BLUE, "resized, then cropped");
        let f = decode("grid.png");
        assert_eq!((f.width, f.height), (14, 12));
        near(f.pixel_f32(1, 4), RED, "rectangular cells");
        near(f.pixel_f32(10, 4), BLUE, "rectangular cells");
        let f = decode("off.png");
        assert_eq!((f.width, f.height), (40, 24));
    }

    #[test]
    fn final_size_is_resized_then_cropped() {
        let mut s = bae_render::export::ExportSettings::new(ExportFormat::Png, "a.png");
        assert_eq!(s.final_size([1920, 1080]), Some([1920, 1080]));
        s.resize = Some(bae_render::export::ExportResize {
            size: [960, 540],
            high_quality: true,
        });
        s.crop = [100, 0, 0, -10];
        assert_eq!(s.final_size([1920, 1080]), Some([970, 440]));
        s.crop = [540, 0, 0, 0];
        assert_eq!(s.final_size([1920, 1080]), None);
    }

    /// A new item's output module is AE's Movie Default.
    #[test]
    fn new_items_use_the_h264_15_mbps_template() {
        let mut q = RenderQueue::default();
        let id = q.add(&comp_info("/comps/a", "A"), Path::new("/r"));
        let module = &q.items().iter().find(|i| i.id == id).unwrap().outputs[0];
        if DEFAULT_FORMAT == ExportFormat::H264 {
            assert_eq!(
                om_template(module),
                Some("H.264 - Match Render Settings - 15 Mbps")
            );
            assert!(module.output.ends_with(".mp4"), "{}", module.output);
        }
        assert_eq!(module.audio, QueueAudio::for_format(module.format));
    }

    /// Output Module audio: sample rate, bit depth, channels and Output
    /// Audio, rendered and read back from WAV files and movies.
    #[test]
    fn output_module_audio_is_written() {
        use bae_media::{AudioSource, FileAudio};
        use bae_model::{AuthorId, CommandRegistry};
        use serde_json::json;
        let Some(gpu) = gpu() else { return };
        let dir = tempfile::tempdir().unwrap();
        // 48 kHz stereo: silence, then (0.25, -0.5), then (0.5, -0.25), a
        // frame (1600 samples) each.
        let source = dir.path().join("source.wav");
        let mut wav = bae_media::wav::WavWriter::create(&source, 48_000).unwrap();
        for pair in [[0.0, 0.0], [0.25, -0.5], [0.5, -0.25]] {
            wav.write(&vec![pair; 1600]).unwrap();
        }
        wav.finish().unwrap();
        let (mut stage, comp) = project();
        let mut registry = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut registry);
        let author = AuthorId::new("test:audio").unwrap();
        registry
            .execute(
                &mut stage,
                &author,
                "item.import",
                json!({"files":[{"path":source,"name":"source.wav",
                    "attrs":{"has_audio":{"type":"bool","value":true}}}]}),
            )
            .unwrap();
        let asset = stage
            .children(&PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap())
            .into_iter()
            .find(|p| bae_motion::query::display_name_of(&stage, p) == "source.wav")
            .unwrap();
        registry
            .execute(
                &mut stage,
                &author,
                "layer.create",
                json!({"comp":comp,"source":asset,"kind":"audio"}),
            )
            .unwrap();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let mut add = |name: &str, format, pcm_audio, audio: QueueAudio| {
            let id = q.add_with_format(&info, dir.path(), format);
            let item = q.item_mut(id).unwrap();
            let m = &mut item.outputs[0];
            m.output = dir.path().join(name).to_string_lossy().into_owned();
            m.pcm_audio = pcm_audio;
            m.audio = audio;
            (item.start, item.end) = (1, 2);
        };
        let sound = |output, rate, bits, channels| QueueAudio {
            output,
            rate,
            bits,
            channels,
        };
        use OutputAudio::{Auto, Off, On};
        add(
            "mono8.wav",
            ExportFormat::Wav,
            true,
            sound(On, 22_050, 8, 1),
        );
        add(
            "float.wav",
            ExportFormat::Wav,
            true,
            sound(On, 96_000, 32, 2),
        );
        add(
            "mono16.mov",
            ExportFormat::QuickTimeAnimation,
            true,
            sound(Auto, 44_100, 16, 1),
        );
        add(
            "float.mov",
            ExportFormat::QuickTimeAnimation,
            true,
            sound(Auto, 88_200, 32, 2),
        );
        add(
            "off.mov",
            ExportFormat::QuickTimeAnimation,
            true,
            sound(Off, 48_000, 16, 2),
        );
        #[cfg(target_os = "macos")]
        {
            add(
                "aac.mp4",
                ExportFormat::H264,
                true,
                sound(Auto, 32_000, 16, 1),
            );
            add(
                "pcm.mov",
                ExportFormat::ProRes,
                true,
                sound(Auto, 96_000, 32, 2),
            );
        }
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            let status = render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
            assert!(matches!(status, ItemStatus::Done { .. }), "{status:?}");
        }
        let bytes = |name: &str| std::fs::read(dir.path().join(name)).unwrap();
        let u16_le = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let u32_le = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let near = |got: &[f32], want: &[f32], what: &str| {
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.02),
                "{what}: {got:?}, want {want:?}"
            );
        };
        // 8-bit mono WAV at 22.05 kHz: two frames, left and right mixed.
        let wav = bytes("mono8.wav");
        assert_eq!(
            (
                u16_le(&wav, 20),
                u16_le(&wav, 22),
                u32_le(&wav, 24),
                u16_le(&wav, 34)
            ),
            (1, 1, 22_050, 8)
        );
        assert_eq!(u32_le(&wav, 40), 1470, "1470 one-byte samples");
        let pcm = FileAudio::open(&dir.path().join("mono8.wav"))
            .unwrap()
            .read(0, 4000)
            .unwrap();
        assert_eq!(
            (pcm.sample_rate, pcm.channels, pcm.frames()),
            (22_050, 1, 1470)
        );
        near(&pcm.samples[100..101], &[-0.125], "mono");
        near(&pcm.samples[1400..1401], &[0.125], "mono");
        // 32-bit float stereo WAV at 96 kHz.
        let wav = bytes("float.wav");
        assert_eq!(
            (
                u16_le(&wav, 20),
                u16_le(&wav, 22),
                u32_le(&wav, 24),
                u16_le(&wav, 34)
            ),
            (3, 2, 96_000, 32)
        );
        let pcm = FileAudio::open(&dir.path().join("float.wav"))
            .unwrap()
            .read(0, 20_000)
            .unwrap();
        assert_eq!(
            (pcm.sample_rate, pcm.channels, pcm.frames()),
            (96_000, 2, 6400)
        );
        near(&pcm.samples[200..202], &[0.25, -0.5], "float");
        near(&pcm.samples[12_600..12_602], &[0.5, -0.25], "float");
        // QuickTime Animation: the lpcm sound description.
        let lpcm = |name: &str| {
            let b = bytes(name);
            let at = b.windows(4).position(|w| w == b"lpcm")?;
            let be = |i: usize| u32::from_be_bytes(b[at + i..at + i + 4].try_into().unwrap());
            let rate = f64::from_bits(u64::from_be_bytes(b[at + 36..at + 44].try_into().unwrap()));
            Some((rate, be(44), be(52), be(56)))
        };
        // Rate, channels, bits, flags (signed integer or float, packed).
        assert_eq!(lpcm("mono16.mov"), Some((44_100.0, 1, 16, 0xC)));
        assert_eq!(lpcm("float.mov"), Some((88_200.0, 2, 32, 0x9)));
        assert_eq!(lpcm("off.mov"), None, "Output Audio Off");
        #[cfg(target_os = "macos")]
        for (name, rate, channels, codec) in [
            ("aac.mp4", 32_000, 1, "aac"),
            ("pcm.mov", 96_000, 2, "pcm_f32le"),
        ] {
            let source = FileAudio::open(&dir.path().join(name)).unwrap();
            let info = source.info();
            assert_eq!(
                (info.sample_rate, info.channels, info.codec.as_str()),
                (rate, channels, codec),
                "{name}"
            );
        }
    }

    /// Output Audio On writes a silent track for a comp without sound; Auto
    /// none.
    #[test]
    fn output_audio_on_writes_silence() {
        let Some(gpu) = gpu() else { return };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        for (name, output) in [("on.mov", OutputAudio::On), ("auto.mov", OutputAudio::Auto)] {
            let id = q.add_with_format(&info, dir.path(), ExportFormat::QuickTimeAnimation);
            let item = q.item_mut(id).unwrap();
            item.outputs[0].output = dir.path().join(name).to_string_lossy().into_owned();
            item.outputs[0].audio.output = output;
            (item.start, item.end) = (0, 1);
        }
        assert!(q.begin());
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        while let Some(job) = q.take_next(&frames) {
            let status = render_job(
                &mut renderer,
                &mut evaluator,
                &stage,
                &job,
                &mut |_, _| {},
                None,
            )
            .unwrap();
            assert!(matches!(status, ItemStatus::Done { .. }), "{status:?}");
        }
        let has_sound = |name: &str| {
            std::fs::read(dir.path().join(name))
                .unwrap()
                .windows(4)
                .any(|w| w == b"lpcm")
        };
        assert!(has_sound("on.mov"));
        assert!(!has_sound("auto.mov"));
    }

    /// A TIFF tag's first value.
    fn tiff_tag(bytes: &[u8], tag: u16) -> Option<u32> {
        let le = bytes.get(..2)? == b"II";
        let u16_at = |i: usize| {
            let b = [bytes[i], bytes[i + 1]];
            if le {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            }
        };
        let u32_at = |i: usize| {
            let b = [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]];
            if le {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }
        };
        let ifd = u32_at(4) as usize;
        (0..usize::from(u16_at(ifd))).find_map(|e| {
            let at = ifd + 2 + e * 12;
            (u16_at(at) == tag).then(|| {
                let (kind, count) = (u16_at(at + 2), u32_at(at + 4));
                match (kind, count) {
                    (3, 1 | 2) => u32::from(u16_at(at + 8)),
                    (3, _) => u32::from(u16_at(u32_at(at + 8) as usize)),
                    _ => u32_at(at + 8),
                }
            })
        })
    }

    /// An OpenEXR header attribute's value.
    fn exr_attr<'a>(bytes: &'a [u8], name: &str) -> Option<&'a [u8]> {
        let mut i = 8;
        loop {
            let end = i + bytes[i..].iter().position(|&b| b == 0)?;
            if end == i {
                return None;
            }
            let kind_end = end + 1 + bytes[end + 1..].iter().position(|&b| b == 0)?;
            let size = u32::from_le_bytes(bytes[kind_end + 1..kind_end + 5].try_into().ok()?);
            let value = &bytes[kind_end + 5..kind_end + 5 + size as usize];
            if &bytes[i..end] == name.as_bytes() {
                return Some(value);
            }
            i = kind_end + 5 + size as usize;
        }
    }

    /// The pixel type of an OpenEXR file's first channel (1 half, 2 float).
    fn exr_channel_type(bytes: &[u8]) -> Option<u32> {
        let list = exr_attr(bytes, "channels")?;
        let name_end = list.iter().position(|&b| b == 0)?;
        Some(u32::from_le_bytes(
            list[name_end + 1..name_end + 5].try_into().ok()?,
        ))
    }

    #[test]
    fn start_needs_a_gpu() {
        let queue = SharedRenderQueue::default();
        queue
            .lock()
            .add(&comp_info("/comps/main", "Main"), Path::new("/x"));
        let error = start(&queue, &Stage::new(), &Resources::new()).unwrap_err();
        assert!(error.contains("GPU"), "{error}");
        assert!(!queue.lock().is_running());
    }

    /// A small animated comp (the stage goes through a snapshot like the
    /// panel's).
    fn project() -> (Stage, PrimPath) {
        let mut b = bae_render::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 40, 24, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let solid = b
            .solid_layer(&comp, "red", [1.0, 0.0, 0.0, 1.0], [10, 10], [0.0, 0.0])
            .unwrap();
        b.key(
            &solid,
            "transform:position",
            Time::ZERO,
            Value::Vec3([5.0, 5.0, 0.0]),
        )
        .unwrap();
        b.key(
            &solid,
            "transform:position",
            Time::ONE_SECOND,
            Value::Vec3([35.0, 19.0, 0.0]),
        )
        .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;
        (stage, comp)
    }

    fn gpu() -> Option<Arc<GpuContext>> {
        bae_gpu::testing::shared_context()
    }

    /// A GPU that no longer draws (lost here; on macOS also one that ignores
    /// the process's work after a GPU timeout): the render fails and says
    /// why, instead of writing black frames and reporting Done. The device
    /// is lost in a child process, as the other tests share this one's.
    #[test]
    fn a_render_on_a_gpu_that_no_longer_draws_fails() {
        const CHILD: &str = "BAE_RENDER_QUEUE_LOST_GPU";
        let Some(gpu) = gpu() else { return };
        assert!(gpu_runs_work(&gpu));
        if std::env::var_os(CHILD).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "render_queue::tests::a_render_on_a_gpu_that_no_longer_draws_fails",
                    "--exact",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let mut q = RenderQueue::default();
        let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
        let item = q.item_mut(id).unwrap();
        item.outputs[0].output = dir.path().join("f_####.png").to_string_lossy().into();
        (item.start, item.end) = (0, 1);
        assert!(q.begin());
        let frames =
            |c: &PrimPath| bae_motion::query::comp_info(&stage, c).map(|i| i.frame_count());
        let job = q.take_next(&frames).unwrap();
        let mut renderer = Renderer::new(gpu.clone());
        gpu.simulate_device_loss();
        assert!(!gpu_runs_work(&gpu));
        let error = render_job(
            &mut renderer,
            &mut AnimEvaluator::new(None),
            &stage,
            &job,
            &mut |_, _| {},
            None,
        )
        .unwrap_err();
        assert!(error.to_string().contains("GPU stopped drawing"), "{error}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// One system event for the whole render, including a failed item before
    /// a successful one. Stopping a render and disabling the preference stay silent.
    #[test]
    fn render_sound_follows_the_batch_outcome() {
        // Launch recording is process-wide. Other tests can finish a render
        // (including after is_running becomes false) or drain the same list.
        const CHILD: &str = "BAE_TEST_QUEUE_SOUND";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "render_queue::tests::render_sound_follows_the_batch_outcome",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&result.stdout);
            assert!(
                result.status.success() && stdout.contains("1 passed"),
                "{stdout}{}",
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        let Some(gpu) = gpu() else {
            return;
        };
        bae_platform::record_launches();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
        for (fail, stop, sound) in [
            (true, false, true),
            (false, false, true),
            (false, true, true),
            (true, false, false),
            (false, false, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let queue = SharedRenderQueue::default();
            let first = {
                let mut q = queue.lock();
                let mut add = |name: &str| {
                    let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
                    let item = q.item_mut(id).unwrap();
                    item.outputs[0].output = dir.path().join(name).to_string_lossy().into();
                    (item.start, item.end) = (0, 1);
                    id
                };
                if fail {
                    std::fs::write(dir.path().join("blocker"), b"x").unwrap();
                }
                let id = add(if fail {
                    "blocker/f_####.png"
                } else {
                    "f_####.png"
                });
                if !stop {
                    add("next_####.png");
                }
                q.sound_when_done = sound;
                assert!(q.begin());
                if stop {
                    q.cancel(id);
                }
                id
            };
            bae_platform::take_launches();
            run_worker(
                &queue,
                &snapshot,
                gpu.clone(),
                &[],
                None,
                AnimEvaluator::new(None),
                None,
            );
            let mut q = queue.lock();
            assert_eq!(
                matches!(q.item_mut(first).unwrap().status, ItemStatus::Failed(_)),
                fail
            );
            let launches = bae_platform::take_launches();
            assert_eq!(
                launches.len(),
                usize::from(sound && !stop),
                "render sound count, fail={fail} stop={stop} sound={sound}"
            );
            if sound && !stop {
                use bae_platform::{Launch, RenderSound};
                let expected = if fail {
                    RenderSound::Error
                } else {
                    RenderSound::Complete
                };
                assert_eq!(launches, [Launch::Sound(expected)]);
            }
        }
    }

    /// The worker renders every queued item in order (PNG and TIFF), with
    /// progress; stopped and failing items end canceled / failed without
    /// output, and the queue goes idle.
    /// Render asks about the files it would write over, but not about the
    /// one the save dialog asked about; one render never writes a file twice,
    /// while two parts of one sequence are fine.
    #[test]
    fn files_that_are_there_are_asked_about() {
        use crate::dialogs::replace_files::question;
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let at = |name: &str| dir.path().join(name);
        for name in ["a.mov", "f_0002.png", "f_0003.png", "f_0040.png"] {
            std::fs::write(at(name), b"x").unwrap();
        }
        let mut q = RenderQueue::default();
        let movie = q.add_with_format(&info, dir.path(), ExportFormat::ProRes);
        let existing = |q: &RenderQueue| q.existing_files(&stage);
        assert_eq!(existing(&q), Vec::<PathBuf>::new(), "a new file");
        q.item_mut(movie).unwrap().outputs[0].output = at("a.mov").to_string_lossy().into();
        assert_eq!(existing(&q), [at("a.mov")]);
        let text = question(&existing(&q), zh);
        assert_eq!(
            text,
            format!("文件“{}”已存在。是否覆盖？", at("a.mov").display())
        );

        let sequence = q.add_with_format(&info, dir.path(), ExportFormat::Png);
        let item = q.item_mut(sequence).unwrap();
        item.outputs[0].output = at("f_[####].png").to_string_lossy().into();
        assert_eq!(
            existing(&q),
            [at("a.mov"), at("f_0002.png"), at("f_0003.png")]
        );
        assert!(question(&existing(&q), zh).ends_with("和另外 2 个文件已存在。是否覆盖？"));
        assert!(question(&existing(&q)[..2], zh).ends_with("和另外 1 个文件已存在。是否覆盖？"));
        // Unchecked items do not render.
        q.item_mut(sequence).unwrap().render = false;
        // Picked in the save dialog, which asked already; for this file only.
        q.item_mut(movie).unwrap().outputs[0].set_picked(&at("a.mov"));
        assert!(existing(&q).is_empty());
        std::fs::write(at("b.mov"), b"x").unwrap();
        q.item_mut(movie).unwrap().outputs[0].output = at("b.mov").to_string_lossy().into();
        assert_eq!(existing(&q), [at("b.mov")]);

        let writes = |id: u64, q: &mut RenderQueue, range| {
            let output = q.item_mut(id).unwrap().outputs[0].clone();
            let frames = Frames::of(info.frame_rate, None, range);
            Written::of(&output, "c", frames).unwrap()
        };
        let first = writes(sequence, &mut q, (0, 9));
        assert!(first.meets(&writes(sequence, &mut q, (9, 12))));
        assert!(!first.meets(&writes(sequence, &mut q, (10, 29))));
        let movies = [(0, 9), (10, 29)].map(|r| writes(movie, &mut q, r));
        assert!(movies[0].meets(&movies[1]) && !movies[0].meets(&first));
    }

    /// Use this frame rate: which frames AE 26.2.1 wrote (their number, the
    /// first one's number and the time they show).
    #[test]
    fn another_frame_rate_takes_the_frames_ae_takes() {
        let fps = FrameRate::from_fps;
        for (comp, rate, (start, end), first, count) in [
            (29.97, 30.0, (0, 89), 0, 91),
            (29.97, 24.0, (0, 89), 0, 73),
            (30.0, 25.0, (0, 89), 0, 75),
            (30.0, 24.0, (0, 9), 0, 8),
            (30.0, 24.0, (5, 14), 4, 8),
            (30.0, 29.97, (0, 89), 0, 90),
            (30.0, 60.0, (7, 17), 14, 22),
            (25.0, 30.0, (3, 22), 3, 24),
            (60.0, 24.0, (5, 41), 2, 15),
            (30.0, 12.0, (1, 8), 0, 4),
        ] {
            let frames = Frames::of(fps(comp), Some(fps(rate)), (start, end));
            assert_eq!(
                (frames.first, frames.count),
                (first, count),
                "{comp} to {rate}"
            );
            let times = frames.times();
            assert_eq!(times.len() as i64, count);
            for (i, (number, time)) in times.iter().enumerate() {
                assert_eq!(*number, Some(first + i as i64));
                let want = start as f64 / fps(comp).as_f64() + i as f64 / fps(rate).as_f64();
                assert!((time.as_seconds() - want).abs() < 1e-6);
            }
        }
        // The comp's own rate changes nothing.
        let own = Frames::of(fps(29.97), None, (3, 8));
        assert_eq!(own, Frames::of(fps(29.97), Some(fps(29.97)), (3, 8)));
        assert_eq!((own.first, own.count), (3, 6));
        assert_eq!(own.times()[1].1, fps(29.97).frame_to_time(4));
    }

    #[test]
    fn a_render_at_another_frame_rate() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        assert_eq!(
            (info.frame_rate, info.frame_count()),
            (FrameRate::FPS_30, 30)
        );
        let queue = SharedRenderQueue::default();
        {
            let mut q = queue.lock();
            for (name, format) in [
                ("f_[####].png", ExportFormat::Png),
                ("f.mov", ExportFormat::QuickTimeAnimation),
                ("f.wav", ExportFormat::Wav),
            ] {
                let id = q.add_with_format(&info, dir.path(), format);
                let item = q.item_mut(id).unwrap();
                item.frame_rate = Some(FrameRate::FPS_24);
                item.outputs[0].output = dir.path().join(name).to_string_lossy().into();
                assert_eq!(item.frame_count(), 24);
            }
            assert!(q.begin());
        }
        let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
        run_worker(
            &queue,
            &snapshot,
            gpu,
            &[],
            None,
            AnimEvaluator::new(None),
            None,
        );
        for item in queue.lock().items() {
            assert!(
                matches!(item.status, ItemStatus::Done { .. }),
                "{:?}",
                item.status
            );
        }
        let at = |name: &str| dir.path().join(name);
        assert!(at("f_0023.png").is_file() && !at("f_0024.png").exists());
        let movie = bae_media::MediaFormats::builtin()
            .open(&at("f.mov"), &Default::default())
            .unwrap();
        let video = movie.info().video.as_ref().unwrap();
        assert_eq!(video.frame_count, Some(24));
        assert_eq!(video.frame_rate, Some(FrameRate::FPS_24));
        // One second of stereo sound.
        let wav = std::fs::metadata(at("f.wav")).unwrap().len();
        assert_eq!((wav - 44) % 48_000, 0, "{wav}");
    }

    /// Skip existing files, as AE 26.2.1: a frame whose file is there is left
    /// alone, an empty file too; a movie that is there is an error. Two
    /// renders of one sequence share its frames.
    #[test]
    fn existing_files_are_skipped_and_shared() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let at = |name: &str| dir.path().join(name);
        std::fs::write(at("f_0002.png"), b"old").unwrap();
        std::fs::write(at("f_0005.png"), b"").unwrap();
        std::fs::write(at("m.mov"), b"old").unwrap();
        let queues = [(); 2].map(|()| SharedRenderQueue::default());
        for queue in &queues {
            let mut q = queue.lock();
            for (name, format) in [
                ("f_[####].png", ExportFormat::Png),
                ("m.mov", ExportFormat::QuickTimeAnimation),
            ] {
                let id = q.add_with_format(&info, dir.path(), format);
                let item = q.item_mut(id).unwrap();
                item.skip_existing = true;
                item.outputs[0].output = at(name).to_string_lossy().into();
            }
            assert!(q.existing_files(&stage).is_empty(), "nothing to ask");
            assert!(q.begin());
        }
        std::thread::scope(|scope| {
            for queue in &queues {
                let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
                let gpu = gpu.clone();
                scope.spawn(move || {
                    let evaluator = AnimEvaluator::new(None);
                    run_worker(queue, &snapshot, gpu, &[], None, evaluator, None);
                });
            }
        });
        let mut written = 0;
        for queue in &queues {
            let q = queue.lock();
            match &q.items()[0].status {
                ItemStatus::Done { files, first, .. } => {
                    written += files;
                    assert!(first.is_file(), "{first:?}");
                }
                other => panic!("{other:?}"),
            }
            assert!(
                matches!(&q.items()[1].status, ItemStatus::Failed(m) if m.contains("m.mov")),
                "{:?}",
                q.items()[1].status
            );
        }
        assert_eq!(written, 28, "each frame once");
        // What a render of its own writes.
        let queue = SharedRenderQueue::default();
        {
            let mut q = queue.lock();
            let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            q.item_mut(id).unwrap().outputs[0].output =
                at("own_[####].png").to_string_lossy().into();
            assert!(q.begin());
        }
        let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
        let evaluator = AnimEvaluator::new(None);
        run_worker(&queue, &snapshot, gpu.clone(), &[], None, evaluator, None);
        let own = |n: i32| std::fs::read(at(&format!("own_{n:04}.png"))).unwrap();
        assert_ne!(own(0), own(29), "the picture moves");
        for n in 0..30 {
            let bytes = std::fs::read(at(&format!("f_{n:04}.png")))
                .unwrap_or_else(|e| panic!("frame {n}: {e}"));
            match n {
                2 => assert_eq!(bytes, b"old"),
                5 => assert!(bytes.is_empty()),
                _ => assert!(bytes == own(n), "frame {n} shows another one"),
            }
        }
        assert_eq!(std::fs::read(at("m.mov")).unwrap(), b"old");
        // Starting # goes with the frame: the second of 7, 8, 9 is there.
        std::fs::write(at("s_0008.png"), b"old").unwrap();
        let queue = SharedRenderQueue::default();
        {
            let mut q = queue.lock();
            let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let item = q.item_mut(id).unwrap();
            (item.start, item.end, item.skip_existing) = (0, 2, true);
            item.outputs[0].output = at("s_[####].png").to_string_lossy().into();
            item.outputs[0].start_number = Some(7);
            assert!(q.begin());
        }
        let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
        let evaluator = AnimEvaluator::new(None);
        run_worker(&queue, &snapshot, gpu, &[], None, evaluator, None);
        assert!(matches!(
            queue.lock().items()[0].status,
            ItemStatus::Done { files: 2, .. }
        ));
        assert_eq!(std::fs::read(at("s_0008.png")).unwrap(), b"old");
        assert!(at("s_0007.png").is_file() && at("s_0009.png").is_file());
        assert!(!at("s_0010.png").exists() && !at("s_0000.png").exists());
    }

    #[test]
    fn a_render_does_not_write_the_same_file_twice() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let queue = SharedRenderQueue::default();
        {
            let mut q = queue.lock();
            for range in [(0, 1), (1, 2), (3, 4)] {
                let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
                let item = q.item_mut(id).unwrap();
                (item.start, item.end) = range;
                item.outputs[0].output = dir.path().join("f_[####].png").to_string_lossy().into();
            }
            assert!(q.begin());
        }
        let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
        run_worker(
            &queue,
            &snapshot,
            gpu,
            &[],
            None,
            AnimEvaluator::new(None),
            None,
        );
        let q = queue.lock();
        let [a, b, c] = q.items() else {
            panic!("three items");
        };
        assert!(matches!(a.status, ItemStatus::Done { files: 2, .. }));
        assert!(
            matches!(&b.status, ItemStatus::Failed(m) if m.contains("f_[####].png")),
            "{:?}",
            b.status
        );
        assert!(matches!(c.status, ItemStatus::Done { files: 2, .. }));
    }

    /// A sequence with a frame that cannot be read stops the render there
    /// and says which; one with a frame that is not there renders colour bars
    /// for it and is done with a warning (AE).
    #[test]
    fn unreadable_footage_stops_a_render_and_a_gap_does_not() {
        use bae_model::{AuthorId, CommandRegistry};
        use serde_json::json;
        let Some(gpu) = gpu() else {
            return;
        };
        for damaged in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let file = |i| dir.path().join(format!("in_{i:04}.png"));
            for i in 0..6 {
                bae_render::fixture::write_label_png(&file(i), 40, 24, 0.1 * f64::from(i)).unwrap();
            }
            let third = file(3);
            if damaged {
                let png = std::fs::read(&third).unwrap();
                std::fs::write(&third, &png[..png.len() / 2]).unwrap();
            } else {
                std::fs::remove_file(&third).unwrap();
            }
            let (mut stage, comp) = project();
            let mut registry = CommandRegistry::with_builtins();
            bae_motion::register_commands(&mut registry);
            let author = AuthorId::new("test:sequence").unwrap();
            let probed = crate::import::probe(
                std::slice::from_ref(&file(0)),
                &crate::import::ImportDefaults::default(),
            );
            let assets = PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap();
            let before = stage.children(&assets);
            registry
                .execute(
                    &mut stage,
                    &author,
                    "item.import",
                    json!({"files": probed.files}),
                )
                .unwrap();
            let asset = stage
                .children(&assets)
                .into_iter()
                .find(|p| !before.contains(p))
                .unwrap();
            registry
                .execute(
                    &mut stage,
                    &author,
                    "layer.create",
                    json!({"comp": comp, "source": asset, "kind": "footage"}),
                )
                .unwrap();
            let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
            let queue = SharedRenderQueue::default();
            {
                let mut q = queue.lock();
                let id = q.add_with_format(&info, dir.path(), ExportFormat::Png);
                let item = q.item_mut(id).unwrap();
                (item.start, item.end) = (0, 5);
                item.outputs[0].output = dir.path().join("out_[####].png").to_string_lossy().into();
                assert!(q.begin());
            }
            let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
            let evaluator = AnimEvaluator::new(None);
            run_worker(&queue, &snapshot, gpu.clone(), &[], None, evaluator, None);
            let q = queue.lock();
            match &q.items()[0].status {
                ItemStatus::Failed(message) if damaged => {
                    assert!(message.contains("frame 3:"), "{message}");
                    assert!(message.contains("in_0003.png”"), "{message}");
                    assert!(!dir.path().join("out_0003.png").exists());
                }
                ItemStatus::Done {
                    files: 6, warnings, ..
                } if !damaged => {
                    let [warning] = &warnings[..] else {
                        panic!("{warnings:?}");
                    };
                    assert!(warning.contains("frames 3)"), "{warning}");
                    assert!(warning.contains("in_0003.png"), "{warning}");
                }
                status => panic!("damaged: {damaged}: {status:?}"),
            }
        }
    }

    #[test]
    fn worker_renders_cancels_and_reports_errors() {
        let Some(gpu) = gpu() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (stage, comp) = project();
        let info = bae_motion::query::comp_info(&stage, &comp).unwrap();
        let queue = SharedRenderQueue::default();
        let (png, tiff, stopped, bad) = {
            let mut q = queue.lock();
            let png = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let tiff = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let stopped = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            let bad = q.add_with_format(&info, dir.path(), ExportFormat::Png);
            q.item_mut(png).unwrap().outputs[0].output =
                dir.path().join("png/f_[####].png").to_string_lossy().into();
            q.add_output(tiff);
            let t = q.item_mut(tiff).unwrap();
            t.log = LogMode::Frames;
            t.outputs[1].output = dir
                .path()
                .join("another/f_####.png")
                .to_string_lossy()
                .into_owned();
            t.outputs[0].set_format(ExportFormat::Tiff);
            t.outputs[0].output = dir.path().join("tif/f_####.tif").to_string_lossy().into();
            (t.start, t.end) = (4, 5);
            q.item_mut(stopped).unwrap().outputs[0].output = dir
                .path()
                .join("stopped/f_####.png")
                .to_string_lossy()
                .into();
            // A regular file where the output folder should be.
            std::fs::write(dir.path().join("blocker"), b"x").unwrap();
            q.item_mut(bad).unwrap().outputs[0].output = dir
                .path()
                .join("blocker/f_####.png")
                .to_string_lossy()
                .into();
            assert!(q.begin());
            (png, tiff, stopped, bad)
        };
        // Stopped before its turn: canceled, nothing written.
        queue
            .lock()
            .item_mut(stopped)
            .unwrap()
            .cancel
            .store(true, Ordering::Relaxed);

        let snapshot = crate::preview_snapshot::PreviewSnapshot::take(&stage);
        let (send, received) = std::sync::mpsc::channel();
        let feedback = RenderFeedback(Arc::new(move |event| send.send(event).unwrap()));
        run_worker(
            &queue,
            &snapshot,
            gpu,
            &[],
            None,
            AnimEvaluator::new(None),
            Some(&feedback),
        );
        let events: Vec<_> = received.try_iter().collect();
        assert!(matches!(events.first(), Some(RenderEvent::Progress(0))));
        assert!(matches!(
            events.last(),
            Some(RenderEvent::Finished { succeeded: false })
        ));

        let q = queue.lock();
        assert!(!q.is_running());
        let status = |id: u64| {
            q.items()
                .iter()
                .find(|i| i.id == id)
                .unwrap()
                .status
                .clone()
        };
        match status(png) {
            ItemStatus::Done { files, first, .. } => {
                assert_eq!(files, 30, "the work area: frames 0–29 of a 1 s comp");
                assert_eq!(first, dir.path().join("png/f_0000.png"));
            }
            other => panic!("png: {other:?}"),
        }
        match status(tiff) {
            ItemStatus::Done { files, first, .. } => {
                assert_eq!(files, 4);
                assert!(dir.path().join("another/f_0005.png").is_file());
                let item = q.items().iter().find(|i| i.id == tiff).unwrap();
                let text = std::fs::read_to_string(item.log_file.as_ref().unwrap()).unwrap();
                assert!(text.contains("2 · 5 ·"));
                assert_eq!(first, dir.path().join("tif/f_0004.tif"));
                assert!(first.is_file());
            }
            other => panic!("tiff: {other:?}"),
        }
        assert_eq!(
            status(stopped),
            ItemStatus::Stopped {
                done: 0,
                total: 30,
                first: None
            }
        );
        assert!(!dir.path().join("stopped/f_0000.png").exists());
        match status(bad) {
            ItemStatus::Failed(message) => assert!(message.contains("blocker"), "{message}"),
            other => panic!("bad: {other:?}"),
        }
        let mut pngs: Vec<_> = std::fs::read_dir(dir.path().join("png"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        pngs.sort();
        assert_eq!(pngs.len(), 30);
        assert_eq!(pngs.first().map(String::as_str), Some("f_0000.png"));
    }
}

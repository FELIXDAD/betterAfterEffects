//! Window surfaces: swapchain configuration, resize, present mode, frame latency,
//! lost/outdated handling, and HDR / wide-gamut format discovery.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::context::{GpuContext, GpuError};

/// How frames are paced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresentModePreference {
    /// VSync without tearing; lowest power (`FifoRelaxed` if available, else `Fifo`).
    #[default]
    Vsync,
    /// Prefer tear-free mailbox presentation; use FIFO if mailbox is unavailable.
    LowLatency,
    /// Show every submitted image in order, one per refresh.
    Ordered,
    /// Uncapped (`Immediate`, else `Mailbox`, else `Fifo`). For benchmarks.
    NoVsync,
}

impl PresentModePreference {
    /// Picks the best supported mode. `Fifo` is always supported.
    pub fn pick(self, supported: &[wgpu::PresentMode]) -> wgpu::PresentMode {
        use wgpu::PresentMode as P;
        let order: &[P] = match self {
            Self::Vsync => &[P::FifoRelaxed, P::Fifo],
            Self::LowLatency => &[P::Mailbox, P::Fifo],
            Self::Ordered => &[P::Fifo],
            Self::NoVsync => &[P::Immediate, P::Mailbox, P::Fifo],
        };
        order
            .iter()
            .copied()
            .find(|mode| supported.contains(mode))
            .unwrap_or(P::Fifo)
    }
}

/// Which kind of output the surface should use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SurfaceColorPreference {
    /// 8-bit non-sRGB format (BGRA/RGBA), sRGB color space. egui blends in gamma
    /// space, so the UI wants a non-sRGB swapchain; an sRGB view format is added
    /// for renderers that want hardware encoding.
    #[default]
    Sdr,
    /// The best extended-range format the display offers (EDR on macOS, scRGB on
    /// Windows), falling back to SDR. Chosen by the color workstream (06).
    Hdr,
}

/// Swapchain options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceOptions {
    /// Frame pacing.
    pub present_mode: PresentModePreference,
    /// Frames the CPU may queue ahead of the GPU (1 = lowest latency, 2 = smoother
    /// under load). Clamped to 1..=3.
    pub frame_latency: u32,
    /// SDR or HDR output.
    pub color: SurfaceColorPreference,
}

impl Default for SurfaceOptions {
    fn default() -> Self {
        Self {
            present_mode: PresentModePreference::Vsync,
            frame_latency: 2,
            color: SurfaceColorPreference::Sdr,
        }
    }
}

/// A format together with the color spaces the surface supports for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FormatColorSpaces {
    /// Texture format.
    pub format: String,
    /// Supported color spaces, e.g. `["Srgb", "DisplayP3"]`.
    pub color_spaces: Vec<String>,
}

/// What the surface + display support, for the color workstream and `gpu-info`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SurfaceColorInfo {
    /// Formats usable with the default (`Auto`) color space, best first.
    pub formats: Vec<String>,
    /// Every format with its color spaces (includes HDR-only formats).
    pub format_color_spaces: Vec<FormatColorSpaces>,
    /// Supported present modes.
    pub present_modes: Vec<String>,
    /// Supported alpha modes.
    pub alpha_modes: Vec<String>,
    /// Extended linear sRGB (scRGB / EDR) with `Rgba16Float`.
    pub extended_srgb_linear: bool,
    /// Display P3 color space (wide gamut SDR).
    pub display_p3: bool,
    /// BT.2100 PQ (HDR10).
    pub hdr10: bool,
    /// The display currently reports high dynamic range (if known).
    pub display_hdr: Option<bool>,
    /// Current EDR headroom (macOS: max / SDR white), if known.
    pub headroom: Option<f32>,
    /// Peak luminance in nits, if known.
    pub max_nits: Option<f32>,
    /// SDR reference white in nits, if known.
    pub sdr_white_nits: Option<f32>,
    /// The best HDR configuration, if any: (format, color space).
    #[serde(skip)]
    pub best_hdr: Option<(wgpu::TextureFormat, wgpu::SurfaceColorSpace)>,
}

impl SurfaceColorInfo {
    /// Queries `surface` on `adapter`. On macOS the display HDR state is only
    /// available on the main thread (wgpu returns "unknown" elsewhere).
    pub fn query(surface: &wgpu::Surface<'_>, adapter: &wgpu::Adapter) -> Self {
        let caps = surface.get_capabilities(adapter);
        let hdr = surface.display_hdr_info(adapter);
        let spaces_of = |format| {
            caps.format_capabilities
                .iter()
                .find(|c| c.format == format)
                .map(|c| c.color_spaces)
                .unwrap_or(wgpu::SurfaceColorSpaces::empty())
        };
        use wgpu::SurfaceColorSpaces as S;
        use wgpu::TextureFormat as F;
        let extended_srgb_linear = spaces_of(F::Rgba16Float).contains(S::EXTENDED_SRGB_LINEAR);
        let hdr10 = [F::Rgb10a2Unorm, F::Rgba16Float]
            .iter()
            .any(|&f| spaces_of(f).contains(S::BT2100_PQ));
        let display_p3 = caps
            .format_capabilities
            .iter()
            .any(|c| c.color_spaces.contains(S::DISPLAY_P3));
        let best_hdr = if extended_srgb_linear {
            Some((F::Rgba16Float, wgpu::SurfaceColorSpace::ExtendedSrgbLinear))
        } else if spaces_of(F::Rgba16Float).contains(S::EXTENDED_DISPLAY_P3) {
            Some((F::Rgba16Float, wgpu::SurfaceColorSpace::ExtendedDisplayP3))
        } else if spaces_of(F::Rgb10a2Unorm).contains(S::BT2100_PQ) {
            Some((F::Rgb10a2Unorm, wgpu::SurfaceColorSpace::Bt2100Pq))
        } else {
            None
        };
        let mut info = Self {
            formats: caps.formats.iter().map(|f| format!("{f:?}")).collect(),
            format_color_spaces: caps
                .format_capabilities
                .iter()
                .map(|c| FormatColorSpaces {
                    format: format!("{:?}", c.format),
                    color_spaces: c
                        .color_spaces
                        .iter_names()
                        .map(|(name, _)| name.to_owned())
                        .collect(),
                })
                .collect(),
            present_modes: caps
                .present_modes
                .iter()
                .map(|m| format!("{m:?}"))
                .collect(),
            alpha_modes: caps.alpha_modes.iter().map(|m| format!("{m:?}")).collect(),
            extended_srgb_linear,
            display_p3,
            hdr10,
            best_hdr,
            ..Self::default()
        };
        info.set_display(&hdr);
        info
    }

    /// What the system says of the display.
    fn set_display(&mut self, hdr: &wgpu::DisplayHdrInfo) {
        self.display_hdr = hdr.coarse.and_then(|c| c.high_dynamic_range);
        self.headroom = hdr.headroom.and_then(|h| h.current);
        self.max_nits = hdr.luminance.and_then(|l| l.max_nits);
        self.sdr_white_nits = hdr.luminance.and_then(|l| l.sdr_white_nits);
    }
}

/// The white of a program's window on a display in HDR where the system does not say it: what
/// Windows' "SDR content brightness" commonly is.
const USUAL_WHITE_NITS: f32 = 200.0;

/// How often a window has its display looked at while the user is at BAE: in HDR, where they
/// may be moving that slider, and otherwise.
#[cfg(windows)]
const LOOK_IN_HDR: Duration = Duration::from_secs(1);
#[cfg(windows)]
const LOOK: Duration = Duration::from_secs(2);
/// And how soon after it moved, which it says many times a second.
const LOOK_AFTER_MOVE: Duration = Duration::from_millis(200);

/// What white is in a surface of `space` on a display `in_hdr` or not whose windows' white has
/// `nits`. Windows counts in absolute light, where 1 is 80 nits, as soon as the display is
/// in HDR; everywhere else 1 is the white of all windows.
fn white_in(space: wgpu::SurfaceColorSpace, in_hdr: bool, nits: Option<f32>) -> f32 {
    if !cfg!(windows) || space != wgpu::SurfaceColorSpace::ExtendedSrgbLinear || !in_hdr {
        return 1.0;
    }
    let nits = nits.filter(|n| n.is_finite() && *n > 0.0);
    (nits.unwrap_or(USUAL_WHITE_NITS) / 80.0).clamp(1.0, 125.0)
}

/// The format and color space for `color`: the display's best extended
/// range in HDR when it has one, else `sdr`.
fn output_of(
    color: SurfaceColorPreference,
    info: &SurfaceColorInfo,
    sdr: wgpu::TextureFormat,
) -> (wgpu::TextureFormat, wgpu::SurfaceColorSpace) {
    match (color, info.best_hdr) {
        (SurfaceColorPreference::Hdr, Some(best)) if extends(info, cfg!(windows)) => best,
        _ => (sdr, wgpu::SurfaceColorSpace::Auto),
    }
}

/// Whether the display shows more than SDR. Windows offers its extended range on every
/// display. On one that is not in HDR it adds nothing, and does harm: a window that is
/// drawn all the time goes to the display without the compositor, one that rests goes
/// through it, and some drivers seem to show floats darker the one way than the other: windows
/// that change whenever the pointer moves (#2554, #2560).
fn extends(info: &SurfaceColorInfo, windows: bool) -> bool {
    !windows || info.display_hdr == Some(true)
}

/// Whether [`output_of`] may be another one after a look at the display, or white
/// ([`white_in`]): only Windows' displays go in and out of HDR.
fn follows_display(color: SurfaceColorPreference, info: &SurfaceColorInfo, windows: bool) -> bool {
    windows && color == SurfaceColorPreference::Hdr && info.best_hdr.is_some()
}

/// The other sRGB variant of `format`, as a view format.
fn view_formats_of(format: wgpu::TextureFormat) -> Vec<wgpu::TextureFormat> {
    if format.is_srgb() {
        vec![format.remove_srgb_suffix()]
    } else if format.add_srgb_suffix() != format {
        vec![format.add_srgb_suffix()]
    } else {
        Vec::new()
    }
}

/// Picks the SDR swapchain format: 8-bit non-sRGB, BGRA preferred (native on
/// both Metal and D3D12), else whatever the surface prefers.
pub fn pick_sdr_format(formats: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat as F;
    [F::Bgra8Unorm, F::Rgba8Unorm]
        .into_iter()
        .find(|f| formats.contains(f))
        .or_else(|| formats.iter().copied().find(|f| !f.is_srgb()))
        .or_else(|| formats.first().copied())
}

/// How long an idle GPU may leave a window without a free image.
const UNSAID: Duration = Duration::from_secs(1);

/// A presentable window surface on the shared device.
pub struct WindowSurface {
    ctx: Arc<GpuContext>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    options: SurfaceOptions,
    color: SurfaceColorInfo,
    /// The SDR format of this surface (what [`SurfaceColorPreference::Sdr`]
    /// configures).
    sdr_format: wgpu::TextureFormat,
    /// `false` while the window has zero area (minimized).
    configured: bool,
    /// To be configured before the next frame: the last configure failed (see
    /// [`WindowSurface::reconfigure`]), or the frames have another format from now on.
    unconfigured: bool,
    /// The window edge is being dragged (see [`WindowSurface::set_live_resize`]).
    live_resize: bool,
    /// Since when there is no frame to draw in ([`WindowSurface::behind`]).
    behind: Option<Instant>,
    /// The display the window is on ([`WindowSurface::of_window`]).
    #[cfg(windows)]
    display: Option<crate::display::Watched>,
    /// When it is asked about next ([`WindowSurface::look_at_display`]); `None`: not before
    /// the user is back or the window moved.
    look_at: Option<Instant>,
}

impl std::fmt::Debug for WindowSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowSurface")
            .field("size", &(self.config.width, self.config.height))
            .field("format", &self.config.format)
            .field("present_mode", &self.config.present_mode)
            .finish_non_exhaustive()
    }
}

impl WindowSurface {
    /// Configures `surface` (from [`GpuContext::new_with_surface`] or
    /// [`GpuContext::create_surface`]) for a window of `width × height` physical
    /// pixels.
    pub fn new(
        ctx: &Arc<GpuContext>,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
        options: SurfaceOptions,
    ) -> Result<Self, GpuError> {
        let caps = surface.get_capabilities(ctx.adapter());
        if caps.formats.is_empty() {
            return Err(GpuError::SurfaceUnsupported(
                ctx.adapter_info().name.clone(),
            ));
        }
        let color = SurfaceColorInfo::query(&surface, ctx.adapter());
        let sdr_format = pick_sdr_format(&caps.formats)
            .ok_or_else(|| GpuError::SurfaceUnsupported(ctx.adapter_info().name.clone()))?;
        let (format, color_space) = output_of(options.color, &color, sdr_format);
        let alpha_mode = [
            wgpu::CompositeAlphaMode::Opaque,
            wgpu::CompositeAlphaMode::Auto,
        ]
        .into_iter()
        .find(|m| caps.alpha_modes.contains(m))
        .unwrap_or(wgpu::CompositeAlphaMode::Auto);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space,
            width: width.max(1),
            height: height.max(1),
            present_mode: options.present_mode.pick(&caps.present_modes),
            desired_maximum_frame_latency: options.frame_latency.clamp(1, 3),
            alpha_mode,
            view_formats: view_formats_of(format),
        };
        let mut this = Self {
            ctx: ctx.clone(),
            surface,
            config,
            options,
            color,
            sdr_format,
            configured: false,
            unconfigured: false,
            behind: None,
            live_resize: false,
            #[cfg(windows)]
            display: None,
            look_at: None,
        };
        this.resize(width, height);
        tracing::debug!(
            format = ?this.config.format,
            present_mode = ?this.config.present_mode,
            latency = this.config.desired_maximum_frame_latency,
            "surface configured"
        );
        Ok(this)
    }

    /// The context this surface presents with.
    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }

    /// Current configuration.
    pub fn config(&self) -> &wgpu::SurfaceConfiguration {
        &self.config
    }

    /// Swapchain format (render targets drawing into the frame must use it).
    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// The format SDR output uses on this surface (the UI's, also while the
    /// surface is in HDR).
    pub fn sdr_format(&self) -> wgpu::TextureFormat {
        self.sdr_format
    }

    /// The configured color space: extended (EDR / scRGB) in HDR.
    pub fn color_space(&self) -> wgpu::SurfaceColorSpace {
        self.config.color_space
    }

    /// The value of white in what is drawn here, as bright as in other programs' windows.
    pub fn white(&self) -> f32 {
        let in_hdr = self.color.display_hdr == Some(true);
        white_in(self.config.color_space, in_hdr, self.color.sdr_white_nits)
    }

    /// This is the surface of the window `window` (its `HWND`): what it is drawn in follows the
    /// display it is on. Before its first frame.
    #[cfg(windows)]
    pub fn of_window(&mut self, window: isize) {
        let display = crate::display::Watched::new(window);
        if let Some(known) = display.known() {
            self.show_on(known);
        }
        self.display = Some(display);
        self.look_at = Some(Instant::now() + LOOK);
    }

    #[cfg(windows)]
    fn show_on(&mut self, display: crate::display::Display) {
        self.color.display_hdr = Some(display.hdr);
        self.color.sdr_white_nits = display.white_nits.or(self.color.sdr_white_nits);
        self.follow_display();
    }

    /// Whether [`Self::white`] or [`Self::format`] is another one, for the display is: whether it
    /// is in HDR and how bright white is there change while a program runs, and Windows says
    /// nothing of it. The window is to be drawn again then. Has the display looked at once in a
    /// while where the user is at BAE (`attentive`), and after the window moved; what comes of it
    /// is heard the next time, of which the app is woken.
    #[cfg_attr(not(windows), allow(unused_variables))]
    pub fn look_at_display(&mut self, now: Instant, attentive: bool) -> bool {
        #[cfg(windows)]
        if follows_display(self.options.color, &self.color, true)
            && self.configured
            && let Some(display) = &self.display
        {
            if self.look_at.map_or(attentive, |at| at <= now) {
                display.look();
                let wait = match self.color.display_hdr {
                    Some(true) => LOOK_IN_HDR,
                    _ => LOOK,
                };
                self.look_at = attentive.then(|| now + wait);
            }
            if let Some(news) = display.news() {
                let before = (self.white(), self.config.format);
                self.show_on(news);
                return (self.white(), self.config.format) != before;
            }
        }
        false
    }

    /// When [`Self::look_at_display`] is to be called next; `None`: nothing would come of it.
    pub fn look_again_at(&self) -> Option<Instant> {
        let follows = follows_display(self.options.color, &self.color, cfg!(windows));
        self.look_at.filter(|_| follows && self.configured)
    }

    /// The window moved: it may be on another display.
    pub fn moved(&mut self) {
        let soon = Instant::now() + LOOK_AFTER_MOVE;
        self.look_at = Some(self.look_at.map_or(soon, |at| at.min(soon)));
    }

    /// Switches between SDR and the display's extended range (Preferences ▸
    /// Video ▸ Enable HDR Previews); stays SDR where the display has none.
    pub fn set_color(&mut self, color: SurfaceColorPreference) {
        self.options.color = color;
        self.follow_display();
    }

    /// Takes over what the display and the preference ask for. The swapchain follows at the
    /// next acquire, right before a frame is drawn: until that one is there the window keeps
    /// the last.
    fn follow_display(&mut self) {
        let output = output_of(self.options.color, &self.color, self.sdr_format);
        if output == (self.config.format, self.config.color_space) {
            return;
        }
        tracing::info!("the window is drawn in {:?} now", output.0);
        (self.config.format, self.config.color_space) = output;
        self.config.view_formats = view_formats_of(output.0);
        self.unconfigured = true;
    }

    /// Size in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Resizes the swapchain. A zero-sized window (minimized) pauses presentation:
    /// [`Self::acquire`] returns `Ok(None)` until a non-zero size arrives.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            self.configured = false;
            return;
        }
        let max = self.ctx.limits().max_texture_dimension_2d;
        self.config.width = width.min(max);
        self.config.height = height.min(max);
        self.reconfigure();
    }

    /// Change presentation policy between frames. Only recreate the
    /// swapchain when the selected mode actually differs on this adapter.
    pub fn set_present_mode(&mut self, preference: PresentModePreference) {
        if self.options.present_mode == preference {
            return;
        }
        self.options.present_mode = preference;
        let mode = preference.pick(
            &self
                .surface
                .get_capabilities(self.ctx.adapter())
                .present_modes,
        );
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.reconfigure_if_active();
        }
    }

    fn reconfigure_if_active(&mut self) {
        if self.configured {
            self.reconfigure();
        }
    }

    /// Errors are captured, to be tried again at the next acquire. Other
    /// threads submitting meanwhile is not one (vendor/wgpu-core/BAE-PATCH.md).
    fn reconfigure(&mut self) {
        let device = self.ctx.device();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        self.surface.configure(device, &self.config);
        let error = pollster::block_on(scope.pop());
        if let Some(error) = &error {
            tracing::warn!("surface not configured, again at the next frame: {error}");
        }
        self.configured = true;
        self.unconfigured = error.is_some();
    }

    /// Acquires the next frame. Returns `Ok(None)` when this frame should be
    /// skipped (minimized, occluded, timeout); outdated / suboptimal swapchains are
    /// reconfigured transparently. [`GpuError::SurfaceLost`] means the surface
    /// must be recreated from the window ([`Self::replace_surface`]);
    /// [`GpuError::DeviceLost`] means the whole context must be recreated.
    pub fn acquire(&mut self) -> Result<Option<SurfaceFrame>, GpuError> {
        if !self.configured {
            return Ok(None);
        }
        if let Some(info) = self.ctx.lost_info() {
            return Err(GpuError::DeviceLost(info));
        }
        if self.unconfigured {
            self.reconfigure();
            if self.unconfigured {
                return Ok(None);
            }
        }
        for attempt in 0..2 {
            match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(texture) => {
                    self.behind = None;
                    return Ok(Some(SurfaceFrame::new(texture, &self.config, &self.ctx)));
                }
                wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                    self.behind = None;
                    // Present this one; reconfigure before the next acquire.
                    let frame = SurfaceFrame::new(texture, &self.config, &self.ctx);
                    return Ok(Some(frame.suboptimal()));
                }
                wgpu::CurrentSurfaceTexture::Timeout => {
                    self.wait_no_longer_than(UNSAID);
                    return Ok(None);
                }
                wgpu::CurrentSurfaceTexture::Occluded => return Ok(None),
                wgpu::CurrentSurfaceTexture::Outdated if attempt == 0 => self.reconfigure(),
                wgpu::CurrentSurfaceTexture::Outdated => return Ok(None),
                wgpu::CurrentSurfaceTexture::Lost => {
                    if let Some(info) = self.ctx.lost_info() {
                        return Err(GpuError::DeviceLost(info));
                    }
                    return Err(GpuError::SurfaceLost);
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    tracing::warn!("surface acquire raised a validation error; skipping frame");
                    return Ok(None);
                }
            }
        }
        Ok(None)
    }

    /// The last [`Self::acquire`] gave no frame because the GPU has not done the
    /// ones before. What was to be seen is left out rather than put behind them:
    /// the window asks again soon and draws what is new by then.
    pub fn behind(&self) -> bool {
        self.behind.is_some()
    }

    /// The GPU is behind. When it has nothing left to do and the system still
    /// says of no image that it is free, the next acquire goes on all the same:
    /// a window that stays as it is would be worse.
    fn wait_no_longer_than(&mut self, longest: Duration) {
        let since = *self.behind.get_or_insert_with(Instant::now);
        #[cfg(windows)]
        if since.elapsed() > longest
            && let Ok(status) = self.ctx.device().poll(wgpu::PollType::Poll)
            && status.is_queue_empty()
            // SAFETY: only a flag of the swapchain is set.
            && let Some(hal) = unsafe { self.surface.as_hal::<wgpu::hal::api::Dx12>() }
        {
            tracing::debug!("no image is free though the GPU has nothing to do");
            hal.do_not_wait_once();
        }
        #[cfg(not(windows))]
        let _ = (since, longest);
    }

    /// Tells the surface whether the user is live-resizing the window. On macOS
    /// this makes the `CAMetalLayer` present inside the window server's
    /// transaction while resizing, which removes the stretched / jittering frames
    /// AppKit otherwise shows when a window edge is dragged (wgpu-hal honours the
    /// flag at acquire time). Presenting is slightly slower in that mode, so the
    /// shell turns it off again shortly after the last resize event. No-op on
    /// other platforms.
    pub fn set_live_resize(&mut self, resizing: bool) {
        if self.live_resize == resizing {
            return;
        }
        self.live_resize = resizing;
        #[cfg(target_os = "macos")]
        {
            // SAFETY: only a CAMetalLayer property is toggled through the hal
            // guard, which is dropped immediately; no wgpu-owned object is
            // destroyed or retained.
            if let Some(hal) = unsafe { self.surface.as_hal::<wgpu::hal::api::Metal>() } {
                hal.render_layer()
                    .lock()
                    .setPresentsWithTransaction(resizing);
            }
        }
    }

    /// Call after presenting a frame that was [`SurfaceFrame::is_suboptimal`].
    pub fn handle_suboptimal(&mut self) {
        self.reconfigure_if_active();
    }

    /// Replaces a lost surface with a new one created from the same window.
    pub fn replace_surface(&mut self, surface: wgpu::Surface<'static>) {
        self.surface = surface;
        self.color = SurfaceColorInfo::query(&self.surface, self.ctx.adapter());
        self.follow_display();
        self.reconfigure_if_active();
    }
}

/// An acquired swapchain image. Render into [`Self::view`], submit, then
/// [`Self::present`].
pub struct SurfaceFrame {
    texture: wgpu::SurfaceTexture,
    view: wgpu::TextureView,
    queue: wgpu::Queue,
    suboptimal: bool,
}

impl std::fmt::Debug for SurfaceFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceFrame")
            .field("suboptimal", &self.suboptimal)
            .finish_non_exhaustive()
    }
}

impl SurfaceFrame {
    fn new(
        texture: wgpu::SurfaceTexture,
        config: &wgpu::SurfaceConfiguration,
        ctx: &GpuContext,
    ) -> Self {
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("bae.surface.view"),
            format: Some(config.format),
            ..Default::default()
        });
        Self {
            texture,
            view,
            queue: ctx.queue().clone(),
            suboptimal: false,
        }
    }

    fn suboptimal(mut self) -> Self {
        self.suboptimal = true;
        self
    }

    /// A view of the swapchain texture in the surface format.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// `true` if the swapchain should be reconfigured after presenting.
    pub fn is_suboptimal(&self) -> bool {
        self.suboptimal
    }

    /// Presents the frame (after its command buffers were submitted).
    pub fn present(self) {
        let Self {
            texture,
            view,
            queue,
            ..
        } = self;
        drop(view);
        queue.present(texture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows on a display in HDR: 1 is 80 nits and the white of other windows is what the
    /// user set. Without HDR, or where the system counts from white, it is 1.
    #[test]
    fn white_is_that_of_other_windows() {
        use wgpu::SurfaceColorSpace as S;
        let of = |in_hdr, nits| white_in(S::ExtendedSrgbLinear, in_hdr, nits);
        assert_eq!(of(false, Some(240.0)), 1.0);
        assert_eq!(white_in(S::Auto, true, Some(240.0)), 1.0);
        assert_eq!(white_in(S::ExtendedDisplayP3, true, Some(240.0)), 1.0);
        let absolute = |white: f32| if cfg!(windows) { white } else { 1.0 };
        assert_eq!(of(true, Some(240.0)), absolute(3.0));
        assert_eq!(of(true, Some(80.0)), 1.0);
        // Not said, or nonsense.
        assert_eq!(of(true, None), absolute(2.5));
        assert_eq!(of(true, Some(0.0)), absolute(2.5));
        assert_eq!(of(true, Some(f32::NAN)), absolute(2.5));
    }
    use wgpu::PresentMode as P;

    #[test]
    fn present_mode_fallbacks() {
        let metal = [P::Fifo, P::Immediate];
        assert_eq!(PresentModePreference::Vsync.pick(&metal), P::Fifo);
        assert_eq!(PresentModePreference::LowLatency.pick(&metal), P::Fifo);
        assert_eq!(
            PresentModePreference::LowLatency.pick(&[P::FifoRelaxed, P::Fifo]),
            P::Fifo
        );
        assert_eq!(PresentModePreference::NoVsync.pick(&metal), P::Immediate);
        let dx12 = [P::Fifo, P::FifoRelaxed, P::Mailbox, P::Immediate];
        assert_eq!(PresentModePreference::Ordered.pick(&dx12), P::Fifo);
        assert_eq!(PresentModePreference::Vsync.pick(&dx12), P::FifoRelaxed);
        assert_eq!(PresentModePreference::LowLatency.pick(&dx12), P::Mailbox);
        assert_eq!(PresentModePreference::Vsync.pick(&[]), P::Fifo);
    }

    #[test]
    fn windows_has_an_extended_range_only_while_the_display_is_in_hdr() {
        for (hdr, windows, extended) in [
            (Some(true), true, true),
            (Some(false), true, false),
            (None, true, false),
            // (A Mac's says it by its headroom, which changes all the time.)
            (Some(false), false, true),
            (None, false, true),
        ] {
            let info = SurfaceColorInfo {
                display_hdr: hdr,
                ..Default::default()
            };
            assert_eq!(extends(&info, windows), extended, "{hdr:?} {windows}");
        }
    }

    /// Only there, and only with the preference on, is the display asked again and again.
    #[test]
    fn the_output_follows_the_display_on_windows() {
        use SurfaceColorPreference::{Hdr, Sdr};
        let float = (
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
        );
        let can = SurfaceColorInfo {
            best_hdr: Some(float),
            ..Default::default()
        };
        assert!(follows_display(Hdr, &can, true));
        assert!(!follows_display(Hdr, &can, false));
        assert!(!follows_display(Sdr, &can, true));
        assert!(!follows_display(Hdr, &SurfaceColorInfo::default(), true));
    }

    #[test]
    fn sdr_format_prefers_non_srgb_bgra() {
        use wgpu::TextureFormat as F;
        assert_eq!(
            pick_sdr_format(&[F::Bgra8UnormSrgb, F::Bgra8Unorm, F::Rgba16Float]),
            Some(F::Bgra8Unorm)
        );
        assert_eq!(
            pick_sdr_format(&[F::Rgba8UnormSrgb, F::Rgba8Unorm]),
            Some(F::Rgba8Unorm)
        );
        assert_eq!(
            pick_sdr_format(&[F::Rgba16Float, F::Bgra8UnormSrgb]),
            Some(F::Rgba16Float)
        );
        assert_eq!(pick_sdr_format(&[]), None);
    }
}

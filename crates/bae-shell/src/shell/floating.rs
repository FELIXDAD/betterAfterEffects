//! Floating panel windows: each egui immediate viewport the dock opens
//! (`bae_ui::dock`, a floating panel group) is an OS window of its own, as
//! AE's floating panels are, with its own surface and input.
//!
//! The dock runs one nested egui pass per floating window inside the main
//! window's pass. The renderer installed here gives that pass its window's
//! input and keeps its output; after the main pass the shell draws it with
//! the main window's GPU device and UI renderer (the one the viewers' frames
//! are registered with), presents it, makes the windows asked for and closes
//! those the dock no longer shows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use bae_gpu::surface::{SurfaceColorPreference, SurfaceOptions, WindowSurface};
use bae_gpu::{GpuContext, wgpu};
use egui::{ViewportBuilder, ViewportId, ViewportInfo};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

#[cfg(windows)]
mod tool_window {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongW, STYLESTRUCT, SetWindowLongW, WM_NCDESTROY, WM_STYLECHANGING,
        WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    const ID: usize = 1;

    fn tool_style(style: u32) -> u32 {
        (style | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0
    }

    pub(super) fn install(window: &winit::window::Window) -> anyhow::Result<()> {
        let hwnd = super::super::dialogs::hwnd(window)
            .ok_or_else(|| anyhow::anyhow!("missing floating window handle"))?;
        let client = window.inner_size();
        // SAFETY: we own this hidden HWND and call on its window thread.
        unsafe {
            SetWindowSubclass(hwnd, Some(window_proc), ID, 0).ok()?;
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, tool_style(style as u32) as i32);
        }
        // The narrower caption changes the non-client height.
        let _ = window.request_inner_size(client);
        Ok(())
    }

    // winit replaces the extended style when e.g. visibility changes.
    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        // SAFETY: Windows supplies a writable STYLESTRUCT for this synchronous
        // message. No pointer or application state survives the callback.
        unsafe {
            if message == WM_STYLECHANGING && w.0 as i32 == GWL_EXSTYLE.0 {
                let style = &mut *(l.0 as *mut STYLESTRUCT);
                style.styleNew = tool_style(style.styleNew);
            } else if message == WM_NCDESTROY {
                let _ = RemoveWindowSubclass(hwnd, Some(window_proc), ID);
            }
            DefSubclassProc(hwnd, message, w, l)
        }
    }

    #[test]
    fn tool_windows_keep_other_extended_styles() {
        use windows::Win32::UI::WindowsAndMessaging::WS_EX_WINDOWEDGE;
        let style = tool_style(WS_EX_WINDOWEDGE.0 | WS_EX_APPWINDOW.0);
        assert_eq!(style, WS_EX_WINDOWEDGE.0 | WS_EX_TOOLWINDOW.0);
        assert_eq!(tool_style(style), style);
    }
}

/// Floating panels are OS windows, as in AE; `BAE_NATIVE_FLOATING=0` draws
/// them inside the main window instead (`=1` turns them on where they are
/// not yet the default). On by default on macOS, where they were checked;
/// Windows follows once they are checked there.
pub(super) fn enabled() -> bool {
    match std::env::var_os("BAE_NATIVE_FLOATING") {
        Some(v) => v != "0",
        None => cfg!(target_os = "macos"),
    }
}

pub(super) type Shared = Rc<RefCell<Floats>>;

/// One floating window.
pub(super) struct Float {
    pub window: Arc<Window>,
    pub surface: WindowSurface,
    pub state: egui_winit::State,
    info: ViewportInfo,
    builder: ViewportBuilder,
    /// A text field had the keyboard in the window's last pass: its keys
    /// stay in it (otherwise the app's shortcuts hear them too).
    pub typing: bool,
    pub held: super::numpad::Held,
    #[cfg(target_os = "macos")]
    control_click: bool,
}

/// A floating window's pass this frame, to draw after the main pass.
pub(super) struct Drawn {
    pub id: ViewportId,
    pub shapes: Vec<egui::epaint::ClippedShape>,
    pub pixels_per_point: f32,
    pub platform: egui::PlatformOutput,
}

/// What a new floating window is made with.
pub(super) struct NewWindows<'a> {
    pub gpu: &'a Arc<GpuContext>,
    pub options: SurfaceOptions,
    /// The main window: Windows keeps owned windows above their owner.
    pub owner: &'a Window,
    /// The app is in front (macOS keeps floating panels above the main
    /// window only then).
    pub active: bool,
    /// Screen readers' requests come back through the event loop.
    pub proxy: super::Proxy,
}

#[derive(Default)]
pub(super) struct Floats {
    windows: HashMap<ViewportId, Float>,
    /// The main window's viewport info this frame: every pass's input
    /// carries every viewport's.
    root: ViewportInfo,
    /// The main pass's clock: nested passes run on it too.
    time: Option<f64>,
    drawn: Vec<Drawn>,
    /// Texture changes of the nested passes, in order.
    deltas: Vec<egui::TexturesDelta>,
    /// Viewports shown this frame that have no window yet.
    wanted: Vec<(ViewportId, ViewportBuilder)>,
    /// Whether the floating windows float above the main window.
    above: bool,
    /// The window shown translucent (following the pointer).
    translucent: Option<ViewportId>,
    /// Projects dropped on floating windows where no panel took them.
    dropped: Vec<std::path::PathBuf>,
}

impl Floats {
    /// Makes `shared` the renderer of egui's immediate viewports.
    pub fn install(shared: &Shared) {
        let weak: Weak<RefCell<Floats>> = Rc::downgrade(shared);
        egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
            let egui::ImmediateViewport {
                ids,
                builder,
                mut viewport_ui_cb,
            } = viewport;
            // The panel tab already shows the title. Keep it on the accessible
            // window node without repeating it in the Windows tool caption.
            #[cfg(windows)]
            let (builder, accessible_name) = {
                let mut builder = builder;
                let name = builder.title.replace(String::new());
                (builder, name)
            };
            let input = match weak.upgrade() {
                Some(floats) => floats.borrow_mut().input(ctx, ids.this, &builder),
                None => egui::RawInput {
                    viewport_id: ids.this,
                    ..Default::default()
                },
            };
            // The dock's code runs here (no borrow held: it may open
            // another viewport). A project dropped where no panel of the
            // window took it opens, as on the main window (#866).
            let mut dropped = None;
            let output = ctx.run_ui(input, |ui| {
                #[cfg(windows)]
                if let Some(name) = &accessible_name {
                    ui.ctx()
                        .accesskit_node_builder(egui::accesskit_root_id(), |node| {
                            node.set_label(name.as_str());
                        });
                }
                viewport_ui_cb(ui);
                dropped = bae_ui::drag::untaken_file(ui.ctx(), crate::files::opens_on_drop);
            });
            if let (Some(floats), Some(path)) = (weak.upgrade(), dropped) {
                floats.borrow_mut().dropped.push(path);
            }
            if let Some(floats) = weak.upgrade() {
                floats.borrow_mut().record(ctx, ids.this, builder, output);
            }
        });
    }

    /// Before the main pass: the main window's info and clock.
    pub fn begin(&mut self, root: &ViewportInfo, time: Option<f64>) {
        self.root = root.clone();
        self.time = time;
        self.drawn.clear();
        self.wanted.clear();
    }

    /// Every floating window's viewport info.
    pub fn infos(&self) -> impl Iterator<Item = (ViewportId, ViewportInfo)> + '_ {
        self.windows.iter().map(|(id, f)| (*id, f.info.clone()))
    }

    /// The input of viewport `id`'s pass: its window's, or (no window yet)
    /// an empty one the size it asks for.
    fn input(
        &mut self,
        ctx: &egui::Context,
        id: ViewportId,
        builder: &ViewportBuilder,
    ) -> egui::RawInput {
        let mut viewports: egui::ViewportIdMap<ViewportInfo> = self.infos().collect();
        viewports.insert(ViewportId::ROOT, self.root.clone());
        let mut input = match self.windows.get_mut(&id) {
            Some(f) => {
                egui_winit::update_viewport_info(&mut f.info, ctx, &f.window, false);
                viewports.insert(id, f.info.clone());
                #[cfg_attr(not(target_os = "macos"), expect(unused_mut))]
                let mut input = f.state.take_egui_input(&f.window);
                #[cfg(target_os = "macos")]
                super::control_click_as_secondary(&mut input.events, &mut f.control_click);
                input
            }
            None => {
                if !self.wanted.iter().any(|(w, _)| *w == id) {
                    self.wanted.push((id, builder.clone()));
                }
                let size = builder.inner_size.unwrap_or(egui::vec2(360.0, 420.0));
                // egui needs the pass's own viewport among them.
                viewports.insert(
                    id,
                    ViewportInfo {
                        inner_rect: Some(egui::Rect::from_min_size(
                            builder.position.unwrap_or_default(),
                            size,
                        )),
                        ..Default::default()
                    },
                );
                egui::RawInput {
                    viewport_id: id,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                }
            }
        };
        input.viewports = viewports;
        input.time = self.time.or(input.time);
        input
    }

    /// Keeps a nested pass's output and applies its builder to the window.
    fn record(
        &mut self,
        ctx: &egui::Context,
        id: ViewportId,
        builder: ViewportBuilder,
        output: egui::FullOutput,
    ) {
        self.deltas.push(output.textures_delta);
        let Some(f) = self.windows.get_mut(&id) else {
            return;
        };
        f.info.events.clear();
        let commands = window_commands(&mut f.builder, builder, &f.info);
        let mut actions = Vec::new();
        egui_winit::process_viewport_commands(ctx, &mut f.info, commands, &f.window, &mut actions);
        self.drawn.push(Drawn {
            id,
            shapes: output.shapes,
            pixels_per_point: output.pixels_per_point,
            platform: output.platform_output,
        });
    }

    /// The nested passes' texture changes, in order.
    pub fn take_deltas(&mut self) -> egui::TexturesDelta {
        let mut all = egui::TexturesDelta::default();
        for delta in self.deltas.drain(..) {
            all.append(delta);
        }
        all
    }

    /// Projects dropped on floating windows where no panel took them.
    pub fn take_dropped(&mut self) -> Vec<std::path::PathBuf> {
        std::mem::take(&mut self.dropped)
    }

    /// The nested passes of this frame.
    pub fn take_drawn(&mut self) -> Vec<Drawn> {
        std::mem::take(&mut self.drawn)
    }

    /// After the main pass: the viewports' commands, the windows of
    /// viewports no longer shown closed (returned, still open, so what lives
    /// in them can move out first), new ones made.
    pub fn finish(
        &mut self,
        ctx: &egui::Context,
        event_loop: &ActiveEventLoop,
        viewports: &egui::OrderedViewportIdMap<egui::ViewportOutput>,
        new: NewWindows<'_>,
    ) -> Vec<(ViewportId, Arc<Window>)> {
        for (id, output) in viewports {
            if let Some(f) = self.windows.get_mut(id) {
                let mut actions = Vec::new();
                egui_winit::process_viewport_commands(
                    ctx,
                    &mut f.info,
                    output.commands.iter().cloned(),
                    &f.window,
                    &mut actions,
                );
            }
        }
        let gone: Vec<ViewportId> = self
            .windows
            .keys()
            .filter(|id| !viewports.contains_key(id))
            .copied()
            .collect();
        let closed = gone
            .into_iter()
            .filter_map(|id| self.windows.remove(&id).map(|f| (id, f.window)))
            .collect();
        for (id, builder) in std::mem::take(&mut self.wanted) {
            if !viewports.contains_key(&id) || self.windows.contains_key(&id) {
                continue;
            }
            match make_window(ctx, event_loop, id, &builder, &new) {
                Ok(f) => {
                    f.window.request_redraw();
                    self.windows.insert(id, f);
                }
                Err(error) => tracing::error!("cannot open a floating panel window: {error:#}"),
            }
        }
        self.set_above(new.active);
        closed
    }

    /// macOS: floating windows stay above the main window while the app is
    /// in front and are ordinary windows otherwise (AE 26.2.1).
    pub fn set_above(&mut self, active: bool) {
        if !cfg!(target_os = "macos") || self.above == active {
            return;
        }
        self.above = active;
        let level = if active {
            winit::window::WindowLevel::AlwaysOnTop
        } else {
            winit::window::WindowLevel::Normal
        };
        for f in self.windows.values() {
            f.window.set_window_level(level);
        }
    }

    pub fn viewport_of(&self, window: WindowId) -> Option<ViewportId> {
        self.windows
            .iter()
            .find(|(_, f)| f.window.id() == window)
            .map(|(id, _)| *id)
    }

    /// The floating window `window`, by its winit id.
    pub fn by_window(&mut self, window: WindowId) -> Option<&mut Float> {
        self.windows.values_mut().find(|f| f.window.id() == window)
    }

    pub fn get_mut(&mut self, id: ViewportId) -> Option<&mut Float> {
        self.windows.get_mut(&id)
    }

    /// The main window's output changed (Preferences ▸ Video ▸ Enable HDR
    /// Previews): one renderer draws them all.
    pub fn set_color(&mut self, color: SurfaceColorPreference) {
        for f in self.windows.values_mut() {
            f.surface.set_color(color);
            f.window.request_redraw();
        }
    }

    /// The white and the format of each follow the display it is on; whether any changed,
    /// and when to look again.
    pub fn look_at_displays(
        &mut self,
        now: std::time::Instant,
        attentive: bool,
    ) -> (bool, Option<std::time::Instant>) {
        let (mut changed, mut next) = (false, None);
        for f in self.windows.values_mut() {
            if f.surface.look_at_display(now, attentive) {
                f.window.request_redraw();
                changed = true;
            }
            next = f.surface.look_again_at().into_iter().chain(next).min();
        }
        (changed, next)
    }

    /// The format and colour space each is drawn in.
    pub fn outputs(
        &self,
    ) -> impl Iterator<Item = (wgpu::TextureFormat, wgpu::SurfaceColorSpace)> + '_ {
        (self.windows.values()).map(|f| (f.surface.format(), f.surface.color_space()))
    }

    pub fn window(&self, id: ViewportId) -> Option<&Arc<Window>> {
        self.windows.get(&id).map(|f| &f.window)
    }

    pub fn windows(&self) -> impl Iterator<Item = &Arc<Window>> {
        self.windows.values().map(|f| &f.window)
    }

    /// The floating window at `pos` (points on the screen) and `pos` in it.
    pub fn at(&self, ctx: &egui::Context, pos: egui::Pos2) -> Option<(ViewportId, egui::Pos2)> {
        self.windows.iter().find_map(|(id, f)| {
            let ppp = egui_winit::pixels_per_point(ctx, &f.window);
            let inner = egui_winit::inner_rect_in_points(&f.window, ppp)?;
            inner
                .contains(pos)
                .then(|| (*id, pos - inner.min.to_vec2()))
        })
    }

    /// The user closed a floating window: the dock hears it in the next
    /// pass (its panels close, as in AE).
    pub fn close_requested(&mut self, id: ViewportId) {
        if let Some(f) = self.windows.get_mut(&id) {
            f.info.events.push(egui::ViewportEvent::Close);
            f.window.request_redraw();
        }
    }

    pub fn any_focused(&self) -> bool {
        self.windows.values().any(|f| f.window.has_focus())
    }

    /// The floating window with the keyboard.
    pub fn focused(&mut self) -> Option<&mut Float> {
        self.windows.values_mut().find(|f| f.window.has_focus())
    }

    /// Drops every window (a new GPU device: the dock makes them again).
    pub fn clear(&mut self) -> Vec<(ViewportId, Arc<Window>)> {
        self.windows.drain().map(|(id, f)| (id, f.window)).collect()
    }
}

fn window_commands(
    previous: &mut ViewportBuilder,
    requested: ViewportBuilder,
    _info: &ViewportInfo,
) -> Vec<egui::ViewportCommand> {
    let (commands, _recreate) = previous.patch(requested);
    // The dock saves the observed client size and outer position in this
    // pass. The next builder echoes both, even during a native frame drag.
    #[cfg(windows)]
    {
        if let Some(inner) = _info.inner_rect {
            previous.inner_size = Some(inner.size());
        }
        if let Some(outer) = _info.outer_rect {
            previous.position = Some(outer.min);
        }
    }
    commands
}

fn make_window(
    ctx: &egui::Context,
    event_loop: &ActiveEventLoop,
    id: ViewportId,
    builder: &ViewportBuilder,
    new: &NewWindows<'_>,
) -> anyhow::Result<Float> {
    use anyhow::Context as _;
    // Shown once its accesskit adapter exists (screen readers).
    let attributes =
        egui_winit::create_winit_window_attributes(ctx, builder.clone()).with_visible(false);
    #[cfg(target_os = "macos")]
    let attributes =
        attributes.with_theme(Some(super::menu::title_theme(bae_ui::theme::is_light())));
    #[cfg(windows)]
    let attributes = {
        use winit::platform::windows::WindowAttributesExtWindows as _;
        let (title, _) = super::menu::native_themes(bae_ui::theme::is_light());
        let attributes = attributes
            .with_theme(Some(title))
            .with_enabled_buttons(winit::window::WindowButtons::CLOSE)
            .with_skip_taskbar(true);
        // Owned by the main window: above it, minimized and hidden with it.
        match super::dialogs::hwnd(new.owner) {
            Some(hwnd) => attributes.with_owner_window(hwnd.0 as isize),
            None => attributes,
        }
    };
    #[cfg(not(windows))]
    let _ = new.owner;
    let window = Arc::new(
        event_loop
            .create_window(attributes)
            .context("cannot create the window")?,
    );
    egui_winit::apply_viewport_builder_to_window(ctx, &window, builder);
    #[cfg(windows)]
    tool_window::install(&window)?;
    if cfg!(target_os = "macos") && new.active {
        window.set_window_level(winit::window::WindowLevel::AlwaysOnTop);
    }
    let surface = new.gpu.create_surface(window.clone())?;
    let size = window.inner_size();
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut surface = WindowSurface::new(new.gpu, surface, size.width, size.height, new.options)?;
    #[cfg(windows)]
    if let Some(hwnd) = super::dialogs::hwnd(&window) {
        surface.of_window(hwnd.0 as isize);
    }
    let mut state = egui_winit::State::new(
        ctx.clone(),
        id,
        &*window,
        Some(window.scale_factor() as f32),
        window.theme(),
        Some(new.gpu.limits().max_texture_dimension_2d as usize),
    );
    state.init_accesskit(event_loop, &window, new.proxy.for_window());
    window.set_visible(true);
    let mut info = ViewportInfo::default();
    egui_winit::update_viewport_info(&mut info, ctx, &window, true);
    Ok(Float {
        window,
        surface,
        state,
        info,
        builder: builder.clone(),
        typing: false,
        held: super::numpad::Held::default(),
        #[cfg(target_os = "macos")]
        control_click: false,
    })
}

/// The pointer on the screen and the left button, from the OS (a drag
/// leaving the window it started in: `bae_ui::dock::set_pointer`). In egui
/// points: `zoom` is the UI's zoom factor.
#[cfg(target_os = "macos")]
pub(super) fn os_pointer(_window: &Window, zoom: f32) -> Option<bae_ui::dock::ScreenPointer> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSPoint, NSRect};
    let event = AnyClass::get(c"NSEvent")?;
    let screen = AnyClass::get(c"NSScreen")?;
    // SAFETY: class methods of AppKit, on the main thread.
    let (at, buttons, height) = unsafe {
        let at: NSPoint = msg_send![event, mouseLocation];
        let buttons: usize = msg_send![event, pressedMouseButtons];
        let screens: *mut AnyObject = msg_send![screen, screens];
        if screens.is_null() {
            return None;
        }
        let count: usize = msg_send![screens, count];
        if count == 0 {
            return None;
        }
        let main: *mut AnyObject = msg_send![screens, objectAtIndex: 0usize];
        let frame: NSRect = msg_send![main, frame];
        (at, buttons, frame.size.height)
    };
    // AppKit counts up from the bottom of the main screen.
    Some(bae_ui::dock::ScreenPointer {
        pos: egui::pos2(at.x as f32 / zoom, (height - at.y) as f32 / zoom),
        down: buttons & 1 != 0,
    })
}

#[cfg(windows)]
pub(super) fn os_pointer(window: &Window, zoom: f32) -> Option<bae_ui::dock::ScreenPointer> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut at = POINT::default();
    // SAFETY: plain Win32 queries with a valid out pointer.
    let down = unsafe {
        GetCursorPos(&mut at).ok()?;
        (GetAsyncKeyState(i32::from(VK_LBUTTON.0)) as u16) & 0x8000 != 0
    };
    let scale = window.scale_factor() as f32 * zoom;
    Some(bae_ui::dock::ScreenPointer {
        pos: egui::pos2(at.x as f32 / scale, at.y as f32 / scale),
        down,
    })
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn os_pointer(_window: &Window, _zoom: f32) -> Option<bae_ui::dock::ScreenPointer> {
    None
}

/// A floating window following the pointer shows translucent (AE); macOS
/// only (on Windows a layered window does not take the GPU swap chain's
/// frames: it stays opaque).
#[cfg(target_os = "macos")]
pub(super) fn set_alpha(window: &Window, alpha: f32) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::AppKit(h)) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    let view: *mut AnyObject = h.ns_view.as_ptr().cast();
    // SAFETY: the window's own view, alive while the window is.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if !ns_window.is_null() {
            let _: () = msg_send![ns_window, setAlphaValue: f64::from(alpha)];
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn set_alpha(_window: &Window, _alpha: f32) {}

impl Floats {
    /// The window `translucent` shows translucent, the others opaque.
    pub fn set_translucent(&mut self, translucent: Option<ViewportId>) {
        if self.translucent == translucent {
            return;
        }
        if let Some(f) = self.translucent.and_then(|id| self.windows.get(&id)) {
            set_alpha(&f.window, 1.0);
        }
        // A window made this frame (Command-drag) is made translucent once
        // it exists.
        self.translucent = translucent.filter(|id| self.windows.contains_key(id));
        if let Some(f) = self.translucent.and_then(|id| self.windows.get(&id)) {
            set_alpha(&f.window, bae_ui::dock::DRAGGED_WINDOW_OPACITY);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use egui::{Pos2, Rect, Vec2, ViewportCommand, vec2};

    #[test]
    fn moving_the_tool_caption_does_not_send_the_last_position_back() {
        let mut saved = Pos2::new(1156.0, 73.0);
        let mut previous = ViewportBuilder::default().with_position(saved);
        let end = Pos2::new(1703.0, 163.0);
        for actual in [Pos2::new(1190.0, 78.0), end, end] {
            let info = ViewportInfo {
                outer_rect: Some(Rect::from_min_size(actual, vec2(440.0, 338.0))),
                ..Default::default()
            };
            let builder = ViewportBuilder::default().with_position(saved);
            assert!(window_commands(&mut previous, builder, &info).is_empty());
            saved = actual;
        }
        let builder = ViewportBuilder::default().with_position(Pos2::ZERO);
        assert!(matches!(
            window_commands(&mut previous, builder, &ViewportInfo::default()).as_slice(),
            [ViewportCommand::OuterPosition(p)] if *p == Pos2::ZERO
        ));
    }

    #[test]
    fn resizing_does_not_replay_the_previous_frame_but_panel_growth_still_works() {
        let initial = vec2(323.0, 247.0) / 1.5;
        let final_size = vec2(639.0, 451.0) / 1.5;
        let mut previous = ViewportBuilder::default().with_inner_size(initial);
        let mut resize = |requested: Vec2, observed: Vec2| {
            let info = ViewportInfo {
                inner_rect: Some(Rect::from_min_size(Pos2::ZERO, observed)),
                ..Default::default()
            };
            let builder = ViewportBuilder::default().with_inner_size(requested);
            window_commands(&mut previous, builder, &info)
                .into_iter()
                .find_map(|cmd| match cmd {
                    ViewportCommand::InnerSize(size) => Some(size),
                    _ => None,
                })
        };
        // The dock builds with the last observation, then reads this frame's size.
        let mut saved = initial;
        for actual in [vec2(300.0, 220.0), final_size, final_size, final_size] {
            assert_eq!(resize(saved, actual), None);
            saved = actual;
        }
        let grown = saved + vec2(100.0, 50.0);
        assert_eq!(resize(grown, saved), Some(grown));
        assert_eq!(resize(saved, grown), None);
        assert_eq!(resize(grown, grown), None);
    }
}

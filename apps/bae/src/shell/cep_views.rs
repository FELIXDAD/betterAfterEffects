//! The system WebView (WKWebView / WebView2, through wry) over each open
//! CEP panel (`crate::cep`): created when the panel is first drawn, moved
//! with it every frame, hidden while it is not drawn or something BAE draws
//! covers it, dropped when the panel closes. The page is served from its
//! bundle folder through the `bae-cep` scheme and talks to BAE through
//! `window.ipc` ([`bae_cep::bridge`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use bae_cep::bridge::{self, Message};
use bae_cep::menu::MenuItem;
use bae_ui::PanelId;
use wry::http::{Request, Response, header::CONTENT_TYPE};

use crate::cep::{Loaded, Placement};

/// The scheme pages are served through (`crate::cep::PAGE_ORIGIN`).
const SCHEME: &str = "bae-cep";

/// A path as a URL path: every segment percent-encoded.
fn url_path(path: &std::path::Path) -> String {
    path.components()
        .map(|c| {
            c.as_os_str()
                .to_string_lossy()
                .bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

struct View {
    webview: wry::WebView,
    loaded: Arc<Loaded>,
    /// Bounds (logical pixels) and visibility last given to the WebView.
    shown: Option<([f64; 4], bool)>,
    /// Whether the panel is drawn (its tab shown, also while something BAE
    /// draws covers it); the page hears `WindowVisibilityChanged` when this
    /// changes.
    drawn: bool,
    /// The page of an extension without a window: never shown, kept until
    /// it closes itself.
    background: bool,
    /// The window the WebView is in (its panel's: the main window's, or a
    /// floating panel window's).
    parent: egui::ViewportId,
}

/// The WebViews of the open CEP panels, and the menus their pages set.
#[derive(Default)]
pub(super) struct CepViews {
    views: HashMap<PanelId, View>,
    /// What pages posted, in order.
    inbox: Rc<RefCell<Vec<(PanelId, String)>>>,
    /// The context menus pages set.
    context_menus: HashMap<PanelId, Vec<MenuItem>>,
    /// The context menu shown last: its page and its items' ids.
    popup: Option<(PanelId, Vec<String>)>,
    /// The panels whose ☰ menu is open.
    flyouts_open: HashSet<PanelId>,
    /// The pages whose focus is in a text field or dropdown.
    text_focus: HashSet<PanelId>,
    /// Extensions without a window to start with the next sync, and whether
    /// those that start with BAE were.
    to_start: Vec<Arc<Loaded>>,
    activated: bool,
    /// Background pages that closed themselves since the last sync.
    stopped: Vec<PanelId>,
}

impl CepViews {
    /// After a frame: each placed panel's page over its area in its window
    /// (`windows`: the main window's or a floating panel window's; created
    /// the first time, told `pages`, moved into another window with its
    /// panel), the pages of panels not drawn hidden, those of closed panels
    /// (not in `open`) dropped. `zoom` turns egui points into the window's
    /// logical pixels; `wake` wakes the event loop when a page posts. Returns
    /// the panels whose pages were dropped.
    #[expect(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        window: &winit::window::Window,
        windows: &dyn Fn(egui::ViewportId) -> Option<Arc<winit::window::Window>>,
        zoom: f32,
        placements: Vec<Placement>,
        open: &[PanelId],
        pages: &crate::cep::PageInfo,
        wake: &Rc<dyn Fn()>,
    ) -> Vec<PanelId> {
        if !self.activated {
            self.activated = true;
            for loaded in &pages.extensions.0 {
                if loaded.is_background()
                    && crate::cep::APPLICATION_ACTIVATE
                        .iter()
                        .any(|e| loaded.starts_on(e))
                {
                    self.start(loaded.clone());
                }
            }
        }
        for loaded in std::mem::take(&mut self.to_start) {
            match loaded.trust.get() {
                None => {
                    self.to_start.push(loaded);
                    continue;
                }
                Some(Err(_)) => continue,
                Some(Ok(())) => {}
            }
            let panel = PanelId::new(loaded.key.clone());
            match self.create(window, &loaded, pages, None, &panel, wake) {
                Ok(webview) => {
                    self.views.insert(
                        panel,
                        View {
                            webview,
                            loaded,
                            shown: None,
                            drawn: false,
                            background: true,
                            parent: egui::ViewportId::ROOT,
                        },
                    );
                }
                Err(error) => tracing::warn!(
                    "the CEP extension {} cannot open its page: {error}",
                    loaded.extension.id
                ),
            }
        }
        let mut closed: Vec<PanelId> = self
            .views
            .iter()
            .filter(|(panel, view)| !view.background && !open.contains(panel))
            .map(|(panel, _)| panel.clone())
            .collect();
        closed.append(&mut self.stopped);
        for panel in &closed {
            self.views.remove(panel);
            self.context_menus.remove(panel);
            self.flyouts_open.remove(panel);
            self.text_focus.remove(panel);
        }
        for view in self.views.values_mut() {
            if !placements.iter().any(|p| p.key == view.loaded.key) {
                if view.drawn {
                    view.drawn = false;
                    evaluate(view, &bridge::visibility_changed(false));
                }
                show(view, None);
            }
        }
        for placement in placements {
            let bounds = [
                f64::from(placement.rect.min.x * zoom),
                f64::from(placement.rect.min.y * zoom),
                f64::from(placement.rect.width() * zoom),
                f64::from(placement.rect.height() * zoom),
            ];
            let Some(host) = windows(placement.viewport) else {
                continue;
            };
            if !self.views.contains_key(&placement.panel) {
                let Some(loaded) = pages.extensions.by_key(&placement.key) else {
                    continue;
                };
                match self.create(&host, loaded, pages, Some(bounds), &placement.panel, wake) {
                    Ok(webview) => {
                        self.views.insert(
                            placement.panel.clone(),
                            View {
                                webview,
                                loaded: loaded.clone(),
                                shown: Some((bounds, true)),
                                drawn: true,
                                background: false,
                                parent: placement.viewport,
                            },
                        );
                    }
                    Err(error) => {
                        tracing::warn!(
                            "the CEP panel {} cannot open its page: {error}",
                            loaded.extension.id
                        );
                        continue;
                    }
                }
            }
            if let Some(view) = self.views.get_mut(&placement.panel) {
                // Its panel moved into another window.
                if view.parent != placement.viewport && reparent(view, &host) {
                    view.parent = placement.viewport;
                    view.shown = None;
                }
                if !view.drawn {
                    view.drawn = true;
                    evaluate(view, &bridge::visibility_changed(true));
                }
                show(view, Some((bounds, !placement.covered)));
            }
        }
        closed
    }

    /// The user pressed the mouse in the window `viewport`, outside its
    /// pages: the keyboard is BAE's again. Windows leaves it with the page
    /// clicked last (a child window of its own), and what was typed went on
    /// going there.
    #[cfg(windows)]
    pub fn give_back_keyboard(&self, viewport: egui::ViewportId) {
        if let Some(view) = self.views.values().find(|v| v.parent == viewport)
            && let Err(error) = view.webview.focus_parent()
        {
            tracing::debug!("the keyboard stays with a CEP page: {error}");
        }
    }

    /// The window `panel`'s page is in.
    pub fn viewport_of(&self, panel: &PanelId) -> Option<egui::ViewportId> {
        self.views.get(panel).map(|v| v.parent)
    }

    /// A floating panel window closes: the pages in it go into `main`,
    /// hidden, until their panels are drawn again.
    pub fn move_out(&mut self, from: egui::ViewportId, main: &winit::window::Window) {
        for view in self.views.values_mut().filter(|v| v.parent == from) {
            show(view, None);
            if reparent(view, main) {
                view.parent = egui::ViewportId::ROOT;
                view.shown = None;
            }
        }
    }

    fn create(
        &self,
        window: &winit::window::Window,
        loaded: &Loaded,
        pages: &crate::cep::PageInfo,
        bounds: Option<[f64; 4]>,
        panel: &PanelId,
        wake: &Rc<dyn Fn()>,
    ) -> wry::Result<wry::WebView> {
        let folder = loaded.bundle.folder.clone();
        let file_access = loaded.extension.file_access();
        let main = loaded
            .extension
            .main_path
            .as_deref()
            .and_then(|p| p.strip_prefix(&folder).ok())
            .map(url_path)
            .unwrap_or_default();
        let (inbox, panel, wake) = (self.inbox.clone(), panel.clone(), wake.clone());
        let host = pages.host.page(&panel, loaded.extension.node());
        let [r, g, b, _] = bae_ui::theme::color::PANEL.to_array();
        let [x, y, w, h] = bounds.unwrap_or_default();
        wry::WebViewBuilder::new()
            .with_bounds(wry::Rect {
                position: wry::dpi::LogicalPosition::new(x, y).into(),
                size: wry::dpi::LogicalSize::new(w, h).into(),
            })
            .with_visible(bounds.is_some())
            // Windows: a page would take the keyboard as it opens.
            .with_focused(false)
            .with_background_color((r, g, b, 255))
            .with_initialization_script_for_main_only(
                bridge::bootstrap(&pages.constants(loaded)),
                true,
            )
            .with_asynchronous_custom_protocol(SCHEME.to_owned(), move |_, request, responder| {
                serve(&folder, file_access, &host, request, responder)
            })
            .with_ipc_handler(move |request: Request<String>| {
                inbox
                    .borrow_mut()
                    .push((panel.clone(), request.into_body()));
                wake();
            })
            .with_url(format!(
                "{}/{main}{}",
                crate::cep::PAGE_ORIGIN,
                loaded.extension.main_suffix
            ))
            .build_as_child(window)
    }

    /// What the pages posted since the last call.
    pub fn take(&self) -> Vec<(PanelId, Arc<Loaded>, Message)> {
        let posted = std::mem::take(&mut *self.inbox.borrow_mut());
        posted
            .into_iter()
            .filter_map(|(panel, text)| {
                let loaded = self.views.get(&panel)?.loaded.clone();
                match Message::parse(&text) {
                    Ok(message) => Some((panel, loaded, message)),
                    Err(error) => {
                        tracing::debug!("CEP panel {}: {error}: {text}", loaded.extension.id);
                        None
                    }
                }
            })
            .collect()
    }

    /// Runs `script` in the page of `panel`.
    pub fn run(&self, panel: &PanelId, script: &str) {
        if let Some(view) = self.views.get(panel) {
            evaluate(view, script);
        }
    }

    /// Runs `script(extension id)` in every page.
    pub fn broadcast(&self, script: impl Fn(&str) -> String) {
        for view in self.views.values() {
            evaluate(view, &script(&view.loaded.extension.id));
        }
    }

    /// The ☰ menus open this frame and the flyout items chosen: the pages
    /// hear of their menu opening and closing, and of the choice.
    pub fn flyouts(&mut self, open: Vec<PanelId>, chosen: Vec<(PanelId, String, String)>) {
        let open: HashSet<PanelId> = open.into_iter().collect();
        for (panel, id, name) in chosen {
            self.run(&panel, &bridge::flyout_clicked(&id, &name));
        }
        for panel in open.difference(&self.flyouts_open) {
            self.run(panel, &bridge::flyout_shown(true));
        }
        for panel in self.flyouts_open.difference(&open) {
            self.run(panel, &bridge::flyout_shown(false));
        }
        self.flyouts_open = open;
    }

    /// `setContextMenu` / `setContextMenuByJSON` of `panel`'s page.
    pub fn set_context_menu(&mut self, panel: &PanelId, items: Vec<MenuItem>) {
        self.context_menus.insert(panel.clone(), items);
    }

    /// `updateContextMenuItem` of `panel`'s page.
    pub fn update_context_menu(&mut self, panel: &PanelId, id: &str, enabled: bool, checked: bool) {
        if let Some(items) = self.context_menus.get_mut(panel) {
            bae_cep::menu::update(items, &|i| i.id.as_deref() == Some(id), enabled, checked);
        }
    }

    /// Shows the context menu of `panel`'s page at the mouse.
    pub fn show_context_menu(&mut self, window: &winit::window::Window, panel: &PanelId) {
        if let Some(items) = self.context_menus.get(panel) {
            let ids = popup_context_menu(window, items);
            self.popup = Some((panel.clone(), ids));
        }
    }

    /// Context menu item `index` ([`CONTEXT_MENU`]) was chosen: the page's
    /// callback gets its id.
    pub fn context_menu_chosen(&mut self, index: &str) {
        if let Some((panel, ids)) = self.popup.take()
            && let Some(id) = index.parse::<usize>().ok().and_then(|i| ids.get(i))
        {
            self.run(&panel, &bridge::context_clicked(id));
        }
    }

    /// Starts the page of `loaded`, an extension without a window, hidden
    /// (with the next sync), unless it runs.
    pub fn start(&mut self, loaded: Arc<Loaded>) {
        let running = self.views.values().any(|v| v.loaded.key == loaded.key)
            || self.to_start.iter().any(|l| l.key == loaded.key);
        if !running {
            self.to_start.push(loaded);
        }
    }

    /// Ends the background page of `panel` (`closeExtension()`); `false`
    /// when `panel` is a panel's.
    pub fn stop(&mut self, panel: &PanelId) -> bool {
        if !self.views.get(panel).is_some_and(|v| v.background) {
            return false;
        }
        self.views.remove(panel);
        self.stopped.push(panel.clone());
        true
    }

    /// A page's focus went into (`true`) or out of a text field or dropdown.
    pub fn set_text_focus(&mut self, panel: &PanelId, on: bool) {
        if on {
            self.text_focus.insert(panel.clone());
        } else {
            self.text_focus.remove(panel);
        }
    }

    /// macOS: whether the page with the keyboard has its focus in a text
    /// field: Edit ▸ Undo, Redo, Cut, Copy, Paste and Select All are then
    /// the page's ([`page_edit`]), else BAE's, as in CEP.
    #[cfg(target_os = "macos")]
    pub fn page_takes_edit_keys(&self, window: &winit::window::Window) -> bool {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        use wry::WebViewExtMacOS as _;

        let Some(responder) = keyboard_view(window) else {
            return false;
        };
        self.views.iter().any(|(panel, view)| {
            let webview = view.webview.webview();
            let webview: *mut AnyObject = objc2::rc::Retained::as_ptr(&webview).cast_mut().cast();
            // SAFETY: both are live views; NSView's query on the main thread.
            let inside: bool = unsafe { msg_send![responder, isDescendantOf: webview] };
            inside && self.text_focus.contains(panel)
        })
    }

    /// Whether a page waits to start until its signature is checked.
    pub fn waiting(&self) -> bool {
        !self.to_start.is_empty()
    }

    /// Whether there is nothing to sync: no page open or to start.
    pub fn is_idle(&self) -> bool {
        self.views.is_empty() && self.activated && self.to_start.is_empty()
    }
}

/// The prefix of the menu event ids of a page's context menu
/// (`cep.context.<index into the ids popup_context_menu returned>`).
pub const CONTEXT_MENU: &str = "cep.context.";

/// Shows `items`, a page's context menu, natively at the mouse. The choice
/// comes back as a menu event ([`CONTEXT_MENU`]); returns the page's ids of
/// the items by index. An item without an id is not shown (CEP).
pub fn popup_context_menu(window: &winit::window::Window, items: &[MenuItem]) -> Vec<String> {
    use muda::ContextMenu as _;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    fn add(menu: &muda::Submenu, items: &[MenuItem], ids: &mut Vec<String>) {
        for item in items {
            let appended = if item.is_separator() {
                menu.append(&muda::PredefinedMenuItem::separator())
            } else if !item.children.is_empty() {
                let sub = muda::Submenu::new(&item.label, item.enabled);
                add(&sub, &item.children, ids);
                menu.append(&sub)
            } else if let Some(id) = &item.id {
                let menu_id = format!("{CONTEXT_MENU}{}", ids.len());
                ids.push(id.clone());
                if item.checkable {
                    menu.append(&muda::CheckMenuItem::with_id(
                        menu_id,
                        &item.label,
                        item.enabled,
                        item.checked,
                        None,
                    ))
                } else {
                    menu.append(&muda::MenuItem::with_id(
                        menu_id,
                        &item.label,
                        item.enabled,
                        None,
                    ))
                }
            } else {
                continue;
            };
            appended.expect("a new item appends to a new menu");
        }
    }

    let menu = muda::Submenu::new("", true);
    let mut ids = Vec::new();
    add(&menu, items, &mut ids);
    match window.window_handle().map(|h| h.as_raw()) {
        #[cfg(target_os = "macos")]
        // SAFETY: the window's own view, alive while the window is.
        Ok(RawWindowHandle::AppKit(h)) => unsafe {
            menu.show_context_menu_for_nsview(h.ns_view.as_ptr().cast_const(), None);
        },
        #[cfg(windows)]
        // SAFETY: the window's own handle, alive while the window is.
        Ok(RawWindowHandle::Win32(h)) => unsafe {
            menu.show_context_menu_for_hwnd(h.hwnd.get(), None);
        },
        _ => {}
    }
    ids
}

/// macOS: the view inside a page's WebView that has the keyboard (the
/// window's first responder, when it is not the window's own view).
#[cfg(target_os = "macos")]
fn keyboard_view(window: &winit::window::Window) -> Option<*mut objc2::runtime::AnyObject> {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(RawWindowHandle::AppKit(h)) = window.window_handle().map(|h| h.as_raw()) else {
        return None;
    };
    let view: *mut AnyObject = h.ns_view.as_ptr().cast();
    // SAFETY: the window's own view, alive while the window is; plain
    // AppKit queries on the main thread.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return None;
        }
        let responder: *mut AnyObject = msg_send![ns_window, firstResponder];
        (!responder.is_null() && responder != view && responder != ns_window).then_some(responder)
    }
}

/// macOS: Edit menu command `action` (Undo, Redo, Cut, Copy, Paste, Select
/// All) for the page that has the keyboard in a text field
/// ([`CepViews::page_takes_edit_keys`]): the menu
/// takes their key equivalents before the page sees them, so they go to it
/// as the standard editing actions, as in any Mac app.
#[cfg(target_os = "macos")]
pub fn page_edit(action: &str) {
    use objc2::runtime::{AnyClass, AnyObject, Sel};
    use objc2::{msg_send, sel};

    let selector: Sel = match action {
        bae_ui::action::ids::UNDO => sel!(undo:),
        bae_ui::action::ids::REDO => sel!(redo:),
        "edit.cut" => sel!(cut:),
        "edit.copy" => sel!(copy:),
        "edit.paste" => sel!(paste:),
        _ => sel!(selectAll:),
    };
    let none: *mut AnyObject = std::ptr::null_mut();
    let app_class = AnyClass::get(c"NSApplication").expect("AppKit");
    // SAFETY: NSApp sends a standard action along the responder chain, on
    // the main thread.
    unsafe {
        let app: *mut AnyObject = msg_send![app_class, sharedApplication];
        let _sent: bool = msg_send![app, sendAction: selector, to: none, from: none];
    }
}

/// Runs `script` in the view's page.
fn evaluate(view: &View, script: &str) {
    if let Err(error) = view.webview.evaluate_script(script) {
        tracing::warn!(
            "CEP panel {}: running script in the page failed: {error}",
            view.loaded.extension.id
        );
    }
}

/// Moves and shows (`Some((bounds, true))`) or hides the WebView, when that
/// changed.
/// Moves a page's WebView into `window`.
fn reparent(view: &View, window: &winit::window::Window) -> bool {
    #[cfg(target_os = "macos")]
    let moved = {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use wry::WebViewExtMacOS as _;
        let Ok(RawWindowHandle::AppKit(h)) = window.window_handle().map(|h| h.as_raw()) else {
            return false;
        };
        let ns_view: *mut AnyObject = h.ns_view.as_ptr().cast();
        // SAFETY: the window's own view, alive while the window is.
        let ns_window: *mut AnyObject = unsafe { msg_send![ns_view, window] };
        if ns_window.is_null() {
            return false;
        }
        view.webview.reparent(ns_window.cast())
    };
    #[cfg(windows)]
    let moved = {
        use wry::WebViewExtWindows as _;
        let Some(hwnd) = super::dialogs::hwnd(window) else {
            return false;
        };
        view.webview.reparent(hwnd.0 as isize)
    };
    match moved {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                "CEP panel {}: moving the WebView to another window failed: {error}",
                view.loaded.extension.id
            );
            false
        }
    }
}

fn show(view: &mut View, state: Option<([f64; 4], bool)>) {
    let visible = state.is_some_and(|(_, v)| v);
    let bounds = state.map(|(b, _)| b);
    let (old_bounds, old_visible) = view.shown.map_or((None, false), |(b, v)| (Some(b), v));
    if let Some([x, y, w, h]) = bounds
        && old_bounds != bounds
    {
        let moved = view.webview.set_bounds(wry::Rect {
            position: wry::dpi::LogicalPosition::new(x, y).into(),
            size: wry::dpi::LogicalSize::new(w, h).into(),
        });
        if let Err(error) = moved {
            tracing::warn!(
                "CEP panel {}: moving the WebView failed: {error}",
                view.loaded.extension.id
            );
        }
    }
    if visible != old_visible
        && let Err(error) = view.webview.set_visible(visible)
    {
        tracing::warn!(
            "CEP panel {}: showing or hiding the WebView failed: {error}",
            view.loaded.extension.id
        );
    }
    view.shown = bounds
        .map(|b| (b, visible))
        .or(view.shown.map(|(b, _)| (b, false)));
}

/// A page request (on the UI thread): a synchronous call (`/__host/…`),
/// else the bundle's file. The open and save dialogs are modal, so they are
/// shown here; files, programs (`execSync` waits for its program) and page
/// files are answered from a thread of their own, the UI goes on meanwhile.
fn serve(
    folder: &std::path::Path,
    file_access: bool,
    host: &Arc<crate::cep::PageCalls>,
    request: Request<Vec<u8>>,
    responder: wry::RequestAsyncResponder,
) {
    let path = request.uri().path().to_owned();
    if path.starts_with("/__host/dialog/") {
        responder.respond(answer(host, &path, request.body()));
        return;
    }
    let (folder, host) = (folder.to_owned(), host.clone());
    std::thread::spawn(move || {
        let local = path.strip_prefix("/__file/").filter(|_| file_access);
        responder.respond(if path.starts_with("/__host/") {
            answer(&host, &path, request.body())
        } else {
            let file = match local {
                Some(encoded) => crate::cep::local_file(encoded),
                None => crate::cep::page_file(&folder, &path),
            };
            match file {
                Some((bytes, mime)) => Response::builder()
                    .status(200)
                    .header(CONTENT_TYPE, mime)
                    .body(bytes),
                None => Response::builder().status(404).body(Vec::new()),
            }
            .expect("a response from status, header and body")
        });
    });
}

/// The answer to synchronous call `path` (`/__host/<call>`).
fn answer(host: &crate::cep::PageCalls, path: &str, body: &[u8]) -> Response<Vec<u8>> {
    let call = &path["/__host/".len()..];
    match host.call(call, body) {
        Some(answer) => Response::builder()
            .status(200)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .body(answer.to_string().into_bytes()),
        None => Response::builder().status(404).body(Vec::new()),
    }
    .expect("a response from status, header and body")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_urls_encode_each_segment() {
        assert_eq!(
            url_path(std::path::Path::new("client 1/索引.html")),
            "client%201/%E7%B4%A2%E5%BC%95.html"
        );
    }
}

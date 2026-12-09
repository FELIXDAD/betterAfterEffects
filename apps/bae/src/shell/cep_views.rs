//! The system WebView (WKWebView / WebView2, through wry) over each open
//! CEP panel (`crate::cep`): created when the panel is first drawn, moved
//! with it every frame, hidden while it is not drawn or something BAE draws
//! covers it, dropped when the panel closes. The page is served from its
//! bundle folder through the `bae-cep` scheme and talks to BAE through
//! `window.ipc` ([`bae_cep::bridge`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use bae_cep::bridge::{self, Message};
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
}

/// The WebViews of the open CEP panels.
#[derive(Default)]
pub(super) struct CepViews {
    views: HashMap<PanelId, View>,
    /// What pages posted, in order.
    inbox: Rc<RefCell<Vec<(PanelId, String)>>>,
}

impl CepViews {
    /// After a frame: each placed panel's page over its area (created the
    /// first time, told `pages`), the pages of panels not drawn hidden, those
    /// of closed panels (not in `open`) dropped. `zoom` turns egui points
    /// into the window's logical pixels; `wake` wakes the event loop when a
    /// page posts. Returns the panels whose pages were dropped.
    pub fn sync(
        &mut self,
        window: &winit::window::Window,
        zoom: f32,
        placements: Vec<Placement>,
        open: &[PanelId],
        pages: &crate::cep::PageInfo,
        wake: &Rc<dyn Fn()>,
    ) -> Vec<PanelId> {
        let closed: Vec<PanelId> = self
            .views
            .keys()
            .filter(|panel| !open.contains(panel))
            .cloned()
            .collect();
        for panel in &closed {
            self.views.remove(panel);
        }
        for view in self.views.values_mut() {
            if !placements.iter().any(|p| p.key == view.loaded.key) {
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
            if !self.views.contains_key(&placement.panel) {
                let Some(loaded) = pages.extensions.by_key(&placement.key) else {
                    continue;
                };
                match self.create(window, loaded, pages, bounds, &placement.panel, wake) {
                    Ok(webview) => {
                        self.views.insert(
                            placement.panel.clone(),
                            View {
                                webview,
                                loaded: loaded.clone(),
                                shown: Some((bounds, true)),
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
                show(view, Some((bounds, !placement.covered)));
            }
        }
        closed
    }

    fn create(
        &self,
        window: &winit::window::Window,
        loaded: &Loaded,
        pages: &crate::cep::PageInfo,
        [x, y, w, h]: [f64; 4],
        panel: &PanelId,
        wake: &Rc<dyn Fn()>,
    ) -> wry::Result<wry::WebView> {
        let folder = loaded.bundle.folder.clone();
        let main = loaded
            .extension
            .main_path
            .as_deref()
            .and_then(|p| p.strip_prefix(&folder).ok())
            .map(url_path)
            .unwrap_or_default();
        let (inbox, panel, wake) = (self.inbox.clone(), panel.clone(), wake.clone());
        let host = pages.host.clone();
        let caller = panel.clone();
        let [r, g, b, _] = bae_ui::theme::color::PANEL.to_array();
        wry::WebViewBuilder::new()
            .with_bounds(wry::Rect {
                position: wry::dpi::LogicalPosition::new(x, y).into(),
                size: wry::dpi::LogicalSize::new(w, h).into(),
            })
            .with_background_color((r, g, b, 255))
            .with_initialization_script_for_main_only(
                bridge::bootstrap(&pages.constants(loaded)),
                true,
            )
            .with_asynchronous_custom_protocol(SCHEME.to_owned(), move |_, request, responder| {
                serve(&folder, &host, &caller, request, responder)
            })
            .with_ipc_handler(move |request: Request<String>| {
                inbox
                    .borrow_mut()
                    .push((panel.clone(), request.into_body()));
                wake();
            })
            .with_url(format!("{}/{main}", crate::cep::PAGE_ORIGIN))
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

    /// Whether a CEP panel's page is open.
    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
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
    host: &Arc<crate::cep::HostCalls>,
    panel: &PanelId,
    request: Request<Vec<u8>>,
    responder: wry::RequestAsyncResponder,
) {
    let path = request.uri().path().to_owned();
    if path.starts_with("/__host/dialog/") {
        responder.respond(answer(host, panel, &path, request.body()));
        return;
    }
    let (folder, host, panel) = (folder.to_owned(), host.clone(), panel.clone());
    std::thread::spawn(move || {
        responder.respond(if path.starts_with("/__host/") {
            answer(&host, &panel, &path, request.body())
        } else {
            match crate::cep::page_file(&folder, &path) {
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
fn answer(
    host: &crate::cep::HostCalls,
    panel: &PanelId,
    path: &str,
    body: &[u8],
) -> Response<Vec<u8>> {
    let call = &path["/__host/".len()..];
    match host.call(panel, call, body) {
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

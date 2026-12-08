//! CEP extension panels (`bae-cep`): found at startup in CEP's extension
//! folders, listed in Window ▸ Extensions, docked like BAE's own panels. A
//! panel only claims its area; the shell (`shell::cep_views`) shows the
//! extension's page there in the system WebView and answers the page.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bae_app::AppBuilder;
use bae_cep::{Bundle, Extension, Rules, UiKind};
use bae_platform::AppDirs;
use bae_ui::{Panel, PanelContext, PanelId, PanelKind};
use serde_json::json;

/// The After Effects version BAE answers as (host ranges, `appVersion`).
pub const HOST_VERSION: &str = "26.2.0";

/// An extension BAE loaded.
#[derive(Debug)]
pub struct Loaded {
    /// Its panel kind (`cep.<hex of the extension id>`).
    pub key: String,
    pub bundle: Arc<Bundle>,
    pub extension: Extension,
}

/// Every loaded extension (an app resource).
#[derive(Debug, Default)]
pub struct Extensions(pub Vec<Arc<Loaded>>);

impl Extensions {
    pub fn by_key(&self, key: &str) -> Option<&Arc<Loaded>> {
        self.0.iter().find(|l| l.key == key)
    }

    pub fn by_id(&self, id: &str) -> Option<&Arc<Loaded>> {
        self.0.iter().find(|l| l.extension.id == id)
    }
}

/// Where an open CEP panel was drawn in a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub panel: PanelId,
    pub key: String,
    /// The panel's area in egui points.
    pub rect: egui::Rect,
    /// Something BAE draws (a menu, a dialog, a floating panel) lies over
    /// part of it: the WebView, always above, hides meanwhile.
    pub covered: bool,
}

/// The placements of the frame being drawn (an app resource).
#[derive(Debug, Default)]
pub struct Placements(Mutex<Vec<Placement>>);

impl Placements {
    /// This frame's placements, emptying the list for the next.
    pub fn take(&self) -> Vec<Placement> {
        std::mem::take(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// The extension folders: CEP's, or for a relocated BAE (`BAE_HOME`, tests)
/// `<data>/CEP/extensions` only.
fn folders(dirs: &AppDirs) -> Vec<PathBuf> {
    if dirs.portable {
        return vec![dirs.data.join("CEP/extensions")];
    }
    let home = std::env::home_dir().unwrap_or_default();
    let app_data = std::env::var_os("APPDATA").map(PathBuf::from);
    bae_cep::discover::folders(&home, app_data.as_deref())
}

/// The locale menu names are read in.
pub fn locale() -> &'static str {
    match bae_ui::i18n::lang() {
        bae_ui::Lang::Zh => "zh_CN",
        _ => "en_US",
    }
}

/// Finds the extensions AE would load and registers a panel and a Window ▸
/// Extensions item for each one with a panel.
pub fn install(app: &mut AppBuilder) {
    let Some(dirs) = app.resource::<AppDirs>().cloned() else {
        return;
    };
    let found = bae_cep::discover::scan(
        &folders(&dirs),
        &Rules {
            host_version: HOST_VERSION,
            debug_mode: debug_mode(),
            locale: locale(),
        },
    );
    for skipped in &found.skipped {
        tracing::info!(
            "CEP extension {} is not loaded: {}",
            skipped.folder.display(),
            skipped.reason
        );
    }
    let owner = app.current_owner();
    let panels = app.registry::<PanelKind>();
    let menu = app.registry::<bae_ui::MenuItemSpec>();
    let placements = Arc::new(Placements::default());
    // Window ▸ Extensions lists them by name, as AE does.
    let mut panels_found: Vec<(String, Arc<Bundle>, Extension)> = found
        .bundles
        .into_iter()
        .map(Arc::new)
        .flat_map(|bundle| {
            bundle
                .extensions
                .clone()
                .into_iter()
                .filter(|e| matches!(e.kind, UiKind::Panel | UiKind::Modeless))
                .filter(|e| e.main_path.is_some())
                .filter_map(move |e| Some((e.menu.clone()?, bundle.clone(), e)))
        })
        .collect();
    panels_found.sort_by_key(|(title, ..)| title.to_lowercase());
    let mut loaded = Vec::new();
    for (order, (title, bundle, extension)) in panels_found.into_iter().enumerate() {
        let key = format!(
            "cep.{}",
            extension
                .id
                .bytes()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let item = bae_ui::MenuItemSpec::new(
            &["Window", "Extensions"],
            &title,
            bae_ui::action::ids::OPEN_PANEL,
        )
        .params(json!({ "id": key }))
        .order(order as i32)
        .workspace(bae_ui_motion::menus::WORKSPACE);
        let _ = menu.replace(owner.clone(), format!("menu.window.{key}"), Arc::new(item));
        let (panel_key, placements) = (key.clone(), placements.clone());
        let kind = PanelKind::new(title, move |_| {
            Box::new(CepPanel {
                key: panel_key.clone(),
                placements: placements.clone(),
            })
        });
        let _ = panels.replace(owner.clone(), key.clone(), Arc::new(kind));
        tracing::info!(
            "CEP extension {} ({})",
            extension.id,
            bundle.folder.display()
        );
        loaded.push(Arc::new(Loaded {
            key,
            bundle,
            extension,
        }));
    }
    app.insert_resource(Arc::new(Extensions(loaded)));
    app.insert_resource(placements);
}

/// A CEP panel: its area, for the WebView the shell puts over it.
struct CepPanel {
    key: String,
    placements: Arc<Placements>,
}

impl Panel for CepPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, egui::Sense::hover());
        let covered = bae_ui::panel::modal_open(ui.ctx()) || covered(ui.ctx(), rect, ui.layer_id());
        self.placements
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Placement {
                panel: cx.panel.clone(),
                key: self.key.clone(),
                rect,
                covered,
            });
    }
}

/// Whether another layer is on top somewhere in `rect` (sampled on a grid:
/// menus, dialogs and floating panels are rectangles).
fn covered(ctx: &egui::Context, rect: egui::Rect, layer: egui::LayerId) -> bool {
    const STEPS: usize = 6;
    (0..=STEPS).any(|i| {
        (0..=STEPS).any(|j| {
            let at = rect.min
                + egui::vec2(
                    rect.width() * i as f32 / STEPS as f32,
                    rect.height() * j as f32 / STEPS as f32,
                );
            let inside = rect.shrink(1.0).clamp(at);
            ctx.layer_id_at(inside).is_some_and(|top| top != layer)
        })
    })
}

/// `PlayerDebugMode` of CEP 12 is `1`: unsigned extensions load, as in AE.
#[cfg(target_os = "macos")]
fn debug_mode() -> bool {
    use objc2::AnyThread as _;
    use objc2_foundation::{NSString, NSUserDefaults};
    let defaults = NSUserDefaults::initWithSuiteName(
        NSUserDefaults::alloc(),
        Some(&NSString::from_str("com.adobe.CSXS.12")),
    );
    defaults
        .and_then(|d| d.stringForKey(&NSString::from_str("PlayerDebugMode")))
        .is_some_and(|v| v.to_string() == "1")
}

/// `PlayerDebugMode` of CEP 12 is `1` (`HKCU\Software\Adobe\CSXS.12`).
#[cfg(windows)]
fn debug_mode() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 8];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: the buffer and its byte length are valid for the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Adobe\CSXS.12"),
            w!("PlayerDebugMode"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    read.is_ok() && buf[0] == u16::from(b'1') && buf[1] == 0
}

#[cfg(not(any(target_os = "macos", windows)))]
fn debug_mode() -> bool {
    false
}

/// What every page is told at the start: the host (version, UI locale,
/// skin from BAE's theme), where the system paths point, the loaded
/// extensions.
pub struct PageInfo {
    pub extensions: Arc<Extensions>,
    environment: String,
    user_data: PathBuf,
    common_files: PathBuf,
    documents: PathBuf,
    executable: PathBuf,
    /// `getExtensions()`.
    infos: Vec<serde_json::Value>,
}

impl PageInfo {
    pub fn new(extensions: Arc<Extensions>) -> Self {
        use bae_ui::theme::color;
        let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
        let host = bae_cep::host::Host {
            version: HOST_VERSION.to_owned(),
            locale: locale().to_owned(),
            skin: bae_cep::host::Skin {
                panel_background: rgb(color::PANEL),
                app_bar_background: rgb(color::TITLE_BAR),
                highlight: rgb(color::ACCENT),
                font_family: if cfg!(windows) {
                    "Segoe UI".to_owned()
                } else {
                    ".AppleSystemUIFont".to_owned()
                },
                font_size: 10.0,
            },
        };
        let home = std::env::home_dir().unwrap_or_default();
        let (user_data, common_files) = if cfg!(windows) {
            (
                std::env::var_os("APPDATA").map_or_else(|| home.clone(), PathBuf::from),
                std::env::var_os("CommonProgramFiles").map_or_else(
                    || PathBuf::from(r"C:\Program Files\Common Files"),
                    PathBuf::from,
                ),
            )
        } else {
            (
                home.join("Library/Application Support"),
                PathBuf::from("/Library/Application Support"),
            )
        };
        PageInfo {
            environment: bae_cep::host::environment(&host),
            user_data,
            common_files,
            documents: home.join("Documents"),
            executable: std::env::current_exe().unwrap_or_default(),
            infos: extensions
                .0
                .iter()
                .map(|l| bae_cep::host::extension_info(&l.bundle, &l.extension))
                .collect(),
            extensions,
        }
    }

    /// `getHostEnvironment()`'s answer.
    pub fn environment(&self) -> String {
        self.environment.clone()
    }

    /// The constants of `loaded`'s page.
    pub fn constants(&self, loaded: &Loaded) -> bae_cep::bridge::PageConstants {
        let application = self.executable.parent().unwrap_or(&self.executable);
        bae_cep::bridge::PageConstants {
            extension_id: loaded.extension.id.clone(),
            host_environment: self.environment.clone(),
            system_paths: bae_cep::host::system_paths(
                &bae_cep::host::SystemPaths {
                    user_data: &self.user_data,
                    common_files: &self.common_files,
                    my_documents: &self.documents,
                    application,
                    host_application: &self.executable,
                },
                &loaded.bundle.folder,
            ),
            extensions: self.infos.clone(),
            resource_bundle: json!(loaded.bundle.messages),
            title: loaded.extension.menu.clone().unwrap_or_default(),
        }
    }
}

/// The script one `evalScript` runs: the extension's host script, then the
/// page's code (whose value is the result). Until bae-script keeps a
/// session per extension, the host script runs again each time.
pub fn eval_source(loaded: &Loaded, code: &str) -> String {
    match &loaded.extension.script_path {
        Some(path) => format!("$.evalFile({});\n{code}", json!(path.to_string_lossy())),
        None => code.to_owned(),
    }
}

/// The page's file for a request `path` (`/client/index.html`) inside the
/// extension's bundle, and its content type; `None` outside the bundle or
/// when it does not exist.
pub fn page_file(bundle: &std::path::Path, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let decoded = percent_decode(path.trim_start_matches('/'));
    let relative = std::path::Path::new(&decoded);
    if relative
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let file = bundle.join(relative);
    let bytes = std::fs::read(&file).ok()?;
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "html" | "htm" => "text/html",
        "js" | "mjs" | "jsx" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "xml" => "application/xml",
        "txt" | "properties" => "text/plain",
        _ => "application/octet-stream",
    };
    Some((bytes, mime))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_served_from_their_bundle_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("client 1")).unwrap();
        std::fs::write(dir.path().join("client 1/索引.html"), "<p>hi</p>").unwrap();
        let (bytes, mime) = page_file(dir.path(), "/client%201/%E7%B4%A2%E5%BC%95.html").unwrap();
        assert_eq!(
            (bytes.as_slice(), mime),
            (b"<p>hi</p>".as_slice(), "text/html")
        );
        assert!(page_file(dir.path(), "/../secret.txt").is_none());
        assert!(page_file(dir.path(), "/client%201/missing.js").is_none());
    }

    #[test]
    fn eval_runs_the_host_script_first() {
        let bundle = Arc::new(Bundle {
            id: "b".into(),
            version: "1".into(),
            folder: "/ext".into(),
            hosts: Vec::new(),
            extensions: Vec::new(),
            messages: Default::default(),
        });
        let extension = |script: Option<&str>| Extension {
            id: "x".into(),
            version: None,
            kind: UiKind::Panel,
            menu: None,
            main_path: None,
            script_path: script.map(PathBuf::from),
            size: None,
            min_size: None,
            max_size: None,
            icons: Default::default(),
            auto_visible: false,
            start_on: Vec::new(),
            cef_args: Vec::new(),
        };
        let loaded = |script| Loaded {
            key: "cep.78".into(),
            bundle: bundle.clone(),
            extension: extension(script),
        };
        assert_eq!(
            eval_source(&loaded(Some("/ext/host/主.jsx")), "go()"),
            "$.evalFile(\"/ext/host/主.jsx\");\ngo()"
        );
        assert_eq!(eval_source(&loaded(None), "go()"), "go()");
    }
}

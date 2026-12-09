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
        std::mem::take(&mut self.0.lock().unwrap())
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
        menu.replace(owner.clone(), format!("menu.window.{key}"), Arc::new(item))
            .expect("valid menu id");
        let (panel_key, placements) = (key.clone(), placements.clone());
        let kind = PanelKind::new(title, move |_| {
            Box::new(CepPanel {
                key: panel_key.clone(),
                placements: placements.clone(),
            })
        });
        panels
            .replace(owner.clone(), key.clone(), Arc::new(kind))
            .expect("valid panel id");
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
        self.placements.0.lock().unwrap().push(Placement {
            panel: cx.panel.clone(),
            key: self.key.clone(),
            rect,
            covered,
        });
    }
}

/// Whether another layer is on top somewhere in `rect` (sampled on a grid:
/// menus, dialogs and floating panels are rectangles), above `layer`.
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
            // Only what is drawn at the panel's order or above covers it: a
            // floating window's rounded corner shows the dock below.
            ctx.layer_id_at(inside)
                .is_some_and(|top| top != layer && top.order >= layer.order)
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
    /// Answers the pages' synchronous calls.
    pub host: Arc<HostCalls>,
    environment: String,
    user_data: PathBuf,
    common_files: PathBuf,
    documents: PathBuf,
    executable: PathBuf,
    /// `getExtensions()`.
    infos: Vec<serde_json::Value>,
}

impl PageInfo {
    pub fn new(extensions: Arc<Extensions>, host: Arc<HostCalls>) -> Self {
        use bae_ui::theme::color;
        let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
        let described = bae_cep::host::Host {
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
            environment: bae_cep::host::environment(&described),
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
            host,
        }
    }

    /// `getHostEnvironment()`'s answer.
    pub fn environment(&self) -> String {
        self.environment.clone()
    }

    /// The constants of `loaded`'s page.
    pub fn constants(&self, loaded: &Loaded) -> bae_cep::bridge::PageConstants {
        let application = self.executable.parent().unwrap_or(&self.executable);
        let page = loaded
            .extension
            .main_path
            .clone()
            .unwrap_or_else(|| loaded.bundle.folder.clone());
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
            host_origin: PAGE_ORIGIN.to_owned(),
            node: loaded.extension.node(),
            platform: if cfg!(windows) { "win32" } else { "darwin" }.to_owned(),
            home: std::env::home_dir()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            temp: std::env::temp_dir().to_string_lossy().into_owned(),
            extension_folder: loaded.bundle.folder.to_string_lossy().into_owned(),
            page_file: page.to_string_lossy().into_owned(),
            page_folder: page
                .parent()
                .unwrap_or(&loaded.bundle.folder)
                .to_string_lossy()
                .into_owned(),
        }
    }
}

/// The origin of the pages' URLs (wry serves custom schemes as
/// `http://<scheme>.<host>` on Windows).
pub const PAGE_ORIGIN: &str = if cfg!(windows) {
    "http://bae-cep.localhost"
} else {
    "bae-cep://localhost"
};

/// The pages' synchronous calls (`cep.fs`, `cep.process`, `cep.util`,
/// Node's `fs` and `child_process`): `/__host/<path>` with a JSON body,
/// answered with CEP's `{err, data}`. Programs' output goes to their page
/// through the outbox, which the shell empties when woken.
pub struct HostCalls {
    prefs: Arc<bae_prefs::PrefsStore>,
    processes: bae_cep::process::Processes,
    outbox: Arc<Mutex<Vec<(PanelId, String)>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl HostCalls {
    pub fn new(prefs: Arc<bae_prefs::PrefsStore>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        HostCalls {
            prefs,
            processes: Default::default(),
            outbox: Default::default(),
            wake: Arc::new(wake),
        }
    }

    /// Scripts to run in pages since the last call (programs' output).
    pub fn take_outbox(&self) -> Vec<(PanelId, String)> {
        std::mem::take(&mut self.outbox.lock().unwrap())
    }

    /// AE's rule for scripts: writing files and running programs need
    /// Preferences ▸ Scripting & Expressions ▸ Allow Scripts to Write Files
    /// and Access Network.
    fn allowed(&self) -> bool {
        self.prefs
            .current()
            .bool("scripting_expressions.allow_scripts_to_write_files")
    }

    /// The answer to `path` (`fs/readFile`, `process/create`,
    /// `util/openURL`) from `panel`'s page; `None` for an unknown path.
    pub fn call(&self, panel: &PanelId, path: &str, body: &[u8]) -> Option<serde_json::Value> {
        let args: serde_json::Value = serde_json::from_slice(body).unwrap_or(json!({}));
        if let Some(op) = path.strip_prefix("fs/") {
            return Some(bae_cep::fs::call(op, &args, self.allowed()));
        }
        if let Some(op) = path.strip_prefix("process/") {
            return Some(self.process(panel, op, &args));
        }
        #[cfg(any(target_os = "macos", windows))]
        if let Some(kind) = path.strip_prefix("dialog/") {
            return Some(file_dialog(kind, &args));
        }
        match path {
            "util/openURL" => {
                let url = args.get("url").and_then(|u| u.as_str()).unwrap_or("");
                let web = ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|scheme| url.starts_with(scheme));
                if !web {
                    return Some(json!({ "err": 201 }));
                }
                bae_platform::open(std::path::Path::new(url));
                Some(json!({ "err": 0 }))
            }
            _ => None,
        }
    }
}

/// `cep.fs.showOpenDialog(Ex)` / `showSaveDialogEx`: the system's file
/// picker (modal; the page waits for it). `kind` is `open` or `save`.
#[cfg(any(target_os = "macos", windows))]
fn file_dialog(kind: &str, args: &serde_json::Value) -> serde_json::Value {
    let text = |key: &str| args.get(key).and_then(|v| v.as_str()).unwrap_or("");
    let mut dialog = rfd::FileDialog::new();
    if !text("title").is_empty() {
        dialog = dialog.set_title(text("title"));
    }
    if !text("initialPath").is_empty() {
        dialog = dialog.set_directory(text("initialPath"));
    }
    let types: Vec<String> = args
        .get("fileTypes")
        .and_then(|t| t.as_array())
        .map(|t| {
            t.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if !types.is_empty() {
        dialog = dialog.add_filter(text("friendlyFilePrefix"), &types);
    }
    let paths: Vec<std::path::PathBuf> = if kind == "save" {
        if !text("defaultName").is_empty() {
            dialog = dialog.set_file_name(text("defaultName"));
        }
        dialog.save_file().into_iter().collect()
    } else if args.get("chooseDirectory").and_then(|v| v.as_bool()) == Some(true) {
        dialog.pick_folder().into_iter().collect()
    } else if args.get("allowMultiple").and_then(|v| v.as_bool()) == Some(true) {
        dialog.pick_files().unwrap_or_default()
    } else {
        dialog.pick_file().into_iter().collect()
    };
    let paths: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if kind == "save" {
        json!({ "err": 0, "data": paths.first().cloned().unwrap_or_default() })
    } else {
        json!({ "err": 0, "data": paths })
    }
}

impl HostCalls {
    fn process(&self, panel: &PanelId, op: &str, args: &serde_json::Value) -> serde_json::Value {
        let pid = args.get("pid").and_then(|p| p.as_u64()).unwrap_or(0) as u32;
        let flag = |ok: bool| json!({ "err": if ok { 0 } else { 1 } });
        match op {
            "isRunning" => json!({ "err": 0, "data": self.processes.is_running(pid) }),
            "terminate" => flag(self.processes.terminate(pid)),
            "stdin" => flag(
                self.processes
                    .write_stdin(pid, args.get("data").and_then(|d| d.as_str()).unwrap_or(""))
                    .is_ok(),
            ),
            _ if !self.allowed() => json!({ "err": bae_cep::fs::err::CANT_WRITE }),
            "create" => {
                let list: Vec<String> = args
                    .get("args")
                    .and_then(|a| a.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let (outbox, wake, panel) = (self.outbox.clone(), self.wake.clone(), panel.clone());
                let created = self.processes.create(&list, move |pid, output| {
                    use bae_cep::process::Output;
                    let (kind, data) = match output {
                        Output::Stdout(text) => ("stdout", json!(text)),
                        Output::Stderr(text) => ("stderr", json!(text)),
                        Output::Quit(code) => ("quit", json!(code)),
                    };
                    let script = format!("window.__bae_cep.process({pid}, \"{kind}\", {data});");
                    outbox.lock().unwrap().push((panel.clone(), script));
                    wake();
                });
                match created {
                    Ok(pid) => json!({ "err": 0, "data": pid }),
                    Err(error) => {
                        tracing::info!("CEP panel: {list:?}: {error}");
                        json!({ "err": bae_cep::fs::err::NOT_FOUND })
                    }
                }
            }
            "run" => {
                let command = args.get("command").and_then(|c| c.as_str()).unwrap_or("");
                match bae_cep::process::run(command) {
                    Ok((status, stdout, stderr)) => json!({
                        "err": if status == 0 { 0 } else { 1 },
                        "data": { "status": status, "stdout": stdout, "stderr": stderr },
                    }),
                    Err(_) => json!({ "err": bae_cep::fs::err::NOT_FOUND }),
                }
            }
            _ => json!({ "err": bae_cep::fs::err::INVALID_PARAMS }),
        }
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
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "jsx" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "xml" => "application/xml; charset=utf-8",
        "txt" | "properties" => "text/plain; charset=utf-8",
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
            (b"<p>hi</p>".as_slice(), "text/html; charset=utf-8")
        );
        assert!(page_file(dir.path(), "/../secret.txt").is_none());
        assert!(page_file(dir.path(), "/client%201/missing.js").is_none());
    }

    /// `cep.fs` reads always; it writes only with Allow Scripts to Write
    /// Files and Access Network on. `cep.util` opens web URLs only.
    #[test]
    fn host_calls_follow_the_scripting_permission() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        std::fs::write(&file, "hi").unwrap();
        let prefs = Arc::new(bae_prefs::PrefsStore::default());
        let host = HostCalls::new(prefs.clone(), || {});
        let panel = PanelId::new("cep.70");
        let body = |v: serde_json::Value| v.to_string().into_bytes();
        let path = file.to_string_lossy().into_owned();
        let read = host.call(&panel, "fs/readFile", &body(json!({ "path": path })));
        assert_eq!(read, Some(json!({"err": 0, "data": "hi"})));
        let write = body(json!({ "path": path, "data": "new" }));
        assert_eq!(host.call(&panel, "fs/writeFile", &write).unwrap()["err"], 6);
        let mut allowed = prefs.current().as_ref().clone();
        allowed.set("scripting_expressions.allow_scripts_to_write_files", true);
        prefs.set(allowed).unwrap();
        assert_eq!(host.call(&panel, "fs/writeFile", &write).unwrap()["err"], 0);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        let url = body(json!({ "url": "file:///etc/passwd" }));
        assert_eq!(host.call(&panel, "util/openURL", &url).unwrap()["err"], 201);
        assert_eq!(host.call(&panel, "nope", b"{}"), None);
    }
}

//! File ▸ Scripts: Run Script File…, Install Script File… and the installed
//! scripts (AE's Scripts folder, here `<app data>/Scripts`, listed at startup).
//!
//! The script runs with the `script.run` command (`bae-script`) as one undo
//! step, with the active comp, the selected layers and the current time. Its
//! `alert()` messages and any error are shown afterwards in one alert: the
//! handler queues `motion.file.script_report` right after `script.run`, and that
//! reads the report `script.run` left in [`ScriptConsole`].

use bae_model::ColdSort as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bae_app::{Owner, Registry};
use bae_script::{RUN_SCRIPT, ScriptConsole};
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::menu::{MenuItemSpec, MenuPos};
use bae_ui::{ActionHandler, Invocation, PanelContext, tr};
use serde_json::json;

use crate::common;

impl bae_script::ScriptView for crate::SharedSession {
    fn time(&self, comp: &bae_model::PrimPath) -> bae_model::Time {
        self.lock().time(comp)
    }

    fn set_time(&self, comp: &bae_motion::query::CompInfo, time: bae_model::Time) {
        self.lock().set_time(comp, time);
    }

    fn selection(&self) -> bae_script::ScriptSelection {
        let session = self.lock();
        bae_script::ScriptSelection {
            comp: session.active_comp.clone(),
            layers: session.selected_layers.clone(),
            props: session.selected_props.clone(),
            groups: session
                .selected_groups
                .iter()
                .filter_map(|g| crate::session::group_prim(g))
                .collect(),
            keys: session.selected_keys.clone(),
            items: session.selected_items.clone(),
            time: session.active_time(),
        }
    }

    fn open_comp(&self, comp: &bae_model::PrimPath) {
        self.lock().open_comp(comp);
    }

    fn set_selection(&self, selection: bae_script::ScriptSelection) {
        let mut session = self.lock();
        session.selected_items = selection.items;
        if session.active_comp == selection.comp {
            session.selected_layers = selection.layers;
            session.selected_props = selection.props;
            session.selected_groups = selection
                .groups
                .iter()
                .filter_map(crate::session::group_id)
                .collect();
            session.selected_keys = selection.keys;
        }
    }

    fn clipboard(&self) -> bae_script::ScriptClipboard {
        let session = self.lock();
        if !session.content_clipboard.is_empty() {
            bae_script::ScriptClipboard::Content(session.content_clipboard.clone())
        } else if !session.layer_clipboard.is_empty() {
            bae_script::ScriptClipboard::Layers(session.layer_clipboard.clone())
        } else {
            bae_script::ScriptClipboard::Empty
        }
    }

    fn set_clipboard(&self, clipboard: bae_script::ScriptClipboard) {
        let mut session = self.lock();
        session.clipboard = None;
        session.expression_clipboard.clear();
        session.content_clipboard.clear();
        session.layer_clipboard.clear();
        session.item_clipboard.clear();
        match clipboard {
            bae_script::ScriptClipboard::Empty => {}
            bae_script::ScriptClipboard::Content(items) => session.content_clipboard = items,
            bae_script::ScriptClipboard::Layers(layers) => session.layer_clipboard = layers,
        }
    }
}

/// The view `script.run` reads, without keeping the session (and its audio
/// output) alive: a closed session has no selection and its playheads are 0.
impl bae_script::ScriptView for crate::session::WeakSession {
    fn time(&self, comp: &bae_model::PrimPath) -> bae_model::Time {
        self.upgrade()
            .map_or(bae_model::Time::ZERO, |s| s.time(comp))
    }

    fn set_time(&self, comp: &bae_motion::query::CompInfo, time: bae_model::Time) {
        if let Some(s) = self.upgrade() {
            s.set_time(comp, time);
        }
    }

    fn selection(&self) -> bae_script::ScriptSelection {
        self.upgrade()
            .map(|s| bae_script::ScriptView::selection(&s))
            .unwrap_or_default()
    }

    fn open_comp(&self, comp: &bae_model::PrimPath) {
        if let Some(s) = self.upgrade() {
            bae_script::ScriptView::open_comp(&s, comp);
        }
    }

    fn set_selection(&self, selection: bae_script::ScriptSelection) {
        if let Some(s) = self.upgrade() {
            bae_script::ScriptView::set_selection(&s, selection);
        }
    }

    fn clipboard(&self) -> bae_script::ScriptClipboard {
        self.upgrade()
            .map(|s| bae_script::ScriptView::clipboard(&s))
            .unwrap_or_default()
    }

    fn set_clipboard(&self, clipboard: bae_script::ScriptClipboard) {
        if let Some(s) = self.upgrade() {
            bae_script::ScriptView::set_clipboard(&s, clipboard);
        }
    }
}

/// File ▸ Scripts ▸ Run Script File… (catalog action).
pub const RUN_SCRIPT_FILE: &str = "motion.file.run_script_file";
/// File ▸ Scripts ▸ Install Script File… (catalog action).
pub const INSTALL_SCRIPT_FILE: &str = "motion.file.install_script_file";
/// File ▸ Scripts ▸ Install ScriptUI Panel… (catalog action).
pub const INSTALL_SCRIPTUI_PANEL: &str = "motion.file.install_scriptui_panel";
/// An installed script, `{"path": …}` (catalog action of the Scripts list).
pub const RUN_INSTALLED: &str = "motion.file.run_script";
/// Shows the report of the script that just ran.
pub(super) const REPORT: &str = "motion.file.script_report";
const EDITOR: &str = "motion.file.script_editor";
const EDITOR_PANEL: &str = "script_editor";
const RECENT_LIMIT: usize = 10;

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Open Script Editor...", "打开脚本编辑器..."),
    ("Script Editor", "脚本编辑器"),
    ("Script Source", "脚本源码"),
    ("Run Script", "运行脚本"),
    ("Running Script", "正在运行脚本"),
    ("Scripts", "脚本"),
    ("Script error", "脚本错误"),
    // AE's alert for an error that stopped a script ($$$/AE/Scripting/LStr/0001).
    (
        "Unable to execute script at line %1. %2",
        "在行 %1 无法执行脚本。%2",
    ),
    // $$$/AE/BEE/LStr/0740: writing a file without the preference.
    (
        crate::script_services::PERMISSION_DENIED,
        "权限被拒绝（是否启用了“首选项”>“脚本和表达式”>“允许脚本写入文件和访问网络”？）",
    ),
    (
        bae_script::TOO_MANY_TASKS,
        "这个脚本用 app.scheduleTask 安排的任务不会运行：已经有 32 个脚本在等各自的任务。",
    ),
    (OUT_OF_MEMORY, "脚本用的内存超过了一个脚本的上限（2 GB）。"),
    ("Select a folder", "选择文件夹"),
    ("The script could not be read:", "无法读取脚本："),
    ("The script could not be installed:", "无法安装脚本："),
];

/// What the engine's "Out of memory" means (`bae_extendscript`'s `Heap::most`).
const OUT_OF_MEMORY: &str = "The script uses more memory than a script may (2 GB).";

/// How AE words an error that stopped a script: "Unable to execute script at
/// line 3. <message>" (the engine reports `TypeError at line 3: <message>`).
fn error_text(error: &str) -> String {
    let error = &error.replace(bae_script::TOO_MANY_TASKS, tr(bae_script::TOO_MANY_TASKS));
    let at_line = error.split_once(": ").and_then(|(head, message)| {
        let (_, line) = head.rsplit_once(" at line ")?;
        line.parse::<u32>().ok().map(|line| (line, message))
    });
    match at_line {
        Some((line, message)) => {
            let message = match message {
                "Out of memory" => tr(OUT_OF_MEMORY),
                message => message,
            };
            tr("Unable to execute script at line %1. %2")
                .replace("%1", &line.to_string())
                .replace("%2", message)
        }
        None => format!("{}: {error}", tr("Script error")),
    }
}

/// Script files AE runs (`.jsx`, compiled `.jsxbin`) and plain JavaScript.
const EXTENSIONS: &[&str] = &["jsx", "jsxbin", "js"];

fn is_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Scripts in `dir`, sorted by file name.
pub fn installed_scripts(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_script(p))
        .collect();
    out.cold_sort();
    out
}

pub use bae_aex::Whose;

/// How many scripts and panels are in a folder of scripts.
pub fn count_scripts(dir: &Path) -> usize {
    let panels = installed_scripts(&dir.join(crate::scriptui::PANELS_FOLDER));
    scripts_below(dir).len() + panels.len()
}

/// The scripts and panels in the menus, to look for them again while the app runs.
#[derive(Clone)]
pub struct ScriptMenus {
    pub(crate) menu: Arc<Registry<MenuItemSpec>>,
    pub(crate) panels: Arc<Registry<bae_ui::PanelKind>>,
    pub(crate) owner: Owner,
    pub(crate) windows: bae_script::ScriptWindows,
    /// One search at a time.
    pub(crate) turn: Arc<parking_lot::Mutex<()>>,
}

impl ScriptMenus {
    /// Those in `folders` now; how many there are. Reads the disk, off the UI thread: the menus
    /// have what they had until all is read.
    pub fn search(&self, folders: impl FnOnce() -> Vec<(Whose, PathBuf)>) -> usize {
        let _turn = self.turn.lock();
        let folders = folders();
        let items = menu_items(&folders);
        let panels = crate::scriptui::panel_files(&folders);
        let old = self.menu.snapshot();
        let old = old.iter().map(|e| e.id()).filter(|id| id.starts_with(ITEM));
        let old: Vec<String> = old.map(|id| id.to_string()).collect();
        self.menu.batch(|tx| {
            for id in &old {
                tx.unregister(id);
            }
            for (id, spec) in items {
                let _ = tx.register(self.owner.clone(), id, spec);
            }
        });
        crate::scriptui::keep_panels(self, &panels);
        let menu = self.menu.snapshot();
        let scripts = menu.iter().filter(|e| e.id().starts_with(ITEM)).count();
        scripts + panels.len()
    }
}

/// How the ids of the scripts' menu items begin.
const ITEM: &str = "motion.file.script.";

/// What of a folder of scripts is not for the Scripts menu: panels are in the Window menu, and
/// what After Effects runs when it starts and ends is its own business.
const NOT_LISTED: &[&str] = &[crate::scriptui::PANELS_FOLDER, "Startup", "Shutdown"];

/// The scripts of a folder for the menu, as AE 26.2.1 lists them: those in it by name, then
/// those of the folders in it, but for a folder with its name in parentheses.
fn scripts_below(dir: &Path) -> Vec<PathBuf> {
    /// Folders in folders are looked into so deep.
    const DEEPEST: usize = 10;
    fn below(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        out.extend(installed_scripts(dir));
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut folders: Vec<PathBuf> = (entries.map(|e| e.path()))
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("(");
                let off = name.starts_with('(') && name.ends_with(')') || name.starts_with('.');
                let listed = depth > 0 || !NOT_LISTED.contains(&name);
                !off && listed && depth < DEEPEST && p.is_dir()
            })
            .collect();
        folders.cold_sort();
        folders.iter().for_each(|f| below(f, depth + 1, out));
    }
    let mut out = Vec::new();
    below(dir, 0, &mut out);
    out
}

/// The menu item of an installed script: below the separator of File ▸
/// Scripts, where the catalog keeps AE's run-time list (group 1 of that
/// submenu; the File-level position never moves the submenu), those of After
/// Effects below the next one.
fn menu_item(whose: Whose, path: &Path, order: i32) -> (String, MenuItemSpec) {
    let place = match whose {
        Whose::Bae => MenuPos::new(1, 1000 + order),
        Whose::AfterEffects => MenuPos::new(2, order),
        Whose::Added | Whose::Environment => MenuPos::new(3, order),
    };
    let title = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let spec = MenuItemSpec::new(&["File", "Scripts"], title.clone(), RUN_INSTALLED)
        .params(json!({ "path": path }))
        .workspace(crate::menus::WORKSPACE)
        .at(vec![MenuPos::new(i32::MAX, i32::MAX), place]);
    // Use the filename itself whenever it is a valid registry ID. Encoded
    // names contain no extension separator, so they cannot collide with it.
    let id = if title.chars().any(|c| c.is_whitespace() || c.is_control()) {
        title.bytes().map(|b| format!("{b:02x}")).collect()
    } else {
        title
    };
    (format!("{ITEM}{id}"), spec)
}

/// Registers the scripts in `folders` under File ▸ Scripts.
pub fn register_menu(menu: &Registry<MenuItemSpec>, owner: &Owner, folders: &[(Whose, PathBuf)]) {
    let items = menu_items(folders);
    menu.batch(|tx| {
        for (id, spec) in items {
            if !tx.contains(&id) {
                let _ = tx.register(owner.clone(), id, spec);
            }
        }
    });
}

/// The menu items of the scripts in `folders`, of each name the first. Reads the disk.
fn menu_items(folders: &[(Whose, PathBuf)]) -> Vec<(String, MenuItemSpec)> {
    let all = (folders.iter())
        .flat_map(|(whose, dir)| scripts_below(dir).into_iter().map(|path| (*whose, path)));
    let mut seen = std::collections::HashSet::new();
    let items = all.enumerate();
    let items = items.map(|(i, (whose, path))| menu_item(whose, &path, i as i32));
    items.filter(|(id, _)| seen.insert(id.clone())).collect()
}

#[derive(Default)]
pub(crate) struct RecentScripts {
    entries: Vec<RecentScript>,
    file: Option<PathBuf>,
}

#[derive(Clone)]
struct RecentScript {
    path: PathBuf,
    available: Arc<AtomicBool>,
}

impl RecentScript {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            available: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl RecentScripts {
    pub(crate) fn load(file: Option<PathBuf>) -> Self {
        let mut paths: Vec<PathBuf> = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|data| bae_model::read_json(&data).ok())
            .unwrap_or_default();
        paths.retain(|p| is_script(p));
        paths.truncate(RECENT_LIMIT);
        Self {
            entries: paths.into_iter().map(RecentScript::new).collect(),
            file,
        }
    }

    pub(crate) fn check_files(&self) {
        if self.entries.is_empty() {
            return;
        }
        let entries = self.entries.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("bae-recent-scripts".into())
            .spawn(move || {
                for entry in entries {
                    if !entry.path.is_file() {
                        entry.available.store(false, Ordering::Relaxed);
                        bae_gpu::warm_up::request_redraw();
                    }
                }
            })
        {
            tracing::warn!("checking recent scripts: {error}");
        }
    }

    pub(crate) fn publish(&self, menu: &Registry<MenuItemSpec>, owner: &Owner) {
        menu.batch(|tx| {
            for i in 0..RECENT_LIMIT {
                let id = format!("motion.file.recent_script.{i}");
                if let Some(entry) = self.entries.get(i) {
                    let path = &entry.path;
                    let available = entry.available.clone();
                    let spec = MenuItemSpec::new(
                        &["File", "Scripts", "Recent Script Files"],
                        path.display().to_string(),
                        RUN_INSTALLED,
                    )
                    .params(json!({"path": path}))
                    .enabled_when(move |_| available.load(Ordering::Relaxed))
                    .workspace(crate::menus::WORKSPACE)
                    .at(vec![
                        MenuPos::new(i32::MAX, i32::MAX),
                        MenuPos::new(i32::MAX, i32::MAX),
                        MenuPos::new(0, i as i32),
                    ]);
                    let _ = tx.replace(owner.clone(), id, Arc::new(spec));
                } else {
                    tx.unregister(&id);
                }
            }
        });
    }

    fn record(&mut self, path: &Path) {
        self.entries.retain(|entry| entry.path != path);
        // A successful open supersedes any pending startup check for this path.
        self.entries.insert(0, RecentScript::new(path.to_owned()));
        self.entries.truncate(RECENT_LIMIT);
        let paths: Vec<_> = self.entries.iter().map(|entry| &entry.path).collect();
        if let Some(file) = &self.file
            && let Err(error) = bae_platform::settings::write_atomic(
                file,
                &serde_json::to_vec(&paths).expect("script paths"),
            )
        {
            tracing::warn!("saving recent scripts: {error}");
        }
    }
}

#[derive(Default)]
pub(crate) struct ScriptEditor(String);

impl bae_ui::Panel for ScriptEditor {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        use bae_ui::Accessible as _;
        if ui
            .add_enabled(
                !self.0.trim().is_empty(),
                egui::Button::new(tr("Run Script")),
            )
            .clicked()
        {
            run_source(cx, &self.0, tr("Script Editor"), None);
        }
        egui::ScrollArea::both().show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.0)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(16),
            )
            .labeled(egui::WidgetType::TextEdit, tr("Script Source"));
        });
    }
    fn save_state(&self) -> Option<serde_json::Value> {
        Some(json!(self.0))
    }
}

pub(crate) fn editor_panel() -> bae_ui::PanelKind {
    bae_ui::PanelKind::new("Script Editor", |spawn| {
        Box::new(ScriptEditor(
            spawn
                .state
                .as_ref()
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .into(),
        ))
    })
    .hidden_from_window_menu()
}

fn run_source(cx: &mut PanelContext<'_>, source: &str, name: &str, file: Option<&Path>) {
    let session = common::session(cx.resources);
    let s = session.lock();
    let params = json!({"source": source, "interactive": true, "by_user": true, "name": name, "file": file, "active_comp": s.active_comp,
        "selected_layers": s.selected_layers, "time": s.active_time().as_seconds()});
    drop(s);
    if let Some(console) = cx.resources.get::<ScriptConsole>() {
        console.take();
    }
    cx.invoke_with(RUN_SCRIPT, params);
    cx.invoke(REPORT);
}

/// The File ▸ Scripts actions.
pub struct ScriptActions {
    pub(crate) recent: Mutex<RecentScripts>,
    /// `<app data>/Scripts`, when known.
    pub dir: Option<PathBuf>,
    /// For scripts installed while the app runs.
    pub menu: Arc<Registry<MenuItemSpec>>,
    pub owner: Owner,
    /// For ScriptUI panels installed while the app runs.
    pub(crate) panels: Arc<Registry<bae_ui::PanelKind>>,
    pub(crate) windows: bae_script::ScriptWindows,
}

impl ScriptActions {
    fn run_file(&self, cx: &mut PanelContext<'_>, path: &Path) {
        let source = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                let message = format!(
                    "{}\n{}\n{e}",
                    tr("The script could not be read:"),
                    path.display()
                );
                crate::dialogs::alert(cx, tr("Run Script"), message);
                return;
            }
        };
        let mut recent = self.recent.lock().unwrap();
        recent.record(path);
        recent.publish(&self.menu, &self.owner);
        run_source(
            cx,
            &source,
            &path.file_name().unwrap_or_default().to_string_lossy(),
            Some(path),
        );
    }

    /// Install ScriptUI Panel…: the script goes to the ScriptUI Panels folder
    /// and its panel into the Window menu at once (AE: after a restart).
    fn install_panel(&self, cx: &PanelContext<'_>, file: &Path) {
        let Some(dir) = &self.dir else { return };
        let dir = dir.join(crate::scriptui::PANELS_FOLDER);
        let target = dir.join(file.file_name().unwrap_or_default());
        match std::fs::create_dir_all(&dir).and_then(|()| std::fs::copy(file, &target)) {
            Ok(_) => crate::scriptui::register_panel(
                &self.panels,
                &self.menu,
                &self.owner,
                &self.windows,
                &target,
            ),
            Err(e) => {
                let message = format!(
                    "{}\n{}\n{e}",
                    tr("The script could not be installed:"),
                    file.display()
                );
                crate::dialogs::alert(cx, tr("Install ScriptUI Panel..."), message);
            }
        }
    }

    fn install(&self, cx: &PanelContext<'_>, file: &Path) {
        let Some(dir) = &self.dir else { return };
        let target = dir.join(file.file_name().unwrap_or_default());
        let copied = std::fs::create_dir_all(dir).and_then(|()| std::fs::copy(file, &target));
        match copied {
            Ok(_) => {
                // AE needs a restart; the list here updates at once.
                let order = installed_scripts(dir)
                    .iter()
                    .position(|p| *p == target)
                    .unwrap_or(0);
                let (id, spec) = menu_item(Whose::Bae, &target, order as i32);
                let _ = self
                    .menu
                    .replace(self.owner.clone(), id.as_str(), Arc::new(spec));
            }
            Err(e) => {
                let message = format!(
                    "{}\n{}\n{e}",
                    tr("The script could not be installed:"),
                    file.display()
                );
                crate::dialogs::alert(cx, tr("Install Script File..."), message);
            }
        }
    }
}

fn pick(cx: &PanelContext<'_>, title: &str) -> Option<PathBuf> {
    let request = OpenRequest {
        title: tr(title).to_owned(),
        filters: vec![(
            tr("Scripts").to_owned(),
            EXTENSIONS.iter().map(|e| (*e).to_owned()).collect(),
        )],
        multiple: false,
        folders: false,
    };
    SharedFilePicker::open(cx.resources, &request)
        .into_iter()
        .next()
}

impl ActionHandler for ScriptActions {
    fn actions(&self) -> Vec<String> {
        // Install Script File... is always there, as in AE (without an app
        // data folder it installs nothing).
        vec![
            EDITOR.to_owned(),
            RUN_SCRIPT_FILE.to_owned(),
            RUN_INSTALLED.to_owned(),
            REPORT.to_owned(),
            INSTALL_SCRIPT_FILE.to_owned(),
            INSTALL_SCRIPTUI_PANEL.to_owned(),
        ]
    }

    fn workspace(&self) -> Option<&str> {
        Some(crate::menus::WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        match inv.id.as_str() {
            EDITOR => cx.open_panel(bae_ui::PanelId::new(EDITOR_PANEL)),
            RUN_SCRIPT_FILE => {
                if let Some(path) = pick(cx, "Run Script File...") {
                    self.run_file(cx, &path);
                }
            }
            RUN_INSTALLED => {
                if let Some(path) = inv.params.get("path").and_then(|p| p.as_str()) {
                    self.run_file(cx, Path::new(path));
                }
            }
            INSTALL_SCRIPT_FILE => {
                if let Some(path) = pick(cx, "Install Script File...") {
                    self.install(cx, &path);
                }
            }
            INSTALL_SCRIPTUI_PANEL => {
                if let Some(path) = pick(cx, "Install ScriptUI Panel...") {
                    self.install_panel(cx, &path);
                }
            }
            REPORT => {
                let Some(report) = cx.resources.get::<ScriptConsole>().and_then(|c| c.take())
                else {
                    return true;
                };
                let mut lines = report.alerts;
                if let Some(error) = report.error {
                    lines.push(error_text(&error));
                }
                if !lines.is_empty() {
                    crate::dialogs::alert(cx, &report.name, lines.join("\n\n"));
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_scripts_sorted_below_the_separator() {
        let dir = std::env::temp_dir().join(format!("bae-scripts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["b.jsx", "a.js", "notes.txt"] {
            std::fs::write(dir.join(name), "1").unwrap();
        }
        let found: Vec<String> = installed_scripts(&dir)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(found, ["a.js", "b.jsx"]);
        let (id, spec) = menu_item(Whose::Bae, &dir.join("a.js"), 0);
        assert_eq!(id, "motion.file.script.a.js");
        assert_eq!(spec.path, ["File", "Scripts"]);
        assert_eq!(spec.action, RUN_INSTALLED);
        let odd = dir.join("A B.jsx");
        std::fs::write(&odd, "1").unwrap();
        let menu = Registry::new();
        register_menu(&menu, &Owner::Core, &[(Whose::Bae, dir.clone())]);
        let id = |path: &Path| menu_item(Whose::Bae, path, 0).0;
        assert!(menu.get(&id(&odd)).is_some());
        // Those of After Effects are below, and where they are; a name BAE's folder has too
        // is that one. (Which folders it lists, and in which order, is AE 26.2.1's.)
        let ae = dir.join("ae");
        for file in [
            "a.js",
            "z.jsx",
            "sub/deep/u.jsxbin",
            "~kept/k.jsx",
            "(off)/o.jsx",
            "ScriptUI Panels/p.jsx",
            "Startup/s.jsx",
            "Shutdown/t.jsx",
        ] {
            let file = ae.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "1").unwrap();
        }
        let names: Vec<_> = scripts_below(&ae)
            .iter()
            .map(|p| {
                p.strip_prefix(&ae)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(names, ["a.js", "z.jsx", "sub/deep/u.jsxbin", "~kept/k.jsx"]);
        register_menu(&menu, &Owner::Core, &[(Whose::AfterEffects, ae.clone())]);
        let params = |name: &str| menu.get(&id(Path::new(name))).unwrap().params.clone();
        assert_eq!(params("a.js")["path"], json!(dir.join("a.js")));
        assert_eq!(params("z.jsx")["path"], json!(ae.join("z.jsx")));
        std::fs::remove_dir_all(&ae).unwrap();
        let config = dir.join("recent.json");
        let mut recent = RecentScripts::load(Some(config.clone()));
        recent.record(&odd);
        recent.record(&dir.join("a.js"));
        recent.record(&odd);
        std::fs::remove_file(&odd).unwrap();
        RecentScripts::load(Some(config)).publish(&menu, &Owner::Core);
        let stage = bae_model::Stage::new();
        let resources = bae_app::Resources::new();
        let context = bae_ui::menu::MenuContext::new(&stage, &resources, crate::menus::WORKSPACE);
        assert!(
            menu.get("motion.file.recent_script.0")
                .unwrap()
                .is_enabled(&context)
        );
        assert_eq!(
            menu.get("motion.file.recent_script.0").unwrap().params["path"],
            json!(odd)
        );
        assert!(menu.get("motion.file.recent_script.2").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Searching again: what is new is in the menus, what is gone is not, and a panel that
    /// stays is the one it was (it may be open).
    #[test]
    fn scripts_are_found_again_while_the_app_runs() {
        let dir = tempfile::tempdir().unwrap();
        let put = |name: &str| {
            let file = dir.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "1").unwrap();
        };
        let menus = ScriptMenus {
            menu: Arc::new(Registry::new()),
            panels: Arc::new(Registry::new()),
            owner: Owner::Core,
            windows: Default::default(),
            turn: Default::default(),
        };
        let folders = [(Whose::Added, dir.path().to_owned())];
        let before = std::cell::Cell::new(0);
        let search = || {
            let n = menus.search(|| {
                // What is there stays until the folders are read, however long that takes.
                let shown = menus.menu.snapshot().len();
                assert_eq!(shown, before.replace(0));
                folders.to_vec()
            });
            before.set(menus.menu.snapshot().len());
            let items = menus.menu.snapshot();
            let mut names: Vec<_> = items.iter().map(|e| e.item().title.clone()).collect();
            names.sort();
            (n, names.join(" "))
        };
        put("a.jsx");
        put("ScriptUI Panels/p.jsx");
        put("ScriptUI Panels/q.jsx");
        assert_eq!(search(), (3, "a.jsx p.jsx q.jsx".to_owned()));
        let kept = |name: &str| menus.panels.get(&crate::scriptui::key(Path::new(name)));
        let before = kept("p.jsx").unwrap();
        for gone in ["a.jsx", "ScriptUI Panels/q.jsx"] {
            std::fs::remove_file(dir.path().join(gone)).unwrap();
        }
        put("b.jsx");
        assert_eq!(search(), (2, "b.jsx p.jsx".to_owned()));
        assert!(Arc::ptr_eq(&before, &kept("p.jsx").unwrap()) && kept("q.jsx").is_none());
        assert_eq!(count_scripts(dir.path()), 2);
    }

    /// Choosing an installed script runs `script.run` with the session's comp,
    /// selection and time, then shows its alerts and error in one alert.
    #[test]
    fn runs_with_the_session_and_reports_alerts() {
        use bae_app::Resources;
        use bae_model::{AuthorId, EffectDef, Stage};
        use bae_ui::{PanelId, PanelRequests};

        use crate::dialogs::{Dialog, SharedDialogs};
        use crate::session::SharedSession;

        let console = ScriptConsole::default();
        let defs = Arc::new(Registry::<EffectDef>::new());
        let mut reg = bae_script::standard_commands(defs.clone());
        reg.register(bae_script::RunScript::standalone(defs).with_console(console.clone()))
            .unwrap();
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let comp = reg
            .execute(&mut stage, &author, "comp.create", json!({}))
            .unwrap()
            .output["path"]
            .clone();
        let comp = bae_model::PrimPath::new(comp.as_str().unwrap()).unwrap();
        let mut resources = Resources::new();
        resources.insert(console);
        resources.insert(SharedDialogs::default());
        let session = SharedSession::default();
        session.lock().active_comp = Some(comp.clone());
        resources.insert(session);

        let dir = std::env::temp_dir().join(format!("bae-scripts-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("hello.jsx");
        std::fs::write(
            &file,
            "alert(app.project.activeItem.name);\napp.project.activeItem.layers.addNull();\nnope();",
        )
        .unwrap();
        let actions = ScriptActions {
            recent: Default::default(),
            dir: Some(dir.clone()),
            menu: Arc::new(Registry::new()),
            owner: Owner::Core,
            panels: Arc::new(Registry::new()),
            windows: Default::default(),
        };
        let handle = |stage: &Stage, inv: Invocation| {
            let mut requests = PanelRequests::default();
            let id = PanelId::new("timeline");
            let mut cx =
                PanelContext::new(&id, "Timeline", stage, &author, &resources, &mut requests);
            assert!(actions.handle(&inv, &mut cx));
            requests.invocations
        };
        let invs = handle(
            &stage,
            Invocation::with_params(RUN_INSTALLED, json!({ "path": file })),
        );
        assert_eq!(invs.len(), 2);
        assert_eq!(invs[0].id, RUN_SCRIPT);
        assert_eq!(invs[0].params["active_comp"], json!(comp));
        assert_eq!(invs[1].id, REPORT);
        reg.execute(&mut stage, &author, &invs[0].id, invs[0].params.clone())
            .unwrap();
        assert_eq!(bae_motion::query::comp_layers(&stage, &comp).len(), 1);
        assert!(handle(&stage, invs[1].clone()).is_empty());
        let dialogs = resources.get::<SharedDialogs>().unwrap().lock();
        match &dialogs.open {
            Some(Dialog::Alert { title, message }) => {
                assert_eq!(title, "hello.jsx");
                assert!(
                    message.starts_with("Comp 1\n\nUnable to execute script at line 3. "),
                    "{message}"
                );
            }
            other => panic!("expected an alert, got {other:?}"),
        }
        drop(dialogs);
        // Install ScriptUI Panel…: copied to ScriptUI Panels, in the Window
        // menu and openable at once.
        {
            let mut requests = PanelRequests::default();
            let id = PanelId::new("timeline");
            let cx = PanelContext::new(&id, "Timeline", &stage, &author, &resources, &mut requests);
            actions.install_panel(&cx, &file);
        }
        let installed = dir.join(crate::scriptui::PANELS_FOLDER).join("hello.jsx");
        assert!(installed.is_file());
        let key = "scriptui.68656c6c6f2e6a7378";
        assert!(actions.panels.get(key).is_some());
        let item = actions.menu.get(&format!("menu.window.{key}")).unwrap();
        assert_eq!(
            (item.path.as_slice(), item.title.as_str()),
            (&["Window".to_owned()][..], "hello.jsx")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

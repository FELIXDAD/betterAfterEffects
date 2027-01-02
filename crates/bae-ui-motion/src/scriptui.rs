//! egui presentation of live ExtendScript windows and docked panels.
use bae_app::{AppBuilder, Resources};
use bae_render::model::area::{self, Area};
use bae_script::{RUN_SCRIPT, ScriptWindow, ScriptWindows};
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::{Panel, PanelContext, PanelKind, tr};
use serde_json::{Value, json};

use crate::scripts::Whose;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) fn install(app: &mut AppBuilder) {
    let windows = ScriptWindows::default();
    app.insert_resource(windows.clone());
    let dialogs: Arc<dyn bae_ui::DialogHost> = Arc::new(Host(windows.clone()));
    let _ = app.register_arc("bae.scriptui", dialogs);
}

/// Panels that come with After Effects and that BAE has itself (Window menu).
const BAES_OWN: &[&str] = &["Create Nulls From Paths.jsx", "VR Comp Editor.jsx"];

/// The script of a panel.
pub(crate) struct PanelFile {
    pub path: PathBuf,
    /// In the folder of After Effects itself: AE lists these before the user's own.
    pub with_ae: bool,
    /// Of a plug-in: the id of the panel, and what it is called.
    pub plugged: Option<(String, String)>,
}

impl PanelFile {
    pub fn new(path: PathBuf, with_ae: bool) -> Self {
        Self {
            path,
            with_ae,
            plugged: None,
        }
    }
}

/// The panels in `folders`, of each name the first.
pub(crate) fn panel_files(
    folders: &[(Whose, PathBuf)],
    mut keep: impl FnMut(Whose, &Path) -> bool,
) -> Vec<PanelFile> {
    let mut names = std::collections::HashSet::new();
    let all = folders.iter().flat_map(|(whose, dir)| {
        let files = super::scripts::installed_scripts(&dir.join(PANELS_FOLDER));
        // (The user's own are beside AE's preferences, by version: `26.2/Scripts`.)
        let of = dir.parent().and_then(Path::file_name).unwrap_or_default();
        let is_version = |name: &str| name.split('.').all(|n| n.parse::<u32>().is_ok());
        let with_ae = *whose == Whose::AfterEffects && !is_version(&of.to_string_lossy());
        files.into_iter().map(move |file| (*whose, with_ae, file))
    });
    all.filter_map(|(whose, with_ae, path)| {
        let name = path.file_name()?.to_string_lossy().into_owned();
        let own = whose == Whose::AfterEffects && BAES_OWN.contains(&name.as_str());
        (!own && names.insert(name) && keep(whose, &path)).then(|| PanelFile::new(path, with_ae))
    })
    .collect()
}

/// The panels of `files` and no others: what is there already stays, a panel that is open goes
/// on.
pub(crate) fn keep_panels(menus: &crate::scripts::ScriptMenus, files: &[PanelFile]) {
    let keys: Vec<String> = files.iter().map(|f| key(&f.path)).collect();
    let there = menus.panels.snapshot();
    let gone = there
        .iter()
        .map(|e| e.id())
        .filter(|id| id.starts_with(KEY) && !id.starts_with(PLUGGED));
    for id in gone.filter(|id| !keys.iter().any(|k| k[..] == ***id)) {
        remove_panel(menus, id);
    }
    for (file, key) in files.iter().zip(&keys) {
        if !menus.panels.contains(key) || !menus.windows.panel_uses(key, &file.path) {
            let (panels, menu) = (&menus.panels, &menus.menu);
            register_panel(panels, menu, &menus.owner, &menus.windows, file);
        }
    }
}

/// How the ids of scripts' panels begin.
const KEY: &str = "scriptui.";
/// Those of the panels plug-ins bring. (The others go on with a file name in hexadecimal.)
const PLUGGED: &str = "scriptui.market.";

/// The panel of the script `<plug-in>/<script>`.
pub fn plugged_key(id: &str) -> String {
    format!("{PLUGGED}{id}")
}

/// The panel of a script that a plug-in brings, with its Window menu item.
pub(crate) fn register_plugged(
    menus: &crate::scripts::ScriptMenus,
    script: &crate::scripts::Plugged,
) {
    let file = PanelFile {
        plugged: Some((plugged_key(&script.id), script.name.clone())),
        ..PanelFile::new(script.path.clone(), false)
    };
    let (panels, menu) = (&menus.panels, &menus.menu);
    register_panel(panels, menu, &menus.owner, &menus.windows, &file);
}

pub(crate) fn remove_panel(menus: &crate::scripts::ScriptMenus, key: &str) {
    menus.panels.unregister(key);
    menus.menu.unregister(&format!("menu.window.{key}"));
}

/// The panel of the script `path`, wherever its file is.
pub fn key(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.bytes().map(|v| format!("{v:02x}")).collect::<String>();
    format!("{KEY}{name}")
}

/// AE's folder of ScriptUI panels in the Scripts folder.
pub(crate) const PANELS_FOLDER: &str = "ScriptUI Panels";

/// The ScriptUI panel of the script at `path`: its Window menu item and its
/// panel (at startup, and when File ▸ Scripts ▸ Install ScriptUI Panel…
/// installs one, at once where AE asks for a restart).
pub(crate) fn register_panel(
    panels: &bae_app::Registry<PanelKind>,
    menu: &bae_app::Registry<bae_ui::MenuItemSpec>,
    owner: &bae_app::Owner,
    windows: &ScriptWindows,
    file: &PanelFile,
) {
    let path = &file.path;
    // As in AE: the Window menu names the file, the panel's tab its name
    // without the extension.
    let (key, name, title) = match &file.plugged {
        Some((key, name)) => (key.clone(), name.into(), name.into()),
        None => (
            key(path),
            path.file_name().unwrap_or_default().to_string_lossy(),
            path.file_stem().unwrap_or_default().to_string_lossy(),
        ),
    };
    let panel = key.clone();
    let program = Arc::new(bae_script::PanelProgram::new(path.to_owned()));
    windows.register_panel(key.clone(), program.clone());
    let item = bae_ui::MenuItemSpec::new(&["Window"], &*name, bae_ui::action::ids::OPEN_PANEL)
        .literal()
        .params(json!({"id": key}))
        .at(vec![crate::menus::place_of_script_panel(file.with_ae)])
        .workspace(crate::menus::WORKSPACE);
    let _ = menu.replace(owner.clone(), format!("menu.window.{key}"), Arc::new(item));
    let windows = windows.clone();
    let file = path.to_owned();
    let kind = PanelKind::new(title.into_owned(), move |spawn| {
        Box::new(Dock {
            windows: windows.clone(),
            panel: panel.clone(),
            program: program.clone(),
            file: file.clone(),
            reopen: panel
                .starts_with(PLUGGED)
                .then(|| bae_ui::panel::reopen::Reopen::new(spawn.state)),
            started: false,
        })
    });
    let _ = panels.replace(owner.clone(), key, Arc::new(kind));
}

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Confirm", "确认"),
    ("Run Script", "运行脚本"),
    ("Prompt", "输入"),
    ("Color Picker", "拾色器"),
];

/// Text of a control; the default titles and buttons of confirm/prompt are translated.
fn label(node: &Value) -> &str {
    let text = node["text"].as_str().unwrap_or_default();
    if node["translate"] == true {
        tr(text)
    } else {
        text
    }
}

/// AE's preference "Show Scripts Progress Dialog".
const PROGRESS_PREF: &str = "scripting_expressions.show_scripts_progress_dialog";
/// So long a script renders before the user is told that it runs.
const ALONE: std::time::Duration = std::time::Duration::from_secs(1);

struct Host(ScriptWindows);

impl Host {
    /// Which script runs, and Cancel (Esc), once it has for a second. While it
    /// is `rendering` the Render Queue can be used, as in AE; else nothing but
    /// this can.
    fn progress(
        &self,
        ctx: &egui::Context,
        cx: &PanelContext<'_>,
        window: &ScriptWindow,
        rendering: bool,
    ) {
        if rendering && !stops_with_its_render(window) {
            return;
        }
        let shows = cx
            .resources
            .get::<Arc<bae_prefs::PrefsStore>>()
            .is_none_or(|prefs| prefs.current().bool(PROGRESS_PREF));
        let id = egui::Id::new(("running script", window.id));
        let title = tr("Running Script");
        let modal = !rendering || shown(window)["type"] == "dialog";
        let escape = || bae_ui::dialog::keys(ctx, false) == bae_ui::dialog::Outcome::Cancel;
        let stop = if modal && shows {
            bae_ui::dialog::busy(ctx, id, title, &window.script, true)
        } else if modal {
            bae_ui::dialog::block_background(ctx, id);
            escape()
        } else {
            let mut stop = false;
            if shows {
                egui::Window::new(title)
                    .id(id)
                    .resizable(false)
                    .collapsible(false)
                    .show(ctx, |ui| {
                        stop = bae_ui::dialog::busy_row(ui, &window.script, true);
                    });
            }
            let typing = ctx.memory(|m| m.focused()).is_some();
            stop || (!typing && !bae_ui::modal_open(ctx) && escape())
        };
        if stop {
            if rendering && let Some(queue) = cx.resources.get::<crate::SharedRenderQueue>() {
                queue.lock().stop();
            }
            self.0.stop(window.id);
        }
    }
}

impl bae_ui::DialogHost for Host {
    fn is_open(&self, _: &Resources) -> bool {
        self.0
            .windows()
            .iter()
            .any(|w| w.is_running() || shown(w)["type"] == "dialog")
    }
    fn takes_escape(&self, _: &Resources) -> bool {
        self.0.windows().iter().any(stops_with_its_render)
    }
    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        if let Some(sessions) = cx.resources.get::<bae_script::ScriptSessions>() {
            let now = std::time::Instant::now();
            // As in AE 26.2: no task runs while a dialog is open or the render
            // queue renders; one that was due meanwhile runs once after that.
            let rendering = cx
                .resources
                .get::<crate::SharedRenderQueue>()
                .is_some_and(|queue| queue.lock().is_running());
            if rendering || bae_ui::modal_open(ctx) {
                if sessions.next_task(now).is_some() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
            } else {
                let (tasks, next) = sessions.due_tasks(now);
                for task in tasks {
                    cx.invoke_with(RUN_SCRIPT, task);
                    cx.invoke(super::scripts::REPORT);
                }
                if let Some(delay) = next {
                    ctx.request_repaint_after(delay);
                }
            }
        }
        for told in self.0.postponed() {
            cx.invoke_with(RUN_SCRIPT, told);
            cx.invoke(super::scripts::REPORT);
        }
        for window in self.0.windows() {
            let waits = is_away(&window);
            // The script may wait for a render. The render queue wakes the UI
            // when it ends only once its panel was shown (or on macOS through
            // the Dock feedback), so look again soon.
            let rendering = window.tree["type"] == "application"
                && cx
                    .resources
                    .get::<super::script_services::Requests>()
                    .cloned()
                    .is_some_and(|requests| requests.draw(cx, &window));
            if rendering {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            if window.is_running() {
                let id = window.id;
                cx.invoke_with(
                    RUN_SCRIPT,
                    json!({"window":id, "event":bae_script::go_on(), "name":&*window.script}),
                );
                cx.invoke(super::scripts::REPORT);
                ctx.request_repaint();
            }
            let root = shown(&window);
            let title = label(root);
            let id = window_id(&window, root);
            match root["type"].as_str() {
                // `$.colorPicker()`
                Some("dialog") if root["color"].is_array() => {
                    let part = |i: usize| root["color"][i].as_f64().unwrap_or(0.0);
                    let color = [part(0), part(1), part(2), 1.0];
                    if !waits {
                        match color_picker::picker(ctx, id, title, color) {
                            ColorEdit::Commit([r, g, b, _]) => {
                                send(cx, &window, json!({"color": [r, g, b]}));
                            }
                            ColorEdit::Cancel => send(cx, &window, json!({"close": true})),
                            ColorEdit::None | ColorEdit::Live(_) => {}
                        }
                    }
                }
                Some("dialog") => {
                    // (Its margins are the script's.)
                    let none = egui::Margin::ZERO;
                    let result = bae_ui::dialog::window_inset(ctx, id, title, none, |ui| {
                        draw_window(ui, cx, &window, root, Place::Dialog);
                    });
                    if result.is_none() && bae_ui::dialog::closed_by_title_bar(ctx, id) && !waits {
                        send(cx, &window, json!({"close": true}));
                    }
                }
                Some("palette" | "window") => palette(ctx, cx, &window, root),
                _ => {}
            }
            // The others the script has open: palettes, of which each answers for itself.
            for other in others(root).filter(|w| w["type"] != "panel") {
                palette(ctx, cx, &window, other);
            }
            if rendering || window.is_running() {
                self.progress(ctx, cx, &window, rendering);
            }
        }
    }
}

struct Dock {
    windows: ScriptWindows,
    panel: String,
    program: Arc<bae_script::PanelProgram>,
    /// The panel's script file (`$.fileName`).
    file: std::path::PathBuf,
    reopen: Option<bae_ui::panel::reopen::Reopen>,
    started: bool,
}

impl Panel for Dock {
    fn tab(&self, cx: &PanelContext<'_>) -> bae_ui::TabInfo {
        bae_ui::TabInfo::new(cx.kind_title)
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        if let Some(panel) = &mut self.reopen {
            let present = self.windows.panel_uses(&self.panel, &self.file);
            if !present && self.started {
                self.started = false;
                panel.reset();
            }
            if !panel.ready(
                ui,
                cx.resources,
                present.then_some(self.file.as_path()),
                "Run Script",
            ) || !present
            {
                return;
            }
        } else if !self.windows.panel_uses(&self.panel, &self.file) {
            ui.label(tr("This script was removed."));
            return;
        }
        if bae_ui::modal_open(ui.ctx()) {
            crate::dialogs::script_warning(ui.ctx(), cx.resources, &self.file);
        }
        if !self.started {
            if !self.program.ready() {
                ui.spinner();
                return;
            }
            self.started = true;
            cx.invoke_with(
                RUN_SCRIPT,
                json!({"interactive":true, "by_user":true, "name":self.file.file_name().unwrap_or_default().to_string_lossy(), "panel":self.panel, "file":self.file}),
            );
            cx.invoke(super::scripts::REPORT);
        }
        for w in self.windows.windows() {
            if w.panel.as_ref() == Some(&self.panel) {
                // (Behind a dialog, it is one of the others.)
                let root = shown(&w);
                let mut all = std::iter::once(root).chain(others(root));
                if let Some(panel) = all.find(|w| w["type"] == "panel") {
                    draw_window(ui, cx, &w, panel, Place::Docked);
                }
            }
        }
    }
    fn save_state(&self) -> Option<Value> {
        self.reopen.as_ref()?.save()
    }
    fn on_close(&mut self, cx: &mut PanelContext<'_>) {
        let sessions = cx.resources.get::<bae_script::ScriptSessions>();
        let sessions = sessions.cloned().unwrap_or_default();
        for told in self.windows.close_panel(&self.panel, &sessions) {
            cx.invoke_with(RUN_SCRIPT, told);
            cx.invoke(super::scripts::REPORT);
        }
    }
}

/// The script is at work, or waits for the application: its window does not
/// answer.
fn is_away(w: &ScriptWindow) -> bool {
    w.is_running() || w.tree["type"] == "application"
}

/// The script waits for a render, and the user is told so by now: Esc ends both.
fn stops_with_its_render(w: &ScriptWindow) -> bool {
    w.tree["op"] == "render" && w.since.elapsed() >= ALONE
}

/// The window's controls: those it had before its script went to work, or
/// began to wait for the application, while it does.
fn shown(w: &ScriptWindow) -> &Value {
    match is_away(w) {
        true => w.behind.as_deref().unwrap_or(&Value::Null),
        false => &w.tree,
    }
}

/// The windows a script has open besides `root`.
fn others(root: &Value) -> impl Iterator<Item = &Value> {
    root["others"].as_array().into_iter().flatten()
}

/// A palette of the script of `window`. (A script opens one after another, or several: each has
/// a size of its own.)
fn palette(ctx: &egui::Context, cx: &mut PanelContext<'_>, window: &ScriptWindow, root: &Value) {
    let id = window_id(window, root);
    let mut open = true;
    let mut frame = egui::Window::new(label(root)).id(id).open(&mut open);
    frame = frame.collapsible(false);
    // As large as the script made it, as in AE. The user changes that only where it says so.
    let mut set = None;
    if root["resizes"] == true {
        // (egui's sizes are with the frame and the title.)
        let size = pair(&root["size"]).unwrap_or_default().round();
        let outer = size + ctx.data(|d| d.get_temp(around())).unwrap_or(AROUND);
        frame = frame.default_size(outer);
        // The script has given it another size than the one it knows.
        let held = ctx.data(|d| d.get_temp::<Held>(id));
        if !is_away(window) && held.is_none_or(|held| held.script != size) {
            frame = frame.min_size(outer).max_size(outer);
            set = Some(outer);
        }
    } else {
        frame = frame.resizable(false);
    }
    frame.show(ctx, |ui| {
        draw_window(ui, cx, window, root, Place::Window { set });
    });
    if !open && !is_away(window) {
        send(cx, window, json!({"close": true, "id": root["id"]}));
    }
}

/// Where a window of a script is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Dialog,
    Docked,
    /// `set`: it gets this size now, with its frame, because the script has given it another.
    Window {
        set: Option<egui::Vec2>,
    },
}

/// What is known of the size of a window, or of the place of a docked panel. A script is told of
/// another size only when that on the screen changes, never because the two differ: one that
/// answers with a size of its own would be told again in every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    /// As the script has it.
    script: egui::Vec2,
    /// On the screen at that time (less, where there is no room for the script's).
    screen: egui::Vec2,
    /// When the script was told last.
    at: f64,
}

#[derive(Debug, PartialEq)]
enum News {
    Nothing,
    /// The script has had its last size only just now: seconds from now.
    Later(f64),
    Tell,
}

/// How long the script has for one size before it hears of the next, while an edge is dragged.
const BETWEEN_SIZES: f64 = 0.08;

/// Whether the script is to hear that its window is as large as `screen`, being `script` for it.
/// `set`: it has just been made as large as the script wants.
fn news(
    held: Option<Held>,
    script: egui::Vec2,
    screen: egui::Vec2,
    (set, docked): (bool, bool),
    now: f64,
) -> (Held, News) {
    let told = Held {
        script: screen,
        screen,
        at: now,
    };
    match held {
        // The place of a docked panel is news to its script; a window is as large as that says.
        None if docked && script != screen => (told, News::Tell),
        Some(held) if !set && held.screen == screen => (held, News::Nothing),
        Some(held) if !set => match held.at + BETWEEN_SIZES - now {
            wait if wait > 0. => (held, News::Later(wait)),
            _ => (told, News::Tell),
        },
        _ => {
            let at = held.map_or(f64::NEG_INFINITY, |held| held.at);
            let held = Held { script, screen, at };
            (held, News::Nothing)
        }
    }
}

/// What a window has around its inside: its frame and title. As it is in BAE's theme, until the
/// first window has told ([`around`]).
const AROUND: egui::Vec2 = egui::vec2(14., 42.);

fn around() -> egui::Id {
    egui::Id::new("scriptui around a window")
}

/// Tells the script of `root` how large it is on the screen, when that is news.
fn tell_size(
    ui: &egui::Ui,
    cx: &mut PanelContext<'_>,
    w: &ScriptWindow,
    root: &Value,
    place: Place,
) {
    if root["resizes"] != true || is_away(w) || place == Place::Dialog || ui.is_sizing_pass() {
        return;
    }
    let (ctx, id) = (ui.ctx(), window_id(w, root));
    let screen = ui.available_size().round();
    let script = pair(&root["size"]).unwrap_or(screen).round();
    let mut set = false;
    if let Place::Window { set: Some(outer) } = place {
        set = true;
        // The first window shows what there is around it; it is set once more then.
        let known = ctx.data(|d| d.get_temp(around())).unwrap_or(AROUND);
        let is = (outer - screen).round();
        let fits = outer.x <= ctx.content_rect().width() && outer.y <= ctx.content_rect().height();
        let once = id.with("set again");
        if fits && is != known && ctx.data(|d| d.get_temp::<()>(once)).is_none() {
            ctx.data_mut(|d| {
                d.insert_temp(around(), is);
                d.insert_temp(once, ());
            });
            return ctx.request_repaint();
        }
    }
    let held = ctx.data(|d| d.get_temp::<Held>(id));
    let now = ui.input(|i| i.time);
    let (held, news) = news(held, script, screen, (set, place == Place::Docked), now);
    ctx.data_mut(|d| d.insert_temp(id, held));
    match news {
        News::Nothing => {}
        News::Later(wait) => {
            let wait = std::time::Duration::from_secs_f64(wait);
            ctx.request_repaint_after(wait);
        }
        News::Tell => {
            let value = [screen.x, screen.y];
            let event = json!({"id": root["id"], "kind": "onResize", "value": value});
            send(cx, w, event);
        }
    }
}

fn window_id(window: &ScriptWindow, root: &Value) -> egui::Id {
    egui::Id::new(("scriptui", window.id, root["id"].as_u64()))
}

/// Draws `root`, one of the windows [`shown`] has. While the script is away it looks as before,
/// but does not answer: nobody hears the events.
fn draw_window(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    w: &ScriptWindow,
    root: &Value,
    place: Place,
) {
    tell_size(ui, cx, w, root, place);
    let mut inside = |ui: &mut egui::Ui| {
        if is_away(w) {
            ui.visuals_mut().disabled_alpha = 1.0;
            ui.disable();
        }
        draw(ui, cx, w, root);
    };
    if matches!(place, Place::Window { .. }) && root["resizes"] == true {
        // What is too large for the window is cut off (AE) and does not push it open.
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let mut within = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        within.shrink_clip_rect(rect);
        inside(&mut within);
    } else {
        ui.scope(inside);
    }
}

fn send(cx: &mut PanelContext<'_>, w: &ScriptWindow, event: Value) {
    cx.invoke_with(
        RUN_SCRIPT,
        json!({"window":w.id,"event": event,"name": &*w.script,"by_user":true}),
    );
    cx.invoke(super::scripts::REPORT);
}

/// ScriptUI's look in AE 26.2 on macOS, measured on Motion Tools 2.
mod look {
    use egui::Color32;
    /// A panel's 1 pt border.
    pub const PANEL_BORDER: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
    pub const PANEL_RADIUS: f32 = 4.;
    /// The ground of a list, and how high its rows and its titles are.
    pub const FIELD: Color32 = Color32::from_rgb(0x0e, 0x0e, 0x0e);
    pub const ROW: f32 = 24.;
    pub const TITLES: f32 = 32.;
    /// A button's 2 pt outline; also its fill under the pointer.
    pub const BUTTON: Color32 = Color32::from_rgb(0x4b, 0x4b, 0x4b);
    /// The outline under the pointer.
    pub const BUTTON_HOT: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);
    /// Buttons are pills: rounded by half their height, at most this.
    pub const BUTTON_RADIUS: f32 = 12.;
    /// A slider's hollow knob and its 2 pt track.
    pub const KNOB: Color32 = Color32::from_rgb(0xb0, 0xb0, 0xb0);
    pub const KNOB_RADIUS: f32 = 6.5;
}

/// The texture of image `n` of `window`, decoded the first time it is
/// drawn (egui keeps it; `None` when it cannot be read).
fn image(ui: &egui::Ui, window: &ScriptWindow, n: u64) -> Option<egui::TextureHandle> {
    let key = egui::Id::new(("scriptui image", window.id, n));
    if let Some(texture) = ui
        .ctx()
        .data(|d| d.get_temp::<Option<egui::TextureHandle>>(key))
    {
        return texture;
    }
    let texture = window.images.get(&n).and_then(|source| {
        // A script's PNG bytes come as a string of characters 0–255.
        let bytes = match (source["data"].as_str(), source["path"].as_str()) {
            (Some(data), _) => data.chars().map(|c| c as u32 as u8).collect(),
            (None, Some(path)) => std::fs::read(path).ok()?,
            _ => return None,
        };
        let pixels = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            let jpeg = bae_media::small::Small::unpack(bytes, 16 * 1024 * 1024)?;
            egui::ColorImage::from_rgba_premultiplied(jpeg.size.map(|n| n as usize), &jpeg.rgba)
        } else {
            decode_png(&bytes)?
        };
        Some(ui.ctx().load_texture(
            format!("scriptui {n}"),
            pixels,
            egui::TextureOptions::LINEAR,
        ))
    });
    ui.ctx().data_mut(|d| d.insert_temp(key, texture.clone()));
    texture
}

fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let out = reader.next_frame(&mut buf).ok()?;
    let channels = out.color_type.samples();
    let rgba: Vec<u8> = buf[..out.buffer_size()]
        .chunks_exact(channels)
        .flat_map(|px| match channels {
            4 => [px[0], px[1], px[2], px[3]],
            3 => [px[0], px[1], px[2], 255],
            2 => [px[0], px[0], px[0], px[1]],
            _ => [px[0], px[0], px[0], 255],
        })
        .collect();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [out.width as usize, out.height as usize],
        &rgba,
    ))
}

/// A ScriptUI color ([r, g, b, a], 0–1).
fn color(v: &Value) -> Option<egui::Color32> {
    let c = |i: usize| (v[i].as_f64().unwrap_or(1.).clamp(0., 1.) * 255.).round() as u8;
    v.is_array()
        .then(|| egui::Color32::from_rgba_unmultiplied(c(0), c(1), c(2), c(3)))
}

/// A ScriptUI [x, y] or [width, height].
fn pair(v: &Value) -> Option<egui::Vec2> {
    let v = v.as_array()?;
    Some(egui::vec2(v[0].as_f64()? as f32, v[1].as_f64()? as f32))
}

/// How far below its top edge a panel with a title has its frame, and where its controls are
/// counted from in one that has a frame (AE 26.2.1 on a Mac).
const TITLE: f32 = 10.;
const INSIDE: f32 = 2.;
/// How high the tabs are above what the chosen one holds.
const TABS: f32 = 34.;

/// A panel's frame over `rect`, its title in a gap of the top line.
fn panel_frame(
    ui: &egui::Ui,
    rect: egui::Rect,
    title: egui::WidgetText,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let around = |clip: egui::Rect| {
        let clip = ui.clip_rect().intersect(clip);
        ui.painter().with_clip_rect(clip).rect(
            rect,
            look::PANEL_RADIUS,
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
    };
    if title.is_empty() {
        return around(rect);
    }
    let wide = f32::INFINITY;
    let galley = title.into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        wide,
        egui::TextStyle::Body,
    );
    let at = egui::pos2(rect.left() + 12., rect.top() - galley.size().y / 2.);
    let gap = (at.x - 5.)..=(at.x + galley.size().x + 5.);
    let line = rect.top() + stroke.width.max(1.) + 1.;
    let (top, end) = (rect.top()..=line, rect.right());
    around(egui::Rect::from_x_y_ranges(
        rect.left()..=*gap.start(),
        top.clone(),
    ));
    around(egui::Rect::from_x_y_ranges(gap.end().min(end)..=end, top));
    around(egui::Rect::from_x_y_ranges(
        rect.x_range(),
        line..=rect.bottom(),
    ));
    ui.painter().galley(at, galley, ui.visuals().text_color());
}

/// An image at its own size, centered in `rect` and clipped to it, as ScriptUI
/// draws icons.
fn picture(ui: &egui::Ui, rect: egui::Rect, texture: &egui::TextureHandle, tint: egui::Color32) {
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(rect))
        .image(
            texture.id(),
            egui::Rect::from_center_size(rect.center(), texture.size_vec2()),
            uv,
            tint,
        );
}

/// AE's ScriptUI slider: a hollow knob on a thin track, no number.
fn slider(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    value: &mut f64,
    min: f64,
    max: f64,
) -> egui::Response {
    let (rect, mut r) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let (left, right) = (
        rect.left() + look::KNOB_RADIUS + 1.,
        rect.right() - look::KNOB_RADIUS - 1.,
    );
    let span = (right - left).max(1.);
    if let Some(p) = r.interact_pointer_pos() {
        let t = f64::from(((p.x - left) / span).clamp(0., 1.));
        let v = min + t * (max - min);
        if v != *value {
            *value = v;
            r.mark_changed();
        }
    }
    let t = if max > min {
        ((*value - min) / (max - min)).clamp(0., 1.) as f32
    } else {
        0.
    };
    let knob = egui::pos2(left + t * span, rect.center().y);
    let painter = ui.painter();
    let track = egui::Stroke::new(2., look::BUTTON);
    let gap = look::KNOB_RADIUS + 2.;
    for (a, b) in [(left, knob.x - gap), (knob.x + gap, right)] {
        if b > a {
            painter.line_segment([egui::pos2(a, knob.y), egui::pos2(b, knob.y)], track);
        }
    }
    painter.circle_stroke(
        knob,
        look::KNOB_RADIUS - 1.,
        egui::Stroke::new(2., look::KNOB),
    );
    r
}

/// The controls in the container `node`, which is at `rect`: each where the script's layout put it,
/// `from` its corner.
fn inside(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    window: &ScriptWindow,
    node: &Value,
    rect: egui::Rect,
    from: egui::Vec2,
) {
    let clip = ui.clip_rect().intersect(rect);
    for child in node["children"].as_array().into_iter().flatten() {
        let (Some(at), Some(size)) = (pair(&child["at"]), pair(&child["size"])) else {
            continue;
        };
        // A line of text is in the middle of its height.
        let line = match child["type"].as_str() {
            Some("statictext") => child["multiline"] != true,
            Some("checkbox" | "radiobutton" | "dropdownlist") => true,
            _ => false,
        };
        let layout = match line {
            true => egui::Layout::left_to_right(egui::Align::Center),
            false => egui::Layout::top_down(egui::Align::Min),
        };
        let at = egui::Rect::from_min_size(rect.min + from + at, size);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(layout));
        ui.set_clip_rect(clip);
        draw(&mut ui, cx, window, child);
    }
}

/// A key as ScriptUI names it.
fn key_name(key: egui::Key) -> String {
    use egui::Key as K;
    match key {
        K::ArrowUp => "Up".into(),
        K::ArrowDown => "Down".into(),
        K::ArrowLeft => "Left".into(),
        K::ArrowRight => "Right".into(),
        key => key.name().to_owned(),
    }
}

/// `tell`s the script's listeners which keys go down and up, when what listens `has` them.
fn tell_keys(ui: &egui::Ui, has: bool, mut tell: impl FnMut(&str, Value)) {
    if !has {
        return;
    }
    let told = ui.input(|i| {
        let keys = i.events.iter().filter_map(|e| match e {
            egui::Event::Key { key, pressed, .. } => Some((*key, *pressed)),
            _ => None,
        });
        keys.collect::<Vec<_>>()
    });
    for (key, pressed) in told {
        let kind = if pressed { "keydown" } else { "keyup" };
        tell(kind, json!(key_name(key)));
    }
}

/// Whether a control in `rect` has the keyboard.
fn focus_inside(ui: &egui::Ui, rect: egui::Rect) -> bool {
    let focused = ui.memory(|m| m.focused());
    let at = focused.and_then(|id| ui.ctx().read_response(id));
    at.is_some_and(|r| rect.contains(r.rect.center()))
}

/// The columns of a list, `widths` of them given by the script, else alike.
fn column_widths(node: &Value, count: usize, room: f32) -> Vec<f32> {
    let widths = &node["columns"]["widths"];
    let alike = (room / count.max(1) as f32).max(20.);
    let width = |i: usize| widths[i].as_f64().map_or(alike, |w| w as f32);
    (0..count).map(width).collect()
}

/// A row of a list with columns, or its titles; each text stays in its column.
fn row(
    ui: &mut egui::Ui,
    cells: &[Value],
    widths: &[f32],
    active: bool,
    title: bool,
) -> egui::Response {
    let width = widths.iter().sum::<f32>().max(ui.available_width());
    let size = egui::vec2(width, if title { look::TITLES } else { look::ROW });
    let sense = if title {
        egui::Sense::hover()
    } else {
        egui::Sense::click()
    };
    let (rect, r) = ui.allocate_exact_size(size, sense);
    let style = ui.style().interact_selectable(&r, active);
    if !title && (active || r.hovered()) {
        ui.painter()
            .rect_filled(rect, style.corner_radius, style.weak_bg_fill);
    }
    let ink = if title {
        ui.visuals().text_color()
    } else {
        style.text_color()
    };
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    let font = script_font(ui.ctx(), body, title);
    let mut x = rect.left();
    for (cell, width) in cells.iter().zip(widths) {
        let place = egui::Rect::from_x_y_ranges(x..=x + width, rect.y_range());
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(place));
        let at = place.left_center() + egui::vec2(6., 0.);
        let text = cell.as_str().unwrap_or_default();
        painter.text(at, egui::Align2::LEFT_CENTER, text, font.clone(), ink);
        x += width;
    }
    r
}

/// What the script's listeners of a control hear of the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pointer {
    over: bool,
    /// Its button went down over the control and is not up yet.
    held: bool,
    /// Keep the button that started the gesture through its release.
    button: Option<egui::PointerButton>,
    /// Where it was last, in the control.
    at: egui::Vec2,
}

impl Pointer {
    /// What there is to tell now, in order: the pointer is at `at` (`over` the control or beside
    /// it), its button `down`, and `pressed` just now. Between two of these it may have been in
    /// many places: only the last one is told, so a script that is slower than the hand is not
    /// behind it. A button that is up is told whenever that is seen, also when it happened while
    /// the script was away: nothing stays in the hand.
    fn news(
        &mut self,
        (over, at): (bool, egui::Vec2),
        (pressed, down): (bool, bool),
    ) -> Vec<&'static str> {
        let mut out = Vec::new();
        if over != self.over {
            out.push(if over { "mouseover" } else { "mouseout" });
        }
        // Held, it is followed beside the control too: a handle is dragged that way.
        if at != self.at && (over || self.held) {
            out.push("mousemove");
        }
        if over && pressed {
            self.held = true;
            out.push("mousedown");
        }
        if self.held && !down {
            self.held = false;
            out.push("mouseup");
        }
        (self.over, self.at) = (over, at);
        out
    }
}

/// `tell`s the script's listeners what the pointer does over `rect` (`presses`, `moves`: they
/// listen to its button, to each place it is at), with the place in the control.
fn follow(
    ui: &egui::Ui,
    rect: egui::Rect,
    (presses, moves): (bool, bool),
    clicked: bool,
    mut tell: impl FnMut(&str, Value),
) {
    let key = ui.id().with("scriptui follow");
    let was: Pointer = ui.ctx().data(|d| d.get_temp(key)).unwrap_or_default();
    let over = ui.rect_contains_pointer(rect);
    use egui::PointerButton::{Middle, Primary, Secondary};
    let (button, pressed, down, click, at) = ui.input(|i| {
        let p = &i.pointer;
        let button = was.button.unwrap_or_else(|| {
            if p.secondary_pressed() {
                Secondary
            } else if p.button_pressed(Middle) {
                Middle
            } else {
                Primary
            }
        });
        // Pressed and let go between two frames is both.
        let down = p.button_down(button) && !p.button_released(button);
        (
            button,
            p.button_pressed(button),
            down,
            p.button_clicked(button),
            p.interact_pos(),
        )
    });
    let number = match button {
        Secondary => 2,
        Middle => 1,
        _ => 0,
    };
    let at = at.map_or(was.at, |p| (p - rect.min).round());
    let mut now = was;
    for kind in now.news((over, at), (pressed, down)) {
        let wanted = match kind {
            "mousemove" => moves,
            "mousedown" => presses,
            // (A click says so, too, and may close the window.)
            "mouseup" => presses && !clicked,
            _ => true,
        };
        if wanted {
            tell(kind, json!([at.x, at.y, number]));
            // Only onClick delivers primary clicks to the script's listeners.
            if kind == "mouseup" && button != Primary && over && click {
                tell("click", json!([at.x, at.y, number]));
            }
        }
    }
    now.button = now.held.then_some(button);
    if now != was {
        ui.ctx().data_mut(|d| d.insert_temp(key, now));
    }
}

/// The outlines of a path a script drew, each with whether it is closed.
fn outlines(steps: &Value, from: egui::Pos2) -> Vec<(Vec<egui::Pos2>, bool)> {
    let mut all: Vec<(Vec<egui::Pos2>, bool)> = Vec::new();
    for step in steps.as_array().into_iter().flatten() {
        let n = |i: usize| step[i].as_f64().unwrap_or_default() as f32;
        let at = from + egui::vec2(n(1), n(2));
        let (w, h) = (n(3), n(4));
        match step[0].as_str().unwrap_or_default() {
            "moveTo" => all.push((vec![at], false)),
            "lineTo" => match all.last_mut() {
                Some((points, false)) => points.push(at),
                _ => all.push((vec![at], false)),
            },
            "rectPath" => {
                let corners = [(0., 0.), (w, 0.), (w, h), (0., h)];
                let points = corners.map(|(x, y)| at + egui::vec2(x, y));
                all.push((points.to_vec(), true));
            }
            "ellipsePath" => {
                let middle = at + egui::vec2(w, h) / 2.;
                let point = |i: u16| {
                    let (sin, cos) = (f32::from(i) / 48. * std::f32::consts::TAU).sin_cos();
                    middle + egui::vec2(cos * w, sin * h) / 2.
                };
                all.push(((0..48).map(point).collect(), true));
            }
            "closePath" => all
                .iter_mut()
                .rev()
                .take(1)
                .for_each(|(_, closed)| *closed = true),
            _ => {}
        }
    }
    all
}

/// Whether `points` go around once and always turn the same way: a star whose lines cross only
/// does the latter.
fn convex(points: &[egui::Pos2]) -> bool {
    let size = points.len();
    let side = |i: usize| points[(i + 1) % size] - points[i % size];
    let (mut left, mut right) = (false, false);
    for i in 0..size {
        let turn = side(i).rot90().dot(side(i + 1));
        left |= turn > 0.;
        right |= turn < 0.;
    }
    let ways = (0..size).map(|i| side(i).x).filter(|x| *x != 0.);
    let ways: Vec<bool> = ways.map(|x| x > 0.).collect();
    let next = ways.iter().cycle().skip(1);
    !(left && right) && ways.iter().zip(next).filter(|(a, b)| a != b).count() <= 2
}

/// Cuts a filled path into triangles.
#[derive(Default)]
struct Cut;

/// The paths of the last frame, cut: what a script draws is cut again only when it changes.
type Cuts = egui::cache::FrameCache<Arc<Area>, Cut>;

/// The key: the points' numbers bit by bit.
impl egui::cache::ComputerMut<&[[u32; 2]], Arc<Area>> for Cut {
    fn compute(&mut self, points: &[[u32; 2]]) -> Arc<Area> {
        let number = |bits: u32| f64::from(f32::from_bits(bits));
        let points: Vec<[f64; 2]> = points.iter().map(|p| p.map(number)).collect();
        Arc::new(area::fill(&[points], area::Rule::NonZero))
    }
}

/// `points` filled, moved by `by`.
fn filled(
    ctx: &egui::Context,
    mut points: Vec<egui::Pos2>,
    by: egui::Vec2,
    fill: egui::Color32,
) -> egui::Shape {
    if convex(&points) {
        points.iter_mut().for_each(|p| *p += by);
        return egui::Shape::convex_polygon(points, fill, egui::Stroke::NONE);
    }
    let key: Vec<[u32; 2]> = points
        .iter()
        .map(|p| [p.x.to_bits(), p.y.to_bits()])
        .collect();
    let cut = ctx.memory_mut(|m| m.caches.cache::<Cuts>().get(key.as_slice()).clone());
    let mut mesh = egui::Mesh::default();
    for [x, y] in &cut.points {
        mesh.colored_vertex(egui::pos2(*x as f32, *y as f32) + by, fill);
    }
    mesh.indices = cut.triangles.concat();
    egui::Shape::mesh(mesh)
}

/// The interface's font, `bold` where there is one.
fn script_font(ctx: &egui::Context, size: f32, bold: bool) -> egui::FontId {
    let font = bold.then(|| bae_ui::theme::bold(ctx, size)).flatten();
    font.unwrap_or(egui::FontId::proportional(size))
}

/// What a control's `onDraw` drew ([`Value`]s of scriptui.js), over `rect`.
fn paint(ui: &egui::Ui, window: &ScriptWindow, rect: egui::Rect, drawn: &[Value]) {
    let painter = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(rect.expand(1.)));
    for what in drawn {
        let at = rect.min + pair(&what["at"]).unwrap_or_default();
        if let Some(fill) = color(&what["fill"]) {
            for (points, _) in outlines(&what["path"], egui::Pos2::ZERO) {
                if points.len() > 2 {
                    painter.add(filled(ui.ctx(), points, rect.min.to_vec2(), fill));
                }
            }
        } else if let Some(line) = color(&what["line"]) {
            let stroke = egui::Stroke::new(what["width"].as_f64().unwrap_or(1.) as f32, line);
            for (points, closed) in outlines(&what["path"], rect.min) {
                painter.add(match closed {
                    true => egui::Shape::closed_line(points, stroke),
                    false => egui::Shape::line(points, stroke),
                });
            }
        } else if let Some(text) = what["text"].as_str() {
            let size = what["font"].as_f64().unwrap_or(12.) as f32;
            let font = script_font(ui.ctx(), size, what["bold"] == true);
            let ink = color(&what["color"]).unwrap_or_else(|| ui.visuals().text_color());
            painter.text(at, egui::Align2::LEFT_TOP, text, font, ink);
        } else if let Some(texture) = what["image"].as_u64().and_then(|n| image(ui, window, n)) {
            let size = pair(&what["size"]).unwrap_or_else(|| texture.size_vec2());
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
            let rect = egui::Rect::from_min_size(at, size);
            painter.image(texture.id(), rect, uv, egui::Color32::WHITE);
        }
    }
}

fn draw(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, window: &ScriptWindow, node: &Value) {
    let id = node["id"].as_u64().unwrap_or_default();
    ui.push_id((window.id, id), |ui| {
        let enabled = node["enabled"] == true;
        ui.add_enabled_ui(enabled, |ui| {
            let text = label(node);
            // Modifier keys go with every event (ScriptUI.environment.keyboardState).
            let keys = ui.input(|i| i.modifiers);
            let modifiers = json!({
                "shift": keys.shift, "alt": keys.alt, "ctrl": keys.ctrl, "meta": keys.mac_cmd
            });
            let event = |cx: &mut PanelContext<'_>, kind: &str, value: Value| {
                let event = json!({"id": id, "kind": kind, "value": value, "modifiers": modifiers});
                send(cx, window, event);
            };
            let listens = (node["presses"] == true, node["moves"] == true);
            let hears = node["hover"] == true || listens.0 || listens.1;
            // (A script's 12 is the size of the texts around it.)
            let body = egui::TextStyle::Body.resolve(ui.style()).size;
            let font = node["font"]["size"].as_f64().map(|size| {
                let bold = node["font"]["bold"] == true;
                script_font(ui.ctx(), body * size as f32 / 12., bold)
            });
            let rich = |text: &str| {
                let mut rich = egui::RichText::new(text);
                if let Some(c) = color(&node["foreground"]) {
                    rich = rich.color(c);
                }
                if let Some(font) = &font {
                    rich = rich.font(font.clone());
                }
                match node["font"]["italic"] == true {
                    true => rich.italics(),
                    false => rich,
                }
            };
            let size = pair(&node["size"]);
            let fixed = size.filter(|s| s.x > 0. && s.y > 0.);
            let mut response = None;
            let mut activate = false;
            let place = egui::Rect::from_min_size(ui.max_rect().min, size.unwrap_or_default());
            let own = node["draw"].as_array();
            let as_usual = own.is_none_or(|all| all.iter().any(|what| what["os"] == true));
            match node["type"].as_str().unwrap_or_default() {
                "custombutton" | "customboundedvalue" | "customview" => {
                    let r = ui.allocate_rect(place, egui::Sense::click());
                    if node["type"] == "custombutton" && as_usual {
                        let shade = if r.is_pointer_button_down_on() {
                            68
                        } else if r.hovered() {
                            110
                        } else {
                            88
                        };
                        ui.painter()
                            .rect_filled(r.rect, 4., egui::Color32::from_gray(shade));
                    }
                    response = Some(r);
                }
                // Drawn by the script (`onDraw`), a button is no less one.
                "button" | "iconbutton" | "image" | "statictext" if !as_usual => {
                    let presses = node["type"] == "button"
                        || node["type"] == "iconbutton"
                        || (node["type"] == "image" && listens.0);
                    let sense = if presses {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    };
                    let r = ui.allocate_rect(place, sense);
                    activate = r.clicked();
                    response = Some(r);
                }
                "tabbedpanel" => {
                    let (rect, _) =
                        ui.allocate_exact_size(size.unwrap_or_default(), egui::Sense::hover());
                    if let Some(tabs) = node["items"].as_array() {
                        let line = egui::Layout::left_to_right(egui::Align::Center);
                        let head =
                            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 26.));
                        let head = egui::UiBuilder::new().max_rect(head).layout(line);
                        let ui = &mut ui.new_child(head);
                        for (i, tab) in tabs.iter().enumerate() {
                            let selected = node["selection"] == i;
                            let text = tab.as_str().unwrap_or("");
                            if ui.selectable_label(selected, text).clicked() && !selected {
                                event(cx, "onChange", json!(i));
                            }
                        }
                    }
                    inside(ui, cx, window, node, rect, egui::vec2(0., TABS));
                    return;
                }
                "dialog" | "palette" | "window" | "panel" | "group" | "tab" => {
                    let framed = node["border"] == true;
                    let stroke = if framed {
                        egui::Stroke::new(1., look::PANEL_BORDER)
                    } else {
                        egui::Stroke::NONE
                    };
                    let fill = color(&node["background"]).unwrap_or(egui::Color32::TRANSPARENT);
                    let titled = node["type"] == "panel" && !text.is_empty();
                    let top = if titled { TITLE } else { 0. };
                    let from = match (framed, titled) {
                        (true, true) => egui::vec2(INSIDE, TITLE + 1.),
                        (true, false) => egui::vec2(INSIDE, INSIDE),
                        (false, _) => egui::vec2(0., top),
                    };
                    let extent = || {
                        (node["children"].as_array().into_iter().flatten())
                            .filter_map(|c| Some(pair(&c["at"])? + pair(&c["size"])? + from))
                            .fold(egui::Vec2::ZERO, egui::Vec2::max)
                    };
                    let size = size.unwrap_or_else(extent);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let mut frame = rect;
                    frame.min.y = (rect.top() + top).min(rect.bottom());
                    let title = if titled { rich(text) } else { rich("") };
                    if as_usual {
                        panel_frame(ui, frame, title.into(), fill, stroke);
                    }
                    paint(ui, window, rect, own.map_or(&[][..], Vec::as_slice));
                    inside(ui, cx, window, node, rect, from);
                    if node["keys"] == true {
                        let has = node["type"] == "dialog" || focus_inside(ui, rect);
                        tell_keys(ui, has, |kind, key| event(cx, kind, key));
                    }
                    if hears {
                        follow(ui, rect, listens, false, |kind, at| event(cx, kind, at));
                    }
                    return;
                }
                "button" => {
                    let button = egui::Button::new(rich(text));
                    let r = match size {
                        Some(s) if s.x > 0. => ui.add_sized(s, button),
                        _ => ui.add(button),
                    };
                    activate = r.clicked();
                    response = Some(r);
                }
                "iconbutton" | "image" => {
                    // The image for the state: disabled, pressed, under the pointer.
                    let hover_key = egui::Id::new(("scriptui hover", window.id, id));
                    let hovered = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(hover_key))
                        .unwrap_or(false);
                    let pressed = hovered && ui.input(|i| i.pointer.primary_down());
                    let icon = &node["icon"];
                    let state = |k: &str| icon[k].as_u64().and_then(|n| image(ui, window, n));
                    let normal = state("normal");
                    // Without its own disabled image, a disabled control's image is dimmed.
                    let tint = if enabled || icon["disabled"].is_u64() {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_white_alpha(100)
                    };
                    let texture = if !enabled {
                        state("disabled").or(normal)
                    } else if pressed {
                        state("pressed").or(state("rollover")).or(normal)
                    } else if hovered {
                        state("rollover").or(normal)
                    } else {
                        normal
                    };
                    let selected = node["toggle"] == true && node["value"] == true;
                    let r = match (texture, node["type"].as_str(), fixed) {
                        (Some(t), Some("image"), _) => {
                            let s = fixed.unwrap_or_else(|| t.size_vec2());
                            let sense = if listens.0 {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            };
                            let (rect, r) = ui.allocate_exact_size(s, sense);
                            picture(ui, rect, &t, tint);
                            r
                        }
                        (Some(t), _, Some(s)) if text.is_empty() => {
                            let (rect, r) = ui.allocate_exact_size(s, egui::Sense::click());
                            // AE 26 outlines every iconbutton (an opaque image covers
                            // it) and fills it under the pointer.
                            let down = r.is_pointer_button_down_on();
                            let hot = enabled && (r.hovered() || down || selected);
                            let (fill, line) = if hot {
                                (look::BUTTON, look::BUTTON_HOT)
                            } else {
                                (egui::Color32::TRANSPARENT, look::BUTTON)
                            };
                            let radius = (rect.height() / 2.).min(look::BUTTON_RADIUS);
                            ui.painter().rect(
                                rect,
                                radius,
                                fill,
                                egui::Stroke::new(2., line),
                                egui::StrokeKind::Inside,
                            );
                            picture(ui, rect, &t, tint);
                            r
                        }
                        (Some(t), _, _) => {
                            let picture = egui::Image::new((t.id(), t.size_vec2()));
                            let button = if text.is_empty() {
                                egui::Button::image(picture)
                            } else {
                                egui::Button::image_and_text(picture, rich(text))
                            };
                            let button = button.frame(node["flat"] != true).selected(selected);
                            match size {
                                Some(s) if s.x > 0. => ui.add_sized(s, button),
                                _ => ui.add(button),
                            }
                        }
                        (None, Some("image"), _) => ui.label(rich(text)),
                        (None, _, _) => ui.button(rich(text)),
                    };
                    activate = r.clicked();
                    ui.ctx().data_mut(|d| d.insert_temp(hover_key, r.hovered()));
                    response = Some(r);
                }
                "statictext" => {
                    // One line, unless the script asks for more (AE).
                    let label = egui::Label::new(rich(text));
                    response = Some(ui.add(match node["multiline"] == true {
                        true => label,
                        false => label.extend(),
                    }));
                }
                "edittext" => {
                    let mut value = text.to_owned();
                    let align = match node["justify"].as_str() {
                        Some("center") => egui::Align::Center,
                        Some("right") => egui::Align::Max,
                        _ => egui::Align::Min,
                    };
                    let mut edit = if node["multiline"] == true {
                        egui::TextEdit::multiline(&mut value)
                    } else {
                        egui::TextEdit::singleline(&mut value)
                    }
                    .horizontal_align(align)
                    .vertical_align(match node["multiline"] == true {
                        true => egui::Align::Min,
                        false => egui::Align::Center,
                    })
                    .margin(egui::Margin::symmetric(8, 2))
                    .password(node["password"] == true)
                    .interactive(node["readonly"] != true);
                    if let Some(s) = fixed {
                        edit = edit.desired_width(s.x);
                    }
                    let r = if let Some(size) = fixed {
                        ui.add_sized(size, edit)
                    } else {
                        ui.add(edit)
                    };
                    if node["multiline"] != true
                        && node["readonly"] != true
                        && node["password"] != true
                    {
                        bae_ui::dialog::select_on_entry(&r, &value);
                    }
                    if r.changed() {
                        event(cx, "onChanging", json!(value));
                    }
                    if node["keys"] == true {
                        let has = r.has_focus() || r.lost_focus();
                        tell_keys(ui, has, |kind, key| event(cx, kind, key));
                    }
                    if r.lost_focus() {
                        event(cx, "onChange", json!(value));
                        if node["enters"] == true && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            event(cx, "onEnterKey", json!(value));
                        }
                    }
                    response = Some(r);
                }
                "checkbox" => {
                    let mut value = node["value"] == true;
                    if bae_ui::widgets::checkbox(ui, &mut value, text).changed() {
                        event(cx, "onClick", json!(value));
                    }
                }
                "radiobutton" => {
                    if bae_ui::widgets::radio(ui, node["value"] == true, text).clicked() {
                        event(cx, "onClick", json!(true));
                    }
                }
                "dropdownlist" | "listbox" | "treeview" => {
                    let Some(items) = node["items"].as_array() else {
                        return;
                    };
                    let selected = node["selection"].as_u64().map(|i| i as usize);
                    let count = (items.iter().filter_map(Value::as_array))
                        .chain(node["columns"]["titles"].as_array())
                        .map(Vec::len)
                        .max();
                    let widths = column_widths(node, count.unwrap_or(1), ui.available_width());
                    let mut choices = |ui: &mut egui::Ui| {
                        for (i, item) in items.iter().enumerate() {
                            if item.is_null() {
                                ui.separator();
                                continue;
                            }
                            let active = selected == Some(i)
                                || node["selection"]
                                    .as_array()
                                    .is_some_and(|rows| rows.iter().any(|row| row == i));
                            let response = if let Some(text) = item.as_str() {
                                ui.selectable_label(active, text)
                            } else if let Some(cells) = item.as_array() {
                                row(ui, cells, &widths, active, false)
                            } else {
                                ui.horizontal(|ui| {
                                    ui.add_space(14. * item["depth"].as_u64().unwrap_or(0) as f32);
                                    if let Some(open) = item["expanded"].as_bool() {
                                        if ui.small_button(if open { "−" } else { "+" }).clicked()
                                        {
                                            event(
                                                cx,
                                                if open { "onCollapse" } else { "onExpand" },
                                                json!(i),
                                            );
                                        }
                                    } else {
                                        ui.add_space(14.);
                                    }
                                    ui.selectable_label(
                                        active,
                                        item["text"].as_str().unwrap_or_default(),
                                    )
                                })
                                .inner
                            };
                            if response.clicked() {
                                event(cx, "onChange", json!(i));
                            }
                            if node["doubles"] == true && bae_ui::clicks::double_clicked(&response)
                            {
                                event(cx, "onDoubleClick", json!(i));
                            }
                        }
                    };
                    if node["type"] != "dropdownlist" {
                        // The titles are above the box with the rows (AE).
                        if node["columns"].is_object() {
                            ui.spacing_mut().item_spacing.y = 0.;
                        }
                        if let Some(titles) = node["columns"]["titles"].as_array() {
                            row(ui, titles, &widths, false, true);
                        }
                        let well = ui.available_rect_before_wrap();
                        ui.painter().rect(
                            well,
                            look::PANEL_RADIUS,
                            look::FIELD,
                            egui::Stroke::new(1., look::PANEL_BORDER),
                            egui::StrokeKind::Inside,
                        );
                        let inside = egui::UiBuilder::new().max_rect(well.shrink(1.));
                        ui.scope_builder(inside, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink(false)
                                .show(ui, &mut choices)
                        });
                    } else {
                        // (A line between items counts among them for the script.)
                        let shown: Vec<usize> =
                            (0..items.len()).filter(|i| !items[*i].is_null()).collect();
                        let of = |i: usize| shown.iter().position(|n| *n == i);
                        let mut chosen = selected.and_then(of).unwrap_or(usize::MAX);
                        let entries: Vec<_> = (items.iter())
                            .map(|item| match item.as_str() {
                                Some(text) => bae_ui::dialog::Choice::Item(text),
                                None => bae_ui::dialog::Choice::Separator,
                            })
                            .collect();
                        let size = fixed.unwrap_or(egui::vec2(ui.available_width(), 27.));
                        let r = bae_ui::dialog::dropdown_sized(
                            ui,
                            "choices",
                            &mut chosen,
                            &entries,
                            size,
                        );
                        if r.changed() {
                            event(cx, "onChange", json!(shown[chosen]));
                        }
                        response = Some(r);
                    }
                }
                "slider" | "scrollbar" | "progressbar" => {
                    let min = node["min"].as_f64().unwrap_or(0.);
                    let max = node["max"].as_f64().unwrap_or(100.).max(min);
                    let mut value = node["value"].as_f64().unwrap_or(min);
                    if node["type"] != "progressbar" {
                        let r = slider(
                            ui,
                            fixed.unwrap_or(egui::vec2(100., 20.)),
                            &mut value,
                            min,
                            max,
                        );
                        if r.drag_stopped() || (r.changed() && !r.dragged()) {
                            event(cx, "onChange", json!(value));
                        } else if r.changed() {
                            event(cx, "onChanging", json!(value));
                        }
                        response = Some(r);
                    } else {
                        ui.add(egui::ProgressBar::new(
                            ((value - min) / (max - min).max(f64::EPSILON)).clamp(0., 1.) as f32,
                        ));
                    }
                }
                _ => {}
            }
            paint(ui, window, place, own.map_or(&[][..], Vec::as_slice));
            if enabled && hears {
                let rect = response.as_ref().map_or(place, |r| r.rect);
                let clicked = response.as_ref().is_some_and(egui::Response::clicked);
                follow(ui, rect, listens, clicked, |kind, at| event(cx, kind, at));
            }
            if activate {
                event(cx, "onClick", Value::Null);
            }
            let Some(r) = response else {
                return;
            };
            // Even a press and release between paints must send mousedown first.
            if r.clicked()
                && matches!(
                    node["type"].as_str(),
                    Some("custombutton" | "customboundedvalue" | "customview")
                )
            {
                let at = r
                    .interact_pointer_pos()
                    .map_or(egui::Vec2::ZERO, |p| p - r.rect.min);
                event(cx, "onClick", json!([at.x, at.y]));
            }
            // `control.active = true`, once each time the script says so.
            if let Some(n) = node["focus"].as_u64() {
                let key = egui::Id::new(("scriptui focus", window.id));
                if ui.ctx().data(|d| d.get_temp::<u64>(key)) != Some(n) {
                    ui.ctx().data_mut(|d| d.insert_temp(key, n));
                    r.request_focus();
                }
            }
            if node["activates"] == true {
                if r.gained_focus() {
                    event(cx, "onActivate", Value::Null);
                } else if r.lost_focus() {
                    event(cx, "onDeactivate", Value::Null);
                }
            }
            if let Some(tip) = node["tip"].as_str().filter(|t| !t.is_empty()) {
                r.on_hover_text(tip);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    /// The frames of a window whose edge the user drags, and a script that answers with `answer`:
    /// how often that is told, and the size there is at the end.
    fn dragged(answer: impl Fn(egui::Vec2) -> egui::Vec2, room: egui::Vec2) -> (u32, egui::Vec2) {
        let (mut script, mut held, mut told) = (vec2(250., 200.), None, 0);
        let mut screen = script;
        for frame in 0..600 {
            let set = held.is_none_or(|held: Held| held.script != script);
            if set {
                screen = script.min(room);
            } else if (60..120).contains(&frame) {
                screen = vec2(250. + (frame - 59) as f32, 200.).min(room);
            }
            let now = f64::from(frame) / 60.;
            let (after, news) = news(held, script, screen, (set, false), now);
            held = Some(after);
            if news == News::Tell {
                told += 1;
                script = answer(screen);
            }
        }
        (told, screen)
    }

    /// A script hears of a size once, whatever it answers: one that lays itself out again and is
    /// as large as before, one there is no room for, one that takes the size as it is.
    #[test]
    fn a_script_is_told_of_a_size_and_not_of_its_own_answer() {
        let room = vec2(2000., 1000.);
        let (told, last) = dragged(|size| size, room);
        assert!((10..=14).contains(&told), "{told} in a second");
        assert_eq!(last, vec2(310., 200.), "and the last one");
        let own = vec2(250., 200.);
        let (told, last) = dragged(|_| own, room);
        assert!(told <= 14, "{told}: only while the edge is dragged");
        assert_eq!(last, own);
        let (told, last) = dragged(|size| size + vec2(9., 9.), vec2(255., 190.));
        assert!(told <= 14, "{told}");
        assert!(last.x <= 255. && last.y <= 190.);
        // Never dragged, and no room from the start.
        assert_eq!(
            dragged(|size| size, vec2(100., 100.)),
            (0, vec2(100., 100.))
        );
    }

    #[test]
    fn picture_reports_secondary_clicks_in_order() {
        let ctx = egui::Context::default();
        let pos = egui::pos2(20., 20.);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::ALT,
        };
        let mut events = Vec::new();
        for input in [
            vec![egui::Event::PointerMoved(pos)],
            vec![button(true)],
            vec![button(false)],
        ] {
            let input = egui::RawInput {
                events: input,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let rect = egui::Rect::from_center_size(pos, egui::vec2(16., 16.));
                ui.allocate_rect(rect, egui::Sense::click());
                follow(ui, rect, (true, false), false, |kind, point| {
                    if kind != "mouseover" {
                        events.push((kind.to_owned(), point[2].as_u64()));
                    }
                });
            });
            output.textures_delta.clear();
        }
        let expected = ["mousedown", "mouseup", "click"].map(|kind| (kind.to_owned(), Some(2)));
        assert_eq!(events, expected);
    }

    /// A handle dragged out of its control and let go there; one let go while the script was
    /// away; a hand faster than the window.
    #[test]
    fn a_control_hears_where_the_pointer_is_until_it_lets_go() {
        let mut p = Pointer::default();
        let mut hears = |x: f32, y: f32, pressed: bool, down: bool| {
            let over = (0. ..120.).contains(&x) && (0. ..40.).contains(&y);
            p.news((over, vec2(x, y)), (pressed, down)).join(" ")
        };
        assert_eq!(hears(-5., 10., false, false), "");
        assert_eq!(hears(5., 10., false, false), "mouseover mousemove");
        assert_eq!(hears(5., 10., false, false), "");
        assert_eq!(hears(30., 10., true, true), "mousemove mousedown");
        assert_eq!(hears(30., 10., false, true), "");
        assert_eq!(hears(90., 12., false, true), "mousemove");
        assert_eq!(hears(-20., -8., false, true), "mouseout mousemove");
        assert_eq!(hears(-30., -8., false, true), "mousemove");
        assert_eq!(hears(-31., -8., false, false), "mousemove mouseup");
        assert_eq!(hears(-40., -8., false, false), "");
        // Pressed beside it, and dragged over it: not its own.
        assert_eq!(hears(-40., -8., true, true), "");
        assert_eq!(hears(10., 10., false, true), "mouseover mousemove");
        assert_eq!(hears(10., 10., false, false), "");
        // Pressed and let go between two frames.
        assert_eq!(hears(10., 10., true, false), "mousedown mouseup");
    }

    /// The script of a docked panel hears of its place at first, too.
    #[test]
    fn a_docked_panel_hears_how_large_its_place_is() {
        let (own, place) = (vec2(250., 200.), vec2(316., 120.));
        let (held, first) = news(None, own, place, (false, true), 1.);
        assert_eq!(first, News::Tell);
        // (It keeps a size of its own, or takes that: nothing more is said.)
        for script in [own, place] {
            let (_, next) = news(Some(held), script, place, (false, true), 2.);
            assert_eq!(next, News::Nothing);
        }
        let wider = vec2(400., 120.);
        let (_, soon) = news(Some(held), place, wider, (false, true), 1.03);
        assert!(matches!(soon, News::Later(wait) if (0.04..0.06).contains(&wait)));
        let (_, then) = news(Some(held), place, wider, (false, true), 1.2);
        assert_eq!(then, News::Tell);
        assert_eq!(news(None, place, place, (false, true), 1.).1, News::Nothing);
    }
    use egui::cache::CacheTrait as _;

    fn area_of(p: &[egui::Pos2]) -> f32 {
        let cross = |i: usize| p[i].to_vec2().rot90().dot(p[(i + 1) % p.len()].to_vec2());
        ((0..p.len()).map(cross).sum::<f32>() / 2.).abs()
    }

    /// Of all triangles of a filled path.
    fn cut_area(shape: &egui::Shape) -> f32 {
        let egui::Shape::Mesh(mesh) = shape else {
            panic!("not cut into triangles");
        };
        let corner = |i: &u32| mesh.vertices[*i as usize].pos;
        let triangle = |t: &[u32]| area_of(&t.iter().map(corner).collect::<Vec<_>>());
        mesh.indices.chunks(3).map(triangle).sum()
    }

    /// A path a script fills is filled where it is not convex, too, and nowhere else.
    #[test]
    fn a_drawn_path_is_filled_as_it_is() {
        // An arrow: 10 × 4 of shaft, a head of 12 × 6, and a notch behind.
        let steps = json!([
            ["moveTo", 2, 3],
            ["lineTo", 0, 0],
            ["lineTo", 10, 0],
            ["lineTo", 10, -3],
            ["lineTo", 16, 3],
            ["lineTo", 10, 9],
            ["lineTo", 10, 6],
            ["lineTo", 0, 6],
            ["closePath"]
        ]);
        let all = outlines(&steps, egui::pos2(100., 50.));
        assert_eq!((all.len(), all[0].0.len(), all[0].1), (1, 8, true));
        let ctx = egui::Context::default();
        let red = |points: &[egui::Pos2]| {
            filled(&ctx, points.to_vec(), egui::Vec2::ZERO, egui::Color32::RED)
        };
        assert!((cut_area(&red(&all[0].0)) - area_of(&all[0].0)).abs() < 0.01);
        // A star in one stroke: its middle is run around twice and filled once.
        let star: Vec<_> = (0..5)
            .map(|i| egui::Vec2::angled(i as f32 * 0.8 * std::f32::consts::PI) * 50.)
            .map(|v| v.to_pos2())
            .collect();
        assert!((cut_area(&red(&star)) - 2806.4).abs() < 1.);
        let square = outlines(&json!([["rectPath", 1, 2, 3, 4]]), egui::Pos2::ZERO);
        assert_eq!(square[0].0[2], egui::pos2(4., 6.));
        assert!(matches!(red(&square[0].0), egui::Shape::Path(_)));
    }

    /// A curve of 2000 points is drawn in no time, every frame: cut once, and not by going
    /// through all of its corners for each of them.
    #[test]
    fn a_long_curve_does_not_hold_the_window() {
        let mut steps = vec![json!(["moveTo", 0, 200])];
        steps.extend((0..2000).map(|i| {
            let x = f64::from(i) * 0.3;
            let y = 100. + 60. * (x * 0.11).sin() + 25. * (x * 0.9).cos();
            json!(["lineTo", x, y])
        }));
        steps.push(json!(["lineTo", 600, 200]));
        let steps = Value::Array(steps);
        let ctx = egui::Context::default();
        let draw = || {
            let start = std::time::Instant::now();
            let points = outlines(&steps, egui::Pos2::ZERO).remove(0).0;
            let shape = filled(&ctx, points, egui::vec2(7., 9.), egui::Color32::RED);
            (start.elapsed(), shape)
        };
        let (first, shape) = draw();
        let again = (0..5).map(|_| draw().0).min().unwrap();
        println!("2000 points: {first:?} the first time, then {again:?}");
        let whole = area_of(&outlines(&steps, egui::Pos2::ZERO)[0].0);
        assert!((cut_area(&shape) / whole - 1.).abs() < 1e-3);
        // (Without optimization everything takes many times as long.)
        let most = if cfg!(debug_assertions) { 40 } else { 2 };
        assert!(first.as_millis() < most && again.as_millis() < most);
        assert_eq!(ctx.memory_mut(|m| m.caches.cache::<Cuts>().len()), 1);
    }

    /// The panels of scripts are below everything else in the Window menu: those in the folder of
    /// After Effects by their names among the two that come with it, then the user's own by theirs
    /// (AE 26.2.1); what a plug-in puts at the top stays there.
    #[test]
    fn scripts_panels_are_last_in_the_window_menu() {
        use bae_ui::menu::{MenuEntry, MenuPos};

        let (panels, menu) = (bae_app::Registry::new(), bae_app::Registry::new());
        let (owner, windows) = (bae_app::Owner::Core, ScriptWindows::default());
        // (Theirs are there before the program's own.)
        for (name, with_ae) in [
            ("a2.jsx", false),
            ("a10.jsx", false),
            ("B.jsx", false),
            ("Zoom.jsx", true),
            ("Motion Tools 2.jsxbin", true),
        ] {
            let path = name.into();
            let file = PanelFile::new(path, with_ae);
            register_panel(&panels, &menu, &owner, &windows, &file);
        }
        let top = bae_ui::MenuItemSpec::new(&["Window"], "A plug-in's", "plugin.command");
        let top = top.at(vec![MenuPos::new(0, -10_000)]);
        for (id, item) in crate::menus::items()
            .into_iter()
            .chain([("top".into(), top)])
        {
            menu.register(owner.clone(), id, item).unwrap();
        }
        let tree = bae_ui::menu::build_menus_localized(
            &menu.snapshot(),
            crate::menus::WORKSPACE,
            &str::to_owned,
        );
        let window = &tree
            .menus
            .iter()
            .find(|(top, _)| top == "Window")
            .unwrap()
            .1;
        let titles = window.iter().map(|entry| match entry {
            MenuEntry::Item { spec, .. } => &spec.title[..],
            MenuEntry::Separator => "---",
            MenuEntry::Submenu { title, .. } => title,
        });
        let titles: Vec<&str> = titles.collect();
        assert_eq!(titles[..2], ["A plug-in's", "Workspace"]);
        let last = titles.iter().rposition(|t| *t == "---").unwrap();
        assert_eq!(titles[last - 1], "Timeline");
        let with_ae = [
            "Create Nulls From Paths.jsx",
            "Motion Tools 2.jsxbin",
            "VR Comp Editor.jsx",
            "Zoom.jsx",
        ];
        let own = ["B.jsx", "a10.jsx", "a2.jsx"];
        assert_eq!(titles[last + 1..], [&with_ae[..], &own].concat());
    }
}

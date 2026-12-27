//! egui presentation of live ExtendScript windows and docked panels.
use bae_app::{AppBuilder, Resources};
use bae_script::{RUN_SCRIPT, ScriptWindow, ScriptWindows};
use bae_ui::{Panel, PanelContext, PanelKind, tr};
use serde_json::{Value, json};

use crate::scripts::Whose;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `folders`: those with scripts, the first first.
pub(crate) fn install(app: &mut AppBuilder, folders: &[(Whose, PathBuf)]) {
    let windows = ScriptWindows::default();
    app.insert_resource(windows.clone());
    let dialogs: Arc<dyn bae_ui::DialogHost> = Arc::new(Host(windows.clone()));
    let _ = app.register_arc("bae.scriptui", dialogs);
    let owner = app.current_owner();
    let panels = app.registry::<PanelKind>();
    let menu = app.registry::<bae_ui::MenuItemSpec>();
    for path in panel_files(folders) {
        register_panel(&panels, &menu, &owner, &windows, &path);
    }
}

/// Panels that come with After Effects and that BAE has itself (Window menu).
const BAES_OWN: &[&str] = &["Create Nulls From Paths.jsx", "VR Comp Editor.jsx"];

/// The panels in `folders`, of each name the first.
pub(crate) fn panel_files(folders: &[(Whose, PathBuf)]) -> Vec<PathBuf> {
    let mut names = std::collections::HashSet::new();
    let all = folders.iter().flat_map(|(whose, dir)| {
        let files = super::scripts::installed_scripts(&dir.join(PANELS_FOLDER));
        files.into_iter().map(|file| (*whose, file))
    });
    all.filter_map(|(whose, file)| {
        let name = file.file_name()?.to_string_lossy().into_owned();
        let own = whose == Whose::AfterEffects && BAES_OWN.contains(&name.as_str());
        (!own && names.insert(name)).then_some(file)
    })
    .collect()
}

/// The panels of `files` and no others: what is there already stays, a panel that is open goes
/// on.
pub(crate) fn keep_panels(menus: &crate::scripts::ScriptMenus, files: &[PathBuf]) {
    let keys: Vec<String> = files.iter().map(|f| key(f)).collect();
    let there = menus.panels.snapshot();
    let gone = there
        .iter()
        .map(|e| e.id())
        .filter(|id| id.starts_with(KEY));
    for id in gone.filter(|id| !keys.iter().any(|k| k[..] == ***id)) {
        menus.panels.unregister(id);
        menus.menu.unregister(&format!("menu.window.{id}"));
    }
    for (file, key) in files.iter().zip(&keys) {
        if !menus.panels.contains(key) {
            let (panels, menu) = (&menus.panels, &menus.menu);
            register_panel(panels, menu, &menus.owner, &menus.windows, file);
        }
    }
}

/// How the ids of scripts' panels begin.
const KEY: &str = "scriptui.";

pub(crate) fn key(path: &Path) -> String {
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
    path: &Path,
) {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let key = key(path);
    let panel = key.clone();
    let program = Arc::new(bae_script::PanelProgram::new(path.to_owned()));
    windows.register_panel(key.clone(), program.clone());
    let item = bae_ui::MenuItemSpec::new(&["Window"], &name, bae_ui::action::ids::OPEN_PANEL)
        .params(json!({"id": key}))
        .workspace(crate::menus::WORKSPACE);
    let _ = menu.replace(owner.clone(), format!("menu.window.{key}"), Arc::new(item));
    let windows = windows.clone();
    let file = path.to_owned();
    // As in AE: the Window menu names the file, the panel's tab its name
    // without the extension.
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let kind = PanelKind::new(title, move |_| {
        Box::new(Dock {
            windows: windows.clone(),
            panel: panel.clone(),
            program: program.clone(),
            file: file.clone(),
            started: false,
        })
    });
    let _ = panels.replace(owner.clone(), key, Arc::new(kind));
}

pub(crate) const ZH: &[(&str, &str)] = &[("Confirm", "确认"), ("Prompt", "输入")];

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
                Some("dialog") => {
                    let result = bae_ui::dialog::window(ctx, id, title, |ui| {
                        draw_window(ui, cx, &window, root);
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
    started: bool,
}

impl Panel for Dock {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        if !self.started {
            if !self.program.ready() {
                ui.spinner();
                return;
            }
            self.started = true;
            cx.invoke_with(
                RUN_SCRIPT,
                json!({"interactive":true, "by_user":true, "name":cx.kind_title, "panel":self.panel, "file":self.file}),
            );
            cx.invoke(super::scripts::REPORT);
        }
        for w in self.windows.windows() {
            if w.panel.as_ref() == Some(&self.panel) {
                // (Behind a dialog, it is one of the others.)
                let root = shown(&w);
                let mut all = std::iter::once(root).chain(others(root));
                if let Some(panel) = all.find(|w| w["type"] == "panel") {
                    draw_window(ui, cx, &w, panel);
                }
            }
        }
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
    // As large as the script made it, as in AE.
    let size = pair(&root["size"]).filter(|s| s.x > 0. && s.y > 0.);
    if let Some(size) = size {
        frame = frame.default_size(size);
    }
    frame.show(ctx, |ui| draw_window(ui, cx, window, root));
    if !open && !is_away(window) {
        send(cx, window, json!({"close": true, "id": root["id"]}));
    }
}

fn window_id(window: &ScriptWindow, root: &Value) -> egui::Id {
    egui::Id::new(("scriptui", window.id, root["id"].as_u64()))
}

/// Draws `root`, one of the windows [`shown`] has. While the script is away it looks as before,
/// but does not answer: nobody hears the events.
fn draw_window(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, w: &ScriptWindow, root: &Value) {
    ui.scope(|ui| {
        if is_away(w) {
            ui.visuals_mut().disabled_alpha = 1.0;
            ui.disable();
        }
        draw(ui, cx, w, root);
    });
}

fn send(cx: &mut PanelContext<'_>, w: &ScriptWindow, event: Value) {
    cx.invoke_with(
        RUN_SCRIPT,
        json!({"window":w.id,"event": event,"name": w.tree["text"],"by_user":true}),
    );
    cx.invoke(super::scripts::REPORT);
}

/// ScriptUI's look in AE 26.2 on macOS, measured on Motion Tools 2.
mod look {
    use egui::Color32;
    /// A panel's 1 pt border.
    pub const PANEL_BORDER: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
    pub const PANEL_RADIUS: f32 = 4.;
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
        let pixels = decode_png(&bytes)?;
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
            let rich = |text: &str| match color(&node["foreground"]) {
                Some(c) => egui::RichText::new(text).color(c),
                None => egui::RichText::new(text),
            };
            let size = pair(&node["size"]);
            let fixed = size.filter(|s| s.x > 0. && s.y > 0.);
            let mut response = None;
            match node["type"].as_str().unwrap_or_default() {
                "tabbedpanel" => {
                    if let Some(tabs) = node["items"].as_array() {
                        ui.horizontal_wrapped(|ui| {
                            for (i, tab) in tabs.iter().enumerate() {
                                let selected = node["selection"] == i;
                                if ui
                                    .selectable_label(selected, tab.as_str().unwrap_or(""))
                                    .clicked()
                                    && !selected
                                {
                                    event(cx, "onChange", json!(i));
                                }
                            }
                        });
                    }
                    if let Some(child) = node["children"].get(0) {
                        draw(ui, cx, window, child);
                    }
                }
                "dialog" | "palette" | "window" | "panel" | "group" | "tab" => {
                    let stroke = if node["border"] == true {
                        egui::Stroke::new(1., look::PANEL_BORDER)
                    } else {
                        egui::Stroke::NONE
                    };
                    let fill = color(&node["background"]).unwrap_or(egui::Color32::TRANSPARENT);
                    let children = node["children"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    if node["flow"] == false {
                        // No layout reached this container: children sit at their
                        // bounds, from its top-left corner, clipped to it.
                        let titled = node["type"] == "panel" && !text.is_empty();
                        let framed = node["border"] == true;
                        let top = if titled { TITLE } else { 0. };
                        let inside = match framed {
                            true => egui::vec2(INSIDE, if titled { TITLE + 1. } else { INSIDE }),
                            false => egui::vec2(0., top),
                        };
                        let place = |c: &Value| {
                            let at = pair(&c["at"])?.to_pos2() + inside;
                            Some(egui::Rect::from_min_size(at, pair(&c["size"])?))
                        };
                        let extent = children
                            .iter()
                            .filter_map(place)
                            .fold(egui::Vec2::ZERO, |e, r| e.max(r.max.to_vec2()));
                        let (rect, _) =
                            ui.allocate_exact_size(size.unwrap_or(extent), egui::Sense::hover());
                        let mut frame = rect;
                        frame.min.y = (rect.top() + top).min(rect.bottom());
                        let title = if titled { rich(text) } else { rich("") };
                        panel_frame(ui, frame, title.into(), fill, stroke);
                        let clip = ui.clip_rect().intersect(rect);
                        for child in children {
                            let Some(r) = place(child) else { continue };
                            let mut child_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(r.translate(rect.min.to_vec2()))
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            child_ui.set_clip_rect(clip);
                            draw(&mut child_ui, cx, window, child);
                        }
                        return;
                    }
                    let m =
                        |i: usize| node["margins"][i].as_f64().unwrap_or(0.).clamp(0., 127.) as i8;
                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(look::PANEL_RADIUS)
                        .inner_margin(egui::Margin {
                            left: m(0),
                            top: m(1),
                            right: m(2),
                            bottom: m(3),
                        })
                        .show(ui, |ui| {
                            if node["type"] == "panel" && !text.is_empty() {
                                ui.label(rich(text));
                            }
                            let row = node["orientation"] == "row";
                            let align = &node["alignChildren"];
                            let align = align
                                .as_str()
                                .or_else(|| align[usize::from(row)].as_str())
                                .unwrap_or("left");
                            let cross = match align {
                                "center" => egui::Align::Center,
                                "right" | "bottom" => egui::Align::Max,
                                _ => egui::Align::Min,
                            };
                            let layout = if row {
                                egui::Layout::left_to_right(cross)
                            } else {
                                egui::Layout::top_down(cross)
                            };
                            let spacing = node["spacing"].as_f64().unwrap_or(6.).max(0.) as f32;
                            ui.spacing_mut().item_spacing = egui::Vec2::splat(spacing);
                            let width = if !row && align == "fill" {
                                ui.available_width().min(480.)
                            } else {
                                0.
                            };
                            ui.allocate_ui_with_layout(
                                egui::vec2(width, 0.),
                                layout.with_cross_justify(align == "fill"),
                                |ui| {
                                    for child in children {
                                        draw(ui, cx, window, child);
                                    }
                                },
                            );
                        });
                }
                "button" => {
                    let button = egui::Button::new(rich(text));
                    let r = match size {
                        Some(s) if s.x > 0. => ui.add_sized(s, button),
                        _ => ui.add(button),
                    };
                    if r.clicked() {
                        event(cx, "onClick", Value::Null);
                    }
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
                            let (rect, r) = ui.allocate_exact_size(s, egui::Sense::hover());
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
                            if r.clicked() {
                                event(cx, "onClick", Value::Null);
                            }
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
                            let r = match size {
                                Some(s) if s.x > 0. => ui.add_sized(s, button),
                                _ => ui.add(button),
                            };
                            if r.clicked() {
                                event(cx, "onClick", Value::Null);
                            }
                            r
                        }
                        (None, Some("image"), _) => ui.label(rich(text)),
                        (None, _, _) => {
                            let r = ui.button(rich(text));
                            if r.clicked() {
                                event(cx, "onClick", Value::Null);
                            }
                            r
                        }
                    };
                    ui.ctx().data_mut(|d| d.insert_temp(hover_key, r.hovered()));
                    response = Some(r);
                }
                "statictext" => {
                    // One line, unless the script asks for more: then as wide as it says, or 200
                    // (AE 26).
                    let label = egui::Label::new(rich(text));
                    response = Some(if node["multiline"] == true {
                        let size = size.unwrap_or_default();
                        let width = if size.x > 0. { size.x } else { 200. };
                        let lines = egui::Layout::top_down(egui::Align::Min);
                        ui.allocate_ui_with_layout(egui::vec2(width, size.y), lines, |ui| {
                            ui.set_max_width(width);
                            ui.set_min_height(size.y);
                            ui.add(label)
                        })
                        .inner
                    } else {
                        ui.add(label.extend())
                    });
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
                    .password(node["password"] == true)
                    .interactive(node["readonly"] != true);
                    if let Some(s) = fixed {
                        edit = edit.desired_width(s.x);
                    } else if let Some(chars) = node["characters"].as_f64() {
                        edit = edit.desired_width(chars as f32 * 7.);
                    }
                    let r = if let Some(size) = fixed {
                        ui.add_sized(size, edit)
                    } else {
                        ui.add(edit)
                    };
                    if r.changed() {
                        event(cx, "onChanging", json!(value));
                    }
                    if r.lost_focus() {
                        event(cx, "onChange", json!(value));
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
                    let choices = |ui: &mut egui::Ui| {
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
                        }
                    };
                    if node["type"] != "dropdownlist" {
                        egui::ScrollArea::vertical()
                            .max_height(fixed.map_or(160., |s| s.y))
                            .show(ui, choices);
                    } else {
                        let value = selected
                            .and_then(|i| items.get(i))
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt("choices")
                            .selected_text(value)
                            .show_ui(ui, choices);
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
            let Some(r) = response else {
                return;
            };
            // mouseover / mouseout to the script's listeners, as the pointer
            // comes and goes.
            if node["hover"] == true {
                let key = egui::Id::new(("scriptui over", window.id, id));
                let was = ui.ctx().data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
                let now = r.hovered();
                if now != was {
                    ui.ctx().data_mut(|d| d.insert_temp(key, now));
                    event(cx, if now { "mouseover" } else { "mouseout" }, Value::Null);
                }
            }
            if let Some(tip) = node["tip"].as_str().filter(|t| !t.is_empty()) {
                r.on_hover_text(tip);
            }
        });
    });
}

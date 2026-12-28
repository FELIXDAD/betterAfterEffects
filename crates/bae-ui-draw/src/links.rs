//! The Links panel: the pictures of a drawing, whether their files are there, and what can be done
//! about these.
// Covers in part: `ai:panel/Adobe LinkPalette Menu Item`, `ai:menu/Adobe LinkPalette Menu Item`: nothing is embedded, no placement options and options of its own, neither color space nor transparency are told, not compared with Illustrator in a window yet

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use bae_draw::{place, query};
use bae_model::{
    AssetFile, AssetResolver, PrimPath, PrimType, Stage, UNDO_GROUP, UndoGroup, Value,
};
use bae_ui::files::{OpenRequest, ProjectFile, SharedFilePicker};
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, Icon, Panel, PanelContext, PanelSpawn, TabInfo, icons, widgets};
use bae_ui_panels::dates;
use bae_ui_panels::table::{self, Is, Part, Side, Step, Value as Shown, Window};
use egui::{Color32, Rect, Sense, Ui, Vec2, WidgetType, pos2, vec2};
use parking_lot::Mutex;
use serde_json::json;

use crate::i18n::tr;
use crate::previews::Previews;
use crate::state::{self, SharedDraw};

pub const LINKS: &str = "ai.links";

const ROW: f32 = 28.0;
/// How often the files are looked for again while the panel is seen.
const AGAIN: Duration = Duration::from_secs(4);

/// What a file is like now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Missing,
    /// Written since the project read it.
    Modified,
    #[default]
    Good,
    /// Its pixels are in the project.
    Embedded,
}

#[derive(Clone, Debug, PartialEq)]
struct Link {
    path: PrimPath,
    asset: PrimPath,
    name: String,
    file: AssetFile,
    /// Pixels.
    size: [f64; 2],
    /// Percent, in the drawing.
    scale: [f64; 2],
    /// Degrees, against the clock.
    turned: f64,
}

/// Which of them are seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Which {
    #[default]
    All,
    Only(Status),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Name,
    Kind,
    Status,
    Size,
    Largest,
}

/// Of a file, as it is now.
#[derive(Clone, Debug, Default, PartialEq)]
struct About {
    status: Status,
    path: Option<PathBuf>,
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
}

/// By what the project says of it.
type Files = HashMap<String, About>;

struct Links {
    state: SharedDraw,
    /// Topmost first.
    all: Vec<Link>,
    /// The state of the project they are of.
    of: Option<(u64, Option<PrimPath>)>,
    chosen: Vec<PrimPath>,
    /// What was selected on the canvas when that was looked at last.
    seen: Vec<PrimPath>,
    which: Which,
    by: Option<By>,
    files: Arc<Mutex<Files>>,
    looked: Option<Instant>,
    /// To be put on the clipboard.
    copy: Option<String>,
}

/// The pictures in `art`, the topmost first.
fn links(stage: &Stage, art: &PrimPath, out: &mut Vec<Link>) {
    let Some(view) = stage.prim(art) else { return };
    if view.is_a(&PrimType::ART_IMAGE) {
        let source = view.value("source").and_then(Value::as_prim_ref);
        let asset = source.and_then(|s| stage.prim(s));
        let file = asset.as_ref().and_then(AssetFile::from_prim);
        if let (Some(asset), Some(file)) = (asset, file) {
            let number = |attr: &str| asset.value(attr).and_then(Value::as_f64).unwrap_or(0.0);
            let [a, b, c, d, ..] = place::in_drawing(stage, art).as_coeffs();
            let end = file.original.rsplit('/').next().unwrap_or_default();
            out.push(Link {
                path: art.clone(),
                asset: asset.path().clone(),
                name: end.to_owned(),
                file,
                size: [number("width"), number("height")],
                scale: [a.hypot(b) * 100.0, c.hypot(d) * 100.0],
                turned: -b.atan2(a).to_degrees(),
            });
        }
    }
    if view.is_a(&PrimType::ART_GROUP) || view.is_a(&PrimType::ART_LAYER) {
        for inside in query::artwork(stage, art) {
            links(stage, &inside, out);
        }
    }
}

/// The files of the pictures in `drawing`, each once.
pub fn files(stage: &Stage, drawing: &PrimPath) -> Vec<AssetFile> {
    let mut all = Vec::new();
    for layer in query::layers(stage, drawing) {
        links(stage, &layer, &mut all);
    }
    let mut out: Vec<AssetFile> = Vec::new();
    for link in all {
        if !out.iter().any(|file| file.original == link.file.original) {
            out.push(link.file);
        }
    }
    out
}

/// How the file is now, and where.
fn found(file: &AssetFile, resolver: &AssetResolver) -> About {
    let missing = About {
        status: Status::Missing,
        ..Default::default()
    };
    let found = resolver.resolve_recorded(file);
    let Some(path) = found.path().map(ToOwned::to_owned) else {
        return missing;
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return missing;
    };
    let now = AssetFile::from_metadata(&path, None, &meta);
    let same = now.size == file.size && (file.mtime_ms.is_none() || now.mtime_ms == file.mtime_ms);
    About {
        status: match (file.is_embedded(), same) {
            (true, _) => Status::Embedded,
            (_, true) => Status::Good,
            _ => Status::Modified,
        },
        created: meta.created().ok(),
        modified: meta.modified().ok(),
        path: Some(path),
    }
}

impl Links {
    fn look(&mut self, cx: &PanelContext<'_>, ctx: Option<&egui::Context>) {
        let mut state = self.state.lock();
        let drawing = state.drawing(cx.stage);
        let of = Some((cx.stage.revision(), drawing.clone()));
        let selection = state.selection(cx.stage);
        drop(state);
        let new = self.of != of;
        if new {
            self.all.clear();
            let layers = drawing.map_or(Vec::new(), |d| query::layers(cx.stage, &d));
            layers
                .iter()
                .for_each(|l| links(cx.stage, l, &mut self.all));
            self.of = of;
            let there = |p: &PrimPath| self.all.iter().any(|l| l.path == *p);
            self.chosen.retain(there);
        }
        // (What is selected on the canvas is chosen here, too.)
        if self.seen != selection {
            let mut inside = Vec::new();
            selection
                .iter()
                .for_each(|s| links(cx.stage, s, &mut inside));
            if !inside.is_empty() {
                self.chosen = inside.into_iter().map(|l| l.path).collect();
            }
            self.seen = selection;
        }
        let old = self.looked.is_none_or(|at| at.elapsed() > AGAIN);
        if let Some(ctx) = ctx.filter(|_| (new || old) && !self.all.is_empty()) {
            self.looked = Some(Instant::now());
            ctx.request_repaint_after(AGAIN);
            let project = cx.resources.get::<ProjectFile>().and_then(ProjectFile::get);
            let base = project.and_then(|p| Some(p.parent()?.to_owned()));
            let files: Vec<AssetFile> = self.all.iter().map(|l| l.file.clone()).collect();
            let (known, ctx) = (self.files.clone(), ctx.clone());
            // (A drive in the network takes its time.)
            let work = move || {
                let resolver = AssetResolver::new(base, Vec::new());
                let mut now = Files::new();
                for file in files {
                    let is = found(&file, &resolver);
                    now.insert(file.original, is);
                }
                let mut known = known.lock();
                if *known != now {
                    *known = now;
                    ctx.request_repaint();
                }
            };
            let thread = std::thread::Builder::new().name("bae-draw-links".into());
            if let Err(e) = thread.spawn(work) {
                tracing::warn!("links: {e}");
            }
        }
    }

    /// Those that are chosen and have files like this.
    fn chosen_with(&self, status: Status) -> impl Iterator<Item = &Link> {
        let all = self.all.iter().filter(|l| self.chosen.contains(&l.path));
        all.filter(move |l| self.status(l) == status)
    }

    fn about(&self, link: &Link) -> Option<About> {
        self.files.lock().get(&link.file.original).cloned()
    }

    fn status(&self, link: &Link) -> Status {
        self.about(link).map(|f| f.status).unwrap_or_default()
    }

    /// Where the file of the first that is chosen is.
    fn file(&self) -> Option<PathBuf> {
        self.about(self.first()?)?.path
    }

    fn first(&self) -> Option<&Link> {
        self.all.iter().find(|l| self.chosen.contains(&l.path))
    }

    /// Those that are seen, in the order they are.
    fn rows(&self) -> Vec<&Link> {
        let seen = |link: &&Link| match self.which {
            Which::All => true,
            Which::Only(status) => self.status(link) == status,
        };
        let mut rows: Vec<&Link> = self.all.iter().filter(seen).collect();
        let kind = |l: &Link| {
            let end = l.name.rsplit_once('.').map(|(_, end)| end.to_lowercase());
            end.unwrap_or_default()
        };
        match self.by {
            None => {}
            Some(By::Name) => rows.sort_by_key(|l| l.name.to_lowercase()),
            Some(By::Kind) => rows.sort_by_key(|l| (kind(l), l.name.to_lowercase())),
            Some(By::Status) => rows.sort_by_key(|l| self.status(l)),
            Some(By::Size) => rows.sort_by_key(|l| l.file.size),
            Some(By::Largest) => rows.sort_by_key(|l| std::cmp::Reverse(l.file.size)),
        }
        rows
    }

    fn list(&mut self, ui: &mut Ui, cx: &PanelContext<'_>) {
        let mut clicked = None;
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, 2.0, color::FIELD);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for link in self.rows() {
                    let wide = ui.available_width();
                    let (rect, response) = ui.allocate_exact_size(vec2(wide, ROW), Sense::click());
                    let on = self.chosen.contains(&link.path);
                    let response = response.labeled_toggle(WidgetType::Button, &link.name, on);
                    let status = self.status(link);
                    let response = match says(status) {
                        "" => response,
                        text => response.on_hover_text(tr(text)),
                    };
                    if response.clicked() {
                        clicked = Some(link.path.clone());
                    }
                    if ui.is_rect_visible(rect) {
                        row(ui, cx, link, rect, on, response.hovered(), status);
                    }
                }
            });
        let Some(path) = clicked else { return };
        let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        match self.chosen.iter().position(|c| *c == path) {
            Some(at) if more => _ = self.chosen.remove(at),
            None if more => self.chosen.push(path),
            _ => self.chosen = vec![path],
        }
    }
}

/// With one decimal where there is one.
fn short(v: f64) -> String {
    let v = (v * 10.0).round() / 10.0;
    // (No minus before a nought.)
    format!("{}", v + 0.0)
}

fn says(status: Status) -> &'static str {
    match status {
        Status::Missing => "The file is missing",
        Status::Modified => "The file was changed",
        Status::Embedded => "Embedded",
        Status::Good => "",
    }
}

fn row(
    ui: &Ui,
    cx: &PanelContext<'_>,
    link: &Link,
    rect: Rect,
    on: bool,
    hovered: bool,
    status: Status,
) {
    let p = ui.painter();
    let back = match (on, hovered) {
        (true, _) => color::ROW_SELECTED,
        (_, true) => color::HOVER,
        _ => Color32::TRANSPARENT,
    };
    p.rect_filled(rect, 0.0, back);
    let side = ROW - 6.0;
    let at = Rect::from_center_size(
        pos2(rect.left() + 4.0 + side / 2.0, rect.center().y),
        Vec2::splat(side),
    );
    p.rect_filled(at, 1.0, Color32::WHITE);
    let picture = cx.resources.get::<Previews>();
    if let Some(picture) = picture.and_then(|all| all.get(cx, &link.path)) {
        let size = picture.size_vec2();
        let size = size * (side / size.max_elem().max(1.0));
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let there = Rect::from_center_size(at.center(), size);
        p.image(picture.id(), there, whole, Color32::WHITE);
    }
    let icon = match status {
        Status::Missing | Status::Modified => Some(Icon::Alert),
        Status::Good => Some(Icon::Link),
        Status::Embedded => None,
    };
    let end = rect.right() - 20.0;
    if let Some(icon) = icon {
        let ink = match status {
            Status::Missing => Color32::from_rgb(224, 90, 90),
            Status::Modified => Color32::from_rgb(230, 180, 70),
            _ => color::ICON_DIM,
        };
        let there = Rect::from_center_size(pos2(end + 8.0, rect.center().y), Vec2::splat(13.0));
        icons::paint(p, there, icon, ink);
    }
    let from = pos2(at.right() + 8.0, rect.center().y);
    let ink = if on { color::TEXT_STRONG } else { color::TEXT };
    widgets::clipped_text(p, from, &link.name, theme::body(), ink, end - from.x - 4.0);
}

impl Side for Links {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let can = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        let on = |on: bool| Is::Now(Shown::On(on));
        let some = !self.chosen.is_empty();
        let note = |text: Option<String>| Is::Now(Shown::Text(text.unwrap_or_default()));
        let first = self.first();
        match control.id {
            "list" => can(true),
            "relink" | "go_to" => can(some),
            "edit" | "reveal" => can(self.file().is_some()),
            "update" => can(self.chosen_with(Status::Modified).next().is_some()),
            "show_all" => on(self.which == Which::All),
            "show_missing" => on(self.which == Which::Only(Status::Missing)),
            "show_modified" => on(self.which == Which::Only(Status::Modified)),
            "show_embedded" => on(self.which == Which::Only(Status::Embedded)),
            "sort_name" => on(self.by == Some(By::Name)),
            "sort_kind" => on(self.by == Some(By::Kind)),
            "sort_status" => on(self.by == Some(By::Status)),
            "smallest" => on(self.by == Some(By::Size)),
            "largest" => on(self.by == Some(By::Largest)),
            "copy_name" => can(some),
            "link_name" => note(first.map(|l| l.name.clone())),
            "link_format" => note(first.and_then(|l| {
                let (_, end) = l.name.rsplit_once('.')?;
                Some(tr("Format: {format}").replace("{format}", &end.to_uppercase()))
            })),
            "link_ppi" => note(first.map(|l| {
                let ppi = l.scale.map(|s| format!("{:.0}", 7200.0 / s.max(1e-6)));
                let ppi = match ppi[0] == ppi[1] {
                    true => ppi[0].clone(),
                    false => ppi.join(" × "),
                };
                format!("PPI: {ppi}")
            })),
            "link_size" => note(first.map(|l| {
                let [w, h] = l.size;
                tr("Dimensions: {size}").replace("{size}", &format!("{w:.0} × {h:.0}"))
            })),
            "link_scale" => note(first.map(|l| {
                let scale = l.scale.map(|v| format!("{}%", short(v))).join(", ");
                let text = tr("Scale: {scale}   Rotation: {turned}°");
                let text = text.replace("{scale}", &scale);
                text.replace("{turned}", &short(l.turned))
            })),
            "link_bytes" => note(first.map(|l| {
                let bytes = l.file.size;
                let text = tr("Size: {bytes} bytes ({kilo}k)");
                let text = text.replace("{bytes}", &bytes.to_string());
                text.replace("{kilo}", &format!("{:.1}", bytes as f64 / 1024.0))
            })),
            "link_created" | "link_modified" => note(first.and_then(|l| {
                let about = self.about(l)?;
                let (text, at) = match control.id {
                    "link_created" => ("Created: {date}", about.created),
                    _ => ("Modified: {date}", about.modified),
                };
                Some(tr(text).replace("{date}", &dates::minute(at?)))
            })),
            "link_path" => note(first.map(|l| {
                let file = self.file().map(|f| f.to_string_lossy().into_owned());
                let file = file.unwrap_or_else(|| l.file.original.clone());
                tr("Location: {file}").replace("{file}", &file)
            })),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        if control.id != "list" {
            return false;
        }
        let room = vec2(ui.available_width(), 160.0);
        let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        inside.set_clip_rect(rect.intersect(ui.clip_rect()));
        self.list(&mut inside, cx);
        if let Some(text) = self.copy.take() {
            ui.ctx().copy_text(text);
        }
        let drawing = self.of.as_ref().and_then(|(_, drawing)| drawing.clone());
        if let Some((previews, drawing)) = cx.resources.get::<Previews>().zip(drawing) {
            previews.make(ui, cx, &drawing, ROW);
        }
        true
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        let which = Which::Only;
        match control.id {
            "relink" => {
                let request = OpenRequest {
                    title: tr("Relink").to_owned(),
                    multiple: false,
                    ..crate::open::pictures()
                };
                let file = SharedFilePicker::open(cx.resources, &request)
                    .into_iter()
                    .next();
                if let Some(file) = file.filter(|_| !self.chosen.is_empty()) {
                    let params = json!({"objects": self.chosen, "file": file});
                    cx.invoke_with("art.relink", params);
                }
            }
            "go_to" => {
                let mut state = self.state.lock();
                state.select(self.chosen.clone());
                state.go_to = self.chosen.first().cloned();
            }
            "update" => {
                let mut assets: Vec<&PrimPath> = Vec::new();
                let group = UndoGroup::new();
                for link in self.chosen_with(Status::Modified) {
                    let file = self.about(link).and_then(|f| f.path);
                    if let Some(file) = file.filter(|_| !assets.contains(&&link.asset)) {
                        assets.push(&link.asset);
                        let mut params = json!({"objects": [link.path], "file": file});
                        params[UNDO_GROUP] = json!(group);
                        cx.invoke_with("art.relink", params);
                    }
                }
            }
            "edit" => _ = self.file().map(|f| bae_platform::open(&f)),
            "reveal" => _ = self.file().map(|f| bae_platform::reveal(&f)),
            "show_all" => self.which = Which::All,
            "show_missing" => self.which = which(Status::Missing),
            "show_modified" => self.which = which(Status::Modified),
            "show_embedded" => self.which = which(Status::Embedded),
            "sort_name" => self.by = Some(By::Name),
            "sort_kind" => self.by = Some(By::Kind),
            "sort_status" => self.by = Some(By::Status),
            "smallest" => self.by = Some(By::Size),
            "largest" => self.by = Some(By::Largest),
            "copy_name" => self.copy = self.first().map(|l| l.name.clone()),
            _ => {}
        }
    }
}

/// The panel.
pub struct LinksPanel {
    window: &'static Window,
    side: Links,
}

impl LinksPanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        Self::with(state::of(spawn.resources), window)
    }

    fn with(state: SharedDraw, window: &'static Window) -> Self {
        let side = Links {
            state,
            all: Vec::new(),
            of: None,
            chosen: Vec::new(),
            seen: Vec::new(),
            which: Which::All,
            by: None,
            files: Arc::default(),
            looked: None,
            copy: None,
        };
        LinksPanel { window, side }
    }
}

impl Panel for LinksPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx, Some(ui.ctx()));
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx, None);
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Relink", "重新链接"),
    ("The file is missing", "文件不见了"),
    ("The file was changed", "文件改过了"),
    ("Embedded", "已嵌入"),
    ("Format: {format}", "格式：{format}"),
    ("Dimensions: {size}", "尺寸：{size}"),
    (
        "Scale: {scale}   Rotation: {turned}°",
        "缩放：{scale}   旋转：{turned}°",
    ),
    (
        "Size: {bytes} bytes ({kilo}k)",
        "大小：{bytes} 字节 ({kilo}k)",
    ),
    ("Created: {date}", "创建日期：{date}"),
    ("Modified: {date}", "修改日期：{date}"),
    ("Location: {file}", "位置：{file}"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desk;
    use crate::windows::tables;

    fn picture(file: &std::path::Path, [wide, high]: [u32; 2]) {
        let file = std::fs::File::create(file).unwrap();
        let mut encoder = png::Encoder::new(file, wide, high);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        let all = vec![200; (wide * high * 3) as usize];
        writer.write_image_data(&all).unwrap();
        writer.finish().unwrap();
    }

    /// Which there are and what their files are like; one gets another file, one is read again.
    #[test]
    fn links_are_listed_looked_for_and_changed() {
        let folder = std::env::temp_dir().join(format!("bai-links-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [a, b, c] = ["a.png", "B.png", "c.png"].map(|name| folder.join(name));
        picture(&a, [20, 10]);
        picture(&b, [30, 30]);
        picture(&c, [8, 8]);
        let mut desk = Desk::new(Vec::new());
        let layer = query::layers(&desk.stage, &desk.drawing)[0].clone();
        let place = json!({"within": layer, "pictures": [
            {"file": b, "at": [0.0, 0.0]},
            {"file": a, "at": [50.0, 0.0], "size": [10.0, 5.0]},
        ]});
        desk.go(|cx| cx.invoke_with("art.place", place));
        let window = tables().get(LINKS).unwrap();
        let mut panel = LinksPanel::with(desk.state.clone(), window);
        let ctx = egui::Context::default();
        // (The files are looked for on another thread.)
        let look = |desk: &mut Desk, panel: &mut LinksPanel, wanted: &[Status]| {
            for _ in 0..200 {
                panel.side.looked = None;
                desk.go(|cx| panel.side.look(cx, Some(&ctx)));
                let is: Vec<_> = panel
                    .side
                    .all
                    .iter()
                    .map(|l| panel.side.status(l))
                    .collect();
                if is == wanted {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{wanted:?}");
        };
        look(&mut desk, &mut panel, &[Status::Good; 2]);
        let names = |panel: &LinksPanel| -> Vec<String> {
            let rows = panel.side.rows();
            rows.iter().map(|l| l.name.clone()).collect()
        };
        assert_eq!(names(&panel), ["B.png", "a.png"]);
        panel.side.by = Some(By::Name);
        assert_eq!(names(&panel), ["a.png", "B.png"]);
        assert_eq!(panel.side.all[1].scale, [50.0; 2]);
        // What is selected on the canvas is chosen.
        let second = panel.side.all[1].path.clone();
        desk.state.lock().select(vec![second.clone()]);
        look(&mut desk, &mut panel, &[Status::Good; 2]);
        assert_eq!(panel.side.chosen, [second]);
        // Written again it is another file; missing it is said, and found by that.
        picture(&a, [40, 10]);
        look(&mut desk, &mut panel, &[Status::Good, Status::Modified]);
        let part = |id: &str| {
            let mut found = None;
            window.each(&mut |p| found = found.or((p.id == id).then_some(p)));
            found.unwrap()
        };
        let press = |desk: &mut Desk, panel: &mut LinksPanel, id: &str| {
            let part = part(id);
            desk.go(|cx| panel.side.press(cx, part));
        };
        press(&mut desk, &mut panel, "update");
        look(&mut desk, &mut panel, &[Status::Good; 2]);
        assert_eq!(panel.side.all[1].size, [40.0, 10.0]);
        let says = |desk: &mut Desk, panel: &mut LinksPanel, id: &str| {
            let part = part(id);
            let mut is = Is::NotDone;
            desk.go(|cx| is = panel.side.is(cx, part));
            match is {
                Is::Now(Shown::Text(text)) => text,
                other => panic!("{id}: {other:?}"),
            }
        };
        let bytes = std::fs::metadata(&a).unwrap().len();
        let size = says(&mut desk, &mut panel, "link_bytes");
        assert!(size.contains(&bytes.to_string()), "{size}");
        let scale = says(&mut desk, &mut panel, "link_scale");
        assert!(
            scale.contains("50%, 50%") && scale.contains(" 0°"),
            "{scale}"
        );
        assert!(says(&mut desk, &mut panel, "link_modified").contains("20"));
        press(&mut desk, &mut panel, "copy_name");
        assert_eq!(panel.side.copy.take().as_deref(), Some("a.png"));
        press(&mut desk, &mut panel, "largest");
        assert_eq!(names(&panel), ["B.png", "a.png"]);
        press(&mut desk, &mut panel, "sort_name");
        std::fs::remove_file(&b).unwrap();
        look(&mut desk, &mut panel, &[Status::Missing, Status::Good]);
        panel.side.which = Which::Only(Status::Missing);
        assert_eq!(names(&panel), ["B.png"]);
        let first = panel.side.all[0].path.clone();
        let relink = json!({"objects": [first], "file": c});
        desk.go(|cx| cx.invoke_with("art.relink", relink));
        look(&mut desk, &mut panel, &[Status::Good; 2]);
        panel.side.which = Which::All;
        assert_eq!(names(&panel), ["a.png", "c.png"]);
        desk.undo();
        look(&mut desk, &mut panel, &[Status::Missing, Status::Good]);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

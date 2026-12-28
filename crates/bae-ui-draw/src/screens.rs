//! File ▸ Export for Screens: artboards in several sizes and formats at once. The files are written
//! as those of the other exports are ([`crate::export`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bae_draw::query;
use bae_interop_ai::export::{Pages, drawn};
use bae_model::PrimPath;
use bae_ui::a11y::Accessible as _;
use bae_ui::files::{ProjectFile, SharedFilePicker};
use bae_ui::theme::color;
use bae_ui::{Icon, Invocation, PanelContext, dialog, form, widgets};
use bae_ui_panels::table::{Part, Value as Shown, Values, Window};
use egui::{Align2, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use parking_lot::Mutex;
use serde_json::{Map, Value as Json, json};

use crate::canvas::sources::CanvasSources;
use crate::export::{self, Format, How, Job, Size};
use crate::i18n::tr;
use crate::state;

// Covers in part: `ai:menu/exportForScreens`: artboards and the whole drawing, no assets, no PNG 8 and WebP; what iOS and Android put there is not compared with Illustrator yet
/// What OK of the dialog runs.
pub const RUN: &str = "export.for_screens";
const WINDOW: &str = "ai.export_for_screens";
const BUTTONS: &[&str] = &["choose", "add_scale", "ios", "android"];

/// The formats, and the quality of a JPEG.
const FORMATS: &[(&str, Format, f64)] = &[
    ("PNG", Format::Png, 10.0),
    ("JPG 100", Format::Jpeg, 10.0),
    ("JPG 80", Format::Jpeg, 8.0),
    ("JPG 50", Format::Jpeg, 5.0),
    ("JPG 20", Format::Jpeg, 2.0),
    ("SVG", Format::Svg, 10.0),
    ("PDF", Format::Pdf, 10.0),
];

const SIZES: &[&str] = &["0.5x", "0.75x", "1x", "1.5x", "2x", "3x", "4x"];
const IOS: &[(&str, &str)] = &[("1x", ""), ("2x", "@2x"), ("3x", "@3x")];
const ANDROID: &[(&str, &str)] = &[
    ("0.75x", "-ldpi"),
    ("1x", "-mdpi"),
    ("1.5x", "-hdpi"),
    ("2x", "-xhdpi"),
    ("3x", "-xxhdpi"),
    ("4x", "-xxxhdpi"),
];

/// The width of a picture with the room around it, and what it is high with its name.
const CELL: [f32; 2] = [104.0, 124.0];
const PICTURE: f32 = 88.0;

/// A line of the list: everything is exported once for each.
#[derive(Clone, Debug, PartialEq)]
struct Scale {
    /// `2x`, `300w`, `300h` or `144ppi`.
    size: String,
    suffix: String,
    /// Which of [`FORMATS`].
    format: usize,
}

impl Scale {
    fn new(size: &str, suffix: &str) -> Self {
        Scale {
            size: size.to_owned(),
            suffix: suffix.to_owned(),
            format: 0,
        }
    }
}

/// What files of this size have after their name, until somebody says something else.
fn suffix_of(size: &str) -> String {
    match size {
        "1x" => String::new(),
        size => format!("@{size}"),
    }
}

fn size_of(text: &str) -> Option<Size> {
    let text = text.trim().to_ascii_lowercase();
    let from = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let value: f64 = from.trim().parse().ok()?;
    let size = match &text[from.len()..] {
        "" | "x" => Size::Times(value),
        "w" => Size::Wide(value),
        "h" => Size::High(value),
        "ppi" => Size::Times(value / 72.0),
        _ => return None,
    };
    (value.is_finite() && value > 0.0).then_some(size)
}

struct Board {
    path: PrimPath,
    name: String,
    picture: Option<TextureHandle>,
}

/// What the dialog shows beside the values of its controls.
#[derive(Clone, Default)]
pub struct Screens(Arc<Mutex<Setup>>);

#[derive(Default)]
struct Setup {
    boards: Vec<Board>,
    scales: Vec<Scale>,
    /// Their pictures are being made, for the dialog that was opened as this one.
    making: bool,
    opened: Arc<AtomicU64>,
}

/// What of the dialog is still to be made.
pub fn is_missing(window: &str, control: &str) -> bool {
    window == WINDOW && ["assets", "settings"].contains(&control)
}

/// Which artboards are chosen, from 0 on.
fn chosen(values: &Values, count: usize) -> Vec<usize> {
    let of = |id| values.get(id).and_then(Shown::text).unwrap_or_default();
    match of("select") {
        "document" => Vec::new(),
        "range" => export::range(of("range"), count),
        _ => (0..count).collect(),
    }
}

/// `1, 3-5` of these numbers from 0 on.
fn ranges(chosen: &[usize]) -> String {
    let mut out: Vec<[usize; 2]> = Vec::new();
    for i in chosen {
        match out.last_mut() {
            Some([_, to]) if *to + 1 == *i => *to = *i,
            _ => out.push([*i, *i]),
        }
    }
    let one = |[from, to]: [usize; 2]| match from == to {
        true => format!("{}", from + 1),
        false => format!("{}-{}", from + 1, to + 1),
    };
    out.into_iter().map(one).collect::<Vec<_>>().join(", ")
}

/// The dialog begins with the artboards there are now.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    let Some(screens) = cx
        .resources
        .get::<Screens>()
        .filter(|_| window.id == WINDOW)
    else {
        return;
    };
    let mut setup = screens.0.lock();
    let drawing = state::of(cx.resources).lock().drawing(cx.stage);
    let boards = drawing.map_or(Vec::new(), |d| query::artboards(cx.stage, &d));
    let board = |path: PrimPath| {
        let info = query::artboard_info(cx.stage, &path)?;
        Some(Board {
            name: info.name,
            path,
            picture: None,
        })
    };
    setup.boards = boards.into_iter().filter_map(board).collect();
    setup.opened.fetch_add(1, Ordering::Relaxed);
    setup.making = false;
    if setup.scales.is_empty() {
        setup.scales.push(Scale::new("1x", ""));
    }
    let count = setup.boards.len();
    values.insert(
        "range",
        Shown::Text(ranges(&(0..count).collect::<Vec<_>>())),
    );
    values.insert("select", Shown::Text("all".into()));
    let folder = values.get("folder").and_then(Shown::text);
    if folder.is_none_or(str::is_empty) {
        let project = cx.resources.get::<ProjectFile>().and_then(ProjectFile::get);
        let folder = project.and_then(|p| Some(p.parent()?.to_string_lossy().into_owned()));
        values.insert("folder", Shown::Text(folder.unwrap_or_default()));
    }
}

pub fn takes(button: &str) -> bool {
    BUTTONS.contains(&button)
}

pub fn press(cx: &PanelContext<'_>, button: &str, values: &mut Values) {
    let Some(screens) = cx.resources.get::<Screens>() else {
        return;
    };
    let mut setup = screens.0.lock();
    let all = |of: &[(&str, &str)]| of.iter().map(|(s, end)| Scale::new(s, end)).collect();
    match button {
        "choose" => {
            drop(setup);
            let picker = cx.resources.get::<SharedFilePicker>();
            let folder = picker.and_then(|p| p.0.pick_folder(tr("Export to")));
            if let Some(folder) = folder {
                let folder = folder.to_string_lossy().into_owned();
                values.insert("folder", Shown::Text(folder));
            }
        }
        "add_scale" => {
            // The next larger one there is not.
            let is_there = |size: &&&str| !setup.scales.iter().any(|s| s.size == **size);
            let from = SIZES.iter().position(|s| *s == "1x").unwrap_or(0);
            let next = SIZES[from..].iter().find(is_there).unwrap_or(&"1x");
            let format = setup.scales.last().map_or(0, |last| last.format);
            let new = Scale::new(next, &suffix_of(next));
            setup.scales.push(Scale { format, ..new });
        }
        "ios" => setup.scales = all(IOS),
        "android" => setup.scales = all(ANDROID),
        _ => {}
    }
}

/// Draws a part of the dialog. `false`: it is none of these.
pub fn own(ui: &mut Ui, cx: &PanelContext<'_>, part: &Part, values: &mut Values) -> bool {
    if !["artboards", "scales"].contains(&part.id) {
        return false;
    }
    let Some(screens) = cx.resources.get::<Screens>().cloned() else {
        return false;
    };
    match part.id {
        "scales" => scales(ui, &mut screens.0.lock().scales),
        _ => {
            pictures(ui, cx, &screens);
            boards(ui, &screens.0.lock().boards, values);
        }
    }
    true
}

fn scales(ui: &mut Ui, all: &mut Vec<Scale>) {
    let wide = ui.available_width();
    let [size, format] = [58.0, 84.0];
    let suffix = (wide - size - format - 22.0 - 24.0 - 5.0 * 4.0).max(50.0);
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.horizontal(|ui| {
        for (name, wide) in [
            ("Scale", size + 26.0),
            ("Suffix", suffix),
            ("Format", format),
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(wide, 16.0), Sense::hover());
            let at = rect.left_center();
            let font = bae_ui::theme::small();
            ui.painter()
                .text(at, Align2::LEFT_CENTER, tr(name), font, color::TEXT_DIM);
        }
    });
    let mut gone = None;
    let several = all.len() > 1;
    egui::ScrollArea::vertical()
        .max_height(120.0)
        .show(ui, |ui| {
            for (i, scale) in all.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        let was = suffix_of(&scale.size);
                        let own = scale.suffix == was;
                        let typed = ui.add(dialog::text_edit(&mut scale.size, size));
                        if typed.changed() && own {
                            scale.suffix = suffix_of(&scale.size);
                        }
                        if size_of(&scale.size).is_none() {
                            let red = egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 90, 90));
                            let rect = typed.rect;
                            ui.painter()
                                .rect_stroke(rect, 3.0, red, egui::StrokeKind::Inside);
                        }
                        let names: Vec<Option<&str>> = SIZES.iter().map(|s| Some(*s)).collect();
                        let at = SIZES.iter().position(|s| *s == scale.size);
                        let id = ui.id().with("sizes");
                        let name = tr("Scale");
                        if let Some(i) = widgets::list_dropdown(ui, id, "", at, &names, 22.0, name)
                        {
                            scale.size = SIZES[i].to_owned();
                            if own {
                                scale.suffix = suffix_of(SIZES[i]);
                            }
                        }
                        ui.add(dialog::text_edit(&mut scale.suffix, suffix));
                        let names: Vec<Option<&str>> = FORMATS.iter().map(|f| Some(f.0)).collect();
                        let (id, now) = (ui.id().with("format"), FORMATS[scale.format].0);
                        let at = Some(scale.format);
                        let name = tr("Format");
                        let picked = widgets::list_dropdown(ui, id, now, at, &names, format, name);
                        scale.format = picked.unwrap_or(scale.format);
                        ui.add_enabled_ui(several, |ui| {
                            if form::icon_button(ui, Icon::Close, 20.0, tr("Remove")).clicked() {
                                gone = Some(i);
                            }
                        });
                    });
                });
            }
        });
    if let Some(i) = gone {
        all.remove(i);
    }
}

/// The artboards with their pictures: a click takes one or leaves it out.
fn boards(ui: &mut Ui, all: &[Board], values: &mut Values) {
    let mut chosen = chosen(values, all.len());
    let across = (ui.available_width() / CELL[0]).floor().max(1.0) as usize;
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for (row, line) in all.chunks(across).enumerate() {
                ui.horizontal(|ui| {
                    for (k, board) in line.iter().enumerate() {
                        let i = row * across + k;
                        let on = chosen.contains(&i);
                        let (rect, response) = ui.allocate_exact_size(CELL.into(), Sense::click());
                        let kind = egui::WidgetType::Checkbox;
                        let response = response.labeled_toggle(kind, &board.name, on);
                        if response.clicked() {
                            clicked = Some(i);
                        }
                        if ui.is_rect_visible(rect) {
                            cell(ui, rect, board, on, response.hovered());
                        }
                    }
                });
            }
        });
    let Some(i) = clicked else { return };
    match chosen.iter().position(|c| *c == i) {
        Some(at) => _ = chosen.remove(at),
        None => {
            chosen.push(i);
            chosen.sort_unstable();
        }
    }
    let every = chosen.len() == all.len();
    values.insert("range", Shown::Text(ranges(&chosen)));
    let select = if every { "all" } else { "range" };
    values.insert("select", Shown::Text(select.into()));
}

fn cell(ui: &Ui, rect: Rect, board: &Board, on: bool, hovered: bool) {
    let p = ui.painter();
    let at = pos2(rect.center().x, rect.top() + 6.0 + PICTURE / 2.0);
    let frame = Rect::from_center_size(at, egui::Vec2::splat(PICTURE + 4.0));
    let edge = match (on, hovered) {
        (true, _) => color::ACCENT,
        (_, true) => color::TEXT_DIM,
        _ => color::FIELD_BORDER,
    };
    p.rect_filled(frame, 3.0, color::ROW);
    if let Some(picture) = &board.picture {
        let size = picture.size_vec2();
        let size = size * (PICTURE / size.max_elem().max(1.0));
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let there = Rect::from_center_size(at, size);
        p.image(picture.id(), there, all, egui::Color32::WHITE);
    }
    let stroke = egui::Stroke::new(if on { 2.0 } else { 1.0 }, edge);
    p.rect_stroke(frame, 3.0, stroke, egui::StrokeKind::Inside);
    if on {
        let corner = frame.left_bottom() + vec2(5.0, -19.0);
        let check = Rect::from_min_size(corner, vec2(14.0, 14.0));
        p.rect_filled(check, 2.0, color::ACCENT);
        widgets::paint_check(p, check, egui::Color32::WHITE);
    }
    let at = pos2(rect.left() + 6.0, frame.bottom() + 12.0);
    let font = bae_ui::theme::small();
    widgets::clipped_text(p, at, &board.name, font, color::TEXT, rect.width() - 12.0);
}

/// Has the pictures made, on another thread and once.
fn pictures(ui: &Ui, cx: &PanelContext<'_>, screens: &Screens) {
    let mut setup = screens.0.lock();
    if setup.making || setup.boards.is_empty() {
        return;
    }
    let Some(drawing) = state::of(cx.resources).lock().drawing(cx.stage) else {
        return;
    };
    setup.making = true;
    let paths: Vec<PrimPath> = setup.boards.iter().map(|b| b.path.clone()).collect();
    let (opened, screens) = (setup.opened.clone(), screens.clone());
    drop(setup);
    let stage = cx.stage.reading_copy();
    let project = cx.resources.get::<ProjectFile>().cloned();
    let sources = CanvasSources::new(project.unwrap_or_default());
    let ctx = ui.ctx().clone();
    let most = f64::from(PICTURE * ctx.pixels_per_point());
    let this = opened.load(Ordering::Relaxed);
    let work = move || {
        for (i, path) in paths.into_iter().enumerate() {
            if opened.load(Ordering::Relaxed) != this {
                return;
            }
            let pages = drawn(&stage, &drawing, &sources, &Pages::Artboards(vec![path]));
            let Some(page) = pages.first() else { continue };
            let scale = most / page.size[0].max(page.size[1]).max(1.0);
            let size = page.size.map(|v| (v * scale).round().max(1.0) as u32);
            let pixels = page.pixels(scale, size, Some([255; 3]));
            let image = ColorImage::from_rgba_unmultiplied(size.map(|v| v as usize), &pixels);
            let picture = ctx.load_texture("artboard", image, TextureOptions::LINEAR);
            let mut setup = screens.0.lock();
            if opened.load(Ordering::Relaxed) != this {
                return;
            }
            if let Some(board) = setup.boards.get_mut(i) {
                board.picture = Some(picture);
            }
            drop(setup);
            ctx.request_repaint();
        }
    };
    let spawned = std::thread::Builder::new()
        .name("bae-draw-artboards".into())
        .spawn(work);
    if let Err(e) = spawned {
        tracing::warn!("pictures of artboards: {e}");
    }
}

/// What OK does. `None`: it is another dialog, or there is nothing to export.
pub fn runs(cx: &PanelContext<'_>, window: &str, values: &Map<String, Json>) -> Option<Invocation> {
    let screens = cx.resources.get::<Screens>().filter(|_| window == WINDOW)?;
    let setup = screens.0.lock();
    let text = |id: &str| values.get(id).and_then(Json::as_str).unwrap_or_default();
    let boards = match text("select") {
        "document" => Json::Null,
        select => {
            let count = setup.boards.len();
            let all = match select {
                "range" => export::range(text("range"), count),
                _ => (0..count).collect(),
            };
            json!(
                all.iter()
                    .map(|i| &setup.boards[*i].path)
                    .collect::<Vec<_>>()
            )
        }
    };
    let right = setup.scales.iter().all(|s| size_of(&s.size).is_some());
    let nothing = boards.as_array().is_some_and(Vec::is_empty);
    if !right || nothing || text("folder").trim().is_empty() {
        return None;
    }
    let scale = |s: &Scale| json!({"size": s.size, "suffix": s.suffix, "format": s.format});
    let mut params = Json::Object(values.clone());
    params["boards"] = boards;
    params["scales"] = setup.scales.iter().map(scale).collect();
    Some(Invocation::with_params(RUN, params))
}

/// `name` as a file can be called.
pub fn clean(name: &str) -> String {
    let no = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let name: String = name.chars().map(|c| if no(c) { '-' } else { c }).collect();
    let name = name.trim().trim_end_matches('.');
    if name.is_empty() { "-" } else { name }.to_owned()
}

/// `names`, each only once, whatever of the letters is large.
fn once(names: Vec<String>) -> Vec<String> {
    let mut known = std::collections::HashSet::new();
    let one = |name: String| {
        let more = (2..).map(|n| format!("{name}-{n}"));
        let mut all = std::iter::once(name.clone()).chain(more);
        let new = all.find(|n| known.insert(n.to_lowercase()));
        new.unwrap_or(name)
    };
    names.into_iter().map(one).collect()
}

/// The jobs of the dialog, one for each line of its list, and whether the folder is to be shown.
pub fn jobs(cx: &PanelContext<'_>, params: &Json) -> Option<(Vec<Job>, bool)> {
    let text = |id: &str| params.get(id).and_then(Json::as_str).unwrap_or_default();
    let on = |id: &str| params.get(id).and_then(Json::as_bool) == Some(true);
    let drawing = state::of(cx.resources).lock().drawing(cx.stage)?;
    let project = cx.resources.get::<ProjectFile>().cloned();
    let project = project.unwrap_or_default();
    let boards = params.get("boards").and_then(Json::as_array).map(|all| {
        let paths = all.iter().filter_map(|p| PrimPath::new(p.as_str()?).ok());
        paths.collect::<Vec<_>>()
    });
    let names = match &boards {
        Some(boards) => {
            let info = |b: &PrimPath| query::artboard_info(cx.stage, b).map(|i| clean(&i.name));
            once(boards.iter().filter_map(info).collect())
        }
        None => {
            let info = query::drawing_info(cx.stage, &drawing)?;
            vec![clean(&info.name)]
        }
    };
    let pages = match boards {
        Some(boards) if on("bleed") => Pages::WithBleed(boards),
        Some(boards) => Pages::Artboards(boards),
        None => Pages::Objects(Vec::new()),
    };
    let folder = Path::new(text("folder").trim());
    let job = |scale: &Json| {
        let of = |id: &str| scale.get(id).and_then(Json::as_str).unwrap_or_default();
        let format = scale.get("format").and_then(Json::as_u64)?;
        let (_, format, quality) = *FORMATS.get(format as usize)?;
        let size = of("size").trim();
        let folder = match on("sub_folders") {
            true => folder.join(clean(match format {
                Format::Svg => "SVG",
                Format::Pdf => "PDF",
                _ => size,
            })),
            false => folder.to_owned(),
        };
        let file = |name: &String| -> PathBuf {
            let name = clean(&format!("{}{name}{}", text("prefix"), of("suffix")));
            folder.join(format!("{name}.{}", format.end()))
        };
        Some(Job {
            stage: cx.stage.reading_copy(),
            drawing: drawing.clone(),
            sources: CanvasSources::new(project.clone()),
            pages: pages.clone(),
            how: How {
                format,
                size: size_of(size)?,
                ground: (format == Format::Jpeg).then_some([255; 3]),
                quality,
            },
            files: names.iter().map(file).collect(),
            // (A PDF for each artboard.)
            apart: true,
        })
    };
    let jobs = params.get("scales")?.as_array()?.iter().map(job);
    Some((jobs.collect::<Option<Vec<_>>>()?, on("open_after")))
}

pub const ZH: &[(&str, &str)] = &[
    ("Export to", "导出至"),
    ("Scale", "缩放"),
    ("Suffix", "后缀"),
    ("Format", "格式"),
    ("Remove", "移除"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use crate::windows::tables;

    #[test]
    fn sizes_names_and_ranges() {
        assert_eq!(size_of("2x"), Some(Size::Times(2.0)));
        assert_eq!(size_of(" 1.5 X "), Some(Size::Times(1.5)));
        assert_eq!(size_of("3"), Some(Size::Times(3.0)));
        assert_eq!(size_of("300w"), Some(Size::Wide(300.0)));
        assert_eq!(size_of("20h"), Some(Size::High(20.0)));
        assert_eq!(size_of("144ppi"), Some(Size::Times(2.0)));
        for wrong in ["", "x", "0x", "-2x", "2 y", "infx"] {
            assert_eq!(size_of(wrong), None, "{wrong}");
        }
        assert_eq!(ranges(&[0, 1, 2, 4, 6, 7]), "1-3, 5, 7-8");
        assert_eq!(
            export::range(&ranges(&[0, 1, 2, 4, 6, 7]), 9),
            [0, 1, 2, 4, 6, 7]
        );
        assert_eq!(ranges(&[]), "");
        assert_eq!(clean("a/b: \"c\"."), "a-b- -c-");
        assert_eq!(clean(" "), "-");
        let names = ["A", "a", "B", "A"].map(str::to_owned).to_vec();
        assert_eq!(once(names), ["A", "a-2", "B", "A-3"]);
    }

    /// Two artboards, the second alone, twice as large and as a JPEG that is 30 high.
    #[test]
    fn a_file_for_each_line_and_artboard() {
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 10.0, 10.0], &[])]);
        let first = query::artboards(&desk.stage, &desk.drawing)[0].clone();
        let one = json!({"artboard": first, "size": [40.0, 20.0], "name": "One"});
        desk.go(|cx| cx.invoke_with("artboard.update", one));
        let two = json!({"drawing": desk.drawing, "name": "Two/2", "origin": [50.0, 0.0],
            "size": [30.0, 20.0]});
        desk.go(|cx| cx.invoke_with("artboard.create", two));
        let window = tables().get(WINDOW).unwrap();
        let folder = std::env::temp_dir().join(format!("bai-screens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        desk.resources.insert(Screens::default());
        let mut values = Values::new();
        let jobs = desk.go(|cx| {
            opens(cx, window, &mut values);
            assert_eq!(values.get("range"), Some(&Shown::Text("1-2".into())));
            // (No folder yet.)
            let json = |values: &Values| -> Map<String, Json> {
                let all = values.iter().map(|(k, v)| ((*k).to_owned(), v.json()));
                all.collect()
            };
            assert!(runs(cx, WINDOW, &json(&values)).is_none());
            let path = folder.to_string_lossy().into_owned();
            values.insert("folder", Shown::Text(path));
            values.insert("select", Shown::Text("range".into()));
            values.insert("range", Shown::Text("2".into()));
            values.insert("prefix", Shown::Text("web ".into()));
            values.insert("sub_folders", Shown::On(true));
            press(cx, "add_scale", &mut values);
            press(cx, "add_scale", &mut values);
            {
                let screens = cx.resources.get::<Screens>().unwrap();
                let mut setup = screens.0.lock();
                assert_eq!(setup.scales[2], Scale::new("2x", "@2x"));
                setup.scales.remove(0);
                setup.scales[0] = Scale {
                    format: 1,
                    ..Scale::new("30h", "")
                };
            }
            let does = runs(cx, WINDOW, &json(&values)).unwrap();
            assert_eq!(does.id, RUN);
            super::jobs(cx, &does.params).unwrap().0
        });
        assert_eq!(jobs.len(), 2);
        let written = export::write(&jobs).unwrap();
        let at = |parts: [&str; 2]| folder.join(parts[0]).join(parts[1]);
        assert_eq!(
            written,
            [at(["30h", "web Two-2.jpg"]), at(["2x", "web Two-2@2x.png"])]
        );
        let size = |file: &Path| image::image_dimensions(file);
        assert_eq!(size(&written[0]).unwrap(), (45, 30));
        let png = std::fs::read(&written[1]).unwrap();
        // (Its header says so: 60 by 40.)
        assert_eq!(png[16..24], [0, 0, 0, 60, 0, 0, 0, 40]);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

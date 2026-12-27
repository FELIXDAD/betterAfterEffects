//! File ▸ Export: the artboards, all artwork or what is selected as PNG, JPEG, SVG or PDF. First the
//! file is chosen, then how it is to be. Files are written on another thread, from a copy of the
//! project; none that is there already and was not chosen is written over without asking.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_app::Resources;
use bae_draw::query;
use bae_interop_ai::export::{DrawnPage, Pages, document, drawn};
use bae_model::{PrimPath, Stage};
use bae_ui::dialog::{Alert, AlertButton, AlertKind, DialogHost, alert};
use bae_ui::files::{ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{Actions, Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use bae_vector::VectorScene;
use bae_vector::kurbo::Affine;
use bae_vector::render::draw_cpu;
use egui::Id;
use parking_lot::Mutex;
use serde_json::{Map, Value as Json, json};

use crate::canvas::sources::CanvasSources;
use crate::i18n::tr;
use crate::save::{failed, name, say};
use crate::state;

// Covers in part: `ai:menu/export`: PNG, JPEG, SVG and PDF, no other format, texts as outlines, artboards are asked for after the file
// Covers in part: `ai:menu/exportSelection`: one file, not an asset of the window for screens
/// The lines of the menu.
pub const EXPORT_AS: &str = "draw.export_as";
pub const EXPORT_SELECTION: &str = "draw.export_selection";
/// What OK of the dialogs runs.
pub const RUN: &str = "draw.export_file";
pub const ACTIONS: &[&str] = &[EXPORT_AS, EXPORT_SELECTION, RUN];

/// More pixels than this are not made: 1 GB of them.
const MOST: f64 = 268_435_456.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    Png,
    Jpeg,
    Svg,
    Pdf,
}

impl Format {
    fn of(file: &Path) -> Option<Self> {
        let end = file.extension()?.to_str()?.to_ascii_lowercase();
        Some(match end.as_str() {
            "png" => Format::Png,
            "jpg" | "jpeg" => Format::Jpeg,
            "svg" => Format::Svg,
            "pdf" => Format::Pdf,
            _ => return None,
        })
    }

    /// The dialog that asks how.
    fn asks(self) -> &'static str {
        match self {
            Format::Png => "ai.export_png",
            Format::Jpeg => "ai.export_jpeg",
            Format::Svg | Format::Pdf => "ai.export_pages",
        }
    }
}

/// The file that was chosen, and what is asked about it.
#[derive(Clone, Default)]
pub struct Exporting(Arc<Mutex<Doing>>);

#[derive(Default)]
struct Doing {
    file: Option<PathBuf>,
    /// The dialog begins with what is selected.
    selection: bool,
    /// Files that are there already.
    asks: Option<(Job, Vec<PathBuf>)>,
    busy: bool,
}

struct Job {
    stage: Stage,
    drawing: PrimPath,
    sources: CanvasSources,
    pages: Pages,
    how: How,
    files: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct How {
    format: Format,
    ppi: f64,
    /// What is under it; `None`: nothing.
    ground: Option<[u8; 3]>,
    /// 0 to 10.
    quality: f64,
}

/// `false`: it is none of [`ACTIONS`].
pub fn act(id: &str, params: &Json, cx: &mut PanelContext<'_>) -> bool {
    match id {
        EXPORT_AS => ask(cx, false),
        EXPORT_SELECTION => ask(cx, true),
        RUN => run(cx, params),
        _ => return false,
    }
    true
}

/// Asks which file, and then how.
fn ask(cx: &mut PanelContext<'_>, selection: bool) {
    let resources = cx.resources;
    let Some(exporting) = resources.get::<Exporting>().cloned() else {
        return;
    };
    let shared = state::of(resources);
    let (drawing, selected) = {
        let mut state = shared.lock();
        let drawing = state.drawing(cx.stage);
        (drawing, !state.selection(cx.stage).is_empty())
    };
    let Some(drawing) = drawing.filter(|_| selected || !selection) else {
        return;
    };
    let own = query::drawing_info(cx.stage, &drawing).map(|d| d.name);
    let project = resources.get::<ProjectFile>().cloned().unwrap_or_default();
    let kind = |name: &str, ends: &[&str]| {
        let ends = ends.iter().map(|end| (*end).to_owned());
        (name.to_owned(), ends.collect::<Vec<_>>())
    };
    let request = SaveRequest {
        title: tr("Export").to_owned(),
        filters: vec![
            kind("PNG", &["png"]),
            kind("JPEG", &["jpg", "jpeg"]),
            kind("SVG", &["svg"]),
            kind("PDF", &["pdf"]),
        ],
        directory: project.get().and_then(|p| Some(p.parent()?.to_owned())),
        file_name: format!("{}.png", own.unwrap_or_default()),
    };
    let Some(file) = SharedFilePicker::save(resources, &request) else {
        return;
    };
    let Some(format) = Format::of(&file) else {
        if let Some(actions) = resources.get::<Actions>() {
            let text = tr("{file}: choose PNG, JPEG, SVG or PDF.").replace("{file}", &name(&file));
            say(actions, &text);
        }
        return;
    };
    let mut doing = exporting.0.lock();
    (doing.file, doing.selection) = (Some(file), selection);
    drop(doing);
    cx.invoke(format.asks());
}

/// What the dialogs begin with.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if !window.id.starts_with("ai.export_") {
        return;
    }
    let selection = cx.resources.get::<Exporting>();
    if selection.is_some_and(|e| e.0.lock().selection) {
        values.insert("boards", Shown::Text("selection".into()));
    }
}

/// What OK does. `None`: it is another dialog.
pub fn runs(window: &str, values: &Map<String, Json>) -> Option<Invocation> {
    let known = [Format::Png, Format::Jpeg, Format::Svg];
    let is = known.iter().any(|format| format.asks() == window);
    is.then(|| Invocation::with_params(RUN, Json::Object(values.clone())))
}

/// `1, 3-5` of `count`, each once and in this order; from 0 on.
fn range(text: &str, count: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for part in text.split([',', '，', ' ', ';']).filter(|p| !p.is_empty()) {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let number = |text: &str, or: usize| match text.trim() {
            "" => Some(or),
            text => text.parse::<usize>().ok(),
        };
        if let (Some(from), Some(to)) = (number(from, 1), number(to, count)) {
            for i in from.max(1)..=to.min(count) {
                if !out.contains(&(i - 1)) {
                    out.push(i - 1);
                }
            }
        }
    }
    out
}

/// A file for each of `count` pages; a document of pages is one.
fn files(file: &Path, format: Format, count: usize, boards: bool) -> Vec<PathBuf> {
    if !boards || count < 2 || format == Format::Pdf {
        return vec![file.to_owned()];
    }
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let end = file.extension().unwrap_or_default().to_string_lossy();
    let one = |i| file.with_file_name(format!("{stem}-{i:02}.{end}"));
    (1..=count).map(one).collect()
}

fn run(cx: &mut PanelContext<'_>, params: &Json) {
    let resources = cx.resources;
    let found = resources.get::<Exporting>().cloned();
    let Some((exporting, actions)) = found.zip(resources.get::<Actions>().cloned()) else {
        return;
    };
    let Some(file) = exporting.0.lock().file.take() else {
        return;
    };
    let Some(format) = Format::of(&file) else {
        return;
    };
    let shared = state::of(resources);
    let mut state = shared.lock();
    let Some(drawing) = state.drawing(cx.stage) else {
        return;
    };
    let number = |id: &str, or: f64| params.get(id).and_then(Json::as_f64).unwrap_or(or);
    let text = |id: &str| params.get(id).and_then(Json::as_str).unwrap_or_default();
    let boards = query::artboards(cx.stage, &drawing);
    let pages = match text("boards") {
        "all" => Pages::Artboards(boards),
        "range" => {
            let all = range(text("range"), boards.len()).into_iter();
            Pages::Artboards(all.map(|i| boards[i].clone()).collect())
        }
        "selection" => Pages::Objects(state.selection(cx.stage)),
        _ => Pages::Objects(Vec::new()),
    };
    let nothing = match &pages {
        Pages::Artboards(boards) => boards.is_empty(),
        Pages::Objects(objects) => objects.is_empty() && text("boards") == "selection",
    };
    if nothing {
        return say(&actions, tr("There is nothing to export."));
    }
    let count = match &pages {
        Pages::Artboards(boards) => boards.len(),
        Pages::Objects(_) => 1,
    };
    let job = Job {
        stage: cx.stage.reading_copy(),
        sources: CanvasSources::new(resources.get::<ProjectFile>().cloned().unwrap_or_default()),
        how: How {
            format,
            ppi: match text("resolution") {
                "other" => number("ppi", 72.0),
                known => known.parse().unwrap_or(72.0),
            },
            ground: match (format, text("background")) {
                (Format::Jpeg, _) | (_, "white") => Some([255; 3]),
                (_, "black") => Some([0; 3]),
                _ => None,
            },
            quality: number("quality", 7.0),
        },
        files: files(&file, format, count, matches!(pages, Pages::Artboards(_))),
        drawing,
        pages,
    };
    // (That one the system's window asked about.)
    let there = job.files.iter().filter(|f| **f != file && f.exists());
    let there: Vec<PathBuf> = there.cloned().collect();
    let mut doing = exporting.0.lock();
    if doing.busy {
        return say(&actions, tr("The last export is still being written."));
    }
    match there.is_empty() {
        true => {
            doing.busy = true;
            drop(doing);
            spawn(exporting, actions, job);
        }
        false => doing.asks = Some((job, there)),
    }
}

fn spawn(exporting: Exporting, actions: Actions, job: Job) {
    let done = exporting.clone();
    let spawned = std::thread::Builder::new()
        .name("bae-draw-export".into())
        .spawn(move || {
            job.write(&actions);
            done.0.lock().busy = false;
            bae_gpu::warm_up::request_redraw();
        });
    if let Err(e) = spawned {
        tracing::warn!("export: {e}");
        exporting.0.lock().busy = false;
    }
}

impl Job {
    fn write(&self, actions: &Actions) {
        let first = &self.files[0];
        let made = match self.make() {
            Ok(made) if made.is_empty() => {
                return say(actions, tr("There is nothing to export."));
            }
            Ok(made) => made,
            Err(why) => return failed(actions, first, &why),
        };
        for (file, data) in self.files.iter().zip(&made) {
            if let Err(e) = bae_platform::settings::write_atomic(file, data) {
                return failed(actions, file, &e.to_string());
            }
        }
        let text = match made.len() {
            1 => tr("{file} was saved.").replace("{file}", &name(first)),
            n => tr("{n} files were saved, the first is {file}.")
                .replace("{n}", &n.to_string())
                .replace("{file}", &name(first)),
        };
        say(actions, &text);
    }

    /// What is in the files.
    fn make(&self) -> Result<Vec<Vec<u8>>, String> {
        let of = (&self.stage, &self.drawing, &self.sources, &self.pages);
        let (stage, drawing, sources, pages) = of;
        match self.how.format {
            Format::Pdf => {
                let doc = document(stage, drawing, sources, pages);
                let some = !doc.artboards.is_empty();
                Ok(some
                    .then(|| bae_interop_ai::write_plain_pdf(&doc))
                    .into_iter()
                    .collect())
            }
            Format::Svg => {
                let doc = document(stage, drawing, sources, pages);
                let one = |board: &bae_interop_ai::Artboard| {
                    let mut one = doc.clone();
                    one.artboards = vec![board.clone()];
                    bae_interop_ai::write_svg(&one).into_bytes()
                };
                Ok(doc.artboards.iter().map(one).collect())
            }
            Format::Png | Format::Jpeg => {
                let all = drawn(stage, drawing, sources, pages);
                all.iter().map(|page| picture(page, self.how)).collect()
            }
        }
    }
}

/// `scene` drawn on `size` pixels by `to`, without a graphics card: straight alpha, or over
/// `ground`.
fn raster(scene: &VectorScene, to: Affine, size: [u32; 2], ground: Option<[u8; 3]>) -> Vec<u8> {
    let [wide, high] = size;
    let row = wide as usize * 4;
    let mut out = vec![0; row * high as usize];
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    // (Each part goes through all of the scene.)
    let rows = (high as usize).div_ceil(threads.min(8)).max(64);
    std::thread::scope(|all| {
        for (i, part) in out.chunks_mut(rows * row).enumerate() {
            all.spawn(move || {
                let tall = part.len() / row;
                let to = Affine::translate((0.0, -((i * rows) as f64))) * to;
                let (w, h) = (wide as u16, tall as u16);
                let mut ctx = vello_cpu::RenderContext::new(w, h);
                draw_cpu(&mut ctx, scene, to);
                ctx.flush();
                let mut pixels = vello_cpu::Pixmap::new(w, h);
                ctx.render(&mut pixels, &mut vello_cpu::Resources::new());
                part.copy_from_slice(pixels.data_as_u8_slice());
                for pixel in part.as_chunks_mut::<4>().0 {
                    *pixel = settled(*pixel, ground);
                }
            });
        }
    });
    out
}

/// A premultiplied pixel as files have them.
fn settled([r, g, b, a]: [u8; 4], ground: Option<[u8; 3]>) -> [u8; 4] {
    let color = [r, g, b].map(u32::from);
    let part = u32::from(a);
    match ground {
        Some(ground) => {
            let under = |i: usize| color[i] + (u32::from(ground[i]) * (255 - part) + 127) / 255;
            let [r, g, b] = [0, 1, 2].map(|i| under(i).min(255) as u8);
            [r, g, b, 255]
        }
        None if part == 0 => [0; 4],
        None => {
            let [r, g, b] = color.map(|c| ((c * 255 + part / 2) / part).min(255) as u8);
            [r, g, b, a]
        }
    }
}

fn picture(page: &DrawnPage, how: How) -> Result<Vec<u8>, String> {
    let scale = how.ppi / 72.0;
    // (A pixel that is begun is there; a rounding does not begin one.)
    let size = page.size.map(|v| (v * scale - 1e-6).ceil().max(1.0));
    let sides = size.iter().all(|v| *v <= f64::from(u16::MAX));
    if !sides || size[0] * size[1] > MOST {
        return Err(tr("it would be too large; choose a lower resolution").to_owned());
    }
    let size = size.map(|v| v as u32);
    let pixels = raster(&page.scene, Affine::scale(scale), size, how.ground);
    match how.format {
        Format::Jpeg => jpeg(&pixels, size, how),
        _ => png(&pixels, size, how.ppi).map_err(|e| e.to_string()),
    }
}

fn png(pixels: &[u8], [wide, high]: [u32; 2], ppi: f64) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, wide, high);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let to_meter = (ppi / 0.0254).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: to_meter,
        yppu: to_meter,
        unit: png::Unit::Meter,
    }));
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    writer.finish()?;
    Ok(out)
}

fn jpeg(pixels: &[u8], [wide, high]: [u32; 2], how: How) -> Result<Vec<u8>, String> {
    use image::codecs::jpeg::{JpegEncoder, PixelDensity};
    let mut out = Vec::new();
    let quality = (how.quality * 10.0).clamp(1.0, 100.0) as u8;
    let mut encoder = JpegEncoder::new_with_quality(&mut out, quality);
    encoder.set_pixel_density(PixelDensity::dpi(how.ppi.round() as u16));
    let plain = pixels.as_chunks::<4>().0.iter();
    let plain: Vec<u8> = plain.flat_map(|[r, g, b, _]| [*r, *g, *b]).collect();
    encoder
        .encode(&plain, wide, high, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

impl DialogHost for Exporting {
    fn is_open(&self, _: &Resources) -> bool {
        self.0.lock().asks.is_some()
    }

    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        let mut doing = self.0.lock();
        let Some((_, there)) = &doing.asks else {
            return;
        };
        let text = tr("{n} of these files are there already, {file} among them. Replace them?")
            .replace("{n}", &there.len().to_string())
            .replace("{file}", &name(&there[0]));
        let buttons = vec![
            AlertButton::new(tr("Cancel")).default().cancel(),
            AlertButton::new(tr("Replace")),
        ];
        let mut asked = Alert::new(AlertKind::Warning, &text, buttons);
        asked.title = "BAI".into();
        let Some(chosen) = alert(ctx, Id::new("export over"), &asked) else {
            return;
        };
        let taken = doing.asks.take();
        if let (1, Some((job, _)), Some(actions)) = (chosen, taken, cx.resources.get::<Actions>()) {
            doing.busy = true;
            drop(doing);
            spawn(self.clone(), actions.clone(), job);
        }
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Export", "导出"),
    ("Replace", "替换"),
    (
        "{file}: choose PNG, JPEG, SVG or PDF.",
        "{file}：请选 PNG、JPEG、SVG 或 PDF。",
    ),
    ("There is nothing to export.", "没有可以导出的内容。"),
    (
        "The last export is still being written.",
        "上一次导出还没写完。",
    ),
    (
        "{n} files were saved, the first is {file}.",
        "存好了 {n} 个文件，第一个是 {file}。",
    ),
    (
        "it would be too large; choose a lower resolution",
        "尺寸太大，请降低分辨率",
    ),
    (
        "{n} of these files are there already, {file} among them. Replace them?",
        "有 {n} 个同名文件已经在那里，比如 {file}。要替换吗？",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use bae_model::Value as V;

    fn filled(area: [f64; 4], color: [f64; 4]) -> bae_draw::NewArt {
        let kind = V::Enum("color".into());
        rectangle(
            area,
            &[("fill:kind", kind), ("fill:color", V::Color(color))],
        )
    }

    fn job(desk: &Desk, pages: Pages, how: How) -> Job {
        Job {
            stage: desk.stage.reading_copy(),
            drawing: desk.drawing.clone(),
            sources: CanvasSources::default(),
            pages,
            how,
            files: Vec::new(),
        }
    }

    fn how(format: Format, ppi: f64, ground: Option<[u8; 3]>) -> How {
        How {
            format,
            ppi,
            ground,
            quality: 10.0,
        }
    }

    fn read(data: &[u8]) -> ([u32; 2], Vec<[u8; 4]>, Option<png::PixelDimensions>) {
        let mut reader = png::Decoder::new(std::io::Cursor::new(data))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        let info = reader.info();
        let pixels = pixels.as_chunks::<4>().0.to_vec();
        ([info.width, info.height], pixels, info.pixel_dims)
    }

    /// Red at the left, half of green over nothing at the right, on an artboard of 40 by 20.
    fn desk() -> Desk {
        let mut desk = Desk::new(vec![
            filled([0.0, 0.0, 10.0, 20.0], [1.0, 0.0, 0.0, 1.0]),
            filled([30.0, 0.0, 30.0, 20.0], [0.0, 1.0, 0.0, 0.5]),
        ]);
        let board = query::artboards(&desk.stage, &desk.drawing)[0].clone();
        let size = json!({"artboard": board, "size": [40.0, 20.0]});
        desk.go(|cx| cx.invoke_with("artboard.update", size));
        desk
    }

    #[test]
    fn pictures_have_the_size_and_the_colors_of_the_page() {
        let desk = desk();
        let boards = query::artboards(&desk.stage, &desk.drawing);
        let all = Pages::Artboards(boards);
        let made = job(&desk, all.clone(), how(Format::Png, 144.0, None)).make();
        let made = made.unwrap();
        assert_eq!(made.len(), 1);
        let ([w, h], pixels, dims) = read(&made[0]);
        assert_eq!([w, h], [80, 40]);
        assert_eq!(dims.unwrap().xppu, 5669);
        let at = |x: usize, y: usize| pixels[y * 80 + x];
        assert_eq!(at(5, 5), [255, 0, 0, 255]);
        assert_eq!(at(40, 39), [0; 4]);
        let [r, g, b, a] = at(70, 39);
        assert!([r, b] == [0, 0] && g == 255 && a.abs_diff(128) < 2, "{a}");
        // Over white; and without artboards all of it is there.
        let whole = Pages::Objects(Vec::new());
        let made = job(&desk, whole.clone(), how(Format::Png, 72.0, Some([255; 3]))).make();
        let (size, pixels, _) = read(&made.unwrap()[0]);
        assert_eq!(size, [60, 20]);
        assert_eq!(pixels[20], [255; 4]);
        assert!(pixels[59][0].abs_diff(128) < 2 && pixels[59][1] == 255);
        // One object alone.
        let one = Pages::Objects(vec![desk.objects[0].clone()]);
        let made = job(&desk, one.clone(), how(Format::Png, 72.0, None)).make();
        assert_eq!(read(&made.unwrap()[0]).0, [10, 20]);
        let made = job(&desk, one, how(Format::Jpeg, 72.0, Some([255; 3]))).make();
        let made = &made.unwrap()[0];
        let picture = image::load_from_memory_with_format(made, image::ImageFormat::Jpeg);
        let picture = picture.unwrap().to_rgb8();
        assert_eq!(picture.dimensions(), (10, 20));
        assert!(picture.get_pixel(5, 5)[0] > 245);
        // What is far too large is not made.
        let large = job(&desk, whole, how(Format::Png, 200_000.0, None)).make();
        assert!(large.is_err());
        let _ = all;
    }

    #[test]
    fn pages_go_into_one_pdf_and_an_svg_each() {
        let mut desk = desk();
        let second = json!({"drawing": desk.drawing, "origin": [50.0, 0.0], "size": [30.0, 20.0]});
        desk.go(|cx| cx.invoke_with("artboard.create", second));
        let boards = query::artboards(&desk.stage, &desk.drawing);
        let all = Pages::Artboards(boards);
        let made = job(&desk, all.clone(), how(Format::Pdf, 72.0, None)).make();
        let made = made.unwrap();
        assert_eq!(made.len(), 1);
        let text = String::from_utf8_lossy(&made[0]);
        assert_eq!(text.matches("/Type /Page ").count(), 2);
        let made = job(&desk, all, how(Format::Svg, 72.0, None))
            .make()
            .unwrap();
        assert_eq!(made.len(), 2);
        let svg = String::from_utf8(made[1].clone()).unwrap();
        assert!(svg.contains("viewBox=\"0 0 30 20\""), "{svg}");
        // An empty drawing has no page that fits.
        let empty = Desk::new(Vec::new());
        let whole = Pages::Objects(Vec::new());
        let made = job(&empty, whole, how(Format::Svg, 72.0, None)).make();
        assert!(made.unwrap().is_empty());
    }

    #[test]
    fn ranges_and_names() {
        assert_eq!(range("1, 3-5", 4), [0, 2, 3]);
        assert_eq!(range("2，1 2", 4), [1, 0]);
        assert_eq!(range("-2", 4), [0, 1]);
        assert_eq!(range("3-", 4), [2, 3]);
        assert_eq!(range("0 9 x", 4), Vec::<usize>::new());
        let all = |format, count, boards| -> Vec<String> {
            let all = files(Path::new("/there/A b.png"), format, count, boards);
            all.iter().map(|f| name(f)).collect()
        };
        assert_eq!(all(Format::Png, 2, true), ["A b-01.png", "A b-02.png"]);
        assert_eq!(all(Format::Png, 1, true), ["A b.png"]);
        assert_eq!(all(Format::Pdf, 3, true), ["A b.png"]);
        assert_eq!(Format::of(Path::new("x.JPG")), Some(Format::Jpeg));
        assert_eq!(Format::of(Path::new("x.gif")), None);
    }

    /// Three quarters of a color over nothing, and over white.
    #[test]
    fn pixels_are_as_files_have_them() {
        assert_eq!(settled([64, 0, 128, 128], None), [128, 0, 255, 128]);
        let white = settled([64, 0, 128, 128], Some([255; 3]));
        assert_eq!(white, [191, 127, 255, 255]);
        assert_eq!(settled([0; 4], None), [0; 4]);
    }
}

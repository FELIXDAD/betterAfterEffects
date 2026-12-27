//! Pictures of the windows of a table, for people to look at: a test of the craft makes them, no
//! graphics card and no screen needed.

use std::path::{Path, PathBuf};

use bae_app::Resources;
use bae_gpu::transfer::ImageData;
use bae_model::{AuthorId, Stage};
use bae_ui::dialog::DialogHost;
use bae_ui::i18n::{Lang, lang, set_lang};
use bae_ui::testing::{Camera, ctx_with_fonts};
use bae_ui::theme::color;
use bae_ui::{PanelContext, PanelId, PanelRequests};
use egui::{Color32, ColorImage, Pos2, Rect, Vec2, vec2};

use super::{Place, Side, TableDialogs, Tables, Window};

/// How many pixels a point has.
const SCALE: f32 = 1.5;
/// Around each window on a sheet, in pixels.
const GAP: usize = 12;
/// How wide a sheet is, and how high at most, in pixels.
const SHEET: [usize; 2] = [3000, 3000];

/// The folder of `BAE_PICTURES`: without it nobody wants pictures.
pub fn wanted() -> Option<PathBuf> {
    std::env::var_os("BAE_PICTURES").map(PathBuf::from)
}

/// Each window of `tables` whose id is in `ids` (all, where that is empty), in each language, as
/// it is before anything is selected: many on a sheet, `zh-1.png` and so on in `folder`.
/// `sides` has the dialogs, and whom the panels and bars ask. The files it made.
pub fn sheets(
    tables: &'static Tables,
    sides: &(dyn Fn() -> (TableDialogs, Box<dyn Side>) + Sync),
    ids: &[&str],
    folder: &Path,
) -> Result<Vec<PathBuf>, String> {
    let was = lang();
    let mut made = Vec::new();
    for (name, language) in [("zh", Lang::Zh), ("en", Lang::En)] {
        set_lang(language);
        let all = tables.all().iter().filter(|w| w.place != Place::Menus);
        let all: Vec<&Window> = all
            .filter(|w| ids.is_empty() || ids.contains(&w.id))
            .collect();
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let pictures: Vec<ColorImage> = std::thread::scope(|scope| {
            let parts = all.chunks(all.len().div_ceil(threads).max(1));
            let running: Vec<_> = parts
                .map(|part| {
                    scope.spawn(|| {
                        let (dialogs, mut side) = sides();
                        let one = |w: &&'static Window| picture(w, &dialogs, &mut *side);
                        part.iter().map(one).collect::<Vec<_>>()
                    })
                })
                .collect();
            let made = running.into_iter().map(|t| t.join().expect("a picture"));
            made.flatten().collect()
        });
        for (n, sheet) in packed(&pictures).into_iter().enumerate() {
            let file = folder.join(format!("{name}-{}.png", n + 1));
            write(&file, &sheet).map_err(|e| format!("{}: {e}", file.display()))?;
            made.push(file);
        }
    }
    set_lang(was);
    Ok(made)
}

/// One window, no larger than it is.
fn picture(window: &'static Window, dialogs: &TableDialogs, side: &mut dyn Side) -> ColorImage {
    let ctx = ctx_with_fonts();
    let stage = Stage::new();
    let author = AuthorId::new("user:test").expect("an author");
    let resources = Resources::new();
    let id = PanelId::new("picture");
    // (Room for the largest.)
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1400.0));
    let mut camera = Camera::default();
    if window.place == Place::Dialog {
        dialogs.open(window.id);
    }
    // What is in it says how large it is: that is known a pass later.
    for pass in 0..4 {
        let mut raw = egui::RawInput {
            screen_rect: Some(screen),
            // (What fades in is there by then.)
            time: Some(f64::from(pass)),
            ..Default::default()
        };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(SCALE);
        let mut requests = PanelRequests::default();
        let output = ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(&id, "", &stage, &author, &resources, &mut requests);
            if window.place == Place::Dialog {
                return dialogs.ui(ui.ctx(), &mut cx);
            }
            let wide = match (window.wide, window.place) {
                (0.0, Place::Bar) => 1300.0,
                (0.0, _) => 280.0,
                (wide, _) => wide,
            };
            let frame = egui::Frame::new().fill(color::PANEL).inner_margin(8);
            frame.show(ui, |ui| {
                ui.set_width(wide);
                ui.set_max_height(900.0);
                ui.label(window.title.get());
                super::show(ui, &mut cx, window, side);
            });
        });
        if pass == 3 {
            return cropped(&camera.take(&ctx, output));
        }
        camera.skip(output);
    }
    unreachable!("the last pass returns")
}

/// Without the empty room around it.
fn cropped(picture: &ColorImage) -> ColorImage {
    let [wide, high] = picture.size;
    let drawn = |i: usize| picture.pixels[i].a() > 40;
    // (A panel is as high as the room it is given.)
    let more = |i: usize| drawn(i) && picture.pixels[i] != color::PANEL;
    let last = (0..high).rfind(|y| (0..wide).any(|x| more(y * wide + x)));
    let last = last.map_or(high, |y| y + GAP);
    let rows: Vec<usize> = (0..high.min(last))
        .filter(|y| (0..wide).any(|x| drawn(y * wide + x)))
        .collect();
    let columns: Vec<usize> = (0..wide)
        .filter(|x| (0..high).any(|y| drawn(y * wide + x)))
        .collect();
    let (Some(top), Some(left)) = (rows.first(), columns.first()) else {
        return ColorImage::filled([1, 1], Color32::TRANSPARENT);
    };
    let size = [columns.len(), rows.len()];
    let mut out = ColorImage::filled(size, Color32::TRANSPARENT);
    for y in 0..size[1] {
        let from = (top + y) * wide + left;
        out.pixels[y * size[0]..][..size[0]].copy_from_slice(&picture.pixels[from..][..size[0]]);
    }
    out
}

/// Side by side and under each other, the high ones first.
fn packed(pictures: &[ColorImage]) -> Vec<ColorImage> {
    let mut order: Vec<&ColorImage> = pictures.iter().collect();
    order.sort_by_key(|p| std::cmp::Reverse(p.size[1]));
    let mut sheets: Vec<(ColorImage, usize)> = Vec::new();
    // Where the next goes, and how high its row is.
    let (mut at, mut row) = ([GAP, GAP], 0);
    for picture in order {
        let [wide, high] = picture.size;
        if at[0] + wide + GAP > SHEET[0] {
            at = [GAP, at[1] + row + GAP];
            row = 0;
        }
        if sheets.is_empty() || at[1] + high + GAP > SHEET[1] {
            let empty = ColorImage::filled(SHEET, Color32::from_gray(90));
            sheets.push((empty, 0));
            (at, row) = ([GAP, GAP], 0);
        }
        let (sheet, used) = sheets.last_mut().expect("there is one");
        let room = SHEET[0].saturating_sub(at[0]).min(wide);
        for y in 0..high.min(SHEET[1] - at[1]) {
            for x in 0..room {
                let under = &mut sheet.pixels[(at[1] + y) * SHEET[0] + at[0] + x];
                *under = under.blend(picture.pixels[y * wide + x]);
            }
        }
        row = row.max(high);
        *used = (*used).max(at[1] + high + GAP).min(SHEET[1]);
        at[0] += wide + GAP;
    }
    let cut = |(mut sheet, used): (ColorImage, usize)| {
        sheet.pixels.truncate(used * SHEET[0]);
        sheet.size[1] = used;
        sheet.source_size = Vec2::new(SHEET[0] as f32, used as f32);
        sheet
    };
    sheets.into_iter().map(cut).collect()
}

/// As a PNG.
pub fn write(file: &Path, picture: &ColorImage) -> Result<(), bae_render::RenderError> {
    let [width, height] = picture.size.map(|v| v as u32);
    let image = ImageData {
        width,
        height,
        format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
        bytes_per_row: 4 * width,
        data: picture.pixels.iter().flat_map(|p| p.to_array()).collect(),
    };
    bae_render::png_out::write_rgba8(file, &image)
}

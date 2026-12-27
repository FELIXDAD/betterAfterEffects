//! The installed fonts, and the menu of their families with samples.
//!
//! They are scanned once in the background ([`read`]), so no panel waits for the scan. The list
//! is indexed on the same font system; a page of samples is drawn there when the menu first
//! shows it, at the row's pixel size (sharp on Retina), and only its texture is kept.
use bae_text::{FontFace, FontMatch, FontSystem};
use egui::{Color32, ColorImage, Context, Id, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock, TryLockError, mpsc};
use std::time::{Duration, Instant};

use bae_ui::tr;

/// The installed fonts, once they are scanned ([`read`]).
static FONTS: OnceLock<Mutex<FontSystem>> = OnceLock::new();

/// Scans the installed fonts and has the menu index them, once: on a thread of
/// its own, at startup, before a panel first needs them.
pub fn read() {
    static INDEXED: Once = Once::new();
    let fonts = FONTS.get_or_init(|| {
        let mut fonts = FontSystem::new();
        bae_text::layout_text(&mut fonts, &bae_text::layout::vertical_warmup_document());
        Mutex::new(fonts)
    });
    INDEXED.call_once(|| {
        // Its own thread: it goes on drawing sample pages on request.
        let spawned = std::thread::Builder::new()
            .name("bae-font-menu".into())
            .spawn(move || {
                bae_gpu::warm_up::lower_priority();
                // The menu says which fonts are missing: it has them all. (Before the fonts
                // are locked for the index: texts are measured with them.)
                bae_text::read_font_names();
                index(fonts);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the font menu index");
        }
    });
}

/// The installed fonts; `None`: they are still being scanned, or somebody has
/// them for longer than `wait`.
pub fn soon(wait: Duration) -> Option<MutexGuard<'static, FontSystem>> {
    let fonts = FONTS.get()?;
    let deadline = Instant::now() + wait;
    loop {
        match fonts.try_lock() {
            Ok(fonts) => return Some(fonts),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_micros(200));
            }
            Err(_) => return None,
        }
    }
}

/// Runs `f` with the installed fonts; `None`: they are still being scanned, or
/// used right now.
pub fn with_fonts<T>(f: impl FnOnce(&mut FontSystem) -> T) -> Option<T> {
    let mut fonts = FONTS.get()?.try_lock().ok()?;
    Some(f(&mut fonts))
}

/// The installed fonts changed (the app hears it from the OS): they are
/// scanned again in the background, then text is laid out and drawn again
/// (a missing font that is now installed draws) and the font menu lists the
/// families anew.
pub fn installed_fonts_changed() {
    bae_text::reload_system_fonts(|| {
        bae_gpu::warm_up::request_redraw();
        // This thread goes on drawing the menu's sample pages.
        if let Some(fonts) = FONTS.get() {
            index(fonts);
        }
    });
}

/// The font index, once it has the faces of all fonts, those of opened
/// projects too: a package brings its own, and they are indexed when it opens.
pub fn whole_catalog() -> Option<Arc<Catalog>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// The project fonts an index was made for last.
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    if !bae_text::fonts_are_known() {
        return None;
    }
    let catalog = catalog().filter(|c| c.indexed())?;
    if catalog.has_project_fonts() {
        return Some(catalog);
    }
    let count = bae_text::project_font_count();
    if ASKED.swap(count, Ordering::Relaxed) != count
        && let Some(fonts) = FONTS.get()
    {
        // It goes on drawing the menu's sample pages.
        let spawned = std::thread::Builder::new()
            .name("bae-font-menu".into())
            .spawn(move || {
                bae_gpu::warm_up::lower_priority();
                index(fonts);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not index the project's fonts");
        }
    }
    None
}

/// A sample's width over its height.
const ASPECT: f32 = 72.0 / 42.0;
const COLUMNS: usize = 8;
const ROWS: usize = 8;
const PER_PAGE: usize = COLUMNS * ROWS;
/// Sample heights in pixels (a page stays within 2048 pixels wide).
const MIN_PX: u32 = 8;
const MAX_PX: u32 = 140;

pub struct Family {
    /// The English family name (what lookups and the font use).
    pub name: String,
    faces: OnceLock<Vec<FontFace>>,
    regular: OnceLock<String>,
    /// The Chinese family name, if the font has one (read with the faces).
    chinese: OnceLock<Option<String>>,
}

impl Family {
    pub fn faces(&self) -> &[FontFace] {
        self.faces.get().map(Vec::as_slice).unwrap_or_default()
    }

    pub fn default_face(&self) -> &str {
        self.regular
            .get()
            .map_or(self.name.as_str(), String::as_str)
    }

    /// The name the font menu and field show: the Chinese name in the
    /// Chinese UI unless `english` (Show Font Names in English, AE), else the
    /// English one.
    pub fn shown(&self, english: bool) -> &str {
        let chinese = self.chinese.get().and_then(Option::as_deref);
        shown_name(&self.name, chinese, english, bae_ui::i18n::lang())
    }
}

fn shown_name<'a>(
    name: &'a str,
    chinese: Option<&'a str>,
    english: bool,
    lang: bae_ui::i18n::Lang,
) -> &'a str {
    match chinese {
        Some(chinese) if !english && lang == bae_ui::i18n::Lang::Zh => chinese,
        _ => name,
    }
}

pub struct Catalog {
    pub families: Vec<Family>,
    by_family: HashMap<String, usize>,
    by_face: OnceLock<HashMap<String, (usize, usize)>>,
    /// Pages to draw: (page, pixel height).
    requests: Mutex<mpsc::Sender<(usize, u32)>>,
    asked: Mutex<HashSet<(usize, u32)>>,
    /// Drawn pages waiting for their upload, with their pixel height.
    drawn: Mutex<HashMap<usize, (u32, ColorImage)>>,
    /// Which index this is (the fonts were scanned again since the first):
    /// sample pages of an older one are not shown.
    generation: usize,
    /// How many fonts of opened projects are in it
    /// ([`bae_text::project_font_count`]).
    project_fonts: usize,
}

/// The installed font families and those of opened projects, indexed after
/// each font scan ([`index`]).
static CATALOG: std::sync::RwLock<Option<Arc<Catalog>>> = std::sync::RwLock::new(None);

/// The current font index, once the fonts are scanned.
pub fn catalog() -> Option<Arc<Catalog>> {
    CATALOG.read().unwrap().clone()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap()
}

impl Catalog {
    fn new(
        names: Vec<String>,
        requests: mpsc::Sender<(usize, u32)>,
        generation: usize,
        project_fonts: usize,
    ) -> Self {
        let families: Vec<_> = names
            .into_iter()
            .map(|name| Family {
                name,
                faces: OnceLock::new(),
                regular: OnceLock::new(),
                chinese: OnceLock::new(),
            })
            .collect();
        let by_family = families
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.to_lowercase(), i))
            .collect();
        Self {
            families,
            by_family,
            by_face: OnceLock::new(),
            requests: Mutex::new(requests),
            asked: Mutex::default(),
            drawn: Mutex::default(),
            generation,
            project_fonts,
        }
    }

    /// Whether the fonts of the projects opened by now are in it.
    pub fn has_project_fonts(&self) -> bool {
        self.project_fonts == bae_text::project_font_count()
    }

    pub fn indexed(&self) -> bool {
        self.by_face.get().is_some()
    }

    pub fn lookup(&self, name: &str) -> Option<(usize, Option<&FontFace>)> {
        let key = name.to_lowercase();
        if let Some(&i) = self.by_family.get(&key) {
            let f = &self.families[i];
            return Some((
                i,
                f.faces()
                    .iter()
                    .find(|face| face.postscript_name == f.default_face()),
            ));
        }
        if let Some(&(i, j)) = self.by_face.get()?.get(&key) {
            return Some((i, self.families[i].faces().get(j)));
        }
        // A variable font with its axes set by hand: in no list.
        name.split_once('_')?;
        self.families.iter().enumerate().find_map(|(i, family)| {
            let by_hand = |f: &&FontFace| {
                (f.instance.as_ref()).is_some_and(|i| i.set_by_hand(name).is_some())
            };
            Some((i, Some(family.faces().iter().find(by_hand)?)))
        })
    }

    /// The font system is locked per family: text hit tests never wait long.
    fn load_faces(&self, fonts: &Mutex<FontSystem>) {
        let mut by_face = HashMap::new();
        for (i, family) in self.families.iter().enumerate() {
            let (faces, regular, chinese) = {
                let mut fonts = lock(fonts);
                let regular = match fonts.resolve(&family.name) {
                    FontMatch::Found(face) => Some(face.postscript_name),
                    FontMatch::Missing => None,
                };
                let chinese = fonts
                    .chinese_family_name(&family.name)
                    .filter(|c| *c != family.name);
                (fonts.faces(&family.name), regular, chinese)
            };
            let _ = family.chinese.set(chinese);
            if let Some(regular) = regular {
                let _ = family.regular.set(regular);
            }
            for (j, face) in faces.iter().enumerate() {
                by_face
                    .entry(face.postscript_name.to_lowercase())
                    .or_insert((i, j));
            }
            let _ = family.faces.set(faces);
        }
        let _ = self.by_face.set(by_face);
    }

    fn draw(&self, fonts: &Mutex<FontSystem>, page: usize, px: u32) {
        let (w, h) = (((px as f32) * ASPECT).round() as usize, px as usize);
        let size = [COLUMNS * w, ROWS * h];
        let mut sheet = ColorImage::filled(size, Color32::TRANSPARENT);
        let families = self.families.iter().skip(page * PER_PAGE).take(PER_PAGE);
        for (i, family) in families.enumerate() {
            let sample = bae_text::render::font_menu_sample(
                &mut lock(fonts),
                &family.name,
                w as u16,
                h as u16,
            );
            let (x, y) = (i % COLUMNS * w, i / COLUMNS * h);
            for (row, alpha) in sample.chunks_exact(w).enumerate() {
                let start = (y + row) * size[0] + x;
                for (pixel, &a) in sheet.pixels[start..start + w].iter_mut().zip(alpha) {
                    *pixel = Color32::from_white_alpha(a);
                }
            }
        }
        lock(&self.drawn).insert(page, (px, sheet));
        bae_gpu::warm_up::request_redraw();
    }

    fn request(&self, page: usize, px: u32) {
        if lock(&self.asked).insert((page, px)) {
            let _ = lock(&self.requests).send((page, px));
        }
    }
}

/// Indexes the families on `fonts` (after each font scan, and when a project
/// brought more, on a thread of its own), then draws the sample pages the menu
/// asks for until a newer index replaces this one.
pub fn index(fonts: &Mutex<FontSystem>) {
    static INDEXES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let (requests, pages) = mpsc::channel();
    let project_fonts = bae_text::project_font_count();
    let names = lock(fonts).families();
    let generation = INDEXES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let new = Catalog::new(names, requests, generation, project_fonts);
    let catalog = Arc::new(new);
    // The older index serves until this one knows the faces too.
    let first = CATALOG.read().unwrap().is_none();
    if first {
        *CATALOG.write().unwrap() = Some(catalog.clone());
        bae_gpu::warm_up::request_redraw();
    }
    catalog.load_faces(fonts);
    if !first {
        *CATALOG.write().unwrap() = Some(catalog.clone());
    }
    bae_gpu::warm_up::request_redraw();
    // The catalog holds the sender: replaced and dropped, it ends the loop.
    let catalog = Arc::downgrade(&catalog);
    for (page, px) in pages {
        let Some(catalog) = catalog.upgrade() else {
            break;
        };
        catalog.draw(fonts, page, px);
    }
}

fn pages_id() -> Id {
    Id::new("bae.character.font-preview-textures")
}

/// Uploaded sample pages of one catalog generation: page → (pixel height,
/// texture).
type Pages = (usize, HashMap<usize, (u32, TextureHandle)>);

/// The texture of `page` at `px` pixels per sample row; an older size is shown
/// until that one is drawn.
fn page_texture(ctx: &Context, page: usize, px: u32) -> Option<egui::TextureId> {
    let catalog = catalog()?;
    let id = pages_id();
    let have = ctx.data_mut(|d| {
        let pages = d.get_temp_mut_or_default::<Pages>(id);
        if pages.0 != catalog.generation {
            *pages = (catalog.generation, HashMap::new());
        }
        pages.1.get(&page).map(|(h, t)| (*h, t.id()))
    });
    if let Some((h, texture)) = have
        && h == px
    {
        return Some(texture);
    }
    let drawn = {
        let mut drawn = lock(&catalog.drawn);
        match drawn.get(&page) {
            Some((h, _)) if *h == px => drawn.remove(&page),
            _ => None,
        }
    };
    if let Some((_, sheet)) = drawn {
        lock(&catalog.asked).remove(&(page, px));
        let texture = ctx.load_texture(
            format!("font previews {page}"),
            sheet,
            TextureOptions::LINEAR,
        );
        let texture_id = texture.id();
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Pages>(id)
                .1
                .insert(page, (px, texture))
        });
        return Some(texture_id);
    }
    catalog.request(page, px);
    have.map(|(_, texture)| texture)
}

pub fn row(
    ui: &mut egui::Ui,
    name: &str,
    selected: bool,
    index: usize,
    height: f32,
) -> egui::Response {
    use bae_ui::a11y::Accessible as _;
    let (row, response) = ui.allocate_exact_size(vec2(250.0, height), egui::Sense::click());
    let response = response.labeled_toggle(egui::WidgetType::SelectableLabel, name, selected);
    let color = ui.visuals().text_color();
    if selected || response.hovered() || response.has_focus() {
        let visuals = ui.style().interact_selectable(&response, selected);
        ui.painter().rect_filled(row, 3.0, visuals.bg_fill);
    }
    let size = vec2(height * ASPECT, height);
    bae_ui::widgets::clipped_text(
        ui.painter(),
        pos2(row.left() + 4.0, row.center().y),
        name,
        bae_ui::theme::body(),
        color,
        row.width() - size.x - 12.0,
    );
    let px = ((height * ui.ctx().pixels_per_point()).round() as u32).clamp(MIN_PX, MAX_PX);
    let texture = page_texture(ui.ctx(), index / PER_PAGE, px);
    if let Some(texture) = texture {
        let x = (index % COLUMNS) as f32 / COLUMNS as f32;
        let y = (index % PER_PAGE / COLUMNS) as f32 / ROWS as f32;
        let uv = Rect::from_min_size(pos2(x, y), vec2(1.0 / COLUMNS as f32, 1.0 / ROWS as f32));
        let rect =
            Rect::from_center_size(pos2(row.right() - size.x * 0.5 - 3.0, row.center().y), size);
        ui.painter().image(texture, rect, uv, color);
    }
    response
}

/// The menu of the font families under `resp`, those used last first; the family
/// that was picked and its default face. `how`: how high its rows are, and the
/// families used last (asked for only while it is open).
pub fn family_menu(
    resp: &egui::Response,
    id: Id,
    family: &str,
    english: bool,
    how: impl FnOnce() -> (f32, Vec<String>),
) -> Option<(String, String)> {
    let mut picked = None;
    let catalog = catalog();
    egui::Popup::menu(resp).id(id).show(|ui| {
        let Some(catalog) = catalog.as_deref() else {
            ui.spinner();
            return;
        };
        let (height, recent) = how();
        let recent: Vec<_> = recent
            .iter()
            .filter_map(|name| catalog.lookup(name).map(|(i, _)| i))
            .collect();
        let first = if recent.is_empty() {
            0
        } else {
            recent.len() + 2
        };
        // At most the room a small floating panel window has.
        let room = bae_ui::native_menu::room(ui.ctx()).y - ui.spacing().menu_margin.sum().y;
        egui::ScrollArea::vertical()
            .max_height(room.clamp(60.0, 320.0))
            .show_rows(ui, height, first + catalog.families.len(), |ui, rows| {
                for row in rows {
                    if first > 0 && row == 0 {
                        ui.add_sized([250.0, height], egui::Label::new(tr("Recent Fonts")));
                        continue;
                    }
                    if first > 0 && row == first - 1 {
                        ui.add_sized([250.0, height], egui::Separator::default().horizontal());
                        continue;
                    }
                    let i = if row < first {
                        recent[row - 1]
                    } else {
                        row - first
                    };
                    let f = &catalog.families[i];
                    let row = self::row(ui, f.shown(english), f.name == family, i, height);
                    bae_ui::a11y::value_source(&row, bae_ui::a11y::VERBATIM_VALUE);
                    if row.clicked() {
                        picked = Some((f.name.clone(), f.default_face().to_owned()));
                        ui.close();
                    }
                }
            });
    });
    picked
}

/// The menu of the faces of a family under `resp`; the PostScript name of the one
/// that was picked.
pub fn style_menu(
    resp: &egui::Response,
    id: Id,
    faces: &[FontFace],
    current: &str,
) -> Option<String> {
    let mut picked = None;
    egui::Popup::menu(resp).id(id).show(|ui| {
        for face in faces {
            let name = style_name(face);
            let response = ui.selectable_label(name == current, &name);
            bae_ui::a11y::value_source(&response, bae_ui::a11y::VERBATIM_VALUE);
            if response.clicked() {
                picked = Some(face.postscript_name.clone());
            }
        }
    });
    picked
}

/// A missing font as the font menu shows it: its name in brackets (AE),
/// once the installed fonts are known (`scanned`). Mixed fonts show nothing.
pub fn missing_label(scanned: bool, not_installed: bool, font: &str) -> Option<String> {
    (scanned && not_installed && !font.is_empty()).then(|| format!("[{font}]"))
}

/// The style of the font `name`, found as `face`: for a variable font with
/// its axes set by hand, their values.
pub fn shown_style(face: &FontFace, name: &str) -> String {
    let by_hand = (face.instance.as_ref()).and_then(|i| i.set_by_hand(name));
    by_hand.map_or_else(|| style_name(face), str::to_owned)
}

/// The style name of a face for the style menu (`Helvetica-BoldOblique` → "Bold Oblique").
pub fn style_name(face: &FontFace) -> String {
    if let Some(instance) = &face.instance {
        return instance.style.clone();
    }
    let suffix = face
        .postscript_name
        .split_once('-')
        .map(|(_, s)| s.to_owned())
        .unwrap_or_default();
    if suffix.is_empty() {
        return if face.italic {
            "Italic".into()
        } else {
            "Regular".into()
        };
    }
    let mut out = String::new();
    for (i, c) in suffix.chars().enumerate() {
        if i > 0 && c.is_uppercase() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_ui::i18n::Lang;

    #[test]
    fn chinese_names_show_in_the_chinese_ui_unless_english_is_on() {
        let zh = Some("宋体-简");
        assert_eq!(shown_name("Songti SC", zh, false, Lang::Zh), "宋体-简");
        assert_eq!(shown_name("Songti SC", zh, true, Lang::Zh), "Songti SC");
        assert_eq!(shown_name("Songti SC", zh, false, Lang::En), "Songti SC");
        assert_eq!(shown_name("Arial", None, false, Lang::Zh), "Arial");
    }
}

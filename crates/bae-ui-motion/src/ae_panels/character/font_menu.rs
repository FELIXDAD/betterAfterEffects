//! Native font families, PostScript names and menu samples. The list is indexed
//! in the background on the Character panel's font system; a page of
//! samples is drawn there when the menu first shows it, at the row's pixel size
//! (sharp on Retina), and only its texture is kept.
use bae_text::{FontFace, FontMatch, FontSystem};
use egui::{Color32, ColorImage, Context, Id, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

/// A sample's width over its height.
const ASPECT: f32 = 72.0 / 42.0;
const COLUMNS: usize = 8;
const ROWS: usize = 8;
const PER_PAGE: usize = COLUMNS * ROWS;
/// Sample heights in pixels (a page stays within 2048 pixels wide).
const MIN_PX: u32 = 8;
const MAX_PX: u32 = 140;

pub(crate) struct Family {
    /// The English family name (what lookups and the font use).
    pub name: String,
    faces: Vec<FontFace>,
    regular: String,
    /// The Chinese family name, if the font has one (read with the faces).
    chinese: Option<String>,
}

impl Family {
    pub fn faces(&self) -> &[FontFace] {
        &self.faces
    }

    pub fn default_face(&self) -> &str {
        &self.regular
    }

    /// The name the font menu and field show: the Chinese name in the
    /// Chinese UI unless `english` (Show Font Names in English, AE), else the
    /// English one.
    pub fn shown(&self, english: bool) -> &str {
        let chinese = self.chinese.as_deref();
        shown_name(&self.name, chinese, english, bae_ui::i18n::lang())
    }
}

pub(crate) fn family_label<'a>(
    catalog: Option<&Catalog>,
    stored: &'a str,
    found: Option<&'a str>,
) -> std::borrow::Cow<'a, str> {
    match found {
        Some(label) => label.into(),
        None if !stored.is_empty() && catalog.is_some_and(Catalog::indexed) => {
            format!("[{stored}]").into()
        }
        None => stored.into(),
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

pub(crate) struct Catalog {
    revision: u64,
    packages: usize,
    pub families: Vec<Family>,
    by_family: HashMap<String, usize>,
    by_face: HashMap<String, (usize, usize)>,
    /// Pages to draw: (page, pixel height).
    requests: mpsc::Sender<(usize, u32)>,
    asked: Mutex<HashSet<(usize, u32)>>,
    /// Drawn pages waiting for their upload, with their pixel height.
    drawn: Mutex<HashMap<usize, (u32, ColorImage)>>,
}

static CATALOG: Mutex<Option<Arc<Catalog>>> = Mutex::new(None);

pub(crate) fn catalog() -> Option<Arc<Catalog>> {
    lock(&CATALOG).clone()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Catalog {
    fn new(
        fonts: &mut FontSystem,
        revision: u64,
        packages: usize,
        requests: mpsc::Sender<(usize, u32)>,
    ) -> Self {
        let mut by_face = HashMap::new();
        let mut by_family = HashMap::new();
        let mut families = Vec::new();
        for name in fonts.families() {
            let i = families.len();
            let regular = match fonts.resolve(&name) {
                FontMatch::Found(face) => face.postscript_name,
                FontMatch::Missing => continue,
            };
            by_family.insert(name.to_lowercase(), i);
            let faces = fonts.faces(&name);
            let chinese = fonts.chinese_family_name(&name).filter(|c| c != &name);
            if let Some(alias) = &chinese {
                by_family.entry(alias.to_lowercase()).or_insert(i);
            }
            for (j, face) in faces.iter().enumerate() {
                by_face
                    .entry(face.postscript_name.to_lowercase())
                    .or_insert((i, j));
            }
            families.push(Family {
                name,
                regular,
                faces,
                chinese,
            });
        }
        for (alias, family) in fonts.family_aliases() {
            if let Some(&i) = by_family.get(&family.to_lowercase()) {
                by_family.entry(alias.to_lowercase()).or_insert(i);
            }
        }
        Self {
            revision,
            packages,
            families,
            by_family,
            by_face,
            requests,
            asked: Mutex::default(),
            drawn: Mutex::default(),
        }
    }

    pub fn indexed(&self) -> bool {
        self.packages == FontSystem::project_font_count()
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
        let &(i, j) = self.by_face.get(&key)?;
        Some((i, self.families[i].faces().get(j)))
    }

    fn draw(&self, fonts: &mut FontSystem, page: usize, px: u32) {
        let (w, h) = (((px as f32) * ASPECT).round() as usize, px as usize);
        let size = [COLUMNS * w, ROWS * h];
        let mut sheet = ColorImage::filled(size, Color32::TRANSPARENT);
        let families = self.families.iter().skip(page * PER_PAGE).take(PER_PAGE);
        for (i, family) in families.enumerate() {
            let sample =
                bae_text::render::font_menu_sample(fonts, &family.name, w as u16, h as u16);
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
            let _ = self.requests.send((page, px));
        }
    }
}

/// Indexes the families on `fonts` (the font scan thread), then draws the
/// sample pages the menu asks for.
pub(super) fn index() {
    let mut monitor = super::font_changes::Monitor::new();
    let interval = Duration::from_secs(2);
    loop {
        let packages = FontSystem::project_font_count();
        let mut fonts = FontSystem::new();
        let revision = fonts.index_system();
        let (requests, pages) = mpsc::channel();
        let catalog = Arc::new(Catalog::new(&mut fonts, revision, packages, requests));
        let for_render = fonts.layout_context();
        let for_hit = fonts.layout_context();
        let shared = bae_text::system_fonts();
        // Drop the old collection after releasing its lock.
        let old = shared.lock().replace(for_render);
        drop(old);
        if let Err(fonts) = super::FONTS.set(Mutex::new(for_hit)) {
            let hit = super::FONTS.get().expect("already initialized");
            let old = std::mem::replace(&mut *lock(hit), fonts.into_inner().expect("fresh fonts"));
            drop(old);
        }
        *lock(&CATALOG) = Some(catalog.clone());
        bae_render::anim::set_font_revision(revision);
        bae_gpu::warm_up::request_redraw();
        let mut check = Instant::now() + interval;
        loop {
            if let Ok((page, px)) =
                pages.recv_timeout(check.saturating_duration_since(Instant::now()))
            {
                catalog.draw(&mut fonts, page, px);
            }
            if Instant::now() >= check {
                if monitor.changed() || packages != FontSystem::project_font_count() {
                    break;
                }
                check = Instant::now() + interval;
            }
        }
    }
}

fn pages_id() -> Id {
    Id::new("bae.character.font-preview-textures")
}

/// Uploaded sample pages: page → (pixel height, texture).
type Pages = HashMap<usize, (u32, TextureHandle)>;

/// The texture of `page` at `px` pixels per sample row; an older size is shown
/// until that one is drawn.
fn page_texture(catalog: &Catalog, ctx: &Context, page: usize, px: u32) -> Option<egui::TextureId> {
    let id = pages_id().with(catalog.revision);
    let have = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Pages>(id)
            .get(&page)
            .map(|(h, t)| (*h, t.id()))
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
                .insert(page, (px, texture))
        });
        return Some(texture_id);
    }
    catalog.request(page, px);
    have.map(|(_, texture)| texture)
}

pub(super) fn row(
    catalog: &Catalog,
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
    let texture = page_texture(catalog, ui.ctx(), index / PER_PAGE, px);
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

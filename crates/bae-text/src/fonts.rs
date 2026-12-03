//! Fonts: system font enumeration (AE-TXT-081), matching a stored font name to
//! an installed face (AE-TXT-082), missing-font substitution (AE-TXT-083) and
//! the locale used for CJK fallback (AE-TXT-045/093).
//!
//! Fonts come from the operating system through fontique (no bundled fonts,
//! ARCHITECTURE §8). Test fonts can be added with
//! [`FontSystem::register_font_data`]; the fonts a project package brings
//! ([`add_project_fonts`]) go into every font system and win over installed
//! fonts of the same family.

use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fontique::{Blob, Collection, CollectionOptions, FontStyle, SourceCache, SourceKind};
use parley::{FontContext, LayoutContext};
use rustc_hash::FxHashMap;
use skrifa::raw::TableProvider;
use skrifa::{MetadataProvider, string::StringId};

/// One installed font face.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    /// Family name as the OS reports it (e.g. `PingFang SC`).
    pub family: String,
    /// PostScript name (e.g. `PingFangSC-Regular`); what `TextDocument.font` stores.
    pub postscript_name: String,
    /// CSS weight (400 regular, 700 bold).
    pub weight: f32,
    pub italic: bool,
    /// Width ratio (1.0 normal).
    pub width: f32,
}

/// A variation axis of a variable font (in the font's own units).
#[derive(Clone, Debug, PartialEq)]
pub struct FontAxis {
    /// OpenType tag, e.g. `wght`.
    pub tag: String,
    /// The font's name for it, e.g. `Weight`.
    pub name: String,
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

/// How a stored font name resolved.
#[derive(Clone, Debug, PartialEq)]
pub enum FontMatch {
    /// An installed face with that PostScript name (or family name).
    Found(FontFace),
    /// Not installed: the default font for the script is used instead and the
    /// stored name is kept (AE-TXT-083).
    Missing,
}

/// The default locale for CJK fallback: Simplified Chinese (BAE decision,
/// AE-TXT-093). Han characters in a Latin font fall back to PingFang SC on
/// macOS and Microsoft YaHei on Windows.
pub const DEFAULT_LOCALE: &str = "zh-Hans";

/// A [`FontSystem`] shared between threads; `None` until first used.
pub type SharedFonts = Arc<parking_lot::Mutex<Option<FontSystem>>>;

/// Font files a project brought (its package's `fonts/` folder), in the order
/// added; each font system registers the ones it has not seen.
static PROJECT_FONTS: parking_lot::Mutex<Vec<Blob<u8>>> = parking_lot::Mutex::new(Vec::new());
static PROJECT_FONT_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Adds the font files of an opened project package (TTF/OTF/TTC data): text
/// uses them before installed fonts with the same family name. They stay
/// for the rest of the session; adding the same file again does nothing.
/// Cheap: font systems register them the next time they resolve a font.
pub fn add_project_fonts(fonts: impl IntoIterator<Item = Vec<u8>>) {
    PreparedProjectFonts::new(fonts).install();
}

/// Unique font bytes prepared on the reader. Installing this candidate only
/// publishes them after the user has accepted the document.
#[derive(Default)]
pub struct PreparedProjectFonts {
    known: usize,
    fonts: Vec<PreparedFont>,
}

struct PreparedFont {
    data: Blob<u8>,
    #[cfg(feature = "render")]
    fingerprint: u64,
}

impl PreparedProjectFonts {
    pub fn new(data: impl IntoIterator<Item = Vec<u8>>) -> Self {
        let known = PROJECT_FONTS.lock().clone();
        let mut fonts: Vec<PreparedFont> = Vec::new();
        for data in data {
            if !known
                .iter()
                .chain(fonts.iter().map(|font| &font.data))
                .any(|font| font.data() == data.as_slice())
            {
                fonts.push(PreparedFont {
                    #[cfg(feature = "render")]
                    fingerprint: {
                        let mut h = rustc_hash::FxHasher::default();
                        data.hash(&mut h);
                        h.finish()
                    },
                    data: Blob::new(Arc::new(data)),
                });
            }
        }
        Self {
            known: known.len(),
            fonts,
        }
    }

    pub fn install(self) {
        if self.fonts.is_empty() {
            return;
        }
        let mut list = PROJECT_FONTS.lock();
        let end = list.len();
        for font in self.fonts {
            // Account for other packages accepted since this reader took the
            // catalog snapshot. In the usual case this slice is empty.
            if !list[self.known..end]
                .iter()
                .any(|other| other.data() == font.data.data())
            {
                #[cfg(feature = "render")]
                {
                    let mut h = rustc_hash::FxHasher::default();
                    (bae_render::anim::font_revision(), font.fingerprint).hash(&mut h);
                    bae_render::anim::set_font_revision(h.finish());
                }
                list.push(font.data);
            }
        }
        PROJECT_FONT_COUNT.store(list.len(), Ordering::Release);
    }
}

/// The process-wide system fonts, scanned once: the renderer's text provider
/// (`render::TextProvider::shared`) and commands that lay text out without
/// a renderer (Create Shapes from Text) share them.
pub fn system_fonts() -> SharedFonts {
    static FONTS: std::sync::LazyLock<SharedFonts> = std::sync::LazyLock::new(SharedFonts::default);
    FONTS.clone()
}

/// Font database plus the reusable layout scratch space.
///
/// Not thread-safe; keep one per thread or behind a lock. Creating one scans the
/// system fonts (fast; files are read lazily).
pub struct FontSystem {
    pub(crate) fcx: FontContext,
    pub(crate) lcx: LayoutContext<()>,
    locale: String,
    /// Stored name (lowercase) → resolution.
    resolved: FxHashMap<String, FontMatch>,
    /// Lowercase PostScript name → face, built on the first miss of the
    /// family-name heuristic.
    postscript_index: Option<FxHashMap<String, FontFace>>,
    /// How many of the project fonts are registered.
    project_fonts: usize,
    /// Glyph coverage of substitute families, cached for this collection and locale.
    substitutes: FxHashMap<char, Option<String>>,
}

impl std::fmt::Debug for FontSystem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontSystem")
            .field("locale", &self.locale)
            .finish_non_exhaustive()
    }
}

impl Default for FontSystem {
    fn default() -> Self {
        Self::new()
    }
}

fn face_of(family: &str, info: &fontique::FontInfo, postscript_name: String) -> FontFace {
    FontFace {
        family: family.to_owned(),
        postscript_name,
        weight: info.weight().value(),
        italic: !matches!(info.style(), FontStyle::Normal),
        width: info.width().ratio(),
    }
}

/// The PostScript name of face `index` in `data` (name ID 6).
pub fn postscript_name(data: &[u8], index: u32) -> Option<String> {
    let font = skrifa::FontRef::from_index(data, index).ok()?;
    let name = font
        .localized_strings(StringId::POSTSCRIPT_NAME)
        .english_or_first()?
        .to_string();
    (!name.is_empty()).then_some(name)
}

/// Whether a name-table language (BCP 47, as skrifa reports it) is Chinese:
/// 2 for Simplified (`zh-Hans`, `zh-CN`, `zh-SG`), 1 for other Chinese.
fn chinese_rank(language: &str) -> u8 {
    let lower = language.to_ascii_lowercase();
    if !(lower == "zh" || lower.starts_with("zh-")) {
        0
    } else if matches!(lower.as_str(), "zh-hans" | "zh-cn" | "zh-sg")
        || lower.starts_with("zh-hans-")
    {
        2
    } else {
        1
    }
}

/// The Chinese family name of face `index` in `data` (typographic family,
/// name ID 16, else family, ID 1), Simplified Chinese first; `None` when the
/// font has no Chinese name. The Character panel shows it unless Show Font
/// Names in English is on (AE).
pub fn chinese_family_name(data: &[u8], index: u32) -> Option<String> {
    let font = skrifa::FontRef::from_index(data, index).ok()?;
    [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]
        .into_iter()
        .find_map(|id| {
            font.localized_strings(id)
                .filter_map(|s| {
                    let rank = chinese_rank(s.language()?);
                    let name: String = s.chars().collect();
                    (rank > 0 && !name.trim().is_empty()).then_some((rank, name))
                })
                .max_by_key(|(rank, _)| *rank)
                .map(|(_, name)| name)
        })
}

/// `unitsPerEm` of face `index` in `data`.
pub fn units_per_em(data: &[u8], index: u32) -> Option<u16> {
    let font = skrifa::FontRef::from_index(data, index).ok()?;
    font.head().ok().map(|h| h.units_per_em())
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

impl FontSystem {
    /// System fonts, CJK fallback for [`DEFAULT_LOCALE`].
    pub fn new() -> Self {
        Self::with_collection(Collection::new(CollectionOptions {
            shared: false,
            system_fonts: true,
        }))
    }

    /// No system fonts: only fonts added with [`register_font_data`](Self::register_font_data)
    /// (deterministic tests, sandboxed renders).
    pub fn without_system_fonts() -> Self {
        Self::with_collection(Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        }))
    }

    fn with_collection(collection: Collection) -> Self {
        Self {
            fcx: FontContext {
                collection,
                source_cache: SourceCache::default(),
            },
            lcx: LayoutContext::new(),
            locale: DEFAULT_LOCALE.to_owned(),
            resolved: FxHashMap::default(),
            postscript_index: None,
            project_fonts: 0,
            substitutes: FxHashMap::default(),
        }
    }

    /// Registers the project fonts added since the last call.
    fn sync_project_fonts(&mut self) {
        if PROJECT_FONT_COUNT.load(Ordering::Acquire) == self.project_fonts {
            return;
        }
        let fonts: Vec<_> = PROJECT_FONTS.lock()[self.project_fonts..].to_vec();
        self.project_fonts += fonts.len();
        for data in fonts {
            self.fcx.collection.register_fonts(data, None);
        }
        self.substitutes.clear();
        self.resolved.clear();
        self.postscript_index = None;
    }

    /// A layout context over this indexed collection, with independent shaping scratch.
    pub fn layout_context(&self) -> Self {
        let mut fonts = Self::with_collection(self.fcx.collection.clone());
        fonts.project_fonts = self.project_fonts;
        fonts.postscript_index = self.postscript_index.clone();
        fonts.locale.clone_from(&self.locale);
        fonts
    }

    /// Prepares exact PostScript lookups off the UI thread and fingerprints the actual
    /// files (including collections) for persisted preview frames.
    pub fn index_system(&mut self) -> u64 {
        self.sync_project_fonts();
        self.postscript_index = Some(self.build_postscript_index());
        let mut files = std::collections::BTreeSet::new();
        let ids: Vec<_> = self.fcx.collection.family_ids().collect();
        for id in ids {
            if let Some(family) = self.fcx.collection.family(id) {
                for font in family.fonts() {
                    if let SourceKind::Path(path) = &font.source().kind {
                        files.insert(path.clone());
                    }
                }
            }
        }
        let mut hash = rustc_hash::FxHasher::default();
        for path in files {
            path.hash(&mut hash);
            if let Ok(meta) = path.metadata() {
                (meta.len(), meta.modified().ok()).hash(&mut hash);
            }
        }
        for blob in PROJECT_FONTS.lock().iter().take(self.project_fonts) {
            blob.data().hash(&mut hash);
        }
        hash.finish()
    }

    /// Number of package files registered for the session; checked by the menu worker.
    pub fn project_font_count() -> usize {
        PROJECT_FONT_COUNT.load(Ordering::Acquire)
    }

    /// Prefer the OS sans and script/locale cascade. If neither covers the character,
    /// query the remaining installed or registered families once for that scalar.
    pub(crate) fn substitute(&mut self, ch: char) -> Option<&str> {
        if !self.substitutes.contains_key(&ch) {
            use fontique::{FallbackKey, GenericFamily, QueryStatus};
            use icu_properties::{CodePointMapData, PropertyNamesShort, props::Script};
            let script = CodePointMapData::<Script>::new().get(ch);
            let tag = PropertyNamesShort::<Script>::new()
                .get(script)
                .and_then(|name| name.as_bytes().try_into().ok())
                .unwrap_or(*b"Zyyy");
            let locale = fontique::Language::parse(&self.locale).ok();
            let key = FallbackKey::new(fontique::Script::from_bytes(tag), locale.as_ref());
            let fcx = &mut self.fcx;
            let mut query = fcx.collection.query(&mut fcx.source_cache);
            let covered = |query: &mut fontique::Query<'_>| {
                let mut found = None;
                query.matches_with(|f| {
                    if f.charmap().and_then(|m| m.map(ch)).is_some_and(|g| g != 0) {
                        found = Some(f.family.0);
                        QueryStatus::Stop
                    } else {
                        QueryStatus::Continue
                    }
                });
                found
            };
            query.set_families([GenericFamily::SansSerif]);
            query.set_fallbacks(key);
            let native = covered(&mut query);
            drop(query);
            let id = native.or_else(|| {
                let ids: Vec<_> = fcx.collection.family_ids().collect();
                let mut query = fcx.collection.query(&mut fcx.source_cache);
                query.set_families(ids);
                covered(&mut query)
            });
            let name = id
                .and_then(|i| fcx.collection.family_name(i))
                .map(str::to_owned);
            self.substitutes.insert(ch, name);
        }
        self.substitutes.get(&ch)?.as_deref()
    }

    /// The locale used to pick fallback fonts (BCP 47, e.g. `zh-Hans`, `zh-Hant`, `ja`).
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Changes the fallback locale.
    pub fn set_locale(&mut self, locale: &str) {
        self.substitutes.clear();
        self.locale = locale.to_owned();
    }

    /// Adds font files (TTF/OTF/TTC data); returns the faces they contain.
    pub fn register_font_data(&mut self, data: Vec<u8>) -> Vec<FontFace> {
        let blob = Blob::new(Arc::new(data));
        let registered = self.fcx.collection.register_fonts(blob, None);
        self.substitutes.clear();
        self.resolved.clear();
        self.postscript_index = None;
        let mut out = Vec::new();
        for (family_id, _) in registered {
            let Some(family) = self.fcx.collection.family(family_id) else {
                continue;
            };
            for info in family.fonts() {
                if let Some(data) = info.load(Some(&mut self.fcx.source_cache))
                    && let Some(ps) = postscript_name(data.as_ref(), info.index())
                {
                    let face = face_of(family.name(), info, ps);
                    if !out.contains(&face) {
                        out.push(face);
                    }
                }
            }
        }
        out
    }

    /// Every family's name, sorted, without duplicates (Character panel
    /// list): one per family, the English name, without its localized
    /// aliases.
    pub fn families(&mut self) -> Vec<String> {
        self.sync_project_fonts();
        let collection = &mut self.fcx.collection;
        let ids: Vec<_> = collection.family_ids().collect();
        let mut names: Vec<String> = ids
            .into_iter()
            .filter_map(|id| collection.family_name(id).map(str::to_owned))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names
    }

    /// Native localized family aliases and their canonical menu names.
    pub fn family_aliases(&mut self) -> Vec<(String, String)> {
        let collection = &mut self.fcx.collection;
        let aliases: Vec<_> = collection.family_names().map(str::to_owned).collect();
        aliases
            .into_iter()
            .filter_map(|alias| {
                let id = collection.family_id(&alias)?;
                let canonical = collection.family_name(id)?;
                (alias != canonical).then(|| (alias, canonical.to_owned()))
            })
            .collect()
    }

    /// The Chinese name of a family ([`chinese_family_name`] of its default
    /// face; reads the font file).
    pub fn chinese_family_name(&mut self, family: &str) -> Option<String> {
        let info = self.fcx.collection.family_by_name(family)?;
        let font = info.default_font()?;
        let data = font.load(Some(&mut self.fcx.source_cache))?;
        chinese_family_name(data.as_ref(), font.index())
    }

    /// The faces of one family with their PostScript names (reads the font files).
    pub fn faces(&mut self, family: &str) -> Vec<FontFace> {
        self.sync_project_fonts();
        let Some(info) = self.fcx.collection.family_by_name(family) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for font in info.fonts() {
            if let Some(data) = font.load(Some(&mut self.fcx.source_cache))
                && let Some(ps) = postscript_name(data.as_ref(), font.index())
            {
                out.push(face_of(info.name(), font, ps));
            }
        }
        out
    }

    /// Resolves a stored font name (PostScript name, as AE stores it, or a family
    /// name) to an installed face. Results are cached.
    pub fn resolve(&mut self, name: &str) -> FontMatch {
        self.sync_project_fonts();
        let key = name.to_lowercase();
        if let Some(hit) = self.resolved.get(&key) {
            return hit.clone();
        }
        let result = self.resolve_uncached(name);
        self.resolved.insert(key, result.clone());
        result
    }

    fn resolve_uncached(&mut self, name: &str) -> FontMatch {
        if name.trim().is_empty() {
            return FontMatch::Missing;
        }
        // 1. A family name: its default (regular) face.
        if let Some(info) = self.fcx.collection.family_by_name(name)
            && let Some(font) = info.default_font()
        {
            let ps = font
                .load(Some(&mut self.fcx.source_cache))
                .and_then(|d| postscript_name(d.as_ref(), font.index()))
                .unwrap_or_else(|| name.to_owned());
            return FontMatch::Found(face_of(info.name(), font, ps));
        }
        if let Some(index) = &self.postscript_index {
            return index
                .get(&name.to_lowercase())
                .cloned()
                .map_or(FontMatch::Missing, FontMatch::Found);
        }
        // 2. PostScript names usually start with the family name without spaces
        //    (`PingFangSC-Regular`, `HelveticaNeue-Light`, `ArialMT`): check those
        //    families' faces first.
        let wanted = name.to_lowercase();
        let prefix = squash(name.split('-').next().unwrap_or(name));
        let stripped = prefix
            .strip_suffix("psmt")
            .or_else(|| prefix.strip_suffix("mt"))
            .or_else(|| prefix.strip_suffix("ps"))
            .unwrap_or(&prefix)
            .to_owned();
        let candidates: Vec<String> = self
            .fcx
            .collection
            .family_names()
            .filter(|f| {
                let s = squash(f);
                s == prefix || s == stripped
            })
            .map(str::to_owned)
            .collect();
        for family in candidates {
            if let Some(face) = self
                .faces(&family)
                .into_iter()
                .find(|f| f.postscript_name.to_lowercase() == wanted)
            {
                return FontMatch::Found(face);
            }
        }
        // 3. Every installed face (built once).
        if self.postscript_index.is_none() {
            self.postscript_index = Some(self.build_postscript_index());
        }
        match self.postscript_index.as_ref().and_then(|i| i.get(&wanted)) {
            Some(face) => FontMatch::Found(face.clone()),
            None => FontMatch::Missing,
        }
    }

    /// The file of the installed face `name` resolves to and its index in a
    /// collection (packaging embeds it); `None` when it is missing or not
    /// from a file (registered data).
    pub fn font_file(&mut self, name: &str) -> Option<(PathBuf, u32)> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return None;
        };
        let info = self.fcx.collection.family_by_name(&face.family)?;
        for font in info.fonts() {
            let SourceKind::Path(path) = &font.source().kind else {
                continue;
            };
            let Some(data) = font.load(Some(&mut self.fcx.source_cache)) else {
                continue;
            };
            if postscript_name(data.as_ref(), font.index()).as_deref()
                == Some(face.postscript_name.as_str())
            {
                return Some((path.to_path_buf(), font.index()));
            }
        }
        None
    }

    /// The variation axes of the face `name` resolves to (Animate Text >
    /// Variable Font Axes); empty for a static or missing font.
    pub fn axes(&mut self, name: &str) -> Vec<FontAxis> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return Vec::new();
        };
        let Some(info) = self.fcx.collection.family_by_name(&face.family) else {
            return Vec::new();
        };
        for font in info.fonts() {
            let Some(data) = font.load(Some(&mut self.fcx.source_cache)) else {
                continue;
            };
            if postscript_name(data.as_ref(), font.index()).as_deref()
                != Some(face.postscript_name.as_str())
            {
                continue;
            }
            let Ok(f) = skrifa::FontRef::from_index(data.as_ref(), font.index()) else {
                return Vec::new();
            };
            return f
                .axes()
                .iter()
                .map(|a| {
                    let tag = a.tag().to_string();
                    let name = f
                        .localized_strings(a.name_id())
                        .english_or_first()
                        .map(|s| s.chars().collect::<String>())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| tag.clone());
                    FontAxis {
                        tag,
                        name,
                        min: a.min_value(),
                        default: a.default_value(),
                        max: a.max_value(),
                    }
                })
                .collect();
        }
        Vec::new()
    }

    fn build_postscript_index(&mut self) -> FxHashMap<String, FontFace> {
        let mut index = FxHashMap::default();
        let families: Vec<String> = self
            .fcx
            .collection
            .family_names()
            .map(str::to_owned)
            .collect();
        for family in families {
            for face in self.faces(&family) {
                index
                    .entry(face.postscript_name.to_lowercase())
                    .or_insert(face);
            }
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squash_ignores_case_spaces_and_dashes() {
        assert_eq!(squash("PingFang SC"), "pingfangsc");
        assert_eq!(squash("Helvetica-Neue"), "helveticaneue");
    }

    #[test]
    fn chinese_names_prefer_simplified() {
        assert_eq!(chinese_rank("zh-Hans"), 2);
        assert_eq!(chinese_rank("zh-CN"), 2);
        assert_eq!(chinese_rank("zh-Hant"), 1);
        assert_eq!(chinese_rank("zh-TW"), 1);
        assert_eq!(chinese_rank("ja"), 0);
        assert_eq!(chinese_rank("en-US"), 0);
        assert_eq!(chinese_rank("zhx"), 0);
        // A system Chinese font is listed once, under its English name, with
        // its Simplified Chinese name read from the name table.
        let mut fs = FontSystem::new();
        let families = fs.families();
        for (family, chinese) in [("Songti SC", "宋体-简"), ("Microsoft YaHei", "微软雅黑")]
        {
            if families.iter().any(|f| f == family) {
                assert_eq!(fs.chinese_family_name(family).as_deref(), Some(chinese));
                assert!(!families.iter().any(|f| f == chinese), "{chinese} listed");
            }
        }
        if families.iter().any(|f| f == "Arial") {
            assert_eq!(fs.chinese_family_name("Arial"), None);
        }
    }

    /// Skia (macOS) is a variable font: Weight and Width; Arial has none.
    #[test]
    fn variable_fonts_list_their_axes() {
        let mut fs = FontSystem::new();
        if fs.resolve("Skia-Regular") == FontMatch::Missing {
            return;
        }
        let axes = fs.axes("Skia-Regular");
        let tags: Vec<&str> = axes.iter().map(|a| a.tag.as_str()).collect();
        assert_eq!(tags, ["wght", "wdth"]);
        assert_eq!(axes[0].name, "Weight");
        assert!(axes[0].min < 1.0 && axes[0].default == 1.0 && axes[0].max > 3.0);
        assert!(fs.axes("ArialMT").is_empty());
    }

    #[test]
    fn empty_collection_reports_missing() {
        let mut fs = FontSystem::without_system_fonts();
        assert!(fs.families().is_empty());
        assert_eq!(fs.resolve("ArialMT"), FontMatch::Missing);
        assert_eq!(fs.resolve(""), FontMatch::Missing);
        assert_eq!(fs.locale(), DEFAULT_LOCALE);
    }
}

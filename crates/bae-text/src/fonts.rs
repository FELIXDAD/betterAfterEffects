//! Fonts: system font enumeration (AE-TXT-081), matching a stored font name to
//! an installed face (AE-TXT-082), missing-font substitution (AE-TXT-083) and
//! the locale used for CJK fallback (AE-TXT-045/093).
//!
//! Fonts come from the operating system through fontique (no bundled fonts,
//! ARCHITECTURE §8). Test fonts can be added with
//! [`FontSystem::register_font_data`]; the fonts a project package brings
//! ([`add_project_fonts`]) go into every font system and win over installed
//! fonts of the same family.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bae_model::cache_memory::{self, Kept, Searched};
use fontique::{Blob, Collection, CollectionOptions, FontStyle, SourceCache, SourceKind};
use parley::{FontContext, LayoutContext};
use rustc_hash::FxHashMap;
use skrifa::{MetadataProvider, string::StringId};

mod details;
mod instances;
mod unlisted;
pub use details::{FontDetails, Outlines};
pub use unlisted::FOLDERS;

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
    /// A variable font's place in its design space; `None`: it has no axes.
    pub instance: Option<FontInstance>,
}

/// Which of a variable font's faces one is.
#[derive(Clone, Debug, PartialEq)]
pub struct FontInstance {
    /// The PostScript name the font itself has (`Skia-Regular`).
    pub font: String,
    /// The style it calls the place (`Black Condensed`).
    pub style: String,
    /// The value of each axis (OpenType tag), in the font's own units.
    pub variation: Vec<([u8; 4], f32)>,
    /// What the names of the font's other places begin with.
    pub prefix: String,
}

impl FontInstance {
    /// The style in `name` (`2.500wght_1.100wdth`) when that is the font with
    /// its axes set by hand.
    pub fn set_by_hand<'a>(&self, name: &'a str) -> Option<&'a str> {
        instances::settings(&self.prefix, name).map(|(style, _)| style)
    }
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
    let mut list = PROJECT_FONTS.lock();
    #[cfg(feature = "render")]
    let before = list.len();
    for data in fonts {
        if !list.iter().any(|f| f.data() == data.as_slice()) {
            list.push(Blob::new(Arc::new(data)));
        }
    }
    PROJECT_FONT_COUNT.store(list.len(), Ordering::Release);
    #[cfg(feature = "render")]
    if list.len() != before {
        bae_render::anim::fonts_changed();
    }
}

/// How many font files opened projects brought so far
/// ([`add_project_fonts`]): who lists the fonts sees that there are more.
pub fn project_font_count() -> usize {
    PROJECT_FONT_COUNT.load(Ordering::Acquire)
}

/// The installed fonts as last scanned again ([`reload_system_fonts`]), and
/// how many times: font systems with system fonts take the newest scan the
/// next time they resolve a font.
static SYSTEM_SCAN: parking_lot::Mutex<Option<Collection>> = parking_lot::Mutex::new(None);
static SYSTEM_SCANS: AtomicUsize = AtomicUsize::new(0);

/// Whether the font files that the system does not list ([`unlisted`]) are in the scan. Locked while
/// they are looked for: whoever has to know waits.
static WHOLE: parking_lot::Mutex<bool> = parking_lot::Mutex::new(false);
/// Their families by the names in other languages.
static OTHER_NAMES: parking_lot::Mutex<Option<Arc<FxHashMap<String, String>>>> =
    parking_lot::Mutex::new(None);

fn listed_fonts() -> Collection {
    Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    })
}

/// The next scan is this one.
fn use_scan(collection: Collection) {
    *SYSTEM_SCAN.lock() = Some(collection);
    SYSTEM_SCANS.fetch_add(1, Ordering::AcqRel);
    #[cfg(feature = "render")]
    bae_render::anim::fonts_changed();
}

/// Looks for the font files that the system does not list, once, on any thread; where there are
/// some, font systems take them with the next font they resolve. A font that is not found is only
/// missing after this.
pub fn find_unlisted_fonts() {
    let mut whole = WHOLE.lock();
    if std::mem::replace(&mut *whole, true) {
        return;
    }
    let listed = SYSTEM_SCAN.lock().clone().unwrap_or_else(listed_fonts);
    if let Some(all) = unlisted::whole(&listed) {
        *OTHER_NAMES.lock() = Some(Arc::new(all.other_names));
        use_scan(all.collection);
    }
}

/// The installed fonts changed (the OS said so): scans them again on a
/// thread of its own, then calls `done` there. Text is then laid out with
/// them and drawn again; overlapping calls scan one after another.
pub fn reload_system_fonts(done: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("bae-font-rescan".into())
        .spawn(move || {
            let mut whole = WHOLE.lock();
            let listed = listed_fonts();
            let (scan, other) = match unlisted::whole(&listed) {
                Some(all) => (all.collection, Some(Arc::new(all.other_names))),
                None => (listed, None),
            };
            // (With their names: nobody has to guess what the new scan has.)
            let names = names_in(scan.clone());
            *OTHER_NAMES.lock() = other;
            publish(scan, names);
            *whole = true;
            drop(whole);
            done();
        });
    if let Err(error) = spawned {
        eprintln!("bae-text: could not rescan the fonts: {error}");
    }
}

/// Faces by their PostScript names in lower case.
type Names = FxHashMap<String, FontFace>;

/// The names of all installed fonts, and the scan they are of ([`SYSTEM_SCANS`]). A scan does not
/// know them: they are in the files, and reading 350 of these takes a third of a second, seconds
/// where Windows reads them for the first time. Locked meanwhile: whoever needs them waits, and does
/// not read them, too.
static INSTALLED: parking_lot::Mutex<Option<(usize, Arc<Names>)>> = parking_lot::Mutex::new(None);

/// The names of all fonts were read: a font that is not found is missing.
static ALL_READ: AtomicBool = AtomicBool::new(false);
/// Nobody waits for the fonts ([`fonts_may_come_later`]).
static LATER: AtomicBool = AtomicBool::new(false);
/// Somebody did not find a font before that was known, and drew the text with another.
static GUESSED: AtomicBool = AtomicBool::new(false);

fn names_in(fonts: Collection) -> Arc<Names> {
    let mut fonts = FontSystem::with_collection(fonts);
    let families: Vec<String> = (fonts.fcx.collection.family_names())
        .map(str::to_owned)
        .collect();
    Arc::new(fonts.names_of(families))
}

fn installed_names(scan: usize) -> Arc<Names> {
    let mut installed = INSTALLED.lock();
    if let Some((of, names)) = &*installed
        && *of >= scan
    {
        return names.clone();
    }
    let scan = SYSTEM_SCANS.load(Ordering::Acquire);
    let names = names_in(SYSTEM_SCAN.lock().clone().unwrap_or_else(listed_fonts));
    *installed = Some((scan, names.clone()));
    names
}

/// The next scan is `fonts`, and these are the names in it.
fn publish(fonts: Collection, names: Arc<Names>) {
    let mut installed = INSTALLED.lock();
    use_scan(fonts);
    *installed = Some((SYSTEM_SCANS.load(Ordering::Acquire), names));
}

/// In the window nobody waits for the fonts, whose files take a computer seconds that has not read
/// them yet: a text with a font that is not found is drawn with another until [`read_font_names`],
/// which has to run on a thread of its own, knows them all. Then it is laid out again. What is
/// written to a file waits first, by calling that, too.
pub fn fonts_may_come_later() {
    LATER.store(true, Ordering::Release);
}

/// Whether a font that is not found is missing. `false`: in the window, that is not known yet
/// ([`fonts_may_come_later`]); who says of a font that it is missing asks this before.
pub fn fonts_are_known() -> bool {
    KNOWN.load(Ordering::Acquire) || !LATER.load(Ordering::Acquire)
}

/// All fonts are read, and no font system says any more what it guessed before.
static KNOWN: AtomicBool = AtomicBool::new(false);

/// Waits until [`fonts_are_known`]; not on the window's thread, which goes on without.
pub fn wait_for_fonts() {
    #[cfg(feature = "render")]
    if bae_render::is_interactive_thread() {
        return;
    }
    if !fonts_are_known() {
        read_font_names();
    }
}

/// What `ask` finds in the installed fonts. Where that is nothing, and not all of them are known
/// yet, it is asked again when they are ([`wait_for_fonts`]).
pub fn ask_fonts<T>(ask: impl Fn(&mut FontSystem) -> Option<T>) -> Option<T> {
    let now = || {
        let fonts = system_fonts();
        let mut fonts = fonts.lock();
        ask(fonts.get_or_insert_with(FontSystem::new))
    };
    let found = now();
    if found.is_some() || fonts_are_known() {
        return found;
    }
    wait_for_fonts();
    now()
}

/// Has whoever reads the names of the fonts wait as long as it is there (tests).
#[doc(hidden)]
pub fn hold_font_names() -> impl Sized {
    INSTALLED.lock()
}

/// Whether a font system can say that a font is missing. Where it cannot, it is told when it can,
/// by another scan.
fn is_known() -> bool {
    if ALL_READ.load(Ordering::Acquire) || !LATER.load(Ordering::Acquire) {
        return true;
    }
    GUESSED.store(true, Ordering::SeqCst);
    // (Read just now: nobody would look at the guess.)
    ALL_READ.load(Ordering::SeqCst)
}

/// Finds the fonts whose files the system does not list, and reads the names of all installed
/// ones; on any thread, without holding up who uses the fonts. How many there are.
pub fn read_font_names() -> usize {
    // (Who comes second returns when all is done, too.)
    static ONE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _one = ONE.lock();
    find_unlisted_fonts();
    let names = installed_names(SYSTEM_SCANS.load(Ordering::Acquire));
    ALL_READ.store(true, Ordering::SeqCst);
    if GUESSED.swap(false, Ordering::SeqCst) {
        // Every font system forgets what it did not find.
        let _no_other_scan = WHOLE.lock();
        let names = installed_names(SYSTEM_SCANS.load(Ordering::Acquire));
        let fonts = SYSTEM_SCAN.lock().clone().unwrap_or_else(listed_fonts);
        publish(fonts, names);
    }
    KNOWN.store(true, Ordering::Release);
    names.len()
}

/// How often the fonts changed: what was laid out before is to be laid out again.
pub fn fonts_version() -> usize {
    SYSTEM_SCANS.load(Ordering::Acquire) + project_font_count()
}

/// The process-wide system fonts, scanned once: the renderer's text provider
/// (`render::TextProvider::shared`) and commands that lay text out without
/// a renderer (Create Shapes from Text) share them.
pub fn system_fonts() -> SharedFonts {
    static FONTS: std::sync::LazyLock<SharedFonts> = std::sync::LazyLock::new(SharedFonts::default);
    FONTS.clone()
}

/// Glyphs a font may have of its own: small capitals, Arabic-Indic digits,
/// Persian ones.
#[derive(Clone, Copy, Default)]
pub(crate) struct OwnGlyphs {
    pub(crate) small_caps: bool,
    pub(crate) hindi_digits: bool,
    pub(crate) farsi_digits: bool,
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
    /// Stored name → what the font has of its own ([`Self::has`]).
    own: FxHashMap<String, OwnGlyphs>,
    /// Stored name → the font's file and its index there.
    files: FxHashMap<String, Option<(Blob<u8>, u32)>>,
    /// The families of the fonts that are not the system's, and the names of their
    /// faces, read on the first miss of the family-name heuristic.
    added: Vec<String>,
    added_names: Option<Names>,
    /// How many of the project fonts are registered.
    project_fonts: usize,
    /// Per character: the family that draws it when its font is missing
    /// ([`Self::substitute`]); `None`: no font has it.
    substitutes: FxHashMap<char, Option<String>>,
    /// With system fonts: the [`reload_system_fonts`] scan they are from.
    system_scan: Option<usize>,
    /// Documents shaped for animated text ([`Self::shaped`]), by a hash of
    /// their text and font; dropped with the font resolutions.
    shaped: FxHashMap<u64, Shaped>,
    shaped_searched: Searched,
    /// How a font kerns a character with a space, by a hash of both
    /// (`before_space` of the layout).
    pub(crate) ends: FxHashMap<u64, f64>,
}

/// Documents [`FontSystem::shaped`] keeps before it starts over. (With large ones
/// it keeps less: [`cache_memory`].)
const SHAPED_LIMIT: usize = 1024;

/// A document, shaped.
struct Shaped {
    doc: bae_model::TextDocument,
    individual_chars: bool,
    layout: crate::TextLayout,
    kept: Kept,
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
        instance: None,
    }
}

/// Whether every face of the font file `data` has the sizes it is laid out
/// with: the units of its em, its horizontal metrics.
fn usable(data: &[u8]) -> bool {
    use skrifa::raw::{FileRef, TableProvider};
    let fonts: Vec<_> = match FileRef::new(data) {
        Ok(FileRef::Font(font)) => vec![Ok(font)],
        Ok(FileRef::Collection(fonts)) => fonts.iter().collect(),
        Err(_) => return false,
    };
    !fonts.is_empty()
        && fonts.into_iter().all(|font| {
            font.is_ok_and(|font| {
                let em = font.head().map(|head| head.units_per_em());
                em.is_ok_and(|em| (16..=16384).contains(&em))
                    && font.hhea().is_ok()
                    && font.hmtx().is_ok()
            })
        })
}

/// The faces of `info`, whose file is `data`: the named instances of a
/// variable font, else the one it is.
fn faces_of(family: &str, info: &fontique::FontInfo, data: &[u8]) -> Vec<FontFace> {
    let Some(own) = postscript_name(data, info.index()) else {
        return Vec::new();
    };
    let instances = skrifa::FontRef::from_index(data, info.index())
        .map(|font| instances::named(&font, &own))
        .unwrap_or_default();
    if instances.is_empty() {
        return vec![face_of(family, info, own)];
    }
    let of = |i| instance_of(family, info, &own, i);
    instances.into_iter().map(of).collect()
}

fn instance_of(
    family: &str,
    info: &fontique::FontInfo,
    own: &str,
    instance: instances::Instance,
) -> FontFace {
    FontFace {
        instance: Some(FontInstance {
            font: own.to_owned(),
            style: instance.style,
            variation: instance.variation,
            prefix: instance.prefix,
        }),
        ..face_of(family, info, instance.postscript_name)
    }
}

fn axes_of(font: &skrifa::FontRef<'_>) -> Vec<FontAxis> {
    font.axes()
        .iter()
        .map(|a| {
            let tag = a.tag().to_string();
            let name = font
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
        .collect()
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

/// Whether the glyphs of the `CFF ` table `cff` are listed by character ID: its
/// top dictionary begins with the collection they are of (operator 12 30).
fn by_character_id(cff: &[u8]) -> Option<bool> {
    /// Where the list at `at` ends, and its first entry.
    fn list(cff: &[u8], at: usize) -> Option<(usize, &[u8])> {
        let count = usize::from(u16::from_be_bytes(cff.get(at..at + 2)?.try_into().ok()?));
        if count == 0 {
            return Some((at + 2, &[]));
        }
        let size = usize::from(*cff.get(at + 2)?);
        let offset = |i: usize| -> Option<usize> {
            let bytes = cff.get(at + 3 + i * size..at + 3 + (i + 1) * size)?;
            Some(bytes.iter().fold(0, |n, b| n << 8 | usize::from(*b)))
        };
        let data = at + 2 + (count + 1) * size;
        let first = cff.get(data + offset(0)?..data + offset(1)?)?;
        Some((data + offset(count)?, first))
    }
    let (after_names, _) = list(cff, usize::from(*cff.get(2)?))?;
    let (_, top) = list(cff, after_names)?;
    Some(top.windows(2).any(|w| w == [12, 30]))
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

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

impl FontSystem {
    /// System fonts, CJK fallback for [`DEFAULT_LOCALE`].
    pub fn new() -> Self {
        let scans = SYSTEM_SCANS.load(Ordering::Acquire);
        let collection = SYSTEM_SCAN.lock().clone().unwrap_or_else(listed_fonts);
        Self {
            system_scan: Some(scans),
            ..Self::with_collection(collection)
        }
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
            own: FxHashMap::default(),
            files: FxHashMap::default(),
            added: Vec::new(),
            added_names: None,
            project_fonts: 0,
            substitutes: FxHashMap::default(),
            system_scan: None,
            shaped: FxHashMap::default(),
            shaped_searched: Searched::default(),
            ends: FxHashMap::default(),
        }
    }

    /// Takes a newer scan of the installed fonts, then registers the project
    /// fonts it does not have yet.
    fn sync_fonts(&mut self) {
        let scans = SYSTEM_SCANS.load(Ordering::Acquire);
        if self.system_scan.is_some_and(|s| s != scans)
            && let Some(scan) = SYSTEM_SCAN.lock().clone()
        {
            self.fcx.collection = scan;
            self.system_scan = Some(scans);
            self.project_fonts = 0;
            self.resolved.clear();
            self.own.clear();
            self.files.clear();
            self.added.clear();
            self.added_names = None;
            self.substitutes.clear();
            self.shaped.clear();
        }
        if PROJECT_FONT_COUNT.load(Ordering::Acquire) == self.project_fonts {
            return;
        }
        let fonts: Vec<_> = PROJECT_FONTS.lock()[self.project_fonts..].to_vec();
        self.project_fonts += fonts.len();
        for data in fonts {
            self.add(data);
        }
        self.resolved.clear();
        self.own.clear();
        self.files.clear();
        self.substitutes.clear();
        self.shaped.clear();
    }

    /// [`crate::layout::shape_text`] of `doc`, kept: animated text, whose
    /// animators change every frame and its document not, is shaped once
    /// instead of every frame. Shaping reads nothing but the document, the
    /// fonts and the locale, and a change of those drops what is kept.
    pub(crate) fn shaped(
        &mut self,
        doc: &bae_model::TextDocument,
        individual_chars: bool,
    ) -> crate::TextLayout {
        use std::hash::{Hash, Hasher};
        self.sync_fonts();
        let mut h = rustc_hash::FxHasher::default();
        doc.text.hash(&mut h);
        doc.style.font.hash(&mut h);
        individual_chars.hash(&mut h);
        // Documents of the same text and font follow each other.
        let same = |s: &Shaped| s.individual_chars == individual_chars && s.doc == *doc;
        let key = (0..)
            .map(|n| h.finish().wrapping_add(n))
            .find(|key| self.shaped.get(key).is_none_or(same))
            .expect("not all numbers are taken");
        if let Some(shaped) = self.shaped.get_mut(&key) {
            shaped.kept.touch();
            return shaped.layout.clone();
        }
        let layout = crate::layout::shape_text(self, doc, individual_chars);
        if self.shaped.len() >= SHAPED_LIMIT {
            self.shaped.clear();
        }
        let bytes = layout.bytes() + doc.text.len() as u64;
        let searched = &mut self.shaped_searched;
        cache_memory::make_room(&mut self.shaped, searched, bytes, |shaped| &shaped.kept);
        let shaped = Shaped {
            doc: doc.clone(),
            individual_chars,
            layout: layout.clone(),
            kept: Kept::new(bytes),
        };
        self.shaped.insert(key, shaped);
        layout
    }

    /// The family that draws `ch` in place of a missing font: the system's
    /// sans serif or its fallback for the character's script and the locale,
    /// its emoji, else any font that has the glyph (AE draws missing fonts with a
    /// substitute and keeps the font's name).
    pub(crate) fn substitute(&mut self, ch: char) -> Option<&str> {
        if !self.substitutes.contains_key(&ch) {
            use fontique::{FallbackKey, GenericFamily, Query, QueryStatus};
            use icu_properties::{CodePointMapData, PropertyNamesShort, props::Script};
            let script = CodePointMapData::<Script>::new().get(ch);
            let tag = PropertyNamesShort::<Script>::new()
                .get(script)
                .and_then(|name| name.as_bytes().try_into().ok())
                .unwrap_or(*b"Zyyy");
            let locale = fontique::Language::parse(&self.locale).ok();
            let key = FallbackKey::new(fontique::Script::from_bytes(tag), locale.as_ref());
            let has_glyph = |query: &mut Query<'_>| {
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
            let fcx = &mut self.fcx;
            let mut query = fcx.collection.query(&mut fcx.source_cache);
            query.set_families([GenericFamily::SansSerif]);
            query.set_fallbacks(key);
            let native = has_glyph(&mut query);
            drop(query);
            // The system's emoji before any font that has some of them.
            let emoji = native.or_else(|| {
                let mut query = fcx.collection.query(&mut fcx.source_cache);
                query.set_families([GenericFamily::Emoji]);
                has_glyph(&mut query)
            });
            let family = emoji.or_else(|| {
                let all: Vec<_> = fcx.collection.family_ids().collect();
                let mut query = fcx.collection.query(&mut fcx.source_cache);
                query.set_families(all);
                has_glyph(&mut query)
            });
            let name = family
                .and_then(|id| fcx.collection.family_name(id))
                .map(str::to_owned);
            self.substitutes.insert(ch, name);
        }
        self.substitutes[&ch].as_deref()
    }

    /// The locale used to pick fallback fonts (BCP 47, e.g. `zh-Hans`, `zh-Hant`, `ja`).
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Changes the fallback locale.
    pub fn set_locale(&mut self, locale: &str) {
        self.locale = locale.to_owned();
        self.substitutes.clear();
        self.shaped.clear();
    }

    fn add(&mut self, font: Blob<u8>) -> Vec<(fontique::FamilyId, Vec<fontique::FontInfo>)> {
        let registered = self.fcx.collection.register_fonts(font, None);
        for (family, _) in &registered {
            if let Some(family) = self.fcx.collection.family(*family) {
                self.added.push(family.name().to_owned());
            }
        }
        self.added_names = None;
        registered
    }

    /// Adds font files (TTF/OTF/TTC data); returns the faces they contain.
    pub fn register_font_data(&mut self, data: Vec<u8>) -> Vec<FontFace> {
        // A damaged file is not a font: without its sizes every advance would
        // be infinite.
        if !usable(&data) {
            return Vec::new();
        }
        let registered = self.add(Blob::new(Arc::new(data)));
        self.resolved.clear();
        self.own.clear();
        self.files.clear();
        self.substitutes.clear();
        self.shaped.clear();
        let mut out = Vec::new();
        for (family_id, _) in registered {
            let Some(family) = self.fcx.collection.family(family_id) else {
                continue;
            };
            for info in family.fonts() {
                let Some(data) = info.load(Some(&mut self.fcx.source_cache)) else {
                    continue;
                };
                for face in faces_of(family.name(), info, data.as_ref()) {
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
        if self.system_scan.is_some() && !LATER.load(Ordering::Acquire) {
            find_unlisted_fonts();
        }
        self.sync_fonts();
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
        self.sync_fonts();
        self.faces_known(family)
    }

    fn faces_known(&mut self, family: &str) -> Vec<FontFace> {
        let Some(info) = self.fcx.collection.family_by_name(family) else {
            return Vec::new();
        };
        // Fonts of one style each before a variable font's instances: of two
        // with one name, AE has the former.
        let mut out: Vec<FontFace> = Vec::new();
        let (single, variable): (Vec<_>, Vec<_>) =
            info.fonts().iter().partition(|f| f.axes().is_empty());
        for font in single.into_iter().chain(variable) {
            let Some(data) = font.load(Some(&mut self.fcx.source_cache)) else {
                continue;
            };
            for face in faces_of(info.name(), font, data.as_ref()) {
                let there = |o: &FontFace| o.postscript_name == face.postscript_name;
                if face.instance.is_none() || !out.iter().any(there) {
                    out.push(face);
                }
            }
        }
        out
    }

    /// Resolves a stored font name (PostScript name, as AE stores it, or a family
    /// name) to an installed face. Results are cached.
    pub fn resolve(&mut self, name: &str) -> FontMatch {
        self.sync_fonts();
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
            let data = font.load(Some(&mut self.fcx.source_cache));
            let faces = data.map(|d| faces_of(info.name(), font, d.as_ref()));
            // A variable font's own name is among its instances'.
            let own =
                |f: &FontFace| (f.instance.as_ref()).is_none_or(|i| i.font == f.postscript_name);
            let face = faces.unwrap_or_default().into_iter().find(own);
            return FontMatch::Found(
                face.unwrap_or_else(|| face_of(info.name(), font, name.to_owned())),
            );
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
        // 3. A font whose file the system does not list: only now it matters whether there is
        //    one, and a text is not drawn with another font before that is known.
        if let Some(scan) = self.system_scan {
            if !is_known() {
                return FontMatch::Missing;
            }
            find_unlisted_fonts();
            if SYSTEM_SCANS.load(Ordering::Acquire) != scan {
                self.sync_fonts();
                return self.resolve_uncached(name);
            }
            let other = OTHER_NAMES.lock().clone();
            let family = other.as_ref().and_then(|n| n.get(&wanted));
            if let Some(family) = family.filter(|f| f.to_lowercase() != wanted) {
                return self.resolve_uncached(family);
            }
        }
        // 4. Every face: of the fonts added here, then of those installed.
        if self.added_names.is_none() {
            let added = self.added.clone();
            self.added_names = Some(self.names_of(added));
        }
        if let Some(face) = self.added_names.as_ref().and_then(|n| n.get(&wanted)) {
            return FontMatch::Found(face.clone());
        }
        if let Some(scan) = self.system_scan
            && let Some(face) = installed_names(scan).get(&wanted)
        {
            return FontMatch::Found(face.clone());
        }
        // 5. A variable font whose axes somebody set.
        self.set_by_hand(name)
            .map_or(FontMatch::Missing, FontMatch::Found)
    }

    /// The name that the variable font `name` has at `values` on its axes, given in the font's
    /// order, as After Effects names it. `None`: it is not installed, or has other axes.
    pub fn name_on_axes(&mut self, name: &str, values: &[f32]) -> Option<String> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return None;
        };
        let (font, data) = self.file_of(&face)?;
        let file = skrifa::FontRef::from_index(data.as_ref(), font.index()).ok()?;
        let own = postscript_name(data.as_ref(), font.index())?;
        instances::name_at(&file, &own, values)
    }

    /// The face of the variable font `name` gives the axes of.
    fn set_by_hand(&mut self, name: &str) -> Option<FontFace> {
        name.split_once('_')?;
        let ids: Vec<_> = self.fcx.collection.family_ids().collect();
        ids.into_iter().find_map(|id| {
            let info = self.fcx.collection.family(id)?;
            let fonts = info.fonts().iter().filter(|f| !f.axes().is_empty());
            fonts.into_iter().find_map(|font| {
                let data = font.load(Some(&mut self.fcx.source_cache))?;
                let own = postscript_name(data.as_ref(), font.index())?;
                let file = skrifa::FontRef::from_index(data.as_ref(), font.index()).ok()?;
                let instance = instances::by_axes(&file, name)?;
                Some(instance_of(info.name(), font, &own, instance))
            })
        })
    }

    /// The file `face` is in.
    fn file_of(&mut self, face: &FontFace) -> Option<(fontique::FontInfo, Blob<u8>)> {
        let own = (face.instance.as_ref()).map_or(&face.postscript_name, |i| &i.font);
        let info = self.fcx.collection.family_by_name(&face.family)?;
        info.fonts().iter().find_map(|font| {
            if font.axes().is_empty() != face.instance.is_none() {
                return None;
            }
            let data = font.load(Some(&mut self.fcx.source_cache))?;
            let name = postscript_name(data.as_ref(), font.index())?;
            (name == *own).then(|| (font.clone(), data))
        })
    }

    /// The PostScript name of the installed face `name` stands for: `name`
    /// itself when a face has it, a family's regular face for the family's
    /// name (`Arial` is `ArialMT`). It is what a `TextDocument` stores, and
    /// the only name After Effects finds a font by. `None`: not installed.
    pub fn postscript_name(&mut self, name: &str) -> Option<String> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return None;
        };
        // A face can have the name of its family without being its regular one.
        let itself = face.postscript_name != name
            && (self.faces(&face.family).iter()).any(|f| f.postscript_name == name);
        Some(if itself {
            name.to_owned()
        } else {
            face.postscript_name
        })
    }

    /// The file of the installed face `name` resolves to and its index in a
    /// collection (packaging embeds it); `None` when it is missing or not
    /// from a file (registered data).
    pub fn font_file(&mut self, name: &str) -> Option<(PathBuf, u32)> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return None;
        };
        let (font, _) = self.file_of(&face)?;
        match &font.source().kind {
            SourceKind::Path(path) => Some((path.to_path_buf(), font.index())),
            SourceKind::Memory(_) => None,
        }
    }

    /// What the face `name` resolves to has of its own. Asked for every small
    /// letter: the answer is kept.
    pub(crate) fn own_glyphs(&mut self, name: &str) -> OwnGlyphs {
        self.sync_fonts();
        if let Some(known) = self.own.get(name) {
            return *known;
        }
        let known = self.reads_own_glyphs(name);
        self.own.insert(name.to_owned(), known);
        known
    }

    fn reads_own_glyphs(&mut self, name: &str) -> OwnGlyphs {
        use skrifa::{MetadataProvider, raw::TableProvider};
        let FontMatch::Found(face) = self.resolve(name) else {
            return OwnGlyphs::default();
        };
        let Some((font, data)) = self.file_of(&face) else {
            return OwnGlyphs::default();
        };
        let font = skrifa::FontRef::from_index(data.as_ref(), font.index()).ok();
        let gsub = font.as_ref().and_then(|f| f.gsub().ok());
        let features = gsub.as_ref().and_then(|g| g.feature_list().ok());
        OwnGlyphs {
            small_caps: features.is_some_and(|f| {
                let mut tags = f.feature_records().iter().map(|r| r.feature_tag());
                tags.any(|tag| tag == skrifa::Tag::new(b"smcp"))
            }),
            hindi_digits: font
                .as_ref()
                .is_some_and(|f| f.charmap().map('\u{660}').is_some()),
            farsi_digits: font.is_some_and(|f| f.charmap().map('\u{6f0}').is_some()),
        }
    }

    /// The script and the kind of outlines After Effects keeps with the name
    /// of the installed font `name` in a text; it finds the font only by all
    /// three. Measured in 26.2.1 with 330 fonts of macOS and Adobe. Scripts: 0
    /// Latin and all not told apart here, 1 Japanese, 2 traditional and 3
    /// simplified Chinese, 4 Korean, 37 emoji. Outlines: 0 `CFF`, 1 TrueType, 2
    /// `CFF` by character ID, and what else there is.
    pub fn cool_type(&mut self, name: &str) -> Option<[u8; 2]> {
        use skrifa::raw::TableProvider;
        if name == crate::named::EMOJI {
            return Some([37, 0]);
        }
        let font = self.font(name)?;
        let map = font.charmap();
        let has = |ch: char| map.map(ch).is_some_and(|g| g.to_u32() != 0);
        let samples = ['の', '的', '한', '的', '한'];
        let pages = match font.os2() {
            Ok(os2) => os2.ul_code_page_range_1().unwrap_or_default() >> 17,
            // As old Macintosh fonts are.
            Err(_) => 0b110,
        };
        let [ja, zh, ko, zh_hant, johab] =
            std::array::from_fn(|i| pages >> i & 1 == 1 && has(samples[i]));
        let named = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
        let script = if !(ja || zh || ko || zh_hant || johab) {
            0
        } else if named(&["TC", "HK", "MO-"]) {
            2
        } else if named(&["SC", "GB"]) {
            3
        } else if ko || johab {
            4
        } else if zh_hant {
            2
        } else if zh {
            3
        } else {
            1
        };
        let cff = font.table_data(skrifa::Tag::new(b"CFF "));
        let kind = if font.table_data(skrifa::Tag::new(b"glyf")).is_some() {
            1
        } else if cff.is_some_and(|t| !by_character_id(t.as_bytes()).unwrap_or(true)) {
            0
        } else {
            2
        };
        Some([script, kind])
    }

    /// The value of each axis the installed font `name` has; empty for one
    /// without axes.
    pub fn design_vector(&mut self, name: &str) -> Vec<f32> {
        match self.resolve(name) {
            FontMatch::Found(FontFace {
                instance: Some(i), ..
            }) => i.variation.iter().map(|(_, value)| *value).collect(),
            _ => Vec::new(),
        }
    }

    /// The characters the installed font `name` has a glyph for that is seen,
    /// by their numbers (none when it is not installed).
    pub fn characters(&mut self, name: &str) -> Vec<char> {
        let Some(font) = self.font(name) else {
            return Vec::new();
        };
        let all = font.charmap().mappings();
        let all = all.filter(|(_, glyph)| glyph.to_u32() != 0);
        let mut all: Vec<char> = all
            .filter_map(|(number, _)| char::from_u32(number))
            .filter(|c| !crate::named::draws_nothing(*c) && !c.is_control())
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The indices in `chars` of the characters the installed font `name` has
    /// no glyph for (none when it is not installed), but for those that draw
    /// nothing in any font.
    pub(crate) fn without_glyph(&mut self, name: &str, chars: &[char]) -> Vec<usize> {
        let Some(font) = self.font(name) else {
            return Vec::new();
        };
        let map = font.charmap();
        let lacks = |ch: char| map.map(ch).is_none_or(|g| g.to_u32() == 0);
        (chars.iter().enumerate())
            .filter(|(_, ch)| !crate::named::draws_nothing(**ch) && lacks(**ch))
            .map(|(i, _)| i)
            .collect()
    }

    /// The installed font `name`.
    fn font(&mut self, name: &str) -> Option<skrifa::FontRef<'_>> {
        self.sync_fonts();
        if !self.files.contains_key(name) {
            let file = self.reads_file(name);
            self.files.insert(name.to_owned(), file);
        }
        let (data, index) = self.files[name].as_ref()?;
        skrifa::FontRef::from_index(data.as_ref(), *index).ok()
    }

    fn reads_file(&mut self, name: &str) -> Option<(Blob<u8>, u32)> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return None;
        };
        let (font, data) = self.file_of(&face)?;
        Some((data, font.index()))
    }

    /// The variation axes of the face `name` resolves to (Animate Text >
    /// Variable Font Axes); empty for a static or missing font.
    pub fn axes(&mut self, name: &str) -> Vec<FontAxis> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return Vec::new();
        };
        let Some((font, data)) = self.file_of(&face) else {
            return Vec::new();
        };
        let Ok(f) = skrifa::FontRef::from_index(data.as_ref(), font.index()) else {
            return Vec::new();
        };
        axes_of(&f)
    }

    /// The faces of `families`. (Of two with one name, the first.)
    fn names_of(&mut self, families: Vec<String>) -> Names {
        let mut names = Names::default();
        for family in families {
            for face in self.faces_known(&family) {
                names
                    .entry(face.postscript_name.to_lowercase())
                    .or_insert(face);
            }
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fonts go by names that are not their families', and those are read once for all.
    #[test]
    fn installed_fonts_are_found_by_the_names_in_their_files() {
        assert!(read_font_names() > 0);
        let names = installed_names(0);
        let mut fonts = FontSystem::new();
        for (name, face) in names.iter().take(25) {
            let found = fonts.resolve(name);
            assert!(matches!(found, FontMatch::Found(_)), "{name}: {face:?}");
        }
        assert_eq!(fonts.resolve("NoSuchFont-Regular"), FontMatch::Missing);
        let mut sandboxed = FontSystem::without_system_fonts();
        let (name, _) = names.iter().next().unwrap();
        assert_eq!(sandboxed.resolve(name), FontMatch::Missing);
    }

    /// After the OS said the fonts changed, a font system already in use
    /// takes the new scan the next time it resolves a font (and forgets what
    /// it resolved); one without system fonts stays as it is.
    #[test]
    fn a_rescan_reaches_font_systems_in_use() {
        let mut fonts = FontSystem::new();
        let mut sandboxed = FontSystem::without_system_fonts();
        fonts.resolve("ArialMT");
        let before = fonts.system_scan;
        let (done, scanned) = std::sync::mpsc::channel();
        reload_system_fonts(move || done.send(()).unwrap());
        scanned
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap();
        fonts.resolve("ArialMT");
        assert_ne!(fonts.system_scan, before);
        assert_eq!(
            fonts.system_scan,
            Some(SYSTEM_SCANS.load(Ordering::Acquire))
        );
        assert_eq!(fonts.resolved.len(), 1, "resolved again after the swap");
        sandboxed.resolve("ArialMT");
        assert_eq!(sandboxed.system_scan, None);
    }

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

    /// Every installed family's name, in Chinese too, gives the PostScript
    /// name of one of its faces, which stands for itself: After Effects finds
    /// fonts by nothing else.
    #[test]
    fn a_familys_name_becomes_a_postscript_name() {
        let mut fs = FontSystem::new();
        assert_eq!(fs.postscript_name("No Such Font 26"), None);
        let families = fs.families();
        for (name, postscript) in [
            ("Arial", "ArialMT"),
            ("Times New Roman", "TimesNewRomanPSMT"),
            ("Helvetica Neue", "HelveticaNeue"),
            ("PingFang SC", "PingFangSC-Regular"),
            ("Songti SC", "STSongti-SC-Regular"),
            ("Microsoft YaHei", "MicrosoftYaHei"),
            ("SimSun", "SimSun"),
        ] {
            if families.iter().any(|f| f == name) {
                assert_eq!(fs.postscript_name(name).as_deref(), Some(postscript));
                if let Some(chinese) = fs.chinese_family_name(name) {
                    let got = fs.postscript_name(&chinese);
                    assert_eq!(got.as_deref(), Some(postscript), "{chinese}");
                }
            }
        }
        for family in families {
            let faces = fs.faces(&family);
            let Some(name) = fs.postscript_name(&family).filter(|_| !faces.is_empty()) else {
                continue;
            };
            assert!(faces.iter().any(|f| f.postscript_name == name), "{family}");
            for face in &faces {
                let name = &face.postscript_name;
                assert_eq!(fs.postscript_name(name).as_ref(), Some(name), "{family}");
            }
        }
    }

    /// As After Effects 26.2.1 has them in its files.
    #[test]
    fn fonts_have_after_effects_script_and_outlines() {
        let mut fs = FontSystem::new();
        assert_eq!(fs.cool_type("No Such Font 26"), None);
        for (name, record) in [
            ("ArialMT", [0, 1]),
            ("BrushScriptMT", [0, 1]),
            ("KohinoorBangla-Light", [0, 0]),
            ("HiraginoSans-W3", [1, 2]),
            ("HiraginoSansGB-W3", [3, 2]),
            ("PingFangTC-Regular", [2, 2]),
            ("PingFangSC-Regular", [3, 2]),
            ("PingFangSC-Medium", [3, 2]),
            ("STHeitiTC-Light", [2, 1]),
            ("STHeitiSC-Light", [3, 1]),
            ("STSong", [3, 1]),
            ("AppleGothic", [4, 1]),
            ("AppleSDGothicNeo-Regular", [4, 2]),
            ("ArialUnicodeMS", [4, 1]),
            ("EmojiOneColor", [37, 0]),
            // By the same rule; not measured on Windows.
            ("MicrosoftYaHei", [3, 1]),
            ("MicrosoftJhengHeiRegular", [2, 1]),
            ("MalgunGothic", [4, 1]),
            ("MS-Gothic", [1, 1]),
        ] {
            if let Some(got) = fs.cool_type(name) {
                assert_eq!(got, record, "{name}");
            }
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

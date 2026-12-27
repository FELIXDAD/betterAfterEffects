//! Packing a project with its assets (ARCHITECTURE §16):
//!
//! - [`pack`] writes a single-file `.baez`: project data deflated, every asset
//!   file stored uncompressed under `assets/` (zip64 for large media);
//! - [`collect_files`] writes a `.bae` with the footage in a folder next to
//!   it (AE *Collect Files*);
//! - [`scan`] reports what either would do without writing anything;
//! - [`unpack`] turns a `.baez` back into a `.bae` and its footage.
//!
//! The source project and its asset files are only read. The package gets a copy
//! of the project whose asset references point into the package
//! (`file:relative = assets/…`); of the original only the file's name, size,
//! modification time and hash stay. The copy is the project as it is now, in
//! new documents ([`Stage::without_history`]): it goes to other people, and
//! neither the edit history nor any path of this computer (user and folder
//! names) goes with it.
//!
//! With [`PackOptions::trim`], movies and image sequences are packed as the part
//! the project uses (`crate::usage`): sequences keep only those frame files,
//! movies are cut by a [`ClipTrimmer`]. A trimmed asset's reference gets the
//! clip's fingerprint and `trim_start`, the footage time of its first frame, so
//! layers show the same frames without any change to their timing.

use bae_model::ColdSort as _;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use bae_blocks::Blocks;
use bae_model::asset::{is_absolute, name_of, to_slash};
use bae_model::{
    AssetFile, AuthorId, BaezAsset, Command as _, CommandRegistry, OpenOptions, PrimPath, PrimTree,
    Project, ProjectManifest, Stage, Sublayer, Time, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::collect::{AssetEntry, AssetKind, CollectOptions, Inventory, collect};
use crate::commands::{SetAssetFiles, write_stored_file};
use crate::container::{ASSETS_DIR, PackageReader};
use crate::error::{PackageError, io_err};
use crate::fonts::{self, Embedding, FONTS_DIR, FontFinder, installed_font_finder};
use crate::report::{
    AssetReport, AssetStatus, FontReport, FontStatus, PackageReport, PackageStats, ReportKind,
    TrimReport, Warning, WarningCode,
};
use crate::resolve::{AssetLocation, AssetLocator, FileSource, Relink, is_baez};
use crate::sequence;
use crate::trim::{ClipTrimRequest, ClipTrimmer, installed_clip_trimmer};
use crate::usage::{Usage, asset_usage};

/// Key of the packaging note in a packaged project's `project.json`.
pub const MANIFEST_KEY: &str = "package";

/// Progress while packing: files done, files in all, the file at hand
/// (`assets/…`).
pub type ProgressFn<'a> = &'a (dyn Fn(usize, usize, &str) + Sync);

/// The project to pack.
#[derive(Clone, Copy)]
pub struct PackSource<'a> {
    pub stage: &'a Stage,
    /// Manifest to carry over (path mappings, unknown fields); `None`: a default one.
    pub manifest: Option<&'a ProjectManifest>,
    /// Where the project is (`.bae` directory or `.baez` file); relative asset
    /// paths resolve against it, embedded assets of a `.baez` are read from it.
    /// `None` for an unsaved project.
    pub location: Option<&'a Path>,
    /// The pixels of its photo documents, if the project is open: some may not be in its file yet.
    /// `None`: they are read from the file.
    pub blocks: Option<&'a Blocks>,
    /// Cuts movies when [`PackOptions::trim`] is set; `None`: the installed one
    /// ([`crate::install_clip_trimmer`]).
    pub trimmer: Option<&'a dyn ClipTrimmer>,
    /// Finds installed fonts' files; `None`: the installed one
    /// ([`crate::install_font_finder`]).
    pub font_finder: Option<&'a dyn FontFinder>,
    /// Called as files are cut and copied.
    pub progress: Option<ProgressFn<'a>>,
    /// Set to stop: the output is removed and [`PackageError::Cancelled`]
    /// returned.
    pub cancel: Option<&'a std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for PackSource<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackSource")
            .field("location", &self.location)
            .field("trimmer", &self.trimmer)
            .finish_non_exhaustive()
    }
}

impl<'a> PackSource<'a> {
    pub fn project(project: &'a Project) -> Self {
        PackSource {
            stage: &project.stage,
            manifest: Some(&project.manifest),
            location: project.location(),
            blocks: None,
            trimmer: None,
            font_finder: None,
            progress: None,
            cancel: None,
        }
    }

    pub fn stage(stage: &'a Stage, location: Option<&'a Path>) -> Self {
        PackSource {
            stage,
            manifest: None,
            location,
            blocks: None,
            trimmer: None,
            font_finder: None,
            progress: None,
            cancel: None,
        }
    }

    /// Take the pixels of photo documents from there.
    #[must_use]
    pub fn with_blocks(mut self, blocks: Option<&'a Blocks>) -> Self {
        self.blocks = blocks;
        self
    }

    /// The pixels that `project`, a copy of this one, needs, in a file in `staging`; and the files
    /// its documents were opened from.
    fn blocks_of(
        &self,
        project: &Project,
        staging: &StagingDir,
        warnings: &mut Vec<Warning>,
    ) -> Result<Vec<BaezAsset>, PackageError> {
        let needed = bae_blocks::needed(&project.stage);
        let originals = bae_blocks::originals_in(&project.stage, false);
        if needed.is_empty() && originals.is_empty() {
            return Ok(Vec::new());
        }
        let folder = staging.path()?;
        let to = folder.join("pixels");
        let from_file;
        let blocks = match self.blocks {
            Some(blocks) => blocks,
            None => {
                from_file = Blocks::new(&folder.join("blocks"), self.location);
                &from_file
            }
        };
        let copy = blocks.for_copy(needed, &to).map_err(io_err(&to))?;
        let places = bae_blocks::places_of(&project.stage, &copy.missing);
        if !places.is_empty() {
            let mut layers: Vec<&str> = places.iter().map(|(path, ..)| path.as_str()).collect();
            layers.dedup();
            warnings.push(Warning::new(
                WarningCode::MissingPixels,
                format!(
                    "{} tile(s) could not be found and are not in the package: {}",
                    places.len(),
                    layers.join(", ")
                ),
            ));
        }
        let mut files = copy.embed;
        let copy = (blocks.originals().for_copy(&originals)).map_err(io_err(&to))?;
        if !copy.missing.is_empty() {
            warnings.push(Warning::new(
                WarningCode::MissingOriginals,
                format!(
                    "{} original file(s) of documents could not be found and are not in the \
                     package: {}",
                    copy.missing.len(),
                    copy.missing.join(", ")
                ),
            ));
        }
        files.extend(copy.embed);
        Ok(files)
    }

    /// Cut movies with `trimmer` instead of the installed one.
    #[must_use]
    pub fn with_trimmer(mut self, trimmer: &'a dyn ClipTrimmer) -> Self {
        self.trimmer = Some(trimmer);
        self
    }

    /// Find fonts with `finder` instead of the installed one.
    #[must_use]
    pub fn with_font_finder(mut self, finder: &'a dyn FontFinder) -> Self {
        self.font_finder = Some(finder);
        self
    }

    /// Report progress to `progress` and stop when `cancel` is set.
    #[must_use]
    pub fn with_progress(
        mut self,
        progress: ProgressFn<'a>,
        cancel: &'a std::sync::atomic::AtomicBool,
    ) -> Self {
        self.progress = Some(progress);
        self.cancel = Some(cancel);
        self
    }

    fn check(&self) -> Result<(), PackageError> {
        match self.cancel {
            Some(c) if c.load(std::sync::atomic::Ordering::Acquire) => Err(PackageError::Cancelled),
            _ => Ok(()),
        }
    }

    fn report(&self, done: usize, total: usize, file: &str) {
        if let Some(progress) = self.progress {
            progress(done, total, file);
        }
    }
}

/// The `project.json` of the project at `location` (`.bae` folder or `.baez`
/// file), if it can be read. The packing commands only see the stage; this
/// carries the manifest's other fields (path mappings, the desktop app's saved
/// view, fields newer builds added) into the package.
pub fn read_manifest(location: &Path) -> Option<ProjectManifest> {
    let bytes = if location.is_dir() {
        fs::read(location.join("project.json")).ok()?
    } else {
        let file = fs::File::open(location).ok()?;
        let mut zip = bae_model::project::project_zip(&file, location).ok()?;
        let mut entry = zip.by_name("project.json").ok()?;
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut buf).ok()?;
        buf
    };
    bae_model::project::parse_manifest(&bytes).ok()
}

/// Fonts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FontPolicy {
    /// Record font names only; the receiver needs them installed (or gets a
    /// fallback font).
    #[default]
    Record,
    /// Also pack the font files, into `fonts/`, when their license allows it
    /// (`OS/2.fsType` installable or editable) and they are not the operating
    /// system's (see [`crate::fonts`]).
    Embed,
}

/// How trimmed clips are produced (mirrors `bae_media::TrimMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum TrimMode {
    /// Copy compressed samples on GOP boundaries (widening to the nearest
    /// keyframes) when possible, otherwise re-encode.
    #[default]
    PreferPassthrough,
    /// Always copy compressed samples.
    Passthrough,
    /// Re-encode exactly the used frames.
    Reencode,
}

/// Video trimming: pack only the part of each movie and image sequence the
/// project uses (Premiere's *Consolidate and Transcode* with handles). Footage
/// the usage cannot be followed for (see `crate::usage`) is packed whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrimOptions {
    /// Extra source time kept before and after the used range.
    #[serde(default)]
    pub handles: Time,
    /// Extra frames (of each footage item's own frame rate) kept before and
    /// after the used range, on top of `handles` (Premiere's *Include Handles*).
    #[serde(default)]
    pub handle_frames: u32,
    #[serde(default)]
    pub mode: TrimMode,
    /// Codec when re-encoding (e.g. `prores_422_hq`); `None`: an intermediate
    /// codec chosen by the trimmer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
}

/// Packing options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackOptions {
    /// Pack for these comps (and what they use, recursively); empty: the whole
    /// project.
    #[serde(default)]
    pub roots: Vec<PrimPath>,
    /// Also pack assets nothing in scope uses. Default true; when false they keep
    /// only the name of their file.
    #[serde(default = "yes")]
    pub include_unused: bool,
    /// Pack no asset files at all, only the project (AE *Collect Source Files:
    /// None (Project Only)*); every reference keeps pointing outside.
    #[serde(default)]
    pub project_only: bool,
    /// AE *Reduce Project*: the packaged project keeps only the comps in scope
    /// (with `roots`: those and the comps they nest) and the footage they use;
    /// folders stay. Unused assets are not packed.
    #[serde(default)]
    pub reduce: bool,
    /// Fail instead of packing without missing assets.
    #[serde(default)]
    pub fail_on_missing: bool,
    /// Extra directories to search for missing files by name and fingerprint.
    #[serde(default)]
    pub search_dirs: Vec<PathBuf>,
    /// Path mappings used in addition to the project's.
    #[serde(default)]
    pub path_mappings: Vec<bae_model::PathMapping>,
    #[serde(default)]
    pub fonts: FontPolicy,
    /// Video trimming (see [`TrimOptions`]). `None`: whole files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<TrimOptions>,
}

fn yes() -> bool {
    true
}

impl Default for PackOptions {
    fn default() -> Self {
        PackOptions {
            roots: Vec::new(),
            include_unused: true,
            project_only: false,
            reduce: false,
            fail_on_missing: false,
            search_dirs: Vec::new(),
            path_mappings: Vec::new(),
            fonts: FontPolicy::Record,
            trim: None,
        }
    }
}

/// A file going into the package.
#[derive(Clone, Debug)]
pub(crate) struct PlannedFile {
    /// Entry / relative path, `assets/…`.
    pub(crate) name: String,
    pub(crate) source: FileSource,
    size: u64,
    /// Size before trimming.
    untrimmed: u64,
    /// A movie that will be cut: about how large the clip gets.
    expected: Option<u64>,
    /// A frame trimming left out.
    skip: bool,
    /// Already written at its place in the output folder (a clip cut there).
    in_place: bool,
}

/// How an asset was (or, for a scan, would be) trimmed.
#[derive(Clone, Copy, Debug)]
struct ItemTrim {
    start: Time,
    end: Time,
    /// `None`: planned only (a movie in a scan).
    passthrough: Option<bool>,
    source_bytes: u64,
}

impl ItemTrim {
    fn done(&self) -> bool {
        self.passthrough.is_some()
    }
}

#[derive(Debug)]
struct PlanItem {
    entry: AssetEntry,
    status: AssetStatus,
    location: AssetLocation,
    packaged_as: Option<String>,
    files: Vec<usize>,
    trim: Option<ItemTrim>,
}

/// A movie to cut when the package is written.
#[derive(Debug)]
struct MovieTrim {
    file: usize,
    items: Vec<usize>,
    start: Time,
    end: Time,
}

#[derive(Debug)]
pub(crate) struct Plan {
    locator: AssetLocator,
    pub(crate) inventory: Inventory,
    items: Vec<PlanItem>,
    pub(crate) files: Vec<PlannedFile>,
    names: Names,
    movies: Vec<MovieTrim>,
    /// One per `inventory.fonts`.
    pub(crate) fonts: Vec<PlannedFont>,
    warnings: Vec<Warning>,
}

/// What happens to a font.
#[derive(Clone, Debug)]
pub(crate) struct PlannedFont {
    pub(crate) status: FontStatus,
    embedding: Option<Embedding>,
    packaged_as: Option<String>,
}

impl Plan {
    /// Only the fonts in `inventory`, as [`FontPolicy::Embed`] packs them.
    /// `location`: the project's.
    pub(crate) fn fonts_only(
        finder: Option<&dyn FontFinder>,
        location: Option<&Path>,
        locator: AssetLocator,
        inventory: Inventory,
        names: Names,
    ) -> Self {
        let mut plan = Plan {
            locator,
            inventory,
            items: Vec::new(),
            files: Vec::new(),
            names,
            movies: Vec::new(),
            fonts: Vec::new(),
            warnings: Vec::new(),
        };
        let options = PackOptions {
            fonts: FontPolicy::Embed,
            ..PackOptions::default()
        };
        plan.plan_fonts(finder, location, &options);
        plan
    }

    fn build(source: &PackSource<'_>, options: &PackOptions) -> Result<Self, PackageError> {
        let mut mappings = source
            .manifest
            .map(|m| m.path_mappings.clone())
            .unwrap_or_default();
        mappings.extend(options.path_mappings.iter().cloned());
        let locator = AssetLocator::for_location(source.location, mappings)?
            .with_search_dirs(options.search_dirs.iter().cloned());
        let inventory = collect(
            source.stage,
            &CollectOptions {
                roots: options.roots.clone(),
            },
        );

        let mut names = Names::default();
        let mut files: Vec<PlannedFile> = Vec::new();
        let mut file_index: HashMap<String, usize> = HashMap::new();
        let mut items = Vec::with_capacity(inventory.assets.len());
        for entry in &inventory.assets {
            let mut item = PlanItem {
                entry: entry.clone(),
                status: AssetStatus::NoFile,
                location: AssetLocation::Missing,
                packaged_as: None,
                files: Vec::new(),
                trim: None,
            };
            let Some(file) = &entry.file else {
                items.push(item);
                continue;
            };
            if options.project_only
                || (!entry.is_used() && (!options.include_unused || options.reduce))
            {
                item.status = AssetStatus::Excluded;
                items.push(item);
                continue;
            }
            item.location = locator.locate(file);
            let sources = locator.files(entry, &item.location)?;
            if sources.is_empty() {
                item.status = AssetStatus::Missing;
                items.push(item);
                continue;
            }
            item.status = AssetStatus::Packed;
            let referenced = match &item.location {
                AssetLocation::File { path, .. } => FileSource::Disk(path.clone()).file_name(),
                AssetLocation::Packaged { entry } => {
                    FileSource::Packaged(entry.clone()).file_name()
                }
                AssetLocation::Missing => unreachable!("sources are empty when missing"),
            };
            let placed = if entry.kind == AssetKind::Sequence || sources.len() > 1 {
                names.place_folder(&referenced, &sources)
            } else {
                vec![names.place_file(&sources[0])]
            };
            for (src, (name, fresh)) in sources.iter().zip(&placed) {
                let index = if *fresh {
                    let size = locator.size(src);
                    files.push(PlannedFile {
                        name: name.clone(),
                        source: src.clone(),
                        size,
                        untrimmed: size,
                        expected: None,
                        skip: false,
                        in_place: false,
                    });
                    file_index.insert(name.clone(), files.len() - 1);
                    files.len() - 1
                } else {
                    file_index[name]
                };
                item.files.push(index);
            }
            item.packaged_as = Some(if entry.kind == AssetKind::Sequence {
                let first = &placed[0].0;
                let dir = first.rsplit_once('/').map_or(first.as_str(), |(d, _)| d);
                format!("{dir}/{}", sanitize(&referenced))
            } else {
                placed[0].0.clone()
            });
            items.push(item);
        }

        let mut plan = Plan {
            locator,
            inventory,
            items,
            files,
            names,
            movies: Vec::new(),
            fonts: Vec::new(),
            warnings: Vec::new(),
        };
        plan.plan_fonts(source.font_finder, source.location, options);
        plan.warn(options);
        if let Some(trim) = &options.trim {
            plan.plan_trims(source.stage, trim);
        }
        let missing: Vec<PrimPath> = plan
            .items
            .iter()
            .filter(|i| i.status == AssetStatus::Missing)
            .map(|i| i.entry.path.clone())
            .collect();
        if options.fail_on_missing && !missing.is_empty() {
            return Err(PackageError::MissingAssets(missing));
        }
        Ok(plan)
    }

    fn warn(&mut self, options: &PackOptions) {
        let missing = self
            .items
            .iter()
            .filter(|i| i.status == AssetStatus::Missing)
            .count();
        if missing > 0 {
            self.warnings.push(Warning::new(
                WarningCode::MissingAssets,
                format!("{missing} asset file(s) could not be found and are not in the package"),
            ));
        }
        let names = |keep: &dyn Fn(FontStatus) -> bool| -> Vec<&str> {
            self.inventory
                .fonts
                .iter()
                .zip(&self.fonts)
                .filter(|(_, p)| keep(p.status))
                .map(|(f, _)| f.name.as_str())
                .collect()
        };
        let missing = names(&|s| s == FontStatus::Missing).join(", ");
        let not_packed = names(&|s| s != FontStatus::Embedded && s != FontStatus::Missing);
        let message = match options.fonts {
            FontPolicy::Record if !self.inventory.fonts.is_empty() => Some(
                "fonts are recorded by name only; the receiver needs them installed".to_owned(),
            ),
            FontPolicy::Embed if !not_packed.is_empty() => Some(format!(
                "fonts not packed (their license does not allow it, system fonts, or not found by file): {}",
                not_packed.join(", ")
            )),
            _ => None,
        };
        if let Some(message) = message {
            self.warnings
                .push(Warning::new(WarningCode::FontsNotEmbedded, message));
        }
        if !missing.is_empty() {
            self.warnings.push(Warning::new(
                WarningCode::MissingFonts,
                format!("fonts not installed here: {missing}"),
            ));
        }
        if !self.inventory.external_projects.is_empty() {
            self.warnings.push(Warning::new(
                WarningCode::ExternalProjects,
                format!(
                    "referenced projects are not packed: {}",
                    self.inventory.external_projects.join(", ")
                ),
            ));
        }
    }

    /// Find each used font's file (the source package's own fonts first, then
    /// installed ones) and, with [`FontPolicy::Embed`], plan the ones the
    /// license allows into `fonts/`.
    fn plan_fonts(
        &mut self,
        finder: Option<&dyn FontFinder>,
        location: Option<&Path>,
        options: &PackOptions,
    ) {
        let installed = installed_font_finder();
        let finder = finder.or(installed.as_deref());
        let embed = options.fonts == FontPolicy::Embed && !options.project_only;
        let packaged = self.package_fonts(location);
        let wanted: Vec<String> = self
            .inventory
            .fonts
            .iter()
            .map(|f| f.name.clone())
            .collect();
        for name in wanted {
            let mut planned = PlannedFont {
                status: FontStatus::Recorded,
                embedding: None,
                packaged_as: None,
            };
            let found = packaged
                .get(&name.to_lowercase())
                .map(|(src, index)| (src.clone(), *index, false))
                .or_else(|| {
                    let file = finder?.find(&name)?;
                    let system = fonts::is_system_font(&file.path);
                    Some((FileSource::Disk(file.path), file.index, system))
                })
                .or_else(|| {
                    // On a computer that only has it from this package.
                    let (src, index) = packaged.values().find_map(|(src, _)| {
                        let own = finder?.face_in(self.font_data(src)?, &name)?;
                        packaged.get(&own.to_lowercase())
                    })?;
                    Some((src.clone(), *index, false))
                });
            match found {
                None if finder.is_some() => planned.status = FontStatus::Missing,
                None => {}
                Some(_) if !embed => {}
                Some((_, _, true)) => planned.status = FontStatus::System,
                Some((src, index, false)) => {
                    planned.embedding = self.font_embedding(&src, index);
                    if planned.embedding.is_some_and(Embedding::allows_packing) {
                        planned.packaged_as = Some(self.place_font(src));
                        planned.status = FontStatus::Embedded;
                    } else {
                        planned.status = FontStatus::NotEmbeddable;
                    }
                }
            }
            self.fonts.push(planned);
        }
    }

    /// The fonts packed with the project being packed (a `.baez`'s or a
    /// collected folder's `fonts/`): lowercase PostScript name → file and face.
    fn package_fonts(&self, location: Option<&Path>) -> HashMap<String, (FileSource, u32)> {
        let mut out = HashMap::new();
        let mut add = |names: Vec<String>, src: FileSource| {
            for (i, name) in names.into_iter().enumerate() {
                out.entry(name.to_lowercase())
                    .or_insert_with(|| (src.clone(), i as u32));
            }
        };
        if let Some(pkg) = self.locator.package() {
            for e in pkg.entries().filter(|e| e.name.starts_with(FONTS_DIR)) {
                if let Ok(mut r) = pkg.open_entry(&e.name) {
                    add(
                        fonts::postscript_names(&mut r),
                        FileSource::Packaged(e.name.clone()),
                    );
                }
            }
        } else if let Some(dir) = location.filter(|l| l.is_dir()) {
            for entry in fs::read_dir(dir.join(FONTS_DIR))
                .into_iter()
                .flatten()
                .flatten()
            {
                let path = entry.path();
                if let Ok(mut f) = fs::File::open(&path) {
                    add(fonts::postscript_names(&mut f), FileSource::Disk(path));
                }
            }
        }
        out
    }

    fn font_data(&self, src: &FileSource) -> Option<Vec<u8>> {
        match src {
            FileSource::Disk(path) => fs::read(path).ok(),
            FileSource::Packaged(entry) => self.locator.package()?.read_entry(entry).ok(),
        }
    }

    fn font_embedding(&self, src: &FileSource, index: u32) -> Option<Embedding> {
        match src {
            FileSource::Disk(path) => fonts::embedding(&mut fs::File::open(path).ok()?, index),
            FileSource::Packaged(entry) => {
                let pkg = self.locator.package()?;
                fonts::embedding(&mut pkg.open_entry(entry).ok()?, index)
            }
        }
    }

    /// The font file's name in the package (`fonts/…`); a file holding several
    /// used faces goes in once.
    fn place_font(&mut self, src: FileSource) -> String {
        let key = format!("font:{}", source_key(&src));
        if let Some(name) = self.names.placed.get(&key) {
            return name.clone();
        }
        let file_name = sanitize(&src.file_name());
        let (stem, ext) = match file_name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
            _ => (file_name.clone(), String::new()),
        };
        let name = self.names.claim(&key, |n| {
            if n == 1 {
                format!("{FONTS_DIR}{stem}{ext}")
            } else {
                format!("{FONTS_DIR}{stem}_{n}{ext}")
            }
        });
        self.names.placed.insert(key, name.clone());
        let size = self.locator.size(&src);
        self.files.push(PlannedFile {
            name: name.clone(),
            source: src,
            size,
            untrimmed: size,
            expected: None,
            skip: false,
            in_place: false,
        });
        name
    }

    /// Decide what to trim: image sequences lose their unused frames now, movies
    /// are cut when the package is written ([`Plan::cut_movies`]).
    fn plan_trims(&mut self, stage: &Stage, options: &TrimOptions) {
        let usage = asset_usage(stage, &self.inventory.assets);
        // Assets sharing files are trimmed together, to the hull of their uses.
        let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for (i, item) in self.items.iter().enumerate() {
            if item.status == AssetStatus::Packed
                && matches!(item.entry.kind, AssetKind::Footage | AssetKind::Sequence)
                && let Some(&first) = item.files.first()
            {
                groups.entry(first).or_default().push(i);
            }
        }
        for (first, members) in groups {
            let kind = self.items[members[0]].entry.kind;
            let mut hull: Option<(Time, Time)> = None;
            let mut whole = false;
            for &m in &members {
                let item = &self.items[m];
                // What is seen and what is heard of a movie with an assumed frame
                // rate are different parts of the file: it is packed whole.
                let asset = stage.prim(&item.entry.path);
                if asset.is_some_and(|a| bae_model::asset::AssumedRate::of(&a).is_some()) {
                    whole = true;
                }
                match usage.get(&item.entry.path) {
                    Some(Usage::Range(a, b)) if item.entry.kind == kind => {
                        hull = Some(hull.map_or((*a, *b), |(x, y)| (x.min(*a), y.max(*b))));
                    }
                    _ => whole = true,
                }
            }
            let Some((start, end)) = hull.filter(|_| !whole) else {
                continue;
            };
            let asset = stage.prim(&self.items[members[0]].entry.path);
            let rate = asset
                .as_ref()
                .and_then(|v| match v.value("frame_rate") {
                    Some(bae_model::Value::FrameRate(r)) if r.num > 0 && r.den > 0 => Some(*r),
                    _ => None,
                })
                .unwrap_or(bae_model::FrameRate::FPS_30);
            let handles = options.handles
                + Time(
                    rate.frame_duration()
                        .0
                        .saturating_mul(i64::from(options.handle_frames)),
                );
            let start = (start - handles).max(Time::ZERO);
            let mut end = end + handles;
            if let Some(duration) = asset
                .as_ref()
                .and_then(|v| v.value("duration").and_then(bae_model::Value::as_time))
                .filter(|d| *d > Time::ZERO)
            {
                end = end.min(duration);
            }
            if start >= end {
                continue;
            }
            match kind {
                AssetKind::Sequence => self.trim_sequence(&members, rate, start, end),
                _ => {
                    let source_bytes = self.files[first].size;
                    let used = asset.as_ref().map_or(source_bytes, |asset| {
                        clip_bytes(asset, source_bytes, end - start, rate, options.mode)
                    });
                    self.files[first].expected = Some(used.min(source_bytes));
                    for &m in &members {
                        self.items[m].trim = Some(ItemTrim {
                            start,
                            end,
                            passthrough: None,
                            source_bytes,
                        });
                    }
                    self.movies.push(MovieTrim {
                        file: first,
                        items: members,
                        start,
                        end,
                    });
                }
            }
        }
    }

    /// Keep the frame files of `[start, end)` (frame `i` shows from `i / rate`,
    /// counted from the first frame on disk, gaps included, as the decoder does).
    fn trim_sequence(
        &mut self,
        members: &[usize],
        rate: bae_model::FrameRate,
        start: Time,
        end: Time,
    ) {
        let item = &self.items[members[0]];
        let alphabetical = item
            .entry
            .sequence
            .as_ref()
            .and_then(|s| s.pattern.as_deref())
            .is_some_and(|p| p.starts_with("*."));
        let files = item.files.clone();
        let positions: Option<Vec<i64>> = if alphabetical {
            Some((0..files.len() as i64).collect())
        } else {
            let numbers: Option<Vec<i64>> = files
                .iter()
                .map(|&f| sequence::parse(&self.files[f].source.file_name()).map(|n| n.number))
                .collect();
            numbers.map(|n| n.iter().map(|x| x - n[0]).collect())
        };
        let Some(positions) = positions else {
            return;
        };
        let first = rate.time_to_frame(start);
        let last = rate.time_to_frame(end - Time(1));
        let keep: Vec<(usize, i64)> = files
            .iter()
            .zip(&positions)
            .filter(|(_, p)| (first..=last).contains(*p))
            .map(|(&f, &p)| (f, p))
            .collect();
        let (Some(&(head, p0)), Some(&(_, p1))) = (keep.first(), keep.last()) else {
            return;
        };
        if keep.len() == files.len() {
            return;
        }
        let source_bytes = files.iter().map(|&f| self.files[f].size).sum();
        for &f in &files {
            self.files[f].skip = !keep.iter().any(|(k, _)| *k == f);
        }
        let kept: Vec<usize> = keep.iter().map(|(f, _)| *f).collect();
        let head_name = self.files[head].name.clone();
        for &m in members {
            let item = &mut self.items[m];
            item.files = kept.clone();
            item.packaged_as = Some(head_name.clone());
            item.trim = Some(ItemTrim {
                start: rate.frame_to_time(p0),
                end: rate.frame_to_time(p1 + 1),
                passthrough: Some(true),
                source_bytes,
            });
        }
    }

    /// Cut the planned movies into `dir` (the output folder: `in_place`, or a
    /// staging folder for a `.baez`), at their package names. A movie that
    /// cannot be cut, or whose clip would not be smaller, is packed whole.
    fn cut_movies(
        &mut self,
        source: &PackSource<'_>,
        trimmer: Option<&dyn ClipTrimmer>,
        options: &TrimOptions,
        staging: &StagingDir,
        dir: &Path,
        in_place: bool,
    ) -> Result<(), PackageError> {
        let place = |name: &str| name.split('/').fold(dir.to_owned(), |p, s| p.join(s));
        let movies = std::mem::take(&mut self.movies);
        let total = movies.len();
        let mut unsupported = Vec::new();
        let mut failed = Vec::new();
        let mut not_smaller = Vec::new();
        for (done, job) in movies.into_iter().enumerate() {
            source.check()?;
            source.report(done, total, &self.files[job.file].name);
            let name = |plan: &Plan| {
                let e = &plan.items[job.items[0]].entry;
                e.name.clone().unwrap_or_else(|| e.path.to_string())
            };
            let Some(trimmer) = trimmer else {
                unsupported.push(name(self));
                self.untrim(&job);
                continue;
            };
            let from = match &self.files[job.file].source {
                FileSource::Disk(p) => p.clone(),
                FileSource::Packaged(entry) => {
                    let pkg = self.locator.package().expect("packaged source");
                    pkg.materialize(entry, staging.path()?)?
                }
            };
            let output = place(&self.files[job.file].name);
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent).map_err(io_err(parent))?;
            }
            let result = trimmer.trim(&ClipTrimRequest {
                source: &from,
                output: &output,
                start: job.start,
                end: job.end,
                options,
            });
            let clip = match result {
                Ok(Some(clip)) => clip,
                Ok(None) => {
                    unsupported.push(name(self));
                    self.untrim(&job);
                    continue;
                }
                Err(message) => {
                    let _ = fs::remove_file(&output);
                    failed.push(format!("{}: {message}", name(self)));
                    self.untrim(&job);
                    continue;
                }
            };
            let size = fs::metadata(&clip.output)
                .map(|m| m.len())
                .unwrap_or(u64::MAX);
            if size >= self.files[job.file].size {
                let _ = fs::remove_file(&clip.output);
                not_smaller.push(name(self));
                self.untrim(&job);
                continue;
            }
            let file = &mut self.files[job.file];
            file.expected = None;
            if clip.output.extension() != output.extension() {
                let ext = clip
                    .output
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                let stem = file
                    .name
                    .rsplit_once('.')
                    .map_or(file.name.as_str(), |(s, _)| s)
                    .to_owned();
                let key = format!("trim:{}", file.name);
                file.name = self.names.claim(&key, |n| {
                    if n == 1 {
                        format!("{stem}{ext}")
                    } else {
                        format!("{stem}_{n}{ext}")
                    }
                });
                if in_place {
                    let dest = place(&file.name);
                    fs::rename(&clip.output, &dest).map_err(io_err(&dest))?;
                    file.source = FileSource::Disk(dest);
                } else {
                    file.source = FileSource::Disk(clip.output.clone());
                }
            } else {
                file.source = FileSource::Disk(clip.output.clone());
            }
            file.size = size;
            file.in_place = in_place;
            let entry_name = file.name.clone();
            for &m in &job.items {
                let item = &mut self.items[m];
                item.packaged_as = Some(entry_name.clone());
                item.trim = Some(ItemTrim {
                    start: clip.start,
                    end: clip.end,
                    passthrough: Some(clip.passthrough),
                    source_bytes: file.untrimmed,
                });
            }
        }
        if !unsupported.is_empty() {
            self.warnings.push(Warning::new(
                WarningCode::TrimNotAvailable,
                format!(
                    "these movies could not be trimmed and were packed whole: {}",
                    unsupported.join(", ")
                ),
            ));
        }
        if !failed.is_empty() {
            self.warnings.push(Warning::new(
                WarningCode::TrimFailed,
                format!(
                    "trimming failed, the whole files were packed: {}",
                    failed.join("; ")
                ),
            ));
        }
        if !not_smaller.is_empty() {
            self.warnings.push(Warning::new(
                WarningCode::TrimNotSmaller,
                format!(
                    "the trimmed copies were not smaller, the whole files were packed: {}",
                    not_smaller.join(", ")
                ),
            ));
        }
        Ok(())
    }

    fn untrim(&mut self, job: &MovieTrim) {
        self.files[job.file].expected = None;
        for &m in &job.items {
            self.items[m].trim = None;
        }
    }

    fn trimmed_any(&self) -> bool {
        self.items.iter().any(|i| i.trim.is_some_and(|t| t.done()))
    }

    /// The files written into the package.
    fn packed_files(&self) -> impl Iterator<Item = &PlannedFile> {
        self.files.iter().filter(|f| !f.skip)
    }

    /// The new references of the assets: the packed ones to the package, none
    /// with a path of this computer.
    /// `from`: what leads from the project to the packed files ([`BESIDE`]).
    fn relinks(&self, from: &str) -> Vec<Relink> {
        self.items
            .iter()
            .filter_map(|i| {
                let file = i.entry.file.clone()?;
                let file = AssetFile {
                    original: name_of(&file.original).to_owned(),
                    ..file
                };
                let Some(relative) = i.packaged_as.as_ref().map(|p| format!("{from}{p}")) else {
                    // Not in the package: known by its name where it is found.
                    return Some(Relink {
                        path: i.entry.path.clone(),
                        file: AssetFile {
                            relative: None,
                            ..file
                        },
                    });
                };
                let file = match i.trim.filter(ItemTrim::done) {
                    // A new file: its own fingerprint, and where it starts.
                    Some(trim) => AssetFile {
                        relative: Some(relative),
                        size: i.files.first().map_or(0, |&f| self.files[f].size),
                        mtime_ms: None,
                        hash: None,
                        trim_start: Some(trim.start),
                        ..file
                    },
                    None => AssetFile {
                        relative: Some(relative),
                        ..file
                    },
                };
                Some(Relink {
                    path: i.entry.path.clone(),
                    file,
                })
            })
            .collect()
    }

    /// Files on disk that must not be overwritten by the output.
    fn disk_sources(&self) -> impl Iterator<Item = &Path> {
        self.packed_files().filter_map(|f| match &f.source {
            FileSource::Disk(p) => Some(p.as_path()),
            FileSource::Packaged(_) => None,
        })
    }

    fn report(&self, kind: ReportKind, output: Option<&Path>, project_bytes: u64) -> PackageReport {
        let package = self.locator.package().map(|p| p.path());
        let assets: Vec<AssetReport> = self
            .items
            .iter()
            .map(|i| AssetReport {
                path: i.entry.path.clone(),
                name: i.entry.name.clone(),
                kind: i.entry.kind,
                used: i.entry.is_used(),
                status: i.status,
                original: i.entry.file.as_ref().map(|f| f.original.clone()),
                source: i.location.describe(package),
                packaged_as: i.packaged_as.clone(),
                files: i.files.len() as u64,
                bytes: i.files.iter().map(|&f| self.files[f].size).sum(),
                trim: i.trim.map(|t| TrimReport {
                    start: t.start,
                    end: t.end,
                    passthrough: t.passthrough,
                    source_bytes: t.source_bytes,
                }),
            })
            .collect();
        let count = |s: AssetStatus| assets.iter().filter(|a| a.status == s).count();
        let stats = PackageStats {
            assets: assets.len(),
            packed: count(AssetStatus::Packed),
            missing: count(AssetStatus::Missing),
            excluded: count(AssetStatus::Excluded),
            files: self.packed_files().count() as u64,
            asset_bytes: self.packed_files().map(|f| f.size).sum(),
            expected_bytes: self
                .packed_files()
                .map(|f| f.expected.unwrap_or(f.size))
                .sum(),
            project_bytes,
            output_bytes: None,
            trimmed: self
                .items
                .iter()
                .filter(|i| i.trim.is_some_and(|t| t.done()))
                .count(),
            untrimmed_bytes: self.files.iter().map(|f| f.untrimmed).sum(),
        };
        PackageReport {
            kind,
            output: output.map(to_slash),
            assets,
            fonts: self
                .inventory
                .fonts
                .iter()
                .zip(&self.fonts)
                .map(|(f, p)| FontReport {
                    name: f.name.clone(),
                    users: f.users.clone(),
                    embedded: p.status == FontStatus::Embedded,
                    status: p.status,
                    embedding: p.embedding,
                    packaged_as: p.packaged_as.clone(),
                })
                .collect(),
            external_projects: self.inventory.external_projects.clone(),
            warnings: self.warnings.clone(),
            stats,
        }
    }

    /// A copy of the project whose packed assets point into the package.
    /// `from` as for [`Plan::relinks`].
    fn packaged_project(
        &self,
        source: &PackSource<'_>,
        options: &PackOptions,
        from: &str,
    ) -> Result<Project, PackageError> {
        let mut stage = copy_stage(source.stage)?;
        let mut registry = CommandRegistry::with_builtins();
        registry.register(SetAssetFiles)?;
        let author = AuthorId::new("system:package").expect("valid author");
        let relinks = self.relinks(from);
        if !relinks.is_empty() {
            registry.execute(
                &mut stage,
                &author,
                SetAssetFiles::ID,
                serde_json::json!({ "assets": relinks }),
            )?;
        }
        if options.reduce && !options.project_only {
            let unused_assets = self
                .inventory
                .assets
                .iter()
                .filter(|a| !a.is_used())
                .map(|a| a.path.clone());
            let other_comps = source.stage.traverse().into_iter().filter(|p| {
                !options.roots.is_empty()
                    && !self.inventory.comps.contains(p)
                    && stage
                        .prim(p)
                        .is_some_and(|v| v.is_a(&bae_model::PrimType::COMP))
            });
            let doomed: Vec<PrimPath> = unused_assets.chain(other_comps).collect();
            for path in doomed {
                if stage.has_prim(&path) {
                    registry.execute(
                        &mut stage,
                        &author,
                        "prim.delete",
                        serde_json::json!({ "path": path }),
                    )?;
                }
            }
        }
        // A prim of the project (`/comps/main`) is no file.
        let file_name = |text: &str| {
            let prim = PrimPath::new(text).is_ok_and(|p| stage.has_prim(&p));
            (!prim).then(|| file_name_of(text)).flatten()
        };
        let stage = stage.without_history(&author, &mut |tree| drop_paths(tree, &file_name))?;
        let mut project = Project::from_stage(stage);
        if let Some(m) = source.manifest {
            project.manifest = m.clone();
            // Where a team's footage is; in the package it is where it says.
            project.manifest.path_mappings.clear();
            for value in project.manifest.extra.values_mut() {
                drop_json_paths(value, &file_name);
            }
        }
        let note = PackageNote {
            tool: format!("bae-package {}", env!("CARGO_PKG_VERSION")),
            fonts: self
                .inventory
                .fonts
                .iter()
                .map(|f| f.name.clone())
                .collect(),
            trimmed: self.trimmed_any(),
            external_projects: self.inventory.external_projects.clone(),
            roots: options.roots.clone(),
        };
        project.manifest.extra.insert(
            MANIFEST_KEY.to_owned(),
            serde_json::to_value(note).expect("note serializes"),
        );
        Ok(project)
    }
}

/// Texts that are nothing but an absolute path (a file an effect or an import
/// noted) keep the file's name.
fn drop_paths(tree: &mut PrimTree, file_name: &dyn Fn(&str) -> Option<String>) {
    let short = |value: &mut Value| {
        if let Value::String(s) = value
            && let Some(name) = file_name(s)
        {
            *s = name;
        }
    };
    for (name, attr) in &mut tree.spec.attrs {
        // Text the user wrote may start with a slash.
        if name == "name" || name == "comment" {
            continue;
        }
        if name == bae_model::asset::attrs::RELATIVE
            && !matches!(&attr.value, Some(Value::String(s))
                if s.trim_start_matches(BESIDE).starts_with(ASSETS_DIR))
        {
            // From where the project was; not from where the package goes.
            attr.value = None;
        }
        attr.value.iter_mut().for_each(short);
        attr.keyframes
            .values_mut()
            .for_each(|k| short(&mut k.value));
    }
    for reference in &mut tree.spec.references {
        if let Some(project) = reference.project.as_mut().filter(|p| is_absolute(p)) {
            *project = name_of(project).to_owned();
        }
    }
    for child in &mut tree.children {
        drop_paths(child, file_name);
    }
}

fn drop_json_paths(value: &mut serde_json::Value, file_name: &dyn Fn(&str) -> Option<String>) {
    match value {
        serde_json::Value::String(s) => {
            if let Some(name) = file_name(s) {
                *s = name;
            }
        }
        serde_json::Value::Array(list) => {
            for value in list {
                drop_json_paths(value, file_name);
            }
        }
        serde_json::Value::Object(map) => {
            for value in map.values_mut() {
                drop_json_paths(value, file_name);
            }
        }
        _ => {}
    }
}

/// The name of the file `text` is the path of (of any system, also as a
/// `file:` URL); `None`: it is something else, a comment in an expression too.
fn file_name_of(text: &str) -> Option<String> {
    /// Where files are on macOS and Linux.
    const ROOTS: &[&str] = &[
        "Users",
        "home",
        "Volumes",
        "private",
        "mnt",
        "media",
        "tmp",
        "var",
        "opt",
        "srv",
        "net",
        "run",
        "root",
        "data",
        "Applications",
        "Library",
    ];
    let path = text.starts_with("file://") || is_absolute(text);
    let comment = text.starts_with("// ") || text.starts_with("/*") || text.contains('\n');
    // The path of a prim that is gone looks like one too (`/comps/main`).
    let prim = PrimPath::new(text).is_ok_and(|p| {
        let first = p.as_str().trim_start_matches('/').split('/').next();
        !first.is_some_and(|f| ROOTS.contains(&f))
    });
    (path && !comment && !prim).then(|| name_of(text).to_owned())
}

/// Recorded in a packaged project's `project.json` under [`MANIFEST_KEY`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackageNote {
    /// What wrote the package.
    pub tool: String,
    /// Fonts the project uses (PostScript names); the packed ones are in
    /// `fonts/`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<String>,
    /// Whether clips were trimmed.
    #[serde(default)]
    pub trimmed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_projects: Vec<String>,
    /// Packing scope (empty: whole project).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roots: Vec<PrimPath>,
}

/// About how large `length` of the movie `asset` gets as a clip of its own.
fn clip_bytes(
    asset: &bae_model::PrimView<'_>,
    source_bytes: u64,
    length: Time,
    rate: bae_model::FrameRate,
    mode: TrimMode,
) -> u64 {
    /// ProRes 422 HQ, what clips are encoded as.
    const BYTES_PER_PIXEL: f64 = 3.55 / 8.0;
    let int = |name: &str| match asset.value(name) {
        Some(Value::Int(v)) if *v > 0 => Some(*v as f64),
        _ => None,
    };
    match (mode, int("width").zip(int("height"))) {
        (TrimMode::Reencode, Some((w, h))) => {
            let frames = rate.time_to_frame(length).max(1) as f64;
            (w * h * frames * BYTES_PER_PIXEL) as u64
        }
        // Copied as it is: as much of the file as of its time.
        _ => match asset.value("duration").and_then(Value::as_time) {
            Some(whole) if whole > Time::ZERO => {
                (source_bytes as f64 * length.as_seconds() / whole.as_seconds()) as u64
            }
            _ => source_bytes,
        },
    }
}

/// Unique entry names inside the package.
#[derive(Debug, Default)]
pub(crate) struct Names {
    /// Lowercased taken names (files and sequence folders) → owner key.
    taken: HashMap<String, String>,
    /// Owner key → name, for files already placed.
    placed: HashMap<String, String>,
}

impl Names {
    /// Entries that are there already.
    pub(crate) fn reserve(&mut self, entries: &[String]) {
        for name in entries {
            // Under `assets/` and `fonts/`, files and sequence folders.
            let top = name
                .match_indices('/')
                .nth(1)
                .map_or(name.as_str(), |(i, _)| &name[..i]);
            self.taken.entry(top.to_lowercase()).or_default();
        }
    }

    /// `(name, fresh)` for one file; `fresh` is false when the same source was
    /// placed before (two assets sharing a file).
    pub(crate) fn place_file(&mut self, src: &FileSource) -> (String, bool) {
        let key = source_key(src);
        if let Some(name) = self.placed.get(&key) {
            return (name.clone(), false);
        }
        let file_name = sanitize(&src.file_name());
        let (stem, ext) = match file_name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
            _ => (file_name.clone(), String::new()),
        };
        let name = self.claim(&key, |n| {
            if n == 1 {
                format!("{ASSETS_DIR}{stem}{ext}")
            } else {
                format!("{ASSETS_DIR}{stem}_{n}{ext}")
            }
        });
        self.placed.insert(key, name.clone());
        (name, true)
    }

    /// Names for every frame of a sequence, or a model (first) and the files
    /// it reads, in a folder of their own.
    pub(crate) fn place_folder(
        &mut self,
        referenced: &str,
        frames: &[FileSource],
    ) -> Vec<(String, bool)> {
        let key = format!("seq:{}", source_key(&frames[0]));
        let names = names_in_folder(frames);
        if let Some(folder) = self.placed.get(&key) {
            return names
                .iter()
                .map(|n| (format!("{folder}/{n}"), false))
                .collect();
        }
        let base = sanitize(&sequence::folder_name(referenced));
        let folder = self.claim(&key, |n| {
            if n == 1 {
                format!("{ASSETS_DIR}{base}")
            } else {
                format!("{ASSETS_DIR}{base}_{n}")
            }
        });
        self.placed.insert(key, folder.clone());
        names
            .iter()
            .map(|n| (format!("{folder}/{n}"), true))
            .collect()
    }

    fn claim(&mut self, key: &str, candidate: impl Fn(u32) -> String) -> String {
        for n in 1.. {
            let name = candidate(n);
            // Files and sequence folders all sit directly under `assets/`
            // (`sanitize` removes `/`), so a folder can only clash with a file
            // of exactly its name. Case-insensitive file systems: compare lowercase.
            let lower = name.to_lowercase();
            if let std::collections::hash_map::Entry::Vacant(slot) = self.taken.entry(lower) {
                slot.insert(key.to_owned());
                return name;
            }
        }
        unreachable!()
    }
}

/// What `files` are called in a folder of their own: as they are named next
/// to the first one.
pub(crate) fn names_in_folder(files: &[FileSource]) -> Vec<String> {
    let folder = match files.first() {
        Some(FileSource::Disk(first)) => first.parent().map(|p| to_slash(p) + "/"),
        Some(FileSource::Packaged(first)) => crate::container::own_folder(first),
        None => None,
    }
    .unwrap_or_default();
    files
        .iter()
        .map(|f| {
            let path = match f {
                FileSource::Disk(p) => to_slash(p),
                FileSource::Packaged(e) => e.clone(),
            };
            match path.strip_prefix(&folder) {
                Some(rest) => rest.split('/').map(sanitize).collect::<Vec<_>>().join("/"),
                None => sanitize(&f.file_name()),
            }
        })
        .collect()
}

fn source_key(src: &FileSource) -> String {
    match src {
        FileSource::Disk(p) => {
            let canonical = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            format!("disk:{}", to_slash(&canonical))
        }
        FileSource::Packaged(e) => format!("pkg:{e}"),
    }
}

/// A file name that is valid on every platform and inside a zip.
pub(crate) fn sanitize(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while s.ends_with(['.', ' ']) {
        s.pop();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.contains(&stem.as_str()) {
        s.insert(0, '_');
    }
    if s.is_empty() { "file".to_owned() } else { s }
}

/// An independent copy of a stage (same sublayers and history, no subscribers,
/// no undo stacks).
fn copy_stage(stage: &Stage) -> Result<Stage, PackageError> {
    let mut sublayers = Vec::new();
    for layer in stage.sublayers() {
        sublayers.push(Sublayer::from_snapshot(
            layer.id().clone(),
            &layer.export_snapshot()?,
        )?);
    }
    let mut copy = Stage::from_sublayers(sublayers)?;
    copy.set_edit_target(stage.edit_target())?;
    Ok(copy)
}

fn project_bytes(project: &Project) -> Result<u64, PackageError> {
    let mut total = serde_json::to_vec(&project.manifest)
        .map(|v| v.len() as u64)
        .unwrap_or(0);
    for layer in project.stage.sublayers() {
        total += layer.export_snapshot()?.len() as u64;
    }
    Ok(total)
}

/// What packing would do, without writing anything.
pub fn scan(source: &PackSource<'_>, options: &PackOptions) -> Result<PackageReport, PackageError> {
    let options = PackOptions {
        fail_on_missing: false,
        ..options.clone()
    };
    let plan = Plan::build(source, &options)?;
    let project = plan.packaged_project(source, &options, "")?;
    Ok(plan.report(ReportKind::Scan, None, project_bytes(&project)?))
}

/// Options for where the output goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteOptions {
    /// Replace an existing `.baez` at the output path.
    pub overwrite: bool,
}

/// Write a self-contained `.baez`: the project and every (used) asset file.
pub fn pack(
    source: &PackSource<'_>,
    output: &Path,
    options: &PackOptions,
    write: WriteOptions,
) -> Result<PackageReport, PackageError> {
    let mut plan = Plan::build(source, options)?;
    if output.is_dir() {
        return Err(PackageError::OutputExists(output.to_owned()));
    }
    if output.exists() && !write.overwrite {
        return Err(PackageError::OutputExists(output.to_owned()));
    }
    guard_output(output, source.location, plan.disk_sources())?;
    // Clips and embedded assets of a source `.baez` are written next to the
    // output first (the container writer reads files).
    let staging = StagingDir::new(output)?;
    if let Some(trim) = &options.trim {
        let installed = installed_clip_trimmer();
        let trimmer = source.trimmer.or(installed.as_deref());
        let dir = staging.path()?.join("trimmed");
        plan.cut_movies(source, trimmer, trim, &staging, &dir, false)?;
    }
    let mut project = plan.packaged_project(source, options, "")?;
    let bytes = project_bytes(&project)?;

    let mut assets = Vec::with_capacity(plan.files.len());
    for f in plan.packed_files() {
        let source = match &f.source {
            FileSource::Disk(p) => p.clone(),
            FileSource::Packaged(entry) => {
                let pkg = plan.locator.package().expect("packaged source");
                pkg.materialize(entry, staging.path()?)?
            }
        };
        assets.push(bae_model::BaezAsset {
            name: f.name.clone(),
            source,
        });
    }
    assets.extend(source.blocks_of(&project, &staging, &mut plan.warnings)?);
    source.check()?;
    source.report(assets.len(), assets.len(), "");
    project.write_baez(output, &assets)?;
    drop(staging);

    let mut report = plan.report(ReportKind::Baez, Some(output), bytes);
    report.stats.output_bytes = fs::metadata(output).ok().map(|m| m.len());
    Ok(report)
}

/// Before the names of files that are in a folder next to a `.bae`, whose
/// relative paths start at the file itself.
const BESIDE: &str = "../";

/// Collect the project and its asset files into a folder (AE *Collect
/// Files*): the project as the file `output` (`…/Film/Film.bae`), its footage
/// in `assets/` next to it, its fonts inside it. The folder is made if it is
/// not there; it may hold no project of that name and no footage yet.
pub fn collect_files(
    source: &PackSource<'_>,
    output: &Path,
    options: &PackOptions,
) -> Result<PackageReport, PackageError> {
    let mut plan = Plan::build(source, options)?;
    guard_output(output, source.location, plan.disk_sources())?;
    let collected = Collected::begin(output)?;
    let folder = collected.folder.clone();
    let staging = StagingDir::new(output)?;
    if let Some(trim) = &options.trim {
        let installed = installed_clip_trimmer();
        let trimmer = source.trimmer.or(installed.as_deref());
        plan.cut_movies(source, trimmer, trim, &staging, &folder, true)?;
    }
    let mut project = plan.packaged_project(source, options, BESIDE)?;
    let bytes = project_bytes(&project)?;
    let mut fonts = Vec::new();
    let total = plan.packed_files().filter(|f| !f.in_place).count();
    for (done, f) in plan.packed_files().filter(|f| !f.in_place).enumerate() {
        source.check()?;
        source.report(done, total, &f.name);
        let package = plan.locator.package();
        if f.name.starts_with(FONTS_DIR) {
            fonts.push(bae_model::BaezAsset {
                name: f.name.clone(),
                source: match &f.source {
                    FileSource::Disk(path) => path.clone(),
                    FileSource::Packaged(entry) => package
                        .expect("packaged source")
                        .materialize(entry, staging.path()?)?,
                },
            });
            continue;
        }
        let dest = f.name.split('/').fold(folder.clone(), |p, s| p.join(s));
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        match &f.source {
            FileSource::Disk(src) => copy_preserving_mtime(src, &dest)?,
            FileSource::Packaged(entry) => package
                .expect("packaged source")
                .extract_entry(entry, &dest)?,
        }
    }
    // (Pixels stay in the project's own file.)
    fonts.extend(source.blocks_of(&project, &staging, &mut plan.warnings)?);
    source.check()?;
    // Last: the project is there only with everything it needs.
    project.write_baez(output, &fonts)?;
    drop(staging);
    let mut report = plan.report(ReportKind::Folder, Some(output), bytes);
    report.stats.output_bytes = Some(collected.finish());
    Ok(report)
}

/// The folder a project is collected into. Dropped before
/// [`Collected::finish`], what was written is removed.
struct Collected {
    output: PathBuf,
    folder: PathBuf,
    /// The folder was made for it.
    created: bool,
    done: bool,
}

impl Collected {
    fn begin(output: &Path) -> Result<Self, PackageError> {
        if output.exists() {
            return Err(PackageError::OutputExists(output.to_owned()));
        }
        let folder = match output.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_owned(),
            _ => PathBuf::from("."),
        };
        let created = !folder.exists();
        fs::create_dir_all(&folder).map_err(io_err(&folder))?;
        prepare_empty_dir(&folder.join(ASSETS_DIR.trim_end_matches('/')))?;
        Ok(Collected {
            output: output.to_owned(),
            folder,
            created,
            done: false,
        })
    }

    fn footage(&self) -> PathBuf {
        self.folder.join(ASSETS_DIR.trim_end_matches('/'))
    }

    /// Everything is there; how much it is.
    fn finish(mut self) -> u64 {
        self.done = true;
        // Nothing was collected: no empty folder.
        let _ = fs::remove_dir(self.footage());
        dir_size(&self.footage()) + fs::metadata(&self.output).map_or(0, |m| m.len())
    }
}

impl Drop for Collected {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        // It was empty: leave nothing behind.
        let _ = fs::remove_file(&self.output);
        let _ = fs::remove_dir_all(self.footage());
        if self.created {
            let _ = fs::remove_dir(&self.folder);
        }
    }
}

/// Result of [`unpack`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnpackReport {
    /// The `.bae` written.
    pub output: String,
    /// Files written.
    pub files: u64,
    pub bytes: u64,
    /// Assets of the unpacked project whose file cannot be found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<PrimPath>,
}

/// Unpack a `.baez` into a `.bae` (`output`) with its footage in `assets/`
/// next to it, as [`collect_files`] writes one, and check that every asset
/// resolves. Its versions, branches and fonts stay in the project's file, and so do the pixels of
/// its photo documents.
pub fn unpack(package: &Path, output: &Path) -> Result<UnpackReport, PackageError> {
    if !package.is_file() || !is_baez(package) {
        return Err(bae_model::ProjectError::NotAProject(package.to_owned()).into());
    }
    let mut opened = open_project(package)?;
    let collected = Collected::begin(output)?;
    let reader = PackageReader::open(package)?;
    let footage: Vec<String> = reader
        .entries()
        .filter(|e| e.name.starts_with(ASSETS_DIR) && !bae_blocks::is_of_documents(&e.name))
        .map(|e| e.name.clone())
        .collect();
    for name in &footage {
        let dest = name
            .split('/')
            .fold(collected.folder.clone(), |p, s| p.join(s));
        reader.extract_entry(name, &dest)?;
    }
    // Next to the project now, not in it.
    let inventory = collect(&opened.project.stage, &CollectOptions::default());
    let author = AuthorId::system();
    opened.project.stage.transact(&author, "Unpack", |tx| {
        for asset in inventory.assets {
            let Some(file) = asset.file.filter(AssetFile::is_embedded) else {
                continue;
            };
            let relative = file.relative.as_deref().map(|r| format!("{BESIDE}{r}"));
            write_stored_file(tx, &asset.path, &AssetFile { relative, ..file })?;
        }
        Ok::<_, bae_model::CommandError>(())
    })?;
    opened
        .project
        .contents()
        .without_files(footage.clone())
        .write(output, bae_model::WriteJob::default())?;
    let missing = open_project(output)?.missing();
    Ok(UnpackReport {
        output: to_slash(output),
        files: footage.len() as u64 + 1,
        bytes: collected.finish(),
        missing,
    })
}

/// An open project with its asset locator — the way to open a `.baez` directly
/// (assets are read from inside it) or a `.bae` folder.
#[derive(Debug)]
pub struct OpenedProject {
    pub project: Project,
    pub assets: AssetLocator,
}

impl OpenedProject {
    /// Asset prims whose file cannot be found.
    pub fn missing(&self) -> Vec<PrimPath> {
        collect(&self.project.stage, &CollectOptions::default())
            .assets
            .into_iter()
            .filter(|a| {
                a.file
                    .as_ref()
                    .is_some_and(|f| self.assets.locate(f).is_missing())
            })
            .map(|a| a.path)
            .collect()
    }

    /// The font files packed with the project (its `fonts/` folder): register
    /// them before its text is laid out, so they win over installed fonts
    /// (`bae_text::add_project_fonts`).
    pub fn font_data(&self) -> Vec<Vec<u8>> {
        if let Some(pkg) = self.assets.package() {
            let names: Vec<String> = pkg
                .entries()
                .filter(|e| e.name.starts_with(FONTS_DIR))
                .map(|e| e.name.clone())
                .collect();
            return names
                .iter()
                .filter_map(|n| pkg.read_entry(n).ok())
                .collect();
        }
        let Some(dir) = self.project.location().filter(|l| l.is_dir()) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = fs::read_dir(dir.join(FONTS_DIR))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.cold_sort();
        files.iter().filter_map(|p| fs::read(p).ok()).collect()
    }

    /// Where an asset prim's file is.
    pub fn locate(&self, asset: &PrimPath) -> AssetLocation {
        self.project
            .stage
            .prim(asset)
            .and_then(|p| AssetFile::from_prim(&p))
            .map_or(AssetLocation::Missing, |f| self.assets.locate(&f))
    }
}

/// Open a `.bae` folder or `.baez` file together with its asset locator.
pub fn open_project(path: impl AsRef<Path>) -> Result<OpenedProject, PackageError> {
    let project = Project::open_with(path, &OpenOptions::default())?;
    let assets = AssetLocator::for_project(&project)?;
    Ok(OpenedProject { project, assets })
}

/// Refuse outputs that are the project itself or one of the files being packed.
fn guard_output<'a>(
    output: &Path,
    location: Option<&Path>,
    sources: impl Iterator<Item = &'a Path>,
) -> Result<(), PackageError> {
    let out = normalize(output);
    let is_out = |p: &Path| normalize(p) == out;
    if let Some(loc) = location {
        let loc_n = normalize(loc);
        if loc_n == out || (loc.is_dir() && out.starts_with(&loc_n)) {
            return Err(PackageError::OutputIsSource(output.to_owned()));
        }
    }
    for s in sources {
        if is_out(s) {
            return Err(PackageError::OutputIsSource(output.to_owned()));
        }
    }
    Ok(())
}

/// Canonical path, also for paths that do not exist yet (canonical parent + name).
fn normalize(path: &Path) -> PathBuf {
    if let Ok(p) = fs::canonicalize(path) {
        return p;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
            normalize(parent).join(name)
        }
        _ => path.to_owned(),
    }
}

/// Make sure `dir` is an empty directory; `true` if it was created.
fn prepare_empty_dir(dir: &Path) -> Result<bool, PackageError> {
    if dir.exists() {
        let mut entries =
            fs::read_dir(dir).map_err(|_| PackageError::OutputExists(dir.to_owned()))?;
        if entries.next().is_some() {
            return Err(PackageError::OutputNotEmpty(dir.to_owned()));
        }
        return Ok(false);
    }
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    Ok(true)
}

/// Copy a file and give the copy the source's modification time, so its
/// fingerprint matches the original.
fn copy_preserving_mtime(src: &Path, dest: &Path) -> Result<(), PackageError> {
    fs::copy(src, dest).map_err(io_err(src))?;
    if let Ok(mtime) = fs::metadata(src).and_then(|m| m.modified()) {
        let f = fs::OpenOptions::new()
            .write(true)
            .open(dest)
            .map_err(io_err(dest))?;
        f.set_modified(mtime).map_err(io_err(dest))?;
    }
    Ok(())
}

fn count_files(dir: &Path) -> (u64, u64) {
    let mut files = 0;
    let mut bytes = 0;
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => {
                    files += 1;
                    bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
                }
                _ => {}
            }
        }
    }
    (files, bytes)
}

fn dir_size(dir: &Path) -> u64 {
    count_files(dir).1
}

/// A temporary directory next to the output, removed on drop; created lazily.
struct StagingDir {
    path: PathBuf,
    created: std::cell::Cell<bool>,
}

impl StagingDir {
    fn new(output: &Path) -> Result<Self, PackageError> {
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = output
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Ok(StagingDir {
            path: parent.join(format!(".{name}.staging-{}-{nanos:x}", std::process::id())),
            created: std::cell::Cell::new(false),
        })
    }

    fn path(&self) -> Result<&Path, PackageError> {
        if !self.created.get() {
            fs::create_dir_all(&self.path).map_err(io_err(&self.path))?;
            self.created.set(true);
        }
        Ok(&self.path)
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        if self.created.get() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_shared_sources_reuse_them() {
        let mut n = Names::default();
        let a = FileSource::Disk(PathBuf::from("/nonexistent/x/a.mov"));
        let b = FileSource::Disk(PathBuf::from("/nonexistent/y/A.mov"));
        assert_eq!(n.place_file(&a), ("assets/a.mov".into(), true));
        assert_eq!(n.place_file(&b), ("assets/A_2.mov".into(), true));
        assert_eq!(n.place_file(&a), ("assets/a.mov".into(), false));
        let frames = [
            FileSource::Disk(PathBuf::from("/nonexistent/s/a_01.png")),
            FileSource::Disk(PathBuf::from("/nonexistent/s/a_02.png")),
        ];
        let placed = n.place_folder("a_01.png", &frames);
        assert_eq!(placed[0], ("assets/a/a_01.png".into(), true));
        assert_eq!(placed[1], ("assets/a/a_02.png".into(), true));
        assert!(n.place_folder("a_01.png", &frames).iter().all(|p| !p.1));
    }

    #[test]
    fn sanitizing() {
        assert_eq!(sanitize("a:b?.mov"), "a_b_.mov");
        assert_eq!(sanitize("con.png"), "_con.png");
        assert_eq!(sanitize("x. "), "x");
        assert_eq!(sanitize(""), "file");
    }
}

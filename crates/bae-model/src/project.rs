//! Project files (ARCHITECTURE §4.6, §16): the `.bae` directory package and the
//! single-file `.baez` container.
//!
//! ```text
//! MyFilm.bae/
//!   project.json                  manifest: format, version, layer stack, path mappings
//!   sublayers/<sublayer-id>.loro  one Loro snapshot per sublayer ("anim/shot010" →
//!                                 sublayers/anim/shot010.loro)
//!   updates/<sublayer>/<client>.log   append-only update logs (bae-sync, reserved)
//!   assets/                       project-local assets (optional)
//!   cache/                        disposable
//! ```
//!
//! `.baez` is a zip of the same layout: project data deflated, files under `assets/`
//! stored uncompressed (zip64 for large media) so they can be read in place.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::asset::PathMapping;
use crate::error::ModelError;
use crate::ids::SublayerId;
use crate::path::PrimPath;
use crate::stage::Stage;
use crate::sublayer::Sublayer;

/// `format` value of `project.json`.
pub const PROJECT_FORMAT: &str = "bae.project";
/// Current `project.json` version. Bump it with a migration in [`MIGRATIONS`].
pub const PROJECT_VERSION: u32 = 1;
/// Extension of the single-file container.
pub const BAEZ_EXTENSION: &str = "baez";

const MANIFEST: &str = "project.json";
const SUBLAYERS: &str = "sublayers";
const SUBLAYER_EXT: &str = "loro";
/// Present in a folder shared through bae-sync (`docs/spec/sync.md` §4).
const UPDATES: &str = "updates";
/// Cross-project references nested deeper than this are not loaded.
const MAX_PROJECT_DEPTH: usize = 8;

/// Upgrades `project.json` from version `i + 1` to `i + 2`.
type Migration = fn(&mut Json) -> Result<(), String>;

/// Format migrations, oldest first. Empty while the format is at version 1.
const MIGRATIONS: &[Migration] = &[];

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{0} is not a BAE project (expected a .bae directory or a .baez file)")]
    NotAProject(PathBuf),
    #[error("invalid project.json: {0}")]
    Manifest(String),
    #[error(
        "project format version {found} is newer than this build supports ({supported}); update BAE"
    )]
    NewerFormat { found: u32, supported: u32 },
    #[error("migrating project.json from version {from}: {message}")]
    Migration { from: u32, message: String },
    #[error("sublayer {0} is listed in project.json but its file is missing")]
    MissingSublayer(SublayerId),
    #[error("zip: {0}")]
    Zip(String),
    #[error("the project has no location yet; use save_as")]
    NoLocation,
    #[error(transparent)]
    Model(#[from] ModelError),
}

impl From<zip::result::ZipError> for ProjectError {
    fn from(e: zip::result::ZipError) -> Self {
        ProjectError::Zip(e.to_string())
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> ProjectError + '_ {
    move |source| ProjectError::Io {
        path: path.to_owned(),
        source,
    }
}

/// `project.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub format: String,
    pub version: u32,
    /// Sublayer IDs, strongest first.
    pub layer_stack: Vec<SublayerId>,
    /// Team path mappings for assets (e.g. `Z:/` ↔ `/Volumes/NAS/`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_mappings: Vec<PathMapping>,
    /// Fields this build does not know; preserved on save.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Json>,
}

impl Default for ProjectManifest {
    fn default() -> Self {
        ProjectManifest {
            format: PROJECT_FORMAT.to_owned(),
            version: PROJECT_VERSION,
            layer_stack: vec![SublayerId::root()],
            path_mappings: Vec::new(),
            extra: serde_json::Map::new(),
        }
    }
}

/// Parse `project.json`, running migrations from older versions.
pub fn parse_manifest(bytes: &[u8]) -> Result<ProjectManifest, ProjectError> {
    let json: Json =
        serde_json::from_slice(bytes).map_err(|e| ProjectError::Manifest(e.to_string()))?;
    let json = migrate(json, MIGRATIONS)?;
    serde_json::from_value(json).map_err(|e| ProjectError::Manifest(e.to_string()))
}

fn migrate(mut json: Json, migrations: &[Migration]) -> Result<Json, ProjectError> {
    if json.get("format").and_then(Json::as_str) != Some(PROJECT_FORMAT) {
        return Err(ProjectError::Manifest(format!(
            "\"format\" must be \"{PROJECT_FORMAT}\""
        )));
    }
    let supported = migrations.len() as u32 + 1;
    let found =
        json.get("version")
            .and_then(Json::as_u64)
            .ok_or_else(|| ProjectError::Manifest("missing \"version\"".into()))? as u32;
    if found > supported {
        return Err(ProjectError::NewerFormat { found, supported });
    }
    for v in found.max(1)..supported {
        migrations[(v - 1) as usize](&mut json)
            .map_err(|message| ProjectError::Migration { from: v, message })?;
        json["version"] = Json::from(v + 1);
    }
    Ok(json)
}

/// Options for [`Project::open_with`].
#[derive(Clone, Debug)]
pub struct OpenOptions {
    /// Open the projects that cross-project references point to and attach them.
    pub load_references: bool,
}

impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions {
            load_references: true,
        }
    }
}

/// An asset file to embed in a `.baez`.
#[derive(Clone, Debug)]
pub struct BaezAsset {
    /// Path inside the container, under `assets/` (e.g. `assets/footage/a.mov`)
    /// or `fonts/`.
    pub name: String,
    pub source: PathBuf,
}

/// A stage plus its manifest and location on disk.
#[derive(Debug)]
pub struct Project {
    pub stage: Stage,
    pub manifest: ProjectManifest,
    location: Option<PathBuf>,
    /// Sublayers the manifest lists that were not loaded: each has the files
    /// of one listed before it ([`Project::skipped_sublayers`]).
    skipped: Vec<SublayerId>,
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

impl Project {
    /// A new, unsaved project with an empty `root` sublayer.
    pub fn new() -> Self {
        Project::from_stage(Stage::new())
    }

    pub fn from_stage(stage: Stage) -> Self {
        Project {
            stage,
            manifest: ProjectManifest::default(),
            location: None,
            skipped: Vec::new(),
        }
    }

    /// The `.bae` directory or `.baez` file this project was opened from / saved to.
    pub fn location(&self) -> Option<&Path> {
        self.location.as_deref()
    }

    /// Directory that relative paths (assets, cross-project references) resolve
    /// against: the `.bae` directory itself, or the folder containing a `.baez`.
    pub fn base_dir(&self) -> Option<&Path> {
        let loc = self.location.as_deref()?;
        if is_baez(loc) {
            loc.parent()
        } else {
            Some(loc)
        }
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        Self::open_with(path, &OpenOptions::default())
    }

    pub fn open_with(path: impl AsRef<Path>, options: &OpenOptions) -> Result<Self, ProjectError> {
        let mut chain = Vec::new();
        open_inner(path.as_ref(), options, &mut chain)
    }

    /// Encodes every sublayer for export in the background
    /// ([`Sublayer::encode_ahead`]): call after a large change made in one go
    /// (an After Effects project read in), so the first save does not wait
    /// for it.
    pub fn encode_ahead(&self) {
        for layer in self.stage.sublayers() {
            layer.encode_ahead();
        }
    }

    /// Save to the current location.
    ///
    /// A `.baez` keeps every file it holds besides the project data (footage
    /// under `assets/`, fonts under `fonts/`, entries of a newer build): they
    /// are copied into the rewritten package as they are stored, without
    /// reading them into memory or compressing them again. If the package is
    /// there but cannot be read, the save fails and leaves it as it is; if it
    /// is gone, the project data is written on its own.
    pub fn save(&mut self) -> Result<(), ProjectError> {
        let loc = self.location.clone().ok_or(ProjectError::NoLocation)?;
        self.save_to(&loc)
    }

    /// Save to `path` (a `.baez` file if it has that extension, otherwise a `.bae`
    /// directory) and make it the project's location.
    ///
    /// Files embedded in the `.baez` the project is at go with it, as in
    /// [`Project::save`]: copied into a `.baez` target, extracted into a `.bae`
    /// target (whose folder their relative paths resolve against, as they did
    /// in the package).
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<(), ProjectError> {
        let path = path.as_ref().to_owned();
        self.save_to(&path)?;
        self.location = Some(path);
        Ok(())
    }

    /// Write a `.baez` holding the project data and exactly `assets`, without
    /// changing the location. Entries of a package already at `path` are not
    /// kept (the caller lists everything it should hold; [`Project::save`]
    /// keeps them).
    pub fn write_baez(
        &mut self,
        path: impl AsRef<Path>,
        assets: &[BaezAsset],
    ) -> Result<(), ProjectError> {
        self.sync_manifest();
        write_baez(
            path.as_ref(),
            &self.manifest,
            &self.stage,
            assets,
            None,
            &[],
        )
    }

    fn save_to(&mut self, path: &Path) -> Result<(), ProjectError> {
        self.sync_manifest();
        // The package the project is at: what it embeds goes with the save.
        let package = self.location.as_deref().filter(|l| is_baez(l));
        if is_baez(path) {
            write_baez(
                path,
                &self.manifest,
                &self.stage,
                &[],
                package,
                &self.skipped,
            )
        } else {
            if let Some(package) = package {
                extract_embedded(package, path)?;
            }
            write_dir(path, &self.manifest, &self.stage, &self.skipped)
        }
    }

    /// Sublayers the opened project lists that were not loaded, because their
    /// IDs differ from one listed before them only in case or Unicode
    /// normalization form ([`SublayerId::file_key`]). Earlier versions let a
    /// stage hold both (`fx/Ä` and `fx/ä`); in a `.bae` folder on macOS or
    /// Windows they were one file, so both layers showed what was saved last
    /// and loading it once loses nothing. A save leaves their snapshots where
    /// they are (in a `.baez` or on Linux they are files of their own) but no
    /// longer lists them.
    pub fn skipped_sublayers(&self) -> &[SublayerId] {
        &self.skipped
    }

    fn sync_manifest(&mut self) {
        self.manifest.format = PROJECT_FORMAT.to_owned();
        self.manifest.version = PROJECT_VERSION;
        self.manifest.layer_stack = self.stage.layer_stack().to_vec();
    }
}

fn is_baez(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some(BAEZ_EXTENSION)
}

/// File name of a sublayer inside the package (`/` in IDs become directories).
pub fn sublayer_file(id: &SublayerId) -> String {
    format!("{SUBLAYERS}/{}.{SUBLAYER_EXT}", id.as_str())
}

fn open_inner(
    path: &Path,
    options: &OpenOptions,
    chain: &mut Vec<PathBuf>,
) -> Result<Project, ProjectError> {
    let (manifest, blobs) = if path.is_dir() {
        read_dir(path)?
    } else if is_baez(path) && path.is_file() {
        read_baez(path)?
    } else {
        return Err(ProjectError::NotAProject(path.to_owned()));
    };
    let mut sublayers = Vec::with_capacity(manifest.layer_stack.len());
    let mut skipped = Vec::new();
    let mut keys = BTreeSet::new();
    let mirrors = mirror_cache();
    for id in &manifest.layer_stack {
        if !keys.insert(id.file_key()) {
            skipped.push(id.clone());
            continue;
        }
        let bytes = blobs
            .get(id)
            .ok_or_else(|| ProjectError::MissingSublayer(id.clone()))?;
        let Some(dir) = &mirrors else {
            sublayers.push(Sublayer::from_snapshot(id.clone(), bytes)?);
            continue;
        };
        let file = dir.join(mirror_name(path, id));
        let cached = fs::read(&file).ok();
        let (layer, used) =
            Sublayer::from_snapshot_with_mirror(id.clone(), bytes, cached.as_deref())?;
        if !used {
            write_mirror(dir.clone(), file, layer.export_mirror());
        }
        sublayers.push(layer);
    }
    let mut project = Project {
        stage: Stage::from_sublayers(sublayers)?,
        manifest,
        location: Some(path.to_owned()),
        skipped,
    };
    if options.load_references && chain.len() < MAX_PROJECT_DEPTH {
        chain.push(fs::canonicalize(path).unwrap_or_else(|_| path.to_owned()));
        let base = project.base_dir().map(Path::to_owned).unwrap_or_default();
        for key in referenced_projects(&project.stage) {
            let target = base.join(&key);
            let canonical = fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
            if chain.contains(&canonical) {
                continue;
            }
            // Missing or broken referenced projects stay unresolved instead of
            // failing the open; `Stage::unresolved_references` reports them.
            if let Ok(other) = open_inner(&target, options, chain) {
                project.stage.attach_project(key, other.stage);
            }
        }
        chain.pop();
    }
    Ok(project)
}

static MIRROR_CACHE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Where opened projects keep each sublayer's mirror (a machine-local cache
/// folder, never the project: projects are shared). With one set, opening a
/// project whose sublayer has not changed since it was last opened on this
/// machine takes the mirror from there instead of reading every Loro container
/// (`Sublayer::from_snapshot_with_mirror`); otherwise the mirror is read from
/// Loro and written back. `None` (the default) caches nothing.
pub fn set_mirror_cache(dir: Option<PathBuf>) {
    *MIRROR_CACHE.write().unwrap_or_else(|e| e.into_inner()) = dir;
}

fn mirror_cache() -> Option<PathBuf> {
    MIRROR_CACHE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Mirrors kept at most (the least recently written go first).
const MIRRORS_KEPT: usize = 64;

/// One file per project and sublayer; it holds the version it shows.
fn mirror_name(project: &Path, sublayer: &SublayerId) -> String {
    let project = fs::canonicalize(project).unwrap_or_else(|_| project.to_owned());
    let mut hasher = blake3::Hasher::new();
    hasher.update(project.to_string_lossy().as_bytes());
    hasher.update(b"\0");
    hasher.update(sublayer.as_str().as_bytes());
    format!("{}.json", &hasher.finalize().to_hex()[..32])
}

/// Writes `mirror` to `file` on a thread of its own (the open does not wait),
/// through a temporary file so a reader never sees half of it, then drops the
/// oldest mirrors beyond [`MIRRORS_KEPT`].
fn write_mirror(dir: PathBuf, file: PathBuf, mirror: Vec<u8>) {
    let write = move || {
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let temp = file.with_extension(format!("{}.tmp", std::process::id()));
        if fs::write(&temp, &mirror).is_err() || fs::rename(&temp, &file).is_err() {
            let _ = fs::remove_file(&temp);
            return;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            return;
        };
        let mut mirrors: Vec<(std::time::SystemTime, PathBuf)> = entries
            .filter_map(|e| {
                let e = e.ok()?;
                let path = e.path();
                (path.extension()? == "json").then_some(())?;
                Some((e.metadata().ok()?.modified().ok()?, path))
            })
            .collect();
        if mirrors.len() > MIRRORS_KEPT {
            mirrors.sort();
            for (_, old) in &mirrors[..mirrors.len() - MIRRORS_KEPT] {
                let _ = fs::remove_file(old);
            }
        }
    };
    // Without a thread the mirror is just not written (read from Loro again).
    let _ = std::thread::Builder::new()
        .name("bae-model-mirror".into())
        .spawn(write);
}

/// Distinct `Reference::project` keys used in the local layer stack.
fn referenced_projects(stage: &Stage) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for layer in stage.sublayers() {
        for path in layer.paths() {
            for r in &layer.spec(path).expect("listed").references {
                if let Some(k) = &r.project
                    && !keys.contains(k)
                {
                    keys.push(k.clone());
                }
            }
        }
    }
    keys.sort();
    keys
}

type Blobs = BTreeMap<SublayerId, Vec<u8>>;

fn read_dir(dir: &Path) -> Result<(ProjectManifest, Blobs), ProjectError> {
    let manifest_path = dir.join(MANIFEST);
    if !manifest_path.is_file() {
        return Err(ProjectError::NotAProject(dir.to_owned()));
    }
    let manifest = parse_manifest(&fs::read(&manifest_path).map_err(io_err(&manifest_path))?)?;
    let mut blobs = Blobs::new();
    // A listed snapshot that is not there fails the open in `open_inner`
    // (`MissingSublayer`): the project never opens without one of its layers.
    for id in &manifest.layer_stack {
        let file = dir.join(sublayer_file(id));
        if file.is_file() {
            blobs.insert(id.clone(), fs::read(&file).map_err(io_err(&file))?);
        }
    }
    Ok((manifest, blobs))
}

/// Writes the project into the folder `dir`. `project.json` is the commit
/// point: the snapshots it lists are complete and on disk before it is
/// replaced, and snapshots are removed only after it no longer lists them, so
/// wherever the save stops (crash, kill, power cut), the manifest on disk names
/// snapshots that are all there (each one the previous or the new version).
fn write_dir(
    dir: &Path,
    manifest: &ProjectManifest,
    stage: &Stage,
    skipped: &[SublayerId],
) -> Result<(), ProjectError> {
    let new_folder = !dir.is_dir();
    let sublayers = dir.join(SUBLAYERS);
    // Folders whose entries change before the manifest does: synced before it
    // is replaced, so no listed snapshot can be lost to a power cut after the
    // manifest that lists it reached the disk.
    let mut changed: BTreeSet<PathBuf> = BTreeSet::new();
    if !sublayers.is_dir() {
        changed.insert(dir.to_owned());
    }
    fs::create_dir_all(&sublayers).map_err(io_err(dir))?;
    let mut keep: Vec<PathBuf> = Vec::new();
    for layer in stage.sublayers() {
        let file = dir.join(sublayer_file(layer.id()));
        let folder = file.parent().expect("under sublayers/").to_owned();
        if !folder.is_dir() {
            // New folders for an ID with `/`: their entries in the folders
            // above change too.
            changed.extend(
                folder
                    .ancestors()
                    .skip(1)
                    .take_while(|a| a.starts_with(&sublayers))
                    .map(Path::to_owned),
            );
        }
        let bytes = layer.export_snapshot()?;
        replace_file(&file, |f| f.write_all(&bytes))?;
        changed.insert(folder);
        keep.push(file);
        fault_point()?;
    }
    for folder in &changed {
        sync_dir(folder);
    }
    fault_point()?;
    let json = serde_json::to_vec_pretty(manifest).expect("manifest serializes");
    write_atomic(&dir.join(MANIFEST), &json)?;
    if new_folder {
        sync_parent(dir);
    }
    fault_point()?;
    // A shared folder (`updates/`, bae-sync) is saved into by several
    // people, each with a layer stack of their own (it is not in the CRDT,
    // `docs/spec/sync.md` 2.5): a snapshot this stack does not list may be a
    // layer someone else just added, listed by the manifest they write next.
    // Deleting it would make their project fail to open, so in a shared
    // folder snapshots are never removed.
    if !dir.join(UPDATES).is_dir() {
        keep.extend(skipped.iter().map(|id| dir.join(sublayer_file(id))));
        let keep: BTreeSet<String> = keep.iter().map(|p| path_key(p)).collect();
        remove_stale(&sublayers, &keep)?;
    }
    Ok(())
}

/// `path` as macOS and Windows compare file names ([`crate::file_key`]): a
/// listing may spell a file differently from the path it was written as.
/// Component by component: on Windows a path built with `/`
/// (`sublayers/root.loro`) is the one a listing gives with `\`.
fn path_key(path: &Path) -> String {
    let parts: Vec<_> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
    crate::ids::file_key(&parts.join("/"))
}

/// Removes the sublayer snapshots under `dir` that are not in `keep` (by
/// [`path_key`]): the layers removed from the stack. Runs after the new
/// manifest is in place, so no manifest on disk lists them any more.
fn remove_stale(dir: &Path, keep: &BTreeSet<String>) -> Result<(), ProjectError> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_stale(&path, keep)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some(SUBLAYER_EXT)
            && !keep.contains(&path_key(&path))
        {
            fs::remove_file(&path).map_err(io_err(&path))?;
            fault_point()?;
        }
    }
    Ok(())
}

/// A temporary sibling name that does not collide between processes or machines
/// writing the same project on a NAS: pid, time and a per-process counter.
fn temp_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.tmp-{}-{nanos:x}-{n}", std::process::id()))
}

/// Replaces `path` with what `write` puts in a temporary sibling, which is
/// synced to disk before it is renamed over `path`: a crash or power cut leaves
/// the old file or the new one, never part of one. The rename itself is durable
/// only once the folder is synced ([`sync_dir`]; [`write_atomic`] does both).
///
/// On an SMB share the server does the replacing rename in one step (Samba
/// renames on its own disk, a Windows server replaces in place): other
/// clients see the old file or the new one. A server that refuses it (the
/// target open without delete sharing on a Windows server) fails the save
/// and the old file stays; the temporary file is removed.
fn replace_file(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> Result<(), ProjectError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_err(parent))?;
    }
    let tmp = temp_path(path);
    let written = fs::File::create(&tmp).and_then(|mut f| {
        write(&mut f)?;
        crate::durable::sync_file(&f)
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(io_err(&tmp)(e));
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_err(path)(e)
    })
}

/// Write via a temporary file and rename, so a crash never leaves a half-written
/// file, and sync the folder so the rename is on disk when this returns (where
/// the file system can sync a folder, [`sync_dir`]).
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ProjectError> {
    replace_file(path, |f| f.write_all(bytes))?;
    sync_parent(path);
    Ok(())
}

/// Makes the renames, new entries and removals in the folder `dir` durable, as
/// far as the file system lets it: on Unix a rename reaches the disk only when
/// its folder is synced ([`crate::durable::sync_file`]: on macOS
/// `F_FULLFSYNC`, which also flushes the drive's cache, else `fsync`).
///
/// Best effort: a folder that cannot be opened or synced does not fail the save
/// (SQLite does not check its folder syncs either). The files are already
/// written and synced when this runs. macOS's SMB client answers
/// `F_FULLFSYNC` with `ENOTSUP` and syncs a folder with `fsync` (#1188); what
/// other network shares (NFS) and FUSE mounts answer is untested, and an
/// error there would otherwise fail every save of a project kept on such a
/// share, and stop a folder save before it replaces the manifest. Without the
/// folder sync, a save promises what it promises on Windows.
///
/// Windows has no such step and std cannot open a folder for flushing. NTFS
/// records renames in its metadata journal and replays that journal in order
/// after a crash, but writes it lazily: a power cut right after a save can
/// lose its last renames, which leaves the files the save replaced (each
/// complete: files are flushed with `FlushFileBuffers` before they are renamed),
/// never a later rename without an earlier one. FAT and exFAT drives keep no
/// journal and promise neither.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    {
        let synced = fs::File::open(dir).and_then(|d| crate::durable::sync_file(&d));
        #[cfg(test)]
        let synced = synced.and_then(|()| fault::dir_sync());
        // Ignored on purpose, see above.
        let _ = synced;
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn sync_parent(path: &Path) {
    match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => sync_dir(parent),
        None => sync_dir(Path::new(".")),
    }
}

/// Where a test stops a save, as if the process were killed there: counts the
/// steps of a save on this thread and fails the one [`fault::stop_at`] names.
#[cfg(test)]
mod fault {
    use std::cell::Cell;

    thread_local! {
        static STEP: Cell<usize> = const { Cell::new(0) };
        static STOP_AT: Cell<Option<usize>> = const { Cell::new(None) };
        static FAIL_DIR_SYNC: Cell<bool> = const { Cell::new(false) };
    }

    /// Make every folder sync on this thread fail, as some file systems might.
    pub(super) fn fail_dir_sync(fail: bool) {
        FAIL_DIR_SYNC.set(fail);
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn dir_sync() -> std::io::Result<()> {
        if FAIL_DIR_SYNC.get() {
            // What `fcntl` might answer on a share that does not know it.
            return Err(std::io::Error::other("folder sync failed (test)"));
        }
        Ok(())
    }

    /// Stop the next save at step `n` (0-based); `None` lets saves run.
    pub(super) fn stop_at(n: Option<usize>) {
        STEP.set(0);
        STOP_AT.set(n);
    }

    /// Steps passed since [`stop_at`].
    pub(super) fn steps() -> usize {
        STEP.get()
    }

    pub(super) fn point() -> std::io::Result<()> {
        let step = STEP.get();
        STEP.set(step + 1);
        if STOP_AT.get() == Some(step) {
            return Err(std::io::Error::other("save stopped by the test"));
        }
        Ok(())
    }
}

#[cfg(test)]
fn fault_point() -> Result<(), ProjectError> {
    fault::point().map_err(io_err(Path::new("<fault>")))
}

#[cfg(not(test))]
#[inline(always)]
fn fault_point() -> Result<(), ProjectError> {
    Ok(())
}

fn read_baez(path: &Path) -> Result<(ProjectManifest, Blobs), ProjectError> {
    let file = fs::File::open(path).map_err(io_err(path))?;
    let mut zip = ZipArchive::new(file)?;
    let manifest = parse_manifest(
        &read_entry(&mut zip, MANIFEST)?
            .ok_or_else(|| ProjectError::NotAProject(path.to_owned()))?,
    )?;
    let mut blobs = Blobs::new();
    for id in &manifest.layer_stack {
        if let Some(bytes) = read_entry(&mut zip, &sublayer_file(id))? {
            blobs.insert(id.clone(), bytes);
        }
    }
    Ok((manifest, blobs))
}

fn read_entry<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
) -> Result<Option<Vec<u8>>, ProjectError> {
    match zip.by_name(name) {
        Ok(mut f) => {
            let mut buf = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut buf)
                .map_err(|e| ProjectError::Zip(e.to_string()))?;
            Ok(Some(buf))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The folders of a `.baez` that hold copied files: footage (`assets/`) and
/// fonts (`fonts/`, font packaging).
const BAEZ_FILE_DIRS: [&str; 2] = ["assets/", "fonts/"];

/// Entries a save writes itself: the manifest and the sublayer snapshots
/// (those of sublayers no longer in the stack are dropped, as a folder save
/// removes their files). Everything else in a package is kept.
fn is_project_data(name: &[u8]) -> bool {
    name == MANIFEST.as_bytes()
        || (name.starts_with(SUBLAYERS.as_bytes())
            && name.get(SUBLAYERS.len()) == Some(&b'/')
            && name.ends_with(b".loro"))
}

type Package = ZipArchive<io::BufReader<fs::File>>;

/// The `.baez` a save takes embedded files from. `None` when there is no file
/// at `path` any more: nothing is left to keep. A file that is there but cannot
/// be read as a package fails the save, before anything is written: replacing
/// it would lose what it holds.
fn open_package(path: &Path) -> Result<Option<Package>, ProjectError> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(path)(e)),
    };
    ZipArchive::new(io::BufReader::new(file))
        .map(Some)
        .map_err(|e| {
            ProjectError::Zip(format!(
                "{}: {e}; its embedded files cannot be kept",
                path.display()
            ))
        })
}

/// Writes a `.baez`: the project data, the entries of `package` other than
/// project data (copied raw: same bytes, same compression) unless `assets`
/// has the same name, and `assets`. The package is written to a temporary
/// sibling, synced, and renamed over `path`.
fn write_baez(
    path: &Path,
    manifest: &ProjectManifest,
    stage: &Stage,
    assets: &[BaezAsset],
    package: Option<&Path>,
    skipped: &[SublayerId],
) -> Result<(), ProjectError> {
    for asset in assets {
        if !BAEZ_FILE_DIRS.iter().any(|d| asset.name.starts_with(d))
            || asset.name.split('/').any(|s| s == ".." || s.is_empty())
        {
            return Err(ProjectError::Zip(format!(
                "invalid asset name {:?}",
                asset.name
            )));
        }
    }
    let mut source = match package {
        Some(package) => open_package(package)?,
        None => None,
    };
    let tmp = temp_path(path);
    let written = write_baez_file(&tmp, manifest, stage, assets, source.as_mut(), skipped)
        .and_then(|()| fault_point());
    // Closed before the rename: Windows does not replace a file that is open,
    // and `path` may be the package itself.
    drop(source);
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_err(path)(e)
    })?;
    fault_point()?;
    sync_parent(path);
    Ok(())
}

fn write_baez_file(
    tmp: &Path,
    manifest: &ProjectManifest,
    stage: &Stage,
    assets: &[BaezAsset],
    source: Option<&mut Package>,
    skipped: &[SublayerId],
) -> Result<(), ProjectError> {
    let file = fs::File::create(tmp).map_err(io_err(tmp))?;
    let mut zip = ZipWriter::new(io::BufWriter::new(file));
    let data = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let media = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);

    zip.start_file(MANIFEST, data)?;
    zip.write_all(&serde_json::to_vec_pretty(manifest).expect("manifest serializes"))
        .map_err(io_err(tmp))?;
    for layer in stage.sublayers() {
        zip.start_file(sublayer_file(layer.id()), data)?;
        zip.write_all(&layer.export_snapshot()?)
            .map_err(io_err(tmp))?;
    }
    if let Some(source) = source {
        for i in 0..source.len() {
            let entry = source.by_index_raw(i)?;
            let name = entry.name_raw();
            // A skipped sublayer's snapshot is an entry of its own here:
            // kept as it is ([`Project::skipped_sublayers`]), unless it was
            // the same ID listed twice (written above).
            let skipped_layer = skipped
                .iter()
                .any(|id| stage.sublayer(id).is_none() && sublayer_file(id).as_bytes() == name);
            if (is_project_data(name) && !skipped_layer)
                || assets.iter().any(|a| a.name.as_bytes() == name)
            {
                continue;
            }
            zip.raw_copy_file(entry)?;
        }
    }
    for asset in assets {
        zip.start_file(asset.name.as_str(), media)?;
        let mut src = fs::File::open(&asset.source).map_err(io_err(&asset.source))?;
        io::copy(&mut src, &mut zip).map_err(io_err(&asset.source))?;
    }
    let file = zip
        .finish()?
        .into_inner()
        .map_err(|e| io_err(tmp)(e.into_error()))?;
    // On disk before the rename makes it the project: after a power cut the
    // package is the old one or the new one, never a truncated one.
    crate::durable::sync_file(&file).map_err(io_err(tmp))
}

/// Extracts the entries of the `.baez` at `package` other than project data
/// into the folder `dir` (a save as `.bae`), each through a synced temporary
/// file, before the project data is written there.
fn extract_embedded(package: &Path, dir: &Path) -> Result<(), ProjectError> {
    let Some(mut zip) = open_package(package)? else {
        return Ok(());
    };
    let new_folder = !dir.is_dir();
    let mut folders: BTreeSet<PathBuf> = BTreeSet::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if is_project_data(entry.name_raw()) {
            continue;
        }
        let Some(rel) = entry.enclosed_name() else {
            return Err(ProjectError::Zip(format!(
                "{}: entry {:?} cannot be saved into a folder",
                package.display(),
                String::from_utf8_lossy(entry.name_raw())
            )));
        };
        let out = dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(io_err(&out))?;
            continue;
        }
        replace_file(&out, |f| io::copy(&mut entry, f).map(|_| ()))?;
        if let Some(parent) = out.parent() {
            folders.extend(
                parent
                    .ancestors()
                    .take_while(|a| a.starts_with(dir))
                    .map(Path::to_owned),
            );
        }
    }
    for folder in &folders {
        sync_dir(folder);
    }
    if new_folder && dir.is_dir() {
        sync_parent(dir);
    }
    Ok(())
}

/// Unpack a `.baez` into a `.bae` directory (project data and embedded assets).
pub fn extract_baez(path: impl AsRef<Path>, dir: impl AsRef<Path>) -> Result<(), ProjectError> {
    let (path, dir) = (path.as_ref(), dir.as_ref());
    let file = fs::File::open(path).map_err(io_err(path))?;
    let mut zip = ZipArchive::new(file)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(io_err(&out))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        let mut f = fs::File::create(&out).map_err(io_err(&out))?;
        io::copy(&mut entry, &mut f).map_err(io_err(&out))?;
    }
    Ok(())
}

/// Readable JSON of one sublayer (`bae export-json`): its prim specs as trees.
pub fn export_sublayer_json(stage: &Stage, id: &SublayerId) -> Result<Json, ModelError> {
    let layer = stage
        .sublayer(id)
        .ok_or_else(|| ModelError::UnknownSublayer(id.clone()))?;
    Ok(serde_json::json!({
        "format": "bae.export",
        "version": 1,
        "sublayer": id,
        "prims": layer.to_trees(),
    }))
}

/// Readable JSON of the composed stage (all sublayers flattened, references resolved).
pub fn export_flattened_json(stage: &Stage) -> Json {
    serde_json::json!({
        "format": "bae.export",
        "version": 1,
        "flattened": true,
        "layer_stack": stage.layer_stack(),
        "prims": stage.flatten(),
    })
}

/// Readable JSON of a subtree of the composed stage.
pub fn export_prim_json(stage: &Stage, path: &PrimPath) -> Result<Json, ModelError> {
    stage.require_prim(path)?;
    let tree = stage
        .flatten()
        .into_iter()
        .find_map(|t| find_tree(t, &PrimPath::root(), path));
    Ok(serde_json::json!({
        "format": "bae.export",
        "version": 1,
        "flattened": true,
        "path": path,
        "prims": tree.into_iter().collect::<Vec<_>>(),
    }))
}

fn find_tree(
    tree: crate::prim::PrimTree,
    parent: &PrimPath,
    want: &PrimPath,
) -> Option<crate::prim::PrimTree> {
    let here = parent.child_unchecked(&tree.name);
    if &here == want {
        return Some(tree);
    }
    if !here.is_ancestor_of(want) {
        return None;
    }
    tree.children
        .into_iter()
        .find_map(|c| find_tree(c, &here, want))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuthorId, CommandRegistry, Value};

    fn bump(json: &mut Json) -> Result<(), String> {
        let stack = json["layers"].take();
        json["layer_stack"] = stack;
        Ok(())
    }

    #[test]
    fn migrations_run_in_order_and_newer_versions_are_refused() {
        let old = serde_json::json!({"format": PROJECT_FORMAT, "version": 1, "layers": ["root"]});
        let migrated = migrate(old, &[bump as Migration]).unwrap();
        assert_eq!(migrated["version"], 2);
        assert_eq!(migrated["layer_stack"], serde_json::json!(["root"]));

        let newer = serde_json::json!({"format": PROJECT_FORMAT, "version": 7, "layer_stack": []});
        assert!(matches!(
            parse_manifest(newer.to_string().as_bytes()),
            Err(ProjectError::NewerFormat {
                found: 7,
                supported: 1
            })
        ));
        let wrong = serde_json::json!({"format": "other", "version": 1});
        assert!(matches!(
            parse_manifest(wrong.to_string().as_bytes()),
            Err(ProjectError::Manifest(_))
        ));
    }

    #[test]
    fn unknown_manifest_fields_survive() {
        let json = serde_json::json!({
            "format": PROJECT_FORMAT, "version": 1, "layer_stack": ["root"],
            "future_setting": {"x": 1}
        });
        let m = parse_manifest(json.to_string().as_bytes()).unwrap();
        assert_eq!(m.extra["future_setting"]["x"], 1);
        let back = serde_json::to_value(&m).unwrap();
        assert_eq!(back["future_setting"]["x"], 1);
    }

    /// The paths a save keeps are built with `/` (`sublayer_file`); on
    /// Windows a listing gives the same files with `\`. They must compare
    /// equal, or the save deletes the snapshots it just wrote.
    #[test]
    fn a_path_built_with_slashes_is_the_one_a_listing_gives() {
        let dir = Path::new("film.bae");
        let built = dir.join(sublayer_file(&id("anim/shot010")));
        let listed: PathBuf = ["film.bae", "sublayers", "anim", "shot010.loro"]
            .iter()
            .collect();
        assert_eq!(path_key(&built), path_key(&listed));
        #[cfg(windows)]
        assert_eq!(
            path_key(Path::new(r"C:\Users\RUNNER~1\film.bae\sublayers/root.loro")),
            path_key(Path::new(r"C:\Users\RUNNER~1\film.bae\sublayers\root.loro"))
        );
        assert_ne!(
            path_key(&dir.join(sublayer_file(&id("anim/a")))),
            path_key(&dir.join(sublayer_file(&id("anim/b"))))
        );
    }

    #[test]
    fn sublayer_files_nest_by_id() {
        assert_eq!(
            sublayer_file(&SublayerId::new("anim/shot010").unwrap()),
            "sublayers/anim/shot010.loro"
        );
    }

    fn id(s: &str) -> SublayerId {
        SublayerId::new(s).unwrap()
    }

    /// Sets `/x`'s opacity in `layer`.
    fn set(stage: &mut Stage, layer: &str, value: f64) {
        stage.set_edit_target(&id(layer)).unwrap();
        CommandRegistry::with_builtins()
            .execute(
                stage,
                &AuthorId::new("user:test").unwrap(),
                "attr.set",
                serde_json::json!({"path": "/x", "attr": "opacity",
                    "value": {"type": "float", "value": value}}),
            )
            .unwrap();
    }

    fn opacity(stage: &Stage, layer: &str) -> Option<Value> {
        let layer = stage.sublayer(&id(layer))?;
        layer
            .spec(&PrimPath::new("/x").unwrap())?
            .attrs
            .get("opacity")?
            .value
            .clone()
    }

    /// Stack (strongest first) `[anim/old, b, a, root]`, each layer with a value.
    fn old_project() -> Project {
        let mut stage = Stage::new();
        CommandRegistry::with_builtins()
            .execute(
                &mut stage,
                &AuthorId::new("user:test").unwrap(),
                "prim.create",
                serde_json::json!({"path": "/x", "prim_type": "Layer"}),
            )
            .unwrap();
        for layer in ["a", "b", "anim/old"] {
            stage.create_sublayer(id(layer), 0).unwrap();
        }
        for (layer, v) in [("root", 1.0), ("a", 2.0), ("b", 3.0), ("anim/old", 4.0)] {
            set(&mut stage, layer, v);
        }
        Project::from_stage(stage)
    }

    /// Drops `b` and `anim/old`, adds `c`, `anim/new` and `fx/deep/z` (a new
    /// folder two levels down) and changes `a` and `root`.
    fn edit_to_new(stage: &mut Stage) {
        stage.remove_sublayer(&id("b")).unwrap();
        stage.remove_sublayer(&id("anim/old")).unwrap();
        for layer in ["c", "anim/new", "fx/deep/z"] {
            stage.create_sublayer(id(layer), 0).unwrap();
            set(stage, layer, 9.0);
        }
        set(stage, "a", 20.0);
        set(stage, "root", 10.0);
    }

    fn stack(ids: &[&str]) -> Vec<SublayerId> {
        ids.iter().map(|s| id(s)).collect()
    }

    /// Stops a folder save after every one of its steps in turn (as if the
    /// process were killed there): the project on disk always opens, with the
    /// old layer stack or the new one, and every sublayer its manifest lists is
    /// readable.
    #[test]
    fn an_interrupted_folder_save_leaves_a_manifest_whose_sublayers_are_all_there() {
        let old = stack(&["anim/old", "b", "a", "root"]);
        let new = stack(&["fx/deep/z", "anim/new", "c", "a", "root"]);
        let mut stopped = 0;
        for stop in 0.. {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("Film.bae");
            let mut project = old_project();
            project.save_as(&dir).unwrap();
            edit_to_new(&mut project.stage);

            fault::stop_at(Some(stop));
            let saved = project.save();
            let steps = fault::steps();
            fault::stop_at(None);

            let reopened = Project::open(&dir).unwrap_or_else(|e| {
                panic!("stopped at step {stop}: the project does not open: {e}")
            });
            let on_disk = reopened.stage.layer_stack().to_vec();
            assert!(
                on_disk == old || on_disk == new,
                "stopped at step {stop}: {on_disk:?}"
            );
            for layer in &on_disk {
                assert!(
                    reopened.stage.sublayer(layer).is_some(),
                    "stopped at step {stop}: {layer} not readable"
                );
            }
            if on_disk == new {
                assert_eq!(opacity(&reopened.stage, "a"), Some(Value::Float(20.0)));
                assert_eq!(
                    opacity(&reopened.stage, "fx/deep/z"),
                    Some(Value::Float(9.0))
                );
            }
            if saved.is_ok() {
                assert!(steps <= stop, "the save went past step {stop}");
                assert_eq!(on_disk, new);
                for gone in ["b", "anim/old"] {
                    assert!(!dir.join(sublayer_file(&id(gone))).exists(), "{gone}");
                }
                break;
            }
            stopped += 1;
        }
        // Five snapshots, the folder sync, the manifest, two removals.
        assert_eq!(stopped, 9);
    }

    /// A package save stopped before or after its rename leaves the old package
    /// or the new one, both with the embedded file, and no temporary file.
    #[test]
    fn an_interrupted_package_save_leaves_the_old_package_or_the_new_one() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("clip.bin");
        let bytes: Vec<u8> = (0..300_000u32).map(|i| (i * 31 % 251) as u8).collect();
        fs::write(&media, &bytes).unwrap();
        let baez = tmp.path().join("Film.baez");
        for stop in 0..3 {
            let mut project = old_project();
            project
                .write_baez(
                    &baez,
                    &[BaezAsset {
                        name: "assets/clip.bin".into(),
                        source: media.clone(),
                    }],
                )
                .unwrap();
            let mut project = Project::open(&baez).unwrap();
            edit_to_new(&mut project.stage);
            fault::stop_at(Some(stop));
            let saved = project.save();
            fault::stop_at(None);

            let reopened = Project::open(&baez).unwrap();
            let expect = if stop == 0 {
                stack(&["anim/old", "b", "a", "root"])
            } else {
                stack(&["fx/deep/z", "anim/new", "c", "a", "root"])
            };
            assert_eq!(reopened.stage.layer_stack(), expect, "stop {stop}");
            let mut zip = ZipArchive::new(fs::File::open(&baez).unwrap()).unwrap();
            assert_eq!(
                read_entry(&mut zip, "assets/clip.bin").unwrap(),
                Some(bytes.clone()),
                "stop {stop}"
            );
            let left: Vec<_> = fs::read_dir(tmp.path())
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
                .collect();
            assert!(left.is_empty(), "stop {stop}: {left:?}");
            assert_eq!(saved.is_ok(), stop == 2, "stop {stop}");
        }
    }

    /// In a shared folder (`updates/`), B adds layer `b` and writes its
    /// snapshot; A, whose stack does not have `b`, saves; then B's manifest
    /// (listing `b`) lands. A's save must not have removed `b`'s snapshot, or
    /// the project no longer opens.
    #[test]
    fn in_a_shared_folder_a_save_does_not_remove_snapshots_someone_else_lists() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Shared.bae");
        let mut first = Project::new();
        CommandRegistry::with_builtins()
            .execute(
                &mut first.stage,
                &AuthorId::new("user:test").unwrap(),
                "prim.create",
                serde_json::json!({"path": "/x", "prim_type": "Layer"}),
            )
            .unwrap();
        first.save_as(&dir).unwrap();
        fs::create_dir_all(dir.join(UPDATES)).unwrap();
        let mut alice = Project::open(&dir).unwrap();
        let mut bob = Project::open(&dir).unwrap();

        bob.stage.create_sublayer(id("b"), 0).unwrap();
        set(&mut bob.stage, "b", 5.0);
        // Bob's save writes his snapshots and stops before his manifest.
        fault::stop_at(Some(bob.stage.layer_stack().len()));
        assert!(bob.save().is_err());
        fault::stop_at(None);
        assert!(dir.join(sublayer_file(&id("b"))).is_file());

        set(&mut alice.stage, "root", 7.0);
        alice.save().unwrap();
        // Bob's manifest, as his save writes it next.
        let json = serde_json::to_vec_pretty(&bob.manifest).unwrap();
        write_atomic(&dir.join(MANIFEST), &json).unwrap();

        let reopened = Project::open(&dir).unwrap();
        assert_eq!(reopened.stage.layer_stack(), stack(&["b", "root"]));
        assert_eq!(opacity(&reopened.stage, "b"), Some(Value::Float(5.0)));
        assert_eq!(opacity(&reopened.stage, "root"), Some(Value::Float(7.0)));
    }

    /// Syncing a folder is best effort: a folder that is not there, a path
    /// that is a file, and a file system that refuses the sync (forced here)
    /// do not fail it, and a folder save still replaces its manifest.
    /// A share without `F_FULLFSYNC` (macOS's SMB client answers `ENOTSUP`,
    /// #1188): a new folder, a later save and a package save all go through
    /// the plain sync and reopen complete. A disk error from the sync still
    /// fails the save and leaves the project on disk as it was, with no
    /// temporary file.
    #[test]
    fn a_share_without_a_full_sync_saves_and_a_disk_error_still_fails() {
        use crate::durable::fallbacks;
        use crate::durable::fault::{SyncFault, set_full_sync};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Film.bae");
        let package = tmp.path().join("Film.baez");
        let mut project = old_project();
        let before = fallbacks();
        set_full_sync(Some(SyncFault::Unsupported));
        let first = project.save_as(&dir);
        edit_to_new(&mut project.stage);
        let second = project.save();
        let packed = project.write_baez(&package, &[]);
        set_full_sync(None);
        first.unwrap();
        second.unwrap();
        packed.unwrap();
        assert!(fallbacks() > before, "the plain sync was not used");
        let new = stack(&["fx/deep/z", "anim/new", "c", "a", "root"]);
        for path in [&dir, &package] {
            let reopened = Project::open(path).unwrap();
            assert_eq!(reopened.stage.layer_stack(), new, "{}", path.display());
            assert_eq!(opacity(&reopened.stage, "a"), Some(Value::Float(20.0)));
        }

        set(&mut project.stage, "a", 30.0);
        set_full_sync(Some(SyncFault::DiskError));
        let failed = project.save();
        set_full_sync(None);
        assert!(failed.is_err(), "a disk error did not fail the save");
        let reopened = Project::open(&dir).unwrap();
        assert_eq!(opacity(&reopened.stage, "a"), Some(Value::Float(20.0)));
        set_full_sync(Some(SyncFault::DiskError));
        let failed = project.write_baez(&package, &[]);
        set_full_sync(None);
        assert!(
            failed.is_err(),
            "a disk error did not fail the package save"
        );
        let reopened = Project::open(&package).unwrap();
        assert_eq!(opacity(&reopened.stage, "a"), Some(Value::Float(20.0)));
        let leftovers: Vec<_> = walk(&dir)
            .into_iter()
            .filter(|p| p.to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
        out
    }

    #[test]
    fn a_folder_that_cannot_be_synced_does_not_fail_the_save() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("plain.txt");
        fs::write(&file, b"x").unwrap();
        sync_dir(&tmp.path().join("missing"));
        sync_dir(&file);
        sync_parent(&tmp.path().join("missing").join("project.json"));

        let dir = tmp.path().join("Film.bae");
        let mut project = old_project();
        project.save_as(&dir).unwrap();
        edit_to_new(&mut project.stage);
        fault::fail_dir_sync(true);
        let saved = project.save();
        fault::fail_dir_sync(false);
        saved.unwrap();
        let reopened = Project::open(&dir).unwrap();
        assert_eq!(
            reopened.stage.layer_stack(),
            stack(&["fx/deep/z", "anim/new", "c", "a", "root"])
        );
    }
}

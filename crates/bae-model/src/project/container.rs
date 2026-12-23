//! The single file of a project (`.bae`, `.baez`): a zip of the folder
//! layout. Embedded files come first, the project data last, so a save of a
//! package with much footage copies the file as it is (a clone, or a copy the
//! file server makes itself, where there is one) and writes only its end.

use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::tail::{self, AtEnd, ProjectZip, SavingLock};
use super::{
    BaezAsset, Blobs, MANIFEST, ProjectError, ProjectManifest, io_err, parse_manifest,
    sublayer_file,
};

/// The folders of a package that hold copied files: footage (`assets/`) and
/// fonts (`fonts/`, font packaging).
pub(super) const FILE_DIRS: [&str; 2] = ["assets/", "fonts/"];

/// What the zip's comment says before the project's ID ([`file_id`]).
pub(super) const ID_MARK: &str = "bae-project ";

/// Embedded files of this size in all are kept by copying the whole package
/// and writing its end, not entry by entry.
const COPY_WHOLE: u64 = 4 << 20;

/// Level the project data is deflated with: Loro's snapshots shrink nearly as
/// much as at the default level, in a third of the time.
const DATA_LEVEL: i64 = 3;

/// The last whole save in a project's file.
pub(super) struct Package {
    zip: ProjectZip,
    /// Where it ends in the file.
    pub end: u64,
    /// Another save follows that is not whole.
    pub torn: bool,
}

impl std::ops::Deref for Package {
    type Target = ProjectZip;
    fn deref(&self) -> &ProjectZip {
        &self.zip
    }
}

impl std::ops::DerefMut for Package {
    fn deref_mut(&mut self) -> &mut ProjectZip {
        &mut self.zip
    }
}

/// Opens the zip in `file`, the project file at `path`.
fn open_zip(file: &fs::File, path: &Path, search: bool) -> Result<Package, zip::result::ZipError> {
    let found = tail::open(file, &|| SavingLock::ended(path), search)?;
    Ok(Package {
        zip: found.zip,
        end: found.end,
        torn: found.torn,
    })
}

/// The zip in `file`, the project file at `path`: its last whole save, if one
/// is going on or was interrupted.
pub fn project_zip(file: &fs::File, path: &Path) -> Result<ProjectZip, ProjectError> {
    Ok(open_zip(file, path, true)?.zip)
}

/// Length and modification time of a file, to tell whether someone wrote it
/// since.
pub(super) type Stamp = Option<(u64, Option<std::time::SystemTime>)>;

pub(super) fn stamp(path: &Path) -> Stamp {
    fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
}

/// The ID of the project in the single file at `path`: every place a project
/// is saved to has its own, and it stays the same through saves there. The
/// folder with the edits of those who have the file open notes it too, so
/// the edits of another project that was at this path are never taken for
/// this one's. `None`: a file of an earlier version (or none, or not a
/// project).
pub fn file_id(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    id_of(&open_zip(&file, path, false).ok()?.zip)
}

pub(super) fn id_of<R: Read + Seek>(zip: &ZipArchive<R>) -> Option<String> {
    let comment = std::str::from_utf8(zip.comment()).ok()?;
    let id = comment.strip_prefix(ID_MARK)?.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

/// A new project ID: random (the standard library's hash keys, seeded by the
/// system), time and process.
pub(super) fn new_id() -> String {
    use std::hash::{BuildHasher as _, Hasher as _, RandomState};
    let part = || {
        let mut h = RandomState::new().build_hasher();
        h.write_u32(std::process::id());
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.finish()
    };
    format!("{:016x}{:016x}", part(), part())
}

/// What is read of a project's file when it is opened.
pub(super) struct Contents {
    pub manifest: ProjectManifest,
    /// The sublayer snapshots the manifest lists.
    pub blobs: Blobs,
    pub id: Option<String>,
    /// There are footage or fonts in it.
    pub holds_files: bool,
    /// The last save was interrupted; this is the one before.
    pub unfinished: bool,
}

pub(super) fn read(path: &Path) -> Result<Contents, ProjectError> {
    crate::durable::read_again(|| read_once(path), ProjectError::io)
}

fn read_once(path: &Path) -> Result<Contents, ProjectError> {
    let file = fs::File::open(path).map_err(io_err(path))?;
    let mut zip = open_zip(&file, path, true)?;
    let mut unfinished = zip.torn && !SavingLock::is_held(path);
    // Or it was finished just now; a share may say for a moment that there is
    // more in the file than it gives.
    for wait in [0, 300, 1000] {
        if !unfinished {
            break;
        }
        if !cfg!(test) {
            std::thread::sleep(std::time::Duration::from_millis(wait));
        }
        zip = open_zip(&fs::File::open(path).map_err(io_err(path))?, path, true)?;
        unfinished = zip.torn && !SavingLock::is_held(path);
    }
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
    let id = id_of(&zip);
    let holds_files = holds_files(&zip);
    Ok(Contents {
        manifest,
        blobs,
        id,
        holds_files,
        unfinished,
    })
}

/// Whether there are footage or fonts in it.
pub(super) fn holds_files(package: &Package) -> bool {
    package
        .file_names()
        .filter_map(Result::ok)
        .any(|name| !name.ends_with('/') && FILE_DIRS.iter().any(|dir| name.starts_with(dir)))
}

/// Memory reserved before something is read.
const MOST_RESERVED: u64 = 64 << 20;

pub(super) fn read_entry<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
) -> Result<Option<Vec<u8>>, ProjectError> {
    match zip.by_name(name) {
        Ok(mut f) => {
            // The size is what the file says: a damaged one says anything.
            let mut buf = Vec::with_capacity(f.size().min(MOST_RESERVED) as usize);
            f.read_to_end(&mut buf).map_err(zip::result::ZipError::Io)?;
            Ok(Some(buf))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The documents in a project's file or folder (`sublayers/root.loro`,
/// `history.loro`, `branches/…`), for readers that follow them (bae-sync).
pub struct ProjectDocs(Place);

enum Place {
    Folder(PathBuf),
    /// `None`: there is no file.
    File(PathBuf, Option<Box<Package>>),
}

impl std::fmt::Debug for ProjectDocs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Place::Folder(path) | Place::File(path, _)) = &self.0;
        f.debug_tuple("ProjectDocs").field(path).finish()
    }
}

impl ProjectDocs {
    /// Of the project at `location`. Nothing there: it has no documents.
    pub fn open(location: &Path) -> Result<Self, ProjectError> {
        Ok(ProjectDocs(if location.is_dir() {
            Place::Folder(location.to_owned())
        } else {
            let package = open_package(location)?.map(Box::new);
            Place::File(location.to_owned(), package)
        }))
    }

    /// The file's project ID ([`file_id`]).
    pub fn id(&self) -> Option<String> {
        match &self.0 {
            Place::File(_, Some(package)) => id_of(package),
            _ => None,
        }
    }

    /// The names of the documents in a single file (none for a folder, which
    /// is listed as one).
    pub fn names(&self) -> Vec<String> {
        let Place::File(_, Some(package)) = &self.0 else {
            return Vec::new();
        };
        package
            .file_names()
            .filter_map(|n| Some(n.ok()?.into_owned()))
            .filter(|n| n.ends_with(".loro") && !FILE_DIRS.iter().any(|d| n.starts_with(d)))
            .collect()
    }

    /// Whether there are footage or fonts in a single file.
    pub fn holds_files(&self) -> bool {
        matches!(&self.0, Place::File(_, Some(package)) if holds_files(package))
    }

    /// A document's snapshot; `None` if there is none of that name.
    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, ProjectError> {
        match &mut self.0 {
            Place::Folder(dir) => {
                let path = dir.join(name);
                match fs::read(&path) {
                    Ok(bytes) => Ok(Some(bytes)),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                    Err(e) => Err(io_err(&path)(e)),
                }
            }
            Place::File(_, Some(package)) => read_entry(package, name),
            Place::File(_, None) => Ok(None),
        }
    }
}

/// The package a save takes embedded files from. `None` when there is no file
/// at `path` any more: nothing is left to keep. A file that is there but cannot
/// be read as a package fails the save, before anything is written: replacing
/// it would lose what it holds.
pub(super) fn open_package(path: &Path) -> Result<Option<Package>, ProjectError> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(path)(e)),
    };
    open_zip(&file, path, true).map(Some).map_err(|e| {
        ProjectError::Zip(format!(
            "{}: {e}; its embedded files cannot be kept",
            path.display()
        ))
    })
}

/// `assets` may go into a package under their names.
pub(super) fn check_names(assets: &[BaezAsset]) -> Result<(), ProjectError> {
    for asset in assets {
        if !FILE_DIRS.iter().any(|d| asset.name.starts_with(d))
            || asset.name.split('/').any(|s| s == ".." || s.is_empty())
        {
            return Err(ProjectError::Zip(format!(
                "invalid asset name {:?}",
                asset.name
            )));
        }
    }
    Ok(())
}

/// Progress of copying files into a package: bytes copied, bytes in all, the
/// entry at hand.
pub type CopyProgress<'a> = &'a (dyn Fn(u64, u64, &str) + Sync);

/// Writes a document of the project, by its name in the package.
pub(super) type Put<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<(), ProjectError>;

/// What goes into a package, besides the entries of `source` that stay.
pub(super) struct Entries<'a> {
    /// The package whose entries stay, unless `drop` says otherwise, and
    /// where it is.
    pub source: Option<(&'a Path, Package)>,
    /// Entries of `source` that are written anew or go.
    pub drop: &'a dyn Fn(&[u8]) -> bool,
    /// Files copied in.
    pub assets: &'a [BaezAsset],
    pub id: &'a str,
    pub progress: Option<CopyProgress<'a>>,
    pub cancel: Option<&'a std::sync::atomic::AtomicBool>,
}

/// Writes a package to `tmp`: the entries that stay, `assets`, then what
/// `data` writes; synced to disk.
pub(super) fn write(
    tmp: &Path,
    entries: Entries<'_>,
    data: impl FnOnce(Put<'_>) -> Result<(), ProjectError>,
) -> Result<(), ProjectError> {
    write_entries(tmp, entries, data).map_err(|e| e.of(tmp))
}

fn write_entries(
    tmp: &Path,
    entries: Entries<'_>,
    data: impl FnOnce(Put<'_>) -> Result<(), ProjectError>,
) -> Result<(), ProjectError> {
    let Entries {
        source,
        drop,
        assets,
        id,
        progress,
        cancel,
    } = entries;
    let goes = |name: &[u8]| drop(name) || assets.iter().any(|a| a.name.as_bytes() == name);
    let stopped = || cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Acquire));
    let create =
        || Ok::<_, ProjectError>(ZipWriter::new(fs::File::create(tmp).map_err(io_err(tmp))?));
    let mut zip = match source {
        Some((path, package))
            if kept_size(&package, &goes)? >= COPY_WHOLE && !mostly_waste(&package, &goes)? =>
        {
            append_to_copy(path, &package, tmp, &goes, progress, cancel)?
        }
        Some((_, mut package)) => {
            let mut zip = create()?;
            for i in 0..package.len() {
                if stopped() {
                    return Err(ProjectError::Cancelled);
                }
                let entry = package.by_index_raw(i)?;
                if !goes(entry.name_raw()) {
                    zip.raw_copy_file(entry)?;
                }
            }
            zip
        }
        None => create()?,
    };
    zip.set_raw_comment(format!("{ID_MARK}{id}").into_bytes().into_boxed_slice())?;
    copy_in(&mut zip, assets, progress, cancel)?;
    write_data(&mut zip, tmp, data)?;
    let file = zip.finish()?;
    // On disk before the rename makes it the project: after a power cut the
    // package is the old one or the new one, never a truncated one.
    crate::durable::sync_file(&file).map_err(io_err(tmp))
}

/// [`write`] at the end of the project's file itself, which `at_end` holds.
/// `None`: another file is in its place by now.
pub(super) fn write_at_end(
    at_end: AtEnd<'_>,
    entries: Entries<'_>,
    data: impl FnOnce(Put<'_>) -> Result<(), ProjectError>,
) -> Result<Option<Stamp>, ProjectError> {
    let Entries {
        source,
        drop,
        assets,
        id,
        progress,
        cancel,
    } = entries;
    let path = source.map(|(path, _)| path.to_owned()).unwrap_or_default();
    let goes = |name: &[u8]| drop(name) || assets.iter().any(|a| a.name.as_bytes() == name);
    // What `data` is about to write is known by its names only then: the
    // records of the older ones go (`drop` says so).
    at_end.write(id, &goes, |zip| {
        copy_in(zip, assets, progress, cancel)?;
        write_data(zip, &path, data)
    })
}

/// The documents and the manifest.
fn write_data<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    path: &Path,
    data: impl FnOnce(Put<'_>) -> Result<(), ProjectError>,
) -> Result<(), ProjectError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(DATA_LEVEL));
    data(&mut |name, bytes| {
        let large = bytes.len() as u64 >= u64::from(u32::MAX);
        zip.start_file(name, options.large_file(large))?;
        zip.write_all(bytes).map_err(io_err(path))
    })
}

/// Writes the project file at `path` anew without what nothing is in any more,
/// if that is more than a quarter of a large one: for whoever closes it last.
/// `false`: there was nothing to do, or somebody reads it (Windows does not
/// put another file in its place then).
pub fn tidy(
    path: &Path,
    progress: Option<CopyProgress<'_>>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<bool, ProjectError> {
    let len = fs::metadata(path).map_err(io_err(path))?.len();
    if !tail::worth_it(path, len) {
        return Ok(false);
    }
    let Some(saving) = SavingLock::take(path, cancel) else {
        return Ok(false);
    };
    let seen = stamp(path);
    let Some(package) = open_package(path)?.filter(|p| wasteful(p).unwrap_or(false)) else {
        return Ok(false);
    };
    let id = id_of(&package.zip).unwrap_or_else(new_id);
    let tmp = super::temp_path(path);
    let entries = Entries {
        source: Some((path, package)),
        drop: &|_| false,
        assets: &[],
        id: &id,
        progress,
        cancel,
    };
    let done = write(&tmp, entries, |_| Ok(())).and_then(|()| {
        let still = || stamp(path) == seen && saving.is_ours();
        match put_in_place_while(&tmp, path, &still) {
            Err(e) if in_use(&e) => Ok(false),
            done => done.map_err(io_err(path)),
        }
    });
    if !matches!(done, Ok(true)) {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// Bytes of the entries that stay (from the directory: nothing else is read).
fn kept_size(package: &Package, goes: &dyn Fn(&[u8]) -> bool) -> Result<u64, ProjectError> {
    let mut total = 0;
    for i in 0..package.len() {
        let entry = package.by_index_data(i)?;
        if !goes(entry.name_raw()) {
            total += entry.compressed_size();
        }
    }
    Ok(total)
}

/// What the bytes of a package are.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Share {
    /// Of all entries.
    pub used: u64,
    /// Of the footage and fonts among them.
    pub files: u64,
    /// Nothing is in them any more.
    pub waste: u64,
}

pub(super) fn share(package: &ProjectZip) -> Result<Share, ProjectError> {
    let mut share = Share::default();
    for i in 0..package.len() {
        let entry = package.by_index_data(i)?;
        share.used += entry.compressed_size();
        let name = entry.name_raw();
        if FILE_DIRS.iter().any(|dir| name.starts_with(dir.as_bytes())) {
            share.files += entry.compressed_size();
        }
    }
    share.waste = package.central_directory_start().saturating_sub(share.used);
    Ok(share)
}

/// Nothing is in more than a quarter of the package.
pub(super) fn wasteful(package: &ProjectZip) -> Result<bool, ProjectError> {
    share(package).map(|share| share.waste > share.used / 4)
}

/// Copying the whole package would keep more than a quarter of it that nothing
/// is in: footage that goes, or went before ([`append_to_copy`]).
fn mostly_waste(package: &ProjectZip, goes: &dyn Fn(&[u8]) -> bool) -> Result<bool, ProjectError> {
    let (mut used, mut gone) = (0, 0);
    for i in 0..package.len() {
        let entry = package.by_index_data(i)?;
        used += entry.compressed_size();
        if entry.name_raw().starts_with(b"assets/") && goes(entry.name_raw()) {
            gone += entry.compressed_size();
        }
    }
    let empty = package.central_directory_start().saturating_sub(used);
    Ok((empty + gone).saturating_mul(4) > used)
}

/// Copies the whole package to `tmp` and opens it for writing where its last
/// entries that go were (the project data, in a package this version wrote).
/// Others that go, further in front, only leave the directory: their bytes
/// stay behind once (a package an earlier version wrote has its project data
/// first), the next save writes it at the end.
fn append_to_copy(
    path: &Path,
    package: &Package,
    tmp: &Path,
    goes: &dyn Fn(&[u8]) -> bool,
    progress: Option<CopyProgress<'_>>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<ZipWriter<fs::File>, ProjectError> {
    // By place in the file: how many entries at its end go, and where they start.
    let mut entries = Vec::with_capacity(package.len());
    for i in 0..package.len() {
        let entry = package.by_index_data(i)?;
        entries.push((entry.header_start(), i, goes(entry.name_raw())));
    }
    entries.sort_unstable();
    let last_kept = entries.iter().rposition(|(.., go)| !go);
    let tail = &entries[last_kept.map_or(0, |i| i + 1)..];
    // In the directory they must be the last ones too, for `abort_file`.
    let in_order = tail
        .iter()
        .enumerate()
        .all(|(k, (_, i, _))| *i == package.len() - tail.len() + k);
    let tail_len = if in_order { tail.len() } else { 0 };
    let start = tail
        .first()
        .map_or(package.central_directory_start(), |(at, ..)| *at);

    copy_file(path, tmp, progress, cancel)?;
    writable(tmp)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(tmp)
        .map_err(io_err(tmp))?;
    let end = file.try_clone().map_err(io_err(tmp))?;
    if package.torn {
        end.set_len(package.end).map_err(io_err(tmp))?;
    }
    let mut zip = ZipWriter::new_append(file)?;
    for _ in 0..tail_len {
        zip.abort_file()?;
    }
    for (_, i, go) in &entries[..entries.len() - tail_len] {
        if *go {
            zip.hide_file(&package.by_index_data(*i)?.name()?)?;
        }
    }
    // What was there (the old project data and directory) goes: nothing may
    // follow the new directory.
    let keep = if tail_len > 0 {
        start
    } else {
        package.central_directory_start()
    };
    end.set_len(keep).map_err(io_err(tmp))?;
    Ok(zip)
}

/// Copies the file `from` to `to` the way the system does it best (a clone, a
/// copy the file server makes itself). That may take minutes and cannot be
/// interrupted: it runs on a thread of its own, whose copy goes when it ends
/// if it was not waited for.
fn copy_file(
    from: &Path,
    to: &Path,
    progress: Option<CopyProgress<'_>>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(), ProjectError> {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::RecvTimeoutError;
    let total = fs::metadata(from).map_or(0, |m| m.len());
    let (done, rx) = std::sync::mpsc::channel();
    let (source, copy) = (from.to_owned(), to.to_owned());
    let spawned = std::thread::Builder::new()
        .name("bae-copy".into())
        .spawn(move || {
            let copied = fs::copy(&source, &copy);
            if done.send(copied).is_err() {
                let _ = fs::remove_file(&copy);
            }
        });
    if spawned.is_err() {
        return fs::copy(from, to).map(drop).map_err(io_err(to));
    }
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(50)) {
            Ok(copied) => return copied.map(drop).map_err(io_err(to)),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io_err(to)(io::Error::other("the copy stopped")));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err(ProjectError::Cancelled);
        }
        if let Some(progress) = progress {
            // Nothing is known of a copy the server makes until it is there.
            let copied = fs::metadata(to).map_or(0, |m| m.len().min(total));
            progress(copied, total, "");
        }
    }
}

/// A copy of a read-only file is read-only; the save writes into it.
fn writable(path: &Path) -> Result<(), ProjectError> {
    let mut permissions = fs::metadata(path).map_err(io_err(path))?.permissions();
    if permissions.readonly() {
        #[allow(clippy::permissions_set_readonly_false)] // our own temporary file
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions).map_err(io_err(path))?;
    }
    Ok(())
}

/// Copies `assets` into `zip`, uncompressed (decoders read them in place).
fn copy_in<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    assets: &[BaezAsset],
    progress: Option<CopyProgress<'_>>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(), ProjectError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);
    let size = |a: &BaezAsset| fs::metadata(&a.source).map_or(0, |m| m.len());
    let total = if progress.is_some() {
        assets.iter().map(size).sum()
    } else {
        0
    };
    let mut copied = 0;
    let mut buf = vec![0; if assets.is_empty() { 0 } else { 1 << 20 }];
    for asset in assets {
        let mut source = fs::File::open(&asset.source).map_err(io_err(&asset.source))?;
        zip.start_file(asset.name.as_str(), options)?;
        loop {
            if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Acquire)) {
                return Err(ProjectError::Cancelled);
            }
            if let Some(progress) = progress {
                progress(copied, total, &asset.name);
            }
            let n = match source.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(io_err(&asset.source)(e)),
            };
            zip.write_all(&buf[..n])
                .map_err(io_err(Path::new(&asset.name)))?;
            copied += n as u64;
        }
    }
    Ok(())
}

/// Renames `tmp` over `path`. Windows refuses while another program has
/// `path` open (a virus scanner, a colleague's BAE reading it on the share),
/// and so does a Mac on a share where a Windows computer has: it passes, tried
/// again for a few seconds.
pub(super) fn put_in_place(tmp: &Path, path: &Path) -> io::Result<()> {
    put_in_place_while(tmp, path, &|| true).map(drop)
}

/// [`put_in_place`] as long as `still`: asked right before each try. `false`:
/// it was not, and nothing was replaced.
pub(super) fn put_in_place_while(
    tmp: &Path,
    path: &Path,
    still: &dyn Fn() -> bool,
) -> io::Result<bool> {
    let started = std::time::Instant::now();
    loop {
        if !still() {
            return Ok(false);
        }
        let done = rename(tmp, path);
        let Err(e) = done else {
            return Ok(true);
        };
        let wait = match is_going(path) {
            true => IN_USE_WAIT * 12,
            false => IN_USE_WAIT,
        };
        if !in_use(&e) || started.elapsed() >= wait {
            return Err(e);
        }
        std::thread::sleep(IN_USE_WAIT / 50);
    }
}

const IN_USE_WAIT: std::time::Duration =
    std::time::Duration::from_secs(if cfg!(test) { 1 } else { 5 });

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(test)]
    if super::tail::tests::READ_BY_OTHERS.get() {
        let code = if cfg!(windows) { 5 } else { 16 };
        return Err(io::Error::from_raw_os_error(code));
    }
    fs::rename(from, to)
}

/// The file at `path` cannot even be read: it is removed as soon as whoever has
/// it open closes it. Then a new one is the only one there is.
pub(super) fn is_going(path: &Path) -> bool {
    fs::File::open(path).is_err_and(|e| in_use(&e))
}

/// Access denied, a sharing violation or a lock violation on Windows; busy
/// elsewhere, which a Mac says of a file on a share that a Windows computer has
/// open (a rename on its own disks does not mind open files).
pub(super) fn in_use(e: &io::Error) -> bool {
    match cfg!(windows) {
        true => matches!(e.raw_os_error(), Some(5 | 32 | 33)),
        false => e.kind() == io::ErrorKind::ResourceBusy,
    }
}

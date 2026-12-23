//! Reading a `.baez` in place: embedded assets are found by name and read
//! straight from the container (media entries are stored uncompressed, so an
//! entry is a plain byte range of the file), without unpacking the package.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bae_model::project::{ProjectZip, project_zip};
use bae_model::{ProjectError, durable};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use zip::CompressionMethod;

use crate::error::{PackageError, io_err};

/// Prefix of embedded asset entries.
pub const ASSETS_DIR: &str = "assets/";

/// The folder an entry has to itself (`assets/shot/`: a sequence's frames, a
/// model and its textures); `None`: it is right in `assets/`.
pub(crate) fn own_folder(entry: &str) -> Option<String> {
    let rest = entry.strip_prefix(ASSETS_DIR)?;
    let (folder, _) = rest.split_once('/')?;
    Some(format!("{ASSETS_DIR}{folder}/"))
}

/// One embedded file of a `.baez`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackagedEntry {
    /// Entry name, `/`-separated (`assets/footage/a.mov`).
    pub name: String,
    /// Uncompressed size in bytes.
    pub size: u64,
    /// Byte offset of the data in the container. For stored entries the data is
    /// the file itself: read `size` bytes at `offset`.
    pub offset: u64,
    /// Stored uncompressed (directly readable in place).
    pub stored: bool,
    /// CRC-32 of the content.
    pub crc32: u32,
}

/// An open `.baez`: the list of embedded assets with their byte ranges.
#[derive(Clone, Debug)]
pub struct PackageReader {
    path: PathBuf,
    entries: BTreeMap<String, PackagedEntry>,
    /// Length and modification time of the file indexed: a package saved
    /// again since (by someone else editing it too) is indexed again for
    /// each entry opened, its byte ranges may have moved.
    stamp: Option<Stamp>,
}

type Stamp = (u64, Option<std::time::SystemTime>);

fn stamp_of(file: &fs::File) -> Option<Stamp> {
    file.metadata().ok().map(|m| (m.len(), m.modified().ok()))
}

fn packaged(entry: &zip::read::ZipFile<'_, impl Read>) -> Result<PackagedEntry, PackageError> {
    let name = entry.name()?.into_owned();
    let offset = entry
        .data_start()
        .ok_or_else(|| PackageError::Zip(format!("{name}: data offset unknown")))?;
    Ok(PackagedEntry {
        name,
        size: entry.size(),
        offset,
        stored: entry.compression() == CompressionMethod::Stored,
        crc32: entry.crc32(),
    })
}

/// The zip in `file`, the project at `path`: the last whole save in it.
fn zip_in(file: &fs::File, path: &Path) -> Result<ProjectZip, PackageError> {
    project_zip(file, path).map_err(|error| match error {
        ProjectError::Zip(e) => PackageError::Zip(e),
        e => e.into(),
    })
}

impl PackageReader {
    /// Index the assets and fonts embedded in a `.baez` (project data is read
    /// by `bae_model::Project::open`).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PackageError> {
        let path = path.as_ref();
        durable::read_again(|| Self::open_once(path), PackageError::io)
    }

    fn open_once(path: &Path) -> Result<Self, PackageError> {
        let path = path.to_owned();
        let file = fs::File::open(&path).map_err(io_err(&path))?;
        let stamp = stamp_of(&file);
        let mut zip = zip_in(&file, &path)?;
        let mut entries = BTreeMap::new();
        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name()?.into_owned();
            let packed = name.starts_with(ASSETS_DIR) || name.starts_with(crate::fonts::FONTS_DIR);
            if !packed || !is_safe_name(&name) {
                continue;
            }
            entries.insert(name, packaged(&entry)?);
        }
        Ok(PackageReader {
            path,
            entries,
            stamp,
        })
    }

    /// `name`'s entry in `file`, the package opened now: as indexed, or,
    /// if the package was saved again since, as it is now.
    fn current(&self, file: &fs::File, name: &str) -> Result<PackagedEntry, PackageError> {
        let entry = self.require(name)?;
        let now = stamp_of(file);
        if now.is_none() || now == self.stamp {
            return Ok(entry.clone());
        }
        let handle = file.try_clone().map_err(io_err(&self.path))?;
        let mut zip = zip_in(&handle, &self.path)?;
        let found = zip.by_name(name)?;
        packaged(&found)
    }

    /// It has another name now.
    pub(crate) fn moved_to(&mut self, path: &Path) {
        self.path = path.to_owned();
    }

    /// The `.baez` file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Embedded assets and fonts, by name.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &PackagedEntry> {
        self.entries.values()
    }

    pub fn entry(&self, name: &str) -> Option<&PackagedEntry> {
        self.entries.get(name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// A reader over a stored entry's bytes, with its own file handle (several
    /// can be open at once, e.g. one per decoder thread).
    pub fn open_entry(&self, name: &str) -> Result<EntryReader, PackageError> {
        durable::read_again(|| self.open_entry_once(name), PackageError::io)
    }

    fn open_entry_once(&self, name: &str) -> Result<EntryReader, PackageError> {
        self.require(name)?;
        let mut file = fs::File::open(&self.path).map_err(io_err(&self.path))?;
        let entry = self.current(&file, name)?;
        if !entry.stored {
            return Err(PackageError::Zip(format!(
                "{name} is compressed; use read_entry or materialize"
            )));
        }
        file.seek(SeekFrom::Start(entry.offset))
            .map_err(io_err(&self.path))?;
        Ok(EntryReader {
            file,
            start: entry.offset,
            len: entry.size,
            pos: 0,
            path: self.path.clone(),
            name: entry.name,
            crc32: entry.crc32,
        })
    }

    /// The whole entry in memory (small files; any compression).
    pub fn read_entry(&self, name: &str) -> Result<Vec<u8>, PackageError> {
        let entry = self.require(name)?;
        let mut buf = Vec::with_capacity(entry.size.min(64 << 20) as usize);
        if entry.stored {
            self.open_entry(name)?
                .read_to_end(&mut buf)
                .map_err(io_err(&self.path))?;
        } else {
            let file = fs::File::open(&self.path).map_err(io_err(&self.path))?;
            let mut zip = zip_in(&file, &self.path)?;
            zip.by_name(name)?
                .read_to_end(&mut buf)
                .map_err(io_err(&self.path))?;
        }
        Ok(buf)
    }

    /// Copy an entry out to `dest` (for decoders that need a file path).
    pub fn extract_entry(&self, name: &str, dest: &Path) -> Result<(), PackageError> {
        let entry = self.require(name)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        // Of its own: two threads may take out the same file at once.
        static PARTS: AtomicU64 = AtomicU64::new(0);
        let tmp = dest.with_file_name(format!(
            ".{}.part-{}-{}",
            dest.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            std::process::id(),
            PARTS.fetch_add(1, Ordering::Relaxed)
        ));
        let mut out = fs::File::create(&tmp).map_err(io_err(&tmp))?;
        let copied = if entry.stored {
            io::copy(&mut self.open_entry(name)?, &mut out)
        } else {
            let file = fs::File::open(&self.path).map_err(io_err(&self.path))?;
            let mut zip = zip_in(&file, &self.path)?;
            let mut src = zip.by_name(name)?;
            io::copy(&mut src, &mut out)
        };
        copied.map_err(io_err(&tmp))?;
        drop(out);
        fs::rename(&tmp, dest).map_err(io_err(dest))
    }

    /// The entry as a file under `cache_dir` (same relative name), extracting it
    /// on first use. Reuses an earlier extraction of the same size.
    pub fn materialize(&self, name: &str, cache_dir: &Path) -> Result<PathBuf, PackageError> {
        let entry = self.require(name)?;
        let dest = name
            .split('/')
            .fold(cache_dir.to_owned(), |p, seg| p.join(seg));
        if fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() == entry.size) {
            return Ok(dest);
        }
        self.extract_entry(name, &dest)?;
        Ok(dest)
    }

    fn require(&self, name: &str) -> Result<&PackagedEntry, PackageError> {
        self.entries
            .get(name)
            .ok_or_else(|| PackageError::NoSuchEntry(name.to_owned()))
    }
}

/// `Read + Seek` over one stored entry of a `.baez`.
#[derive(Debug)]
pub struct EntryReader {
    file: fs::File,
    start: u64,
    len: u64,
    pos: u64,
    path: PathBuf,
    name: String,
    crc32: u32,
}

impl EntryReader {
    /// The same bytes in the package opened again. Somebody may have saved it
    /// since: they may be somewhere else in it.
    fn reopen(&mut self) -> io::Result<()> {
        let mut file = fs::File::open(&self.path)?;
        let find = || {
            let mut zip = zip_in(&file, &self.path)?;
            let entry = zip.by_name(&self.name)?;
            packaged(&entry)
        };
        let entry = find().map_err(|e: PackageError| match e {
            PackageError::Io { source, .. } => source,
            e => io::Error::other(e),
        })?;
        if (entry.size, entry.crc32, entry.stored) != (self.len, self.crc32, true) {
            return Err(io::Error::other(format!("{} was replaced", self.name)));
        }
        file.seek(SeekFrom::Start(entry.offset + self.pos))?;
        (self.file, self.start) = (file, entry.offset);
        Ok(())
    }

    /// Entry size in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Read for EntryReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        if left == 0 || buf.is_empty() {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(left) as usize;
        let mut read = self.file.read(&mut buf[..n]);
        for wait in [0, 200, 1000, 3000] {
            if !read.as_ref().is_err_and(durable::came_loose) {
                break;
            }
            durable::opening_again(Duration::from_millis(wait));
            read = self.reopen().and_then(|()| self.file.read(&mut buf[..n]));
        }
        let read = read?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl Seek for EntryReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before start"))?;
        self.file.seek(SeekFrom::Start(self.start + target))?;
        self.pos = target;
        Ok(target)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use bae_model::Project;
    use bae_model::project::{BaezAsset, WriteJob};

    /// The file of an entry that is being read comes loose (a share lets go of
    /// it when somebody puts another one in its place): the rest of the entry
    /// comes from the one there now, where it is somewhere else.
    #[test]
    fn an_entry_goes_on_in_the_package_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.baez");
        let footage = |name: &str, byte: u8, len: usize| {
            let source = dir.path().join(format!("{byte}.{name}"));
            fs::write(&source, vec![byte; len]).unwrap();
            BaezAsset {
                name: format!("assets/{name}"),
                source,
            }
        };
        let mut project = Project::new();
        let save = |project: &mut Project, files| {
            let contents = project.contents().embed(files);
            let saved = contents.write(&path, WriteJob::default()).unwrap();
            project.saved(&saved);
        };
        save(
            &mut project,
            vec![
                footage("before.mov", 1, 200_000),
                footage("a.mov", 2, 200_000),
            ],
        );
        let package = PackageReader::open(&path).unwrap();
        let mut entry = package.open_entry("assets/a.mov").unwrap();
        let mut start = vec![0; 50_000];
        entry.read_exact(&mut start).unwrap();

        let offset = entry.start;
        save(&mut project, vec![footage("before.mov", 3, 90_000)]);
        save(&mut project, vec![footage("a.mov", 2, 200_000)]);
        // Reading from this one is an error.
        entry.file = fs::File::options()
            .append(true)
            .open(dir.path().join("2.a.mov"))
            .unwrap();
        let mut rest = Vec::new();
        entry.read_to_end(&mut rest).unwrap();
        assert_ne!(entry.start, offset);
        assert_eq!([start, rest].concat(), vec![2; 200_000]);

        // Another file by that name is not the same footage.
        let mut entry = package.open_entry("assets/a.mov").unwrap();
        save(&mut project, vec![footage("a.mov", 9, 200_000)]);
        entry.file = fs::File::options().append(true).open(&path).unwrap();
        assert!(entry.read(&mut [0; 10]).is_err());
    }
}

/// A relative, `/`-separated name without `..`, empty or absolute segments.
pub(crate) fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && name
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains(':'))
}

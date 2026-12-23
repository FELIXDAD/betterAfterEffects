//! BAE's Windows FXC bytecode cache. The per-device cache still owns live shaders.

use alloc::vec::Vec;
use core::ffi::CStr;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use windows::{
    Win32::{Foundation::HMODULE, System::LibraryLoader::*},
    core::PCWSTR,
};

static DIRECTORY: OnceLock<(PathBuf, Option<PathBuf>)> = OnceLock::new();
/// The directory is a release package's ([`bake_fxc_into`]).
static BAKING: OnceLock<()> = OnceLock::new();
const CAPACITY: u64 = 64 << 20;
const MAX_ENTRY: usize = 4 << 20;

/// Enables FXC disk caching under the application's per-user cache directory.
pub fn set_fxc_cache_directory(path: PathBuf, packaged: Option<PathBuf>) {
    let _ = DIRECTORY.set((path.join("v1"), packaged.map(|p| p.join("v1"))));
}

/// Every shader compiled from now on goes into `path`, for a release package:
/// [`set_fxc_cache_directory`]'s `packaged`. Its records do not name the
/// compiler, which is another one on every version of Windows; D3D takes the
/// bytecode of any.
pub fn bake_fxc_into(path: PathBuf) {
    let _ = BAKING.set(());
    set_fxc_cache_directory(path, None);
}

/// Identify the version resource of the module that actually supplied D3DCompile.
pub(super) fn compiler_version(address: *const ()) -> Option<blake3::Hash> {
    let mut module = HMODULE::default();
    // SAFETY: the caller owns the loaded library for the duration of this call.
    // RT_VERSION (16), resource ID 1, contains the compiler's fixed file version.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(address.cast()),
            &mut module,
        )
        .ok()?;
        let resource = FindResourceW(Some(module), PCWSTR(1usize as _), PCWSTR(16usize as _));
        if resource.is_invalid() {
            return None;
        }
        let size = SizeofResource(Some(module), resource) as usize;
        let data = LockResource(LoadResource(Some(module), resource).ok()?);
        if data.is_null() || size == 0 {
            return None;
        }
        Some(blake3::hash(core::slice::from_raw_parts(data.cast(), size)))
    }
}

pub(super) struct Entry {
    dir: &'static Path,
    path: PathBuf,
    key: blake3::Hash,
    /// The record a release package has of it.
    packaged: Option<(PathBuf, blake3::Hash)>,
}

impl Entry {
    pub(super) fn new(
        version: blake3::Hash,
        source: &str,
        name: Option<&CStr>,
        entry: &str,
        target: &str,
        flags: u32,
    ) -> Option<Self> {
        let (dir, packaged) = DIRECTORY.get()?;
        let key = |version: &[u8]| {
            let mut hash = blake3::Hasher::new();
            hash.update(version);
            hash.update(&flags.to_le_bytes());
            for bytes in [
                entry.as_bytes(),
                target.as_bytes(),
                name.map_or(&[][..], CStr::to_bytes_with_nul),
                source.as_bytes(),
            ] {
                hash.update(&(bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            }
            hash.finalize()
        };
        let record = |dir: &Path, key: blake3::Hash| {
            let path = dir.join(key.to_hex().as_str()).with_extension("dxbc");
            (path, key)
        };
        let any_version: &[u8] = &[];
        let version = match BAKING.get() {
            Some(()) => any_version,
            None => version.as_bytes(),
        };
        let packaged = packaged
            .as_deref()
            .map(|dir| record(dir, key(any_version)));
        let (path, key) = record(dir, key(version));
        Some(Self {
            dir,
            path,
            key,
            packaged,
        })
    }

    pub(super) fn read(&self) -> Option<Vec<u8>> {
        read_from(&self.path, &self.key).or_else(|| {
            let (path, key) = self.packaged.as_ref()?;
            read_from(path, key)
        })
    }

    pub(super) fn store(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > MAX_ENTRY {
            return Ok(());
        }
        fs::create_dir_all(self.dir)?;
        // Serialize only publication and eviction, including between two BAE processes.
        // Reads and D3DCompile never hold this lock. The OS releases it on exit.
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join("writer.lock"))?;
        lock.lock()?;
        let staged = self.dir.join("writing.tmp");
        let mut file = File::create(&staged)?;
        file.write_all(blake3::keyed_hash(self.key.as_bytes(), bytes).as_bytes())?;
        file.write_all(bytes)?;
        drop(file);
        fs::rename(staged, &self.path)?;
        trim(self.dir)
    }
}

/// The bytecode of the record at `path`, when it is whole and `key`'s.
fn read_from(path: &Path, key: &blake3::Hash) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if !(36..=MAX_ENTRY + 32).contains(&size) {
        return None;
    }
    let mut checksum = [0; 32];
    file.read_exact(&mut checksum).ok()?;
    let mut bytes = Vec::with_capacity(size - 32);
    file.take(MAX_ENTRY as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() == size - 32
        && bytes.starts_with(b"DXBC")
        && *blake3::keyed_hash(key.as_bytes(), &bytes).as_bytes() == checksum)
        .then_some(bytes)
}

fn trim(dir: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    let mut size = 0;
    for f in fs::read_dir(dir)?.flatten() {
        if f.path().extension().is_none_or(|ext| ext != "dxbc") {
            continue;
        }
        let meta = f.metadata()?;
        size += meta.len();
        files.push((meta.modified()?, meta.len(), f.path()));
    }
    if size > CAPACITY {
        files.sort_unstable();
        for (_, len, path) in files {
            if size <= CAPACITY {
                break;
            }
            if fs::remove_file(path).is_ok() {
                size -= len;
            }
        }
    }
    Ok(())
}

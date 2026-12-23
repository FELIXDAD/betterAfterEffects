//! Opt-in test adapter. Each logical filesystem call pays one round trip,
//! even if the OS serves it from cache. Seeking a handle is local.
use std::collections::BTreeMap;
pub use std::fs::*;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};

static COUNT: AtomicU64 = AtomicU64::new(0);
pub fn test_file_operations() -> u64 {
    COUNT.load(Ordering::Relaxed)
}
fn delay() {
    static CONFIG: OnceLock<(u64, u64)> = OnceLock::new();

    let &(ms, every) = CONFIG.get_or_init(|| {
        let read = |key| {
            std::env::var(key)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
        };
        (read("BAE_TEST_NAS_MS"), read("BAE_TEST_NAS_SPIKE"))
    });
    if ms > 0 {
        let op = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        let spike = every != 0 && op.is_multiple_of(every);
        std::thread::sleep(std::time::Duration::from_millis(if spike {
            300
        } else {
            ms
        }));
    }
}
macro_rules! delayed {
    ($($name:ident:$out:ty),*)=>{$(
        pub(super) fn $name(p:impl AsRef<Path>)->io::Result<$out>{delay();std::fs::$name(p)}
    )*}
}
delayed!(read_dir:ReadDir,metadata:Metadata,symlink_metadata:Metadata,remove_dir:(),create_dir:());
// Simulate a server refusing to replace an open file, even if the local
// OS permits renames. Track the entire read round trip (or handle lifetime).
static READERS: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());

#[derive(Debug)]
pub(super) struct Reader(PathBuf);

impl Reader {
    pub(super) fn hold(path: &Path) -> Self {
        *READERS.lock().unwrap().entry(path.to_owned()).or_default() += 1;
        Self(path.to_owned())
    }
    fn open(path: &Path) -> Option<Self> {
        static BLOCK: OnceLock<bool> = OnceLock::new();
        (*BLOCK.get_or_init(|| std::env::var_os("BAE_TEST_NAS_SHARE_CONFLICT").is_some())
            && matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("presence" | "live")
            ))
        .then(|| Self::hold(path))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut readers = READERS.lock().unwrap();
        let n = readers.get_mut(&self.0).unwrap();
        *n -= 1;
        if *n == 0 {
            readers.remove(&self.0);
        }
    }
}

pub(super) fn read(p: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let _guard = Reader::open(p.as_ref());
    delay();
    std::fs::read(p)
}

pub(super) fn remove_file(p: impl AsRef<Path>) -> io::Result<()> {
    delay();
    if READERS.lock().unwrap().contains_key(p.as_ref()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    std::fs::remove_file(p)
}

pub(super) fn rename(a: impl AsRef<Path>, b: impl AsRef<Path>) -> io::Result<()> {
    delay();
    if READERS.lock().unwrap().contains_key(b.as_ref()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    std::fs::rename(a, b)
}
pub(super) fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    delay();
    std::fs::write(p, bytes)
}

#[derive(Debug)]
pub(crate) struct File {
    inner: std::fs::File,
    _reader: Option<Reader>,
}
impl File {
    #[cfg(test)]
    pub(super) fn options() -> std::fs::OpenOptions {
        std::fs::File::options()
    }
    pub(super) fn open(p: impl AsRef<Path>) -> io::Result<Self> {
        delay();
        let guard = Reader::open(p.as_ref());
        std::fs::File::open(p).map(|f| Self {
            inner: f,
            _reader: guard,
        })
    }
    pub(super) fn open_uncached(p: &Path) -> io::Result<Self> {
        delay();
        let guard = Reader::open(p);
        bae_model::durable::open_uncached(p).map(|f| Self {
            inner: f,
            _reader: guard,
        })
    }
    pub(super) fn create(p: impl AsRef<Path>) -> io::Result<Self> {
        delay();
        std::fs::File::create(p).map(|f| Self {
            inner: f,
            _reader: None,
        })
    }
    pub(super) fn metadata(&self) -> io::Result<Metadata> {
        delay();
        self.inner.metadata()
    }
    pub(super) fn set_len(&self, n: u64) -> io::Result<()> {
        delay();
        self.inner.set_len(n)
    }
}
impl std::ops::Deref for File {
    type Target = std::fs::File;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        delay();
        self.inner.read(buf)
    }
    fn read_to_end(&mut self, buf: &mut Vec<u8>) -> io::Result<usize> {
        delay();
        self.inner.read_to_end(buf)
    }
}
impl Write for File {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        delay();
        self.inner.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
impl Seek for File {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}
pub(super) struct OpenOptions(std::fs::OpenOptions, bool);
macro_rules! options {
    ($($option:ident),*)=>{$(
        pub(super) fn $option(&mut self,on:bool)->&mut Self {self.0.$option(on);self}
    )*}
}
impl OpenOptions {
    pub(super) fn new() -> Self {
        Self(std::fs::OpenOptions::new(), false)
    }
    pub(super) fn create_new(&mut self, on: bool) -> &mut Self {
        self.1 = on;
        self.0.create_new(on);
        self
    }
    options!(read, write, create, truncate, append);
    pub(super) fn open(&self, p: impl AsRef<Path>) -> io::Result<File> {
        delay();
        if self.1 && READERS.lock().unwrap().contains_key(p.as_ref()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.0.open(p).map(|f| File {
            inner: f,
            _reader: None,
        })
    }
}

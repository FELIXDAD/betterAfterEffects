//! Opt-in test adapter. Each logical filesystem call pays one round trip,
//! even if the OS serves it from cache. Seeking a handle is local.
pub use std::fs::*;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{
    OnceLock,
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
delayed!(read_dir:ReadDir,metadata:Metadata,symlink_metadata:Metadata,read:Vec<u8>,remove_dir:(),create_dir:(),remove_file:());
pub(super) fn rename(a: impl AsRef<Path>, b: impl AsRef<Path>) -> io::Result<()> {
    delay();
    std::fs::rename(a, b)
}
pub(super) fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    delay();
    std::fs::write(p, bytes)
}

#[derive(Debug)]
pub(crate) struct File(std::fs::File);
impl File {
    pub(super) fn open(p: impl AsRef<Path>) -> io::Result<Self> {
        delay();
        std::fs::File::open(p).map(Self)
    }
    pub(super) fn create(p: impl AsRef<Path>) -> io::Result<Self> {
        delay();
        std::fs::File::create(p).map(Self)
    }
    pub(super) fn metadata(&self) -> io::Result<Metadata> {
        delay();
        self.0.metadata()
    }
    pub(super) fn set_len(&self, n: u64) -> io::Result<()> {
        delay();
        self.0.set_len(n)
    }
}
impl std::ops::Deref for File {
    type Target = std::fs::File;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        delay();
        self.0.read(buf)
    }
    fn read_to_end(&mut self, buf: &mut Vec<u8>) -> io::Result<usize> {
        delay();
        self.0.read_to_end(buf)
    }
}
impl Write for File {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        delay();
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Seek for File {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}
pub(super) struct OpenOptions(std::fs::OpenOptions);
macro_rules! options {
    ($($option:ident),*)=>{$(
        pub(super) fn $option(&mut self,on:bool)->&mut Self {self.0.$option(on);self}
    )*}
}
impl OpenOptions {
    pub(super) fn new() -> Self {
        Self(std::fs::OpenOptions::new())
    }
    options!(read, write, create, create_new, truncate, append);
    pub(super) fn open(&self, p: impl AsRef<Path>) -> io::Result<File> {
        delay();
        self.0.open(p).map(File)
    }
}

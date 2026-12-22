//! Putting a written file on disk, on every file system a project may be on.
//!
//! Every save that writes through a temporary file and a rename (project
//! folders, `.baez` packages, `history.loro`, branches, a shared folder's
//! logs, AE projects) syncs the temporary file with [`sync_file`] before the
//! rename, so a crash or power cut leaves the old file or the new one.
//!
//! `File::sync_all` is the strongest sync each system has: on macOS
//! `fcntl(F_FULLFSYNC)`, which also flushes the drive's own cache. Network
//! shares do not all have it: the SMB client (smbfs) answers `ENOTSUP`, while
//! a plain `fsync` works there (#1188). Failing the save for that would make
//! a project on a NAS impossible to save, so [`sync_file`] falls back:
//!
//! - **macOS**: `F_FULLFSYNC`, else `fsync` (what SQLite and Git do). On a
//!   share, `fsync` sends the data to the server, which writes it as its own
//!   file system does; the drive cache of the server is the server's.
//! - **A file system that cannot sync a file at all** (it answers "not
//!   supported" to the plainest sync too): the data is written and the file
//!   closed, which a network share sends to the server; only a power cut on
//!   this machine right after the save may still lose it. The save goes on.
//! - **Any other error** (`EIO`, `ENOSPC`, a share gone) fails the save, as
//!   before: the data may not have arrived.
//!
//! Each fallback is logged once per process.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Open a file others write to on their computers, to read what is in it now.
/// On macOS, uncached (`F_NOCACHE`, #1242): the SMB client keeps the pages
/// of a file another computer appends to and serves them again, zeros
/// where the data arrived since, for tens of seconds; an uncached read goes
/// to the server (Apple's smbfs reads with `IO_NOCACHE` bypass the page
/// cache). Elsewhere, and if the flag is refused, a plain open.
pub fn open_uncached(path: &Path) -> io::Result<File> {
    let file = File::open(path)?;
    #[cfg(target_os = "macos")]
    let _ = no_cache(&file);
    Ok(file)
}

/// Whether `error`, of reading a file on a share, may be gone once the file is
/// opened again: the server let go of it (it came back after a break in the
/// network, or somebody put another file in its place).
pub fn came_loose(error: &io::Error) -> bool {
    // Windows: a network name deleted, an unexpected network error, a bad
    // handle, a file changed so that the open one does not hold.
    #[cfg(windows)]
    const CODES: [i32; 5] = [6, 59, 64, 121, 1006];
    #[cfg(not(windows))]
    const CODES: [i32; 5] = [
        libc::EIO,
        libc::EBADF,
        libc::ESTALE,
        libc::ETIMEDOUT,
        libc::ENOTCONN,
    ];
    error
        .raw_os_error()
        .is_some_and(|code| CODES.contains(&code))
}

/// Says that a file [`came_loose`], and waits before it is opened again.
pub fn opening_again(wait: std::time::Duration) {
    tracing::warn!("a file on a share has to be opened again");
    std::thread::sleep(wait);
}

/// Runs `read`, which opens a file and reads from it; again, a moment later, as
/// long as the file [`came_loose`].
pub fn read_again<T, E>(
    mut read: impl FnMut() -> Result<T, E>,
    error: impl Fn(&E) -> Option<&io::Error>,
) -> Result<T, E> {
    for wait in [0, 200, 1000] {
        match read() {
            Err(e) if error(&e).is_some_and(came_loose) => {
                opening_again(std::time::Duration::from_millis(wait));
            }
            done => return done,
        }
    }
    read()
}

/// Turn the page cache off for reads through `file` (macOS `F_NOCACHE`).
#[cfg(target_os = "macos")]
pub fn no_cache(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd as _;
    // SAFETY: `fcntl` on a descriptor `file` owns, with an integer argument.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Sync `file` to disk as well as its file system can ([module docs](self)).
pub fn sync_file(file: &File) -> io::Result<()> {
    sync_with(|| full_sync(file), || plain_sync(file))
}

/// How [`sync_file`] decides, given the strongest sync (`full`) and the
/// plainest one this system has (`plain`; on Windows and other Unix systems
/// the strongest already is the plainest, so it is not tried again).
fn sync_with(
    full: impl FnOnce() -> io::Result<()>,
    plain: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let error = match full() {
        Ok(()) => return Ok(()),
        Err(e) if unsupported(&e) => e,
        Err(e) => return Err(e),
    };
    if cfg!(target_vendor = "apple") {
        note_once(
            &FULL_SYNC_NOTED,
            &format!(
                "this file system does not do F_FULLFSYNC ({error}): files are synced with fsync"
            ),
        );
        let error = match plain() {
            Ok(()) => {
                FALLBACKS.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }
            Err(e) if unsupported(&e) => e,
            Err(e) => return Err(e),
        };
        no_sync(&error);
    } else {
        let _ = plain;
        no_sync(&error);
    }
    Ok(())
}

fn no_sync(error: &io::Error) {
    FALLBACKS.fetch_add(1, Ordering::Relaxed);
    note_once(
        &NO_SYNC_NOTED,
        &format!(
            "this file system cannot sync files ({error}): saved files are written and closed, \
             a power cut right after a save may lose it"
        ),
    );
}

static FULL_SYNC_NOTED: AtomicBool = AtomicBool::new(false);
static NO_SYNC_NOTED: AtomicBool = AtomicBool::new(false);
static FALLBACKS: AtomicUsize = AtomicUsize::new(0);

fn note_once(noted: &AtomicBool, message: &str) {
    if !noted.swap(true, Ordering::Relaxed) {
        tracing::warn!("{message}");
    }
}

/// The file system does not do this kind of sync (rather than failing to):
/// `ENOTSUP` / `EOPNOTSUPP` (smbfs to `F_FULLFSYNC`), `EINVAL` and `ENOTTY`
/// (a file system without the operation), `ENOSYS`; on Windows
/// `ERROR_INVALID_FUNCTION` and `ERROR_NOT_SUPPORTED`.
fn unsupported(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    let Some(code) = e.raw_os_error() else {
        return false;
    };
    #[cfg(unix)]
    {
        [
            libc::ENOTSUP,
            libc::EOPNOTSUPP,
            libc::EINVAL,
            libc::ENOTTY,
            libc::ENOSYS,
        ]
        .contains(&code)
    }
    #[cfg(windows)]
    {
        // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED.
        [1, 50].contains(&code)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = code;
        false
    }
}

fn full_sync(file: &File) -> io::Result<()> {
    if let Some(e) = fault::full_sync() {
        return Err(e);
    }
    file.sync_all()
}

#[cfg(target_vendor = "apple")]
fn plain_sync(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: `fsync` only reads the descriptor, which `file` keeps open.
    if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(target_vendor = "apple"))]
fn plain_sync(_: &File) -> io::Result<()> {
    unreachable!("only macOS has a weaker sync to fall back to")
}

/// Syncs that took a fallback in this process (for tests that make the
/// strongest sync unsupported, [`fault::set_full_sync`]).
#[doc(hidden)]
pub fn fallbacks() -> usize {
    FALLBACKS.load(Ordering::Relaxed)
}

/// What the strongest sync answers on this thread, for tests in this and the
/// crates that save through it.
#[doc(hidden)]
pub mod fault {
    use std::cell::Cell;
    use std::io;

    /// How the strongest sync fails.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SyncFault {
        /// "Not supported": what macOS's SMB client answers to `F_FULLFSYNC`.
        Unsupported,
        /// A disk error (`EIO`).
        DiskError,
    }

    thread_local! {
        static FULL_SYNC: Cell<Option<SyncFault>> = const { Cell::new(None) };
    }

    /// Make the strongest sync on this thread fail (`None`: sync as the
    /// system does).
    pub fn set_full_sync(fault: Option<SyncFault>) {
        FULL_SYNC.set(fault);
    }

    pub(super) fn full_sync() -> Option<io::Error> {
        FULL_SYNC.get().map(|fault| {
            io::Error::from_raw_os_error(match fault {
                #[cfg(unix)]
                SyncFault::Unsupported => libc::ENOTSUP,
                #[cfg(unix)]
                SyncFault::DiskError => libc::EIO,
                // ERROR_NOT_SUPPORTED, ERROR_IO_DEVICE.
                #[cfg(not(unix))]
                SyncFault::Unsupported => 50,
                #[cfg(not(unix))]
                SyncFault::DiskError => 1117,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(code: i32) -> io::Error {
        io::Error::from_raw_os_error(code)
    }

    #[cfg(unix)]
    #[test]
    fn an_unsupported_full_sync_falls_back_and_real_errors_fail() {
        let plain_called = std::cell::Cell::new(false);
        let plain = || {
            plain_called.set(true);
            Ok(())
        };
        assert!(sync_with(|| Ok(()), || unreachable!()).is_ok());
        // smbfs to F_FULLFSYNC.
        assert!(sync_with(|| Err(os(libc::ENOTSUP)), plain).is_ok());
        assert_eq!(plain_called.get(), cfg!(target_vendor = "apple"));
        // A disk error is no "not supported": the save fails.
        let failed = sync_with(|| Err(os(libc::EIO)), || unreachable!()).unwrap_err();
        assert_eq!(failed.raw_os_error(), Some(libc::EIO));
        let full = sync_with(|| Err(os(libc::ENOSPC)), || unreachable!()).unwrap_err();
        assert_eq!(full.raw_os_error(), Some(libc::ENOSPC));
        if cfg!(target_vendor = "apple") {
            // The fallback's own disk error fails it too.
            let failed = sync_with(|| Err(os(libc::ENOTSUP)), || Err(os(libc::EIO)));
            assert_eq!(failed.unwrap_err().raw_os_error(), Some(libc::EIO));
            // Neither sync there: written and closed, the save goes on.
            assert!(sync_with(|| Err(os(libc::ENOTSUP)), || Err(os(libc::EINVAL))).is_ok());
        }
    }

    #[cfg(windows)]
    #[test]
    fn an_unsupported_flush_goes_on_and_real_errors_fail() {
        assert!(sync_with(|| Err(os(50)), || unreachable!()).is_ok());
        // ERROR_DISK_FULL.
        assert!(sync_with(|| Err(os(112)), || unreachable!()).is_err());
    }

    #[test]
    fn a_file_syncs_through_the_fallback() {
        use fault::{SyncFault, set_full_sync};
        let dir = tempfile::tempdir().unwrap();
        let file = File::create(dir.path().join("a")).unwrap();
        assert!(sync_file(&file).is_ok());
        let before = fallbacks();
        set_full_sync(Some(SyncFault::Unsupported));
        let synced = sync_file(&file);
        set_full_sync(None);
        assert!(synced.is_ok());
        assert!(fallbacks() > before);
        set_full_sync(Some(SyncFault::DiskError));
        let failed = sync_file(&file);
        set_full_sync(None);
        assert!(failed.is_err());
    }
}

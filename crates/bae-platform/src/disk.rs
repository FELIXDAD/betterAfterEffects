//! Disks: free space available to the current user on the cache volume, and
//! why writing a file failed ([`WriteProblem`]).
use std::io::ErrorKind;
use std::path::Path;

/// The cache directory may be created later. Its closest existing parent is on the same volume.
pub fn available_bytes(dir: &Path) -> Option<u64> {
    query(dir.ancestors().find(|parent| parent.is_dir())?)
}

#[cfg(windows)]
fn query(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = 0;
    // SAFETY: path is NUL-terminated and available is writable for one u64.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

#[cfg(unix)]
fn query(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut buf = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the pathname is terminated and buf has room for the statvfs result.
    if unsafe { libc::statvfs(path.as_ptr(), buf.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statvfs initialized buf on success.
    let stat = unsafe { buf.assume_init() };
    u64::try_from(u128::from(stat.f_bavail) * u128::from(stat.f_frsize)).ok()
}

#[cfg(not(any(windows, unix)))]
fn query(_: &Path) -> Option<u64> {
    None
}

/// Why writing a file failed, in the terms a user can act on. Saving a project
/// (the app's `file_error`) and the Render Queue (bae-ui-motion) classify write
/// errors with it, so both call the same failure the same thing; each words its
/// own sentence in the UI language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteProblem {
    /// No write permission in the folder, a read-only file or volume.
    NoPermission,
    /// The folder to write in does not exist.
    FolderMissing,
    /// The disk (or the user's quota) is full.
    DiskFull,
    /// Anything else (the cause goes to the log).
    Other,
}

impl WriteProblem {
    /// The problem an I/O error of `kind` means for a write.
    pub fn from_kind(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Self::NoPermission,
            ErrorKind::NotFound => Self::FolderMissing,
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_errors_are_classified_by_kind() {
        for (kind, problem) in [
            (ErrorKind::PermissionDenied, WriteProblem::NoPermission),
            (ErrorKind::ReadOnlyFilesystem, WriteProblem::NoPermission),
            (ErrorKind::NotFound, WriteProblem::FolderMissing),
            (ErrorKind::StorageFull, WriteProblem::DiskFull),
            (ErrorKind::QuotaExceeded, WriteProblem::DiskFull),
            (ErrorKind::Interrupted, WriteProblem::Other),
            (ErrorKind::Other, WriteProblem::Other),
        ] {
            assert_eq!(WriteProblem::from_kind(kind), problem, "{kind:?}");
        }
        // ENOSPC as the system reports it (`os error 28` on macOS and Linux).
        #[cfg(unix)]
        assert_eq!(
            WriteProblem::from_kind(std::io::Error::from_raw_os_error(28).kind()),
            WriteProblem::DiskFull
        );
    }
}

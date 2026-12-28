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

/// The disks built into this computer, by their letters (`C:\\`); none but on Windows.
pub fn fixed() -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        /// `DRIVE_FIXED` of `winbase.h`.
        const FIXED: u32 = 3;
        // SAFETY: no arguments; one bit for each letter.
        let letters = unsafe { GetLogicalDrives() };
        let there = (b'A'..=b'Z').filter(|letter| letters >> (letter - b'A') & 1 == 1);
        there
            .map(|letter| format!("{}:\\", char::from(letter)))
            .filter(|root| {
                let root: Vec<u16> = root.encode_utf16().chain([0]).collect();
                // SAFETY: `root` is a NUL-terminated root path that outlives the call.
                unsafe { GetDriveTypeW(root.as_ptr()) == FIXED }
            })
            .map(Into::into)
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Whether `path` is on a network volume (SMB, AFP, NFS, WebDAV; on Windows a
/// UNC path or a drive letter given to a share). Touches the disk: not on the
/// UI thread.
pub fn on_network_volume(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: a zeroed statfs is a valid out parameter; `c` outlives the call.
        let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a NUL-terminated path, `fs` a valid buffer.
        if unsafe { libc::statfs(c.as_ptr(), &mut fs) } != 0 {
            return false;
        }
        let name: Vec<u8> = fs
            .f_fstypename
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| *b as u8)
            .collect();
        matches!(
            name.as_slice(),
            b"smbfs" | b"afpfs" | b"nfs" | b"webdav" | b"cifs"
        )
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        /// `DRIVE_REMOTE` of `winbase.h`.
        const REMOTE: u32 = 4;
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        match prefix.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
                // SAFETY: `root` is a NUL-terminated root path that outlives the call.
                unsafe { GetDriveTypeW(root.as_ptr()) == REMOTE }
            }
            _ => false,
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = path;
        false
    }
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
    /// Another program has the file open and does not share it (Windows:
    /// a sharing or lock violation; elsewhere a busy file).
    InUse,
    /// The path is longer than the system allows.
    PathTooLong,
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
            ErrorKind::ResourceBusy => Self::InUse,
            _ => Self::Other,
        }
    }

    /// The problem `error` means for a write: from the system's own code where
    /// it says more than the kind (Windows: a file in use, a path too long;
    /// elsewhere a name too long), else from [`Self::from_kind`].
    pub fn from_error(error: &std::io::Error) -> Self {
        #[cfg(windows)]
        if let Some(problem) = error
            .raw_os_error()
            .and_then(|code| u32::try_from(code).ok())
            .and_then(Self::from_win32)
        {
            return problem;
        }
        #[cfg(unix)]
        if error.raw_os_error() == Some(libc::ENAMETOOLONG) {
            return Self::PathTooLong;
        }
        Self::from_kind(error.kind())
    }

    /// The problem a Win32 error code means for a write; `None` for codes
    /// that are not about the file system. Windows reports these for files
    /// written directly and, inside an HRESULT ([`win32_error`]), for the
    /// files Media Foundation writes.
    pub fn from_win32(code: u32) -> Option<Self> {
        Some(match code {
            // ERROR_ACCESS_DENIED, ERROR_WRITE_PROTECT
            5 | 19 => Self::NoPermission,
            // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND
            2 | 3 => Self::FolderMissing,
            // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL, ERROR_DISK_QUOTA_EXCEEDED
            39 | 112 | 1295 => Self::DiskFull,
            // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
            32 | 33 => Self::InUse,
            // ERROR_FILENAME_EXCED_RANGE
            206 => Self::PathTooLong,
            _ => return None,
        })
    }
}

/// The Win32 error code an HRESULT carries: `HRESULT_FROM_WIN32(code)`, or
/// one of the storage errors (`STG_E_*`) whose low word is the same file
/// error. `None` for other HRESULTs (a codec's own errors, `E_FAIL`).
pub fn win32_error(hresult: i32) -> Option<u32> {
    let hresult = hresult as u32;
    let code = hresult & 0xFFFF;
    match hresult & 0xFFFF_0000 {
        // FACILITY_WIN32
        0x8007_0000 => Some(code),
        // FACILITY_STORAGE: STG_E_FILENOTFOUND, PATHNOTFOUND, ACCESSDENIED,
        // SHAREVIOLATION, LOCKVIOLATION, MEDIUMFULL.
        0x8003_0000 if matches!(code, 2 | 3 | 5 | 32 | 33 | 112) => Some(code),
        _ => None,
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

    /// Windows' codes for a failed write mean the same problems as the kinds
    /// elsewhere; a file in use and a path too long have their own (#302).
    #[test]
    fn win32_write_errors_are_classified_by_code() {
        for (code, problem) in [
            (5, Some(WriteProblem::NoPermission)),
            (19, Some(WriteProblem::NoPermission)),
            (2, Some(WriteProblem::FolderMissing)),
            (3, Some(WriteProblem::FolderMissing)),
            (39, Some(WriteProblem::DiskFull)),
            (112, Some(WriteProblem::DiskFull)),
            (1295, Some(WriteProblem::DiskFull)),
            (32, Some(WriteProblem::InUse)),
            (33, Some(WriteProblem::InUse)),
            (206, Some(WriteProblem::PathTooLong)),
            // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED: not about the disk.
            (1, None),
            (50, None),
        ] {
            assert_eq!(WriteProblem::from_win32(code), problem, "{code}");
        }
        // As the system reports them on Windows.
        #[cfg(windows)]
        for (code, problem) in [
            (112, WriteProblem::DiskFull),
            (5, WriteProblem::NoPermission),
            (32, WriteProblem::InUse),
            (206, WriteProblem::PathTooLong),
            (3, WriteProblem::FolderMissing),
        ] {
            let error = std::io::Error::from_raw_os_error(code);
            assert_eq!(WriteProblem::from_error(&error), problem, "{code}");
        }
        // A name too long elsewhere; a busy file.
        #[cfg(unix)]
        assert_eq!(
            WriteProblem::from_error(&std::io::Error::from_raw_os_error(libc::ENAMETOOLONG)),
            WriteProblem::PathTooLong
        );
        assert_eq!(
            WriteProblem::from_error(&std::io::Error::from(ErrorKind::ResourceBusy)),
            WriteProblem::InUse
        );
        assert_eq!(
            WriteProblem::from_error(&std::io::Error::from(ErrorKind::StorageFull)),
            WriteProblem::DiskFull
        );
    }

    /// The file errors inside the HRESULTs Media Foundation returns.
    #[test]
    fn hresults_carry_their_win32_file_errors() {
        let hr = |v: u32| v as i32;
        // HRESULT_FROM_WIN32(ERROR_DISK_FULL), (ERROR_ACCESS_DENIED) = E_ACCESSDENIED,
        // (ERROR_SHARING_VIOLATION), (ERROR_FILENAME_EXCED_RANGE).
        assert_eq!(win32_error(hr(0x8007_0070)), Some(112));
        assert_eq!(win32_error(hr(0x8007_0005)), Some(5));
        assert_eq!(win32_error(hr(0x8007_0020)), Some(32));
        assert_eq!(win32_error(hr(0x8007_00CE)), Some(206));
        // STG_E_MEDIUMFULL, STG_E_SHAREVIOLATION.
        assert_eq!(win32_error(hr(0x8003_0070)), Some(112));
        assert_eq!(win32_error(hr(0x8003_0020)), Some(32));
        // STG_E_INVALIDFUNCTION, E_FAIL, MF_E_INVALIDMEDIATYPE, S_OK.
        assert_eq!(win32_error(hr(0x8003_0001)), None);
        assert_eq!(win32_error(hr(0x8000_4005)), None);
        assert_eq!(win32_error(hr(0xC00D_36B4)), None);
        assert_eq!(win32_error(0), None);
    }
}

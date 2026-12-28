//! A plug-in's bundle on macOS: what it finds its resources with.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: *const c_void,
        path: *const u8,
        length: isize,
        is_folder: u8,
    ) -> *const c_void;
    fn CFBundleCreate(allocator: *const c_void, url: *const c_void) -> *mut c_void;
    fn CFRelease(object: *const c_void);
}

/// The CFBundle of the plug-in at `folder` (null: it is none). It stays, as in AE.
pub(crate) fn of(folder: &Path) -> *mut c_void {
    use std::os::unix::ffi::OsStrExt as _;
    static MADE: Mutex<Vec<(PathBuf, usize)>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, bundle)) = made.iter().find(|(path, _)| path == folder) {
        return *bundle as *mut c_void;
    }
    let path = folder.as_os_str().as_bytes();
    // SAFETY: `path` is as long as is said; the URL is released once, the bundle is kept.
    let bundle = unsafe {
        let none = std::ptr::null();
        let url =
            CFURLCreateFromFileSystemRepresentation(none, path.as_ptr(), path.len() as isize, 1);
        if url.is_null() {
            return std::ptr::null_mut();
        }
        let bundle = CFBundleCreate(none, url);
        CFRelease(url);
        bundle
    };
    made.push((folder.to_owned(), bundle as usize));
    bundle
}

/// The bundle folder `file` (its code, its resources) is in.
pub(crate) fn folder_of(file: &Path) -> Option<&Path> {
    let contents = file.ancestors().find(|p| p.ends_with("Contents"))?;
    contents.parent()
}

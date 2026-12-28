//! Where the answers go: `<folder>/answers.tsv`, `function<TAB>about what<TAB>in which
//! command<TAB>error<TAB>value`, each different one after the other. `<folder>/at` has what was asked
//! last: that is where a host stopped that did not live through it. The folder is
//! `$BAE_EXAMINER`, or the one in `examiner-folder.txt` beside the plug-in (After Effects
//! passes no environment on).

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

fn folder() -> &'static Option<PathBuf> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let beside = || {
            let mut at = this_file()?;
            // (A bundle's own folder on macOS.)
            for _ in 0..6 {
                at = at.parent()?.to_path_buf();
                if let Ok(text) = std::fs::read_to_string(at.join("examiner-folder.txt")) {
                    return Some(PathBuf::from(text.trim()));
                }
            }
            None
        };
        std::env::var_os("BAE_EXAMINER")
            .map(PathBuf::from)
            .or_else(beside)
    })
}

/// Whether BAE is the host.
pub fn is_bae() -> bool {
    std::env::var_os("BAE_EXAMINER").is_some()
}

/// Whether `what` was not seen before in this process.
pub fn first(what: &str) -> bool {
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.get_or_insert_with(HashSet::new)
        .insert(what.to_owned())
}

pub fn note(name: &str, about: &str, when: &str, err: i32, value: &str) {
    let value = value.replace(['\n', '\t', '\r'], " ");
    let line = format!("{name}\t{about}\t{when}\t{err}\t{value}\n");
    static LAST: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let key = format!("{name}\t{about}\t{when}");
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let before = last
        .get_or_insert_with(HashMap::new)
        .insert(key, line.clone());
    let Some(folder) = folder().as_ref().filter(|_| before.as_ref() != Some(&line)) else {
        return;
    };
    append(folder.join("answers.tsv"), &line);
}

/// What the host complained about, for people: `<folder>/complaints.txt`.
pub fn complaint(line: &str) {
    if let Some(folder) = folder() {
        append(folder.join("complaints.txt"), line);
    }
}

fn append(to: PathBuf, line: &str) {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(to);
    // One write: BAE's runners are several processes.
    if let Ok(mut file) = file {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Notes what is asked now.
pub fn at(what: &str) {
    if let Some(folder) = folder() {
        let _ = std::fs::write(folder.join("at"), what);
    }
}

#[cfg(unix)]
fn this_file() -> Option<PathBuf> {
    use std::ffi::{CStr, OsStr, c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt as _;
    #[repr(C)]
    struct Info {
        file: *const c_char,
        base: *mut c_void,
        name: *const c_char,
        at: *mut c_void,
    }
    unsafe extern "C" {
        fn dladdr(at: *const c_void, info: *mut Info) -> c_int;
    }
    let mut info = Info {
        file: std::ptr::null(),
        base: std::ptr::null_mut(),
        name: std::ptr::null(),
        at: std::ptr::null_mut(),
    };
    // SAFETY: an address in this library, and room for the answer; a found file's name
    // lives as long as the library.
    unsafe {
        let found = dladdr(note as *const c_void, &mut info);
        (found != 0).then(|| OsStr::from_bytes(CStr::from_ptr(info.file).to_bytes()).into())
    }
}

#[cfg(windows)]
fn this_file() -> Option<PathBuf> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleExW(flags: u32, at: *const c_void, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
    }
    let mut module = std::ptr::null_mut();
    let mut name = [0u16; 1024];
    // SAFETY: from an address in this library (4), without holding it (2).
    unsafe {
        if GetModuleHandleExW(4 | 2, note as *const c_void, &mut module) == 0 {
            return None;
        }
        let len = GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32);
        Some(String::from_utf16_lossy(&name[..len as usize]).into())
    }
}

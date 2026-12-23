//! Where the answers go: `<folder>/<host>.txt`, `name<TAB>condition<TAB>error
//! <TAB>value`, each different answer once. `<host>.at` has what was being asked
//! last: that is where a host stopped that did not live through it.
//!
//! The folder is `$BAE_PROBE_DIR`, or the one written in `bae-probe-dir.txt` next
//! to the plug-in's file (AE passes no environment on).

use std::collections::HashSet;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// Whether this is BAE's runner, not AE.
pub fn in_bae() -> bool {
    static IN: OnceLock<bool> = OnceLock::new();
    *IN.get_or_init(|| {
        std::env::current_exe().is_ok_and(|p| p.to_string_lossy().contains("bae-aex-runner"))
    })
}

fn folder() -> &'static PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let said = || {
            let mut at = this_file()?;
            // The bundle's own folder on macOS, the `.aex`'s on Windows.
            for _ in 0..6 {
                at = at.parent()?.to_path_buf();
                if let Ok(text) = std::fs::read_to_string(at.join("bae-probe-dir.txt")) {
                    return Some(PathBuf::from(text.trim()));
                }
            }
            None
        };
        let folder = std::env::var_os("BAE_PROBE_DIR")
            .map(PathBuf::from)
            .or_else(said);
        let folder = folder.unwrap_or_else(|| std::env::temp_dir().join("bae-probe"));
        let _ = std::fs::create_dir_all(&folder);
        folder
    })
}

fn path(end: &str) -> PathBuf {
    folder().join(format!("{}.{end}", if in_bae() { "bae" } else { "ae" }))
}

/// Writes an answer, the first time it is given.
pub fn note(name: &str, condition: &str, err: &str, value: &str) {
    static SAID: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let value = value.replace(['\n', '\t', '\r'], " ");
    let line = format!("{name}\t{condition}\t{err}\t{value}\n");
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.get_or_insert_with(HashSet::new).insert(line.clone()) {
        return;
    }
    // One write each: BAE's runners are several processes.
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path("txt"));
    if let Ok(mut file) = file {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Whether group `name` is to be asked: all are, unless `only.txt` in the folder
/// names some (`run.py ae callbacks events`). Read each time: the run goes from
/// one group to the next while AE stays open.
pub fn asked(name: &str) -> bool {
    let only = std::fs::read_to_string(path("only")).unwrap_or_default();
    let mut only = only.split_whitespace().peekable();
    only.peek().is_none() || only.any(|o| o == name)
}

/// What a copy of the probe's data is to hold instead, while a scene is built: a
/// script cannot set such data, so it leaves the number in the folder's `data.txt`.
pub fn told_data() -> Option<f64> {
    let text = std::fs::read_to_string(folder().join("data.txt")).ok()?;
    text.trim().parse().ok()
}

/// Every command as it comes, when the folder has an `<host>.order` (`run.py quit`): its
/// number, since when, on AE's own thread or another, which effect and which command.
pub fn order(what: &str) {
    static BEGAN: OnceLock<std::time::Instant> = OnceLock::new();
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let path = path("order");
    if !path.exists() {
        return;
    }
    let ms = BEGAN.get_or_init(std::time::Instant::now).elapsed().as_millis();
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let thread = if on_main() { "main" } else { "other" };
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = file.write_all(format!("{n}\t{ms}\t{thread}\t{what}\n").as_bytes());
    }
}

/// Whether this is the process's first thread.
fn on_main() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn pthread_main_np() -> i32;
        }
        // SAFETY: only asks.
        unsafe { pthread_main_np() != 0 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        static FIRST: OnceLock<std::thread::ThreadId> = OnceLock::new();
        *FIRST.get_or_init(|| std::thread::current().id()) == std::thread::current().id()
    }
}

/// Notes what is asked now.
pub fn at(what: &str) {
    let _ = std::fs::write(path("at"), what);
}

#[cfg(unix)]
fn this_file() -> Option<PathBuf> {
    use std::ffi::{CStr, c_char, c_int, c_void};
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
    // SAFETY: an address in this library, and room for the answer.
    let found = unsafe { dladdr(note as *const c_void, &mut info) };
    // SAFETY: a found file's name lives as long as the library.
    (found != 0).then(|| {
        PathBuf::from(
            unsafe { CStr::from_ptr(info.file) }
                .to_string_lossy()
                .as_ref(),
        )
    })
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
        Some(PathBuf::from(String::from_utf16_lossy(
            &name[..len as usize],
        )))
    }
}

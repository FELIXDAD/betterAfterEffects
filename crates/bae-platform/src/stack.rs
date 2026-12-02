//! Return addresses of the current thread as `module+0xoffset`, for crash
//! reports. Release binaries carry no symbol names; the offsets are turned
//! back into functions and lines with the build's PDB / dSYM
//! (tools/crash/symbolize.py). Plain OS calls, no symbolization, so it is safe
//! inside the panic hook.

use std::ffi::c_void;

/// Most frames recorded.
const MAX_FRAMES: usize = 128;

/// One line per frame, innermost first: `bae+0x1a2b3c`, or the bare address
/// when no loaded image contains it.
pub fn frames() -> Vec<String> {
    let mut ips = [std::ptr::null_mut::<c_void>(); MAX_FRAMES];
    let n = capture(&mut ips).min(MAX_FRAMES);
    ips[..n].iter().map(|&ip| describe(ip)).collect()
}

fn describe(ip: *mut c_void) -> String {
    let address = ip as usize;
    match module_of(ip) {
        Some((module, base)) => format!("{module}+0x{:x}", address.wrapping_sub(base)),
        None => format!("0x{address:x}"),
    }
}

#[cfg(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))]
fn capture(buf: &mut [*mut c_void]) -> usize {
    let len = libc::c_int::try_from(buf.len()).unwrap_or(libc::c_int::MAX);
    // SAFETY: `buf` has room for `len` pointers; backtrace writes at most that many.
    let n = unsafe { libc::backtrace(buf.as_mut_ptr(), len) };
    usize::try_from(n).unwrap_or(0)
}

#[cfg(windows)]
fn capture(buf: &mut [*mut c_void]) -> usize {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: `buf` has room for `len` pointers; the hash pointer may be null.
    let n = unsafe { RtlCaptureStackBackTrace(0, len, buf.as_mut_ptr(), std::ptr::null_mut()) };
    usize::from(n)
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(target_os = "linux", target_env = "gnu")
)))]
fn capture(_: &mut [*mut c_void]) -> usize {
    0
}

/// The file name and load address of the image containing `ip`.
#[cfg(unix)]
fn module_of(ip: *mut c_void) -> Option<(String, usize)> {
    // SAFETY: Dl_info is plain data; all-zero is a valid "empty" value.
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: dladdr only reads the address and fills `info`.
    if unsafe { libc::dladdr(ip.cast_const(), &mut info) } == 0 || info.dli_fbase.is_null() {
        return None;
    }
    let name = if info.dli_fname.is_null() {
        String::from("?")
    } else {
        // SAFETY: dladdr returned a NUL-terminated path owned by the loader.
        let path = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) }.to_string_lossy();
        file_name(&path).to_owned()
    };
    Some((name, info.dli_fbase as usize))
}

#[cfg(windows)]
fn module_of(ip: *mut c_void) -> Option<(String, usize)> {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: with FROM_ADDRESS the "name" is an address inside the module;
    // UNCHANGED_REFCOUNT leaves nothing to release.
    if unsafe { GetModuleHandleExW(flags, ip.cast_const().cast(), &mut module) } == 0 {
        return None;
    }
    let mut buf = [0u16; 512];
    // SAFETY: `buf` holds the given number of UTF-16 units.
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
    Some((file_name(&path).to_owned(), module as usize))
}

#[cfg(not(any(unix, windows)))]
fn module_of(_: *mut c_void) -> Option<(String, usize)> {
    None
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_name_this_test_binary() {
        let frames = frames();
        assert!(frames.len() > 2, "{frames:?}");
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            frames.iter().any(|f| f.starts_with(&format!("{name}+0x"))),
            "{name} not in {frames:?}"
        );
    }
}

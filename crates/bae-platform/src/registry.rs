//! What programs' installers wrote down for the whole machine in Windows' registry
//! (`HKEY_LOCAL_MACHINE`), to read. Elsewhere there is nothing.

/// The names of the keys in `key` (`SOFTWARE\…`).
#[cfg(windows)]
pub fn keys(key: &str) -> Vec<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    };
    let mut found = Vec::new();
    let mut open: HKEY = std::ptr::null_mut();
    let key = wide(key);
    // SAFETY: the name ends in a zero; what was opened is closed below.
    unsafe {
        let opened = RegOpenKeyExW(HKEY_LOCAL_MACHINE, key.as_ptr(), 0, KEY_READ, &mut open);
        if opened != ERROR_SUCCESS {
            return found;
        }
        for i in 0.. {
            // (A key's name has 255 characters at most.)
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let more = RegEnumKeyExW(
                open,
                i,
                name.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if more != ERROR_SUCCESS {
                break;
            }
            found.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        RegCloseKey(open);
    }
    found
}

/// The text of `value` in `key`.
#[cfg(windows)]
pub fn text(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let (key, value) = (wide(key), wide(value));
    let mut text = [0u16; 1024];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: the names end in a zero, and `text` has `bytes` bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let text = text.split(|c| *c == 0).next()?;
    (read == ERROR_SUCCESS).then(|| String::from_utf16_lossy(text))
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// See the Windows one.
#[cfg(not(windows))]
pub fn keys(_: &str) -> Vec<String> {
    Vec::new()
}

/// See the Windows one.
#[cfg(not(windows))]
pub fn text(_: &str, _: &str) -> Option<String> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_own_key_is_read() {
        let windows = r"SOFTWARE\Microsoft\Windows NT";
        assert!(keys(windows).iter().any(|k| k == "CurrentVersion"));
        let root = text(&format!(r"{windows}\CurrentVersion"), "SystemRoot");
        assert!(root.is_some_and(|r| std::path::Path::new(&r).is_dir()));
        assert_eq!(text(windows, "no such value"), None);
        assert!(keys(r"SOFTWARE\no such key").is_empty());
    }
}

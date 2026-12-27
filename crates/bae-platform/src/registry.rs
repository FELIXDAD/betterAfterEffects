//! What programs' installers wrote down for the whole machine in Windows' registry
//! (`HKEY_LOCAL_MACHINE`), and what the user set (`HKEY_CURRENT_USER`), to read. Elsewhere
//! there is nothing.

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
    let root = windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    text_in(root, key, value)
}

/// The text of `value` in the user's `key`.
#[cfg(windows)]
pub fn user_text(key: &str, value: &str) -> Option<String> {
    let root = windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
    text_in(root, key, value)
}

#[cfg(windows)]
fn text_in(
    root: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
    value: &str,
) -> Option<String> {
    use windows_sys::Win32::System::Registry::RRF_RT_REG_SZ;
    let mut text = [0u16; 1024];
    // SAFETY: any bytes are a text.
    unsafe { read(root, key, value, RRF_RT_REG_SZ, &mut text) }?;
    let text = text.split(|c| *c == 0).next()?;
    Some(String::from_utf16_lossy(text))
}

/// The number `value` in the user's `key`.
#[cfg(windows)]
pub fn user_number(key: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut number = [0u32; 1];
    // SAFETY: any bytes are a number.
    unsafe { read(HKEY_CURRENT_USER, key, value, RRF_RT_REG_DWORD, &mut number) }?;
    Some(number[0])
}

/// Reads `value`, of the kind `kind`, into `to`.
///
/// # Safety
/// Any bytes must be a `T`.
#[cfg(windows)]
unsafe fn read<T>(
    root: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
    value: &str,
    kind: u32,
    to: &mut [T],
) -> Option<()> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    let (key, value) = (wide(key), wide(value));
    let mut bytes = size_of_val(to) as u32;
    // SAFETY: the names end in a zero, and `to` has `bytes` bytes.
    let read = unsafe {
        windows_sys::Win32::System::Registry::RegGetValueW(
            root,
            key.as_ptr(),
            value.as_ptr(),
            kind,
            std::ptr::null_mut(),
            to.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (read == ERROR_SUCCESS).then_some(())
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

/// See the Windows one.
#[cfg(not(windows))]
pub fn user_text(_: &str, _: &str) -> Option<String> {
    None
}

/// See the Windows one.
#[cfg(not(windows))]
pub fn user_number(_: &str, _: &str) -> Option<u32> {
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
        // (Every user has a desktop with a wallpaper setting.)
        assert!(user_text(r"Control Panel\Desktop", "Wallpaper").is_some());
        assert_eq!(user_number(r"Control Panel\Desktop", "no such value"), None);
    }
}

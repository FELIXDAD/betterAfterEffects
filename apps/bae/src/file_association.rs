//! BAE in the system's "Open With" list for After Effects projects (#866),
//! never taking After Effects' default.
//!
//! macOS: `Info.plist` declares `.aep` with `LSHandlerRank` Alternate
//! (`xtask/src/dist.rs`). Windows ships without an installer, so the app
//! registers itself for the current user when it starts (Microsoft's
//! registration for file types: a ProgID, `OpenWithProgids` and the
//! application's Capabilities under `RegisteredApplications`); it never
//! writes `UserChoice`, which only the user may change.

/// The ProgID of `.aep` files opened by BAE.
#[cfg(windows)]
pub const AE_PROG_ID: &str = "BAE.AEProject";

/// Registers BAE as an "Open With" choice for `.aep` files, for the current
/// user, when it is not registered for this executable yet. Runs on a worker
/// (a few registry reads at every start).
pub fn register_open_with() {
    #[cfg(windows)]
    {
        let spawned = std::thread::Builder::new()
            .name("bae-file-association".into())
            .spawn(|| {
                if let Ok(exe) = std::env::current_exe()
                    && let Err(error) = win::register(&exe)
                {
                    tracing::warn!("could not register BAE for .aep files: {error}");
                }
            });
        if let Err(error) = spawned {
            tracing::warn!("could not register BAE for .aep files: {error}");
        }
    }
}

#[cfg(windows)]
mod win {
    use std::path::Path;

    use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
    };
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    use windows::core::HSTRING;

    use super::AE_PROG_ID;

    const CAPABILITIES: &str = r"Software\BAE\Capabilities";

    fn check(e: WIN32_ERROR) -> std::io::Result<()> {
        if e == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(e.0 as i32))
        }
    }

    /// `HKCU\<key>`'s value `name` ("" for the default value).
    fn get(key: &str, name: &str) -> Option<String> {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length are valid for the call.
        let e = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        (e == ERROR_SUCCESS).then(|| {
            let chars = (len as usize / 2).saturating_sub(1);
            String::from_utf16_lossy(&buf[..chars.min(buf.len())])
        })
    }

    /// Sets `HKCU\<key>`'s string value `name` (creating the key).
    fn set(key: &str, name: &str, value: &str) -> std::io::Result<()> {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let data: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `data` is a NUL-terminated UTF-16 string of the given byte length.
        check(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        })
    }

    pub(super) fn register(exe: &Path) -> std::io::Result<()> {
        let class = format!(r"Software\Classes\{AE_PROG_ID}");
        let command = format!("\"{}\" \"%1\"", exe.display());
        let open = format!(r"{class}\shell\open\command");
        if get(&open, "").as_deref() == Some(command.as_str())
            && get(r"Software\RegisteredApplications", "BAE").is_some()
        {
            return Ok(());
        }
        set(&class, "", "After Effects Project")?;
        set(
            &format!(r"{class}\DefaultIcon"),
            "",
            &format!("\"{}\",0", exe.display()),
        )?;
        set(&open, "", &command)?;
        // "Open With" only: the default stays the user's choice.
        set(r"Software\Classes\.aep\OpenWithProgids", AE_PROG_ID, "")?;
        set(CAPABILITIES, "ApplicationName", "BAE")?;
        set(
            CAPABILITIES,
            "ApplicationDescription",
            "BAE motion graphics and visual effects",
        )?;
        set(
            &format!(r"{CAPABILITIES}\FileAssociations"),
            ".aep",
            AE_PROG_ID,
        )?;
        set(r"Software\RegisteredApplications", "BAE", CAPABILITIES)?;
        // SAFETY: no item pointers with SHCNE_ASSOCCHANGED.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        tracing::info!("registered BAE for .aep files ({})", exe.display());
        Ok(())
    }
}

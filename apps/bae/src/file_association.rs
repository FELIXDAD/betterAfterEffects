//! BAE in the system's "Open With" list for After Effects projects (#866),
//! never taking After Effects' default by itself.
//!
//! macOS: `Info.plist` declares `.aep` with `LSHandlerRank` Alternate
//! (`xtask/src/dist.rs`). Windows ships without an installer, so the app
//! registers itself for the current user when it starts (Microsoft's
//! registration for file types: a ProgID, `OpenWithProgids` and the
//! application's Capabilities under `RegisteredApplications`); it never
//! writes `UserChoice`, which only the user may change.
//!
//! Preferences ▸ Startup & Repair ▸ File Association (BAE's group) shows the
//! app that opens `.aep` files and changes it when the user asks: on macOS
//! through LaunchServices (`file_association.m`), on Windows through the
//! system's "Open with" chooser (the user picks and confirms there).

/// Preferences' Set to BAE.
pub const SET_BAE: &str = "startup_repair.aep_set_bae";
/// Preferences' Restore to After Effects.
pub const RESTORE_AE: &str = "startup_repair.aep_restore_ae";
/// Reads the state again (when Preferences opens).
pub const QUERY: &str = "startup_repair.aep_query";
/// The placeholder the group's line shows the app's name in.
pub const DEFAULT_APP: &str = "<AepDefaultApp>";

/// Which app opens After Effects projects by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AepDefault {
    /// Its name ("" when none).
    pub app: String,
    pub is_bae: bool,
    pub is_ae: bool,
    pub ae_installed: bool,
    /// BAE can be made the default (macOS: it runs from an app bundle).
    pub can_set_bae: bool,
}

impl AepDefault {
    /// Whether Set to BAE and Restore to After Effects can be used: not when
    /// that app is the default already, Restore not without After Effects.
    pub fn buttons(&self) -> (bool, bool) {
        (
            self.can_set_bae && !self.is_bae,
            self.ae_installed && !self.is_ae,
        )
    }

    /// Shows it in Preferences.
    pub fn show(&self, settings: &mut bae_ui::settings::SettingsDialog) {
        let app = if self.app.is_empty() {
            "—"
        } else {
            &self.app
        };
        settings.set_info(DEFAULT_APP, app);
        let (set_bae, restore_ae) = self.buttons();
        settings.set_button_enabled(SET_BAE, set_bae);
        settings.set_button_enabled(RESTORE_AE, restore_ae);
    }
}

/// Runs a File Association request of Preferences on a worker (Set to BAE /
/// Restore to After Effects, then the state is read again; [`QUERY`] only
/// reads it) and gives the state to `done`. `parent`: the window's handle
/// (Windows' chooser is owned by it). `false` for other requests.
pub fn run(
    request: &str,
    parent: Option<isize>,
    done: impl FnOnce(AepDefault) + Send + 'static,
) -> bool {
    if ![QUERY, SET_BAE, RESTORE_AE].contains(&request) {
        return false;
    }
    let change = (request != QUERY).then_some(request == RESTORE_AE);
    let spawned = std::thread::Builder::new()
        .name("bae-file-association".into())
        .spawn(move || {
            if let Some(to_ae) = change {
                set_default(to_ae, parent);
            }
            done(query());
        });
    if let Err(error) = spawned {
        tracing::warn!("could not read the default app for .aep files: {error}");
    }
    true
}

/// The default app for `.aep` files now.
pub fn query() -> AepDefault {
    #[cfg(target_os = "macos")]
    {
        mac::query()
    }
    #[cfg(windows)]
    {
        win::query()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        AepDefault::default()
    }
}

fn set_default(to_ae: bool, parent: Option<isize>) {
    let _ = parent;
    #[cfg(target_os = "macos")]
    if !mac::set_default(to_ae) {
        tracing::warn!("could not change the default app for .aep files");
    }
    #[cfg(windows)]
    win::choose(to_ae, parent);
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = to_ae;
}

#[cfg(target_os = "macos")]
mod mac {
    use super::AepDefault;

    unsafe extern "C" {
        fn bae_aep_default(
            name: *mut std::ffi::c_char,
            capacity: usize,
            is_bae: &mut bool,
            is_ae: &mut bool,
            ae_installed: &mut bool,
            can_set_bae: &mut bool,
        );
        fn bae_aep_set_default(to_ae: bool) -> bool;
    }

    pub(super) fn query() -> AepDefault {
        let mut name = [0 as std::ffi::c_char; 512];
        let mut d = AepDefault::default();
        // SAFETY: the buffer and its length are valid; the function writes a
        // NUL-terminated string into it and the flags.
        unsafe {
            bae_aep_default(
                name.as_mut_ptr(),
                name.len(),
                &mut d.is_bae,
                &mut d.is_ae,
                &mut d.ae_installed,
                &mut d.can_set_bae,
            );
        }
        // SAFETY: NUL-terminated (the function writes an empty string at least).
        d.app = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        d
    }

    pub(super) fn set_default(to_ae: bool) -> bool {
        // SAFETY: plain values; called on a worker thread, as it must be.
        unsafe { bae_aep_set_default(to_ae) }
    }
}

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

    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_SUCCESS, HWND, WIN32_ERROR};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
        RRF_RT_REG_SZ, RegCloseKey, RegEnumValueW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
    };
    use windows::Win32::UI::Shell::{
        ASSOCF_NONE, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW,
        OAIF_ALLOW_REGISTRATION, OAIF_REGISTER_EXT, OPENASINFO, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
        SHChangeNotify, SHOpenWithDialog, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, PWSTR, w};

    use super::{AE_PROG_ID, AepDefault};

    /// After Effects' executable.
    const AE_EXE: &str = "afterfx.exe";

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
        get_in(HKEY_CURRENT_USER, key, name)
    }

    /// `<root>\<key>`'s string value `name`.
    fn get_in(root: HKEY, key: &str, name: &str) -> Option<String> {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length are valid for the call.
        let e = unsafe {
            RegGetValueW(
                root,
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

    /// What the shell says about `.aep` files (`AssocQueryStringW`).
    fn assoc(what: ASSOCSTR) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: the buffer and its length in characters are valid.
        let hr = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                what,
                w!(".aep"),
                PCWSTR::null(),
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
            )
        };
        hr.is_ok().then(|| {
            let chars = (len as usize).saturating_sub(1).min(buf.len());
            String::from_utf16_lossy(&buf[..chars])
        })
    }

    /// The ProgIDs registered for `.aep` (its class and "Open With" list).
    fn prog_ids() -> Vec<String> {
        let mut ids: Vec<String> = get_in(HKEY_CLASSES_ROOT, ".aep", "").into_iter().collect();
        let mut key = HKEY::default();
        // SAFETY: `key` receives an open key, closed below.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CLASSES_ROOT,
                w!(".aep\\OpenWithProgids"),
                Some(0),
                KEY_READ,
                &mut key,
            )
        };
        if opened == ERROR_SUCCESS {
            for index in 0.. {
                let mut name = [0u16; 256];
                let mut len = name.len() as u32;
                // SAFETY: the name buffer and its length are valid.
                let e = unsafe {
                    RegEnumValueW(
                        key,
                        index,
                        Some(PWSTR(name.as_mut_ptr())),
                        &mut len,
                        None,
                        None,
                        None,
                        None,
                    )
                };
                if e != ERROR_SUCCESS {
                    break;
                }
                ids.push(String::from_utf16_lossy(&name[..len as usize]));
            }
            // SAFETY: opened above.
            let _ = unsafe { RegCloseKey(key) };
        }
        ids
    }

    fn opens_with_ae(command: &str) -> bool {
        command.to_ascii_lowercase().contains(AE_EXE)
    }

    pub(super) fn query() -> AepDefault {
        let exe = assoc(ASSOCSTR_EXECUTABLE).unwrap_or_default();
        let is_bae =
            std::env::current_exe().is_ok_and(|me| me.to_string_lossy().eq_ignore_ascii_case(&exe));
        let is_ae = Path::new(&exe)
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(AE_EXE));
        let ae_installed = is_ae
            || get_in(
                HKEY_CLASSES_ROOT,
                r"Applications\AfterFX.exe\shell\open\command",
                "",
            )
            .is_some()
            || prog_ids().iter().filter(|id| *id != AE_PROG_ID).any(|id| {
                get_in(HKEY_CLASSES_ROOT, &format!(r"{id}\shell\open\command"), "")
                    .is_some_and(|c| opens_with_ae(&c))
            });
        AepDefault {
            app: assoc(ASSOCSTR_FRIENDLYAPPNAME).unwrap_or_default(),
            is_bae,
            is_ae,
            ae_installed,
            can_set_bae: true,
        }
    }

    /// Windows lets only the user change the default: its "How do you want
    /// to open this file?" chooser for an `.aep` file, where they pick BAE or
    /// After Effects with "Always use this app". When the chooser does not
    /// come up: Default apps in Settings (on Windows 11, BAE's own page); the
    /// shell reads the default again when BAE gets the focus back.
    pub(super) fn choose(_to_ae: bool, parent: Option<isize>) {
        // SAFETY: COM for the chooser on this worker thread (already
        // initialised is fine).
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let parent = parent.map(|h| HWND(h as *mut _));
        // The chooser needs an existing file: with a bare name, or forced
        // registration, Windows only says to use Settings.
        let shown = sample_file().is_some_and(|file| {
            let file = HSTRING::from(file.as_os_str());
            let info = OPENASINFO {
                pcszFile: PCWSTR(file.as_ptr()),
                pcszClass: PCWSTR::null(),
                oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT,
            };
            let started = Instant::now();
            // SAFETY: `info` and its strings live through the (modal) call.
            match unsafe { SHOpenWithDialog(parent, &info) } {
                Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => true,
                Err(error) => {
                    tracing::warn!("the Open with chooser did not open ({error})");
                    false
                }
                // Back at once: Windows showed no chooser (nobody picks an
                // app that fast).
                Ok(()) => started.elapsed() > Duration::from_millis(700),
            }
        });
        if !shown {
            let page = if windows_11() {
                w!("ms-settings:defaultapps?registeredAppUser=BAE")
            } else {
                w!("ms-settings:defaultapps")
            };
            // SAFETY: constant strings.
            unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    page,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
        }
    }

    /// An empty `.aep` in the temporary folder for the chooser (it is never
    /// opened).
    fn sample_file() -> Option<PathBuf> {
        let dir = std::env::temp_dir().join("BAE");
        let file = dir.join("Project.aep");
        if !file.exists() {
            std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(&file, []))
                .inspect_err(|e| tracing::warn!("{}: {e}", file.display()))
                .ok()?;
        }
        Some(file)
    }

    /// Windows 11 (build 22000 or later) can open Settings on an app's own
    /// default-apps page.
    fn windows_11() -> bool {
        get_in(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
        )
        .and_then(|build| build.trim().parse::<u32>().ok())
        .is_some_and(|build| build >= 22_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Set to BAE / Restore to After Effects are greyed when that app is the
    /// default already, Restore without After Effects, Set to BAE when BAE
    /// cannot be the default (macOS: not run from its app bundle).
    #[test]
    fn buttons_follow_the_default_app() {
        let ae = AepDefault {
            app: "Adobe After Effects 2026".into(),
            is_ae: true,
            ae_installed: true,
            can_set_bae: true,
            ..Default::default()
        };
        assert_eq!(ae.buttons(), (true, false));
        let bae = AepDefault {
            app: "BAE".into(),
            is_bae: true,
            ae_installed: true,
            can_set_bae: true,
            ..Default::default()
        };
        assert_eq!(bae.buttons(), (false, true));
        let without_ae = AepDefault {
            can_set_bae: true,
            ..Default::default()
        };
        assert_eq!(without_ae.buttons(), (true, false));
        assert_eq!(AepDefault::default().buttons(), (false, false));
    }

    /// Only File Association's requests run here.
    #[test]
    fn other_requests_are_not_run() {
        assert!(!run("disk.empty_disk_cache", None, |_| {}));
    }
}

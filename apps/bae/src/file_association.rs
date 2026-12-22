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

use std::path::Path;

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

/// Windows: the ProgID of `.bae` and `.baez` files.
#[cfg(any(windows, test))]
pub const PROJECT_FILE_PROG_ID: &str = "BAE.ProjectFile";

/// Windows: the class of the `.bae` project folders of earlier versions (their
/// `desktop.ini`, [`mark_project_folder`]); its default verb opens the folder
/// in BAE.
#[cfg(any(windows, test))]
pub const PROJECT_PROG_ID: &str = "BAE.Project";

/// Explorer can offer a chooser instead of opening the project when the
/// same BAE appears under two ProgIDs. Keep using its existing verb in
/// that case. A working file handler or a different app keeps its default.
#[cfg(any(windows, test))]
fn project_handler(default: &str, folder_listed: bool, file_missing: bool) -> &'static str {
    if default.eq_ignore_ascii_case(PROJECT_PROG_ID)
        || (folder_listed
            && (default.is_empty()
                || (file_missing && default.eq_ignore_ascii_case(PROJECT_FILE_PROG_ID))))
    {
        PROJECT_PROG_ID
    } else {
        PROJECT_FILE_PROG_ID
    }
}

/// Whether the program of a registered `command` (`"C:\BAE\bae.exe" "%1"`)
/// is there no more, or none is registered.
#[cfg(any(windows, test))]
fn opens_with_nothing(command: Option<&str>) -> bool {
    let Some(command) = command.map(str::trim).filter(|c| !c.is_empty()) else {
        return true;
    };
    let program = match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => command.split(" \"").next(),
    };
    // Not to be seen for another reason: it may be there.
    program.is_some_and(|p| Path::new(p).try_exists().is_ok_and(|there| !there))
}

/// Registers BAE for the current user: as the app of its project files
/// (`.bae`, `.baez`: a double-click opens them, on a network drive too),
/// unless they open in another app or in another BAE that is still there; as
/// an "Open With" choice for `.aep` files, and the class `.bae` folders open
/// in BAE with ([`PROJECT_PROG_ID`]), when these are not registered for this
/// executable yet. Runs on a worker (a few registry reads at every start).
pub fn register_open_with() {
    #[cfg(windows)]
    {
        let spawned = std::thread::Builder::new()
            .name("bae-file-association".into())
            .spawn(|| {
                if let Ok(exe) = std::env::current_exe()
                    && let Err(error) = win::register(&exe)
                {
                    tracing::warn!("could not register BAE for its file types: {error}");
                }
            });
        if let Err(error) = spawned {
            tracing::warn!("could not register BAE for its file types: {error}");
        }
    }
}

/// Windows: makes the `.bae` folder `dir` open in BAE on a double-click in
/// Explorer, as a `.bae` package does on macOS. Microsoft's per-folder
/// class: a hidden system `desktop.ini` naming [`PROJECT_PROG_ID`], and the
/// folder read-only (to Explorer: customized; files in it stay writable).
/// Ordinary folders keep their behavior, and Open still goes into this one.
/// Zipping drops the ini's attributes, so every open and save checks it.
pub fn mark_project_folder(dir: &Path) {
    #[cfg(windows)]
    if let Err(error) = std::env::current_exe().and_then(|exe| win::mark(dir, &exe)) {
        tracing::warn!(
            "{} will not open in BAE from Explorer: {error}",
            dir.display()
        );
    }
    #[cfg(not(windows))]
    let _ = dir;
}

/// The `desktop.ini` of a `.bae` folder ([`mark_project_folder`]), UTF-16
/// with a byte order mark so any path of BAE fits.
#[cfg(any(windows, test))]
pub fn desktop_ini(exe: &Path) -> Vec<u8> {
    let text = format!(
        "[.ShellClassInfo]\r\nDirectoryClass={PROJECT_PROG_ID}\r\nIconResource={},0\r\n",
        exe.display()
    );
    [0xFF, 0xFE]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect()
}

#[cfg(windows)]
mod win {
    use std::path::Path;

    use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
        RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
        RegSetKeyValueW,
    };
    use windows::Win32::UI::Shell::{
        ASSOCF_NONE, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW,
        SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, PWSTR, w};

    use super::{AE_PROG_ID, AepDefault, PROJECT_FILE_PROG_ID, PROJECT_PROG_ID};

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
        let project = format!(r"Software\Classes\{PROJECT_PROG_ID}");
        // Not `open`: Open keeps going into the folder.
        let project_verb = format!(r"{project}\shell\baeopen");
        let verb_label = crate::i18n::tr("Open in BAE");
        register_project_files(exe, &command)?;
        if get(&open, "").as_deref() == Some(command.as_str())
            && get(r"Software\RegisteredApplications", "BAE").is_some()
            && get(&format!(r"{project_verb}\command"), "").as_deref() == Some(command.as_str())
            && get(&project_verb, "").as_deref() == Some(verb_label)
        {
            return Ok(());
        }
        set(&project, "", crate::i18n::tr("BAE Project"))?;
        set(&project, "CanUseForDirectory", "")?;
        set(
            &format!(r"{project}\DefaultIcon"),
            "",
            &format!("\"{}\",0", exe.display()),
        )?;
        set(&format!(r"{project}\shell"), "", "baeopen")?;
        set(&project_verb, "", verb_label)?;
        set(&format!(r"{project_verb}\command"), "", &command)?;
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
        changed();
        tracing::info!("registered BAE for its file types ({})", exe.display());
        Ok(())
    }

    /// The shell reads the file types again.
    fn changed() {
        // SAFETY: no item pointers with SHCNE_ASSOCCHANGED.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }

    /// `.bae` and `.baez` files open in this BAE (`command`), if the one they
    /// are registered for is gone (a test build, a folder that was deleted) or
    /// none is.
    fn register_project_files(exe: &Path, command: &str) -> std::io::Result<()> {
        let class = format!(r"Software\Classes\{PROJECT_FILE_PROG_ID}");
        let open = format!(r"{class}\shell\open\command");
        let mut wrote = false;
        let file_missing = super::opens_with_nothing(get(&open, "").as_deref());
        if file_missing {
            set(&class, "", crate::i18n::tr("BAE Project"))?;
            set(
                &format!(r"{class}\DefaultIcon"),
                "",
                &format!("\"{}\",0", exe.display()),
            )?;
            set(&open, "", command)?;
            wrote = true;
        }
        for ext in [".bae", ".baez"] {
            let class = format!(r"Software\Classes\{ext}");
            let choices = format!(r"{class}\OpenWithProgids");
            let default = get(&class, "").unwrap_or_default();
            let handler = super::project_handler(
                &default,
                get(&choices, PROJECT_PROG_ID).is_some(),
                file_missing,
            );
            if default.is_empty()
                || (default.eq_ignore_ascii_case(PROJECT_FILE_PROG_ID)
                    && handler == PROJECT_PROG_ID)
            {
                set(&class, "", handler)?;
                wrote = true;
            }
            if handler == PROJECT_PROG_ID && get(&choices, PROJECT_FILE_PROG_ID).is_some() {
                // Remove only our duplicate listing, never the user's choice.
                // SAFETY: both strings are NUL-terminated for the call.
                check(unsafe {
                    RegDeleteKeyValueW(
                        HKEY_CURRENT_USER,
                        &HSTRING::from(&choices),
                        &HSTRING::from(PROJECT_FILE_PROG_ID),
                    )
                })?;
                wrote = true;
            }
            if get(&choices, handler).is_none() {
                set(&choices, handler, "")?;
                wrote = true;
            }
            let types = format!(r"{CAPABILITIES}\FileAssociations");
            if get(&types, ext).as_deref() != Some(handler) {
                set(&types, ext, handler)?;
                wrote = true;
            }
        }
        // What the "Open with" chooser writes when somebody picks the program
        // itself there: by its file name, with the path it had.
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        let chosen = format!(r"Software\Classes\Applications\{name}\shell\open\command");
        if let Some(old) = get(&chosen, "")
            && super::opens_with_nothing(Some(&old))
        {
            set(&chosen, "", command)?;
            wrote = true;
        }
        if wrote {
            changed();
            tracing::info!("BAE's project files open in {}", exe.display());
        }
        Ok(())
    }

    /// [`super::mark_project_folder`] with `exe` as BAE.
    pub(super) fn mark(dir: &Path, exe: &Path) -> std::io::Result<()> {
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_SYSTEM,
            FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW,
        };
        let attributes = |path: &Path, value: FILE_FLAGS_AND_ATTRIBUTES| {
            // SAFETY: a NUL-terminated path for the call.
            unsafe { SetFileAttributesW(&HSTRING::from(path), value) }
                .map_err(std::io::Error::other)
        };
        let ini = dir.join("desktop.ini");
        let wanted = super::desktop_ini(exe);
        match std::fs::read(&ini) {
            Ok(bytes) if bytes == wanted => {}
            // A hidden system file is not replaced in place.
            Ok(_) => {
                attributes(&ini, FILE_ATTRIBUTE_NORMAL)?;
                std::fs::write(&ini, &wanted)?;
            }
            Err(_) => std::fs::write(&ini, &wanted)?,
        }
        attributes(&ini, FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)?;
        let mut permissions = std::fs::metadata(dir)?.permissions();
        if !permissions.readonly() {
            permissions.set_readonly(true);
            std::fs::set_permissions(dir, permissions)?;
        }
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

    /// Windows (10 and later) lets only the user change the default, in
    /// Settings ▸ Apps ▸ Default apps: opened on BAE's own page (Windows 11),
    /// else on the list. The "Open with" chooser only shows a notice saying
    /// so. The shell reads the default again when BAE gets the focus back.
    pub(super) fn choose(_to_ae: bool, _parent: Option<isize>) {
        let open = |page: PCWSTR| {
            // SAFETY: constant strings; ShellExecuteW returns a value above 32
            // when it started the target.
            let result = unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    page,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            result.0 as isize > 32
        };
        if !(windows_11() && open(w!("ms-settings:defaultapps?registeredAppUser=BAE")))
            && !open(w!("ms-settings:defaultapps"))
        {
            tracing::warn!("could not open Default apps in Settings");
        }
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

    #[test]
    fn one_open_with_entry_for_an_upgraded_project() {
        let folder = PROJECT_PROG_ID;
        let file = PROJECT_FILE_PROG_ID;
        assert_eq!(project_handler("", false, true), file);
        assert_eq!(project_handler(folder, true, false), folder);
        assert_eq!(project_handler("", true, true), folder);
        assert_eq!(project_handler(file, true, true), folder);
        assert_eq!(project_handler(file, true, false), file);
        assert_eq!(project_handler("Other", true, true), file);
    }

    /// A `.bae` folder's `desktop.ini`: the class its double-click opens it
    /// in BAE with, BAE's icon; UTF-16 so any path fits.
    #[test]
    fn project_folders_name_their_class() {
        let ini = desktop_ini(Path::new(r"C:\程序\BAE\bae.exe"));
        assert_eq!(&ini[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = ini[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            "[.ShellClassInfo]\r\nDirectoryClass=BAE.Project\r\nIconResource=C:\\程序\\BAE\\bae.exe,0\r\n"
        );
    }

    /// Project files registered for a program that was deleted (a test build)
    /// are taken over at the next start of a BAE; those of one that is there
    /// stay.
    #[test]
    fn only_a_program_that_is_gone_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("BAE 测试").join("bae.exe");
        let command = format!("\"{}\" \"%1\"", exe.display());
        let unquoted = format!("{} \"%1\"", exe.display());
        assert!(opens_with_nothing(None));
        assert!(opens_with_nothing(Some("")));
        assert!(opens_with_nothing(Some(&command)));
        assert!(opens_with_nothing(Some(&unquoted)));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        assert!(!opens_with_nothing(Some(&command)));
        assert!(!opens_with_nothing(Some(&unquoted)));
    }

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

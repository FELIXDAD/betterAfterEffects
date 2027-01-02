//! Native file dialogs for the file commands (rfd): NSOpenPanel / NSSavePanel
//! sheets on macOS, IFileOpenDialog / IFileSaveDialog on Windows, owned by the
//! main window. Other platforms fall back to [`NoDialogs`]. Save As on Windows
//! is our own IFileSaveDialog ([`super::win_save`]), which treats a `.bae`
//! folder as the project it is instead of walking into it. Questions and errors
//! are AE-style alerts, not native message boxes ([`crate::files::Asking`]).
//!
//! A project is one file; an earlier version saved a `.bae` as a folder. macOS
//! panels can pick a file or a folder, so the open panel accepts both; Windows
//! dialogs pick one or the other, so there the user picks the `project.json`
//! inside such a folder (`document::project_path` maps it back).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use winit::window::Window;

use crate::files::{FileDialogs, NoDialogs, UnsavedChoice};
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use crate::i18n::tr;
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use bae_model::project::{BAEZ_EXTENSION, PROJECT_EXTENSIONS};

/// The native dialogs, as sheets / owned windows of `parent`.
pub struct Native {
    #[cfg_attr(
        not(any(target_os = "macos", windows, target_os = "linux")),
        allow(dead_code)
    )]
    parent: Option<Arc<Window>>,
}

impl Native {
    pub fn new(parent: Option<Arc<Window>>) -> Self {
        Native { parent }
    }
}

/// To be kept for as long as a window or a menu of the system's is open that BAE waits for: plug-ins that
/// stay rest meanwhile, and wait for nothing of BAE's.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn in_a_window() -> bae_aex::effect::scripts::Away {
    bae_aex::effect::scripts::away()
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl Native {
    #[cfg(windows)]
    fn save_windows(
        &self,
        name: &str,
        dir: Option<&Path>,
        offer_25: bool,
    ) -> Option<(PathBuf, bool)> {
        let mut types = save_types();
        if offer_25 {
            types.push((tr("After Effects 25.x Project (.aep)"), "aep"));
        }
        let (path, selected) = super::win_save::pick(&super::win_save::SaveRequest {
            title: tr("Save As"),
            name,
            dir,
            types: &types,
            parent: self.parent.as_deref().and_then(hwnd),
        })?;
        Some((path, offer_25 && selected as usize == types.len()))
    }

    fn files(&self) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new();
        match &self.parent {
            Some(window) => dialog.set_parent(&**window),
            None => dialog,
        }
    }
}

/// What this program's own projects are called in the Save dialog.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn own_project() -> &'static str {
    tr(match bae_platform::product().extension {
        "bai" => "BAI Project",
        "bpr" => "BPR Project",
        "bps" => "BPS Project",
        _ => "BAE Project",
    })
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn save_types() -> Vec<(&'static str, &'static str)> {
    let mut types = vec![(own_project(), bae_platform::product().extension)];
    if bae_platform::is_suite() {
        types = bae_ui::suite::FACES
            .iter()
            .map(|(_, title, ext)| (*title, *ext))
            .collect();
    }
    types.extend([
        (tr("BAE Package"), "baez"),
        (tr("After Effects Project (.aep)"), "aep"),
    ]);
    types
}
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl FileDialogs for Native {
    fn pick_project(&mut self) -> Option<PathBuf> {
        let _away = in_a_window();
        // After Effects projects open too (#866).
        let dialog = self.files().set_title(tr("Open Project"));
        // Premiere's own in the program that edits (`files::opens_as_premiere`).
        let premiere = bae_platform::product().workspace == bae_platform::BPR.workspace;
        let mut all = PROJECT_EXTENSIONS.to_vec();
        all.extend([BAEZ_EXTENSION, "aep", "mogrt"]);
        all.extend(premiere.then_some("prproj"));
        if bae_platform::is_suite() {
            all.extend([
                "prproj", "xml", "otio", "ai", "psd", "psb", "blend", "glb", "gltf", "obj", "fbx",
                "drp", "edl", "aaf",
            ]);
        }
        #[cfg(target_os = "macos")]
        {
            dialog
                .add_filter(tr("All Acceptable Files"), &all)
                .pick_file_or_folder()
        }
        #[cfg(any(windows, target_os = "linux"))]
        {
            all.push("json");
            let mut own = PROJECT_EXTENSIONS.to_vec();
            own.extend([BAEZ_EXTENSION, "json"]);
            let mut dialog = dialog.add_filter(tr("All Acceptable Files"), &all);
            if premiere {
                dialog = dialog.add_filter(tr("Premiere Project (.prproj)"), &["prproj"]);
            }
            dialog
                .add_filter(tr("BAE Project (.bae, .baez, project.json)"), &own)
                .add_filter(tr("After Effects Project (.aep)"), &["aep"])
                .add_filter(tr("Motion Graphics Template (.mogrt)"), &["mogrt"])
                .pick_file()
        }
    }

    fn pick_save_path(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        let _away = in_a_window();
        #[cfg(not(windows))]
        let types = save_types();
        #[cfg(target_os = "macos")]
        {
            let mut dialog = self
                .files()
                .set_title(tr("Save As"))
                .set_file_name(name)
                .set_format_label(tr("Format:"));
            for (name, extension) in &types {
                dialog = dialog.add_filter(*name, &[*extension]);
            }
            if let Some(dir) = dir {
                dialog = dialog.set_directory(dir);
            }
            dialog.save_file()
        }
        // Our own IFileSaveDialog: rfd's walks into `.bae` folders (issue #126).
        #[cfg(windows)]
        {
            self.save_windows(name, dir, false).map(|(path, _)| path)
        }
        #[cfg(target_os = "linux")]
        {
            let mut dialog = self.files().set_title(tr("Save As")).set_file_name(name);
            for (name, extension) in &types {
                dialog = dialog.add_filter(*name, &[*extension]);
            }
            if let Some(dir) = dir {
                dialog = dialog.set_directory(dir);
            }
            dialog.save_file()
        }
    }

    #[cfg(windows)]
    fn pick_save_as(&mut self, name: &str, dir: Option<&Path>) -> Option<(PathBuf, bool)> {
        self.save_windows(name, dir, true)
    }

    fn save_dialog_confirms_replace(&self) -> bool {
        // In BAE.app, a `.bae` folder is a package (Info.plist), so the save
        // panel treats it as a file and asks before replacing; a bare binary
        // does not. (It always asks about files.)
        cfg!(target_os = "macos")
            && std::env::current_exe()
                .is_ok_and(|exe| exe.to_string_lossy().contains(".app/Contents/MacOS/"))
    }

    // The questions and errors are alerts ([`crate::files::Asking`]); a run
    // without them asks nothing.
    fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice {
        NoDialogs.ask_unsaved(name)
    }

    fn confirm_replace(&mut self, name: &str) -> bool {
        NoDialogs.confirm_replace(name)
    }

    fn error(&mut self, message: &str) {
        NoDialogs.error(message);
    }
}

/// The window's Win32 handle, to own the save dialog.
#[cfg(windows)]
pub(super) fn hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(windows::Win32::Foundation::HWND(
            handle.hwnd.get() as *mut std::ffi::c_void
        )),
        _ => None,
    }
}

/// Has BAE's window take the pointer and the keys again. A plug-in's window that waits for an
/// answer stops that ("modal"), and only the plug-in undoes it: not one that crashed or was
/// ended meanwhile, after which nothing in BAE could be clicked any more, nor saved.
#[cfg(windows)]
pub(super) fn take_input_again(window: &Window) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
    };
    let Some(ours) = hwnd(window) else {
        return;
    };
    // SAFETY: the window is alive and of this thread; the others are only asked about.
    unsafe {
        if IsWindowEnabled(ours).as_bool() {
            return;
        }
        // (BAE's own system dialogs do the same, for as long as they are open.)
        let mut last = None;
        while let Ok(dialog) = FindWindowExW(
            None,
            last,
            windows::core::w!("#32770"),
            windows::core::PCWSTR::null(),
        ) {
            let mut process = 0;
            GetWindowThreadProcessId(dialog, Some(&mut process));
            let owned = GetWindow(dialog, GW_OWNER).is_ok_and(|owner| owner == ours);
            if process == std::process::id() && owned && IsWindowVisible(dialog).as_bool() {
                return;
            }
            last = Some(dialog);
        }
        tracing::warn!("a plug-in ended and left BAE's window without input: given back");
        let _ = EnableWindow(ours, true);
    }
}

/// Brings BAE's window in front of other programs' and gives it the keyboard: after a plug-in's
/// window, or when a file is opened from elsewhere.
///
/// Windows lets a program do that while Alt is down, so winit presses it, and lets it go when the
/// window has the keyboard already or not yet: then that Alt opened the menu bar, and the next
/// key was the menu's (Ctrl+Z did nothing). Another key in between, one nobody has, and it does
/// not.
pub(super) fn to_front(window: &Window) {
    #[cfg(not(windows))]
    window.focus_window();
    #[cfg(windows)]
    if let Some(ours) = hwnd(window) {
        handle_to_front(ours);
    }
}

/// [`to_front`] where nobody is: a plug-in's window went with its process, and Windows put its
/// desktop there, as BAE's own could not be used yet.
#[cfg(windows)]
pub(super) fn to_front_of_nobody(window: &Window) {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetShellWindow};
    // SAFETY: gives windows or none.
    let (front, desktop) = unsafe { (GetForegroundWindow(), GetShellWindow()) };
    if front.is_invalid() || front == desktop {
        to_front(window);
    }
}

/// [`to_front`], from any thread.
#[cfg(windows)]
pub(super) fn handle_to_front(ours: windows::Win32::Foundation::HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
        VIRTUAL_KEY, VK_MENU,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, IsWindowVisible, SetForegroundWindow,
    };
    /// Not the number of any key.
    const NOBODYS: VIRTUAL_KEY = VIRTUAL_KEY(0xe8);
    let key = |key, up| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: match up {
                    true => KEYEVENTF_KEYUP,
                    false => KEYBD_EVENT_FLAGS(0),
                },
                ..Default::default()
            },
        },
    };
    let keys = [
        key(VK_MENU, false),
        key(NOBODYS, false),
        key(NOBODYS, true),
        key(VK_MENU, true),
    ];
    // SAFETY: BAE's window, which may be gone; four keys as the system has them.
    unsafe {
        if GetForegroundWindow() == ours
            || !IsWindowVisible(ours).as_bool()
            || IsIconic(ours).as_bool()
        {
            return;
        }
        SendInput(&keys, size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(ours);
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl FileDialogs for Native {
    fn pick_project(&mut self) -> Option<PathBuf> {
        NoDialogs.pick_project()
    }

    fn pick_save_path(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        NoDialogs.pick_save_path(name, dir)
    }

    fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice {
        NoDialogs.ask_unsaved(name)
    }

    fn confirm_replace(&mut self, name: &str) -> bool {
        NoDialogs.confirm_replace(name)
    }

    fn error(&mut self, message: &str) {
        NoDialogs.error(message);
    }
}

/// The native open panel for modules ([`bae_ui::files::FilePicker`]): File >
/// Import and other choosers, owned by the main window.
pub struct NativePicker {
    #[cfg_attr(
        not(any(target_os = "macos", windows, target_os = "linux")),
        allow(dead_code)
    )]
    parent: Option<Arc<Window>>,
}

impl NativePicker {
    pub fn new(parent: Option<Arc<Window>>) -> Self {
        NativePicker { parent }
    }
}

impl bae_ui::files::FilePicker for NativePicker {
    #[cfg(target_os = "macos")]
    fn import(&self, request: &bae_ui::files::OpenRequest) -> bae_ui::files::ImportSelection {
        let _away = in_a_window();
        super::mac_panels::import(self.parent.as_deref(), request)
    }

    #[cfg(windows)]
    fn import(&self, request: &bae_ui::files::OpenRequest) -> bae_ui::files::ImportSelection {
        let _away = in_a_window();
        super::win_import::pick(request, self.parent.as_deref().and_then(hwnd))
    }

    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        let _away = in_a_window();
        Native::new(self.parent.clone())
            .files()
            .set_title(title)
            .pick_folder()
    }
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    fn open(&self, request: &bae_ui::files::OpenRequest) -> Vec<PathBuf> {
        let _away = in_a_window();
        let mut dialog = Native::new(self.parent.clone())
            .files()
            .set_title(&request.title);
        for (label, extensions) in &request.filters {
            dialog = dialog.add_filter(label, extensions);
        }
        #[cfg(target_os = "macos")]
        if request.folders {
            return if request.multiple {
                dialog.pick_files_or_folders().unwrap_or_default()
            } else {
                dialog.pick_file_or_folder().into_iter().collect()
            };
        }
        if request.multiple {
            dialog.pick_files().unwrap_or_default()
        } else {
            dialog.pick_file().into_iter().collect()
        }
    }

    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    fn open(&self, _request: &bae_ui::files::OpenRequest) -> Vec<PathBuf> {
        Vec::new()
    }

    #[cfg(any(target_os = "macos", windows))]
    fn save_output(
        &self,
        request: &bae_ui::files::SaveRequest,
        folder: &str,
        checked: bool,
    ) -> Option<(PathBuf, Option<String>)> {
        let _away = in_a_window();
        #[cfg(target_os = "macos")]
        {
            super::mac_panels::output(self.parent.as_deref(), request, folder, checked)
        }
        #[cfg(windows)]
        super::win_save::output(
            self.parent.as_deref().and_then(hwnd),
            request,
            folder,
            checked,
        )
        .inspect_err(|error| tracing::warn!("render output dialog: {error}"))
        .ok()?
    }

    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    fn save(&self, request: &bae_ui::files::SaveRequest) -> Option<PathBuf> {
        let _away = in_a_window();
        let mut dialog = Native::new(self.parent.clone())
            .files()
            .set_title(&request.title)
            .set_file_name(&request.file_name);
        if let Some(dir) = &request.directory {
            dialog = dialog.set_directory(dir);
        }
        for (label, extensions) in &request.filters {
            dialog = dialog.add_filter(label, extensions);
        }
        let chosen = dialog.save_file();
        #[cfg(target_os = "linux")]
        let chosen = chosen.map(|path| request.with_extension(path));
        chosen
    }
}

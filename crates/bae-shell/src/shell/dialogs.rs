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
#[cfg(any(target_os = "macos", windows))]
use crate::i18n::tr;
#[cfg(any(target_os = "macos", windows))]
use bae_model::project::{BAEZ_EXTENSION, PROJECT_EXTENSIONS};

/// The native dialogs, as sheets / owned windows of `parent`.
pub struct Native {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    parent: Option<Arc<Window>>,
}

impl Native {
    pub fn new(parent: Option<Arc<Window>>) -> Self {
        Native { parent }
    }
}

#[cfg(any(target_os = "macos", windows))]
impl Native {
    fn files(&self) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new();
        match &self.parent {
            Some(window) => dialog.set_parent(&**window),
            None => dialog,
        }
    }
}

/// What this program's own projects are called in the Save dialog.
#[cfg(any(target_os = "macos", windows))]
fn own_project() -> &'static str {
    tr(match bae_platform::product().extension {
        "bai" => "BAI Project",
        "bpr" => "BPR Project",
        "bps" => "BPS Project",
        _ => "BAE Project",
    })
}

#[cfg(any(target_os = "macos", windows))]
impl FileDialogs for Native {
    fn pick_project(&mut self) -> Option<PathBuf> {
        // After Effects projects open too (#866).
        let dialog = self.files().set_title(tr("Open Project"));
        // Premiere's own in the program that edits (`files::opens_as_premiere`).
        let premiere = bae_platform::product().workspace == bae_platform::BPR.workspace;
        let mut all = PROJECT_EXTENSIONS.to_vec();
        all.extend([BAEZ_EXTENSION, "aep", "mogrt"]);
        all.extend(premiere.then_some("prproj"));
        #[cfg(target_os = "macos")]
        {
            dialog
                .add_filter(tr("All Acceptable Files"), &all)
                .pick_file_or_folder()
        }
        #[cfg(windows)]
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
        #[cfg(target_os = "macos")]
        {
            let mut dialog = self
                .files()
                .set_title(tr("Save As"))
                .set_file_name(name)
                .set_format_label(tr("Format:"))
                .add_filter(own_project(), &[bae_platform::product().extension])
                .add_filter(tr("BAE Package"), &["baez"])
                .add_filter(tr("After Effects Project (.aep)"), &["aep"]);
            if let Some(dir) = dir {
                dialog = dialog.set_directory(dir);
            }
            dialog.save_file()
        }
        // Our own IFileSaveDialog: rfd's walks into `.bae` folders (issue #126).
        #[cfg(windows)]
        {
            super::win_save::pick(&super::win_save::SaveRequest {
                title: tr("Save As"),
                name,
                dir,
                types: &[
                    (own_project(), bae_platform::product().extension),
                    (tr("BAE Package"), "baez"),
                    (tr("After Effects Project (.aep)"), "aep"),
                ],
                parent: self.parent.as_deref().and_then(hwnd),
            })
        }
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

#[cfg(not(any(target_os = "macos", windows)))]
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
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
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
        super::mac_panels::import(self.parent.as_deref(), &request.title)
    }

    #[cfg(windows)]
    fn import(&self, request: &bae_ui::files::OpenRequest) -> bae_ui::files::ImportSelection {
        super::win_import::pick(&request.title, self.parent.as_deref().and_then(hwnd))
    }

    #[cfg(any(target_os = "macos", windows))]
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        Native::new(self.parent.clone())
            .files()
            .set_title(title)
            .pick_folder()
    }
    #[cfg(any(target_os = "macos", windows))]
    fn open(&self, request: &bae_ui::files::OpenRequest) -> Vec<PathBuf> {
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

    #[cfg(not(any(target_os = "macos", windows)))]
    fn open(&self, _request: &bae_ui::files::OpenRequest) -> Vec<PathBuf> {
        Vec::new()
    }

    #[cfg(any(target_os = "macos", windows))]
    fn save(&self, request: &bae_ui::files::SaveRequest) -> Option<PathBuf> {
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
        dialog.save_file()
    }
}

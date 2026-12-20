//! The PF AE Adv App suite (versions 1 and 2): what AE's application does
//! for a plug-in outside its effect (the project's state, the windows, the
//! Info panel).

use std::ffi::c_char;

use after_effects_sys as ae;

use crate::host::{running, unsupported};

fn none() -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

/// PF_SetProjectDirty: BAE's project changes with what a command gives back
/// (parameters, sequence data); nothing more to mark.
unsafe extern "C" fn set_project_dirty() -> ae::PF_Err {
    none()
}

/// PF_SaveProject: reported (saving is the user's in BAE).
unsafe extern "C" fn save_project() -> ae::PF_Err {
    // SAFETY: called while the plug-in runs a command, or outside one.
    match unsafe { running() } {
        Some(call) => unsupported(call, "saving the project"),
        None => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// PF_SaveBackgroundState, PF_ForceForeground, PF_RestoreBackgroundState:
/// for a plug-in about to show a window while AE is in the background. The
/// runner does not bring its windows to the front yet.
unsafe extern "C" fn foreground() -> ae::PF_Err {
    none()
}

/// PF_RefreshAllWindows: BAE redraws its views after every command.
unsafe extern "C" fn refresh_all_windows() -> ae::PF_Err {
    none()
}

// The Info panel functions: BAE's Info panel does not show what plug-ins
// draw in it yet.

unsafe extern "C" fn info_text(_: *const c_char, _: *const c_char) -> ae::PF_Err {
    none()
}

unsafe extern "C" fn info_color(_: ae::PF_Pixel) -> ae::PF_Err {
    none()
}

unsafe extern "C" fn info_text3(
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
) -> ae::PF_Err {
    none()
}

unsafe extern "C" fn info_text3_plus(
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
) -> ae::PF_Err {
    none()
}

unsafe extern "C" fn append_info_text(_: *const c_char) -> ae::PF_Err {
    none()
}

pub(super) static ADV_APP_SUITE1: ae::PF_AdvAppSuite1 = ae::PF_AdvAppSuite1 {
    PF_SetProjectDirty: Some(set_project_dirty),
    PF_SaveProject: Some(save_project),
    PF_SaveBackgroundState: Some(foreground),
    PF_ForceForeground: Some(foreground),
    PF_RestoreBackgroundState: Some(foreground),
    PF_RefreshAllWindows: Some(refresh_all_windows),
    PF_InfoDrawText: Some(info_text),
    PF_InfoDrawColor: Some(info_color),
    PF_InfoDrawText3: Some(info_text3),
    PF_InfoDrawText3Plus: Some(info_text3_plus),
};

pub(super) static ADV_APP_SUITE2: ae::PF_AdvAppSuite2 = ae::PF_AdvAppSuite2 {
    PF_SetProjectDirty: Some(set_project_dirty),
    PF_SaveProject: Some(save_project),
    PF_SaveBackgroundState: Some(foreground),
    PF_ForceForeground: Some(foreground),
    PF_RestoreBackgroundState: Some(foreground),
    PF_RefreshAllWindows: Some(refresh_all_windows),
    PF_InfoDrawText: Some(info_text),
    PF_InfoDrawColor: Some(info_color),
    PF_InfoDrawText3: Some(info_text3),
    PF_InfoDrawText3Plus: Some(info_text3_plus),
    PF_AppendInfoText: Some(append_info_text),
};

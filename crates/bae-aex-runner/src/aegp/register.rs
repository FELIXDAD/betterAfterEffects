//! What a plug-in sets up for later when it starts: hooks, menu commands, panels (the
//! Register, Command and Workspace Panel suites), and what it asks about itself then.
//! AE takes all of it from general plug-ins and effects alike. BAE does too, so that they
//! start; of the hooks it runs the idle ones ([`super::script`]) and, when the runner ends,
//! those for the end. Commands and panels are shown nowhere yet: the log says so once.

use std::ffi::{c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use after_effects_sys as ae;

use super::script::{register_idle_hook, utf16_handle};
use super::{STUB_SLOTS, Stub, bad, fresh, ok, stubs_of, table};
use crate::gaps::not_yet;
use crate::general;

/// The hooks for AE's end: whose, the hook, what it is handed.
static DEATHS: Mutex<Vec<(ae::AEGP_PluginID, usize, usize)>> = Mutex::new(Vec::new());

/// The plug-ins' hooks for AE's end: this process ends.
pub fn over() {
    let hooks = std::mem::take(&mut *DEATHS.lock().unwrap_or_else(PoisonError::into_inner));
    let _doing = crate::crash::doing("a hook for the end");
    for (id, hook, refcon) in hooks {
        // SAFETY: a hook the plug-in registered, with what it gave for it.
        unsafe {
            let hook: ae::AEGP_DeathHook = std::mem::transmute(hook);
            if let Some(hook) = hook {
                hook(general::refcon(id) as _, refcon as _);
            }
        }
    }
}

unsafe extern "C" fn command_hook(
    _: ae::AEGP_PluginID,
    _: ae::AEGP_HookPriority,
    _: ae::AEGP_Command,
    hook: ae::AEGP_CommandHook,
    _: ae::AEGP_CommandRefcon,
) -> ae::A_Err {
    if hook.is_none() {
        return bad();
    }
    not_yet("menu commands");
    ok()
}

unsafe extern "C" fn menu_hook(
    _: ae::AEGP_PluginID,
    hook: ae::AEGP_UpdateMenuHook,
    _: ae::AEGP_UpdateMenuRefcon,
) -> ae::A_Err {
    if hook.is_none() { bad() } else { ok() }
}

unsafe extern "C" fn death_hook(
    id: ae::AEGP_PluginID,
    hook: ae::AEGP_DeathHook,
    refcon: ae::AEGP_DeathRefcon,
) -> ae::A_Err {
    let Some(hook) = hook else {
        return bad();
    };
    DEATHS.lock().unwrap_or_else(PoisonError::into_inner).push((
        id,
        hook as usize,
        refcon as usize,
    ));
    ok()
}

/// What AE asks for its About box and its versions: BAE has neither.
unsafe extern "C" fn about_hook(
    _: ae::AEGP_PluginID,
    hook: *const c_void,
    _: *const c_void,
) -> ae::A_Err {
    if hook.is_null() { bad() } else { ok() }
}

/// A 3D renderer.
unsafe extern "C" fn artisan(
    _: ae::A_Version,
    _: ae::A_Version,
    _: ae::AEGP_PluginID,
    _: *mut c_void,
    _: *const c_char,
    _: *const c_char,
    entries: *mut ae::PR_ArtisanEntryPoints,
) -> ae::A_Err {
    if entries.is_null() {
        return bad();
    }
    not_yet("3D renderers");
    ok()
}

/// A kind of file it reads or writes, or (Stardust) a way to be asked at the start.
unsafe extern "C" fn file_kind(
    _: ae::AEGP_PluginID,
    _: ae::AEGP_IORefcon,
    info: *const ae::AEIO_ModuleInfo,
    functions: *const ae::AEIO_FunctionBlock4,
) -> ae::A_Err {
    if info.is_null() || functions.is_null() {
        return bad();
    }
    not_yet("kinds of files");
    ok()
}

unsafe extern "C" fn tracker(
    _: ae::A_Version,
    _: ae::A_Version,
    _: ae::AEGP_PluginID,
    _: *const c_void,
    _: *const c_char,
    _: *const c_char,
    entries: *const c_void,
) -> ae::A_Err {
    if entries.is_null() {
        return bad();
    }
    not_yet("trackers");
    ok()
}

unsafe extern "C" fn preset_text(english: *const c_char, own: *const c_char) -> ae::A_Err {
    if english.is_null() || own.is_null() {
        bad()
    } else {
        ok()
    }
}

/// Slots of AEGP_RegisterSuite5 (version 6).
pub(super) static REGISTER_SUITE5: LazyLock<[Stub; STUB_SLOTS]> = LazyLock::new(|| {
    type Command = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_HookPriority,
        ae::AEGP_Command,
        ae::AEGP_CommandHook,
        ae::AEGP_CommandRefcon,
    ) -> ae::A_Err;
    type Menu = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_UpdateMenuHook,
        ae::AEGP_UpdateMenuRefcon,
    ) -> ae::A_Err;
    type Death = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_DeathHook,
        ae::AEGP_DeathRefcon,
    ) -> ae::A_Err;
    type Idle = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_IdleHook,
        ae::AEGP_IdleRefcon,
    ) -> ae::A_Err;
    type About = unsafe extern "C" fn(ae::AEGP_PluginID, *const c_void, *const c_void) -> ae::A_Err;
    type Artisan = unsafe extern "C" fn(
        ae::A_Version,
        ae::A_Version,
        ae::AEGP_PluginID,
        *mut c_void,
        *const c_char,
        *const c_char,
        *mut ae::PR_ArtisanEntryPoints,
    ) -> ae::A_Err;
    type FileKind = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_IORefcon,
        *const ae::AEIO_ModuleInfo,
        *const ae::AEIO_FunctionBlock4,
    ) -> ae::A_Err;
    type Tracker = unsafe extern "C" fn(
        ae::A_Version,
        ae::A_Version,
        ae::AEGP_PluginID,
        *const c_void,
        *const c_char,
        *const c_char,
        *const c_void,
    ) -> ae::A_Err;
    type Text = unsafe extern "C" fn(*const c_char, *const c_char) -> ae::A_Err;
    table(
        stubs_of(ae::kAEGPRegisterSuite),
        &[
            (0, slot!(command_hook, Command)),
            (1, slot!(menu_hook, Menu)),
            (2, slot!(death_hook, Death)),
            (3, slot!(about_hook, About)),
            (4, slot!(about_hook, About)),
            (5, slot!(about_hook, About)),
            (6, slot!(artisan, Artisan)),
            (7, slot!(file_kind, FileKind)),
            (8, slot!(register_idle_hook, Idle)),
            (9, slot!(tracker, Tracker)),
            (10, slot!(artisan, Artisan)),
            (11, slot!(preset_text, Text)),
        ],
    )
});

/// The same as AE 26.2.1 gives it under two later versions: one of its functions is another,
/// which nobody has said anything of.
pub(super) static REGISTER_SUITE7: LazyLock<[Stub; STUB_SLOTS]> = LazyLock::new(|| {
    let mut all = *REGISTER_SUITE5;
    all[7] = super::STUB_TABLES[stubs_of(ae::kAEGPRegisterSuite)][7];
    all
});

/// AE 26.2.1's first is 5040.
static NEXT_COMMAND: AtomicI32 = AtomicI32::new(5040);

unsafe extern "C" fn unique_command(command: *mut ae::AEGP_Command) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { command.as_mut() } {
        Some(command) => {
            *command = NEXT_COMMAND.fetch_add(1, Ordering::Relaxed) as ae::AEGP_Command;
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn insert_command(
    _: ae::AEGP_Command,
    _: *const c_char,
    _: ae::AEGP_MenuID,
    _: ae::A_long,
) -> ae::A_Err {
    not_yet("menu commands");
    ok()
}

unsafe extern "C" fn command(_: ae::AEGP_Command) -> ae::A_Err {
    ok()
}

unsafe extern "C" fn name_command(_: ae::AEGP_Command, _: *const c_char) -> ae::A_Err {
    ok()
}

unsafe extern "C" fn mark_command(_: ae::AEGP_Command, _: ae::A_Boolean) -> ae::A_Err {
    ok()
}

/// AEGP_CommandSuite1, but AEGP_DoCommand.
pub(super) static COMMAND_SUITE1: LazyLock<[Stub; STUB_SLOTS]> = LazyLock::new(|| {
    type Unique = unsafe extern "C" fn(*mut ae::AEGP_Command) -> ae::A_Err;
    type Insert = unsafe extern "C" fn(
        ae::AEGP_Command,
        *const c_char,
        ae::AEGP_MenuID,
        ae::A_long,
    ) -> ae::A_Err;
    type One = unsafe extern "C" fn(ae::AEGP_Command) -> ae::A_Err;
    type Name = unsafe extern "C" fn(ae::AEGP_Command, *const c_char) -> ae::A_Err;
    type Mark = unsafe extern "C" fn(ae::AEGP_Command, ae::A_Boolean) -> ae::A_Err;
    table(
        stubs_of(ae::kAEGPCommandSuite),
        &[
            (0, slot!(unique_command, Unique)),
            (1, slot!(insert_command, Insert)),
            (2, slot!(command, One)),
            (3, slot!(name_command, Name)),
            (4, slot!(command, One)),
            (5, slot!(command, One)),
            (6, slot!(mark_command, Mark)),
        ],
    )
});

/// "AEGP Workspace Panel Suite" 1, as Adobe's guide for plug-ins documents it.
#[repr(C)]
pub(super) struct PanelSuite1 {
    register: unsafe extern "C" fn(
        ae::AEGP_PluginID,
        *const c_char,
        *const c_void,
        *mut c_void,
        ae::A_Boolean,
    ) -> ae::A_Err,
    unregister: unsafe extern "C" fn(*const c_char) -> ae::A_Err,
    set_title: unsafe extern "C" fn(*mut c_void, *const c_char) -> ae::A_Err,
    toggle: unsafe extern "C" fn(*const c_char) -> ae::A_Err,
    is_shown:
        unsafe extern "C" fn(*const c_char, *mut ae::A_Boolean, *mut ae::A_Boolean) -> ae::A_Err,
}

pub(super) static PANEL_SUITE1: PanelSuite1 = PanelSuite1 {
    register: register_panel,
    unregister: panel,
    set_title: title_panel,
    toggle: panel,
    is_shown: panel_shown,
};

unsafe extern "C" fn register_panel(
    _: ae::AEGP_PluginID,
    _: *const c_char,
    create: *const c_void,
    _: *mut c_void,
    _: ae::A_Boolean,
) -> ae::A_Err {
    if create.is_null() {
        return bad();
    }
    not_yet("panels");
    ok()
}

unsafe extern "C" fn panel(_: *const c_char) -> ae::A_Err {
    ok()
}

unsafe extern "C" fn title_panel(_: *mut c_void, _: *const c_char) -> ae::A_Err {
    ok()
}

/// A panel nobody opened.
unsafe extern "C" fn panel_shown(
    _: *const c_char,
    shown: *mut ae::A_Boolean,
    in_front: *mut ae::A_Boolean,
) -> ae::A_Err {
    for out in [shown, in_front] {
        if !out.is_null() {
            // SAFETY: the plug-in's out value.
            unsafe { *out = 0 };
        }
    }
    ok()
}

/// AEGP_GetPluginPaths: where AE keeps plug-ins, and where it is itself (asked of AE 26.2.1;
/// for the plug-in's own path it stops with an error).
pub(super) unsafe extern "C" fn plugin_paths(
    _: ae::AEGP_PluginID,
    which: ae::AEGP_GetPathTypes,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    let folders = bae_aex_host::scan::common_folders();
    let path = match which as u32 {
        x if x == ae::AEGP_GetPathTypes_USER_PLUGIN as u32 => {
            let of_the_user = folders.get(1).filter(|_| cfg!(target_os = "macos"));
            of_the_user.or(folders.first()).cloned()
        }
        x if x == ae::AEGP_GetPathTypes_ALLUSER_PLUGIN as u32 => folders.first().cloned(),
        x if x == ae::AEGP_GetPathTypes_APP as u32 => app_folder(),
        _ => None,
    };
    // SAFETY: the plug-in's out value.
    match (path, unsafe { fresh(out) }) {
        (Some(path), Some(out)) => {
            *out = utf16_handle(&path.to_string_lossy());
            ok()
        }
        _ => bad(),
    }
}

fn app_folder() -> Option<PathBuf> {
    let app = bae_aex_host::scan::newest_ae()?;
    Some(match cfg!(windows) {
        true => app.join("Support Files"),
        false => app,
    })
}

/// AEGP_GetPluginPlatformRef: the module of a general plug-in (null for an effect, as in
/// AE); on macOS its bundle.
pub(super) unsafe extern "C" fn platform_ref(
    id: ae::AEGP_PluginID,
    out: *mut *mut c_void,
) -> ae::A_Err {
    let library = general::library_of(id);
    #[cfg(windows)]
    let module = library.map(|path| crate::host::module_of(&path));
    #[cfg(target_os = "macos")]
    let module = library.and_then(|path| crate::bundle::folder_of(&path).map(crate::bundle::of));
    #[cfg(not(any(windows, target_os = "macos")))]
    let module = library.map(|_| std::ptr::null_mut::<c_void>());
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = module.unwrap_or(std::ptr::null_mut());
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetSuppressInteractiveUI: AE does not while somebody uses it.
pub(super) unsafe extern "C" fn no_windows(out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = 0;
            ok()
        }
        None => bad(),
    }
}

//! A general plug-in (AEGP) for tests (`tests/suites.rs`): it offers a suite of one function,
//! as makers do whose effects share something. No code of Adobe's.

// (The bindings' constants are signed on Windows.)
#![allow(clippy::unnecessary_cast)]

use std::ffi::{c_char, c_void};

use after_effects_sys as ae;

/// `n` doubled and one more.
unsafe extern "C" fn double(n: i32, out: *mut i32) -> i32 {
    // SAFETY: the caller's out value.
    unsafe { *out = 2 * n + 1 };
    0
}

#[repr(C)]
struct Doubles(unsafe extern "C" fn(i32, *mut i32) -> i32);
static DOUBLES: Doubles = Doubles(double);

/// The third function of "SP Suites Suite" 2.
type Add = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const c_char,
    i32,
    i32,
    *const c_void,
    *mut *mut c_void,
) -> ae::SPErr;

/// # Safety
/// Called by an AE host when it starts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GeneralMain(
    basic: *mut ae::SPBasicSuite,
    _major: ae::A_long,
    _minor: ae::A_long,
    id: ae::AEGP_PluginID,
    refcon: *mut ae::AEGP_GlobalRefcon,
) -> ae::A_Err {
    let none: *mut c_void = std::ptr::null_mut();
    // SAFETY: the host's suites, as they are documented.
    unsafe {
        *refcon = 0x55 as _;
        let acquire = (*basic).AcquireSuite.expect("a host has it");
        // What such plug-ins do first: a menu command, and a hook for it.
        let (mut commands, mut hooks) = (std::ptr::null(), std::ptr::null());
        let mut failed = acquire(c"AEGP Command Suite".as_ptr(), 1, &mut commands);
        failed |= acquire(c"AEGP Register Suite".as_ptr(), 6, &mut hooks);
        if failed != 0 {
            return 1;
        }
        let commands = &*commands.cast::<ae::AEGP_CommandSuite1>();
        let hooks = &*hooks.cast::<ae::AEGP_RegisterSuite5>();
        let mut command = 0;
        let mut err = commands.AEGP_GetUniqueCommand.expect("there")(&mut command);
        err |= commands.AEGP_InsertMenuCommand.expect("there")(
            command,
            c"Doubles".as_ptr(),
            ae::AEGP_Menu_WINDOW as _,
            -1,
        );
        err |=
            hooks.AEGP_RegisterCommandHook.expect("there")(id, 0, command, Some(hook), none.cast());
        // Some (Stardust) register a kind of file too, or a text for the About box, and offer
        // nothing when that is refused.
        let (info, functions): (ae::AEIO_ModuleInfo, ae::AEIO_FunctionBlock4) = std::mem::zeroed();
        err |= hooks.AEGP_RegisterIO.expect("there")(id, none.cast(), &info, &functions);
        err |= hooks.AEGP_RegisterAboutStringHook.expect("there")(id, Some(about), none.cast());
        if err != 0 {
            return err;
        }
        let mut suites = std::ptr::null();
        if acquire(c"SP Suites Suite".as_ptr(), 2, &mut suites) != 0 {
            return 2;
        }
        let add = *suites.cast::<Add>().add(2);
        let mut suite = none;
        let name = c"BAE Doubling Suite 1".as_ptr();
        add(
            none,
            none,
            name,
            1,
            1,
            (&raw const DOUBLES).cast(),
            &mut suite,
        ) as ae::A_Err
    }
}

unsafe extern "C" fn about(
    _: ae::AEGP_GlobalRefcon,
    _: ae::AEGP_AboutStringRefcon,
    _: *mut ae::A_char,
) -> ae::A_Err {
    0
}

unsafe extern "C" fn hook(
    _: ae::AEGP_GlobalRefcon,
    _: ae::AEGP_CommandRefcon,
    _: ae::AEGP_Command,
    _: ae::AEGP_HookPriority,
    _: ae::A_Boolean,
    _: *mut ae::A_Boolean,
) -> ae::A_Err {
    0
}

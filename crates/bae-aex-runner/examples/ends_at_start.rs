//! A general plug-in (AEGP) for tests (`tests/suites.rs`) that would offer a suite, but takes
//! its process down when it starts. No code of Adobe's.

use std::ffi::c_char;

use after_effects_sys as ae;

/// The name others know its suite by.
#[unsafe(no_mangle)]
pub static OFFERS: [c_char; 18] = {
    let name = b"BAE Falling Suite\0";
    let mut text = [0; 18];
    let mut i = 0;
    while i < name.len() {
        text[i] = name[i] as c_char;
        i += 1;
    }
    text
};

/// # Safety
/// Called by an AE host when it starts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GeneralMain(
    _basic: *mut ae::SPBasicSuite,
    _major: ae::A_long,
    _minor: ae::A_long,
    _id: ae::AEGP_PluginID,
    _refcon: *mut ae::AEGP_GlobalRefcon,
) -> ae::A_Err {
    std::process::exit(3)
}

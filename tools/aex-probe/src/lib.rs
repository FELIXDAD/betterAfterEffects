//! BAE's own AE effect that asks its host everything a plug-in can ask. The
//! same file runs in After Effects and in BAE's runner; what each answers goes to
//! a text file, one line an answer, and `compare.py` says where they differ.
//! Written from the public plug-in documentation and the bindings of
//! `after-effects-sys`; no code of Adobe's.
//!
//! A group of questions is one file in `groups/`. It is asked at every command
//! ([`Moment`]) and writes down what it finds with [`Moment::note`].

mod flags;
mod groups;
mod log;
mod moment;
mod params;

use std::ffi::c_void;

use after_effects_sys as ae;

pub use moment::Moment;

/// The effects of the file: how each says it renders.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// SmartFX, every depth, may render several frames at once.
    Smart,
    /// Without SmartFX: FRAME_SETUP, RENDER, FRAME_SETDOWN.
    Legacy,
}

fn enter(
    kind: Kind,
    cmd: ae::PF_Cmd,
    in_data: *mut ae::PF_InData,
    out_data: *mut ae::PF_OutData,
    params: ae::PF_ParamList,
    output: *mut ae::PF_LayerDef,
    extra: *mut c_void,
) -> ae::PF_Err {
    let answer = std::panic::catch_unwind(|| {
        // SAFETY: the host's structs, for the length of the call.
        let mut moment =
            unsafe { Moment::new(kind, cmd, in_data, out_data, params, output, extra) };
        groups::ask(&mut moment);
        moment.answer()
    });
    answer.unwrap_or(ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err)
}

macro_rules! entry {
    ($name:ident, $kind:expr) => {
        /// The entry point of the PiPL.
        ///
        /// # Safety
        ///
        /// Called by an AE host only.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            cmd: ae::PF_Cmd,
            in_data: *mut ae::PF_InData,
            out_data: *mut ae::PF_OutData,
            params: ae::PF_ParamList,
            output: *mut ae::PF_LayerDef,
            extra: *mut c_void,
        ) -> ae::PF_Err {
            enter($kind, cmd, in_data, out_data, params, output, extra)
        }
    };
}

entry!(EffectMain, Kind::Smart);
entry!(LegacyMain, Kind::Legacy);

/// The other way of saying which effects a file has: a function the host calls.
/// The effect is named like the file, so that several copies can be asked about.
///
/// # Safety
///
/// Called by a host only.
#[cfg(feature = "told")]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "C" fn PluginDataEntryFunction2(
    data: ae::PF_PluginDataPtr,
    tell: ae::PF_PluginDataCB2,
    _: *mut c_void,
    host: *const std::ffi::c_char,
    version: *const std::ffi::c_char,
) -> ae::A_Err {
    let file = log::this_file();
    let name = file
        .as_ref()
        .and_then(|f| f.file_stem())
        .unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    let text = |p: *const std::ffi::c_char| {
        if p.is_null() {
            return "null".to_owned();
        }
        // SAFETY: the host's text.
        unsafe { std::ffi::CStr::from_ptr(p) }
            .to_string_lossy()
            .into_owned()
    };
    log::note(
        "PluginDataEntryFunction2",
        &name,
        "",
        &format!("{} {}", text(host), text(version)),
    );
    let name = std::ffi::CString::new(name).unwrap_or_default();
    let Some(tell) = tell else { return 1 };
    // SAFETY: the host's function, NUL-terminated names.
    unsafe {
        tell(
            data,
            name.as_ptr().cast(),
            name.as_ptr().cast(),
            c"BAE".as_ptr().cast(),
            c"EffectMain".as_ptr().cast(),
            i32::from_be_bytes(*b"eFKT") as _,
            13,
            28,
            8,
            c"https://example.com".as_ptr().cast(),
        )
    }
}

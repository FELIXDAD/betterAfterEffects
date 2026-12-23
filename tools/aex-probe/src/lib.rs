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
        log::order(&moment.condition());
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

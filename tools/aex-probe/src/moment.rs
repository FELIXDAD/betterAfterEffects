//! One call of the host's: what it gave, and what the effect answers.

use std::ffi::{c_char, c_void};
use std::fmt::Display;

use after_effects_sys as ae;

use crate::{Kind, log};

/// A call of the host's, with its structs.
pub struct Moment<'a> {
    pub kind: Kind,
    /// `PF_Cmd_*`, and its name without the prefix.
    pub cmd: u32,
    pub name: &'static str,
    pub i: &'a mut ae::PF_InData,
    pub o: &'a mut ae::PF_OutData,
    pub params: ae::PF_ParamList,
    pub output: *mut ae::PF_LayerDef,
    /// The command's own struct.
    pub extra: *mut c_void,
    /// The number of the scene ("Case"), where the parameters can be asked for.
    pub case: Option<i32>,
    /// Bits a channel, of a SmartFX command.
    pub depth: Option<i16>,
    err: ae::PF_Err,
}

/// The commands' names.
const NAMES: &[(u32, &str)] = &[
    (ae::PF_Cmd_ABOUT as u32, "ABOUT"),
    (ae::PF_Cmd_GLOBAL_SETUP as u32, "GLOBAL_SETUP"),
    (ae::PF_Cmd_GLOBAL_SETDOWN as u32, "GLOBAL_SETDOWN"),
    (ae::PF_Cmd_PARAMS_SETUP as u32, "PARAMS_SETUP"),
    (ae::PF_Cmd_SEQUENCE_SETUP as u32, "SEQUENCE_SETUP"),
    (ae::PF_Cmd_SEQUENCE_RESETUP as u32, "SEQUENCE_RESETUP"),
    (ae::PF_Cmd_SEQUENCE_FLATTEN as u32, "SEQUENCE_FLATTEN"),
    (ae::PF_Cmd_SEQUENCE_SETDOWN as u32, "SEQUENCE_SETDOWN"),
    (ae::PF_Cmd_DO_DIALOG as u32, "DO_DIALOG"),
    (ae::PF_Cmd_FRAME_SETUP as u32, "FRAME_SETUP"),
    (ae::PF_Cmd_RENDER as u32, "RENDER"),
    (ae::PF_Cmd_FRAME_SETDOWN as u32, "FRAME_SETDOWN"),
    (ae::PF_Cmd_USER_CHANGED_PARAM as u32, "USER_CHANGED_PARAM"),
    (ae::PF_Cmd_UPDATE_PARAMS_UI as u32, "UPDATE_PARAMS_UI"),
    (ae::PF_Cmd_EVENT as u32, "EVENT"),
    (
        ae::PF_Cmd_GET_EXTERNAL_DEPENDENCIES as u32,
        "GET_EXTERNAL_DEPENDENCIES",
    ),
    (ae::PF_Cmd_COMPLETELY_GENERAL as u32, "COMPLETELY_GENERAL"),
    (ae::PF_Cmd_QUERY_DYNAMIC_FLAGS as u32, "QUERY_DYNAMIC_FLAGS"),
    (ae::PF_Cmd_AUDIO_RENDER as u32, "AUDIO_RENDER"),
    (ae::PF_Cmd_AUDIO_SETUP as u32, "AUDIO_SETUP"),
    (ae::PF_Cmd_AUDIO_SETDOWN as u32, "AUDIO_SETDOWN"),
    (ae::PF_Cmd_ARBITRARY_CALLBACK as u32, "ARBITRARY_CALLBACK"),
    (ae::PF_Cmd_SMART_PRE_RENDER as u32, "SMART_PRE_RENDER"),
    (ae::PF_Cmd_SMART_RENDER as u32, "SMART_RENDER"),
    (ae::PF_Cmd_SMART_RENDER_GPU as u32, "SMART_RENDER_GPU"),
    (ae::PF_Cmd_GPU_DEVICE_SETUP as u32, "GPU_DEVICE_SETUP"),
    (ae::PF_Cmd_GPU_DEVICE_SETDOWN as u32, "GPU_DEVICE_SETDOWN"),
    (
        ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as u32,
        "GET_FLATTENED_SEQUENCE_DATA",
    ),
    (
        ae::PF_Cmd_TRANSLATE_PARAMS_TO_PREFS as u32,
        "TRANSLATE_PARAMS_TO_PREFS",
    ),
];

impl<'a> Moment<'a> {
    /// # Safety
    ///
    /// The structs the host passes with command `cmd`.
    pub unsafe fn new(
        kind: Kind,
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> Self {
        let cmd = cmd as u32;
        let name = NAMES.iter().find(|n| n.0 == cmd).map_or("UNKNOWN", |n| n.1);
        // SAFETY: the caller's.
        let (i, o) = unsafe { (&mut *in_data, &mut *out_data) };
        let mut m = Moment {
            kind,
            cmd,
            name,
            i,
            o,
            params,
            output,
            extra,
            case: None,
            depth: None,
            err: 0,
        };
        // SAFETY: each command's own struct.
        unsafe {
            if m.is(ae::PF_Cmd_SMART_PRE_RENDER as u32) {
                m.depth = Some((*(*extra.cast::<ae::PF_PreRenderExtra>()).input).bitdepth);
            } else if m.is(ae::PF_Cmd_SMART_RENDER as u32) {
                m.depth = Some((*(*extra.cast::<ae::PF_SmartRenderExtra>()).input).bitdepth);
            }
        }
        if m.depth.is_some()
            || m.is(ae::PF_Cmd_RENDER as u32)
            || m.is(ae::PF_Cmd_FRAME_SETUP as u32)
        {
            // SAFETY: the parameter's definition is a slider's.
            m.case = m.param(crate::params::CASE, |p| unsafe { p.u.sd.value });
        }
        m
    }

    /// Whether this is command `cmd` (`PF_Cmd_*`).
    pub fn is(&self, cmd: u32) -> bool {
        self.cmd == cmd
    }

    /// Whether a frame's pixels are to be made now.
    pub fn renders(&self) -> bool {
        self.is(ae::PF_Cmd_SMART_RENDER as u32) || self.is(ae::PF_Cmd_RENDER as u32)
    }

    /// What this command answers the host.
    pub fn answer(&self) -> ae::PF_Err {
        self.err
    }

    pub fn fail(&mut self, err: ae::PF_Err) {
        self.err = err;
    }

    /// Under what conditions this is asked: the effect, the command, and of a
    /// frame its scene, time, depth and resolution.
    pub fn condition(&self) -> String {
        let kind = match self.kind {
            Kind::Smart => "smart",
            Kind::Legacy => "legacy",
        };
        let mut c = format!("{kind} {}", self.name);
        if let Some(case) = self.case {
            let (time, scale) = (self.i.current_time, self.i.time_scale.max(1));
            let down = self.i.downsample_x;
            c += &format!(
                " case {case} t {:.3} 1/{}",
                f64::from(time) / f64::from(scale),
                f64::from(down.den) / f64::from(down.num.max(1))
            );
        }
        if let Some(depth) = self.depth {
            c += &format!(" {depth} bit");
        }
        c
    }

    /// Writes down what `name` (as in `docs/spec/aex-interface.tsv`:
    /// `utils.colorCB.Luminance`) answered in `situation`: its error and a value.
    /// No addresses ([`null`]): they are never the same.
    pub fn note(&self, name: &str, situation: &str, err: impl Display, value: impl Display) {
        let condition = match situation {
            "" => self.condition(),
            s => format!("{s} | {}", self.condition()),
        };
        log::note(name, &condition, &err.to_string(), &value.to_string());
    }

    /// Parameter `index` at the frame's time.
    pub fn param<T>(&self, index: usize, read: impl FnOnce(&ae::PF_ParamDef) -> T) -> Option<T> {
        let (checkout, checkin) = (self.i.inter.checkout_param?, self.i.inter.checkin_param?);
        // SAFETY: all-zero is a definition for the host to fill in; it is given
        // back before it goes.
        unsafe {
            let mut def: ae::PF_ParamDef = std::mem::zeroed();
            let (time, step) = (self.i.current_time, self.i.time_step);
            let err = checkout(
                self.i.effect_ref,
                index as _,
                time,
                step,
                self.i.time_scale,
                &mut def,
            );
            if err != 0 {
                return None;
            }
            let read = read(&def);
            checkin(self.i.effect_ref, &mut def);
            Some(read)
        }
    }

    /// Suite `name` (with its NUL) at `version`, or the host's error. It is not
    /// given back: the host keeps its tables.
    pub fn suite<T>(&self, name: &[u8], version: i64) -> Result<&'static T, i32> {
        assert_eq!(name.last(), Some(&0));
        let mut suite = std::ptr::null();
        // SAFETY: the host's basic suite; a NUL-terminated name.
        unsafe {
            let acquire = (*self.i.pica_basicP).AcquireSuite.ok_or(-1)?;
            let err = acquire(name.as_ptr().cast::<c_char>(), version as i32, &mut suite);
            if err != 0 {
                Err(err)
            } else {
                suite.cast::<T>().as_ref().ok_or(0)
            }
        }
    }
}

/// `null` or `set`: what can be said of an address.
pub fn null<T>(p: *const T) -> &'static str {
    if p.is_null() { "null" } else { "set" }
}

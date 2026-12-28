//! BAE's own AE effect that asks its host for one thing after another and writes the
//! answers down, one line each. The same file runs in After Effects (`tools/aex-examiner`)
//! and in BAE's runner (`tests/examiner.rs`), which has to answer as After Effects did
//! (`tests/examiner/ae-*.tsv`). Written from the public plug-in documentation and the
//! bindings of `after-effects-sys`; no code of Adobe's.

// (The bindings' constants are signed on Windows.)
#![allow(clippy::unnecessary_cast)]

mod library;
mod log;
mod markers;
mod moments;
mod pixels;
mod project;
mod small;
mod versions;

use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering};

use after_effects_sys as ae;

/// The number the host gave the effect (AEGP_RegisterWithAEGP).
static ID: AtomicI32 = AtomicI32::new(0);
/// The host's suites, for the idle hook.
static BASIC: AtomicPtr<ae::SPBasicSuite> = AtomicPtr::new(std::ptr::null_mut());

const CASE: usize = 1;
const DO: usize = 2;

/// One call of the host's.
pub struct Ask {
    /// `GLOBAL_SETUP`, …, `idle`; of a frame with its scene and time.
    pub when: String,
    pub i: *mut ae::PF_InData,
    basic: *const ae::SPBasicSuite,
}

impl Ask {
    pub fn is(&self, when: &str) -> bool {
        self.when.starts_with(when)
    }

    /// Whether the project can be changed now: on the host's main thread, not in a frame.
    pub fn may_change(&self) -> bool {
        self.is("USER_CHANGED_PARAM") || self.is("idle")
    }

    pub fn id(&self) -> ae::AEGP_PluginID {
        ID.load(Ordering::Relaxed)
    }

    pub fn note(&self, name: &str, about: &str, err: i32, value: impl std::fmt::Display) {
        log::note(name, about, &self.when, err, &value.to_string());
        self.complaint(about);
    }

    /// Notes what the host has to complain about since the last time, and what was asked
    /// before that: After Effects tells the script of it that caused the command.
    fn complaint(&self, about: &str) {
        static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        let (mut said, mut number) = ([0u8; 512], 0);
        // SAFETY: the host's suite; out values are locals.
        unsafe {
            let suite: Option<&ae::AEGP_UtilitySuite6> =
                self.suite(ae::kAEGPUtilitySuite, ae::kAEGPUtilitySuiteVersion6 as u32);
            let Some(f) = suite.and_then(|u| u.AEGP_GetLastErrorMessage) else {
                return;
            };
            f(said.len() as _, said.as_mut_ptr().cast(), &mut number);
        }
        let said = CStr::from_bytes_until_nul(&said).map(|s| s.to_string_lossy().into_owned());
        let said = said.unwrap_or_default();
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if *last != said {
            log::complaint(&format!("{} | {about} | {number} {said}\n", self.when));
            *last = said;
        }
    }

    /// # Safety
    /// `T` is the suite's struct at that version.
    pub unsafe fn suite<T>(&self, name: &[u8], version: u32) -> Option<&'static T> {
        let mut suite = std::ptr::null();
        // SAFETY: the host's basic suite; a NUL-terminated name.
        unsafe {
            let err = (*self.basic).AcquireSuite?(name.as_ptr().cast(), version as i32, &mut suite);
            (err == 0).then(|| suite.cast::<T>().as_ref())?
        }
    }

    /// The text in a handle of the host's (UTF-16), which is freed. No handle: `none`.
    ///
    /// # Safety
    /// `handle` is null or a memory handle of the host's.
    pub unsafe fn text(&self, handle: ae::AEGP_MemHandle) -> String {
        if handle.is_null() {
            return "none".into();
        }
        // SAFETY: as the caller says.
        unsafe {
            let bytes = self.bytes(handle);
            let units = bytes.as_chunks::<2>().0.iter();
            let units = units.map(|b| u16::from_ne_bytes(*b));
            let units: Vec<u16> = units.take_while(|u| *u != 0).collect();
            format!("{:?}", String::from_utf16_lossy(&units))
        }
    }

    /// The bytes in a handle of the host's, which is freed.
    ///
    /// # Safety
    /// `handle` is a memory handle of the host's.
    pub unsafe fn bytes(&self, handle: ae::AEGP_MemHandle) -> Vec<u8> {
        // SAFETY: as the caller says.
        unsafe {
            let memory: &ae::AEGP_MemorySuite1 =
                self.suite(ae::kAEGPMemorySuite, 1).expect("a host has it");
            let (mut size, mut at) = (0, std::ptr::null_mut());
            memory.AEGP_GetMemHandleSize.expect("there")(handle, &mut size);
            memory.AEGP_LockMemHandle.expect("there")(handle, &mut at);
            let bytes = std::slice::from_raw_parts(at.cast::<u8>(), size as usize).to_vec();
            memory.AEGP_UnlockMemHandle.expect("there")(handle);
            memory.AEGP_FreeMemHandle.expect("there")(handle);
            bytes
        }
    }
}

/// Calls a suite's function; -1 where the table has none.
#[macro_export]
macro_rules! call {
    ($suite:expr, $f:ident($($a:expr),* $(,)?)) => {{
        $crate::log::at(stringify!($f));
        match $suite.$f {
            Some(f) => f($($a),*) as i32,
            None => -1,
        }
    }};
}

fn ask(a: &Ask) {
    // SAFETY: the host's structs and suites, as their bindings say.
    unsafe {
        small::ask(a);
        markers::ask(a);
        pixels::ask(a);
        project::ask(a);
        versions::ask(a);
        moments::ask(a);
        library::ask(a);
    }
    log::at("done");
}

unsafe extern "C" fn idle(
    _: ae::AEGP_GlobalRefcon,
    _: ae::AEGP_IdleRefcon,
    _: *mut ae::A_long,
) -> ae::A_Err {
    let a = Ask {
        when: "idle".into(),
        i: std::ptr::null_mut(),
        basic: BASIC.load(Ordering::Relaxed),
    };
    // Once for each comp it finds open.
    // SAFETY: the host's suites.
    if log::first(&format!("idle {}", unsafe { project::open_comp(&a) })) {
        ask(&a);
    }
    0
}

/// # Safety
/// Called by an AE host.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PluginDataEntryFunction2(
    to: ae::PF_PluginDataPtr,
    has_effect: ae::PF_PluginDataCB2,
    _suites: *mut ae::SPBasicSuite,
    _host: *const c_char,
    _version: *const c_char,
) -> ae::PF_Err {
    let has_effect = has_effect.expect("a host has it");
    let text = |t: &'static CStr| t.as_ptr().cast();
    // SAFETY: the host's callback, with texts that stay.
    let err = unsafe {
        has_effect(
            to,
            text(c"BAE Examiner"),
            text(c"BAE Examiner"),
            text(c"BAE"),
            text(c"EffectMain"),
            i32::from_be_bytes(*b"eFKT") as ae::A_long,
            13,
            28,
            0,
            text(c""),
        )
    };
    err as ae::PF_Err
}

/// SmartFX in every depth.
const FLAGS: [u32; 2] = [
    ae::PF_OutFlag_DEEP_COLOR_AWARE as u32 | ae::PF_OutFlag_SEND_UPDATE_PARAMS_UI as u32,
    ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as u32 | ae::PF_OutFlag2_FLOAT_COLOR_AWARE as u32,
];

unsafe fn slider(i: &ae::PF_InData, id: usize, name: &CStr, flags: i32) {
    // SAFETY: all-zero is a definition; the union's member is a slider's.
    unsafe {
        let mut def: ae::PF_ParamDef = std::mem::zeroed();
        def.uu.id = id as _;
        def.param_type = ae::PF_Param_SLIDER as _;
        def.flags = flags as _;
        for (to, from) in def.name_do_not_use_directly.iter_mut().zip(name.to_bytes()) {
            *to = *from as _;
        }
        let s = &mut def.u.sd;
        (s.valid_max, s.slider_max) = (1000, 100);
        i.inter.add_param.expect("a host has it")(i.effect_ref, -1, &mut def);
    }
}

/// Slider `index` now.
unsafe fn value(i: &ae::PF_InData, index: usize) -> i32 {
    // SAFETY: all-zero is a definition for the host to fill in; it is given back.
    unsafe {
        let mut def: ae::PF_ParamDef = std::mem::zeroed();
        let out = i.inter.checkout_param.expect("there");
        let (time, step, scale) = (i.current_time, i.time_step, i.time_scale);
        if out(i.effect_ref, index as _, time, step, scale, &mut def) != 0 {
            return -1;
        }
        let value = def.u.sd.value;
        i.inter.checkin_param.expect("there")(i.effect_ref, &mut def);
        value as i32
    }
}

/// # Safety
/// Called by an AE host, with the structs of command `cmd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn EffectMain(
    cmd: ae::PF_Cmd,
    in_data: *mut ae::PF_InData,
    out_data: *mut ae::PF_OutData,
    params: ae::PF_ParamList,
    _output: *mut ae::PF_LayerDef,
    extra: *mut c_void,
) -> ae::PF_Err {
    let answer = std::panic::catch_unwind(|| {
        // SAFETY: the host's structs, for the length of the call.
        unsafe { command(cmd as u32, &*in_data, &mut *out_data, params, extra) }
    });
    answer.unwrap_or(ae::PF_Err_INTERNAL_STRUCT_DAMAGED as i32) as ae::PF_Err
}

unsafe fn command(
    cmd: u32,
    i: &ae::PF_InData,
    o: &mut ae::PF_OutData,
    params: ae::PF_ParamList,
    extra: *mut c_void,
) -> i32 {
    let basic = i.pica_basicP;
    // SAFETY: as the caller says.
    unsafe {
        let when = match cmd {
            c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                o.my_version = 1 << 19;
                (o.out_flags, o.out_flags2) = (FLAGS[0] as _, FLAGS[1] as _);
                BASIC.store(basic, Ordering::Relaxed);
                "GLOBAL_SETUP".to_owned()
            }
            c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                slider(i, CASE, c"Case", 0);
                slider(i, DO, c"Do", ae::PF_ParamFlag_SUPERVISE as i32);
                o.num_params = 3;
                return 0;
            }
            c if c == ae::PF_Cmd_SEQUENCE_SETUP as u32 => "SEQUENCE_SETUP".to_owned(),
            c if c == ae::PF_Cmd_USER_CHANGED_PARAM as u32 => {
                format!("USER_CHANGED_PARAM {}", (*(*params.add(DO))).u.sd.value)
            }
            c if c == ae::PF_Cmd_UPDATE_PARAMS_UI as u32 => return 0,
            c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                let x = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                let request = &(*x.input).output_request;
                let mut result = std::mem::zeroed();
                let err = (*x.cb).checkout_layer.expect("there")(
                    i.effect_ref,
                    0,
                    0,
                    request,
                    i.current_time,
                    i.time_step,
                    i.time_scale,
                    &mut result,
                );
                (*x.output).result_rect = result.result_rect;
                (*x.output).max_result_rect = result.max_result_rect;
                if err != 0 {
                    return err as i32;
                }
                frame("SMART_PRE_RENDER", i)
            }
            c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                let x = &mut *extra.cast::<ae::PF_SmartRenderExtra>();
                let (mut input, mut output) = (std::ptr::null_mut(), std::ptr::null_mut());
                (*x.cb).checkout_layer_pixels.expect("there")(i.effect_ref, 0, &mut input);
                (*x.cb).checkout_output.expect("there")(i.effect_ref, &mut output);
                if let (Some(copy), false, false) =
                    ((*i.utils).copy, input.is_null(), output.is_null())
                {
                    copy(
                        i.effect_ref,
                        input,
                        output,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    );
                }
                frame("SMART_RENDER", i)
            }
            _ => return 0,
        };
        let a = Ask {
            when,
            i: std::ptr::from_ref(i).cast_mut(),
            basic,
        };
        if cmd == ae::PF_Cmd_GLOBAL_SETUP as u32 {
            register(&a);
        }
        // (BAE draws a frame again with what was asked for: the last answers count.)
        if log::first(&a.when) || log::is_bae() {
            ask(&a);
        }
    }
    0
}

unsafe fn frame(command: &str, i: &ae::PF_InData) -> String {
    // SAFETY: as the caller says.
    let case = unsafe { value(i, CASE) };
    let seconds = f64::from(i.current_time) / f64::from(i.time_scale.max(1));
    format!("{command} {case} {seconds:.3}")
}

unsafe fn register(a: &Ask) {
    // SAFETY: the host's suites; names that stay.
    unsafe {
        let utility: Option<&ae::AEGP_UtilitySuite6> =
            a.suite(ae::kAEGPUtilitySuite, ae::kAEGPUtilitySuiteVersion6 as u32);
        let Some(utility) = utility else { return };
        let mut id = 0;
        call!(
            utility,
            AEGP_RegisterWithAEGP(std::ptr::null_mut(), c"BAE Examiner".as_ptr(), &mut id)
        );
        ID.store(id as i32, Ordering::Relaxed);
        let hooks: Option<&ae::AEGP_RegisterSuite5> = a.suite(
            ae::kAEGPRegisterSuite,
            ae::kAEGPRegisterSuiteVersion5 as u32,
        );
        if let Some(hooks) = hooks {
            call!(
                hooks,
                AEGP_RegisterIdleHook(id, Some(idle), std::ptr::null_mut())
            );
        }
    }
}

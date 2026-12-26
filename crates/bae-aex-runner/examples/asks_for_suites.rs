//! An AE effect for tests (`tests/suites.rs`) that does not start without a suite another
//! plug-in offers (`offers_suite.rs`), whose answer its slider starts at; its second one is
//! how many effects there are. When it renders it asks for one more, of a plug-in that falls
//! over (`ends_at_start.rs`), and does without: it copies its input. No code of Adobe's.

// (The bindings' constants are signed on Windows.)
#![allow(clippy::unnecessary_cast)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::atomic::{AtomicI32, Ordering};

use after_effects_sys as ae;

/// What the suite said, and how many effects there are.
static SAID: [AtomicI32; 2] = [AtomicI32::new(0), AtomicI32::new(0)];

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
    // SAFETY: the host's callback, with texts that stay.
    let err = unsafe {
        has_effect(
            to,
            c"Asks for Suites".as_ptr().cast(),
            c"BAE Asks for Suites".as_ptr().cast(),
            c"BAE".as_ptr().cast(),
            c"EffectMain".as_ptr().cast(),
            i32::from_be_bytes(*b"eFKT") as ae::A_long,
            13,
            28,
            0,
            c"".as_ptr().cast(),
        )
    };
    err as ae::PF_Err
}

/// # Safety
/// `basic` is the host's.
unsafe fn suite(basic: *const ae::SPBasicSuite, name: &CStr, version: i32) -> *const c_void {
    let mut suite = std::ptr::null();
    // SAFETY: as the caller says.
    let err = unsafe { (*basic).AcquireSuite.expect("there")(name.as_ptr(), version, &mut suite) };
    if err == 0 { suite } else { std::ptr::null() }
}

/// # Safety
/// `basic` is the host's.
unsafe fn effects(basic: *const ae::SPBasicSuite) -> Option<i32> {
    // SAFETY: as the caller says.
    unsafe {
        let effects = suite(basic, c"AEGP Effect Suite", 5);
        let effects = effects.cast::<ae::AEGP_EffectSuite5>().as_ref()?;
        let mut there = 0;
        effects.AEGP_GetNumInstalledEffects?(&mut there);
        // It is among them, by its name.
        let (mut key, mut found) = (0, false);
        for _ in 0..there {
            let mut next = 0;
            effects.AEGP_GetNextInstalledEffect?(key, &mut next);
            let mut name = [0 as c_char; 64];
            effects.AEGP_GetEffectMatchName?(next, name.as_mut_ptr());
            found |= CStr::from_ptr(name.as_ptr()) == c"BAE Asks for Suites";
            key = next;
        }
        let mut last = -1;
        effects.AEGP_GetNextInstalledEffect?(key, &mut last);
        Some(if last == 0 && found { there } else { -there })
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
    output: *mut ae::PF_LayerDef,
    _extra: *mut c_void,
) -> ae::PF_Err {
    // SAFETY: as the caller says.
    unsafe {
        let (i, o) = (&*in_data, &mut *out_data);
        if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
            o.my_version = 1 << 19;
            // Names nobody knows, for a measurement.
            for name in std::env::var("BAE_ASKS_FOR").unwrap_or_default().split('|') {
                if let Some(name) = CString::new(name).ok().filter(|n| !n.is_empty()) {
                    suite(i.pica_basicP, &name, 1);
                }
            }
            let doubles = suite(i.pica_basicP, c"BAE Doubling Suite 1", 1);
            let Some(double) = doubles
                .cast::<unsafe extern "C" fn(i32, *mut i32) -> i32>()
                .as_ref()
            else {
                return ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err;
            };
            double(20, SAID[0].as_ptr());
            SAID[1].store(effects(i.pica_basicP).unwrap_or(0), Ordering::Relaxed);
        } else if cmd as u32 == ae::PF_Cmd_PARAMS_SETUP as u32 {
            let add = i.inter.add_param.expect("a host has it");
            for (id, said) in SAID.iter().enumerate() {
                let mut slider: ae::PF_ParamDef = std::mem::zeroed();
                slider.uu.id = id as i32 + 1;
                slider.param_type = ae::PF_Param_SLIDER as _;
                slider.name_do_not_use_directly[0] = b'S' as _;
                let values = &mut slider.u.sd;
                (values.valid_min, values.slider_min) = (-(1 << 20), -(1 << 20));
                (values.valid_max, values.slider_max) = (1 << 20, 1 << 20);
                values.dephault = said.load(Ordering::Relaxed);
                values.value = values.dephault;
                add(i.effect_ref, -1, &mut slider);
            }
            o.num_params = 3;
        } else if cmd as u32 == ae::PF_Cmd_RENDER as u32 {
            suite(i.pica_basicP, c"BAE Falling Suite", 1);
            let (from, to) = (&(**params).u.ld, &*output);
            for y in 0..from.height.min(to.height) as isize {
                let a = from.data.cast::<u8>().offset(y * from.rowbytes as isize);
                let b = to.data.cast::<u8>().offset(y * to.rowbytes as isize);
                std::ptr::copy_nonoverlapping(a, b, from.width.min(to.width) as usize * 4);
            }
        }
    }
    0
}

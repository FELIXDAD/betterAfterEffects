//! Two AE effects for tests (`tests/suites.rs`), as Stardust's: one looks for the others on
//! its layer and asks each what it is set to (AEGP_EffectCallGeneric), the other tells it.
//! The one that asks puts the answer into its first pixel's red, and which of the layer's
//! effects it is into its green. No code of Adobe's.

// (The bindings' constants are signed on Windows.)
#![allow(clippy::unnecessary_cast)]

use std::ffi::{CStr, c_char, c_void};

use after_effects_sys as ae;

const ASKS: &CStr = c"BAE Asks";
const TELLS: &CStr = c"BAE Tells";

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
    let mut err = 0;
    for (name, entry) in [(ASKS, c"AsksMain"), (TELLS, c"TellsMain")] {
        // SAFETY: the host's callback, with texts that stay.
        err |= unsafe {
            has_effect(
                to,
                name.as_ptr().cast(),
                name.as_ptr().cast(),
                c"BAE".as_ptr().cast(),
                entry.as_ptr().cast(),
                i32::from_be_bytes(*b"eFKT") as ae::A_long,
                13,
                28,
                0,
                c"".as_ptr().cast(),
            )
        };
    }
    err as ae::PF_Err
}

/// A suite of the host's.
///
/// # Safety
/// `T` is the suite `name` in `version`.
unsafe fn suite<'a, T>(i: &ae::PF_InData, name: &[u8], version: i32) -> &'a T {
    let mut suite = std::ptr::null();
    // SAFETY: the host's suites; the names end with a zero.
    unsafe {
        let acquire = (*i.pica_basicP).AcquireSuite.expect("there");
        assert_eq!(acquire(name.as_ptr().cast(), version, &mut suite), 0);
        &*suite.cast()
    }
}

/// Sets either effect up, with one slider.
///
/// # Safety
/// The structs of command `cmd`.
unsafe fn set_up(cmd: u32, i: &ae::PF_InData, o: &mut ae::PF_OutData) {
    if cmd == ae::PF_Cmd_GLOBAL_SETUP as u32 {
        o.my_version = 1 << 19;
    } else if cmd == ae::PF_Cmd_PARAMS_SETUP as u32 {
        // SAFETY: an all-zero definition is a valid one; the host's callback.
        unsafe {
            let mut slider: ae::PF_ParamDef = std::mem::zeroed();
            slider.uu.id = 1;
            slider.param_type = ae::PF_Param_SLIDER as _;
            slider.name_do_not_use_directly[0] = b'S' as _;
            let values = &mut slider.u.sd;
            (values.valid_max, values.slider_max) = (255, 255);
            i.inter.add_param.expect("there")(i.effect_ref, -1, &mut slider);
        }
        o.num_params = 2;
    }
}

/// # Safety
/// Called by an AE host, with the structs of command `cmd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TellsMain(
    cmd: ae::PF_Cmd,
    in_data: *mut ae::PF_InData,
    out_data: *mut ae::PF_OutData,
    _params: ae::PF_ParamList,
    _output: *mut ae::PF_LayerDef,
    extra: *mut c_void,
) -> ae::PF_Err {
    // SAFETY: as the caller says; `extra` is `AsksMain`'s number.
    unsafe {
        let i = &*in_data;
        set_up(cmd as u32, i, &mut *out_data);
        if cmd as u32 == ae::PF_Cmd_COMPLETELY_GENERAL as u32 {
            let mut slider: ae::PF_ParamDef = std::mem::zeroed();
            let checkout = i.inter.checkout_param.expect("there");
            let (now, step, scale) = (i.current_time, i.time_step, i.time_scale);
            let err = checkout(i.effect_ref, 1, now, step, scale, &mut slider);
            *extra.cast::<i32>() = slider.u.sd.value;
            return err;
        }
    }
    0
}

/// What the effects named [`TELLS`] on the layer say together, and which of the layer's
/// effects this one is.
///
/// # Safety
/// In a frame's command.
unsafe fn ask(i: &ae::PF_InData) -> Result<[i32; 2], ae::A_Err> {
    let ok = |err: ae::A_Err| if err == 0 { Ok(()) } else { Err(err) };
    // SAFETY: the host's suites and handles; every out value is a local.
    unsafe {
        let own: &ae::AEGP_PFInterfaceSuite1 = suite(i, ae::kAEGPPFInterfaceSuite, 1);
        let streams: &ae::AEGP_StreamSuite5 =
            suite(i, ae::kAEGPStreamSuite, ae::kAEGPStreamSuiteVersion5 as i32);
        let tree: &ae::AEGP_DynamicStreamSuite4 = suite(
            i,
            ae::kAEGPDynamicStreamSuite,
            ae::kAEGPDynamicStreamSuiteVersion4 as i32,
        );
        let effects: &ae::AEGP_EffectSuite5 =
            suite(i, ae::kAEGPEffectSuite, ae::kAEGPEffectSuiteVersion5 as i32);
        let none = std::ptr::null_mut::<c_void>();
        let (mut me, mut slider, mut group) = (none.cast(), none.cast(), none.cast());
        ok(own.AEGP_GetNewEffectForEffect.expect("there")(
            0,
            i.effect_ref,
            &mut me,
        ))?;
        ok(streams.AEGP_GetNewEffectStreamByIndex.expect("there")(
            0,
            me,
            1,
            &mut slider,
        ))?;
        ok(tree.AEGP_GetNewParentStreamRef.expect("there")(
            0, slider, &mut group,
        ))?;
        let mut place = -1;
        ok(tree.AEGP_GetStreamIndexInParent.expect("there")(
            group, &mut place,
        ))?;

        let (mut layer, mut count, mut sum) = (none.cast(), 0, 0);
        ok(own.AEGP_GetEffectLayer.expect("there")(
            i.effect_ref,
            &mut layer,
        ))?;
        ok(effects.AEGP_GetLayerNumEffects.expect("there")(
            layer, &mut count,
        ))?;
        for n in 0..count {
            let (mut other, mut key, mut name) = (none.cast(), 0, [0 as c_char; 64]);
            ok(effects.AEGP_GetLayerEffectByIndex.expect("there")(
                0, layer, n, &mut other,
            ))?;
            ok(effects.AEGP_GetInstalledKeyFromLayerEffect.expect("there")(
                other, &mut key,
            ))?;
            ok(effects.AEGP_GetEffectMatchName.expect("there")(
                key,
                name.as_mut_ptr(),
            ))?;
            if CStr::from_ptr(name.as_ptr()) == TELLS {
                let now = ae::A_Time {
                    value: i.current_time,
                    scale: i.time_scale,
                };
                let (mut said, general) = (-1i32, ae::PF_Cmd_COMPLETELY_GENERAL as ae::PF_Cmd);
                let extra = (&raw mut said).cast();
                ok(effects.AEGP_EffectCallGeneric.expect("there")(
                    0, other, &now, general, extra,
                ))?;
                sum += said;
            }
            effects.AEGP_DisposeEffect.expect("there")(other);
        }
        Ok([sum, place])
    }
}

/// # Safety
/// Called by an AE host, with the structs of command `cmd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AsksMain(
    cmd: ae::PF_Cmd,
    in_data: *mut ae::PF_InData,
    out_data: *mut ae::PF_OutData,
    _params: ae::PF_ParamList,
    output: *mut ae::PF_LayerDef,
    _extra: *mut c_void,
) -> ae::PF_Err {
    // SAFETY: as the caller says.
    unsafe {
        let i = &*in_data;
        set_up(cmd as u32, i, &mut *out_data);
        if cmd as u32 == ae::PF_Cmd_RENDER as u32 {
            match ask(i) {
                Ok([said, place]) => {
                    let pixel = &mut *(*output).data;
                    (pixel.red, pixel.green) = (said as u8, place as u8);
                }
                Err(err) => return err as ae::PF_Err,
            }
        }
    }
    0
}

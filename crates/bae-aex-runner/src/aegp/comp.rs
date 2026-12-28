//! The AEGP Comp suite, every version: what the comp is, from what BAE
//! sent (the effect's comp while it renders, the active comp in idle
//! time), and its settings changed through BAE's scripting in idle time.
//!
//! Comp handles are, while a frame renders, the handle of a layer of the
//! effect's comp (`layer_parent_comp`), all meaning that comp; in idle
//! time, comps' item handles (the active comp's, and the ones plug-ins
//! make or reach), read and changed through BAE's scripting. Layers,
//! comps and selections are made in idle time, as AE refuses changes to
//! the project while it renders.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::ffi::c_void;
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::{CompInfo, LayerDetail};

use super::collections::{layer_item, layers, new_collection};
use super::idle::{self, give, quoted};
use super::script::{idle_comp, item_handle, item_id};
use super::{STUB_SLOTS, Stub, bad, by_name, draws, frame_now, fresh, locked, ok};
use crate::host::{When, running, unsupported};

/// What `comp` is, or `None` for no comp handle this call knows.
///
/// # Safety
/// `comp` is null or a comp handle the runner gave out.
pub(super) unsafe fn info(comp: ae::AEGP_CompH) -> Option<CompInfo> {
    if comp.is_null() {
        return None;
    }
    // SAFETY: called while the plug-in runs a command or an idle hook.
    match unsafe { frame_now() } {
        Some(frame) => Some(match frame.nested(comp) {
            Some(nested) => nested.info.clone(),
            None => (frame.comp_info.clone()).unwrap_or_else(|| alone(&frame.when)),
        }),
        None => id_of(comp).and_then(idle::comp),
    }
}

/// The comp of an effect rendered on its own: its layer's.
pub(super) fn alone(when: &When) -> CompInfo {
    let [x0, y0, x1, y1] = when.layer.bounds;
    CompInfo {
        id: 0,
        name: String::new(),
        width: (x1 - x0).round() as u32,
        height: (y1 - y0).round() as u32,
        pixel_aspect: 1.0,
        frame_rate: [when.at.scale, when.comp_step() as u32],
        duration: when.layer.out_point,
        background: when.layer.comp_background,
        work_area: [0.0, when.layer.out_point],
        display_start: 0.0,
        shutter: [180.0, -90.0],
        motion_blur: false,
        motion_blur_samples: 16,
        motion_blur_adaptive_limit: 128,
        frame_blending: false,
        draft_3d: false,
        hide_shy_layers: false,
        preserve_resolution: false,
        preserve_frame_rate: false,
        downsample: (1.0 / when.scale).round() as u32,
        label: 15,
        comment: String::new(),
        ..CompInfo::default()
    }
}

/// Seconds as an `A_Time` in the comp's frame-rate units.
fn time(c: &CompInfo, seconds: f64) -> ae::A_Time {
    let scale = c.frame_rate[0].max(1);
    ae::A_Time {
        value: (seconds * f64::from(scale)).round() as ae::A_long,
        scale: scale as ae::A_u_long,
    }
}

fn seconds(t: &ae::A_Time) -> Option<f64> {
    (t.scale != 0).then(|| f64::from(t.value) / f64::from(t.scale))
}

/// Degrees as part of a frame, as AE (26.2.1) says the shutter's: 180/360.
fn ratio(degrees: f64) -> ae::A_Ratio {
    ae::A_Ratio {
        num: degrees.round() as ae::A_long,
        den: 360,
    }
}

/// Writes what `get` makes of comp `comp` to `out`.
///
/// # Safety
/// `comp` is null or a comp handle the runner gave out; `out` null or the
/// plug-in's out value.
unsafe fn answer<T>(
    comp: ae::AEGP_CompH,
    out: *mut T,
    get: impl FnOnce(&CompInfo) -> T,
) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    match (unsafe { info(comp) }, unsafe { fresh(out) }) {
        (Some(c), Some(out)) => {
            *out = get(&c);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetCompFromItem.
unsafe extern "C" fn comp_from_item(item: ae::AEGP_ItemH, comp: *mut ae::AEGP_CompH) -> ae::A_Err {
    // SAFETY: the plug-in's out value; called in a command or idle hook.
    let (Some(out), Some(id)) = (unsafe { fresh(comp) }, item_id(item)) else {
        return bad();
    };
    // SAFETY: as above.
    match unsafe { frame_now() } {
        Some(frame) if frame.comp_info.as_ref().is_some_and(|c| c.id == id) => {
            *out = (&raw mut frame.when).cast();
            ok()
        }
        Some(frame) => match frame.nested_item(id) {
            Some(nested) => {
                *out = std::ptr::from_ref(nested).cast_mut().cast();
                ok()
            }
            // The comps the layers show come with the layers' properties.
            None if frame.comp.iter().any(|s| s.tree.is_sent()) => bad(),
            None => {
                frame.want_layers(LayerDetail::Trees);
                crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err)
            }
        },
        None if idle::comp(id).is_some() => {
            *out = item.cast();
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetItemFromComp.
unsafe extern "C" fn item_from_comp(comp: ae::AEGP_CompH, item: *mut ae::AEGP_ItemH) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, item, |c| item_handle(c.id)) }
}

/// AEGP_GetCompDownsampleFactor: the render's resolution.
unsafe extern "C" fn downsample(
    comp: ae::AEGP_CompH,
    dsf: *mut ae::AEGP_DownsampleFactor,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, dsf, |c| ae::AEGP_DownsampleFactor {
            xS: c.downsample as ae::A_short,
            yS: c.downsample as ae::A_short,
        })
    }
}

/// AEGP_GetCompBGColor: opaque.
unsafe extern "C" fn bg_color(comp: ae::AEGP_CompH, color: *mut ae::AEGP_ColorVal) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, color, |c| {
            let [r, g, b] = c.background;
            ae::AEGP_ColorVal {
                alphaF: 1.0,
                redF: r,
                greenF: g,
                blueF: b,
            }
        })
    }
}

/// AEGP_GetCompFlags. (The flag called SHOW_ALL_SHY is on when shy layers are
/// hidden: AE 26.2.1.)
unsafe extern "C" fn flags(comp: ae::AEGP_CompH, flags: *mut ae::AEGP_CompFlags) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, flags, |c| {
            let bit = |on: bool, flag: u32| if on { flag as ae::AEGP_CompFlags } else { 0 };
            bit(c.hide_shy_layers, ae::AEGP_CompFlag_SHOW_ALL_SHY as u32)
                | bit(c.motion_blur, ae::AEGP_CompFlag_ENABLE_MOTION_BLUR as u32)
                | bit(
                    c.frame_blending,
                    ae::AEGP_CompFlag_ENABLE_TIME_FILTER as u32,
                )
                | bit(
                    c.preserve_resolution,
                    ae::AEGP_CompFlag_USE_LOCAL_DSF as u32,
                )
                // (Its name is of another time: AE has it on for Preserve frame rate.)
                | bit(
                    c.preserve_frame_rate,
                    ae::AEGP_CompFlag_GRID_TO_FRAMES as u32,
                )
                | bit(c.draft_3d, ae::AEGP_CompFlag_DRAFT_3D as u32)
        })
    }
}

/// What plug-ins set of comps' panels, which BAE does not show: the comp, whether its layers'
/// names are shown (or their sources'), and its Modes column.
static SHOWN: Mutex<Vec<(u32, [ae::A_Boolean; 2])>> = Mutex::new(Vec::new());

/// Which of `comp`'s [`SHOWN`]: as in AE's new comp until a plug-in sets it.
fn shown(comp: u32) -> [ae::A_Boolean; 2] {
    let all = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|s| s.0 == comp).map_or([0, 1], |s| s.1)
}

/// AEGP_SetShowLayerNameOrSourceName, AEGP_SetShowBlendModes.
unsafe extern "C" fn set_shown<const WHICH: usize>(
    comp: ae::AEGP_CompH,
    to: ae::A_Boolean,
) -> ae::A_Err {
    if draws() {
        return locked();
    }
    let Some(id) = id_of(comp) else {
        return bad();
    };
    crate::gaps::not_yet("columns of a comp's panel set");
    let mut now = shown(id);
    now[WHICH] = ae::A_Boolean::from(to != 0);
    let mut all = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|s| s.0 != id);
    all.push((id, now));
    ok()
}

/// AEGP_GetShowLayerNameOrSourceName.
unsafe extern "C" fn show_layer_names(
    comp: ae::AEGP_CompH,
    shown: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, shown, |c| self::shown(c.id)[0]) }
}

/// AEGP_GetShowBlendModes.
unsafe extern "C" fn show_blend_modes(
    comp: ae::AEGP_CompH,
    shown: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, shown, |c| self::shown(c.id)[1]) }
}

/// AEGP_GetCompFramerate.
unsafe extern "C" fn framerate(comp: ae::AEGP_CompH, fps: *mut ae::A_FpLong) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, fps, |c| {
            f64::from(c.frame_rate[0]) / f64::from(c.frame_rate[1].max(1))
        })
    }
}

/// AEGP_GetCompShutterAnglePhase.
unsafe extern "C" fn shutter(
    comp: ae::AEGP_CompH,
    angle: *mut ae::A_Ratio,
    phase: *mut ae::A_Ratio,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out values.
    unsafe {
        let Some(c) = info(comp) else {
            return bad();
        };
        match (angle.as_mut(), phase.as_mut()) {
            (Some(a), Some(p)) => {
                *a = ratio(c.shutter[0]);
                *p = ratio(c.shutter[1]);
                ok()
            }
            _ => bad(),
        }
    }
}

/// AEGP_GetCompShutterFrameRange: what the shutter of the frame at
/// `comp_time` spans.
unsafe extern "C" fn shutter_range(
    comp: ae::AEGP_CompH,
    comp_time: *const ae::A_Time,
    start: *mut ae::A_Time,
    duration: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle, time and out values.
    unsafe {
        let (Some(c), Some(t)) = (info(comp), comp_time.as_ref()) else {
            return bad();
        };
        let (Some(now), Some(s), Some(d)) = (seconds(t), start.as_mut(), duration.as_mut()) else {
            return bad();
        };
        let frame = f64::from(c.frame_rate[1]) / f64::from(c.frame_rate[0].max(1));
        // The whole frame without motion blur.
        let ([angle, phase], parts) = if c.motion_blur {
            (c.shutter, 360)
        } else {
            ([360.0, 0.0], 1)
        };
        let scale = c.frame_rate[0].max(1).saturating_mul(parts);
        let in_units = |v: f64| ae::A_Time {
            value: (v * f64::from(scale)).round() as ae::A_long,
            scale: scale as ae::A_u_long,
        };
        *s = in_units(now + phase / 360.0 * frame);
        *d = in_units(angle / 360.0 * frame);
        ok()
    }
}

/// AEGP_GetCompSuggestedMotionBlurSamples.
unsafe extern "C" fn blur_samples(comp: ae::AEGP_CompH, samples: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, samples, |c| c.motion_blur_samples as ae::A_long) }
}

/// AEGP_GetCompMotionBlurAdaptiveSampleLimit.
unsafe extern "C" fn blur_limit(comp: ae::AEGP_CompH, samples: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, samples, |c| {
            c.motion_blur_adaptive_limit as ae::A_long
        })
    }
}

/// AEGP_GetCompWorkAreaStart.
unsafe extern "C" fn work_area_start(comp: ae::AEGP_CompH, t: *mut ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, t, |c| time(c, c.work_area[0])) }
}

/// AEGP_GetCompWorkAreaDuration.
unsafe extern "C" fn work_area_duration(comp: ae::AEGP_CompH, t: *mut ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, t, |c| time(c, c.work_area[1])) }
}

/// AEGP_GetCompDisplayStartTime.
unsafe extern "C" fn display_start(comp: ae::AEGP_CompH, t: *mut ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, t, |c| match time(c, c.display_start) {
            // (None is no time of the comp's in AE.)
            ae::A_Time { value: 0, .. } => ae::A_Time { value: 0, scale: 1 },
            t => t,
        })
    }
}

/// AEGP_GetCompFrameDuration: one frame, exactly.
unsafe extern "C" fn frame_duration(comp: ae::AEGP_CompH, t: *mut ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, t, |c| ae::A_Time {
            value: c.frame_rate[1] as ae::A_long,
            scale: c.frame_rate[0] as ae::A_u_long,
        })
    }
}

/// AEGP_GetMostRecentlyUsedComp: the effect's comp while it renders, the
/// active comp in idle time.
unsafe extern "C" fn recent_comp(comp: *mut ae::AEGP_CompH) -> ae::A_Err {
    // SAFETY: the plug-in's out value; called in a command or idle hook.
    let Some(out) = (unsafe { fresh(comp) }) else {
        return bad();
    };
    // SAFETY: as above.
    *out = match unsafe { running() }.and_then(|c| c.frame.as_mut()) {
        Some(frame) => (&raw mut frame.when).cast(),
        None => idle_comp().map_or(std::ptr::null_mut(), |c| item_handle(c.id).cast()),
    };
    ok()
}

/// AEGP_GetCompDisplayDropFrame.
unsafe extern "C" fn drop_frame(comp: ae::AEGP_CompH, on: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, on, |c| c.display.drop_frame.into()) }
}

/// The item id of comp `comp`: one of idle time, or that of the frame that is open while
/// the user works with the plug-in.
pub(super) fn id_of(comp: ae::AEGP_CompH) -> Option<u32> {
    let of_frame = || {
        // SAFETY: called while the plug-in runs a command.
        let frame = unsafe { running() }?.frame.as_ref()?;
        match std::ptr::eq(comp.cast::<When>(), &raw const frame.when) {
            true => frame.comp_info.as_ref().map(|c| c.id),
            false => frame.nested(comp).map(|n| n.info.id),
        }
    };
    item_id(comp.cast()).or_else(of_frame)
}

/// Changes comp `comp` with the ExtendScript statements `set` (on `c`, the
/// comp): in idle time, through BAE's scripting; AE refuses changes to the
/// project while it renders.
///
/// # Safety
/// `comp` is null or a comp handle the runner gave out.
unsafe fn change(comp: ae::AEGP_CompH, set: &str) -> ae::A_Err {
    if draws() {
        return locked();
    }
    match id_of(comp).map(|id| idle::on_comp(id, &format!("{set};"))) {
        Some(Ok(_)) => ok(),
        Some(Err(e)) => e,
        None => bad(),
    }
}

/// AEGP_SetCompDownsampleFactor.
unsafe extern "C" fn set_downsample(
    comp: ae::AEGP_CompH,
    dsf: *const ae::AEGP_DownsampleFactor,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and value.
    unsafe {
        match dsf.as_ref() {
            Some(d) => change(comp, &format!("c.resolutionFactor = [{}, {}]", d.xS, d.yS)),
            None => bad(),
        }
    }
}

/// AEGP_SetCompBGColor.
unsafe extern "C" fn set_bg_color(
    comp: ae::AEGP_CompH,
    color: *const ae::AEGP_ColorVal,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and value.
    unsafe {
        match color.as_ref() {
            Some(c) => change(
                comp,
                &format!("c.bgColor = [{}, {}, {}]", c.redF, c.greenF, c.blueF),
            ),
            None => bad(),
        }
    }
}

/// AEGP_SetCompFrameRate.
unsafe extern "C" fn set_framerate(comp: ae::AEGP_CompH, fps: *const ae::A_FpLong) -> ae::A_Err {
    // SAFETY: the plug-in's handle and value.
    unsafe {
        match fps.as_ref() {
            Some(f) => change(comp, &format!("c.frameRate = {f}")),
            None => bad(),
        }
    }
}

/// AEGP_SetCompSuggestedMotionBlurSamples.
unsafe extern "C" fn set_blur_samples(comp: ae::AEGP_CompH, samples: ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's handle.
    unsafe { change(comp, &format!("c.motionBlurSamplesPerFrame = {samples}")) }
}

/// AEGP_SetCompMotionBlurAdaptiveSampleLimit.
unsafe extern "C" fn set_blur_limit(comp: ae::AEGP_CompH, samples: ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's handle.
    unsafe {
        change(
            comp,
            &format!("c.motionBlurAdaptiveSampleLimit = {samples}"),
        )
    }
}

/// AEGP_SetCompWorkAreaStartAndDuration.
unsafe extern "C" fn set_work_area(
    comp: ae::AEGP_CompH,
    start: *const ae::A_Time,
    duration: *const ae::A_Time,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and values.
    unsafe {
        let s = start.as_ref().and_then(seconds);
        let d = duration.as_ref().and_then(seconds);
        match (s, d) {
            (Some(s), Some(d)) => change(
                comp,
                &format!("c.workAreaStart = {s}; c.workAreaDuration = {d}"),
            ),
            _ => bad(),
        }
    }
}

/// Sets the comp's time property `what` to `t`.
///
/// # Safety
/// As the suite's functions.
unsafe fn set_time(comp: ae::AEGP_CompH, what: &str, t: *const ae::A_Time) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    unsafe {
        match t.as_ref().and_then(seconds) {
            Some(v) => change(comp, &format!("c.{what} = {v}")),
            None => bad(),
        }
    }
}

/// AEGP_SetCompDisplayStartTime.
unsafe extern "C" fn set_display_start(comp: ae::AEGP_CompH, t: *const ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's handle and value.
    unsafe { set_time(comp, "displayStartTime", t) }
}

/// AEGP_SetCompDuration.
unsafe extern "C" fn set_duration(comp: ae::AEGP_CompH, t: *const ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's handle and value.
    unsafe { set_time(comp, "duration", t) }
}

/// AEGP_SetCompPixelAspectRatio.
unsafe extern "C" fn set_pixel_aspect(comp: ae::AEGP_CompH, r: *const ae::A_Ratio) -> ae::A_Err {
    // SAFETY: the plug-in's handle and value.
    unsafe {
        match r.as_ref().filter(|r| r.den != 0) {
            Some(r) => change(
                comp,
                &format!("c.pixelAspect = {}", f64::from(r.num) / f64::from(r.den)),
            ),
            None => bad(),
        }
    }
}

/// AEGP_SetCompDimensions.
unsafe extern "C" fn set_dimensions(
    comp: ae::AEGP_CompH,
    width: ae::A_long,
    height: ae::A_long,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle.
    unsafe { change(comp, &format!("c.width = {width}; c.height = {height}")) }
}

/// AEGP_SetCompDisplayDropFrame.
unsafe extern "C" fn set_drop_frame(comp: ae::AEGP_CompH, on: ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's handle.
    unsafe { change(comp, &format!("c.dropFrame = {}", on != 0)) }
}

// ---------------------------------------------------------------- making

/// Makes a layer in comp `comp` with the ExtendScript expression `make`
/// (`c` the comp in it) and hands it to `out`.
///
/// # Safety
/// `comp` is null or a comp handle the runner gave out; `out` null or the
/// plug-in's out value.
unsafe fn create(comp: ae::AEGP_CompH, make: &str, out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    if draws() {
        return locked();
    }
    match id_of(comp) {
        // SAFETY: as the caller accepts.
        Some(id) => unsafe { give(idle::layer_handle(Some(id), make), out) },
        None => bad(),
    }
}

/// A layer's duration in a creator's call: the comp's without one.
///
/// # Safety
/// `d` is null or the plug-in's time.
unsafe fn duration(d: *const ae::A_Time) -> String {
    // SAFETY: as the caller accepts.
    unsafe { d.as_ref() }
        .and_then(seconds)
        .map_or_else(|| "c.duration".to_owned(), |s| s.to_string())
}

/// AEGP_CreateSolidInComp (`WIDE`: a UTF-16 name, AEGP_CompSuite7 on; the
/// system's code page before).
unsafe extern "C" fn create_solid<const WIDE: bool>(
    name: *const c_void,
    width: ae::A_long,
    height: ae::A_long,
    color: *const ae::AEGP_ColorVal,
    comp: ae::AEGP_CompH,
    length: *const ae::A_Time,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's name, colour, duration, handle and out value.
    unsafe {
        let (Some(name), Some(c)) = (idle::name(name, WIDE), color.as_ref()) else {
            return bad();
        };
        let make = format!(
            "c.layers.addSolid([{}, {}, {}], {}, {width}, {height}, c.pixelAspect, {})",
            c.redF,
            c.greenF,
            c.blueF,
            quoted(&name),
            duration(length)
        );
        create(comp, &make, out)
    }
}

/// AEGP_CreateCameraInComp: looking at `center`.
unsafe extern "C" fn create_camera<const WIDE: bool>(
    name: *const c_void,
    center: ae::A_FloatPoint,
    comp: ae::AEGP_CompH,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's name, handle and out value.
    unsafe {
        let Some(name) = idle::name(name, WIDE) else {
            return bad();
        };
        let make = format!(
            "c.layers.addCamera({}, [{}, {}])",
            quoted(&name),
            center.x,
            center.y
        );
        create(comp, &make, out)
    }
}

/// AEGP_CreateLightInComp: at `center`.
unsafe extern "C" fn create_light<const WIDE: bool>(
    name: *const c_void,
    center: ae::A_FloatPoint,
    comp: ae::AEGP_CompH,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's name, handle and out value.
    unsafe {
        let Some(name) = idle::name(name, WIDE) else {
            return bad();
        };
        let make = format!(
            "c.layers.addLight({}, [{}, {}])",
            quoted(&name),
            center.x,
            center.y
        );
        create(comp, &make, out)
    }
}

/// AEGP_CreateNullInComp.
unsafe extern "C" fn create_null<const WIDE: bool>(
    name: *const c_void,
    comp: ae::AEGP_CompH,
    length: *const ae::A_Time,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's name, duration, handle and out value.
    unsafe {
        let Some(name) = idle::name(name, WIDE) else {
            return bad();
        };
        let make = format!(
            "(function (l) {{ l.name = {}; return l; }})(c.layers.addNull({}))",
            quoted(&name),
            duration(length)
        );
        create(comp, &make, out)
    }
}

/// A new text layer made by `add`, selected or not (as the comp's
/// selection leaves it when `select` is not given: Comp suite 8 and
/// before).
fn text_layer(add: &str, select: Option<ae::A_Boolean>) -> String {
    match select {
        Some(on) => format!(
            "(function (l) {{ l.selected = {}; return l; }})(c.layers.{add})",
            on != 0
        ),
        None => format!("c.layers.{add}"),
    }
}

/// Point or paragraph text, horizontal or vertical.
fn text_kind(size: Option<ae::A_FloatPoint>, horizontal: bool) -> String {
    let kind = if horizontal { "" } else { "Vertical" };
    match size {
        Some(s) => format!("add{kind}BoxText([{}, {}])", s.x, s.y),
        None => format!("add{kind}Text()"),
    }
}

/// AEGP_CreateTextLayerInComp (AEGP_CompSuite12): horizontal or vertical.
unsafe extern "C" fn create_text(
    comp: ae::AEGP_CompH,
    select: ae::A_Boolean,
    horizontal: ae::A_Boolean,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    let make = text_layer(&text_kind(None, horizontal != 0), Some(select));
    // SAFETY: the plug-in's handle and out value.
    unsafe { create(comp, &make, out) }
}

/// AEGP_CreateTextLayerInComp (AEGP_CompSuite9 to 11): horizontal.
unsafe extern "C" fn create_text_9(
    comp: ae::AEGP_CompH,
    select: ae::A_Boolean,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { create(comp, &text_layer(&text_kind(None, true), Some(select)), out) }
}

/// AEGP_CreateTextLayerInComp (to AEGP_CompSuite8): horizontal.
unsafe extern "C" fn create_text_3(comp: ae::AEGP_CompH, out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { create(comp, &text_layer(&text_kind(None, true), None), out) }
}

/// AEGP_CreateBoxTextLayerInComp (AEGP_CompSuite12): paragraph text in a
/// `size` box.
unsafe extern "C" fn create_box_text(
    comp: ae::AEGP_CompH,
    select: ae::A_Boolean,
    size: ae::A_FloatPoint,
    horizontal: ae::A_Boolean,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    let make = text_layer(&text_kind(Some(size), horizontal != 0), Some(select));
    // SAFETY: the plug-in's handle and out value.
    unsafe { create(comp, &make, out) }
}

/// AEGP_CreateBoxTextLayerInComp (AEGP_CompSuite9 to 11): horizontal.
unsafe extern "C" fn create_box_text_9(
    comp: ae::AEGP_CompH,
    select: ae::A_Boolean,
    size: ae::A_FloatPoint,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    let make = text_layer(&text_kind(Some(size), true), Some(select));
    // SAFETY: the plug-in's handle and out value.
    unsafe { create(comp, &make, out) }
}

/// AEGP_CreateBoxTextLayerInComp (AEGP_CompSuite8): horizontal.
unsafe extern "C" fn create_box_text_8(
    comp: ae::AEGP_CompH,
    size: ae::A_FloatPoint,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { create(comp, &text_layer(&text_kind(Some(size), true), None), out) }
}

/// AEGP_CreateVectorLayerInComp: a shape layer.
unsafe extern "C" fn create_vector(comp: ae::AEGP_CompH, out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { create(comp, "c.layers.addShape()", out) }
}

/// AEGP_CreateComp: in the project's root (BAE gives no folder handles).
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn create_comp<const WIDE: bool>(
    folder: ae::AEGP_ItemH,
    name: *const c_void,
    width: ae::A_long,
    height: ae::A_long,
    aspect: *const ae::A_Ratio,
    length: *const ae::A_Time,
    rate: *const ae::A_Ratio,
    out: *mut ae::AEGP_CompH,
) -> ae::A_Err {
    if draws() {
        return locked();
    }
    // SAFETY: the plug-in's name, ratios, duration and out value.
    unsafe {
        let ratio = |r: *const ae::A_Ratio| {
            r.as_ref()
                .filter(|r| r.den != 0)
                .map(|r| f64::from(r.num) / f64::from(r.den))
        };
        let args = (
            folder.is_null(),
            idle::name(name, WIDE),
            ratio(aspect),
            length.as_ref().and_then(seconds),
            ratio(rate),
        );
        let (true, Some(name), Some(aspect), Some(length), Some(fps)) = args else {
            return bad();
        };
        let source = format!(
            "app.project.items.addComp({}, {width}, {height}, {aspect}, {length}, {fps}).id",
            quoted(&name)
        );
        let made = idle::comp_handle(idle::run(&source)).map(|i| i.cast());
        give(made, out)
    }
}

/// AEGP_DuplicateComp: the copy in the same folder, as in AE.
unsafe extern "C" fn duplicate_comp(comp: ae::AEGP_CompH, out: *mut ae::AEGP_CompH) -> ae::A_Err {
    let Some(id) = id_of(comp) else {
        // SAFETY: called in a command or idle hook.
        return match unsafe { running() } {
            Some(_) => locked(),
            None => bad(),
        };
    };
    let made = idle::comp_handle(idle::on_comp(id, "return c.duplicate().id;"));
    // SAFETY: the plug-in's out value.
    unsafe { give(made.map(|i| i.cast()), out) }
}

/// AEGP_GetNewCollectionFromCompSelection: the comp's selected layers.
unsafe extern "C" fn selection(
    _: ae::AEGP_PluginID,
    comp: ae::AEGP_CompH,
    out: *mut ae::AEGP_Collection2H,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    let Some(id) = id_of(comp) else {
        // SAFETY: called in a command or idle hook.
        return match unsafe { running() } {
            Some(call) => unsupported(call, "the selection while rendering"),
            None => bad(),
        };
    };
    let body = "var s = c.selectedLayers, ids = []; \
                for (var i = 0; i < s.length; i++) ids.push(s[i].id); return ids.join(',');";
    let text = match idle::on_comp(id, body) {
        Ok(text) => text,
        Err(e) => return e,
    };
    let ids: Result<Vec<u32>, _> = text
        .split(',')
        .filter(|t| !t.trim().is_empty())
        .map(|t| t.trim().parse())
        .collect();
    let Ok(ids) = ids else {
        return crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err);
    };
    let mut items = Vec::with_capacity(ids.len());
    for layer in ids {
        match idle::layer_handle(Some(id), &format!("app.project.layerByID({layer})")) {
            Ok(h) => items.push(layer_item(h)),
            Err(e) => return e,
        }
    }
    // SAFETY: the plug-in's out value.
    unsafe { give(Ok(new_collection(items)), out) }
}

/// AEGP_SetSelection: the collection's layers become the comp's selection.
unsafe extern "C" fn set_selection(
    comp: ae::AEGP_CompH,
    collection: ae::AEGP_Collection2H,
) -> ae::A_Err {
    // SAFETY: the plug-in's collection.
    let (Some(id), Some(chosen)) = (id_of(comp), unsafe { layers(collection) }) else {
        return bad();
    };
    let mut ids = Vec::with_capacity(chosen.len());
    for h in chosen {
        match idle::layer(h) {
            Some(l) if l.comp == id => ids.push(l.when.layer.id),
            _ => return bad(),
        }
    }
    let body = format!(
        "var ids = {ids:?}; for (var i = 1; i <= c.numLayers; i++) {{ var l = c.layer(i), on = false; \
         for (var k = 0; k < ids.length; k++) if (ids[k] === l.id) on = true; l.selected = on; }}"
    );
    match idle::on_comp(id, &body) {
        Ok(_) => ok(),
        Err(e) => e,
    }
}

/// AEGP_ReorderCompSelection: the selected layers, in their order, moved
/// together to start at index `index` (0 the top).
unsafe extern "C" fn reorder_selection(comp: ae::AEGP_CompH, index: ae::A_long) -> ae::A_Err {
    let Some(id) = id_of(comp) else {
        return bad();
    };
    let body = format!(
        "var sel = [], rest = []; for (var i = 1; i <= c.numLayers; i++) \
         {{ var l = c.layer(i); (l.selected ? sel : rest).push(l); }} \
         var at = Math.max(0, Math.min({index}, rest.length)); \
         var order = rest.slice(0, at).concat(sel, rest.slice(at)); \
         for (var k = 0; k < order.length; k++) {{ var here = c.layer(k + 1); \
         if (here.id !== order[k].id) order[k].moveBefore(here); }}"
    );
    match idle::on_comp(id, &body) {
        Ok(_) => ok(),
        Err(e) => e,
    }
}

/// The functions given at `version`, by name: the rest are reporting stubs.
fn implemented(version: i32) -> Vec<(&'static str, Stub)> {
    macro_rules! f {
        ($name:literal, $f:expr, $ty:ty) => {
            ($name, slot!($f, $ty))
        };
    }
    type H = ae::AEGP_CompH;
    type E = ae::A_Err;
    type L = ae::AEGP_LayerH;
    type P = ae::A_FloatPoint;
    type T = ae::A_Time;
    // Names became UTF-16 in AEGP_CompSuite7.
    let made: Vec<(&'static str, Stub)> = if version >= ae::kAEGPCompSuiteVersion7 as i32 {
        vec![
            f!(
                "AEGP_CreateSolidInComp",
                create_solid::<true>,
                unsafe extern "C" fn(
                    *const c_void,
                    ae::A_long,
                    ae::A_long,
                    *const ae::AEGP_ColorVal,
                    H,
                    *const T,
                    *mut L,
                ) -> E
            ),
            f!(
                "AEGP_CreateCameraInComp",
                create_camera::<true>,
                unsafe extern "C" fn(*const c_void, P, H, *mut L) -> E
            ),
            f!(
                "AEGP_CreateLightInComp",
                create_light::<true>,
                unsafe extern "C" fn(*const c_void, P, H, *mut L) -> E
            ),
            f!(
                "AEGP_CreateNullInComp",
                create_null::<true>,
                unsafe extern "C" fn(*const c_void, H, *const T, *mut L) -> E
            ),
            f!(
                "AEGP_CreateComp",
                create_comp::<true>,
                unsafe extern "C" fn(
                    ae::AEGP_ItemH,
                    *const c_void,
                    ae::A_long,
                    ae::A_long,
                    *const ae::A_Ratio,
                    *const T,
                    *const ae::A_Ratio,
                    *mut H,
                ) -> E
            ),
        ]
    } else {
        vec![
            f!(
                "AEGP_CreateSolidInComp",
                create_solid::<false>,
                unsafe extern "C" fn(
                    *const c_void,
                    ae::A_long,
                    ae::A_long,
                    *const ae::AEGP_ColorVal,
                    H,
                    *const T,
                    *mut L,
                ) -> E
            ),
            f!(
                "AEGP_CreateCameraInComp",
                create_camera::<false>,
                unsafe extern "C" fn(*const c_void, P, H, *mut L) -> E
            ),
            f!(
                "AEGP_CreateLightInComp",
                create_light::<false>,
                unsafe extern "C" fn(*const c_void, P, H, *mut L) -> E
            ),
            f!(
                "AEGP_CreateNullInComp",
                create_null::<false>,
                unsafe extern "C" fn(*const c_void, H, *const T, *mut L) -> E
            ),
            f!(
                "AEGP_CreateComp",
                create_comp::<false>,
                unsafe extern "C" fn(
                    ae::AEGP_ItemH,
                    *const c_void,
                    ae::A_long,
                    ae::A_long,
                    *const ae::A_Ratio,
                    *const T,
                    *const ae::A_Ratio,
                    *mut H,
                ) -> E
            ),
        ]
    };
    let at_least = |n: u32| version >= n as i32;
    // Text layers got a "select" flag in AEGP_CompSuite9 and a direction in 12.
    let text: Vec<(&'static str, Stub)> = if at_least(ae::kAEGPCompSuiteVersion12) {
        vec![
            f!(
                "AEGP_CreateTextLayerInComp",
                create_text,
                unsafe extern "C" fn(H, ae::A_Boolean, ae::A_Boolean, *mut L) -> E
            ),
            f!(
                "AEGP_CreateBoxTextLayerInComp",
                create_box_text,
                unsafe extern "C" fn(H, ae::A_Boolean, P, ae::A_Boolean, *mut L) -> E
            ),
        ]
    } else if at_least(ae::kAEGPCompSuiteVersion9) {
        vec![
            f!(
                "AEGP_CreateTextLayerInComp",
                create_text_9,
                unsafe extern "C" fn(H, ae::A_Boolean, *mut L) -> E
            ),
            f!(
                "AEGP_CreateBoxTextLayerInComp",
                create_box_text_9,
                unsafe extern "C" fn(H, ae::A_Boolean, P, *mut L) -> E
            ),
        ]
    } else {
        vec![
            f!(
                "AEGP_CreateTextLayerInComp",
                create_text_3,
                unsafe extern "C" fn(H, *mut L) -> E
            ),
            f!(
                "AEGP_CreateBoxTextLayerInComp",
                create_box_text_8,
                unsafe extern "C" fn(H, P, *mut L) -> E
            ),
        ]
    };
    // Selections are AEGP_Collection2H from AEGP_CompSuite4 on (BAE gives
    // no version 1 collections).
    let selections: Vec<(&'static str, Stub)> = if at_least(ae::kAEGPCompSuiteVersion4) {
        vec![
            f!(
                "AEGP_GetNewCollectionFromCompSelection",
                selection,
                unsafe extern "C" fn(ae::AEGP_PluginID, H, *mut ae::AEGP_Collection2H) -> E
            ),
            f!(
                "AEGP_SetSelection",
                set_selection,
                unsafe extern "C" fn(H, ae::AEGP_Collection2H) -> E
            ),
        ]
    } else {
        Vec::new()
    };
    let mut fns = vec![
        f!(
            "AEGP_CreateVectorLayerInComp",
            create_vector,
            unsafe extern "C" fn(H, *mut L) -> E
        ),
        f!(
            "AEGP_DuplicateComp",
            duplicate_comp,
            unsafe extern "C" fn(H, *mut H) -> E
        ),
        f!(
            "AEGP_ReorderCompSelection",
            reorder_selection,
            unsafe extern "C" fn(H, ae::A_long) -> E
        ),
        f!(
            "AEGP_GetCompFromItem",
            comp_from_item,
            unsafe extern "C" fn(ae::AEGP_ItemH, *mut H) -> E
        ),
        f!(
            "AEGP_GetItemFromComp",
            item_from_comp,
            unsafe extern "C" fn(H, *mut ae::AEGP_ItemH) -> E
        ),
        f!(
            "AEGP_GetCompDownsampleFactor",
            downsample,
            unsafe extern "C" fn(H, *mut ae::AEGP_DownsampleFactor) -> E
        ),
        f!(
            "AEGP_SetCompDownsampleFactor",
            set_downsample,
            unsafe extern "C" fn(H, *const ae::AEGP_DownsampleFactor) -> E
        ),
        f!(
            "AEGP_GetCompBGColor",
            bg_color,
            unsafe extern "C" fn(H, *mut ae::AEGP_ColorVal) -> E
        ),
        f!(
            "AEGP_SetCompBGColor",
            set_bg_color,
            unsafe extern "C" fn(H, *const ae::AEGP_ColorVal) -> E
        ),
        f!(
            "AEGP_GetCompFlags",
            flags,
            unsafe extern "C" fn(H, *mut ae::AEGP_CompFlags) -> E
        ),
        f!(
            "AEGP_GetShowLayerNameOrSourceName",
            show_layer_names,
            unsafe extern "C" fn(H, *mut ae::A_Boolean) -> E
        ),
        f!(
            "AEGP_GetShowBlendModes",
            show_blend_modes,
            unsafe extern "C" fn(H, *mut ae::A_Boolean) -> E
        ),
        f!(
            "AEGP_SetShowLayerNameOrSourceName",
            set_shown::<0>,
            unsafe extern "C" fn(H, ae::A_Boolean) -> E
        ),
        f!(
            "AEGP_SetShowBlendModes",
            set_shown::<1>,
            unsafe extern "C" fn(H, ae::A_Boolean) -> E
        ),
        f!(
            "AEGP_GetCompFramerate",
            framerate,
            unsafe extern "C" fn(H, *mut ae::A_FpLong) -> E
        ),
        f!(
            "AEGP_SetCompFrameRate",
            set_framerate,
            unsafe extern "C" fn(H, *const ae::A_FpLong) -> E
        ),
        f!(
            "AEGP_GetCompShutterAnglePhase",
            shutter,
            unsafe extern "C" fn(H, *mut ae::A_Ratio, *mut ae::A_Ratio) -> E
        ),
        f!(
            "AEGP_GetCompShutterFrameRange",
            shutter_range,
            unsafe extern "C" fn(H, *const ae::A_Time, *mut ae::A_Time, *mut ae::A_Time) -> E
        ),
        f!(
            "AEGP_GetCompSuggestedMotionBlurSamples",
            blur_samples,
            unsafe extern "C" fn(H, *mut ae::A_long) -> E
        ),
        f!(
            "AEGP_SetCompSuggestedMotionBlurSamples",
            set_blur_samples,
            unsafe extern "C" fn(H, ae::A_long) -> E
        ),
        f!(
            "AEGP_GetCompMotionBlurAdaptiveSampleLimit",
            blur_limit,
            unsafe extern "C" fn(H, *mut ae::A_long) -> E
        ),
        f!(
            "AEGP_SetCompMotionBlurAdaptiveSampleLimit",
            set_blur_limit,
            unsafe extern "C" fn(H, ae::A_long) -> E
        ),
        f!(
            "AEGP_GetCompWorkAreaStart",
            work_area_start,
            unsafe extern "C" fn(H, *mut ae::A_Time) -> E
        ),
        f!(
            "AEGP_GetCompWorkAreaDuration",
            work_area_duration,
            unsafe extern "C" fn(H, *mut ae::A_Time) -> E
        ),
        f!(
            "AEGP_SetCompWorkAreaStartAndDuration",
            set_work_area,
            unsafe extern "C" fn(H, *const ae::A_Time, *const ae::A_Time) -> E
        ),
        f!(
            "AEGP_GetCompDisplayStartTime",
            display_start,
            unsafe extern "C" fn(H, *mut ae::A_Time) -> E
        ),
        f!(
            "AEGP_SetCompDisplayStartTime",
            set_display_start,
            unsafe extern "C" fn(H, *const ae::A_Time) -> E
        ),
        f!(
            "AEGP_SetCompDuration",
            set_duration,
            unsafe extern "C" fn(H, *const ae::A_Time) -> E
        ),
        f!(
            "AEGP_SetCompPixelAspectRatio",
            set_pixel_aspect,
            unsafe extern "C" fn(H, *const ae::A_Ratio) -> E
        ),
        f!(
            "AEGP_SetCompDimensions",
            set_dimensions,
            unsafe extern "C" fn(H, ae::A_long, ae::A_long) -> E
        ),
        f!(
            "AEGP_GetCompFrameDuration",
            frame_duration,
            unsafe extern "C" fn(H, *mut ae::A_Time) -> E
        ),
        f!(
            "AEGP_GetMostRecentlyUsedComp",
            recent_comp,
            unsafe extern "C" fn(*mut H) -> E
        ),
        f!(
            "AEGP_GetNewCompMarkerStream",
            super::streams::comp_markers,
            unsafe extern "C" fn(ae::AEGP_PluginID, H, *mut ae::AEGP_StreamRefH) -> E
        ),
        f!(
            "AEGP_GetCompDisplayDropFrame",
            drop_frame,
            unsafe extern "C" fn(H, *mut ae::A_Boolean) -> E
        ),
        f!(
            "AEGP_SetCompDisplayDropFrame",
            set_drop_frame,
            unsafe extern "C" fn(H, ae::A_Boolean) -> E
        ),
    ];
    fns.extend(made);
    fns.extend(text);
    fns.extend(selections);
    // AEGP_CompSuite1 makes solids without a duration.
    if !at_least(ae::kAEGPCompSuiteVersion2) {
        fns.retain(|(name, _)| *name != "AEGP_CreateSolidInComp");
    }
    fns
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`: each slot by its function's name in that
/// version (from the SDK's struct; `None` for a version AE never had).
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    by_name(ae::kAEGPCompSuite, version, &implemented(version), &TABLES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Call, World};
    use bae_aex_host::ipc::{Depth, FrameTime, IDENTITY, LayerInfo, LayerKind};

    fn comp() -> CompInfo {
        CompInfo {
            id: 9,
            name: "Main".into(),
            width: 1920,
            height: 1080,
            pixel_aspect: 1.0,
            frame_rate: [30000, 1001],
            duration: 10.0,
            background: [0.25, 0.5, 0.75],
            work_area: [1.0, 4.0],
            display_start: 2.0,
            shutter: [180.0, -90.0],
            motion_blur: true,
            motion_blur_samples: 16,
            motion_blur_adaptive_limit: 128,
            frame_blending: false,
            draft_3d: true,
            hide_shy_layers: true,
            preserve_resolution: false,
            preserve_frame_rate: true,
            downsample: 2,
            label: 15,
            comment: String::new(),
            ..CompInfo::default()
        }
    }

    /// While a frame renders, every comp handle is the effect's comp.
    #[test]
    fn a_render_asks_its_comp() {
        let when = When {
            at: FrameTime {
                time: 3003,
                step: 1001,
                scale: 30000,
            },
            scale: 0.5,
            layer: LayerInfo {
                start: 0.0,
                in_point: 0.0,
                out_point: 10.0,
                stretch: 1.0,
                draft: false,
                pixel_aspect: 1.0,
                duration: 10.0,
                adjustment: false,
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 4.0, 4.0],
                comp_background: [0.0; 3],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        };
        let mut pixels = [0u8; 64];
        let mut input = World {
            width: 4,
            height: 4,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        Call::running_frame(when, &mut input, &mut [], &[], true, |call| {
            let frame = call.frame.as_mut().unwrap();
            frame.comp_info = Some(comp());
            let handle: ae::AEGP_CompH = (&raw mut frame.when).cast();
            // SAFETY: the handle is the running frame's; out values are locals.
            unsafe {
                let mut fps = 0.0;
                assert_eq!(framerate(handle, &mut fps), ok());
                assert!((fps - 29.97).abs() < 1e-3);
                let mut t: ae::A_Time = std::mem::zeroed();
                assert_eq!(work_area_start(handle, &mut t), ok());
                assert_eq!((t.value, t.scale), (30000, 30000));
                assert_eq!(display_start(handle, &mut t), ok());
                assert_eq!((t.value, t.scale), (60000, 30000));
                assert_eq!(frame_duration(handle, &mut t), ok());
                assert_eq!((t.value, t.scale), (1001, 30000));
                let mut f = 0;
                assert_eq!(flags(handle, &mut f), ok());
                // (Shy layers are hidden.)
                let want = ae::AEGP_CompFlag_ENABLE_MOTION_BLUR
                    | ae::AEGP_CompFlag_DRAFT_3D
                    | ae::AEGP_CompFlag_SHOW_ALL_SHY
                    | ae::AEGP_CompFlag_GRID_TO_FRAMES;
                assert_eq!(f, want as ae::AEGP_CompFlags);
                let mut dsf: ae::AEGP_DownsampleFactor = std::mem::zeroed();
                assert_eq!(downsample(handle, &mut dsf), ok());
                assert_eq!((dsf.xS, dsf.yS), (2, 2));
                let mut item = std::ptr::null_mut();
                assert_eq!(item_from_comp(handle, &mut item), ok());
                let mut back = std::ptr::null_mut();
                assert_eq!(comp_from_item(item, &mut back), ok());
                assert_eq!(back, handle);
                let (mut start, mut span) = (std::mem::zeroed(), std::mem::zeroed());
                let now = ae::A_Time {
                    value: 300,
                    scale: 100,
                };
                assert_eq!(shutter_range(handle, &now, &mut start, &mut span), ok());
                // 3 s − ¼ frame, for half a frame (1001/30000 s).
                let frame_s = 1001.0 / 30000.0;
                let s = |t: ae::A_Time| f64::from(t.value) / f64::from(t.scale);
                assert!((s(start) - (3.0 - frame_s / 4.0)).abs() < 1e-6);
                assert!((s(span) - frame_s / 2.0).abs() < 1e-6);
                let (mut angle, mut phase) = (std::mem::zeroed(), std::mem::zeroed());
                assert_eq!(shutter(handle, &mut angle, &mut phase), ok());
                let parts = |r: ae::A_Ratio| (r.num, r.den);
                assert_eq!((parts(angle), parts(phase)), ((180, 360), (-90, 360)));
                // Without motion blur: the whole frame.
                let running = running().and_then(|c| c.frame.as_mut()).unwrap();
                running.comp_info.as_mut().unwrap().motion_blur = false;
                assert_eq!(shutter_range(handle, &now, &mut start, &mut span), ok());
                assert!((s(start) - 3.0).abs() < 1e-6 && (s(span) - frame_s).abs() < 1e-4);
                // Changing the comp while rendering is refused.
                assert_eq!(set_blur_samples(handle, 8), locked());
            }
        });
    }

    /// Each version's table has each function where that version's struct
    /// has it: GetCompDisplayStartTime is slot 28 in CompSuite12,
    /// GetCompBGColor slot 3 in CompSuite1.
    #[test]
    fn tables_follow_each_version() {
        let slot = |version: i32, slot: usize| {
            let table = suite(version).unwrap().cast::<[Stub; STUB_SLOTS]>();
            // SAFETY: `suite` gives a table of STUB_SLOTS stubs.
            unsafe { (*table)[slot] as *const () }
        };
        assert_eq!(slot(26, 28), display_start as *const ());
        assert_eq!(slot(26, 4), bg_color as *const ());
        assert_eq!(slot(4, 3), bg_color as *const ());
        assert_ne!(slot(26, 27), display_start as *const ());
        // Text layers: three signatures over the versions.
        let text = |version: u32| {
            let name = "AEGP_CreateTextLayerInComp";
            crate::aegp::function(ae::kAEGPCompSuite, version as i32, name) as *const ()
        };
        assert_eq!(text(ae::kAEGPCompSuiteVersion12), create_text as *const ());
        assert_eq!(
            text(ae::kAEGPCompSuiteVersion11),
            create_text_9 as *const ()
        );
        assert_eq!(text(ae::kAEGPCompSuiteVersion8), create_text_3 as *const ());
    }
}

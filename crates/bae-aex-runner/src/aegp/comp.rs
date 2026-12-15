//! The AEGP Comp suite, every version: what the comp is, from what BAE
//! sent (the effect's comp while it renders, the active comp in idle
//! time), and its settings changed through BAE's scripting in idle time.
//!
//! Comp handles are, while a frame renders, the handle of a layer of the
//! effect's comp (`layer_parent_comp`), all meaning that comp; in idle
//! time, the active comp's item handle. Functions that make layers, comps
//! or selections are the suite's reporting stubs for now.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::CompInfo;

use super::script::{idle_comp, item_handle, item_id, run_script};
use super::{STUB_SLOTS, Stub, bad, ok, stubs_of};
use crate::host::{When, running};

/// What `comp` is, or `None` for no comp handle this call knows.
///
/// # Safety
/// `comp` is null or a comp handle the runner gave out.
unsafe fn info(comp: ae::AEGP_CompH) -> Option<CompInfo> {
    if comp.is_null() {
        return None;
    }
    // SAFETY: called while the plug-in runs a command or an idle hook.
    match unsafe { running() }.and_then(|c| c.frame.as_ref()) {
        Some(frame) => Some(
            frame
                .comp_info
                .clone()
                .unwrap_or_else(|| alone(&frame.when)),
        ),
        None => idle_comp().filter(|c| item_id(comp.cast()) == Some(c.id)),
    }
}

/// The comp of an effect rendered on its own: its layer's.
fn alone(when: &When) -> CompInfo {
    let [x0, y0, x1, y1] = when.layer.bounds;
    CompInfo {
        id: 0,
        name: String::new(),
        width: (x1 - x0).round() as u32,
        height: (y1 - y0).round() as u32,
        pixel_aspect: 1.0,
        frame_rate: [when.at.scale, when.at.step.max(1) as u32],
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
        downsample: (1.0 / when.scale).round() as u32,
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

/// A degree value as a ratio (thousandths when not whole).
fn ratio(v: f64) -> ae::A_Ratio {
    if v.fract() == 0.0 {
        ae::A_Ratio {
            num: v as ae::A_long,
            den: 1,
        }
    } else {
        ae::A_Ratio {
            num: (v * 1000.0).round() as ae::A_long,
            den: 1000,
        }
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
    match (unsafe { info(comp) }, unsafe { out.as_mut() }) {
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
    let (Some(out), Some(id)) = (unsafe { comp.as_mut() }, item_id(item)) else {
        return bad();
    };
    // SAFETY: as above.
    match unsafe { running() }.and_then(|c| c.frame.as_mut()) {
        Some(frame) if frame.comp_info.as_ref().is_some_and(|c| c.id == id) => {
            *out = (&raw mut frame.when).cast();
            ok()
        }
        Some(_) => bad(),
        None if idle_comp().is_some_and(|c| c.id == id) => {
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

/// AEGP_GetCompFlags.
unsafe extern "C" fn flags(comp: ae::AEGP_CompH, flags: *mut ae::AEGP_CompFlags) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(comp, flags, |c| {
            let bit = |on: bool, flag: u32| if on { flag as ae::AEGP_CompFlags } else { 0 };
            bit(!c.hide_shy_layers, ae::AEGP_CompFlag_SHOW_ALL_SHY as u32)
                | bit(c.motion_blur, ae::AEGP_CompFlag_ENABLE_MOTION_BLUR as u32)
                | bit(
                    c.frame_blending,
                    ae::AEGP_CompFlag_ENABLE_TIME_FILTER as u32,
                )
                | bit(
                    c.preserve_resolution,
                    ae::AEGP_CompFlag_USE_LOCAL_DSF as u32,
                )
                | bit(c.draft_3d, ae::AEGP_CompFlag_DRAFT_3D as u32)
        })
    }
}

/// AEGP_GetShowLayerNameOrSourceName: layer names, AE's default.
unsafe extern "C" fn show_layer_names(
    comp: ae::AEGP_CompH,
    shown: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, shown, |_| 1) }
}

/// AEGP_GetShowBlendModes: the Modes column hidden, AE's default.
unsafe extern "C" fn show_blend_modes(
    comp: ae::AEGP_CompH,
    shown: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, shown, |_| 0) }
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
        let in_units = |v: f64| ae::A_Time {
            value: (v * f64::from(t.scale)).round() as ae::A_long,
            scale: t.scale,
        };
        *s = in_units(now + c.shutter[1] / 360.0 * frame);
        *d = in_units(c.shutter[0] / 360.0 * frame);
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
    unsafe { answer(comp, t, |c| time(c, c.display_start)) }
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
    let Some(out) = (unsafe { comp.as_mut() }) else {
        return bad();
    };
    // SAFETY: as above.
    *out = match unsafe { running() }.and_then(|c| c.frame.as_mut()) {
        Some(frame) => (&raw mut frame.when).cast(),
        None => idle_comp().map_or(std::ptr::null_mut(), |c| item_handle(c.id).cast()),
    };
    ok()
}

/// AEGP_GetCompDisplayDropFrame: BAE shows non-drop timecode.
unsafe extern "C" fn drop_frame(comp: ae::AEGP_CompH, on: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(comp, on, |_| 0) }
}

/// Changes comp `comp` with the ExtendScript statements `set` (on `c`, the
/// comp): in idle time, where `comp` is the active comp, through BAE's
/// scripting; AE refuses changes to the project while it renders.
///
/// # Safety
/// `comp` is null or a comp handle the runner gave out.
unsafe fn change(comp: ae::AEGP_CompH, set: &str) -> ae::A_Err {
    // SAFETY: called in a command or idle hook.
    if unsafe { running() }.is_some() {
        return ae::A_Err_GENERIC as ae::A_Err;
    }
    // SAFETY: as the caller accepts.
    if unsafe { info(comp) }.is_none() {
        return bad();
    }
    let source = format!("(function () {{ var c = app.project.activeItem; {set}; }})()");
    match run_script(&source) {
        Some(Ok(_)) => ok(),
        Some(Err(e)) => {
            eprintln!("bae-aex-runner: changing the comp failed: {e}");
            ae::A_Err_GENERIC as ae::A_Err
        }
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

/// The functions given, by name: the rest are reporting stubs.
fn implemented() -> Vec<(&'static str, Stub)> {
    macro_rules! f {
        ($name:literal, $f:expr, $ty:ty) => {
            ($name, slot!($f, $ty))
        };
    }
    type H = ae::AEGP_CompH;
    type E = ae::A_Err;
    vec![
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
            "AEGP_GetCompDisplayDropFrame",
            drop_frame,
            unsafe extern "C" fn(H, *mut ae::A_Boolean) -> E
        ),
        f!(
            "AEGP_SetCompDisplayDropFrame",
            set_drop_frame,
            unsafe extern "C" fn(H, ae::A_Boolean) -> E
        ),
    ]
}

/// Tables made so far, by version (kept for the process).
static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`: each slot by its function's name in that
/// version (from the SDK's struct; `None` for a version AE never had).
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    let mut tables = TABLES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, t)) = tables.iter().find(|(v, _)| *v == version) {
        return Some((&raw const **t).cast());
    }
    let names = crate::suite_table::SUITES
        .iter()
        .find(|s| s.name == ae::kAEGPCompSuite && s.version == version)?;
    let given = implemented();
    let mut table = super::STUB_TABLES[stubs_of(ae::kAEGPCompSuite)];
    for (slot, &f) in names.fns.iter().enumerate() {
        let name = crate::suite_table::FUNS[usize::from(f)].name;
        if let Some((_, stub)) = given.iter().find(|(n, _)| *n == name) {
            table[slot] = *stub;
        }
    }
    let table: &'static [Stub; STUB_SLOTS] = Box::leak(Box::new(table));
    tables.push((version, table));
    Some((&raw const *table).cast())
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
            downsample: 2,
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
                adjustment: false,
                three_d: false,
                bounds: [0.0, 0.0, 4.0, 4.0],
                comp_background: [0.0; 3],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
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
                let want = ae::AEGP_CompFlag_ENABLE_MOTION_BLUR | ae::AEGP_CompFlag_DRAFT_3D;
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
                assert!((s(start) - (3.0 - frame_s / 4.0)).abs() < 0.01);
                assert!((s(span) - frame_s / 2.0).abs() < 0.01);
                // Changing the comp while rendering is refused.
                assert_eq!(set_blur_samples(handle, 8), ae::A_Err_GENERIC as ae::A_Err);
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
    }
}

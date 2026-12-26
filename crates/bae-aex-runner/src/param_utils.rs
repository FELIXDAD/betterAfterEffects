//! The PF Param Utils suite (versions 2 and 3, the SDK's
//! `PF_ParamUtilsSuite1` and `PF_ParamUtilsSuite3`): parameter UI updates,
//! states of a frame's inputs for plug-ins' own caches, and keyframes, from
//! what BAE sent with the frame.
//!
//! A state hashes, per parameter it covers, what it holds over all time: a
//! static value, its keyframes, or, where any edit may change it (an
//! expression, a layer), the document state. So states stay the same from
//! frame to frame (a simulation keeps its cache) and change with every
//! edit that may change an input. They change too after a frame the plug-in
//! had to draw without something it asked for: what it keeps of that one no
//! later frame takes.
//!
//! Also the PF ColorParamSuite: colour parameters at full precision.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::hash::{DefaultHasher, Hash, Hasher};

use after_effects_sys as ae;
use bae_aex_host::ipc::{ParamKey, ParamKeys};

use crate::host::{FrameCall, call, float_color, set_value};

fn ok() -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

fn bad() -> ae::PF_Err {
    crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err)
}

/// The frame the command of `effect_ref` renders.
///
/// # Safety
/// `effect_ref` is null or the running command's call.
unsafe fn frame<'a>(effect_ref: ae::PF_ProgPtr) -> Option<&'a mut FrameCall> {
    if effect_ref.is_null() {
        return None;
    }
    // SAFETY: as the caller accepts.
    unsafe { call(effect_ref) }.frame.as_mut()
}

/// Parameter `index` (0 the input layer) of `frame`, if it has one.
fn param(frame: &FrameCall, index: ae::PF_ParamIndex) -> Option<usize> {
    usize::try_from(index)
        .ok()
        .filter(|i| *i < frame.defs.len())
}

/// The keyframes of parameter `index`, when it is animated.
fn keys(frame: &FrameCall, index: usize) -> Option<&ParamKeys> {
    let param = u32::try_from(index.checked_sub(1)?).ok()?;
    frame.animation.params.iter().find(|k| k.param == param)
}

fn is_layer(frame: &FrameCall, index: usize) -> bool {
    frame.defs[index].param_type == ae::PF_Param_LAYER as ae::PF_ParamType
}

/// What parameter `index` holds over all time, into `h`.
fn hash_param(frame: &FrameCall, index: usize, h: &mut impl Hasher) {
    index.hash(h);
    let document = (frame.animation.document, frame.missed);
    if is_layer(frame, index) {
        document.hash(h);
        frame
            .layer_ids
            .iter()
            .find(|(i, _)| *i == index)
            .map(|(_, id)| *id)
            .hash(h);
        return;
    }
    match keys(frame, index) {
        Some(k) if k.expression.is_some() => document.hash(h),
        Some(k) => format!("{:?}", k.keys).hash(h),
        None => format!("{:?}", frame.values.get(index - 1)).hash(h),
    }
}

/// Seconds of an optional time (`None`: all time).
///
/// # Safety
/// `t` is null or a time.
unsafe fn seconds(t: *const ae::A_Time) -> Option<u64> {
    // SAFETY: as the caller accepts.
    unsafe { t.as_ref() }
        .filter(|t| t.scale != 0)
        .map(|t| (f64::from(t.value) / f64::from(t.scale)).to_bits())
}

/// The state of what `index` covers (a parameter, or one of the
/// `PF_ParamIndex_CHECK_ALL…` sets) over a span (`None`: all time).
fn state(
    frame: &FrameCall,
    index: ae::PF_ParamIndex,
    span: (Option<u64>, Option<u64>),
) -> Option<ae::PF_State> {
    let all = 0..frame.defs.len();
    let covered: Vec<usize> = match index {
        ae::PF_ParamIndex_CHECK_ALL => all.collect(),
        ae::PF_ParamIndex_CHECK_ALL_HONOR_EXCLUDE => all
            .filter(|&i| {
                frame.defs[i].flags & ae::PF_ParamFlag_EXCLUDE_FROM_HAVE_INPUTS_CHANGED as i32 == 0
            })
            .collect(),
        ae::PF_ParamIndex_CHECK_ALL_EXCEPT_LAYER_PARAMS => {
            all.filter(|&i| !is_layer(frame, i)).collect()
        }
        i => vec![param(frame, i)?],
    };
    let mut h = DefaultHasher::new();
    (frame.instance, index, span).hash(&mut h);
    for i in covered {
        hash_param(frame, i, &mut h);
    }
    let a = h.finish();
    let b = {
        let mut h = DefaultHasher::new();
        (a, "PF_State").hash(&mut h);
        h.finish()
    };
    let words = [a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32];
    Some(ae::PF_State {
        reservedAL: words.map(|w| w as ae::A_long),
    })
}

/// Copy strings while the caller's temporary definition is still live.
unsafe extern "C" fn update_param_ui(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    def: *const ae::PF_ParamDef,
) -> ae::PF_Err {
    if index < 1 || def.is_null() || effect_ref.is_null() {
        return bad();
    }
    // SAFETY: the plug-in supplies its call and a complete parameter definition.
    let (call, def) = unsafe { (call(effect_ref), *def) };
    crate::host::dialog::update(call, index as u32, &def);
    ok()
}

/// PF_GetCurrentState. An effect may ask as soon as it has its own data, before
/// there is a frame (AE 26.2.1 answers): a state that no frame has. A parameter
/// there is not is error 3.
unsafe extern "C" fn current_state(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    start: *const ae::A_Time,
    duration: *const ae::A_Time,
    out: *mut ae::PF_State,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and times; `out` its out value.
    let (frame, span, out) = unsafe {
        (
            frame(effect_ref),
            (seconds(start), seconds(duration)),
            out.as_mut(),
        )
    };
    let state = match frame {
        Some(f) => state(f, index, span),
        None if effect_ref.is_null() => None,
        None => Some(ae::PF_State {
            reservedAL: [1, 0, 0, 0],
        }),
    };
    match (state, out) {
        (Some(state), Some(out)) => {
            *out = state;
            ok()
        }
        (None, Some(_)) if !effect_ref.is_null() => {
            crate::gaps::refused(ae::A_Err_PARAMETER as ae::PF_Err)
        }
        _ => bad(),
    }
}

/// PF_AreStatesIdentical.
unsafe extern "C" fn states_identical(
    _: ae::PF_ProgPtr,
    a: *const ae::PF_State,
    b: *const ae::PF_State,
    same: *mut ae::A_Boolean,
) -> ae::PF_Err {
    // SAFETY: the plug-in's states and out value.
    match unsafe { (a.as_ref(), b.as_ref(), same.as_mut()) } {
        (Some(a), Some(b), Some(out)) => {
            *out = ae::A_Boolean::from(a.reservedAL == b.reservedAL);
            ok()
        }
        _ => bad(),
    }
}

/// Whether the inputs changed since `before` (the obsolete forms): its
/// state against all of them now.
///
/// # Safety
/// As the suite's functions.
unsafe fn changed_since(
    effect_ref: ae::PF_ProgPtr,
    before: *const ae::PF_State,
    changed: *mut ae::PF_Boolean,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call, state and out value.
    let (frame, before, out) = unsafe { (frame(effect_ref), before.as_ref(), changed.as_mut()) };
    let now = frame.and_then(|f| state(f, ae::PF_ParamIndex_CHECK_ALL, (None, None)));
    match (now, before, out) {
        (Some(now), Some(before), Some(out)) => {
            *out = ae::PF_Boolean::from(now.reservedAL != before.reservedAL);
            ok()
        }
        _ => bad(),
    }
}

/// PF_GetCurrentStateObsolete: all inputs over all time.
unsafe extern "C" fn current_state_obsolete(
    effect_ref: ae::PF_ProgPtr,
    out: *mut ae::PF_State,
) -> ae::PF_Err {
    // SAFETY: passed on as the plug-in gave them.
    unsafe {
        current_state(
            effect_ref,
            ae::PF_ParamIndex_CHECK_ALL,
            std::ptr::null(),
            std::ptr::null(),
            out,
        )
    }
}

/// PF_HasParamChangedObsolete.
unsafe extern "C" fn param_changed_obsolete(
    effect_ref: ae::PF_ProgPtr,
    before: *const ae::PF_State,
    _: ae::PF_ParamIndex,
    changed: *mut ae::PF_Boolean,
) -> ae::PF_Err {
    // SAFETY: passed on as the plug-in gave them.
    unsafe { changed_since(effect_ref, before, changed) }
}

/// PF_HaveInputsChangedOverTimeSpanObsolete.
unsafe extern "C" fn inputs_changed_obsolete(
    effect_ref: ae::PF_ProgPtr,
    before: *const ae::PF_State,
    _: *const ae::A_Time,
    _: *const ae::A_Time,
    changed: *mut ae::PF_Boolean,
) -> ae::PF_Err {
    // SAFETY: passed on as the plug-in gave them.
    unsafe { changed_since(effect_ref, before, changed) }
}

/// Whether `keys` give the same value at layer seconds `a` and `b`: both
/// before the first keyframe, both after the last, or both after the same
/// hold keyframe.
fn same_value(keys: &[ParamKey], a: f64, b: f64) -> bool {
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return true;
    };
    if (a <= first.time && b <= first.time) || (a >= last.time && b >= last.time) {
        return true;
    }
    let at = |t: f64| keys.partition_point(|k| k.time <= t);
    let (i, j) = (at(a), at(b));
    i == j && i > 0 && keys[i - 1].hold
}

/// PF_IsIdenticalCheckout: whether the parameter is the same at two times.
unsafe extern "C" fn identical_checkout(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    time1: ae::A_long,
    _: ae::A_long,
    scale1: ae::A_u_long,
    time2: ae::A_long,
    _: ae::A_long,
    scale2: ae::A_u_long,
    identical: *mut ae::PF_Boolean,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    let (Some(frame), Some(out)) = (unsafe { frame(effect_ref) }, unsafe { identical.as_mut() })
    else {
        return bad();
    };
    let Some(i) = param(frame, index).filter(|_| scale1 > 0 && scale2 > 0) else {
        return bad();
    };
    let (a, b) = (
        f64::from(time1) / f64::from(scale1),
        f64::from(time2) / f64::from(scale2),
    );
    let same = a == b
        || (!is_layer(frame, i)
            && match keys(frame, i) {
                None => true,
                Some(k) => k.expression.is_none() && same_value(&k.keys, a, b),
            });
    *out = ae::PF_Boolean::from(same);
    ok()
}

/// `seconds` in `scale` units.
fn units(seconds: f64, scale: ae::A_u_long) -> ae::A_long {
    (seconds * f64::from(scale)).round() as ae::A_long
}

/// The keyframes of parameter `index` of the running frame (none when it
/// is not animated), or `None` for no such parameter.
///
/// # Safety
/// As the suite's functions.
unsafe fn key_list<'a>(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
) -> Option<(&'a FrameCall, &'a [ParamKey])> {
    // SAFETY: as the caller accepts.
    let frame = unsafe { frame(effect_ref) }?;
    let i = param(frame, index)?;
    Some((frame, keys(frame, i).map_or(&[][..], |k| &k.keys)))
}

/// PF_FindKeyframeTime: the next keyframe from `time` in `dir`.
unsafe extern "C" fn find_keyframe_time(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    time: ae::A_long,
    scale: ae::A_u_long,
    dir: ae::PF_TimeDir,
    found: *mut ae::PF_Boolean,
    key_index: *mut ae::PF_KeyIndex,
    key_time: *mut ae::A_long,
    key_scale: *mut ae::A_u_long,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call.
    let Some((_, keys)) = (unsafe { key_list(effect_ref, index) }).filter(|_| scale > 0) else {
        return bad();
    };
    let at = |k: &ParamKey| units(k.time, scale);
    let is = |d| dir == d as ae::PF_TimeDir;
    let hit = if is(ae::PF_TimeDir_GREATER_THAN) {
        keys.iter().position(|k| at(k) > time)
    } else if is(ae::PF_TimeDir_GREATER_THAN_OR_EQUAL) {
        keys.iter().position(|k| at(k) >= time)
    } else if is(ae::PF_TimeDir_LESS_THAN) {
        keys.iter().rposition(|k| at(k) < time)
    } else if is(ae::PF_TimeDir_LESS_THAN_OR_EQUAL) {
        keys.iter().rposition(|k| at(k) <= time)
    } else {
        return bad();
    };
    // SAFETY: the plug-in's out values, each optional but the first.
    unsafe {
        let Some(found) = found.as_mut() else {
            return bad();
        };
        *found = ae::PF_Boolean::from(hit.is_some());
        if let Some(i) = hit {
            if let Some(out) = key_index.as_mut() {
                *out = i as ae::PF_KeyIndex;
            }
            if let Some(out) = key_time.as_mut() {
                *out = at(&keys[i]);
            }
            if let Some(out) = key_scale.as_mut() {
                *out = scale;
            }
        }
    }
    ok()
}

/// PF_GetKeyframeCount.
unsafe extern "C" fn keyframe_count(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    count: *mut ae::PF_KeyIndex,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    match unsafe { (key_list(effect_ref, index), count.as_mut()) } {
        (Some((_, keys)), Some(out)) => {
            *out = keys.len() as ae::PF_KeyIndex;
            ok()
        }
        _ => bad(),
    }
}

/// Keyframe `key` of parameter `index`, with the frame's time scale.
///
/// # Safety
/// As the suite's functions.
unsafe fn key_at<'a>(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    key: ae::PF_KeyIndex,
) -> Option<(&'a FrameCall, &'a ParamKey, ae::A_u_long)> {
    // SAFETY: as the caller accepts.
    let (frame, keys) = unsafe { key_list(effect_ref, index) }?;
    let k = keys.get(usize::try_from(key).ok()?)?;
    Some((frame, k, frame.when.at.scale))
}

/// Writes a keyframe's time (optional outputs).
///
/// # Safety
/// Both are null or the plug-in's out values.
unsafe fn put_time(
    k: &ParamKey,
    scale: ae::A_u_long,
    time: *mut ae::A_long,
    out_scale: *mut ae::A_u_long,
) {
    // SAFETY: as the caller accepts.
    unsafe {
        if let Some(out) = time.as_mut() {
            *out = units(k.time, scale);
        }
        if let Some(out) = out_scale.as_mut() {
            *out = scale;
        }
    }
}

/// PF_CheckoutKeyframe: the parameter with its value at keyframe `key`.
unsafe extern "C" fn checkout_keyframe(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    key: ae::PF_KeyIndex,
    time: *mut ae::A_long,
    scale: *mut ae::A_u_long,
    def: *mut ae::PF_ParamDef,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call.
    let Some((frame, k, frame_scale)) = (unsafe { key_at(effect_ref, index, key) }) else {
        return bad();
    };
    // SAFETY: the plug-in's optional out values.
    unsafe {
        put_time(k, frame_scale, time, scale);
        if let Some(out) = def.as_mut() {
            *out = frame.defs[index as usize];
            set_value(out, &k.value);
        }
    }
    ok()
}

/// PF_CheckinKeyframe: a checked-out keyframe holds nothing to free.
unsafe extern "C" fn checkin_keyframe(_: ae::PF_ProgPtr, def: *mut ae::PF_ParamDef) -> ae::PF_Err {
    if def.is_null() { bad() } else { ok() }
}

/// PF_KeyIndexToTime.
unsafe extern "C" fn key_index_to_time(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    key: ae::PF_KeyIndex,
    time: *mut ae::A_long,
    scale: *mut ae::A_u_long,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call.
    let Some((_, k, frame_scale)) = (unsafe { key_at(effect_ref, index, key) }) else {
        return bad();
    };
    if time.is_null() || scale.is_null() {
        return bad();
    }
    // SAFETY: the plug-in's out values.
    unsafe { put_time(k, frame_scale, time, scale) };
    ok()
}

/// Version 2 (`PF_ParamUtilsSuite1`, with the obsolete state functions).
pub(crate) static PARAM_UTILS_SUITE1: ae::PF_ParamUtilsSuite1 = ae::PF_ParamUtilsSuite1 {
    PF_UpdateParamUI: Some(update_param_ui),
    PF_GetCurrentStateObsolete: Some(current_state_obsolete),
    PF_HasParamChangedObsolete: Some(param_changed_obsolete),
    PF_HaveInputsChangedOverTimeSpanObsolete: Some(inputs_changed_obsolete),
    PF_IsIdenticalCheckout: Some(identical_checkout),
    PF_FindKeyframeTime: Some(find_keyframe_time),
    PF_GetKeyframeCount: Some(keyframe_count),
    PF_CheckoutKeyframe: Some(checkout_keyframe),
    PF_CheckinKeyframe: Some(checkin_keyframe),
    PF_KeyIndexToTime: Some(key_index_to_time),
};

/// Version 3.
pub(crate) static PARAM_UTILS_SUITE3: ae::PF_ParamUtilsSuite3 = ae::PF_ParamUtilsSuite3 {
    PF_UpdateParamUI: Some(update_param_ui),
    PF_GetCurrentState: Some(current_state),
    PF_AreStatesIdentical: Some(states_identical),
    PF_IsIdenticalCheckout: Some(identical_checkout),
    PF_FindKeyframeTime: Some(find_keyframe_time),
    PF_GetKeyframeCount: Some(keyframe_count),
    PF_CheckoutKeyframe: Some(checkout_keyframe),
    PF_CheckinKeyframe: Some(checkin_keyframe),
    PF_KeyIndexToTime: Some(key_index_to_time),
};

/// PF_GetFloatingPointColorFromColorDef: a colour parameter's value at
/// full precision (BAE's colour, above white too). Of another kind of parameter
/// AE says A_Err_PARAMETER and writes nothing.
unsafe extern "C" fn floating_point_color(
    _: ae::PF_ProgPtr,
    def: *const ae::PF_ParamDef,
    out: *mut ae::PF_PixelFloat,
) -> ae::PF_Err {
    // SAFETY: the plug-in's definition and out value.
    match unsafe { (def.as_ref(), out.as_mut()) } {
        (Some(def), Some(out)) if def.param_type == ae::PF_Param_COLOR => {
            *out = float_color(def);
            ae::PF_Err_NONE as ae::PF_Err
        }
        (Some(_), Some(_)) => crate::gaps::refused(ae::A_Err_PARAMETER as ae::PF_Err),
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// PF ColorParamSuite version 1.
pub(crate) static COLOR_PARAM_SUITE1: ae::PF_ColorParamSuite1 = ae::PF_ColorParamSuite1 {
    PF_GetFloatingPointColorFromColorDef: Some(floating_point_color),
};

/// PF_GetFloatingPointValueFromPointDef: the point a point parameter's
/// definition holds, in the same coordinates as its fixed-point value.
unsafe extern "C" fn floating_point_point(
    _: ae::PF_ProgPtr,
    def: *const ae::PF_ParamDef,
    out: *mut ae::A_FloatPoint,
) -> ae::PF_Err {
    // SAFETY: the plug-in's definition and out value.
    match unsafe { (def.as_ref(), out.as_mut()) } {
        (Some(def), Some(out)) if def.param_type == ae::PF_Param_POINT => {
            // SAFETY: a point parameter's definition holds a PF_PointDef.
            let point = unsafe { def.u.td };
            out.x = f64::from(point.x_value) / 65536.0;
            out.y = f64::from(point.y_value) / 65536.0;
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// PF PointParamSuite version 1.
pub(crate) static POINT_PARAM_SUITE1: ae::PF_PointParamSuite1 = ae::PF_PointParamSuite1 {
    PF_GetFloatingPointValueFromPointDef: Some(floating_point_point),
};

/// PF_GetFloatingPointValueFromAngleDef: an angle parameter's degrees.
unsafe extern "C" fn floating_point_angle(
    _: ae::PF_ProgPtr,
    def: *const ae::PF_ParamDef,
    out: *mut ae::A_FpLong,
) -> ae::PF_Err {
    // SAFETY: the plug-in's definition and out value.
    match unsafe { (def.as_ref(), out.as_mut()) } {
        (Some(def), Some(out)) if def.param_type == ae::PF_Param_ANGLE => {
            // SAFETY: an angle parameter's definition holds a PF_AngleDef.
            *out = f64::from(unsafe { def.u.ad.value }) / 65536.0;
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// PF AngleParamSuite version 1.
pub(crate) static ANGLE_PARAM_SUITE1: ae::PF_AngleParamSuite1 = ae::PF_AngleParamSuite1 {
    PF_GetFloatingPointValueFromAngleDef: Some(floating_point_angle),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Call, When, World};
    use bae_aex_host::ipc::{Animation, Depth, FrameTime, IDENTITY, LayerInfo, LayerKind};
    use bae_aex_host::params::ParamValue;

    fn def(param_type: ae::PF_ParamType) -> ae::PF_ParamDef {
        // SAFETY: all-zero is a valid PF_ParamDef.
        let mut d: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
        d.param_type = param_type;
        d
    }

    /// Point and angle parameters' values as floating point; other
    /// parameters are refused.
    #[test]
    fn points_and_angles_are_given_as_floating_point() {
        let mut point = def(ae::PF_Param_POINT);
        point.u.td.x_value = 12 * 65536 + 32768;
        point.u.td.y_value = -3 * 65536;
        let mut angle = def(ae::PF_Param_ANGLE);
        angle.u.ad.value = 45 * 65536 + 16384;
        let get_point = POINT_PARAM_SUITE1
            .PF_GetFloatingPointValueFromPointDef
            .unwrap();
        let get_angle = ANGLE_PARAM_SUITE1
            .PF_GetFloatingPointValueFromAngleDef
            .unwrap();
        let mut p = ae::A_FloatPoint { x: 0.0, y: 0.0 };
        let mut a = 0.0;
        let none = std::ptr::null_mut();
        // SAFETY: valid definitions and out values.
        unsafe {
            assert_eq!(get_point(none, &point, &mut p), 0);
            assert_eq!(get_angle(none, &angle, &mut a), 0);
            assert_eq!(
                get_point(none, &angle, &mut p),
                ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err
            );
        }
        assert_eq!((p.x, p.y), (12.5, -3.0));
        assert_eq!(a, 45.25);
    }

    /// A frame of an effect with the input layer, a float slider (keyed at
    /// 0 s to 1, holding, and at 1 s to 2), a layer parameter and a popup;
    /// at frame 15 of 30 fps; `f` runs with the effect's call.
    fn with_frame<T>(
        instance: u64,
        document: u64,
        popup: u32,
        f: impl FnOnce(ae::PF_ProgPtr) -> T,
    ) -> T {
        let when = When {
            at: FrameTime {
                time: 15,
                step: 1,
                scale: 30,
            },
            scale: 1.0,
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
            frame.instance = instance;
            frame.defs = vec![
                def(ae::PF_Param_LAYER),
                def(ae::PF_Param_FLOAT_SLIDER),
                def(ae::PF_Param_LAYER),
                def(ae::PF_Param_POPUP),
            ];
            frame.defs[1].u.fs_d.valid_max = 10.0;
            frame.values = vec![
                ParamValue::Float(1.5),
                ParamValue::Layer(7),
                ParamValue::Choice(popup),
            ];
            frame.layer_ids = vec![(2, 7)];
            frame.animation = Animation {
                document,
                params: vec![ParamKeys {
                    param: 0,
                    keys: vec![
                        ParamKey {
                            time: 0.0,
                            value: ParamValue::Float(1.0),
                            hold: true,
                        },
                        ParamKey {
                            time: 1.0,
                            value: ParamValue::Float(2.0),
                            hold: false,
                        },
                    ],
                    expression: None,
                    samples: Vec::new(),
                    curve: Some(crate::host::float_curve(&[
                        (0.0, 1.0, true),
                        (1.0, 2.0, false),
                    ])),
                }],
            };
            f((call as *mut Call).cast())
        })
    }

    fn state_of(fx: ae::PF_ProgPtr, index: ae::PF_ParamIndex) -> ae::PF_State {
        // SAFETY: all-zero is a valid PF_State.
        let mut s: ae::PF_State = unsafe { std::mem::zeroed() };
        // SAFETY: the call is running; the state outlives the call.
        let err = unsafe { current_state(fx, index, std::ptr::null(), std::ptr::null(), &mut s) };
        assert_eq!(err, ok());
        s
    }

    /// States are the same while nothing changes (whatever the frame), and
    /// change with what each set covers: a static value, the document for
    /// layers, and the instance.
    /// A parameter checked out at another time: a static one as it is now,
    /// an animated one as its keyframes give it; a layer parameter's is a layer, as in
    /// AE. One with an expression as BAE evaluated it there, or at
    /// the nearest time it did, and the time is noted for the next frame.
    #[test]
    fn parameters_checked_out_at_other_times() {
        with_frame(1, 1, 2, |effect| {
            {
                // SAFETY: the running call; no other reference to it lives.
                let frame = unsafe { call(effect) }.frame.as_mut().unwrap();
                let values = frame.values.clone();
                for (d, v) in frame.defs[1..].iter_mut().zip(&values) {
                    set_value(d, v);
                }
            }
            let at = |index: i32, time: i32| {
                let mut out = def(ae::PF_Param_FLOAT_SLIDER as _);
                // SAFETY: the running call's effect; the out value is a local.
                let err =
                    unsafe { crate::host::checkout_param(effect, index, time, 1, 30, &mut out) };
                (err, out)
            };
            let (err, popup) = at(3, 3);
            assert_eq!(err, 0);
            // SAFETY: a popup's member.
            let choice = unsafe { popup.u.pd.value };
            assert_eq!(choice, 2);
            let (err, slider) = at(1, 12);
            assert_eq!(err, 0);
            // SAFETY: a float slider's member.
            let value = unsafe { slider.u.fs_d.value };
            assert_eq!(value, 1.0);
            let (err, layer) = at(2, 3);
            assert_eq!((err, layer.param_type), (0, ae::PF_Param_LAYER));
            {
                // SAFETY: as above.
                let frame = unsafe { call(effect) }.frame.as_mut().unwrap();
                let keys = &mut frame.animation.params[0];
                keys.keys[0].hold = false;
                keys.curve = Some(crate::host::float_curve(&[
                    (0.0, 1.0, false),
                    (1.0, 2.0, false),
                ]));
                frame.curves = std::sync::OnceLock::new();
            }
            let (err, slider) = at(1, 12);
            assert_eq!(err, 0);
            // SAFETY: a float slider's member.
            let value = unsafe { slider.u.fs_d.value };
            assert!((value - 1.4).abs() < 1e-9);
            // No more than the slider goes to (AE 26.2.1).
            {
                // SAFETY: as above.
                let frame = unsafe { call(effect) }.frame.as_mut().unwrap();
                frame.defs[1].u.fs_d.valid_max = 1.3;
                frame.curves = std::sync::OnceLock::new();
            }
            // SAFETY: a float slider's member.
            let value = unsafe { at(1, 12).1.u.fs_d.value };
            assert!((value - 1.3).abs() < 1e-6);
            {
                // SAFETY: as above.
                let frame = unsafe { call(effect) }.frame.as_mut().unwrap();
                frame.animation.params[0].expression = Some("time".into());
            }
            let slider_at = |time: i32| {
                let (err, slider) = at(1, time);
                assert_eq!(err, 0);
                // SAFETY: a float slider's member.
                unsafe { slider.u.fs_d.value }
            };
            let asked = || {
                // SAFETY: as above.
                let frame = unsafe { call(effect) }.frame.as_ref().unwrap();
                frame.take_asked_values()
            };
            // The value at the frame, 0.5 s.
            assert_eq!((slider_at(12), slider_at(12)), (1.5, 1.5));
            assert_eq!(asked(), [0.4]);
            {
                // SAFETY: as above.
                let frame = unsafe { call(effect) }.frame.as_mut().unwrap();
                let sample = |time, value| (time, ParamValue::Float(value));
                frame.animation.params[0].samples = vec![sample(0.2, 7.0), sample(0.4, 9.0)];
            }
            assert_eq!([6, 12, 15].map(slider_at), [7.0, 9.0, 1.5]);
            assert_eq!(asked(), [0.0; 0]);
            assert_eq!([0, 7, 11, 14, 60].map(slider_at), [7.0, 7.0, 9.0, 1.5, 1.5]);
            let times = [0, 7, 11, 14, 60].map(|time| f64::from(time) / 30.0);
            assert_eq!(asked(), times);
            // The others, which it asks for at the steps of a simulation, only
            // before it renders.
            assert_eq!(at(3, 3).0, 0);
            assert_eq!(asked(), [0.0; 0]);
            // SAFETY: as above.
            unsafe { call(effect) }.frame.as_mut().unwrap().rendering = false;
            assert_eq!(at(3, 3).0, 0);
            assert_eq!(asked(), [0.1]);
        })
    }

    /// A colour BAE gives reads back at full precision (above white too),
    /// through copies of its definition; once the plug-in changes the 8-bit
    /// value, that value.
    #[test]
    fn colour_parameters_read_at_full_precision() {
        let read = |d: &ae::PF_ParamDef| {
            let mut out = ae::PF_PixelFloat {
                alpha: -1.0,
                red: -1.0,
                green: -1.0,
                blue: -1.0,
            };
            // SAFETY: a definition and an out value of the suite's types.
            let err = unsafe { floating_point_color(std::ptr::null_mut(), d, &mut out) };
            (err, [out.red, out.green, out.blue, out.alpha])
        };
        let mut d = def(ae::PF_Param_COLOR as _);
        set_value(&mut d, &ParamValue::Color([2.0, 0.3, 0.001, 1.0]));
        let copy = d;
        assert_eq!(read(&copy), (0, [2.0, 0.3, 0.001, 1.0]));
        d.u.cd.value.green = 10;
        let (_, [r, g, b, a]) = read(&d);
        assert_eq!([r, g, b, a], [1.0, 10.0 / 255.0, 0.0, 1.0]);
        let slider = def(ae::PF_Param_FLOAT_SLIDER as _);
        // AE 26.2.1's answer: 3, and nothing written.
        assert_eq!(read(&slider), (3, [-1.0; 4]));
    }

    #[test]
    fn states_follow_what_they_cover() {
        let all = ae::PF_ParamIndex_CHECK_ALL;
        let no_layers = ae::PF_ParamIndex_CHECK_ALL_EXCEPT_LAYER_PARAMS;
        let base = with_frame(1, 100, 1, |fx| (state_of(fx, all), state_of(fx, no_layers)));
        let same = with_frame(1, 100, 1, |fx| (state_of(fx, all), state_of(fx, no_layers)));
        assert_eq!(base.0.reservedAL, same.0.reservedAL);
        // Another edit: layers may have changed, the rest has not.
        let edited = with_frame(1, 101, 1, |fx| (state_of(fx, all), state_of(fx, no_layers)));
        assert_ne!(base.0.reservedAL, edited.0.reservedAL);
        assert_eq!(base.1.reservedAL, edited.1.reservedAL);
        // The popup changed.
        let popup = with_frame(1, 100, 2, |fx| state_of(fx, no_layers));
        assert_ne!(base.1.reservedAL, popup.reservedAL);
        // A frame before was drawn without something: what is kept of its layers is not
        // this one's.
        let after = with_frame(1, 100, 1, |fx| {
            // SAFETY: the frame's call.
            unsafe { frame(fx) }.unwrap().missed = 1;
            (state_of(fx, all), state_of(fx, no_layers))
        });
        assert_ne!(base.0.reservedAL, after.0.reservedAL);
        assert_eq!(base.1.reservedAL, after.1.reservedAL);
        // Another instance of the effect.
        let other = with_frame(2, 100, 1, |fx| state_of(fx, all));
        assert_ne!(base.0.reservedAL, other.reservedAL);
        with_frame(1, 100, 1, |fx| {
            let mut same = 0;
            // SAFETY: the states and out value live through the call.
            let err = unsafe { states_identical(fx, &base.0, &state_of(fx, all), &mut same) };
            assert_eq!((err, same), (ok(), 1));
        });
    }

    /// The slider's two keyframes: count, search, checkout, and which
    /// times hold the same value.
    #[test]
    fn keyframes_come_from_the_frame() {
        with_frame(1, 100, 1, |fx| {
            let mut count = 0;
            // SAFETY: out values live through each call.
            unsafe {
                assert_eq!(keyframe_count(fx, 1, &mut count), ok());
                assert_eq!(count, 2);
                assert_eq!(keyframe_count(fx, 3, &mut count), ok());
                assert_eq!(count, 0);
                let (mut found, mut index, mut time, mut scale) = (0, -1, -1, 0);
                let err = find_keyframe_time(
                    fx,
                    1,
                    15,
                    30,
                    ae::PF_TimeDir_GREATER_THAN as ae::PF_TimeDir,
                    &mut found,
                    &mut index,
                    &mut time,
                    &mut scale,
                );
                assert_eq!((err, found, index, time, scale), (ok(), 1, 1, 30, 30));
                let err = find_keyframe_time(
                    fx,
                    1,
                    0,
                    30,
                    ae::PF_TimeDir_LESS_THAN as ae::PF_TimeDir,
                    &mut found,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                assert_eq!((err, found), (ok(), 0));
                let mut d = def(0);
                assert_eq!(
                    checkout_keyframe(fx, 1, 1, &mut time, &mut scale, &mut d),
                    ok()
                );
                assert_eq!((time, scale, d.u.fs_d.value), (30, 30, 2.0));
                assert_eq!(checkin_keyframe(fx, &mut d), ok());
                let mut same = 0;
                // Both after the hold keyframe, before the next.
                identical_checkout(fx, 1, 3, 1, 30, 20, 1, 30, &mut same);
                assert_eq!(same, 1);
                identical_checkout(fx, 1, 3, 1, 30, 40, 1, 30, &mut same);
                assert_eq!(same, 0);
                // The popup is not animated; the layer is only itself now.
                identical_checkout(fx, 3, 3, 1, 30, 40, 1, 30, &mut same);
                assert_eq!(same, 1);
                identical_checkout(fx, 2, 3, 1, 30, 40, 1, 30, &mut same);
                assert_eq!(same, 0);
            }
        });
    }
}

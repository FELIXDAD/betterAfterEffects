//! The AEGP Keyframe suite for the effect's own parameters while a frame
//! renders: how many keyframes, when, their values and interpolations, from the
//! keyframes BAE sent. Keyframes are changed in idle time only, through scripts.

use std::ffi::c_void;
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::ParamKeys;
use bae_model::Interpolation;

use super::streams::{self, StreamRef};
use super::{STUB_SLOTS, Stub, bad, by_name, in_comp, ok};
use crate::host::{FrameCall, running, unsupported};

type Stream = ae::AEGP_StreamRefH;
type Index = ae::AEGP_KeyframeIndex;

/// The frame and parameter whose stream `h` is.
///
/// # Safety
/// `h` is a live stream of the plug-in's, in a command.
unsafe fn parameter<'a>(h: Stream) -> Option<(&'a FrameCall, usize)> {
    // SAFETY: as the caller accepts.
    match unsafe { (streams::stream(h)?, running()?.frame.as_ref()?) } {
        (StreamRef::Param(i), frame) => Some((frame, i)),
        _ => None,
    }
}

fn keys(frame: &FrameCall, index: usize) -> Option<&ParamKeys> {
    let param = u32::try_from(index.checked_sub(1)?).ok()?;
    frame.animation.params.iter().find(|k| k.param == param)
}

/// AEGP_GetStreamNumKFs: -1 for one that can have none (AE 26.2.1: groups,
/// layers).
unsafe extern "C" fn count(h: Stream, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { out.as_mut() }) else {
        return bad();
    };
    // SAFETY: the plug-in's stream, in a command.
    if let Some((frame, index)) = unsafe { parameter(h) } {
        let none = [
            ae::AEGP_StreamType_NO_DATA,
            ae::AEGP_StreamType_LAYER_ID,
            ae::AEGP_StreamType_MASK_ID,
        ];
        let kind = streams::param_stream_type(&frame.defs[index]);
        *out = if none.map(|t| t as ae::AEGP_StreamType).contains(&kind) {
            ae::AEGP_NumKF_NO_DATA as ae::A_long
        } else {
            keys(frame, index).map_or(0, |k| k.keys.len() as ae::A_long)
        };
        return ok();
    }
    // SAFETY: as above.
    match unsafe { super::dynamic::leaf(h) } {
        Some((_, false)) => {
            *out = 0;
            ok()
        }
        Some((true, _)) => {
            *out = ae::AEGP_NumKF_NO_DATA as ae::A_long;
            ok()
        }
        // SAFETY: as above.
        _ if unsafe { streams::layer_is_still(h) } => {
            *out = 0;
            ok()
        }
        // SAFETY: called in a command.
        _ => unsafe { running() }.map_or_else(bad, |c| unsupported(c, "a layer's keyframes")),
    }
}

/// Key `at` of parameter stream `h`: the frame, the parameter, its keys and when
/// the key is, layer seconds.
///
/// # Safety
/// As [`parameter`].
unsafe fn key<'a>(h: Stream, at: Index) -> Option<(&'a FrameCall, usize, &'a ParamKeys, f64)> {
    // SAFETY: as the caller accepts.
    let (frame, index) = unsafe { parameter(h) }?;
    let keys = keys(frame, index)?;
    let time = keys.keys.get(usize::try_from(at).ok()?)?.time;
    Some((frame, index, keys, time))
}

/// AEGP_GetKeyframeTime.
unsafe extern "C" fn time(
    h: Stream,
    at: Index,
    mode: ae::AEGP_LTimeMode,
    out: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: the plug-in's stream and out value, in a command.
    match unsafe { (key(h, at), out.as_mut()) } {
        (Some((frame, .., t)), Some(out)) => {
            let layer = &frame.when.layer;
            let t = if in_comp(mode) { layer.to_comp(t) } else { t };
            *out = frame.when.time(t);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetNewKeyframeValue.
unsafe extern "C" fn value(
    _: ae::AEGP_PluginID,
    h: Stream,
    at: Index,
    out: *mut ae::AEGP_StreamValue2,
) -> ae::A_Err {
    // SAFETY: the plug-in's stream and out value, in a command.
    let (Some((frame, index, _, t)), Some(out)) = (unsafe { (key(h, at), out.as_mut()) }) else {
        return bad();
    };
    match streams::param_value_at(frame, index, t) {
        Some(val) => {
            *out = ae::AEGP_StreamValue2 { streamH: h, val };
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetStreamValueDimensionality (`TEMPORAL` false: how many numbers) and
/// AEGP_GetStreamTemporalDimensionality (how many eases: one for a position).
unsafe extern "C" fn dimensions<const TEMPORAL: bool>(
    h: Stream,
    out: *mut ae::A_short,
) -> ae::A_Err {
    // SAFETY: the plug-in's stream and out value, in a command.
    let (Some((frame, index)), Some(out)) = (unsafe { (parameter(h), out.as_mut()) }) else {
        return bad();
    };
    let is = |t: i64| streams::param_stream_type(&frame.defs[index]) as i64 == t;
    let spatial = is(ae::AEGP_StreamType_TwoD_SPATIAL as i64)
        || is(ae::AEGP_StreamType_ThreeD_SPATIAL as i64)
        || is(ae::AEGP_StreamType_COLOR as i64);
    *out = if spatial && TEMPORAL {
        1
    } else if is(ae::AEGP_StreamType_COLOR as i64) {
        4
    } else if is(ae::AEGP_StreamType_ThreeD as i64) || is(ae::AEGP_StreamType_ThreeD_SPATIAL as i64)
    {
        3
    } else if is(ae::AEGP_StreamType_TwoD as i64) || is(ae::AEGP_StreamType_TwoD_SPATIAL as i64) {
        2
    } else {
        1
    };
    ok()
}

/// AEGP_GetKeyframeInterpolation.
unsafe extern "C" fn interpolation(
    h: Stream,
    at: Index,
    into: *mut ae::AEGP_KeyframeInterpolationType,
    out: *mut ae::AEGP_KeyframeInterpolationType,
) -> ae::A_Err {
    // SAFETY: the plug-in's stream, in a command.
    let Some((_, _, keys, _)) = (unsafe { key(h, at) }) else {
        return bad();
    };
    let kind = |i: Interpolation| match i {
        Interpolation::Linear => ae::AEGP_KeyInterp_LINEAR,
        Interpolation::Bezier => ae::AEGP_KeyInterp_BEZIER,
        Interpolation::Hold => ae::AEGP_KeyInterp_HOLD,
    } as ae::AEGP_KeyframeInterpolationType;
    let key = keys.curve.as_ref().and_then(|c| c.keys.get(at as usize));
    let sides = match key {
        Some((_, k)) => [kind(k.interp_in), kind(k.interp_out)],
        // (A layer: held.)
        None => [kind(Interpolation::Hold); 2],
    };
    // SAFETY: the plug-in's out values, or null.
    unsafe {
        if let Some(v) = into.as_mut() {
            *v = sides[0];
        }
        if let Some(v) = out.as_mut() {
            *v = sides[1];
        }
    }
    ok()
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`. (The values of versions 1 and 2 have another shape:
/// those say that they are missing.)
pub(super) fn suite(version: i32) -> Option<*const c_void> {
    type E = ae::A_Err;
    let mut fns = vec![
        (
            "AEGP_GetStreamNumKFs",
            slot!(count, unsafe extern "C" fn(Stream, *mut ae::A_long) -> E),
        ),
        (
            "AEGP_GetKeyframeTime",
            slot!(
                time,
                unsafe extern "C" fn(Stream, Index, ae::AEGP_LTimeMode, *mut ae::A_Time) -> E
            ),
        ),
        (
            "AEGP_GetStreamValueDimensionality",
            slot!(
                dimensions::<false>,
                unsafe extern "C" fn(Stream, *mut ae::A_short) -> E
            ),
        ),
        (
            "AEGP_GetStreamTemporalDimensionality",
            slot!(
                dimensions::<true>,
                unsafe extern "C" fn(Stream, *mut ae::A_short) -> E
            ),
        ),
        (
            "AEGP_GetKeyframeInterpolation",
            slot!(
                interpolation,
                unsafe extern "C" fn(
                    Stream,
                    Index,
                    *mut ae::AEGP_KeyframeInterpolationType,
                    *mut ae::AEGP_KeyframeInterpolationType,
                ) -> E
            ),
        ),
    ];
    if version >= ae::kAEGPKeyframeSuiteVersion3 as i32 {
        fns.push((
            "AEGP_GetNewKeyframeValue",
            slot!(
                value,
                unsafe extern "C" fn(
                    ae::AEGP_PluginID,
                    Stream,
                    Index,
                    *mut ae::AEGP_StreamValue2,
                ) -> E
            ),
        ));
    }
    by_name(ae::kAEGPKeyframeSuite, version, &fns, &TABLES)
}

#[cfg(test)]
mod tests {
    use super::super::streams::tests::with_frame;
    use super::*;

    /// As AE 26.2.1 answered our own plug-in: a slider with two keyframes, one
    /// without, a layer and a group that can have none.
    #[test]
    fn a_parameters_keyframes_are_told() {
        with_frame(|frame| {
            let kinds = [
                ae::PF_Param_SLIDER,
                ae::PF_Param_LAYER,
                ae::PF_Param_GROUP_START,
            ];
            for kind in kinds {
                // SAFETY: all-zero is a valid PF_ParamDef.
                let mut def: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
                def.param_type = kind;
                frame.defs.push(def);
            }
            let count_of = |i| {
                let mut n = 7;
                // SAFETY: a live stream and an out value.
                let err = unsafe { count(streams::new_stream(StreamRef::Param(i)), &mut n) };
                (err, n)
            };
            let counts = [1, 2, 3, 4].map(count_of);
            assert_eq!(counts, [(0, 2), (0, 0), (0, -1), (0, -1)]);
            let h = streams::new_stream(StreamRef::Param(1));
            let layer = ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode;
            let mut t = ae::A_Time { value: 0, scale: 1 };
            // SAFETY: a live stream and out values.
            unsafe {
                assert_eq!(time(h, 1, layer, &mut t), ok());
                assert_eq!((t.value, t.scale), (30, 30));
                assert_ne!(time(h, 2, layer, &mut t), ok());
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                assert_eq!(value(0, h, 1, &mut v), ok());
                assert_eq!(v.val.one_d, 2.0);
                let (mut a, mut b) = (0, 0);
                assert_eq!(interpolation(h, 0, &mut a, &mut b), ok());
                assert_eq!(b as u32, ae::AEGP_KeyInterp_HOLD as u32);
            }
        });
    }
}

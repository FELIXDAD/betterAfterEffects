//! The AEGP Marker suite: marker values a plug-in makes or gets from a marker stream
//! ([`super::streams`]). A handle is a boxed [`Marker`]; what AE 26.2.1 answers was asked
//! with the examiner (`examples/examiner/markers.rs`).

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use after_effects_sys as ae;
use bae_aex_host::ipc::Marker;

use super::script::utf16_handle;
use super::{STUB_SLOTS, Stub, bad, by_name, fresh, ok};

/// The markers a plug-in has.
static LIVE: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

pub(super) fn new_marker(m: Marker) -> ae::AEGP_MarkerValP {
    let marker = Box::into_raw(Box::new(m));
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    live.insert(marker as usize);
    marker.cast()
}

/// Lets go of `marker`; whether it was one.
pub(super) fn free(marker: ae::AEGP_MarkerValP) -> bool {
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    let was = live.remove(&(marker as usize));
    if was {
        // SAFETY: a box from `new_marker`, freed once.
        drop(unsafe { Box::from_raw(marker.cast::<Marker>()) });
    }
    was
}

/// # Safety
/// `marker` is not freed while it is used.
pub(super) unsafe fn marker<'a>(marker: ae::AEGP_MarkerValP) -> Option<&'a mut Marker> {
    let live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    let there = live.contains(&(marker as usize));
    // SAFETY: a live one is a box from `new_marker`.
    there.then(|| unsafe { &mut *marker.cast::<Marker>() })
}

/// The marker a marker stream's keyframe is.
pub(super) fn of_key(value: &bae_model::Value) -> Option<Marker> {
    serde_json::from_str(value.as_str()?).ok()
}

fn wrong() -> ae::A_Err {
    crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err)
}

/// Writes what `get` finds in `m` to `out`.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn tell<T>(
    m: ae::AEGP_MarkerValP,
    out: *mut T,
    get: impl FnOnce(&Marker) -> Option<T>,
) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    let (Some(m), Some(out)) = (unsafe { (marker(m), fresh(out)) }) else {
        return bad();
    };
    match get(m) {
        Some(v) => {
            *out = v;
            ok()
        }
        None => wrong(),
    }
}

unsafe extern "C" fn new(out: *mut ae::AEGP_MarkerValP) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = new_marker(Marker {
                duration: [0, 1],
                ..Marker::default()
            });
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn dispose(m: ae::AEGP_MarkerValP) -> ae::A_Err {
    if free(m) { ok() } else { bad() }
}

unsafe extern "C" fn duplicate(m: ae::AEGP_MarkerValP, out: *mut ae::AEGP_MarkerValP) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { tell(m, out, |m| Some(new_marker(m.clone()))) }
}

/// The switches AEGP_MarkerFlag `flag` is: a bit each (AE takes them together, too, and says
/// nothing of others).
fn switches(m: &mut Marker, flag: ae::AEGP_MarkerFlagType) -> impl Iterator<Item = &mut bool> {
    let all = [
        (ae::AEGP_MarkerFlag_NAVIGATION as u32, &mut m.navigation),
        (ae::AEGP_MarkerFlag_PROTECT_REGION as u32, &mut m.protected),
    ];
    let asked = move |(bit, on)| (flag as u32 & bit != 0).then_some(on);
    all.into_iter().filter_map(asked)
}

unsafe extern "C" fn set_flag(
    m: ae::AEGP_MarkerValP,
    flag: ae::AEGP_MarkerFlagType,
    on: ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's marker.
    let Some(m) = (unsafe { marker(m) }) else {
        return bad();
    };
    switches(m, flag).for_each(|is| *is = on != 0);
    ok()
}

unsafe extern "C" fn flag(
    m: ae::AEGP_ConstMarkerValP,
    flag: ae::AEGP_MarkerFlagType,
    out: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's marker and out value.
    unsafe {
        let Some(is) = marker(m.cast_mut()).map(|m| switches(m, flag).any(|on| *on)) else {
            return bad();
        };
        tell(m.cast_mut(), out, |_| Some(is.into()))
    }
}

/// The text AEGP_MarkerString `kind` (from 1) is.
fn place(kind: ae::AEGP_MarkerStringType) -> Option<usize> {
    let i = usize::try_from(kind).ok()?.checked_sub(1)?;
    (i < 5).then_some(i)
}

unsafe extern "C" fn string(
    _: ae::AEGP_PluginID,
    m: ae::AEGP_ConstMarkerValP,
    kind: ae::AEGP_MarkerStringType,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    let text = |m: &Marker| Some(utf16_handle(&m.texts[place(kind)?]));
    // SAFETY: the plug-in's marker and out value.
    unsafe { tell(m.cast_mut(), out, text) }
}

/// `length` units of UTF-16 at `text`.
///
/// # Safety
/// They are there.
unsafe fn read(text: *const ae::A_u_short, length: ae::A_long) -> Option<String> {
    let n = usize::try_from(length).ok()?;
    if n == 0 {
        return Some(String::new());
    }
    if text.is_null() {
        return None;
    }
    // SAFETY: as the caller accepts.
    let units = unsafe { std::slice::from_raw_parts(text, n) };
    Some(String::from_utf16_lossy(units))
}

unsafe extern "C" fn set_string(
    m: ae::AEGP_MarkerValP,
    kind: ae::AEGP_MarkerStringType,
    text: *const ae::A_u_short,
    length: ae::A_long,
) -> ae::A_Err {
    // SAFETY: the plug-in's marker, and its text as long as it says.
    let (Some(m), Some(text)) = (unsafe { (marker(m), read(text, length)) }) else {
        return bad();
    };
    match place(kind) {
        Some(i) => {
            m.texts[i] = text;
            ok()
        }
        None => wrong(),
    }
}

unsafe extern "C" fn count(m: ae::AEGP_ConstMarkerValP, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's marker and out value.
    unsafe {
        tell(
            m.cast_mut(),
            out,
            |m| Some(m.parameters.len() as ae::A_long),
        )
    }
}

unsafe extern "C" fn parameter(
    _: ae::AEGP_PluginID,
    m: ae::AEGP_ConstMarkerValP,
    index: ae::A_long,
    key: *mut ae::AEGP_MemHandle,
    value: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's marker and out values.
    let (Some(m), Some(key), Some(value)) =
        (unsafe { (marker(m.cast_mut()), fresh(key), fresh(value)) })
    else {
        return bad();
    };
    match usize::try_from(index)
        .ok()
        .and_then(|i| m.parameters.get(i))
    {
        Some((k, v)) => {
            (*key, *value) = (utf16_handle(k), utf16_handle(v));
            ok()
        }
        None => wrong(),
    }
}

unsafe extern "C" fn set_parameter(
    m: ae::AEGP_MarkerValP,
    index: ae::A_long,
    key: *const ae::A_u_short,
    key_length: ae::A_long,
    value: *const ae::A_u_short,
    value_length: ae::A_long,
) -> ae::A_Err {
    // SAFETY: the plug-in's marker, and its texts as long as it says.
    let all = unsafe { (marker(m), read(key, key_length), read(value, value_length)) };
    let (Some(m), Some(key), Some(value)) = all else {
        return bad();
    };
    match usize::try_from(index)
        .ok()
        .and_then(|i| m.parameters.get_mut(i))
    {
        Some(p) => {
            *p = (key, value);
            ok()
        }
        None => wrong(),
    }
}

unsafe extern "C" fn insert_parameter(m: ae::AEGP_MarkerValP, index: ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's marker.
    let Some(m) = (unsafe { marker(m) }) else {
        return bad();
    };
    match usize::try_from(index)
        .ok()
        .filter(|i| *i <= m.parameters.len())
    {
        Some(i) => {
            m.parameters.insert(i, Default::default());
            ok()
        }
        None => wrong(),
    }
}

unsafe extern "C" fn delete_parameter(m: ae::AEGP_MarkerValP, index: ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's marker.
    let Some(m) = (unsafe { marker(m) }) else {
        return bad();
    };
    match usize::try_from(index)
        .ok()
        .filter(|i| *i < m.parameters.len())
    {
        Some(i) => {
            m.parameters.remove(i);
            ok()
        }
        None => wrong(),
    }
}

unsafe extern "C" fn set_duration(m: ae::AEGP_MarkerValP, t: *const ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's marker and time.
    match unsafe { (marker(m), t.as_ref()) } {
        (Some(m), Some(t)) if t.scale != 0 => {
            m.duration = [i64::from(t.value), i64::from(t.scale)];
            ok()
        }
        _ => bad(),
    }
}

/// A ratio of seconds as AE has them: whole numbers of 32 bits.
fn ae_time([num, den]: [i64; 2]) -> ae::A_Time {
    let (mut a, mut b) = (num.unsigned_abs(), den.unsigned_abs().max(1));
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let (num, den) = (num / a.max(1) as i64, den.max(1) / a.max(1) as i64);
    match (i32::try_from(num), u32::try_from(den)) {
        (Ok(value), Ok(scale)) => ae::A_Time {
            value: value as ae::A_long,
            scale: scale as ae::A_u_long,
        },
        _ => ae::A_Time {
            value: (num as f64 / den as f64 * 10_000.0).round() as ae::A_long,
            scale: 10_000,
        },
    }
}

unsafe extern "C" fn duration(m: ae::AEGP_ConstMarkerValP, out: *mut ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's marker and out value (AE leaves what is in it: a time has no
    // all-zero value to clear it to).
    match unsafe { (marker(m.cast_mut()), out.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = ae_time(m.duration);
            ok()
        }
        _ => bad(),
    }
}

unsafe extern "C" fn set_label(m: ae::AEGP_MarkerValP, label: ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's marker.
    let Some(m) = (unsafe { marker(m) }) else {
        return bad();
    };
    m.label = label as i32;
    ok()
}

unsafe extern "C" fn label(m: ae::AEGP_ConstMarkerValP, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's marker and out value.
    unsafe { tell(m.cast_mut(), out, |m| Some(m.label as ae::A_long)) }
}

fn implemented() -> Vec<(&'static str, Stub)> {
    type M = ae::AEGP_MarkerValP;
    type C = ae::AEGP_ConstMarkerValP;
    type P = ae::AEGP_PluginID;
    type H = ae::AEGP_MemHandle;
    type L = ae::A_long;
    type T = *const ae::A_u_short;
    type Flag = ae::AEGP_MarkerFlagType;
    type Kind = ae::AEGP_MarkerStringType;
    type E = ae::A_Err;
    macro_rules! f {
        ($name:literal, $f:expr, $($t:ty),*) => {
            ($name, slot!($f, unsafe extern "C" fn($($t),*) -> E))
        };
    }
    vec![
        f!("AEGP_NewMarker", new, *mut M),
        f!("AEGP_DisposeMarker", dispose, M),
        f!("AEGP_DuplicateMarker", duplicate, M, *mut M),
        f!("AEGP_SetMarkerFlag", set_flag, M, Flag, ae::A_Boolean),
        f!("AEGP_GetMarkerFlag", flag, C, Flag, *mut ae::A_Boolean),
        f!("AEGP_GetMarkerString", string, P, C, Kind, *mut H),
        f!("AEGP_SetMarkerString", set_string, M, Kind, T, L),
        f!("AEGP_CountCuePointParams", count, C, *mut L),
        f!(
            "AEGP_GetIndCuePointParam",
            parameter,
            P,
            C,
            L,
            *mut H,
            *mut H
        ),
        f!("AEGP_SetIndCuePointParam", set_parameter, M, L, T, L, T, L),
        f!("AEGP_InsertCuePointParam", insert_parameter, M, L),
        f!("AEGP_DeleteIndCuePointParam", delete_parameter, M, L),
        f!("AEGP_SetMarkerDuration", set_duration, M, *const ae::A_Time),
        f!("AEGP_GetMarkerDuration", duration, C, *mut ae::A_Time),
        f!("AEGP_SetMarkerLabel", set_label, M, L),
        f!("AEGP_GetMarkerLabel", label, C, *mut L),
    ]
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`.
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    by_name(ae::kAEGPMarkerSuite, version, &implemented(), &TABLES)
}

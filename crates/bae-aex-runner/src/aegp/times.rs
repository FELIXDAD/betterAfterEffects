//! The PF AE Adv Time suite: times written as the project shows them, and how it shows them.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::ffi::{c_char, c_void};
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::CompInfo;

use super::script::idle_comp;
use super::{STUB_SLOTS, Stub, bad, by_name, fresh, ok};
use crate::host::running;

/// The comp whose way of counting it is: the effect's, the active one in idle time.
fn comp() -> Option<CompInfo> {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    match frame {
        Some(frame) => frame.comp_info.clone(),
        None => idle_comp(),
    }
}

/// How many frames a second the source of the effect's layer has: AE counts a still's as
/// 30. `None`: there is no layer.
fn layers_rate() -> Option<[u32; 2]> {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }?.frame.as_ref()?;
    let slot = frame.slot(frame.when.layer.id);
    let source = slot.and_then(|s| s.facts.as_ref()?.source.as_ref());
    let moves = source.filter(|s| s.duration > 0.0 && s.frame_rate[0] > 0);
    Some(moves.map_or([30, 1], |s| s.frame_rate))
}

/// `value`/`scale` seconds as frames: whole ones that have begun, of a length all that it
/// has a part of.
fn frames(value: i64, scale: u32, [num, den]: [u32; 2], lasts: bool) -> i64 {
    let parts = i128::from(scale.max(1)) * i128::from(den.max(1));
    let all = i128::from(value) * i128::from(num);
    let n = match lasts {
        true => all.signum() * ((all.abs() + parts - 1) / parts),
        false => all.div_euclid(parts),
    };
    n as i64
}

/// Frame `frame` of a comp in drop-frame time code: of its numbers two (of 59.94, four) are
/// left out each minute but the tenth.
fn dropped(frame: i64, base: i64) -> String {
    let (f, drop) = (frame.abs(), base / 15);
    let (minute, ten) = (base * 60 - drop, base * 600 - 9 * drop);
    let past = ((f % ten - drop).max(0)) / minute;
    let f = f + drop * (9 * (f / ten) + past);
    let s = f / base;
    let sign = if frame < 0 { "-" } else { "" };
    // (After a day it begins again.)
    let (hours, minutes) = (s / 3600 % 24, s / 60 % 60);
    format!("{sign}{hours};{minutes:02};{:02};{:02}", s % 60, f % base)
}

/// Frame `frame` as text: a number of five digits, or hours to frames.
fn written(frame: i64, [num, den]: [u32; 2], in_frames: bool) -> String {
    if in_frames {
        return format!("{frame:05}");
    }
    let base = (f64::from(num) / f64::from(den.max(1))).round().max(1.0) as i64;
    let sign = if frame < 0 { "-" } else { "" };
    let f = frame.abs();
    let s = f / base;
    // (After a day it begins again.)
    let (hours, minutes) = (s / 3600 % 24, s / 60 % 60);
    format!("{sign}{hours}:{minutes:02}:{:02}:{:02}", s % 60, f % base)
}

/// Writes the time into the plug-in's buffer (of PF_MAX_TIME_LEN bytes, 32), counted as
/// [`of_comp`] says.
fn write(
    (rate, start, drops): ([u32; 2], f64, bool),
    (value, scale): (ae::A_long, ae::A_u_long),
    lasts: bool,
    out: *mut c_char,
) -> ae::PF_Err {
    if out.is_null() || scale == 0 {
        return bad();
    }
    let first = start * f64::from(rate[0]) / f64::from(rate[1].max(1));
    let first = if lasts { 0 } else { first.round() as i64 };
    let frame = frames(i64::from(value), scale as u32, rate, lasts) + first;
    let in_frames = comp().is_some_and(|c| c.display.frames);
    let base = (f64::from(rate[0]) / f64::from(rate[1].max(1))).round() as i64;
    let text = match drops && !in_frames && base > 0 && base % 30 == 0 {
        true => dropped(frame, base),
        false => written(frame, rate, in_frames),
    };
    // SAFETY: the plug-in's buffer; the text is ASCII and shorter.
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr().cast(), out, text.len());
        *out.add(text.len()) = 0;
    }
    ok()
}

/// How the comp counts, where it begins, and whether it leaves out numbers.
fn of_comp() -> ([u32; 2], f64, bool) {
    let comp = comp().filter(|c| c.frame_rate[0] > 0);
    comp.map_or(([30, 1], 0.0, false), |c| {
        (c.frame_rate, c.display_start, c.display.drop_frame)
    })
}

/// PF_FormatTimeActiveItem.
unsafe extern "C" fn of_the_active(
    value: ae::A_long,
    scale: ae::A_u_long,
    lasts: ae::PF_Boolean,
    out: *mut c_char,
) -> ae::PF_Err {
    if comp().is_none() && !out.is_null() {
        // (Nothing is said of a time where no comp is open, before there is a layer say.)
        // SAFETY: the plug-in's buffer.
        unsafe { *out = 0 };
        return ok();
    }
    let how = of_comp();
    write(how, (value, scale), lasts != 0, out)
}

/// PF_FormatTime: a time of the layer the effect is on, as its source counts.
unsafe extern "C" fn of_the_layer(
    in_data: *mut ae::PF_InData,
    world: *mut ae::PF_EffectWorld,
    value: ae::A_long,
    scale: ae::A_u_long,
    lasts: ae::PF_Boolean,
    out: *mut c_char,
) -> ae::PF_Err {
    // SAFETY: as called.
    unsafe { of_either(in_data, world, value, scale, 0, lasts, out) }
}

/// PF_FormatTimePlus: the same, or of the comp.
unsafe extern "C" fn of_either(
    _: *mut ae::PF_InData,
    _: *mut ae::PF_EffectWorld,
    value: ae::A_long,
    scale: ae::A_u_long,
    of_the_comp: ae::PF_Boolean,
    lasts: ae::PF_Boolean,
    out: *mut c_char,
) -> ae::PF_Err {
    let Some(layers) = layers_rate() else {
        return crate::gaps::refused(ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err);
    };
    let how = match of_the_comp {
        0 => (layers, 0.0, false),
        _ => of_comp(),
    };
    write(how, (value, scale), lasts != 0, out)
}

/// (AE's modes: timecode, frames.)
const TIMECODE: c_char = 0;
const FRAMES: c_char = 1;
/// A foot of film of 35 mm.
const PER_FOOT: i32 = 16;
/// What AE says of every project, whatever its comps are like.
const BASE: i32 = 30;

fn mode() -> c_char {
    let frames = comp().is_some_and(|c| c.display.frames);
    if frames { FRAMES } else { TIMECODE }
}

/// PF_GetTimeDisplayPref (versions 3 and 4 of the suite).
unsafe extern "C" fn display(
    out: *mut ae::PF_TimeDisplayPrefVersion3,
    first: *mut ae::A_long,
) -> ae::PF_Err {
    // SAFETY: the plug-in's out values.
    let (Some(out), Some(first)) = (unsafe { fresh(out) }, unsafe { fresh(first) }) else {
        return bad();
    };
    out.display_mode = mode();
    out.framemax = BASE as ae::A_long;
    out.frames_per_foot = PER_FOOT as ae::A_long;
    out.frames_start = 0;
    out.nondrop30B = 1;
    out.honor_source_timecodeB = 1;
    out.use_feet_framesB = 0;
    *first = 0;
    ok()
}

/// The same (version 2).
unsafe extern "C" fn display2(
    out: *mut ae::PF_TimeDisplayPrefVersion2,
    first: *mut ae::A_long,
) -> ae::PF_Err {
    // SAFETY: the plug-in's out values.
    let (Some(out), Some(first)) = (unsafe { fresh(out) }, unsafe { fresh(first) }) else {
        return bad();
    };
    out.display_mode = mode();
    out.framemax = BASE as ae::A_char;
    out.frames_per_foot = PER_FOOT as ae::A_char;
    out.frames_start = 0;
    out.nondrop30B = 1;
    out.honor_source_timecodeB = 1;
    out.use_feet_framesB = 0;
    *first = 0;
    ok()
}

/// The same (version 1).
unsafe extern "C" fn display1(
    out: *mut ae::PF_TimeDisplayPref,
    first: *mut ae::A_long,
) -> ae::PF_Err {
    // SAFETY: the plug-in's out values.
    let (Some(out), Some(first)) = (unsafe { fresh(out) }, unsafe { fresh(first) }) else {
        return bad();
    };
    out.time_display_format = mode();
    out.framemax = BASE as ae::A_char;
    out.nondrop30 = 1;
    out.frames_per_foot = PER_FOOT as ae::A_char;
    *first = 0;
    ok()
}

/// What AE answers where something is divided by nothing.
const BY_NOTHING: ae::PF_Err = 4358;

/// PF_TimeCountFrames: how many steps go into a time (one before 0 as far after it); a
/// begun one counts when it is asked for.
unsafe extern "C" fn count(
    start: *const ae::A_Time,
    step: *const ae::A_Time,
    partial: ae::A_Boolean,
    out: *mut ae::A_long,
) -> ae::PF_Err {
    // SAFETY: the plug-in's times and out value.
    let (Some(start), Some(step), Some(out)) =
        (unsafe { (start.as_ref(), step.as_ref(), out.as_mut()) })
    else {
        return bad();
    };
    let whole = (i128::from(start.value) * i128::from(step.scale)).abs();
    let one = (i128::from(step.value) * i128::from(start.scale)).abs();
    if one == 0 {
        return crate::gaps::refused(BY_NOTHING);
    }
    let begun = i128::from(partial != 0 && whole % one != 0);
    *out = (whole / one + begun) as ae::A_long;
    ok()
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

pub(super) fn suite(version: i32) -> Option<*const c_void> {
    type E = ae::PF_Err;
    type I = *mut ae::PF_InData;
    type W = *mut ae::PF_EffectWorld;
    type First = *mut ae::A_long;
    type Active = unsafe extern "C" fn(ae::A_long, ae::A_u_long, ae::PF_Boolean, *mut c_char) -> E;
    type Layer =
        unsafe extern "C" fn(I, W, ae::A_long, ae::A_u_long, ae::PF_Boolean, *mut c_char) -> E;
    type Either = unsafe extern "C" fn(
        I,
        W,
        ae::A_long,
        ae::A_u_long,
        ae::PF_Boolean,
        ae::PF_Boolean,
        *mut c_char,
    ) -> E;
    type Count = unsafe extern "C" fn(
        *const ae::A_Time,
        *const ae::A_Time,
        ae::A_Boolean,
        *mut ae::A_long,
    ) -> E;
    type Display1 = unsafe extern "C" fn(*mut ae::PF_TimeDisplayPref, First) -> E;
    type Display2 = unsafe extern "C" fn(*mut ae::PF_TimeDisplayPrefVersion2, First) -> E;
    type Display3 = unsafe extern "C" fn(*mut ae::PF_TimeDisplayPrefVersion3, First) -> E;
    let how = match version {
        1 => slot!(display1, Display1),
        2 => slot!(display2, Display2),
        _ => slot!(display, Display3),
    };
    by_name(
        ae::kPFAdvTimeSuite,
        version,
        &[
            ("PF_FormatTimeActiveItem", slot!(of_the_active, Active)),
            ("PF_FormatTime", slot!(of_the_layer, Layer)),
            ("PF_FormatTimePlus", slot!(of_either, Either)),
            ("PF_GetTimeDisplayPref", how),
            ("PF_TimeCountFrames", slot!(count, Count)),
        ],
        &TABLES,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As AE 26.2.1 writes them.
    #[test]
    fn times_are_written_as_ae_writes_them() {
        let (pal, ntsc) = ([25, 1], [2997, 100]);
        let one =
            |value, scale, rate, lasts| written(frames(value, scale, rate, lasts), rate, false);
        assert_eq!(one(-1, 1, pal, false), "-0:00:01:00");
        assert_eq!(one(1001, 30000, pal, false), "0:00:00:00");
        assert_eq!(one(1001, 30000, pal, true), "0:00:00:01");
        assert_eq!(one(7, 3, pal, false), "0:00:02:08");
        assert_eq!(one(7, 3, pal, true), "0:00:02:09");
        assert_eq!(one(59, 1, ntsc, true), "0:00:58:29");
        assert_eq!(one(3600, 1, ntsc, true), "0:59:56:12");
        assert_eq!(one(-1, 1, ntsc, true), "-0:00:01:00");
        assert_eq!(one(100_000, 1, pal, false), "3:46:40:00");
        for (frame, want) in [
            (107_892, "1;00;00;00"),
            (-30, "-0;00;01;00"),
            (1800, "0;01;00;02"),
            (107_892 + 1798, "1;00;59;28"),
            (107_892 + 2_997_000, "4;46;40;00"),
        ] {
            assert_eq!(dropped(frame, 30), want);
        }
        assert_eq!(written(-24, pal, true), "-0024");
        assert_eq!(written(2_500_000, pal, true), "2500000");
    }

    #[test]
    fn steps_are_counted() {
        let t = |value, scale| ae::A_Time { value, scale };
        for (start, step, partial, want) in [
            (t(1, 1), t(1, 25), 0, 25),
            (t(-1, 1), t(1, 25), 0, 25),
            (t(3, 50), t(1, 25), 0, 1),
            (t(3, 50), t(1, 25), 1, 2),
        ] {
            let mut n = -7;
            // SAFETY: locals.
            assert_eq!(unsafe { count(&start, &step, partial, &mut n) }, ok());
            assert_eq!(n, want);
        }
        let mut n = -7;
        // SAFETY: as above.
        let e = unsafe { count(&t(1, 1), &t(0, 1), 0, &mut n) };
        assert_eq!(e, BY_NOTHING);
    }
}

//! What the Utility suite says of the application itself: its last error, its palettes'
//! colours, whether it runs scripts, its log and its messages. What AE 26.2.1 answers was
//! asked with the examiner (`examples/examiner/small.rs`).

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::ffi::{CStr, c_char};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use after_effects_sys as ae;

use super::{Stub, bad, fresh, ok};

fn text(t: *const c_char) -> String {
    if t.is_null() {
        return String::new();
    }
    // SAFETY: plug-ins pass NUL-terminated texts.
    crate::host::from_platform_text(unsafe { CStr::from_ptr(t) }.to_bytes())
}

/// Shows `message` to the user: a line of the log that BAE takes out of it
/// ([`bae_aex_host::ipc::on_message`]).
fn tell_the_user(message: &str) {
    let message = serde_json::Value::from(message.trim());
    eprintln!(
        "bae-aex-runner: {}{message}",
        bae_aex_host::ipc::TELLS_THE_USER
    );
}

/// AEGP_ReportInfo.
unsafe extern "C" fn report(_: ae::AEGP_PluginID, info: *const c_char) -> ae::A_Err {
    tell_the_user(&text(info));
    ok()
}

/// AEGP_ReportInfoUnicode.
unsafe extern "C" fn report_wide(_: ae::AEGP_PluginID, info: *const ae::A_UTF16Char) -> ae::A_Err {
    // SAFETY: the plug-in's NUL-terminated text, or null.
    let info = unsafe { super::idle::name(info.cast(), true) };
    tell_the_user(&info.unwrap_or_default());
    ok()
}

/// AEGP_GetLastErrorMessage: what BAE's functions refused last, once.
unsafe extern "C" fn last_error(
    size: ae::A_long,
    message: *mut c_char,
    number: *mut ae::A_Err,
) -> ae::A_Err {
    let last = crate::gaps::take_last();
    let said = last.map_or(String::new(), |code| format!("After Effects error: {code}"));
    if !message.is_null() && size > 0 {
        let bytes = crate::host::platform_text_in(&said, size as usize);
        // SAFETY: the plug-in's buffer of `size` bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast(), message, bytes.len()) };
    }
    // SAFETY: the plug-in's out value.
    if let Some(out) = unsafe { fresh(number) } {
        *out = last.unwrap_or(ok());
    }
    ok()
}

/// The colours of the Paint panel (front, back) and of the Character panel (fill, stroke):
/// BAE's own are not told to plug-ins, these are what plug-ins set.
static COLORS: Mutex<[[f64; 4]; 4]> = Mutex::new([
    [1.0, 0.0, 0.0, 0.0],
    [1.0, 1.0, 1.0, 1.0],
    [1.0, 1.0, 1.0, 1.0],
    [1.0, 0.0, 0.0, 0.0],
]);

unsafe extern "C" fn color<const WHICH: usize>(out: *mut ae::AEGP_ColorVal) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { fresh(out) }) else {
        return bad();
    };
    let [alpha, red, green, blue] = COLORS.lock().unwrap_or_else(PoisonError::into_inner)[WHICH];
    *out = ae::AEGP_ColorVal {
        alphaF: alpha,
        redF: red,
        greenF: green,
        blueF: blue,
    };
    ok()
}

unsafe extern "C" fn set_color<const WHICH: usize>(to: *const ae::AEGP_ColorVal) -> ae::A_Err {
    // SAFETY: the plug-in's colour.
    let Some(c) = (unsafe { to.as_ref() }) else {
        return bad();
    };
    crate::gaps::not_yet("colours in the Paint and Character panels");
    let mut colors = COLORS.lock().unwrap_or_else(PoisonError::into_inner);
    colors[WHICH] = [c.alphaF, c.redF, c.greenF, c.blueF];
    ok()
}

/// The Character panel's: whether there is one at all, too.
unsafe extern "C" fn text_color<const WHICH: usize>(
    there: *mut ae::A_Boolean,
    out: *mut ae::AEGP_ColorVal,
) -> ae::A_Err {
    // SAFETY: the plug-in's out values.
    unsafe {
        let Some(there) = fresh(there) else {
            return bad();
        };
        *there = 1;
        color::<WHICH>(out)
    }
}

unsafe extern "C" fn fill_in_front(out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { yes(out) }
}

/// AEGP_IsScriptingAvailable: not while it draws (AE 26.2.1).
unsafe extern "C" fn scripting(out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let call = unsafe { crate::host::running() };
    let draws =
        call.is_some_and(|c| c.frame.is_some() && c.dialog.is_none() && c.setup_layer.is_none());
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = (!draws).into();
            ok()
        }
        None => bad(),
    }
}

/// AEGP_HostIsActivated: it is.
unsafe extern "C" fn yes(out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = 1;
            ok()
        }
        None => bad(),
    }
}

/// A number as AE (26.2.1) makes a ratio of it: the pixel aspects it knows as they are called,
/// any other by its 24 bits, or as near to them as numbers of 32 bits come.
fn as_ratio(number: f64) -> (i32, u32) {
    let known = [
        (10, 11),
        (768, 702),
        (40, 33),
        (4, 3),
        (1024, 702),
        (3, 2),
        (2, 1),
    ];
    let near = |(num, den): &(i32, u32)| (f64::from(*num) / f64::from(*den) - number).abs() < 5e-5;
    if let Some(known) = known.into_iter().find(near) {
        return known;
    }
    let value = f64::from(number as f32);
    let (mut rest, mut last, mut now) = (value.abs(), (0, 1), (1, 0));
    // (The fractions that come nearer and nearer.)
    while f64::from(now.0) != value.abs() * f64::from(now.1) || now.1 == 0 {
        let whole = rest.floor();
        let next = |a: i32, b: i32| {
            let n = whole * f64::from(a) + f64::from(b);
            (n <= f64::from(i32::MAX)).then_some(n as i32)
        };
        let (Some(num), Some(den)) = (next(now.0, last.0), next(now.1, last.1)) else {
            break;
        };
        (last, now) = (now, (num, den));
        if rest == whole {
            break;
        }
        rest = 1.0 / (rest - whole);
    }
    let sign = if value < 0.0 { -1 } else { 1 };
    (sign * now.0, now.1 as u32)
}

/// AEGP_ConvertFpLongToHSFRatio.
unsafe extern "C" fn to_ratio(number: ae::A_FpLong, out: *mut ae::A_Ratio) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            let (num, den) = as_ratio(number);
            *out = ae::A_Ratio {
                num,
                den: den as ae::A_u_long,
            };
            ok()
        }
        None => bad(),
    }
}

/// AEGP_ConvertHSFRatioToFpLong.
unsafe extern "C" fn from_ratio(ratio: ae::A_Ratio, out: *mut ae::A_FpLong) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) if ratio.den != 0 => {
            *out = f64::from(ratio.num) / f64::from(ratio.den);
            ok()
        }
        _ => bad(),
    }
}

/// The plug-in wants its idle hooks to run soon, whether something changed or not.
static IDLE_SOON: AtomicBool = AtomicBool::new(false);

/// Whether it did since the last time this was asked.
pub fn wants_idle_time() -> bool {
    IDLE_SOON.swap(false, Ordering::Relaxed)
}

unsafe extern "C" fn cause_idle() -> ae::A_Err {
    IDLE_SOON.store(true, Ordering::Relaxed);
    ok()
}

unsafe extern "C" fn write_console(t: *const c_char) -> ae::A_Err {
    eprintln!("bae-aex-runner: the plug-in writes: {}", text(t).trim_end());
    ok()
}

unsafe extern "C" fn write_log(
    subsystem: *const c_char,
    event: *const c_char,
    info: *const c_char,
) -> ae::A_Err {
    let [subsystem, event, info] = [subsystem, event, info].map(text);
    eprintln!("bae-aex-runner: the plug-in writes: {subsystem} {event} {info}");
    ok()
}

/// AEGP_ShowHideAllFloaters, AEGP_UpdateFontList: BAE's panels stay, and it sees new fonts
/// by itself.
unsafe extern "C" fn floaters(_: ae::A_Boolean) -> ae::A_Err {
    crate::gaps::not_yet("hidden panels");
    ok()
}

unsafe extern "C" fn fonts() -> ae::A_Err {
    ok()
}

pub(super) fn given() -> Vec<(&'static str, Stub)> {
    type E = ae::A_Err;
    type Text = *const c_char;
    type Is = *mut ae::A_Boolean;
    type Color = *mut ae::AEGP_ColorVal;
    type Set = *const ae::AEGP_ColorVal;
    macro_rules! f {
        ($name:literal, $f:expr $(, $t:ty)*) => {
            ($name, slot!($f, unsafe extern "C" fn($($t),*) -> E))
        };
    }
    vec![
        f!("AEGP_ReportInfo", report, ae::AEGP_PluginID, Text),
        f!(
            "AEGP_ReportInfoUnicode",
            report_wide,
            ae::AEGP_PluginID,
            *const ae::A_UTF16Char
        ),
        f!(
            "AEGP_GetLastErrorMessage",
            last_error,
            ae::A_long,
            *mut c_char,
            *mut E
        ),
        f!("AEGP_ShowHideAllFloaters", floaters, ae::A_Boolean),
        f!("AEGP_PaintPalGetForeColor", color::<0>, Color),
        f!("AEGP_PaintPalGetBackColor", color::<1>, Color),
        f!("AEGP_PaintPalSetForeColor", set_color::<0>, Set),
        f!("AEGP_PaintPalSetBackColor", set_color::<1>, Set),
        f!("AEGP_CharPalGetFillColor", text_color::<2>, Is, Color),
        f!("AEGP_CharPalGetStrokeColor", text_color::<3>, Is, Color),
        f!("AEGP_CharPalSetFillColor", set_color::<2>, Set),
        f!("AEGP_CharPalSetStrokeColor", set_color::<3>, Set),
        f!("AEGP_CharPalIsFillColorUIFrontmost", fill_in_front, Is),
        f!(
            "AEGP_ConvertFpLongToHSFRatio",
            to_ratio,
            ae::A_FpLong,
            *mut ae::A_Ratio
        ),
        f!(
            "AEGP_ConvertHSFRatioToFpLong",
            from_ratio,
            ae::A_Ratio,
            *mut ae::A_FpLong
        ),
        f!("AEGP_CauseIdleRoutinesToBeCalled", cause_idle),
        f!("AEGP_WriteToOSConsole", write_console, Text),
        f!("AEGP_WriteToDebugLog", write_log, Text, Text, Text),
        f!("AEGP_IsScriptingAvailable", scripting, Is),
        f!("AEGP_HostIsActivated", yes, Is),
        f!("AEGP_UpdateFontList", fonts),
    ]
}

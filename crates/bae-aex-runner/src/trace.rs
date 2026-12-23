//! `BAE_AEX_TRACE=1` (or `calls`, which also has every call: [`crate::spy`]): what the plug-in is told and what it gives back, one
//! line each on the runner's error output (BAE's log): every command with
//! its in_data and output world, the output's pixels after a frame renders,
//! and every call to the host's pixel utilities with their worlds. For
//! finding why a plug-in's result differs from AE's without its source.

use std::sync::OnceLock;

use after_effects_sys as ae;

use crate::host::{ARGB64, ARGB128, load_pixel, world_format};

/// Whether tracing is on (`BAE_AEX_TRACE` set, not `0`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BAE_AEX_TRACE").is_some_and(|v| v != "0"))
}

/// Whether command timing is on (`BAE_AEX_TIMING` set, not `0`): each
/// command's time in the plug-in, one line each on the runner's error
/// output. Cheap: no pixel statistics.
pub fn timing_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BAE_AEX_TIMING").is_some_and(|v| v != "0"))
}

/// Writes a trace line when tracing is on.
macro_rules! trace {
    ($($arg:tt)*) => {
        if $crate::trace::on() {
            eprintln!("bae-aex-runner trace: {}", format_args!($($arg)*));
        }
    };
}
pub(crate) use trace;

/// A world as the plug-in sees it: size, row bytes, pixel format, flags,
/// origin and whether it has pixels.
pub(crate) fn world(w: *const ae::PF_EffectWorld) -> String {
    // SAFETY: the host's or the plug-in's world, or null.
    let Some(w) = (unsafe { w.as_ref() }) else {
        return "none".into();
    };
    let format = match world_format(w) {
        ARGB128 => "argb128",
        ARGB64 => "argb64",
        _ => "argb32",
    };
    format!(
        "{}x{} rowbytes={} {format} flags={:#x} origin={},{} data={}",
        w.width,
        w.height,
        w.rowbytes,
        w.world_flags,
        w.origin_x,
        w.origin_y,
        if w.data.is_null() { "null" } else { "set" }
    )
}

/// A rect as `[left,top,right,bottom]`, or `all` for null.
pub(crate) fn rect(r: *const ae::PF_Rect) -> String {
    // SAFETY: the plug-in's rect, or null.
    match unsafe { r.as_ref() } {
        Some(r) => format!("[{},{},{},{}]", r.left, r.top, r.right, r.bottom),
        None => "all".into(),
    }
}

/// Each channel's minimum, maximum and mean (ARGB, 0–1; float worlds as
/// they are) over `w`, sampled to at most 65536 pixels, and the share of
/// the samples that are opaque white.
pub(crate) fn pixels(w: *const ae::PF_EffectWorld) -> String {
    // SAFETY: the host's or the plug-in's world, or null.
    let Some(w) = (unsafe { w.as_ref() }) else {
        return "none".into();
    };
    if w.data.is_null() || w.width <= 0 || w.height <= 0 {
        return "empty".into();
    }
    let step = ((f64::from(w.width) * f64::from(w.height) / 65536.0)
        .sqrt()
        .ceil() as i32)
        .max(1);
    let (mut lo, mut hi, mut sum) = ([f32::MAX; 4], [f32::MIN; 4], [0.0f64; 4]);
    let (mut count, mut white) = (0u32, 0u32);
    for y in (0..w.height).step_by(step as usize) {
        for x in (0..w.width).step_by(step as usize) {
            // SAFETY: (x, y) is inside the world.
            let p = unsafe { load_pixel(w, x, y) };
            for k in 0..4 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
                sum[k] += f64::from(p[k]);
            }
            count += 1;
            if p.iter().all(|v| *v >= 0.999) {
                white += 1;
            }
        }
    }
    let n = f64::from(count);
    let channel = |k: usize| format!("{:.3}/{:.3}/{:.3}", lo[k], hi[k], sum[k] / n);
    format!(
        "A={} R={} G={} B={} (min/max/mean) opaque_white={:.1}%",
        channel(0),
        channel(1),
        channel(2),
        channel(3),
        f64::from(white) / n * 100.0
    )
}

/// The in_data fields that change what a plug-in renders.
pub(crate) fn in_data(d: &ae::PF_InData) -> String {
    format!(
        "time={}/{} step={} quality={} in_flags={:#x} downsample={}/{},{}/{} par={}/{} size={}x{} extent=[{},{},{},{}] global={:?} sequence={:?} frame={:?} ref={:?}",
        d.current_time,
        d.time_scale,
        d.time_step,
        d.quality,
        d.in_flags,
        d.downsample_x.num,
        d.downsample_x.den,
        d.downsample_y.num,
        d.downsample_y.den,
        d.pixel_aspect_ratio.num,
        d.pixel_aspect_ratio.den,
        d.width,
        d.height,
        d.extent_hint.left,
        d.extent_hint.top,
        d.extent_hint.right,
        d.extent_hint.bottom,
        d.global_data,
        d.sequence_data,
        d.frame_data,
        d.effect_ref,
    )
}

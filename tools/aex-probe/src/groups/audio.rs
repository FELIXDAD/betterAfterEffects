//! What a layer sounds like (`checkout_layer_audio`): a wave file whose left
//! channel counts its own samples, so that each answer says which samples it is of.

// All of it is calls through the host's pointers.
#![allow(unsafe_op_in_unsafe_fn)]

use std::ptr::null_mut;

use after_effects_sys as ae;

use crate::Moment;

/// Of the wave: rate, bytes a sample, channels, kind (0 unsigned, 1 signed, 2 float).
type Kind = (u32, i32, i32, i32);
const KINDS: [Kind; 7] = [
    (44_100, 2, 2, 1),
    (44_100, 2, 1, 1),
    (22_050, 1, 1, 0),
    (22_050, 1, 1, 1),
    (48_000, 4, 2, 2),
    (48_000, 2, 2, 1),
    (11_025, 4, 1, 2),
];

pub fn ask(m: &mut Moment<'_>) {
    if !m.renders() || !matches!(m.case, Some(180..=189 | 193..=199)) {
        return;
    }
    // SAFETY: the host's callbacks.
    unsafe {
        let (now, step, scale) = (m.i.current_time, m.i.time_step, m.i.time_scale);
        let one = KINDS[0];
        for (at, start, long, scale) in [
            (
                "two frames before, five long",
                now - 2 * step,
                5 * step,
                scale,
            ),
            ("now, one long", now, step, scale),
            ("0, 2000 of 30000", 0, 2000, 30_000),
            (
                "a second before 0, two long",
                -(scale as i32),
                2 * scale as i32,
                scale,
            ),
            (
                "from 2.9 s, half a second",
                29 * scale as i32 / 10,
                scale as i32 / 2,
                scale,
            ),
            ("far beyond, a frame", 100 * scale as i32, step, scale),
            ("now, nothing", now, 0, scale),
        ] {
            one_of(m, 2, at, start, long, scale, one);
        }
        for kind in KINDS {
            one_of(m, 2, "0.1 s from now", now, scale as i32 / 10, scale, kind);
        }
        one_of(m, 0, "the layer itself", now, scale as i32 / 10, scale, one);
    }
}

/// Far more than anything sounds, the least first: what it says, not what it sounds like.
pub fn hours(m: &mut Moment<'_>) {
    if !m.renders() || m.case != Some(180) || m.i.current_time != 0 {
        return;
    }
    let small: Kind = (11_025, 1, 1, 1);
    // SAFETY: the host's callbacks.
    unsafe {
        let (song, float): (Kind, Kind) = ((44_100, 2, 2, 1), (48_000, 4, 2, 2));
        one_of(m, 2, "less than nothing", 0, -10, 30, small);
        one_of(m, 2, "a minute", 0, 60, 1, song);
        one_of(m, 2, "twenty minutes", 0, 1200, 1, small);
        one_of(m, 2, "four minutes", 0, 240, 1, song);
        one_of(m, 2, "four minutes", 0, 240, 1, float);
        one_of(m, 2, "forty minutes", 0, 2400, 1, small);
        one_of(m, 2, "fifty minutes", 0, 3000, 1, small);
        one_of(m, 2, "ten minutes", 0, 600, 1, song);
    }
}

unsafe fn one_of(
    m: &mut Moment<'_>,
    index: i32,
    at: &str,
    start: i32,
    long: i32,
    scale: u32,
    kind: Kind,
) {
    let (rate, bytes, channels, signed) = kind;
    let at = format!("{index} {at}, {rate} Hz {bytes} bytes {channels} channels kind {signed}");
    let me = m.i.effect_ref;
    let (Some(out), Some(get), Some(back)) = (
        m.i.inter.checkout_layer_audio,
        m.i.inter.get_audio_data,
        m.i.inter.checkin_layer_audio,
    ) else {
        return;
    };
    let mut audio: ae::PF_LayerAudio = null_mut();
    crate::log::at(&format!("audio {at} {}", m.condition()));
    let err = out(
        me,
        index,
        start,
        long,
        scale,
        rate << 16,
        bytes,
        channels,
        signed,
        &mut audio,
    );
    m.note(
        "audio.checkout",
        &at,
        err,
        if audio.is_null() { "null" } else { "given" },
    );
    if err != 0 || audio.is_null() {
        return;
    }
    let mut data = null_mut();
    let (mut n, mut r, mut b, mut c, mut s) = (-1, 0, -1, -1, -1);
    let err = get(me, audio, &mut data, &mut n, &mut r, &mut b, &mut c, &mut s);
    m.note(
        "audio.data",
        &at,
        err,
        format!(
            "{n} samples {} Hz {b} bytes {c} channels kind {s} {}",
            f64::from(r) / 65536.0,
            if data.is_null() { "null" } else { "given" }
        ),
    );
    if !data.is_null() && n > 0 && n < 1_000_000 {
        let of = |frame: i32, channel: i32| -> f64 {
            let i = (frame * c + channel) as usize;
            match (b, s) {
                (1, 0) => f64::from(*data.cast::<u8>().add(i)),
                (1, _) => f64::from(*data.cast::<i8>().add(i)),
                (2, 0) => f64::from(*data.cast::<u16>().add(i)),
                (2, _) => f64::from(*data.cast::<i16>().add(i)),
                _ => f64::from(*data.cast::<f32>().add(i)) * 32768.0,
            }
        };
        let text = |frames: &[i32]| {
            let each = frames.iter().filter(|f| (0..n).contains(*f));
            each.map(|f| {
                (0..c)
                    .map(|c| format!("{:.2}", of(*f, c)))
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .collect::<Vec<_>>()
            .join(" ")
        };
        let quiet = if signed == 0 && b == 1 { 128.0 } else { 0.0 };
        let first = (0..n).find(|f| (0..c).any(|c| of(*f, c) != quiet));
        let last = (0..n).rev().find(|f| (0..c).any(|c| of(*f, c) != quiet));
        m.note(
            "audio.samples",
            &at,
            0,
            format!(
                "heard {first:?} to {last:?}; {} … {} … {}",
                text(&[0, 1, 2, 3, 4, 5]),
                text(&[n / 2, n / 2 + 1]),
                text(&[n - 3, n - 2, n - 1])
            ),
        );
        if let Some(first) = first {
            m.note(
                "audio.samples",
                &format!("{at}, where it is heard"),
                0,
                text(&[first, first + 1, first + 2, first + 3]),
            );
        }
    }
    let err = back(me, audio);
    m.note("audio.checkin", &at, err, "");
}

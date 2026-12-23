//! What a layer sounds like, for effects that draw it: PF_CHECKOUT_LAYER_AUDIO,
//! PF_GET_AUDIO_DATA and PF_CHECKIN_LAYER_AUDIO. BAE reads the sound; the plug-in gets
//! it in the form it asks for, as AE 26.2.1 gives it (asked with a plug-in of our
//! own: a wave that counts its samples).

use std::ffi::c_void;

use after_effects_sys as ae;
use bae_aex_host::ipc::SoundAsk;

use super::{Call, FrameCall};

/// A sound handed out: its samples in the plug-in's form.
struct Handed {
    data: Vec<u8>,
    samples: i32,
    rate: ae::PF_UFixed,
    bytes: ae::A_long,
    channels: ae::A_long,
    kind: ae::A_long,
}

/// The forms of a sample (PF_UNSIGNED_PCM, PF_SIGNED_PCM, PF_SIGNED_FLOAT).
const UNSIGNED: ae::A_long = 0;
const FLOAT: ae::A_long = 2;

fn refused(error: i64) -> ae::PF_Err {
    crate::gaps::refused(error as ae::PF_Err)
}

/// `count` samples of `pcm` as the plug-in wants them: it is stereo at its rate, -1 to
/// 1, and may be shorter (silence after it). AE (26.2.1) goes by whole 16-bit
/// samples: both sides are cut to them, their mean and its upper 8 bits too.
fn form(pcm: &[f32], count: usize, bytes: i32, channels: i32, kind: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(count * (bytes * channels) as usize);
    let whole = |v: f32| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i32;
    for i in 0..count {
        let [left, right] = [0, 1].map(|c| pcm.get(i * 2 + c).copied().unwrap_or(0.0));
        if bytes == 4 {
            let both = [left, right];
            let mono = [(left + right) / 2.0];
            let values = if channels == 1 { &mono[..] } else { &both[..] };
            out.extend(values.iter().flat_map(|v| v.to_ne_bytes()));
            continue;
        }
        let both = [whole(left), whole(right)];
        let mono = [(both[0] + both[1]) / 2];
        for &v in if channels == 1 { &mono[..] } else { &both[..] } {
            match (bytes, kind) {
                (2, UNSIGNED) => out.extend(((v + 32768) as u16).to_ne_bytes()),
                (2, _) => out.extend((v as i16).to_ne_bytes()),
                (_, UNSIGNED) => out.push((v / 256 + 128) as u8),
                _ => out.extend(((v / 256) as i8).to_ne_bytes()),
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "C" fn checkout(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    start: ae::A_long,
    duration: ae::A_long,
    scale: ae::A_u_long,
    rate: ae::PF_UFixed,
    bytes: ae::A_long,
    channels: ae::A_long,
    kind: ae::A_long,
    audio: *mut ae::PF_LayerAudio,
) -> ae::PF_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { audio.as_mut() }) else {
        return refused(ae::PF_Err_BAD_CALLBACK_PARAM as i64);
    };
    *out = std::ptr::null_mut();
    // SAFETY: `effect_ref` is this command's `Call`.
    let call: &mut Call = unsafe { &mut *effect_ref.cast::<Call>() };
    let Some(frame): Option<&mut FrameCall> = call.frame.as_mut() else {
        return super::unsupported(call, "a layer's sound outside a frame");
    };
    let Some(def) = usize::try_from(index).ok().and_then(|i| frame.defs.get(i)) else {
        return refused(ae::PF_Err_INVALID_INDEX as i64);
    };
    let forms = [1, 2, 4].contains(&bytes) && [1, 2].contains(&channels) && scale > 0;
    if def.param_type != ae::PF_Param_LAYER || !forms || (bytes == 4) != (kind == FLOAT) {
        return refused(ae::PF_Err_BAD_CALLBACK_PARAM as i64);
    }
    let ask = SoundAsk {
        param: index as u32,
        start: i64::from(start),
        duration: i64::from(duration.max(0)),
        scale: scale as u32,
        rate: (rate as u32) >> 16,
    };
    let there = frame.sounds.iter().position(|s| s.ask == ask);
    if let Some(i) = there {
        frame.heard[i] = true;
    }
    let there = there.map(|i| &frame.sounds[i]);
    let (pcm, samples) = there.map_or((&[][..], ask.samples()), |s| (&s.pcm.0, s.samples));
    let handed = Handed {
        data: form(pcm, samples.max(0) as usize, bytes, channels, kind),
        samples: samples as i32,
        rate: rate.min(i32::MAX as ae::PF_UFixed),
        bytes,
        channels,
        // (AE does not say that it is float.)
        kind: if kind == FLOAT { UNSIGNED } else { kind },
    };
    if there.is_none() && !frame.sounds_wanted.contains(&ask) {
        // Silence for now: BAE reads it and the frame is drawn again.
        frame.sounds_wanted.push(ask);
    }
    *out = Box::into_raw(Box::new(handed)).cast();
    ae::PF_Err_NONE as ae::PF_Err
}

pub(super) unsafe extern "C" fn data(
    _: ae::PF_ProgPtr,
    audio: ae::PF_LayerAudio,
    data: *mut ae::PF_SndSamplePtr,
    samples: *mut ae::A_long,
    rate: *mut ae::PF_UFixed,
    bytes: *mut ae::A_long,
    channels: *mut ae::A_long,
    kind: *mut ae::A_long,
) -> ae::PF_Err {
    // SAFETY: a sound `checkout` gave; out values or null.
    unsafe {
        let Some(a) = audio.cast::<Handed>().as_ref() else {
            return refused(ae::PF_Err_BAD_CALLBACK_PARAM as i64);
        };
        if let Some(out) = data.as_mut() {
            *out = if a.data.is_empty() {
                std::ptr::null_mut()
            } else {
                a.data.as_ptr().cast_mut().cast::<c_void>()
            };
        }
        for (out, v) in [
            (samples, a.samples),
            (bytes, a.bytes),
            (channels, a.channels),
            (kind, a.kind),
        ] {
            if let Some(out) = out.as_mut() {
                *out = v as ae::A_long;
            }
        }
        if let Some(out) = rate.as_mut() {
            *out = a.rate;
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

pub(super) unsafe extern "C" fn checkin(_: ae::PF_ProgPtr, audio: ae::PF_LayerAudio) -> ae::PF_Err {
    if audio.is_null() {
        return refused(ae::PF_Err_BAD_CALLBACK_PARAM as i64);
    }
    // SAFETY: a sound `checkout` gave, given back once.
    drop(unsafe { Box::from_raw(audio.cast::<Handed>()) });
    ae::PF_Err_NONE as ae::PF_Err
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AE 26.2.1's own answers: two samples that count 2640 and 2641 on the left and
    /// 176 on the right, in every form.
    #[test]
    fn samples_are_in_the_form_asked_for() {
        let ask = SoundAsk {
            param: 2,
            start: 0,
            duration: 3,
            scale: 44_100,
            rate: 44_100,
        };
        assert_eq!(ask.samples(), 3);
        let v = |n: i32| n as f32 / 32768.0;
        let pcm = [v(2640), v(176), v(2641), v(176)];
        let words = |b: Vec<u8>| -> Vec<i16> {
            let (each, _) = b.as_chunks::<2>();
            each.iter().map(|c| i16::from_ne_bytes(*c)).collect()
        };
        assert_eq!(words(form(&pcm, 3, 2, 2, 1)), [2640, 176, 2641, 176, 0, 0]);
        assert_eq!(words(form(&pcm, 3, 2, 1, 1)), [1408, 1408, 0]);
        assert_eq!(form(&pcm, 3, 1, 1, 0), [133, 133, 128]);
        assert_eq!(form(&pcm, 3, 1, 1, 1), [5, 5, 0]);
        let low = [v(-6179), v(88)];
        assert_eq!(words(form(&low, 3, 2, 1, 1))[0], -3045);
        // Half a frame of 11025 Hz is cut: 1102 samples of 1102.5.
        let half = SoundAsk {
            duration: 10,
            scale: 100,
            rate: 11_025,
            ..ask
        };
        assert_eq!(half.samples(), 1102);
    }
}

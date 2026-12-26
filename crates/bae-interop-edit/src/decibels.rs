//! Volumes: files have amplitudes, After Effects and BAE dB.

use bae_model::Time;

use crate::timeline::{Interp, Key, Param, Value};

pub(crate) fn to_decibels(amplitude: f64) -> f64 {
    // AE's lowest.
    if amplitude <= 0.0 {
        return -192.0;
    }
    (20.0 * amplitude.log10()).max(-192.0)
}

/// Amplitudes (`most`: that of the value 1) in dB. Between keys Premiere
/// goes evenly in amplitude, so keys are added where dB would go elsewhere.
pub(crate) fn decibels(p: Param, most: f64) -> Param {
    let db = |v: &Value| to_decibels(v.number().unwrap_or(0.0) * most);
    let mut keys: Vec<Key> = Vec::with_capacity(p.keys.len());
    for k in &p.keys {
        if let Some(before) = keys.last()
            && before.interp_out != Interp::Hold
            && let Some(from) = p.keys.iter().rev().find(|b| b.time < k.time)
        {
            let ends = [from, k].map(|k| (k.time.0 as f64, k.value.number().unwrap_or(0.0)));
            let mut added = Vec::new();
            between(ends[0], ends[1], most, 0, &mut added);
            keys.extend(added);
        }
        let mut key = Key::linear(k.time, Value::Number(db(&k.value)));
        key.interp_out = match k.interp_out {
            Interp::Hold => Interp::Hold,
            _ => Interp::Linear,
        };
        keys.push(key);
    }
    Param {
        value: p.value.as_ref().map(|v| Value::Number(db(v))),
        keys,
    }
}

/// Keys between two so that dB stay within a quarter of one.
fn between(a: (f64, f64), b: (f64, f64), most: f64, depth: usize, out: &mut Vec<Key>) {
    let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let [from, to, real] = [a.1, b.1, middle.1].map(|v| to_decibels(v * most));
    if depth >= 5 || ((from + to) / 2.0 - real).abs() < 0.25 {
        return;
    }
    between(a, middle, most, depth + 1, out);
    let at = Time(middle.0.round() as i64);
    out.push(Key {
        added: true,
        ..Key::linear(at, Value::Number(real))
    });
    between(middle, b, most, depth + 1, out);
}

/// dB as amplitudes, 1 for 0 dB: the other way round, with a key where a
/// straight line of amplitudes would be off (`frame`: no closer than that).
pub(crate) fn amplitudes(p: &Param, frame: Time) -> Param {
    let of = |db: f64| {
        if db <= -192.0 {
            0.0
        } else {
            10f64.powf(db / 20.0)
        }
    };
    let number = |v: &Value| v.number().unwrap_or(0.0);
    let mut keys: Vec<Key> = Vec::with_capacity(p.keys.len());
    for (i, k) in p.keys.iter().enumerate() {
        if let Some(before) = i.checked_sub(1).and_then(|i| p.keys.get(i))
            && before.interp_out != Interp::Hold
        {
            // Within a quarter of a dB: a step of 2.4 dB at most.
            let (from, to) = (number(&before.value), number(&k.value));
            let long = (k.time - before.time).0;
            let steps = ((to - from).abs() / 2.4).ceil().min(64.0) as i64;
            let steps = steps.min(long / frame.0.max(1)).max(1);
            for step in 1..steps {
                let part = step as f64 / steps as f64;
                let at = Time(before.time.0 + (long as f64 * part).round() as i64);
                let v = of(from + (to - from) * part);
                keys.push(Key::linear(at, Value::Number(v)));
            }
        }
        let mut key = Key::linear(k.time, Value::Number(of(number(&k.value))));
        if k.interp_out == Interp::Hold {
            key.interp_out = Interp::Hold;
        }
        keys.push(key);
    }
    Param {
        value: p.value.as_ref().map(|v| Value::Number(of(number(v)))),
        keys,
    }
}

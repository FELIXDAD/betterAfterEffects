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
    out.push(Key::linear(
        Time(middle.0.round() as i64),
        Value::Number(real),
    ));
    between(middle, b, most, depth + 1, out);
}

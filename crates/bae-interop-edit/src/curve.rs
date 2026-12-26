//! Keys as a curve: what a parameter is between them, and several of them
//! made into one (a clip's opacity and its dissolve, a scale's two sides, a
//! clip's and its track's volume).

use bae_model::Time;

use crate::timeline::{Interp, Key, Param, Value};

/// The number at `t`, `usual` for the application's default.
pub(crate) fn sample(p: &Param, t: Time, usual: f64) -> f64 {
    let number = |v: &Value| v.number().unwrap_or(usual);
    let Some(first) = p.keys.first() else {
        return p.value.as_ref().map_or(usual, number);
    };
    let after = p.keys.partition_point(|k| k.time <= t);
    if after == 0 {
        return number(&first.value);
    }
    let from = &p.keys[after - 1];
    let Some(to) = p.keys.get(after) else {
        return number(&from.value);
    };
    let (a, b) = (number(&from.value), number(&to.value));
    if from.interp_out == Interp::Hold {
        return a;
    }
    let long = (to.time - from.time).as_seconds();
    let at = (t - from.time).as_seconds() / long;
    if from.interp_out == Interp::Linear && to.interp_in == Interp::Linear {
        return a + (b - a) * at;
    }
    let even = (b - a) / long;
    let side = |k: &Key, interp: Interp, out: bool| {
        let e = if out { k.ease_out } else { k.ease_in };
        match interp {
            Interp::Bezier => (e.influence, e.speed * e.influence * long),
            _ => (1.0 / 6.0, even * long / 6.0),
        }
    };
    let (x1, y1) = side(from, from.interp_out, true);
    let (x2, y2) = side(to, to.interp_in, false);
    let u = solve(x1, 1.0 - x2, at);
    bezier([a, a + y1, b - y2, b], u)
}

fn bezier(p: [f64; 4], u: f64) -> f64 {
    let v = 1.0 - u;
    v * v * v * p[0] + 3.0 * v * v * u * p[1] + 3.0 * v * u * u * p[2] + u * u * u * p[3]
}

/// Where the curve with handles at `x1` and `x2` is at `x` (it only goes
/// forward).
fn solve(x1: f64, x2: f64, x: f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let u = (low + high) / 2.0;
        if bezier([0.0, x1, x2, 1.0], u) < x {
            low = u;
        } else {
            high = u;
        }
    }
    (low + high) / 2.0
}

/// One parameter that `join`s the numbers of several (`usual`: their
/// defaults). Their keys stay as they are when one alone has any and the
/// others only shift or scale it; else there is a key every `frame` where any
/// of them changes.
pub(crate) fn joined<const N: usize>(
    parts: [&Param; N],
    usual: [f64; N],
    frame: Time,
    join: impl Fn([f64; N]) -> f64,
) -> Param {
    let still = |i: usize| sample(parts[i], Time::ZERO, usual[i]);
    let keyed: Vec<usize> = (0..N).filter(|i| parts[*i].keys.len() > 1).collect();
    let all = |t: Time| std::array::from_fn(|i| sample(parts[i], t, usual[i]));
    match keyed[..] {
        [] => Param::of(Value::Number(join(std::array::from_fn(still)))),
        [only] => {
            // `join` is a sum or a product: its rate is that of a step of one.
            let at = |v: f64| {
                let mut all: [f64; N] = std::array::from_fn(still);
                all[only] = v;
                join(all)
            };
            let rate = at(1.0) - at(0.0);
            let number = |v: &Value| Value::Number(at(v.number().unwrap_or(usual[only])));
            parts[only].clone().map(rate, number)
        }
        _ => {
            let keys = || keyed.iter().flat_map(|i| &parts[*i].keys);
            let (first, last) = keys().fold((Time::MAX, Time::MIN), |(a, b), k| {
                (a.min(k.time), b.max(k.time))
            });
            let linear =
                keys().all(|k| k.interp_in == Interp::Linear && k.interp_out == Interp::Linear);
            let mut times: Vec<Time> = keys().map(|k| k.time).collect();
            // A sum of straight lines bends only at their keys.
            if !linear || !is_sum(&join) {
                let mut t = first;
                while t < last && frame > Time::ZERO {
                    times.push(t);
                    t = t + frame;
                }
            }
            times.sort();
            times.dedup();
            let key = |t: Time| Key::linear(t, Value::Number(join(all(t))));
            Param {
                value: None,
                keys: times.into_iter().map(key).collect(),
            }
        }
    }
}

fn is_sum<const N: usize>(join: &impl Fn([f64; N]) -> f64) -> bool {
    (join([2.0; N]) - 2.0 * join([1.0; N])).abs() < 1e-9
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Ease;

    fn key(seconds: f64, v: f64) -> Key {
        Key::linear(Time::from_seconds(seconds), Value::Number(v))
    }

    fn keyed(keys: Vec<Key>) -> Param {
        Param { value: None, keys }
    }

    #[test]
    fn between_keys() {
        let line = keyed(vec![key(1.0, 0.0), key(3.0, 10.0)]);
        for (t, v) in [(0.0, 0.0), (1.0, 0.0), (2.0, 5.0), (3.0, 10.0), (9.0, 10.0)] {
            assert!((sample(&line, Time::from_seconds(t), 0.0) - v).abs() < 1e-9);
        }
        let mut hold = line.clone();
        hold.keys[0].interp_out = Interp::Hold;
        assert_eq!(sample(&hold, Time::from_seconds(2.9), 0.0), 0.0);
        // Slow at both ends: half way in the middle, behind before it.
        let mut eased = line;
        for k in &mut eased.keys {
            (k.interp_in, k.interp_out) = (Interp::Bezier, Interp::Bezier);
            (k.ease_in, k.ease_out) = (
                Ease {
                    speed: 0.0,
                    influence: 1.0 / 3.0,
                },
                Ease {
                    speed: 0.0,
                    influence: 1.0 / 3.0,
                },
            );
        }
        assert!((sample(&eased, Time::from_seconds(2.0), 0.0) - 5.0).abs() < 1e-6);
        // A cubic with even handles is 3u² − 2u³.
        assert!((sample(&eased, Time::from_seconds(1.5), 0.0) - 10.0 * 0.15625).abs() < 1e-6);
        assert_eq!(sample(&Param::default(), Time::ZERO, 100.0), 100.0);
    }

    #[test]
    fn joined_keys() {
        let frame = Time::from_seconds(0.5);
        let line = keyed(vec![key(0.0, 0.0), key(2.0, 100.0)]);
        let half = Param::of(Value::Number(50.0));
        let product = |[a, b]: [f64; 2]| a * b / 100.0;
        // One with keys: they stay.
        let one = joined([&line, &half], [100.0; 2], frame, product);
        assert_eq!(one.keys.len(), 2);
        assert_eq!(one.keys[1].value, Value::Number(50.0));
        // Two: a parabola, a key a frame.
        let two = joined([&line, &line], [100.0; 2], frame, product);
        assert_eq!(two.keys.len(), 5);
        assert_eq!(two.keys[2].value, Value::Number(25.0));
        // A sum of lines has their keys only.
        let later = keyed(vec![key(1.0, 0.0), key(3.0, 100.0)]);
        let sum = joined([&line, &later], [0.0; 2], frame, |[a, b]| a + b);
        assert_eq!(sum.keys.len(), 4);
        assert_eq!(sum.keys[2].value, Value::Number(150.0));
    }
}

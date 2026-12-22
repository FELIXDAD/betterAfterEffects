//! Text animator selectors (AE-TXT-069..076): what one selector gives one unit
//! (character, word or line), and how an animator's selectors combine. Shared
//! by `bae-text`, which applies them to shaped characters, and the evaluator,
//! which runs Expression Selectors once per unit with `selectorValue`.

use bae_model::Value;

use crate::EvaluatedPrim;
use crate::expr::fast::hash;

fn token<'a>(s: &'a EvaluatedPrim, attr: &str, default: &'a str) -> &'a str {
    s.get(attr).and_then(Value::as_str).unwrap_or(default)
}

/// `range`, `wiggly` or `expression`.
pub fn selector_type(s: &EvaluatedPrim) -> &str {
    token(s, "selector_type", "range")
}

/// What the selector counts: `characters`, `characters_excluding_spaces`,
/// `words` or `lines`.
pub fn based_on(s: &EvaluatedPrim) -> &str {
    token(s, "based_on", "characters")
}

/// The selector's Mode; AE's defaults are Add for Range and Intersect for
/// Wiggly and Expression selectors.
pub fn mode(s: &EvaluatedPrim) -> &str {
    let default = if selector_type(s) == "range" {
        "add"
    } else {
        "intersect"
    };
    token(s, "mode", default)
}

/// The value the stack starts from when `mode` is the first selector's.
pub fn initial(mode: &str) -> f64 {
    match mode {
        "subtract" | "intersect" | "min" => 1.0,
        _ => 0.0,
    }
}

/// `v` combined with the next selector's value `s` (AE-TXT-069).
pub fn combine(mode: &str, v: [f64; 3], s: [f64; 3]) -> [f64; 3] {
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = match mode {
            "subtract" => v[i] - s[i],
            "intersect" => v[i] * s[i],
            "min" => v[i].min(s[i]),
            "max" => v[i].max(s[i]),
            "difference" => (v[i] - s[i]).abs(),
            _ => v[i] + s[i],
        }
        .clamp(-1.0, 1.0);
    }
    out
}

/// Which selector of a text layer: its animator among the layer's and it
/// among the animator's, from 0.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    pub animator: usize,
    pub selector: usize,
}

/// The value the selector at `place` has for each of `count` units, Amount
/// applied, in [-1, 1] per component; `None` for what BAE does not evaluate
/// (an unknown Range shape).
pub fn unit_values(s: &EvaluatedPrim, place: Place, count: usize) -> Option<Vec<[f64; 3]>> {
    match selector_type(s) {
        "wiggly" => Some((0..count).map(|i| wiggly(s, i)).collect()),
        "expression" => {
            let Some(Value::FloatList(v)) = s.get("values") else {
                return Some(vec![[1.0; 3]; count]);
            };
            let Some(last) = (v.len() / 3).checked_sub(1) else {
                return Some(vec![[1.0; 3]; count]);
            };
            Some(
                (0..count)
                    .map(|i| {
                        let k = i.min(last) * 3;
                        [v[k], v[k + 1], v[k + 2]]
                    })
                    .collect(),
            )
        }
        _ => range(s, place, count).map(|w| w.into_iter().map(|w| [w; 3]).collect()),
    }
}

/// Range Selector (AE-TXT-070, 072–074): Start / End / Offset over the units,
/// the Shape, Ease High / Low, Smoothness (Square), Amount, in a random unit
/// order with Randomize Order.
fn range(s: &EvaluatedPrim, place: Place, count: usize) -> Option<Vec<f64>> {
    let shape = token(s, "shape", "square");
    if !matches!(
        shape,
        "square" | "ramp_up" | "ramp_down" | "triangle" | "round" | "smooth"
    ) {
        return None;
    }
    let factor = if token(s, "units", "percentage") == "index" {
        1.0
    } else {
        count as f64 / 100.0
    };
    let offset = s.f64("offset").unwrap_or(0.0);
    let start = (s.f64("start").unwrap_or(0.0) + offset) * factor;
    let end = (s.f64("end").unwrap_or(100.0) + offset) * factor;
    let (a, b) = (start.min(end), start.max(end));
    let amount = s.f64("amount").unwrap_or(100.0) / 100.0;
    let smooth = (s.f64("smoothness").unwrap_or(100.0) / 100.0).clamp(0.0, 1.0);
    let ease = Ease::new(
        s.f64("ease_low").unwrap_or(0.0) / 100.0,
        s.f64("ease_high").unwrap_or(0.0) / 100.0,
    );
    let span = b - a;
    let at = |i: f64| -> f64 {
        let c = i + 0.5;
        let u = if span > 0.0 {
            ((c - a) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let raw = match shape {
            "ramp_up" if span == 0.0 => f64::from(i >= b),
            "ramp_down" if span == 0.0 => f64::from(i < b),
            _ if span == 0.0 && shape != "square" => 0.0,
            "ramp_up" => u,
            "ramp_down" => 1.0 - u,
            "triangle" => {
                if u < 0.5 {
                    2.0 * u
                } else {
                    2.0 - 2.0 * u
                }
            }
            "round" => {
                let h = span / 2.0;
                let x = (c - a).clamp(0.0, span) - h;
                (1.0 - x * x / (h * h)).max(0.0).sqrt()
            }
            "smooth" => (1.0 + (std::f64::consts::PI + std::f64::consts::TAU * u).cos()) / 2.0,
            _ => ((i + 1.0).min(b) - i.max(a)).clamp(0.0, 1.0),
        };
        let v = ease.apply(raw);
        let v = if shape != "square" || smooth >= 1.0 {
            v
        } else {
            let threshold = 0.5 - smooth / 2.0;
            if v < threshold {
                0.0
            } else {
                ((v - threshold) / smooth.max(1e-8)).min(1.0)
            }
        };
        v * amount
    };
    let order = randomized_order(s, place, count);
    Some(
        (0..count)
            .map(|i| at(order.as_ref().map_or(i, |o| o[i]) as f64))
            .collect(),
    )
}

/// Where AE 26.2.1's random numbers start: for the Random Seeds 0 to 10000,
/// then for seed 0 of the first 32 animators' first 8 selectors (little
/// endian). Worked out from the orders AE drew for each (docs/spec/ae/text.md,
/// AE-TXT-074); how AE gets from one to the other is not known.
const RANDOM_STARTS: &[u8; 4 * (10_001 + 32 * 8)] = include_bytes!("random_order.bin");

/// Randomize Order (AE-TXT-074): the unit each one stands in for. AE draws a
/// number for each unit and puts the largest first, so one more unit joins
/// the others without moving them. Seed 0 is each selector's own by its
/// `place`; the layer does not matter.
fn randomized_order(s: &EvaluatedPrim, place: Place, count: usize) -> Option<Vec<usize>> {
    if s.get("randomize_order").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let seed = s.get("random_seed").and_then(Value::as_f64).unwrap_or(0.0);
    let seed = seed.round().clamp(0.0, 10_000.0) as usize;
    let at = match place {
        Place { animator, selector } if seed == 0 && animator < 32 && selector < 8 => {
            10_001 + animator * 8 + selector
        }
        // Not measured: any other order.
        Place { animator, selector } if seed == 0 => 1 + (animator * 8 + selector) % 10_000,
        _ => seed,
    };
    let starts = RANDOM_STARTS.as_chunks::<4>().0;
    let mut number = u32::from_le_bytes(starts[at]);
    let numbers: Vec<u32> = (0..count)
        .map(|_| {
            let n = number;
            number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            n
        })
        .collect();
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(numbers[i]));
    Some(order)
}

/// Ease High / Low (AE-TXT-073): the cubic Bézier (0,0) P1 P2 (1,1) read as
/// y at x = v.
struct Ease {
    p1: (f64, f64),
    p2: (f64, f64),
}

impl Ease {
    fn new(low: f64, high: f64) -> Self {
        let (low, high) = (low.clamp(-1.0, 1.0), high.clamp(-1.0, 1.0));
        Ease {
            p1: if low > 0.0 { (low, 0.0) } else { (0.0, -low) },
            p2: if high > 0.0 {
                (1.0 - high, 1.0)
            } else {
                (1.0, 1.0 + high)
            },
        }
    }

    fn apply(&self, v: f64) -> f64 {
        if self.p1 == (0.0, 0.0) && self.p2 == (1.0, 1.0) {
            return v;
        }
        let bez = |t: f64, a: f64, b: f64| {
            let m = 1.0 - t;
            3.0 * m * m * t * a + 3.0 * m * t * t * b + t * t * t
        };
        // x(t) is monotonic on [0, 1]: bisection.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if bez(mid, self.p1.0, self.p2.0) < v {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        bez((lo + hi) / 2.0, self.p1.1, self.p2.1)
    }
}

/// Wiggly Selector (AE-TXT-075): smooth noise over time (the `wiggle()`
/// generator), shared by all units as far as Correlation says, between Min
/// and Max Amount. `time` (seconds) is set by the evaluator.
fn wiggly(s: &EvaluatedPrim, i: usize) -> [f64; 3] {
    let f = |a: &str, d: f64| s.f64(a).unwrap_or(d);
    let time = f("time", 0.0);
    let rate = f("wiggles_per_second", 2.0);
    let correlation = (f("correlation", 50.0) / 100.0).clamp(0.0, 1.0);
    let (lo, hi) = (
        f("min_amount", -50.0) / 100.0,
        f("max_amount", 50.0) / 100.0,
    );
    let phase = time * rate + f("temporal_phase", 0.0) / 360.0;
    let spatial = f("spatial_phase", 0.0) / 360.0;
    let seed = s.get("random_seed").and_then(Value::as_f64).unwrap_or(0.0) as i64 as u32;
    let lock = s.get("lock_dimensions").and_then(Value::as_bool) == Some(true);
    let mut out = [0.0; 3];
    for (d, o) in out.iter_mut().enumerate() {
        let d = if lock { 0 } else { d as u32 };
        let shared = noise1(hash(seed, 1000 + d), phase);
        let own = noise1(hash(hash(seed, d), i as u32), phase + i as f64 * spatial);
        let w = (correlation * shared + (1.0 - correlation) * own).clamp(-1.0, 1.0);
        *o = (lo + (w + 1.0) / 2.0 * (hi - lo)).clamp(-1.0, 1.0);
    }
    out
}

fn is_line_break(c: char) -> bool {
    matches!(c, '\r' | '\n' | '\u{3}' | '\u{2028}' | '\u{2029}')
}

/// The unit of every character (Unicode scalar) of `text` when counted by
/// `based_on` (`None`: not counted, e.g. a line break), and how many units
/// there are. Lines are hard lines.
pub fn char_units(text: &str, based_on: &str) -> (Vec<Option<usize>>, usize) {
    let mut units = Vec::with_capacity(text.len());
    let mut count = 0usize;
    let mut line = 0usize;
    let mut in_word = false;
    for c in text.chars() {
        let brk = is_line_break(c);
        let space = !brk && c.is_whitespace();
        let unit = match based_on {
            "lines" => Some(line),
            "words" => {
                if !brk && !space && !in_word {
                    count += 1;
                }
                count.checked_sub(1).filter(|_| !brk)
            }
            "characters_excluding_spaces" if brk || space => None,
            _ if brk => None,
            _ => {
                count += 1;
                Some(count - 1)
            }
        };
        in_word = !brk && !space;
        if brk {
            line += 1;
        }
        units.push(unit);
    }
    if based_on == "lines" {
        count = line + 1;
    }
    (units, count)
}

/// How many units `text` has when counted by `based_on` (characters by
/// Unicode scalar, lines by hard line breaks).
pub fn unit_count(text: &str, based_on: &str) -> usize {
    char_units(text, based_on).1
}

/// 1-D gradient noise in [-1, 1] for the Wiggly Selector.
fn noise1(seed: u32, x: f64) -> f64 {
    let i = x.floor();
    let f = x - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let grad = |i: f64| (f64::from(hash(seed, i as i64 as u32)) / 4_294_967_296.0) * 2.0 - 1.0;
    let a = grad(i) * f;
    let b = grad(i + 1.0) * (f - 1.0);
    (a + (b - a) * u) * 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn selector(attrs: &[(&str, Value)]) -> EvaluatedPrim {
        EvaluatedPrim {
            path: bae_model::PrimPath::new("/s").unwrap(),
            prim_type: Some(bae_model::PrimType::TEXT_SELECTOR),
            attrs: Arc::new(
                attrs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect::<BTreeMap<_, _>>(),
            ),
            children: Arc::new([]),
        }
    }

    #[test]
    fn modes_combine_like_ae() {
        assert_eq!(combine("add", [0.5; 3], [0.75; 3]), [1.0; 3]);
        assert_eq!(combine("intersect", [0.5; 3], [0.5; 3]), [0.25; 3]);
        assert_eq!(combine("subtract", [1.0; 3], [0.25; 3]), [0.75; 3]);
        assert_eq!(combine("min", [0.5; 3], [0.25; 3]), [0.25; 3]);
        assert_eq!(combine("difference", [0.25; 3], [1.0; 3]), [0.75; 3]);
        assert_eq!(initial("intersect"), 1.0);
        assert_eq!(initial("add"), 0.0);
    }

    #[test]
    fn wiggly_stays_between_min_and_max_and_moves_in_time() {
        let at = |t: f64, lock: bool| {
            selector(&[
                ("selector_type", Value::Enum("wiggly".into())),
                ("time", Value::Float(t)),
                ("min_amount", Value::Float(-20.0)),
                ("max_amount", Value::Float(80.0)),
                ("lock_dimensions", Value::Bool(lock)),
            ])
        };
        let mut moved = false;
        for k in 0..40 {
            for i in 0..5 {
                let v = unit_values(&at(k as f64 * 0.1, false), Place::default(), 5).unwrap()[i];
                assert!(v.iter().all(|c| (-0.2..=0.8).contains(c)), "{v:?}");
                moved |= v != unit_values(&at(0.0, false), Place::default(), 5).unwrap()[i];
            }
        }
        assert!(moved);
        let locked = unit_values(&at(0.37, true), Place::default(), 5).unwrap()[2];
        assert!(locked[0] == locked[1] && locked[1] == locked[2]);
    }

    #[test]
    fn range_shapes_ease_and_random_order() {
        let shape = |name: &str, extra: &[(&str, Value)]| {
            let mut attrs = vec![("shape", Value::Enum(name.into()))];
            attrs.extend(extra.iter().cloned());
            range(&selector(&attrs), Place::default(), 4)
                .unwrap()
                .into_iter()
                .map(|v| (v * 1000.0).round() / 1000.0)
                .collect::<Vec<f64>>()
        };
        assert_eq!(shape("square", &[]), [1.0; 4]);
        assert_eq!(shape("ramp_up", &[]), [0.125, 0.375, 0.625, 0.875]);
        assert_eq!(shape("ramp_down", &[]), [0.875, 0.625, 0.375, 0.125]);
        assert_eq!(shape("triangle", &[]), [0.25, 0.75, 0.75, 0.25]);
        assert_eq!(shape("smooth", &[]), [0.146, 0.854, 0.854, 0.146]);
        assert_eq!(shape("round", &[]), [0.661, 0.968, 0.968, 0.661]);
        // Ease Low 100% changes slowly near unselected: below the linear
        // ramp, still rising; Ease High 100% slowly near selected: above it.
        let linear = shape("ramp_up", &[]);
        let eased = shape("ramp_up", &[("ease_low", Value::Float(100.0))]);
        assert!(eased.iter().zip(&linear).all(|(e, l)| e < l), "{eased:?}");
        assert!(eased.windows(2).all(|w| w[0] < w[1]), "{eased:?}");
        let high = shape("ramp_up", &[("ease_high", Value::Float(100.0))]);
        assert!(high.iter().zip(&linear).all(|(h, l)| h > l), "{high:?}");
        // Randomize Order: the same values, another order, the same every time.
        let random = |seed: f64| {
            shape(
                "ramp_up",
                &[
                    ("randomize_order", Value::Bool(true)),
                    ("random_seed", Value::Float(seed)),
                ],
            )
        };
        let r = random(3.0);
        let mut sorted = r.clone();
        sorted.sort_by(f64::total_cmp);
        assert_eq!(sorted, [0.125, 0.375, 0.625, 0.875]);
        assert_eq!(r, random(3.0));
        let spiral = selector(&[("shape", Value::Enum("spiral".into()))]);
        assert!(range(&spiral, Place::default(), 4).is_none());
    }

    /// Which unit each character got in AE 26.2.1, by Random Seed, number of
    /// characters, and for seed 0 the animator.
    #[test]
    fn randomize_order_is_after_effects() {
        let order = |seed: f64, animator: usize, count: usize| {
            let s = selector(&[
                ("randomize_order", Value::Bool(true)),
                ("random_seed", Value::Float(seed)),
            ]);
            let place = Place {
                animator,
                selector: 0,
            };
            randomized_order(&s, place, count).unwrap()
        };
        assert_eq!(order(0.0, 0, 3), [2, 0, 1]);
        assert_eq!(order(0.0, 0, 8), [5, 4, 2, 3, 7, 0, 6, 1]);
        let sixteen = [5, 4, 2, 9, 11, 3, 14, 7, 10, 0, 12, 15, 13, 8, 6, 1];
        assert_eq!(order(0.0, 0, 16), sixteen);
        assert_eq!(order(0.0, 1, 8), [4, 1, 6, 3, 2, 5, 7, 0]);
        // Other seeds are the same on every animator; fractions are rounded.
        assert_eq!(order(5.0, 1, 8), [3, 5, 1, 6, 2, 7, 0, 4]);
        assert_eq!(order(5.0, 0, 8), order(5.0, 1, 8));
        assert_eq!(order(39.0, 0, 8), [7, 4, 6, 2, 3, 0, 1, 5]);
        assert_eq!(order(4.6, 0, 8), order(5.0, 0, 8));
        assert_eq!(order(0.0, 40, 5).len(), 5);
    }

    #[test]
    fn units_are_counted_like_ae() {
        assert_eq!(unit_count("ab c\rde", "characters"), 6);
        assert_eq!(unit_count("ab c\rde", "characters_excluding_spaces"), 5);
        assert_eq!(unit_count("ab c\rde", "words"), 3);
        assert_eq!(unit_count("ab c\rde", "lines"), 2);
        let (units, n) = char_units("ab c\rde", "words");
        assert_eq!(n, 3);
        assert_eq!(
            units,
            [Some(0), Some(0), Some(0), Some(1), None, Some(2), Some(2)]
        );
    }
}

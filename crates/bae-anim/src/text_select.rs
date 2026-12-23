//! Text animator selectors (AE-TXT-069..076): what one selector gives one unit
//! (character, word or line), and how an animator's selectors combine. Shared
//! by `bae-text`, which applies them to shaped characters, and the evaluator,
//! which runs Expression Selectors once per unit with `selectorValue`.

use bae_model::Value;

use crate::EvaluatedPrim;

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
/// Wiggly Selectors. An Expression Selector has none: what it gives is the
/// selection, whatever the selectors above gave (AE 26.2; its expression reads
/// that as `selectorValue`).
pub fn mode(s: &EvaluatedPrim) -> &str {
    match selector_type(s) {
        "expression" => "replace",
        "wiggly" => token(s, "mode", "intersect"),
        _ => token(s, "mode", "add"),
    }
}

/// The selection of a unit the first selector (of `mode`) does not count.
pub fn initial(mode: &str) -> f64 {
    match mode {
        "subtract" | "intersect" | "min" | "replace" => 1.0,
        _ => 0.0,
    }
}

/// `above`, the selection by the selectors before (`None`: this is the
/// first), combined with the next one's value `s` (AE-TXT-069). The first
/// selector's value counts as it is, except in Subtract; each one after it
/// keeps the selection within ±1.
pub fn combine(mode: &str, above: Option<[f64; 3]>, s: [f64; 3]) -> [f64; 3] {
    // What a selector leaves: 1 − s, on the other side −1 − s.
    let rest = |s: f64| (if s < 0.0 { -1.0 } else { 1.0 }) - s;
    let Some(v) = above else {
        return if mode == "subtract" { s.map(rest) } else { s };
    };
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = match mode {
            "subtract" => v[i] * rest(s[i]),
            "intersect" => v[i] * s[i],
            "replace" => s[i],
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
/// applied, per component: 1 is fully selected (a Wiggly Selector goes a
/// little past it at times). `None` for what BAE does not evaluate (an
/// unknown Range shape).
pub fn unit_values(s: &EvaluatedPrim, place: Place, count: usize) -> Option<Vec<[f64; 3]>> {
    match selector_type(s) {
        "wiggly" => Some(wiggly(s, place, count)),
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
    let own = match shape {
        "round" => Some(Ease::new(-0.5, 0.5)),
        "smooth" => Some(Ease::new(0.5, 0.5)),
        _ => None,
    };
    let span = b - a;
    let at = |i: f64| -> f64 {
        let c = i + 0.5;
        let u = if span > 0.0 {
            ((c - a) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let raw = match shape {
            // Nothing between Start and End: a step at the units' middles.
            "ramp_up" if span == 0.0 => f64::from(c > b),
            "ramp_down" if span == 0.0 => f64::from(c <= b),
            _ if span == 0.0 && shape != "square" => 0.0,
            "ramp_up" => u,
            "ramp_down" => 1.0 - u,
            // Round and Smooth are the triangle with eases of their own.
            _ if shape != "square" => {
                let v = 1.0 - (2.0 * u - 1.0).abs();
                own.as_ref().map_or(v, |e| e.apply(v))
            }
            _ => ((i + 1.0).min(b) - i.max(a)).clamp(0.0, 1.0),
        };
        let v = if shape != "square" || smooth >= 1.0 {
            raw
        } else {
            let threshold = 0.5 - smooth / 2.0;
            if raw < threshold {
                0.0
            } else {
                ((raw - threshold) / smooth.max(1e-8)).min(1.0)
            }
        };
        ease.apply(v) * amount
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

/// Wiggly Selector (AE-TXT-075): AE's noise between Min and Max Amount.
/// `time` (the layer time, seconds) is set by the evaluator.
fn wiggly(s: &EvaluatedPrim, place: Place, count: usize) -> Vec<[f64; 3]> {
    let f = |a: &str, d: f64| s.f64(a).unwrap_or(d);
    let (lo, hi) = (
        f("min_amount", -100.0) / 100.0,
        f("max_amount", 100.0) / 100.0,
    );
    let (middle, half) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
    let lock = s.get("lock_dimensions").and_then(Value::as_bool) == Some(true);
    let selector = crate::wiggle::Selector {
        seconds: f("time", 0.0),
        per_second: f("wiggles_per_second", 2.0),
        correlation: f("correlation", 50.0),
        temporal_phase: f("temporal_phase", 0.0),
        spatial_phase: f("spatial_phase", 0.0),
        random_seed: s.get("random_seed").and_then(Value::as_f64).unwrap_or(0.0),
        place,
    };
    selector
        .units(count)
        .map(|n| if lock { [n[0]; 3] } else { n })
        .map(|n| n.map(|n| middle + half * n))
        .collect()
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

    /// Two Range Selectors with these Amounts, the first in Add, the second
    /// in each mode, and one alone (AE 26.2.1).
    #[test]
    fn modes_combine_like_ae() {
        let close = |v: [f64; 3], ae: f64| v.iter().all(|v| (v - ae).abs() < 1e-12);
        for (mode, above, s, ae) in [
            ("add", 0.8, 0.5, 1.0),
            ("add", -0.6, -0.6, -1.0),
            ("add", 0.5, -0.6, -0.1),
            ("subtract", 0.8, 0.8, 0.16),
            ("subtract", 0.8, -0.6, -0.32),
            ("subtract", -0.6, -0.6, 0.24),
            ("subtract", 0.5, 0.0, 0.5),
            ("intersect", 0.8, -0.6, -0.48),
            ("min", 0.8, 0.5, 0.5),
            ("min", -0.6, -1.0, -1.0),
            ("max", -0.6, -1.0, -0.6),
            ("max", 0.0, 0.8, 0.8),
            ("difference", 0.8, 0.5, 0.3),
            ("difference", 0.8, -0.6, 1.0),
        ] {
            let v = combine(mode, Some([above; 3]), [s; 3]);
            assert!(close(v, ae), "{above} {mode} {s}: {v:?}, AE {ae}");
        }
        for mode in ["add", "intersect", "min", "max", "difference"] {
            assert_eq!(combine(mode, None, [-0.6; 3]), [-0.6; 3], "{mode}");
        }
        for (s, ae) in [(0.8, 0.2), (-0.6, -0.4), (0.0, 1.0), (-1.0, 0.0)] {
            assert!(close(combine("subtract", None, [s; 3]), ae), "{s}");
        }
        // Only a second selector limits what a Wiggly Selector overshoots.
        assert_eq!(combine("add", None, [1.28; 3]), [1.28; 3]);
        assert_eq!(combine("add", Some([1.28; 3]), [0.0; 3]), [1.0; 3]);
        assert!(close(combine("intersect", Some([1.28; 3]), [0.5; 3]), 0.64));
    }

    /// A Wiggly Selector's x and y for one unit, as AE 26.2.1 moves a
    /// character by it (`sourceRectAtTime`), Max and Min Amount ±100 %.
    #[test]
    fn wiggly_values_are_aes() {
        let at = |attrs: &[(&str, f64)], place: (usize, usize), unit: usize| {
            let mut all = vec![
                ("selector_type", Value::Enum("wiggly".into())),
                ("min_amount", Value::Float(-100.0)),
                ("max_amount", Value::Float(100.0)),
            ];
            all.extend(attrs.iter().map(|(n, v)| (*n, Value::Float(*v))));
            let place = Place {
                animator: place.0,
                selector: place.1,
            };
            unit_values(&selector(&all), place, unit + 1).unwrap()[unit]
        };
        let still = ("wiggles_per_second", 0.0);
        for (attrs, place, unit, ae) in [
            // Two a second.
            (
                &[("random_seed", 1.0), ("time", 0.0)][..],
                (0, 0),
                0,
                [0.385461298, 0.225482188],
            ),
            (
                &[("random_seed", 1.0), ("time", 3.7)],
                (0, 0),
                0,
                [0.355023919, -0.592216144],
            ),
            (
                &[("random_seed", 1.0), ("time", 12.5)],
                (0, 0),
                0,
                [-0.103406227, -0.198994439],
            ),
            // The sixth character, Correlation 10 %, both phases.
            (
                &[
                    still,
                    ("random_seed", 1.0),
                    ("correlation", 10.0),
                    ("spatial_phase", 468.0),
                ],
                (0, 0),
                5,
                [0.118431263, -0.476217945],
            ),
            (
                &[still, ("random_seed", 10_000.0), ("temporal_phase", 1188.0)],
                (0, 0),
                0,
                [0.756420851, 0.074852623],
            ),
            // Seed 0 is each selector's own.
            (&[still], (0, 0), 0, [0.836054304, 0.527263529]),
            (&[still], (1, 2), 0, [1.041954576, 0.198747113]),
            (
                &[still, ("temporal_phase", 756.0)],
                (1, 2),
                0,
                [0.436538635, 0.218071625],
            ),
        ] {
            let v = at(attrs, place, unit);
            for (v, ae) in v.iter().zip(ae) {
                assert!((v - ae).abs() < 1e-7, "{attrs:?} {place:?}: {v} vs {ae}");
            }
        }
        // Min and Max Amount: the noise's ±1; Lock Dimensions: x for all.
        let v = |attrs: &[(&str, Value)]| {
            let mut all = vec![
                ("selector_type", Value::Enum("wiggly".into())),
                ("random_seed", Value::Float(1.0)),
                ("min_amount", Value::Float(-20.0)),
                ("max_amount", Value::Float(80.0)),
            ];
            all.extend(attrs.iter().cloned());
            unit_values(&selector(&all), Place::default(), 1).unwrap()[0]
        };
        assert!((v(&[])[0] - (0.3 + 0.5 * 0.385461298)).abs() < 1e-8);
        let locked = v(&[("lock_dimensions", Value::Bool(true))]);
        assert_eq!(locked, [v(&[])[0]; 3]);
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
        // Round and Smooth as AE 26.2.1 draws them (lines moved by 10000 px):
        // Start 0, End, Offset, Ease High and Low, and each of 5 lines.
        let numbers = |name: &str, [end, offset, high, low]: [f64; 4]| {
            let attrs = [
                ("shape", Value::Enum(name.into())),
                ("end", Value::Float(end)),
                ("offset", Value::Float(offset)),
                ("ease_high", Value::Float(high)),
                ("ease_low", Value::Float(low)),
            ];
            range(&selector(&attrs), Place::default(), 5).unwrap()
        };
        // Start and End the same: a step at the units' middles.
        let step = |name, offset| numbers(name, [0.0, offset, 0.0, 0.0]);
        assert_eq!(step("ramp_down", 9.0), [0.0; 5]);
        assert_eq!(step("ramp_down", 10.0), [1.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(step("ramp_up", 29.0), [0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(step("ramp_up", 31.0), [0.0, 0.0, 1.0, 1.0, 1.0]);
        for (name, at, want) in [
            (
                "smooth",
                [100.0, 0.0, 0.0, 0.0],
                [0.06450, 0.69114, 1.0, 0.69114, 0.06450],
            ),
            (
                "smooth",
                [50.0, 43.17342, 0.0, 0.0],
                [0.0, 0.0, 0.12921, 0.99239, 0.02418],
            ),
            (
                "smooth",
                [100.0, 7.0, -50.0, 100.0],
                [0.0, 0.0392, 0.54991, 0.32699, 0.00862],
            ),
            (
                "round",
                [100.0, 0.0, 0.0, 0.0],
                [0.55737, 0.89804, 1.0, 0.89804, 0.55737],
            ),
            (
                "round",
                [100.0, -60.71375, 0.0, 0.0],
                [0.89061, 0.53776, 0.0, 0.0, 0.0],
            ),
            (
                "round",
                [100.0, 7.0, 0.0, -25.0],
                [0.41673, 0.85421, 0.99038, 0.96702, 0.7746],
            ),
        ] {
            let got = numbers(name, at);
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() < 2e-5),
                "{name} {at:?}: {got:?}, AE {want:?}"
            );
        }
        // Ease Low 100% changes slowly near unselected: below the linear
        // ramp, still rising; Ease High 100% slowly near selected: above it.
        let linear = shape("ramp_up", &[]);
        let eased = shape("ramp_up", &[("ease_low", Value::Float(100.0))]);
        assert!(eased.iter().zip(&linear).all(|(e, l)| e < l), "{eased:?}");
        assert!(eased.windows(2).all(|w| w[0] < w[1]), "{eased:?}");
        let high = shape("ramp_up", &[("ease_high", Value::Float(100.0))]);
        assert!(high.iter().zip(&linear).all(|(h, l)| h > l), "{high:?}");
        // Smoothness comes before the ease (AE 26.2.1: a character 70 %
        // inside, Smoothness 50 %, Ease Low 100 %).
        let part = |inside: f64| {
            let attrs = [
                ("start", Value::Float(100.0 - inside)),
                ("smoothness", Value::Float(50.0)),
                ("ease_low", Value::Float(100.0)),
            ];
            range(&selector(&attrs), Place::default(), 1).unwrap()[0]
        };
        for (inside, ae) in [(80.0, 1.0), (70.0, 0.5537), (50.0, 0.1101), (30.0, 0.0035)] {
            assert!(
                (part(inside) - ae).abs() < 1e-3,
                "{inside}: {}",
                part(inside)
            );
        }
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

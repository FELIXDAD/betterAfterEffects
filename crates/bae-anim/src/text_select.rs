//! Text animator selectors (AE-TXT-069..076): what one selector gives one unit
//! (character, word or line), and how an animator's selectors combine. Shared
//! by `bae-text`, which applies them to shaped characters, and the evaluator,
//! which runs Expression Selectors once per unit with `selectorValue`.

use bae_model::Value;

use crate::EvaluatedPrim;
use crate::expr::fast::{hash, noise1};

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

/// The selector's value for unit `i` of `count`, Amount applied, in [-1, 1]
/// per component; `None` for what is not supported yet (Range shapes other
/// than Square).
pub fn unit_value(s: &EvaluatedPrim, i: usize, count: usize) -> Option<[f64; 3]> {
    match selector_type(s) {
        "wiggly" => Some(wiggly(s, i)),
        "expression" => {
            let Some(Value::FloatList(v)) = s.get("values") else {
                return Some([1.0; 3]);
            };
            let last = (v.len() / 3).checked_sub(1)?;
            let k = i.min(last) * 3;
            Some([v[k], v[k + 1], v[k + 2]])
        }
        _ => range(s, i, count).map(|w| [w; 3]),
    }
}

fn range(s: &EvaluatedPrim, i: usize, count: usize) -> Option<f64> {
    if token(s, "shape", "square") != "square" {
        return None;
    }
    let factor = if token(s, "units", "percentage") == "index" {
        1.0
    } else {
        count as f64 / 100.0
    };
    let offset = s.f64("offset").unwrap_or(0.0);
    let a = (s.f64("start").unwrap_or(0.0) + offset) * factor;
    let b = (s.f64("end").unwrap_or(100.0) + offset) * factor;
    let amount = s.f64("amount").unwrap_or(100.0) / 100.0;
    let smooth = (s.f64("smoothness").unwrap_or(100.0) / 100.0).clamp(0.0, 1.0);
    let i = i as f64;
    let coverage = ((i + 1.0).min(a.max(b)) - i.max(a.min(b))).clamp(0.0, 1.0);
    let weight = if smooth == 0.0 {
        f64::from(coverage >= 0.5)
    } else {
        ((coverage - (1.0 - smooth) / 2.0) / smooth).clamp(0.0, 1.0)
    };
    Some(weight * amount)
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

/// How many units `text` has when counted by `based_on` (characters by
/// Unicode scalar, lines by hard line breaks).
pub fn unit_count(text: &str, based_on: &str) -> usize {
    match based_on {
        "lines" => text.split(is_line_break).count().max(1),
        "words" => {
            let mut count = 0;
            let mut in_word = false;
            for c in text.chars() {
                let glyph = !is_line_break(c) && !c.is_whitespace();
                if glyph && !in_word {
                    count += 1;
                }
                in_word = glyph;
            }
            count
        }
        "characters_excluding_spaces" => text
            .chars()
            .filter(|c| !is_line_break(*c) && !c.is_whitespace())
            .count(),
        _ => text.chars().filter(|c| !is_line_break(*c)).count(),
    }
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
                let v = unit_value(&at(k as f64 * 0.1, false), i, 5).unwrap();
                assert!(v.iter().all(|c| (-0.2..=0.8).contains(c)), "{v:?}");
                moved |= v != unit_value(&at(0.0, false), i, 5).unwrap();
            }
        }
        assert!(moved);
        let locked = unit_value(&at(0.37, true), 2, 5).unwrap();
        assert!(locked[0] == locked[1] && locked[1] == locked[2]);
    }

    #[test]
    fn units_are_counted_like_ae() {
        assert_eq!(unit_count("ab c\rde", "characters"), 6);
        assert_eq!(unit_count("ab c\rde", "characters_excluding_spaces"), 5);
        assert_eq!(unit_count("ab c\rde", "words"), 3);
        assert_eq!(unit_count("ab c\rde", "lines"), 2);
    }
}

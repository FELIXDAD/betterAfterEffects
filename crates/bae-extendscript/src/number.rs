//! Numbers and strings converted as ExtendScript does it: ES3 (9.3.1,
//! 9.8.1) with AE's way of printing numbers (measured in AE 26.2).

/// ES `ToString(Number)` as AE prints numbers: at most 15 significant
/// digits (the 0 of "0.x" counts as one); integers from 1e15 to 1e21 with
/// their first 17 digits and zeros after; exponent form below 1e-6 and
/// from 1e21.
pub fn number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    // AE prints subnormal numbers (and -0) as 0.
    if n.abs() < f64::MIN_POSITIVE {
        return "0".into();
    }
    if n < 0.0 {
        return format!("-{}", number_to_string(-n));
    }
    if !(1e-6..1e21).contains(&n) {
        return exponent_form(n);
    }
    if n >= 1e15 {
        let digits = (n.trunc() as u128).to_string();
        let kept = digits.len().min(17);
        return format!("{}{}", &digits[..kept], "0".repeat(digits.len() - kept));
    }
    trim_fraction(format!("{n:.*}", kept_decimals(n)))
}

/// Digits after the point AE keeps for `x` (not negative): 15 significant
/// digits in all, the 0 of "0.x" counting as one.
fn kept_decimals(x: f64) -> usize {
    let int_digits = if x < 1.0 {
        1
    } else {
        (x.trunc() as u128).to_string().len()
    };
    15usize.saturating_sub(int_digits)
}

/// `d.ddde±x` with 15 significant digits (17 when rounding to 15 would
/// pass the largest number, as AE does).
fn exponent_form(n: f64) -> String {
    let mut text = format!("{n:.14e}");
    if text.parse::<f64>().is_ok_and(f64::is_infinite) {
        text = format!("{n:e}");
    }
    let (mantissa, exponent) = text.split_once('e').expect("exponent form");
    es_exponent(&format!(
        "{}e{exponent}",
        trim_fraction(mantissa.to_owned())
    ))
}

fn trim_fraction(mut s: String) -> String {
    if s.contains('.') {
        let end = s.trim_end_matches('0').trim_end_matches('.').len();
        s.truncate(end);
    }
    s
}

/// Rust's `1.5e3` as ES `1.5e+3`.
fn es_exponent(text: &str) -> String {
    match text.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => text.to_owned(),
    }
}

/// `n.toFixed(digits)` (finite, below 1e21): AE rounds half to even and
/// shows digits past the 15th significant one as zeros.
pub fn to_fixed(n: f64, digits: usize) -> String {
    let kept = digits.min(kept_decimals(n.abs()));
    let mut text = format!("{n:.kept$}");
    if digits > kept {
        if kept == 0 {
            text.push('.');
        }
        text.push_str(&"0".repeat(digits - kept));
    }
    text
}

/// `n.toPrecision(p)` (finite) as AE: exponent form only when the
/// integer part has more than `p` digits; a power of ten below 1 gets one
/// digit more.
pub fn to_precision(n: f64, p: usize) -> String {
    let x = n.abs();
    let rounded = format!("{x:.*e}", p - 1);
    let mut e: i32 = rounded.split_once('e').unwrap().1.parse().unwrap();
    if x > 0.0 && x < 1.0 && x.log10().fract() == 0.0 {
        e -= 1;
    }
    if e >= p as i32 {
        es_exponent(&format!("{n:.*e}", p - 1))
    } else {
        to_fixed(n, (p as i32 - 1 - e) as usize)
    }
}

/// `n.toExponential(digits)` (finite); AE writes zero as `0e+00`.
pub fn to_exponential(n: f64, digits: usize) -> String {
    if n == 0.0 {
        return format!("{:.digits$}e+00", 0.0);
    }
    es_exponent(&format!("{n:.digits$e}"))
}

/// ES `ToString(Number)` with the shortest digits that read back the same
/// number (ES 9.8.1), for JSON: data the host gets must not lose digits.
pub fn shortest_to_string(n: f64) -> String {
    if !n.is_finite() || n == 0.0 {
        return number_to_string(n);
    }
    if n < 0.0 {
        return format!("-{}", shortest_to_string(-n));
    }
    let text = format!("{n:e}");
    let (mantissa, exponent) = text.split_once('e').expect("exponent form");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let point = exponent.parse::<i32>().expect("exponent") + 1;
    if k <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if 0 < point && point <= 21 {
        let (a, b) = digits.split_at(point as usize);
        format!("{a}.{b}")
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let sign = if point - 1 < 0 { '-' } else { '+' };
        let (first, rest) = digits.split_at(1);
        let dot = if rest.is_empty() { "" } else { "." };
        format!("{first}{dot}{rest}e{sign}{}", (point - 1).abs())
    }
}

fn is_js_space(u: u16) -> bool {
    matches!(
        u,
        0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000
            ..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

/// ES `ToNumber(String)`: NaN unless the whole (trimmed) string is a
/// number.
pub fn string_to_number(units: &[u16]) -> f64 {
    let start = units.iter().position(|u| !is_js_space(*u));
    let Some(start) = start else {
        return 0.0;
    };
    let end = units.iter().rposition(|u| !is_js_space(*u)).unwrap() + 1;
    let s: String = match String::from_utf16(&units[start..end]) {
        Ok(s) => s,
        Err(_) => return f64::NAN,
    };
    parse_number(&s).unwrap_or(f64::NAN)
}

fn parse_number(s: &str) -> Option<f64> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return Some(hex.bytes().fold(0.0, |v, d| {
            v * 16.0 + f64::from((d as char).to_digit(16).unwrap())
        }));
    }
    let (sign, body) = match s.as_bytes().first() {
        Some(b'+') => (1.0, &s[1..]),
        Some(b'-') => (-1.0, &s[1..]),
        _ => (1.0, s),
    };
    if body == "Infinity" {
        return Some(sign * f64::INFINITY);
    }
    // Digits, an optional fraction, an optional exponent; at least one digit.
    let b = body.as_bytes();
    let mut i = 0;
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let from = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == from {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    body.parse::<f64>().ok().map(|v| sign * v)
}

/// `parseFloat`: the longest prefix that is a number (after spaces).
pub fn parse_float(units: &[u16]) -> f64 {
    let start = units
        .iter()
        .position(|u| !is_js_space(*u))
        .unwrap_or(units.len());
    let s: String = String::from_utf16_lossy(&units[start..]);
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    if s[i..].starts_with("Infinity") {
        return if b.first() == Some(&b'-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let mut end = 0;
    let mut digits = false;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits = true;
        end = i;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits = true;
            end = i;
        }
        if digits {
            end = i;
        }
    }
    if !digits {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let from = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > from {
            end = j;
        }
    }
    s[..end].parse::<f64>().unwrap_or(f64::NAN)
}

/// `parseInt(string, radix)`.
pub fn parse_int(units: &[u16], radix: i32) -> f64 {
    let start = units
        .iter()
        .position(|u| !is_js_space(*u))
        .unwrap_or(units.len());
    let s: Vec<u16> = units[start..].to_vec();
    let mut i = 0;
    let mut sign = 1.0;
    if let Some(&c) = s.first()
        && (c == u16::from(b'+') || c == u16::from(b'-'))
    {
        if c == u16::from(b'-') {
            sign = -1.0;
        }
        i = 1;
    }
    let mut radix = radix;
    let rest = &s[i..];
    let hex_prefix = rest.len() >= 2
        && rest[0] == u16::from(b'0')
        && (rest[1] == u16::from(b'x') || rest[1] == u16::from(b'X'));
    if radix == 0 {
        radix = if hex_prefix {
            16
        } else if rest.first() == Some(&u16::from(b'0')) && rest.len() > 1 {
            // ES3 implementations (and ExtendScript) read a leading 0 as octal.
            8
        } else {
            10
        };
    } else if !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    if radix == 16 && hex_prefix {
        i += 2;
    }
    let mut v = 0.0;
    let mut any = false;
    for &u in &s[i..] {
        let Some(d) = char::from_u32(u32::from(u)).and_then(|c| c.to_digit(radix as u32)) else {
            break;
        };
        v = v * f64::from(radix) + f64::from(d);
        any = true;
    }
    if any { sign * v } else { f64::NAN }
}

/// `n.toString(radix)` for radix other than 10: AE converts the integer
/// part only.
pub fn to_radix(n: f64, radix: u32) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let mut int = n.abs().trunc();
    if int == 0.0 {
        return "0".into();
    }
    let mut digits = Vec::new();
    while int >= 1.0 {
        let d = (int % f64::from(radix)) as u32;
        digits.push(char::from_digit(d, radix).unwrap());
        int = (int / f64::from(radix)).trunc();
    }
    if n < 0.0 {
        digits.push('-');
    }
    digits.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Results measured in AE 26.2.
    #[test]
    fn numbers_print_as_ae() {
        for (n, s) in [
            (0.1 + 0.2, "0.3"),
            (1.0 / 3.0, "0.33333333333333"),
            (2.0 / 3.0, "0.66666666666667"),
            (100.0 / 3.0, "33.3333333333333"),
            (1e15 / 3.0, "333333333333333"),
            (std::f64::consts::PI, "3.14159265358979"),
            (123456789012345.6, "123456789012346"),
            (1234567890123456.7, "1234567890123456"),
            (1234567890123456789.0, "1234567890123456700"),
            (1152921504606846976.0, "1152921504606846900"),
            (1e17 + 1e3, "100000000000000990"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (123456789e15, "1.23456789e+23"),
            (f64::MAX, "1.7976931348623157e+308"),
            (1e22 / 3.0, "3.33333333333333e+21"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1e-7 / 3.0, "3.33333333333333e-8"),
            (1e-5 / 3.0, "0.00000333333333"),
            (0.1 / 3.0, "0.03333333333333"),
            (99999999999999.99, "100000000000000"),
            (0.9999999999999999, "1"),
            (1e14 + 0.5, "100000000000000"),
            (-1.0 / 3.0, "-0.33333333333333"),
            (5e-324, "0"),
            (-0.0, "0"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            assert_eq!(number_to_string(n), s, "{n}");
        }
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(0.5, 0), "0");
        assert_eq!(to_fixed(2.5, 0), "2");
        assert_eq!(to_fixed(-1.5, 0), "-2");
        assert_eq!(to_fixed(1.0 / 3.0, 20), "0.33333333333333000000");
        assert_eq!(to_fixed(0.000001, 7), "0.0000010");
        assert_eq!(to_precision(123.456, 4), "123.5");
        assert_eq!(to_precision(0.00001234, 2), "0.000012");
        assert_eq!(to_precision(123456.0, 2), "1.2e+5");
        assert_eq!(to_precision(1e21, 3), "1.00e+21");
        assert_eq!(to_precision(0.000001, 2), "0.00000100");
        assert_eq!(to_precision(1.0 / 3.0, 20), "0.33333333333333000000");
        assert_eq!(to_exponential(123.456, 2), "1.23e+2");
        assert_eq!(to_exponential(0.0, 0), "0e+00");
        assert_eq!(to_exponential(1.0 / 3.0, 0), "3e-1");
        assert_eq!(to_radix(255.5, 16), "ff");
        assert_eq!(to_radix(0.1, 2), "0");
        assert_eq!(to_radix(-255.0, 16), "-ff");
        assert_eq!(to_radix(1e21, 16), "3635c9adc5dea00000");
    }

    #[test]
    fn strings_read_as_es3() {
        assert_eq!(string_to_number(&u("  12.5 ")), 12.5);
        assert_eq!(string_to_number(&u("")), 0.0);
        assert_eq!(string_to_number(&u("0x1F")), 31.0);
        assert_eq!(string_to_number(&u("-Infinity")), f64::NEG_INFINITY);
        assert!(string_to_number(&u("inf")).is_nan());
        assert!(string_to_number(&u("1px")).is_nan());
        assert!(string_to_number(&u(".")).is_nan());
        assert_eq!(string_to_number(&u(".5e1")), 5.0);
        assert_eq!(parse_float(&u("3.25px")), 3.25);
        assert_eq!(parse_int(&u("0x10"), 0), 16.0);
        assert_eq!(parse_int(&u("010"), 0), 8.0);
        assert_eq!(parse_int(&u("12abc"), 10), 12.0);
        assert!(parse_int(&u("abc"), 10).is_nan());
    }
}

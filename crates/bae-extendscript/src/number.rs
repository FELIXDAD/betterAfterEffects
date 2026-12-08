//! Numbers and strings converted as ECMAScript 3 does it (9.3.1, 9.8.1).

/// ES `ToString(Number)`: the shortest digits that read back the same
/// number, laid out per ES 9.8.1.
pub fn number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if n < 0.0 {
        return format!("-{}", number_to_string(-n));
    }
    // Rust's `{:e}` gives the shortest round-trip digits: "d.ddde±x".
    let text = format!("{n:e}");
    let (mantissa, exponent) = text.split_once('e').expect("exponent form");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let e: i32 = exponent.parse().expect("exponent");
    let point = e + 1;
    if k <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if 0 < point && point <= 21 {
        let (a, b) = digits.split_at(point as usize);
        format!("{a}.{b}")
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let sign = if point - 1 < 0 { '-' } else { '+' };
        let exp = (point - 1).abs();
        if k == 1 {
            format!("{digits}e{sign}{exp}")
        } else {
            format!("{}.{}e{sign}{exp}", &digits[..1], &digits[1..])
        }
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

/// `n.toString(radix)` for radix other than 10.
pub fn to_radix(n: f64, radix: u32) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let negative = n < 0.0;
    let mut int = n.abs().trunc();
    let mut frac = n.abs() - int;
    let mut digits = Vec::new();
    if int == 0.0 {
        digits.push('0');
    }
    while int >= 1.0 {
        let d = (int % f64::from(radix)) as u32;
        digits.push(char::from_digit(d, radix).unwrap());
        int = (int / f64::from(radix)).trunc();
    }
    digits.reverse();
    let mut out: String = digits.into_iter().collect();
    if frac > 0.0 {
        out.push('.');
        for _ in 0..52 {
            frac *= f64::from(radix);
            let d = frac.trunc() as u32;
            out.push(char::from_digit(d, radix).unwrap());
            frac -= f64::from(d);
            if frac == 0.0 {
                break;
            }
        }
    }
    if negative { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn numbers_print_as_es3() {
        for (n, s) in [
            (1.0, "1"),
            (0.5, "0.5"),
            (123.456, "123.456"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (0.000001, "0.000001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (-2.0, "-2"),
            (0.1 + 0.2, "0.30000000000000004"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-Infinity"),
            (-0.0, "0"),
        ] {
            assert_eq!(number_to_string(n), s, "{n}");
        }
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
        assert_eq!(to_radix(255.0, 16), "ff");
        assert_eq!(to_radix(-5.0, 2), "-101");
    }
}

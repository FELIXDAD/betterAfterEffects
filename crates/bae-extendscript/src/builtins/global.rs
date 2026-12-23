//! Global functions beyond ES3's numbers: URI coding (ES3 15.1.3),
//! `escape`/`unescape` (B.2.1), and ExtendScript's `isXMLName` and
//! `localize`.

use super::{R, method};
use crate::heap::*;
use crate::vm::{ErrorKind, Vm};

pub fn install(vm: &mut Vm) {
    let g = vm.realm.global;
    method(vm, g, "encodeURI", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        encode(vm, &s.units, b";/?:@&=+$,#")
    });
    method(vm, g, "encodeURIComponent", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        encode(vm, &s.units, b"")
    });
    method(vm, g, "decodeURI", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        decode(vm, &s.units, b";/?:@&=+$,#")
    });
    method(vm, g, "decodeURIComponent", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        decode(vm, &s.units, b"")
    });
    method(vm, g, "escape", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        Ok(Value::String(JsString::new(escape(&s.units))))
    });
    method(vm, g, "unescape", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        Ok(Value::String(JsString::new(unescape(&s.units))))
    });
    method(vm, g, "isXMLName", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        Ok(Value::Bool(is_xml_name(&s.to_rust())))
    });
    method(vm, g, "localize", 1, |vm, c| {
        let text = match c.arg(0) {
            Value::Object(o) => {
                // {en: "…", de: "…"}: the text for the engine's locale.
                let locale = vm.locale.clone();
                let language = locale.split('_').next().unwrap_or("").to_owned();
                let mut found = Value::Undefined;
                for name in [locale.as_str(), language.as_str(), "en"] {
                    let a = vm.atoms.intern_str(name);
                    let v = vm.get(o, Key::Atom(a))?;
                    if !matches!(v, Value::Undefined) {
                        found = v;
                        break;
                    }
                }
                found
            }
            v => v,
        };
        let text = vm.to_str(&text)?;
        let mut args = Vec::new();
        for a in c.args.iter().skip(1) {
            args.push(vm.to_str(a)?);
        }
        Ok(Value::String(JsString::new(fill(&text.units, &args))))
    });
}

/// `%1` … `%9` replaced by `args`.
fn fill(text: &[u16], args: &[Str]) -> Vec<u16> {
    // Adobe resource strings include their default label after the first '='.
    let mut text = text;
    if text.starts_with(&b"$$$/".map(u16::from))
        && let Some(eq) = text.iter().position(|&c| c == u16::from(b'='))
    {
        text = &text[eq + 1..];
    }
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let digit = text
            .get(i + 1)
            .and_then(|u| char::from_u32(u32::from(*u)))
            .and_then(|c| c.to_digit(10))
            .filter(|d| *d >= 1);
        match (text[i] == u16::from(b'%'), digit) {
            (true, Some(d)) if (d as usize) <= args.len() => {
                out.extend_from_slice(&args[d as usize - 1].units);
                i += 2;
            }
            _ => {
                out.push(text[i]);
                i += 1;
            }
        }
    }
    out
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn unreserved(u: u16) -> bool {
    u < 128 && {
        let b = u as u8;
        b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b)
    }
}

fn encode(vm: &mut Vm, units: &[u16], keep: &[u8]) -> R {
    let mut out = Vec::with_capacity(units.len());
    for c in char::decode_utf16(units.iter().copied()) {
        let Ok(c) = c else {
            return vm.throw(ErrorKind::Uri, "URI malformed");
        };
        let code = c as u32;
        if code < 128 && (unreserved(code as u16) || keep.contains(&(code as u8))) {
            out.push(code as u16);
            continue;
        }
        let mut buf = [0; 4];
        for b in c.encode_utf8(&mut buf).bytes() {
            out.extend([
                u16::from(b'%'),
                u16::from(HEX[usize::from(b >> 4)]),
                u16::from(HEX[usize::from(b & 15)]),
            ]);
        }
    }
    Ok(Value::String(JsString::new(out)))
}

fn hex_at(units: &[u16], i: usize) -> Option<u8> {
    let digit = |u: u16| char::from_u32(u32::from(u))?.to_digit(16);
    let (h, l) = (digit(*units.get(i)?)?, digit(*units.get(i + 1)?)?);
    Some((h * 16 + l) as u8)
}

fn decode(vm: &mut Vm, units: &[u16], keep: &[u8]) -> R {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if units[i] != u16::from(b'%') {
            out.push(units[i]);
            i += 1;
            continue;
        }
        let Some(first) = hex_at(units, i + 1) else {
            return vm.throw(ErrorKind::Uri, "URI malformed");
        };
        if first < 128 {
            if keep.contains(&first) {
                out.extend_from_slice(&units[i..i + 3]);
            } else {
                out.push(u16::from(first));
            }
            i += 3;
            continue;
        }
        let len = first.leading_ones() as usize;
        let mut bytes = vec![first];
        for k in 1..len {
            let at = i + 3 * k;
            match (
                units.get(at) == Some(&u16::from(b'%')),
                hex_at(units, at + 1),
            ) {
                (true, Some(b)) => bytes.push(b),
                _ => return vm.throw(ErrorKind::Uri, "URI malformed"),
            }
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return vm.throw(ErrorKind::Uri, "URI malformed");
        };
        out.extend(text.encode_utf16());
        i += 3 * len;
    }
    Ok(Value::String(JsString::new(out)))
}

fn escape(units: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    for &u in units {
        if u < 128 && ((u as u8).is_ascii_alphanumeric() || b"@*_+-./".contains(&(u as u8))) {
            out.push(u);
        } else if u < 256 {
            out.extend(format!("%{u:02X}").encode_utf16());
        } else {
            out.extend(format!("%u{u:04X}").encode_utf16());
        }
    }
    out
}

fn unescape(units: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if units[i] == u16::from(b'%') {
            if units.get(i + 1) == Some(&u16::from(b'u'))
                && let (Some(h), Some(l)) = (hex_at(units, i + 2), hex_at(units, i + 4))
            {
                out.push(u16::from(h) << 8 | u16::from(l));
                i += 6;
                continue;
            }
            if let Some(b) = hex_at(units, i + 1) {
                out.push(u16::from(b));
                i += 3;
                continue;
            }
        }
        out.push(units[i]);
        i += 1;
    }
    out
}

/// An XML name (XML 1.0 `Name`): a letter, `_` or `:` first, then those,
/// digits, `-` and `.`.
fn is_xml_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == ':')
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '\u{B7}'))
}

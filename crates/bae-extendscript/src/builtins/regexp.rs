//! RegExp and the String methods that take one (`match`, `search`,
//! `replace`, `split`), as ES3 15.10 and 15.5.4 describe them, with the
//! Mozilla statics AE has (`RegExp.$1` … `RegExp.lastMatch`).

use std::rc::Rc;

use super::{R, constructor, find, method};
use crate::heap::*;
use crate::regexp::{Captures, Regex};
use crate::vm::{ErrorKind, NativeCall, Vm};

pub fn install(vm: &mut Vm) {
    let proto = vm.realm.regexp_proto;
    let ctor = constructor(vm, "RegExp", 2, regexp_ctor, proto);
    vm.realm.regexp_ctor = ctor;
    method(vm, proto, "exec", 1, regexp_exec);
    method(vm, proto, "test", 1, |vm, c| {
        Ok(Value::Bool(!matches!(regexp_exec(vm, c)?, Value::Null)))
    });
    method(vm, proto, "toString", 0, |vm, c| {
        let (_, re) = this_regexp(vm, &c.this, "toString")?;
        let mut text = vec![u16::from(b'/')];
        text.extend_from_slice(&re.source.units);
        text.push(u16::from(b'/'));
        text.extend(re.flags.text().encode_utf16());
        Ok(Value::String(JsString::new(text)))
    });
    let sp = vm.realm.string_proto;
    method(vm, sp, "match", 1, string_match);
    method(vm, sp, "search", 1, string_search);
    method(vm, sp, "replace", 2, string_replace);
    method(vm, sp, "split", 2, string_split);
}

fn as_regexp(vm: &Vm, v: &Value) -> Option<(Obj, Rc<Regex>)> {
    match v {
        Value::Object(o) => match &vm.heap.get(*o).kind {
            Kind::RegExp(re) => Some((*o, re.clone())),
            _ => None,
        },
        _ => None,
    }
}

fn this_regexp(vm: &mut Vm, this: &Value, name: &str) -> Result<(Obj, Rc<Regex>), Value> {
    match as_regexp(vm, this) {
        Some(r) => Ok(r),
        None => vm.throw_numbered(
            ErrorKind::Error,
            26,
            &format!("Function RegExp.{name}() cannot work with this class"),
        ),
    }
}

/// `RegExp(pattern, flags)` and `new RegExp(…)`.
fn regexp_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    let (pattern, flags) = (c.arg(0), c.arg(1));
    if let Some((_, re)) = as_regexp(vm, &pattern) {
        if !matches!(flags, Value::Undefined) {
            return vm.throw(
                ErrorKind::Type,
                "Cannot supply flags when constructing one RegExp from another",
            );
        }
        if !c.construct {
            return Ok(pattern);
        }
        return Ok(Value::Object(vm.regexp_object(re)));
    }
    let re = new_regexp(vm, &pattern, &flags)?;
    Ok(Value::Object(vm.regexp_object(re)))
}

fn new_regexp(vm: &mut Vm, pattern: &Value, flags: &Value) -> Result<Rc<Regex>, Value> {
    let text = |vm: &mut Vm, v: &Value| match v {
        Value::Undefined | Value::Hole => Ok(JsString::new(Vec::new())),
        v => vm.to_str(v),
    };
    let source = text(vm, pattern)?;
    let flags = text(vm, flags)?;
    vm.compile_regexp(source, &flags.units)
}

/// A RegExp argument, or `new RegExp(arg)` (`match`, `search`).
fn regexp_arg(vm: &mut Vm, v: &Value) -> Result<(Obj, Rc<Regex>), Value> {
    if let Some(r) = as_regexp(vm, v) {
        return Ok(r);
    }
    let re = new_regexp(vm, v, &Value::Undefined)?;
    Ok((vm.regexp_object(re.clone()), re))
}

fn set_last_index(vm: &mut Vm, o: Obj, i: usize) -> Result<(), Value> {
    let key = Key::Atom(vm.names.last_index);
    vm.put(o, key, Value::Number(i as f64))
}

fn slice(text: &Str, range: Option<(usize, usize)>) -> Value {
    match range {
        Some((a, b)) => Value::String(JsString::new(text.units[a..b].to_vec())),
        None => Value::Undefined,
    }
}

/// `re.exec(s)`; also what calling a regular expression does.
pub fn regexp_exec(vm: &mut Vm, c: &NativeCall) -> R {
    let (o, re) = this_regexp(vm, &c.this, "exec")?;
    let text = vm.to_str(&c.arg(0))?;
    let start = if re.flags.global {
        let key = Key::Atom(vm.names.last_index);
        let v = vm.get(o, key)?;
        vm.to_number(&v)?.trunc()
    } else {
        0.0
    };
    // `!(..)` also takes NaN (from a lastIndex that is not a number) out.
    if !(0.0..=text.units.len() as f64).contains(&start) {
        set_last_index(vm, o, 0)?;
        return Ok(Value::Null);
    }
    let Some(m) = vm.regexp_match(&re, &text, start as usize)? else {
        if re.flags.global {
            set_last_index(vm, o, 0)?;
        }
        return Ok(Value::Null);
    };
    if re.flags.global {
        set_last_index(vm, o, m[0].unwrap().1)?;
    }
    Ok(Value::Object(match_array(vm, &text, &m)?))
}

fn match_array(vm: &mut Vm, text: &Str, m: &Captures) -> Result<Obj, Value> {
    let elems = m.iter().map(|r| slice(text, *r)).collect();
    let a = vm.new_array(elems);
    let index = Value::Number(m[0].unwrap().0 as f64);
    let (i, input) = (vm.atoms.intern_str("index"), vm.atoms.intern_str("input"));
    vm.put(a, Key::Atom(i), index)?;
    vm.put(a, Key::Atom(input), Value::String(text.clone()))?;
    Ok(a)
}

/// Every match of a global regular expression, as `replace` and `match`
/// walk them (an empty match moves on one place).
fn all_matches(vm: &mut Vm, o: Obj, re: &Regex, text: &Str) -> Result<Vec<Captures>, Value> {
    let mut found = Vec::new();
    let mut at = 0;
    while at <= text.units.len() {
        let Some(m) = vm.regexp_match(re, text, at)? else {
            break;
        };
        let (a, b) = m[0].unwrap();
        at = if a == b { b + 1 } else { b };
        found.push(m);
    }
    set_last_index(vm, o, 0)?;
    Ok(found)
}

fn string_match(vm: &mut Vm, c: &NativeCall) -> R {
    let text = vm.to_str(&c.this)?;
    let (o, re) = regexp_arg(vm, &c.arg(0))?;
    if !re.flags.global {
        let call = NativeCall {
            this: Value::Object(o),
            args: vec![Value::String(text)],
            construct: false,
            callee: c.callee,
        };
        return regexp_exec(vm, &call);
    }
    let found = all_matches(vm, o, &re, &text)?;
    if found.is_empty() {
        return Ok(Value::Null);
    }
    let elems = found.iter().map(|m| slice(&text, m[0])).collect();
    Ok(Value::Object(vm.new_array(elems)))
}

fn string_search(vm: &mut Vm, c: &NativeCall) -> R {
    let text = vm.to_str(&c.this)?;
    let (_, re) = regexp_arg(vm, &c.arg(0))?;
    Ok(Value::Number(match vm.regexp_match(&re, &text, 0)? {
        Some(m) => m[0].unwrap().0 as f64,
        None => -1.0,
    }))
}

fn string_replace(vm: &mut Vm, c: &NativeCall) -> R {
    let text = vm.to_str(&c.this)?;
    let pattern = c.arg(0);
    let matches = match as_regexp(vm, &pattern) {
        Some((o, re)) if re.flags.global => all_matches(vm, o, &re, &text)?,
        Some((_, re)) => vm.regexp_match(&re, &text, 0)?.into_iter().collect(),
        None => {
            let needle = vm.to_str(&pattern)?;
            find(&text.units, &needle.units, 0)
                .map(|at| vec![Some((at, at + needle.units.len()))])
                .into_iter()
                .collect()
        }
    };
    let replace = c.arg(1);
    let template = if vm.is_callable(&replace) {
        None
    } else {
        Some(vm.to_str(&replace)?)
    };
    let mut out = Vec::with_capacity(text.units.len());
    let mut done = 0;
    for m in &matches {
        let (a, b) = m[0].unwrap();
        vm.room(size_of_val(&out[..]))?;
        out.extend_from_slice(&text.units[done..a]);
        match &template {
            Some(t) => expand(&mut out, &t.units, &text.units, m),
            None => {
                let mut args: Vec<Value> = m.iter().map(|r| slice(&text, *r)).collect();
                args.push(Value::Number(a as f64));
                args.push(Value::String(text.clone()));
                let r = vm.call(&replace, Value::Undefined, args)?;
                out.extend_from_slice(&vm.to_str(&r)?.units);
            }
        }
        done = b;
    }
    if matches.is_empty() {
        return Ok(Value::String(text));
    }
    out.extend_from_slice(&text.units[done..]);
    Ok(Value::String(JsString::new(out)))
}

/// A replacement template: `$$`, `$&`, `` $` ``, `$'`, `$n` and `$nn`.
fn expand(out: &mut Vec<u16>, template: &[u16], text: &[u16], m: &Captures) {
    let (a, b) = m[0].unwrap();
    let digit = |u: u16| {
        (u16::from(b'0')..=u16::from(b'9'))
            .contains(&u)
            .then(|| usize::from(u - u16::from(b'0')))
    };
    let mut i = 0;
    while i < template.len() {
        let u = template[i];
        let next = template.get(i + 1).copied();
        if u != u16::from(b'$') || next.is_none() {
            out.push(u);
            i += 1;
            continue;
        }
        let next = next.unwrap();
        match next {
            x if x == u16::from(b'$') => out.push(x),
            x if x == u16::from(b'&') => out.extend_from_slice(&text[a..b]),
            x if x == u16::from(b'`') => out.extend_from_slice(&text[..a]),
            x if x == u16::from(b'\'') => out.extend_from_slice(&text[b..]),
            x => {
                // Two digits when that group exists, else one.
                let one = digit(x).filter(|n| (1..m.len()).contains(n));
                let two = digit(x)
                    .zip(template.get(i + 2).copied().and_then(digit))
                    .map(|(t, u)| t * 10 + u)
                    .filter(|n| (1..m.len()).contains(n));
                let (n, len) = match (two, one) {
                    (Some(n), _) => (n, 3),
                    (None, Some(n)) => (n, 2),
                    (None, None) => {
                        out.push(u);
                        i += 1;
                        continue;
                    }
                };
                if let Some((s, e)) = m[n] {
                    out.extend_from_slice(&text[s..e]);
                }
                i += len;
                continue;
            }
        }
        i += 2;
    }
}

fn string_split(vm: &mut Vm, c: &NativeCall) -> R {
    let text = vm.to_str(&c.this)?;
    let limit = match c.arg(1) {
        Value::Undefined | Value::Hole => u32::MAX,
        v => vm.to_uint32(&v)?,
    } as usize;
    let mut parts = Vec::new();
    let separator = c.arg(0);
    if limit == 0 {
        return Ok(Value::Object(vm.new_array(parts)));
    }
    let piece = |a: usize, b: usize| Value::String(JsString::new(text.units[a..b].to_vec()));
    match (as_regexp(vm, &separator), &separator) {
        (_, Value::Undefined | Value::Hole) => parts.push(Value::String(text.clone())),
        (Some((_, re)), _) => {
            let size = text.units.len();
            if size == 0 {
                if vm.regexp_match(&re, &text, 0)?.is_none() {
                    parts.push(Value::String(text.clone()));
                }
                return Ok(Value::Object(vm.new_array(parts)));
            }
            // ES3 15.5.4.14: `p` ends the last piece, `q` is where to look.
            let (mut p, mut q) = (0, 0);
            while q < size {
                let Some(m) = vm.regexp_match(&re, &text, q)? else {
                    break;
                };
                let (start, end) = m[0].unwrap();
                if start >= size {
                    break;
                }
                if end == p {
                    q = start + 1;
                    continue;
                }
                parts.push(piece(p, start));
                if parts.len() == limit {
                    return Ok(Value::Object(vm.new_array(parts)));
                }
                for r in &m[1..] {
                    parts.push(slice(&text, *r));
                    if parts.len() == limit {
                        return Ok(Value::Object(vm.new_array(parts)));
                    }
                }
                p = end;
                q = p;
            }
            parts.push(piece(p, size));
        }
        (None, _) => {
            let sep = vm.to_str(&separator)?;
            if sep.units.is_empty() {
                parts.extend((0..text.units.len()).map(|i| piece(i, i + 1)));
            } else {
                let mut from = 0;
                while let Some(i) = find(&text.units, &sep.units, from) {
                    parts.push(piece(from, i));
                    from = i + sep.units.len();
                }
                parts.push(piece(from, text.units.len()));
            }
        }
    }
    parts.truncate(limit);
    Ok(Value::Object(vm.new_array(parts)))
}

/// What a RegExp static reads from the last match.
enum Part {
    Capture(usize),
    Left,
    Right,
    Input,
    LastParen,
}

fn part_named(name: &str) -> Option<Part> {
    Some(match name {
        "lastMatch" | "$&" => Part::Capture(0),
        "leftContext" | "$`" => Part::Left,
        "rightContext" | "$'" => Part::Right,
        "input" | "$_" => Part::Input,
        "lastParen" | "$+" => Part::LastParen,
        n if n.len() == 2 && n.starts_with('$') => {
            Part::Capture(n[1..].parse::<usize>().ok().filter(|i| *i >= 1)?)
        }
        _ => return None,
    })
}

/// `RegExp.$1` … `RegExp.$9`, `lastMatch` (`$&`), `leftContext` (`` $` ``),
/// `rightContext` (`$'`), `input` (`$_`) and `lastParen` (`$+`), from the
/// last successful match (empty before one); `None` for other names.
pub fn regexp_static(vm: &Vm, name: Atom) -> Option<Value> {
    let part = part_named(&vm.atoms.name(name).to_rust())?;
    let Some((text, m)) = &vm.last_match else {
        return Some(Value::String(JsString::new(Vec::new())));
    };
    let (a, b) = m[0].unwrap();
    let range = match part {
        Part::Capture(i) => m.get(i).copied().flatten(),
        Part::Left => Some((0, a)),
        Part::Right => Some((b, text.units.len())),
        Part::Input => Some((0, text.units.len())),
        Part::LastParen => m[1..].last().copied().flatten(),
    };
    Some(match range {
        Some(r) => slice(text, Some(r)),
        None => Value::String(JsString::new(Vec::new())),
    })
}

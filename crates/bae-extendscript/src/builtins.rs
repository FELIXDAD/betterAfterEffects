//! The ECMAScript 3 library as AE 26's ExtendScript has it: Object,
//! Function, Array, String, Number, Boolean, Math, the errors and the global
//! functions. What AE does not have (ES5's `indexOf`, `forEach`,
//! `Object.keys`, `JSON` …) is absent on purpose: scripts test for it.

use crate::heap::*;
use crate::number::{number_to_string, parse_float, parse_int, to_radix};
use crate::vm::{ErrorKind, NativeCall, NativeFn, Vm, str_value};

type R = Result<Value, Value>;

fn method(vm: &mut Vm, o: Obj, name: &str, length: u32, f: NativeFn) {
    let fo = vm.new_native(name, length, f, false);
    vm.define(o, name, Value::Object(fo), DONT_ENUM);
}

/// A global constructor `name` with prototype `proto`.
fn constructor(vm: &mut Vm, name: &str, length: u32, f: NativeFn, proto: Obj) -> Obj {
    let c = vm.new_native(name, length, f, true);
    vm.define(
        c,
        "prototype",
        Value::Object(proto),
        READ_ONLY | DONT_ENUM | DONT_DELETE,
    );
    vm.define(proto, "constructor", Value::Object(c), DONT_ENUM);
    let g = vm.realm.global;
    vm.define(g, name, Value::Object(c), DONT_ENUM);
    c
}

pub fn install(vm: &mut Vm) {
    let g = vm.realm.global;
    vm.define(g, "NaN", Value::Number(f64::NAN), DONT_ENUM | DONT_DELETE);
    vm.define(
        g,
        "Infinity",
        Value::Number(f64::INFINITY),
        DONT_ENUM | DONT_DELETE,
    );
    vm.define(g, "undefined", Value::Undefined, DONT_ENUM | DONT_DELETE);
    let eval = vm.new_native("eval", 1, global_eval, false);
    vm.define(g, "eval", Value::Object(eval), DONT_ENUM);
    vm.realm.eval = eval;
    method(vm, g, "isNaN", 1, |vm, c| {
        Ok(Value::Bool(vm.to_number(&c.arg(0))?.is_nan()))
    });
    method(vm, g, "isFinite", 1, |vm, c| {
        Ok(Value::Bool(vm.to_number(&c.arg(0))?.is_finite()))
    });
    method(vm, g, "parseInt", 2, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        let radix = vm.to_int32(&c.arg(1))?;
        Ok(Value::Number(parse_int(&s.units, radix)))
    });
    method(vm, g, "parseFloat", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        Ok(Value::Number(parse_float(&s.units)))
    });
    object(vm);
    function(vm);
    array(vm);
    string(vm);
    number(vm);
    boolean(vm);
    math(vm);
    errors(vm);
}

fn global_eval(vm: &mut Vm, c: &NativeCall) -> R {
    match c.arg(0) {
        Value::String(s) => vm.global_eval(&s.to_rust()),
        other => Ok(other),
    }
}

// ---------------------------------------------------------------- Object

fn object(vm: &mut Vm) {
    let proto = vm.realm.object_proto;
    constructor(vm, "Object", 1, object_ctor, proto);
    method(vm, proto, "toString", 0, |vm, c| {
        let class = match &c.this {
            Value::Object(o) => vm.heap.get(*o).class.name(),
            Value::Undefined | Value::Hole => "undefined",
            Value::Null => "null",
            Value::Bool(_) => "Boolean",
            Value::Number(_) => "Number",
            Value::String(_) => "String",
        };
        Ok(str_value(&format!("[object {class}]")))
    });
    method(vm, proto, "toLocaleString", 0, |vm, c| {
        let f = vm.get_value(&c.this, Key::Atom(vm.names.to_string))?;
        vm.call(&f, c.this.clone(), Vec::new())
    });
    method(vm, proto, "valueOf", 0, |vm, c| {
        Ok(Value::Object(vm.to_object(&c.this)?))
    });
    method(vm, proto, "hasOwnProperty", 1, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let key = vm.to_key(&c.arg(0))?;
        Ok(Value::Bool(vm.get_own(o, key).is_some()))
    });
    method(vm, proto, "isPrototypeOf", 1, |vm, c| {
        let Value::Object(mut v) = c.arg(0) else {
            return Ok(Value::Bool(false));
        };
        let o = vm.to_object(&c.this)?;
        while let Some(p) = vm.heap.get(v).proto {
            if p == o {
                return Ok(Value::Bool(true));
            }
            v = p;
        }
        Ok(Value::Bool(false))
    });
    method(vm, proto, "propertyIsEnumerable", 1, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let key = vm.to_key(&c.arg(0))?;
        let own = vm.get_own(o, key).is_some();
        let flags = vm.heap.get(o).props.get(key).map_or(0, |p| p.flags);
        Ok(Value::Bool(own && flags & DONT_ENUM == 0))
    });
}

fn object_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    match c.arg(0) {
        Value::Undefined | Value::Null | Value::Hole => Ok(Value::Object(vm.new_object())),
        v => Ok(Value::Object(vm.to_object(&v)?)),
    }
}

// ---------------------------------------------------------------- Function

fn function(vm: &mut Vm) {
    let proto = vm.realm.function_proto;
    vm.heap.get_mut(proto).kind = Kind::Native {
        f: |_, _| Ok(Value::Undefined),
        constructor: false,
    };
    constructor(vm, "Function", 1, function_ctor, proto);
    method(vm, proto, "call", 1, |vm, c| {
        let this = c.arg(0);
        let args = c.args.iter().skip(1).cloned().collect();
        vm.call(&c.this, this, args)
    });
    method(vm, proto, "apply", 2, |vm, c| {
        let this = c.arg(0);
        let args = match c.arg(1) {
            Value::Undefined | Value::Null | Value::Hole => Vec::new(),
            Value::Object(o) => list(vm, o)?,
            _ => return vm.throw(ErrorKind::Type, "apply needs an array of arguments"),
        };
        vm.call(&c.this, this, args)
    });
    method(vm, proto, "toString", 0, |vm, c| {
        let Value::Object(o) = &c.this else {
            return vm.throw(ErrorKind::Type, "not a function");
        };
        let n = vm.get(*o, Key::Atom(vm.names.name))?;
        let n = vm.to_str(&n)?.to_rust();
        // No body text: a JSXBIN function never shows its source.
        Ok(str_value(&format!(
            "function {n}() {{\n    [native code]\n}}"
        )))
    });
}

fn function_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    let mut texts = Vec::new();
    for a in &c.args {
        texts.push(vm.to_str(a)?.to_rust());
    }
    let body = texts.pop().unwrap_or_default();
    let source = format!("(function anonymous({}) {{\n{body}\n}})", texts.join(","));
    vm.global_eval(&source)
}

/// The elements of an array-like object.
pub fn list(vm: &mut Vm, o: Obj) -> Result<Vec<Value>, Value> {
    if let Kind::Array {
        elems,
        length,
        sparse: false,
    } = &vm.heap.get(o).kind
        && elems.len() == *length as usize
    {
        return Ok(elems
            .iter()
            .map(|v| match v {
                Value::Hole => Value::Undefined,
                v => v.clone(),
            })
            .collect());
    }
    let n = length_of(vm, o)?;
    (0..n).map(|i| vm.get(o, Key::Index(i))).collect()
}

fn length_of(vm: &mut Vm, o: Obj) -> Result<u32, Value> {
    let l = vm.get(o, Key::Atom(vm.names.length))?;
    vm.to_uint32(&l)
}

// ---------------------------------------------------------------- Array

fn array(vm: &mut Vm) {
    let proto = vm.realm.array_proto;
    constructor(vm, "Array", 1, array_ctor, proto);
    method(vm, proto, "toString", 0, |vm, c| {
        join(vm, &c.this, &Value::Undefined)
    });
    method(vm, proto, "toLocaleString", 0, |vm, c| {
        join(vm, &c.this, &Value::Undefined)
    });
    method(vm, proto, "join", 1, |vm, c| join(vm, &c.this, &c.arg(0)));
    method(vm, proto, "push", 1, |vm, c| {
        let o = vm.to_object(&c.this)?;
        if let Kind::Array {
            elems,
            length,
            sparse: false,
        } = &mut vm.heap.get_mut(o).kind
            && elems.len() == *length as usize
        {
            elems.extend(c.args.iter().cloned());
            *length = elems.len() as u32;
            return Ok(Value::Number(f64::from(*length)));
        }
        let mut n = length_of(vm, o)?;
        for a in &c.args {
            vm.put(o, Key::Index(n), a.clone())?;
            n += 1;
        }
        vm.put(o, Key::Atom(vm.names.length), Value::Number(f64::from(n)))?;
        Ok(Value::Number(f64::from(n)))
    });
    method(vm, proto, "pop", 0, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let n = length_of(vm, o)?;
        if n == 0 {
            vm.put(o, Key::Atom(vm.names.length), Value::Number(0.0))?;
            return Ok(Value::Undefined);
        }
        let v = vm.get(o, Key::Index(n - 1))?;
        vm.delete(o, Key::Index(n - 1));
        vm.put(
            o,
            Key::Atom(vm.names.length),
            Value::Number(f64::from(n - 1)),
        )?;
        Ok(v)
    });
    method(vm, proto, "shift", 0, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let mut items = list(vm, o)?;
        if items.is_empty() {
            return Ok(Value::Undefined);
        }
        let first = items.remove(0);
        replace_elements(vm, o, items)?;
        Ok(first)
    });
    method(vm, proto, "unshift", 1, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let mut items = c.args.clone();
        items.extend(list(vm, o)?);
        let n = items.len();
        replace_elements(vm, o, items)?;
        Ok(Value::Number(n as f64))
    });
    method(vm, proto, "reverse", 0, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let mut items = list(vm, o)?;
        items.reverse();
        replace_elements(vm, o, items)?;
        Ok(Value::Object(o))
    });
    method(vm, proto, "concat", 1, |vm, c| {
        let mut out = Vec::new();
        for v in std::iter::once(c.this.clone()).chain(c.args.iter().cloned()) {
            match v {
                Value::Object(o) if vm.heap.get(o).class == Class::Array => {
                    out.extend(list(vm, o)?)
                }
                other => out.push(other),
            }
        }
        Ok(Value::Object(vm.new_array(out)))
    });
    method(vm, proto, "slice", 2, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let items = list(vm, o)?;
        let (start, end) = range(vm, items.len(), &c.arg(0), &c.arg(1))?;
        let part = items[start..end.max(start)].to_vec();
        Ok(Value::Object(vm.new_array(part)))
    });
    method(vm, proto, "splice", 2, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let mut items = list(vm, o)?;
        let len = items.len();
        let start = relative(vm.to_number(&c.arg(0))?, len);
        let count = if c.args.len() < 2 {
            len - start
        } else {
            (vm.to_number(&c.arg(1))?.max(0.0) as usize).min(len - start)
        };
        let removed: Vec<Value> = items
            .splice(start..start + count, c.args.iter().skip(2).cloned())
            .collect();
        replace_elements(vm, o, items)?;
        Ok(Value::Object(vm.new_array(removed)))
    });
    method(vm, proto, "sort", 1, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let items = list(vm, o)?;
        let compare = c.arg(0);
        let sorted = merge_sort(vm, items, &compare)?;
        replace_elements(vm, o, sorted)?;
        Ok(Value::Object(o))
    });
}

fn array_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    if let [Value::Number(n)] = c.args.as_slice() {
        let len = crate::vm::to_uint32(*n);
        if f64::from(len) != *n {
            return vm.throw(ErrorKind::Range, "Bad argument length");
        }
        let a = vm.new_array(Vec::new());
        vm.set_array_length(a, len);
        return Ok(Value::Object(a));
    }
    Ok(Value::Object(vm.new_array(c.args.clone())))
}

/// Writes `items` as the elements of `o` (and its length).
fn replace_elements(vm: &mut Vm, o: Obj, items: Vec<Value>) -> Result<(), Value> {
    if let Kind::Array {
        elems,
        length,
        sparse: false,
    } = &mut vm.heap.get_mut(o).kind
    {
        *length = items.len() as u32;
        *elems = items;
        return Ok(());
    }
    let old = length_of(vm, o)?;
    let n = items.len() as u32;
    for (i, v) in items.into_iter().enumerate() {
        vm.put(o, Key::Index(i as u32), v)?;
    }
    for i in n..old {
        vm.delete(o, Key::Index(i));
    }
    vm.put(o, Key::Atom(vm.names.length), Value::Number(f64::from(n)))
}

fn join(vm: &mut Vm, this: &Value, sep: &Value) -> R {
    let o = vm.to_object(this)?;
    let sep: Vec<u16> = match sep {
        Value::Undefined | Value::Hole => vec![u16::from(b',')],
        v => vm.to_str(v)?.units.to_vec(),
    };
    let items = list(vm, o)?;
    let mut out: Vec<u16> = Vec::new();
    for (i, v) in items.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(&sep);
        }
        if !matches!(v, Value::Undefined | Value::Null | Value::Hole) {
            out.extend_from_slice(&vm.to_str(v)?.units);
        }
    }
    Ok(Value::String(JsString::new(out)))
}

/// A relative position (`-1` = the last) clamped to `0 ..= len`.
fn relative(n: f64, len: usize) -> usize {
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    if n < 0.0 {
        (len as f64 + n).max(0.0) as usize
    } else {
        n.min(len as f64) as usize
    }
}

fn range(vm: &mut Vm, len: usize, start: &Value, end: &Value) -> Result<(usize, usize), Value> {
    let s = relative(vm.to_number(start)?, len);
    let e = match end {
        Value::Undefined | Value::Hole => len,
        v => relative(vm.to_number(v)?, len),
    };
    Ok((s, e))
}

/// A stable sort; undefined sorts last; the comparator may call back.
fn merge_sort(vm: &mut Vm, items: Vec<Value>, compare: &Value) -> Result<Vec<Value>, Value> {
    if items.len() <= 1 {
        return Ok(items);
    }
    let mut items = items;
    let right = items.split_off(items.len() / 2);
    let left = merge_sort(vm, items, compare)?;
    let right = merge_sort(vm, right, compare)?;
    let mut out = Vec::with_capacity(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if sort_compare(vm, &right[j], &left[i], compare)? < 0.0 {
            out.push(right[j].clone());
            j += 1;
        } else {
            out.push(left[i].clone());
            i += 1;
        }
    }
    out.extend_from_slice(&left[i..]);
    out.extend_from_slice(&right[j..]);
    Ok(out)
}

fn sort_compare(vm: &mut Vm, a: &Value, b: &Value, compare: &Value) -> Result<f64, Value> {
    match (a.is_undefined(), b.is_undefined()) {
        (true, true) => return Ok(0.0),
        (true, false) => return Ok(1.0),
        (false, true) => return Ok(-1.0),
        _ => {}
    }
    if vm.is_callable(compare) {
        let r = vm.call(compare, Value::Undefined, vec![a.clone(), b.clone()])?;
        let n = vm.to_number(&r)?;
        return Ok(if n.is_nan() { 0.0 } else { n });
    }
    let (x, y) = (vm.to_str(a)?, vm.to_str(b)?);
    Ok(match x.units.cmp(&y.units) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    })
}

// ---------------------------------------------------------------- String

fn string(vm: &mut Vm) {
    let proto = vm.realm.string_proto;
    let ctor = constructor(vm, "String", 1, string_ctor, proto);
    method(vm, ctor, "fromCharCode", 1, |vm, c| {
        let mut units = Vec::new();
        for a in &c.args {
            units.push(vm.to_uint32(a)? as u16);
        }
        Ok(Value::String(JsString::new(units)))
    });
    let own_string = |vm: &mut Vm, c: &NativeCall| -> R {
        match &c.this {
            Value::String(s) => Ok(Value::String(s.clone())),
            Value::Object(o) => match &vm.heap.get(*o).kind {
                Kind::String(s) => Ok(Value::String(s.clone())),
                _ => vm.throw(ErrorKind::Type, "String.prototype.toString needs a string"),
            },
            _ => vm.throw(ErrorKind::Type, "String.prototype.toString needs a string"),
        }
    };
    method(vm, proto, "toString", 0, own_string);
    method(vm, proto, "valueOf", 0, own_string);
    method(vm, proto, "charAt", 1, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let i = vm.to_number(&c.arg(0))?;
        let i = if i.is_nan() { 0.0 } else { i.trunc() };
        Ok(
            match (i >= 0.0).then(|| s.units.get(i as usize)).flatten() {
                Some(u) => Value::String(JsString::new(vec![*u])),
                None => str_value(""),
            },
        )
    });
    method(vm, proto, "charCodeAt", 1, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let i = vm.to_number(&c.arg(0))?;
        let i = if i.is_nan() { 0.0 } else { i.trunc() };
        Ok(Value::Number(
            (i >= 0.0)
                .then(|| s.units.get(i as usize))
                .flatten()
                .map_or(f64::NAN, |u| f64::from(*u)),
        ))
    });
    method(vm, proto, "concat", 1, |vm, c| {
        let mut out = vm.to_str(&c.this)?.units.to_vec();
        for a in &c.args {
            out.extend_from_slice(&vm.to_str(a)?.units);
        }
        Ok(Value::String(JsString::new(out)))
    });
    method(vm, proto, "indexOf", 1, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let needle = vm.to_str(&c.arg(0))?;
        let from = relative_from(vm.to_number(&c.arg(1))?, s.units.len());
        Ok(Value::Number(
            find(&s.units, &needle.units, from).map_or(-1.0, |i| i as f64),
        ))
    });
    method(vm, proto, "lastIndexOf", 1, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let needle = vm.to_str(&c.arg(0))?;
        let n = vm.to_number(&c.arg(1))?;
        let from = if n.is_nan() {
            s.units.len()
        } else {
            n.max(0.0).min(s.units.len() as f64) as usize
        };
        let last = (0..=from.min(s.units.len().saturating_sub(needle.units.len())))
            .rev()
            .find(|&i| s.units[i..].starts_with(&needle.units));
        Ok(Value::Number(last.map_or(-1.0, |i| i as f64)))
    });
    method(vm, proto, "localeCompare", 1, |vm, c| {
        let a = vm.to_str(&c.this)?;
        let b = vm.to_str(&c.arg(0))?;
        Ok(Value::Number(match a.to_rust().cmp(&b.to_rust()) {
            std::cmp::Ordering::Less => -1.0,
            std::cmp::Ordering::Equal => 0.0,
            std::cmp::Ordering::Greater => 1.0,
        }))
    });
    method(vm, proto, "slice", 2, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let (a, b) = range(vm, s.units.len(), &c.arg(0), &c.arg(1))?;
        Ok(Value::String(JsString::new(s.units[a..b.max(a)].to_vec())))
    });
    method(vm, proto, "substring", 2, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let len = s.units.len();
        let clamp = |n: f64| {
            if n.is_nan() {
                0
            } else {
                n.max(0.0).min(len as f64) as usize
            }
        };
        let a = clamp(vm.to_number(&c.arg(0))?);
        let b = match c.arg(1) {
            Value::Undefined | Value::Hole => len,
            v => clamp(vm.to_number(&v)?),
        };
        let (a, b) = (a.min(b), a.max(b));
        Ok(Value::String(JsString::new(s.units[a..b].to_vec())))
    });
    method(vm, proto, "substr", 2, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let len = s.units.len();
        let start = relative(vm.to_number(&c.arg(0))?, len);
        let count = match c.arg(1) {
            Value::Undefined | Value::Hole => len - start,
            v => {
                let n = vm.to_number(&v)?;
                if n.is_nan() {
                    0
                } else {
                    n.max(0.0).min((len - start) as f64) as usize
                }
            }
        };
        Ok(Value::String(JsString::new(
            s.units[start..start + count].to_vec(),
        )))
    });
    let lower = |vm: &mut Vm, c: &NativeCall| -> R {
        let s = vm.to_str(&c.this)?;
        Ok(str_value(&s.to_rust().to_lowercase()))
    };
    let upper = |vm: &mut Vm, c: &NativeCall| -> R {
        let s = vm.to_str(&c.this)?;
        Ok(str_value(&s.to_rust().to_uppercase()))
    };
    method(vm, proto, "toLowerCase", 0, lower);
    method(vm, proto, "toLocaleLowerCase", 0, lower);
    method(vm, proto, "toUpperCase", 0, upper);
    method(vm, proto, "toLocaleUpperCase", 0, upper);
    method(vm, proto, "split", 2, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let limit = match c.arg(1) {
            Value::Undefined | Value::Hole => u32::MAX,
            v => vm.to_uint32(&v)?,
        } as usize;
        let parts: Vec<Value> = match c.arg(0) {
            Value::Undefined | Value::Hole => vec![Value::String(s.clone())],
            sep => {
                let sep = vm.to_str(&sep)?;
                if sep.units.is_empty() {
                    s.units
                        .iter()
                        .map(|u| Value::String(JsString::new(vec![*u])))
                        .collect()
                } else {
                    let mut out = Vec::new();
                    let mut from = 0;
                    while let Some(i) = find(&s.units, &sep.units, from) {
                        out.push(Value::String(JsString::new(s.units[from..i].to_vec())));
                        from = i + sep.units.len();
                    }
                    out.push(Value::String(JsString::new(s.units[from..].to_vec())));
                    out
                }
            }
        };
        let parts = parts.into_iter().take(limit).collect();
        Ok(Value::Object(vm.new_array(parts)))
    });
    method(vm, proto, "replace", 2, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let pattern = vm.to_str(&c.arg(0))?;
        let Some(at) = find(&s.units, &pattern.units, 0) else {
            return Ok(Value::String(s));
        };
        let matched = &s.units[at..at + pattern.units.len()];
        let replacement: Vec<u16> = match c.arg(1) {
            f if vm.is_callable(&f) => {
                let r = vm.call(
                    &f,
                    Value::Undefined,
                    vec![
                        Value::String(JsString::new(matched.to_vec())),
                        Value::Number(at as f64),
                        Value::String(s.clone()),
                    ],
                )?;
                vm.to_str(&r)?.units.to_vec()
            }
            v => {
                let r = vm.to_str(&v)?;
                expand_replacement(
                    &r.units,
                    matched,
                    &s.units[..at],
                    &s.units[at + matched.len()..],
                )
            }
        };
        let mut out = s.units[..at].to_vec();
        out.extend(replacement);
        out.extend_from_slice(&s.units[at + matched.len()..]);
        Ok(Value::String(JsString::new(out)))
    });
}

fn string_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    let s = if c.args.is_empty() {
        JsString::new(Vec::new())
    } else {
        vm.to_str(&c.arg(0))?
    };
    if c.construct {
        let proto = vm.realm.string_proto;
        return Ok(Value::Object(vm.heap.alloc(Object::new(
            Some(proto),
            Class::String,
            Kind::String(s),
        ))));
    }
    Ok(Value::String(s))
}

fn relative_from(n: f64, len: usize) -> usize {
    if n.is_nan() {
        0
    } else {
        n.max(0.0).min(len as f64) as usize
    }
}

fn find(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= haystack.len()).then_some(from);
    }
    (from..=haystack.len().checked_sub(needle.len())?).find(|&i| haystack[i..].starts_with(needle))
}

/// `$&`, `` $` ``, `$'` and `$$` in a replacement string.
fn expand_replacement(r: &[u16], matched: &[u16], before: &[u16], after: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < r.len() {
        if r[i] == u16::from(b'$') && i + 1 < r.len() {
            match r[i + 1] {
                x if x == u16::from(b'$') => out.push(x),
                x if x == u16::from(b'&') => out.extend_from_slice(matched),
                x if x == u16::from(b'`') => out.extend_from_slice(before),
                x if x == u16::from(b'\'') => out.extend_from_slice(after),
                _ => {
                    out.push(r[i]);
                    i += 1;
                    continue;
                }
            }
            i += 2;
        } else {
            out.push(r[i]);
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------- Number

fn this_number(vm: &mut Vm, this: &Value) -> Result<f64, Value> {
    match this {
        Value::Number(n) => Ok(*n),
        Value::Object(o) => match vm.heap.get(*o).kind {
            Kind::Number(n) => Ok(n),
            _ => vm.throw(ErrorKind::Type, "not a number"),
        },
        _ => vm.throw(ErrorKind::Type, "not a number"),
    }
}

fn number(vm: &mut Vm) {
    let proto = vm.realm.number_proto;
    let ctor = constructor(vm, "Number", 1, number_ctor, proto);
    let fixed = READ_ONLY | DONT_ENUM | DONT_DELETE;
    vm.define(ctor, "MAX_VALUE", Value::Number(f64::MAX), fixed);
    vm.define(ctor, "MIN_VALUE", Value::Number(5e-324), fixed);
    vm.define(ctor, "NaN", Value::Number(f64::NAN), fixed);
    vm.define(
        ctor,
        "NEGATIVE_INFINITY",
        Value::Number(f64::NEG_INFINITY),
        fixed,
    );
    vm.define(
        ctor,
        "POSITIVE_INFINITY",
        Value::Number(f64::INFINITY),
        fixed,
    );
    method(vm, proto, "toString", 1, |vm, c| {
        let n = this_number(vm, &c.this)?;
        let radix = match c.arg(0) {
            Value::Undefined | Value::Hole => 10,
            v => vm.to_int32(&v)?,
        };
        if !(2..=36).contains(&radix) {
            return vm.throw(ErrorKind::Range, "Bad radix");
        }
        Ok(str_value(&if radix == 10 {
            number_to_string(n)
        } else {
            to_radix(n, radix as u32)
        }))
    });
    method(vm, proto, "toLocaleString", 0, |vm, c| {
        let n = this_number(vm, &c.this)?;
        Ok(str_value(&number_to_string(n)))
    });
    method(vm, proto, "valueOf", 0, |vm, c| {
        Ok(Value::Number(this_number(vm, &c.this)?))
    });
    method(vm, proto, "toFixed", 1, |vm, c| {
        let n = this_number(vm, &c.this)?;
        let digits = vm.to_number(&c.arg(0))?;
        let digits = if digits.is_nan() { 0.0 } else { digits.trunc() };
        if !(0.0..=20.0).contains(&digits) {
            return vm.throw(ErrorKind::Range, "Bad precision");
        }
        if !n.is_finite() || n.abs() >= 1e21 {
            return Ok(str_value(&number_to_string(n)));
        }
        Ok(str_value(&format!("{:.*}", digits as usize, n)))
    });
    method(vm, proto, "toExponential", 1, |vm, c| {
        let n = this_number(vm, &c.this)?;
        if !n.is_finite() {
            return Ok(str_value(&number_to_string(n)));
        }
        let text = match c.arg(0) {
            Value::Undefined | Value::Hole => format!("{n:e}"),
            v => {
                let d = vm.to_number(&v)?.trunc();
                if !(0.0..=20.0).contains(&d) {
                    return vm.throw(ErrorKind::Range, "Bad precision");
                }
                format!("{:.*e}", d as usize, n)
            }
        };
        Ok(str_value(&es_exponent(&text)))
    });
    method(vm, proto, "toPrecision", 1, |vm, c| {
        let n = this_number(vm, &c.this)?;
        let p = match c.arg(0) {
            Value::Undefined | Value::Hole => return Ok(str_value(&number_to_string(n))),
            v => vm.to_number(&v)?.trunc(),
        };
        if !n.is_finite() {
            return Ok(str_value(&number_to_string(n)));
        }
        if !(1.0..=21.0).contains(&p) {
            return vm.throw(ErrorKind::Range, "Bad precision");
        }
        let p = p as usize;
        let e = if n == 0.0 {
            0
        } else {
            n.abs().log10().floor() as i32
        };
        Ok(str_value(&if e < -6 || e >= p as i32 {
            es_exponent(&format!("{:.*e}", p - 1, n))
        } else {
            format!("{:.*}", (p as i32 - 1 - e).max(0) as usize, n)
        }))
    });
}

/// Rust's `1.5e3` as ES `1.5e+3`.
fn es_exponent(text: &str) -> String {
    match text.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => text.to_owned(),
    }
}

fn number_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    let n = if c.args.is_empty() {
        0.0
    } else {
        vm.to_number(&c.arg(0))?
    };
    if c.construct {
        let proto = vm.realm.number_proto;
        return Ok(Value::Object(vm.heap.alloc(Object::new(
            Some(proto),
            Class::Number,
            Kind::Number(n),
        ))));
    }
    Ok(Value::Number(n))
}

// ---------------------------------------------------------------- Boolean

fn boolean(vm: &mut Vm) {
    let proto = vm.realm.boolean_proto;
    constructor(vm, "Boolean", 1, boolean_ctor, proto);
    let this_bool = |vm: &mut Vm, this: &Value| -> Result<bool, Value> {
        match this {
            Value::Bool(b) => Ok(*b),
            Value::Object(o) => match vm.heap.get(*o).kind {
                Kind::Boolean(b) => Ok(b),
                _ => vm.throw(ErrorKind::Type, "not a boolean"),
            },
            _ => vm.throw(ErrorKind::Type, "not a boolean"),
        }
    };
    let _ = this_bool;
    method(vm, proto, "toString", 0, |vm, c| {
        let b = match &c.this {
            Value::Bool(b) => *b,
            Value::Object(o) => match vm.heap.get(*o).kind {
                Kind::Boolean(b) => b,
                _ => return vm.throw(ErrorKind::Type, "not a boolean"),
            },
            _ => return vm.throw(ErrorKind::Type, "not a boolean"),
        };
        Ok(str_value(if b { "true" } else { "false" }))
    });
    method(vm, proto, "valueOf", 0, |vm, c| {
        Ok(Value::Bool(match &c.this {
            Value::Bool(b) => *b,
            Value::Object(o) => match vm.heap.get(*o).kind {
                Kind::Boolean(b) => b,
                _ => return vm.throw(ErrorKind::Type, "not a boolean"),
            },
            _ => return vm.throw(ErrorKind::Type, "not a boolean"),
        }))
    });
}

fn boolean_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    let b = vm.to_boolean(&c.arg(0));
    if c.construct {
        let proto = vm.realm.boolean_proto;
        return Ok(Value::Object(vm.heap.alloc(Object::new(
            Some(proto),
            Class::Boolean,
            Kind::Boolean(b),
        ))));
    }
    Ok(Value::Bool(b))
}

// ---------------------------------------------------------------- Math

fn math(vm: &mut Vm) {
    let proto = vm.realm.object_proto;
    let m = vm
        .heap
        .alloc(Object::new(Some(proto), Class::Math, Kind::Ordinary));
    let g = vm.realm.global;
    vm.define(g, "Math", Value::Object(m), DONT_ENUM);
    let fixed = READ_ONLY | DONT_ENUM | DONT_DELETE;
    for (name, v) in [
        ("E", std::f64::consts::E),
        ("LN10", std::f64::consts::LN_10),
        ("LN2", std::f64::consts::LN_2),
        ("LOG2E", std::f64::consts::LOG2_E),
        ("LOG10E", std::f64::consts::LOG10_E),
        ("PI", std::f64::consts::PI),
        ("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
        ("SQRT2", std::f64::consts::SQRT_2),
    ] {
        vm.define(m, name, Value::Number(v), fixed);
    }
    macro_rules! unary {
        ($name:literal, $f:expr) => {
            method(vm, m, $name, 1, |vm, c| {
                let x = vm.to_number(&c.arg(0))?;
                let f: fn(f64) -> f64 = $f;
                Ok(Value::Number(f(x)))
            });
        };
    }
    unary!("abs", f64::abs);
    unary!("acos", f64::acos);
    unary!("asin", f64::asin);
    unary!("atan", f64::atan);
    unary!("ceil", f64::ceil);
    unary!("cos", f64::cos);
    unary!("exp", f64::exp);
    unary!("floor", f64::floor);
    unary!("log", f64::ln);
    unary!("sin", f64::sin);
    unary!("sqrt", f64::sqrt);
    unary!("tan", f64::tan);
    // ES rounds half up (-2.5 → -2).
    unary!("round", |x| if x.is_finite() {
        (x + 0.5).floor()
    } else {
        x
    });
    method(vm, m, "atan2", 2, |vm, c| {
        let (y, x) = (vm.to_number(&c.arg(0))?, vm.to_number(&c.arg(1))?);
        Ok(Value::Number(y.atan2(x)))
    });
    method(vm, m, "pow", 2, |vm, c| {
        let (x, y) = (vm.to_number(&c.arg(0))?, vm.to_number(&c.arg(1))?);
        Ok(Value::Number(
            if y.is_nan() || (x.abs() == 1.0 && y.is_infinite()) {
                f64::NAN
            } else {
                x.powf(y)
            },
        ))
    });
    method(vm, m, "max", 2, |vm, c| {
        let mut r = f64::NEG_INFINITY;
        for a in &c.args {
            let x = vm.to_number(a)?;
            if x.is_nan() {
                return Ok(Value::Number(f64::NAN));
            }
            r = r.max(x);
        }
        Ok(Value::Number(r))
    });
    method(vm, m, "min", 2, |vm, c| {
        let mut r = f64::INFINITY;
        for a in &c.args {
            let x = vm.to_number(a)?;
            if x.is_nan() {
                return Ok(Value::Number(f64::NAN));
            }
            r = r.min(x);
        }
        Ok(Value::Number(r))
    });
    method(vm, m, "random", 0, |_, _| Ok(Value::Number(random())));
}

fn random() -> f64 {
    use std::cell::Cell;
    use std::time::{SystemTime, UNIX_EPOCH};
    thread_local! {
        static STATE: Cell<u64> = Cell::new(
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0x9E37_79B9, |d| d.as_nanos() as u64) | 1
        );
    }
    STATE.with(|s| {
        // xorshift64*
        let mut x = s.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        s.set(x);
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    })
}

// ---------------------------------------------------------------- errors

fn errors(vm: &mut Vm) {
    for kind in ErrorKind::ALL {
        let proto = vm.realm.error_protos[kind as usize];
        let f: NativeFn = match kind {
            ErrorKind::Error => |vm, c| error_ctor(vm, c, ErrorKind::Error),
            ErrorKind::Eval => |vm, c| error_ctor(vm, c, ErrorKind::Eval),
            ErrorKind::Range => |vm, c| error_ctor(vm, c, ErrorKind::Range),
            ErrorKind::Reference => |vm, c| error_ctor(vm, c, ErrorKind::Reference),
            ErrorKind::Syntax => |vm, c| error_ctor(vm, c, ErrorKind::Syntax),
            ErrorKind::Type => |vm, c| error_ctor(vm, c, ErrorKind::Type),
            ErrorKind::Uri => |vm, c| error_ctor(vm, c, ErrorKind::Uri),
            ErrorKind::Io => |vm, c| error_ctor(vm, c, ErrorKind::Io),
            ErrorKind::Internal => |vm, c| error_ctor(vm, c, ErrorKind::Internal),
        };
        constructor(vm, kind.name(), 1, f, proto);
        vm.define(proto, "name", str_value(kind.name()), DONT_ENUM);
        vm.define(proto, "message", str_value(""), DONT_ENUM);
    }
    let base = vm.realm.error_protos[0];
    method(vm, base, "toString", 0, |vm, c| {
        let o = vm.to_object(&c.this)?;
        let n = vm.get(o, Key::Atom(vm.names.name))?;
        let m = vm.get(o, Key::Atom(vm.names.message))?;
        let n = vm.to_str(&n)?.to_rust();
        let m = vm.to_str(&m)?.to_rust();
        Ok(str_value(&if m.is_empty() {
            n
        } else {
            format!("{n}: {m}")
        }))
    });
}

fn error_ctor(vm: &mut Vm, c: &NativeCall, kind: ErrorKind) -> R {
    let message = match c.arg(0) {
        Value::Undefined | Value::Hole => None,
        v => Some(vm.to_str(&v)?),
    };
    let e = vm.new_error(kind, "");
    let Value::Object(o) = e else { unreachable!() };
    let m = vm.names.message;
    match message {
        Some(s) => vm
            .heap
            .get_mut(o)
            .props
            .set(Key::Atom(m), Value::String(s), DONT_ENUM),
        None => {
            vm.heap.get_mut(o).props.remove(Key::Atom(m));
        }
    }
    Ok(e)
}

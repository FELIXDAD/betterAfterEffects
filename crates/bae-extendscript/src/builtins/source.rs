//! `toSource()` and `uneval()`: values as the source text that makes them
//! again, in Mozilla's forms as AE has them (`({a:1, b:"x", c:[1, 2]})`).

use super::{R, method};
use crate::heap::*;
use crate::number::number_to_string;
use crate::vm::{ErrorKind, MAX_NESTED, Vm, str_value};

pub fn install(vm: &mut Vm) {
    let g = vm.realm.global;
    method(vm, g, "uneval", 1, |vm, c| {
        let mut out = String::new();
        write(vm, &c.arg(0), &mut out, true, &mut Vec::new())?;
        Ok(str_value(&out))
    });
    let object_proto = vm.realm.object_proto;
    method(vm, object_proto, "toSource", 0, to_source);
    let to_source_key = key(vm, "toSource");
    vm.realm.object_to_source = match vm.get_own(object_proto, to_source_key) {
        Some(Value::Object(f)) => f,
        _ => unreachable!(),
    };
}

fn key(vm: &mut Vm, name: &str) -> Key {
    Key::Atom(vm.atoms.intern_str(name))
}

fn to_source(vm: &mut Vm, c: &crate::vm::NativeCall) -> R {
    let mut out = String::new();
    // Primitives show as their wrapper objects: `(new Number(5))`.
    match &c.this {
        Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            let o = vm.to_object(&c.this)?;
            write(vm, &Value::Object(o), &mut out, true, &mut Vec::new())?;
        }
        v => write(vm, v, &mut out, true, &mut Vec::new())?,
    }
    Ok(str_value(&out))
}

/// A function as `toSource` gives it: a `.jsx` function's text, else
/// `function name() { [native code] }` (natives and JSXBIN code, whose
/// source is never shown).
pub fn function_text(vm: &mut Vm, f: Obj) -> Result<String, Value> {
    if let Some(text) = vm.function_source(f) {
        return Ok(text.to_owned());
    }
    let name = Key::Atom(vm.names.name);
    let n = vm.get(f, name)?;
    let n = vm.to_str(&n)?.to_rust();
    Ok(format!("function {n}() {{\n    [native code]\n}}"))
}

fn quote(units: &[u16], out: &mut String) {
    out.push('"');
    for &u in units {
        match u {
            0x22 => out.push_str("\\\""),
            0x5C => out.push_str("\\\\"),
            0x0A => out.push_str("\\n"),
            0x0D => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0C => out.push_str("\\f"),
            0x0B => out.push_str("\\v"),
            0x20..=0x7E => out.push(char::from(u as u8)),
            0..=0xFF => out.push_str(&format!("\\x{u:02X}")),
            _ => out.push_str(&format!("\\u{u:04X}")),
        }
    }
    out.push('"');
}

const RESERVED: [&str; 26] = [
    "break",
    "case",
    "catch",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "finally",
    "for",
    "function",
    "if",
    "in",
    "instanceof",
    "new",
    "return",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "const",
];

/// A property name: bare when it is an identifier or an index.
fn name(key: Key, vm: &Vm, out: &mut String) {
    let text = match key {
        Key::Index(i) => {
            out.push_str(&i.to_string());
            return;
        }
        Key::Atom(a) => vm.atoms.name(a).clone(),
    };
    let s = text.to_rust();
    let mut chars = s.chars();
    let identifier = chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        && !RESERVED.contains(&s.as_str());
    if identifier {
        out.push_str(&s);
    } else {
        quote(&text.units, out);
    }
}

/// `v` as source; `top`: the outermost value (only it gets the parens of
/// an object literal). `seen`: objects being written (a cycle shows as
/// `{}`).
fn write(
    vm: &mut Vm,
    v: &Value,
    out: &mut String,
    top: bool,
    seen: &mut Vec<Obj>,
) -> Result<(), Value> {
    vm.goes_on()?;
    vm.room(out.len())?;
    let o = match v {
        Value::Undefined | Value::Hole => {
            out.push_str("(void 0)");
            return Ok(());
        }
        Value::Null => {
            out.push_str("null");
            return Ok(());
        }
        Value::Bool(b) => {
            out.push_str(if *b { "true" } else { "false" });
            return Ok(());
        }
        Value::Number(n) => {
            out.push_str(&number_to_string(*n));
            return Ok(());
        }
        Value::String(s) => {
            quote(&s.units, out);
            return Ok(());
        }
        Value::Object(o) => *o,
    };
    if seen.contains(&o) {
        out.push_str("{}");
        return Ok(());
    }
    // An object with its own toSource (a class's) writes itself.
    let to_source_key = key(vm, "toSource");
    let f = vm.get(o, to_source_key)?;
    if !top
        && let Value::Object(f) = f
        && f != vm.realm.object_to_source
        && vm.is_callable(&Value::Object(f))
    {
        let r = vm.call(&Value::Object(f), v.clone(), Vec::new())?;
        out.push_str(&vm.to_str(&r)?.to_rust());
        return Ok(());
    }
    let wrapped = |out: &mut String, name: &str, inner: &str| {
        out.push_str(&format!("(new {name}({inner}))"));
    };
    match &vm.heap.get(o).kind {
        Kind::Closure { .. } | Kind::Native { .. } => {
            let text = function_text(vm, o)?;
            out.push_str(&text);
            return Ok(());
        }
        Kind::Date(t) => {
            wrapped(out, "Date", &number_to_string(*t));
            return Ok(());
        }
        Kind::RegExp(re) => {
            out.push('/');
            out.push_str(&re.source.to_rust());
            out.push('/');
            out.push_str(&re.flags.text());
            return Ok(());
        }
        Kind::Boolean(b) => {
            wrapped(out, "Boolean", if *b { "true" } else { "false" });
            return Ok(());
        }
        Kind::Number(n) => {
            wrapped(out, "Number", &number_to_string(*n));
            return Ok(());
        }
        Kind::String(s) => {
            let mut q = String::new();
            quote(&s.units, &mut q);
            wrapped(out, "String", &q);
            return Ok(());
        }
        _ => {}
    }
    if seen.len() >= MAX_NESTED {
        return vm.throw(ErrorKind::Internal, "Stack overrun");
    }
    seen.push(o);
    if let Kind::Array { .. } = vm.heap.get(o).kind {
        let length = Key::Atom(vm.names.length);
        let n = vm.get(o, length)?;
        let n = vm.to_uint32(&n)?;
        out.push('[');
        for i in 0..n {
            if i > 0 {
                out.push_str(", ");
            }
            if let Some(e) = vm.get_own(o, Key::Index(i)) {
                write(vm, &e, out, false, seen)?;
            }
        }
        out.push(']');
    } else if vm.heap.get(o).class == Class::Error {
        // (new TypeError("message", "file", line))
        let (message, file, line) = (vm.names.message, vm.names.file_name, vm.names.line);
        let name = Key::Atom(vm.names.name);
        let name = vm.get(o, name)?;
        let name = vm.to_str(&name)?.to_rust();
        out.push_str(&format!("(new {name}("));
        for (i, k) in [message, file, line].into_iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let v = vm.get(o, Key::Atom(k))?;
            write(vm, &v, out, false, seen)?;
        }
        out.push_str("))");
    } else {
        if top {
            out.push('(');
        }
        out.push('{');
        let keys: Vec<Key> = vm
            .heap
            .get(o)
            .props
            .iter()
            .filter(|(_, p)| p.flags & DONT_ENUM == 0)
            .map(|(k, _)| k)
            .collect();
        for (i, k) in keys.into_iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            name(k, vm, out);
            out.push(':');
            let v = vm.get(o, k)?;
            write(vm, &v, out, false, seen)?;
        }
        out.push('}');
        if top {
            out.push(')');
        }
    }
    seen.pop();
    Ok(())
}

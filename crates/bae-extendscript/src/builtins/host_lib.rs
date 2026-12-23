//! What BAE's own host code (the AE object model written in JavaScript)
//! uses beyond AE's ExtendScript: Map, Set, JSON, `globalThis`, ES5's
//! `Object.defineProperty` and array methods, and `__lib.indexed` (1-based
//! collections). Only code compiled as host code sees them (its property
//! and global lookups fall back to these when nothing else has the name),
//! so a user script still finds `typeof Map` and `typeof [].map`
//! undefined, as in AE.

use std::collections::HashMap;

use super::{R, list, method};
use crate::heap::*;
use crate::number::shortest_to_string;
use crate::vm::{ErrorKind, NativeCall, NativeFn, Vm};

/// The hidden names: globals, and members of particular objects
/// (constructors for statics, prototypes for methods).
#[derive(Default)]
pub struct HostLib {
    pub globals: HashMap<Atom, Value>,
    pub members: HashMap<(Obj, Atom), Value>,
}

impl HostLib {
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.globals.values().chain(self.members.values())
    }
}

fn hidden(vm: &mut Vm, owner: Obj, name: &str, length: u32, f: NativeFn) {
    let fo = vm.new_native(name, length, f, false);
    let a = vm.atoms.intern_str(name);
    vm.host_lib.members.insert((owner, a), Value::Object(fo));
}

fn hidden_global(vm: &mut Vm, name: &str, v: Value) {
    let a = vm.atoms.intern_str(name);
    vm.host_lib.globals.insert(a, v);
}

pub fn install(vm: &mut Vm) {
    let g = vm.realm.global;
    hidden_global(vm, "globalThis", Value::Object(g));

    let json = vm.new_object();
    method(vm, json, "parse", 2, json_parse);
    method(vm, json, "stringify", 3, json_stringify);
    hidden_global(vm, "JSON", Value::Object(json));

    let lib = vm.new_object();
    method(vm, lib, "indexed", 2, |vm, c| {
        let Value::Object(base) = c.arg(0) else {
            return vm.throw(ErrorKind::Type, "indexed needs an object");
        };
        let o = vm.heap.alloc(Object::new(
            Some(base),
            Class::Object,
            Kind::Indexed(c.arg(1)),
        ));
        Ok(Value::Object(o))
    });
    hidden_global(vm, "__lib", Value::Object(lib));

    for (name, set) in [("Map", false), ("Set", true)] {
        let proto = vm.new_object();
        let ctor: NativeFn = if set { set_ctor } else { map_ctor };
        let c = vm.new_native(name, 0, ctor, true);
        vm.define(
            c,
            "prototype",
            Value::Object(proto),
            READ_ONLY | DONT_ENUM | DONT_DELETE,
        );
        vm.define(proto, "constructor", Value::Object(c), DONT_ENUM);
        method(vm, proto, "has", 1, |vm, c| {
            let key = map_key(&c.arg(0));
            Ok(Value::Bool(this_map(vm, &c.this)?.index.contains_key(&key)))
        });
        method(vm, proto, "delete", 1, |vm, c| {
            let key = map_key(&c.arg(0));
            let m = this_map(vm, &c.this)?;
            Ok(Value::Bool(match m.index.remove(&key) {
                Some(i) => {
                    m.entries[i] = None;
                    true
                }
                None => false,
            }))
        });
        method(vm, proto, "clear", 0, |vm, c| {
            *this_map(vm, &c.this)? = MapData::default();
            Ok(Value::Undefined)
        });
        method(vm, proto, "forEach", 1, |vm, c| {
            let entries: Vec<(Value, Value)> = this_map(vm, &c.this)?
                .entries
                .iter()
                .flatten()
                .cloned()
                .collect();
            let f = c.arg(0);
            for (k, v) in entries {
                vm.call(&f, Value::Undefined, vec![v, k, c.this.clone()])?;
            }
            Ok(Value::Undefined)
        });
        if set {
            method(vm, proto, "add", 1, |vm, c| {
                let v = c.arg(0);
                this_map(vm, &c.this)?.insert(v.clone(), v);
                Ok(c.this.clone())
            });
        } else {
            method(vm, proto, "get", 1, |vm, c| {
                let key = map_key(&c.arg(0));
                let m = this_map(vm, &c.this)?;
                Ok(match m.index.get(&key) {
                    Some(&i) => m.entries[i].as_ref().unwrap().1.clone(),
                    None => Value::Undefined,
                })
            });
            method(vm, proto, "set", 2, |vm, c| {
                this_map(vm, &c.this)?.insert(c.arg(0), c.arg(1));
                Ok(c.this.clone())
            });
        }
        let size = vm.new_native(
            "size",
            0,
            |vm, c| Ok(Value::Number(this_map(vm, &c.this)?.index.len() as f64)),
            false,
        );
        let key = Key::Atom(vm.atoms.intern_str("size"));
        vm.define_accessor(proto, key, Some(Value::Object(size)), None, DONT_ENUM);
        hidden_global(vm, name, Value::Object(c));
    }

    let object = global_object(vm, "Object");
    hidden(vm, object, "defineProperty", 3, |vm, c| {
        let Value::Object(o) = c.arg(0) else {
            return vm.throw(ErrorKind::Type, "defineProperty needs an object");
        };
        let key = vm.to_key(&c.arg(1))?;
        define_property(vm, o, key, &c.arg(2))?;
        Ok(c.arg(0))
    });
    hidden(vm, object, "defineProperties", 2, |vm, c| {
        let (Value::Object(o), Value::Object(props)) = (c.arg(0), c.arg(1)) else {
            return vm.throw(ErrorKind::Type, "defineProperties needs objects");
        };
        for k in vm.enumerable_own_keys(props) {
            let key = vm.to_key(&k)?;
            let d = vm.get(props, key)?;
            define_property(vm, o, key, &d)?;
        }
        Ok(c.arg(0))
    });
    hidden(vm, object, "getOwnPropertyDescriptor", 2, |vm, c| {
        let Value::Object(o) = c.arg(0) else {
            return Ok(Value::Undefined);
        };
        let key = vm.to_key(&c.arg(1))?;
        let Some(p) = vm.heap.get(o).props.get(key) else {
            return Ok(match vm.get_own(o, key) {
                Some(v) => descriptor(vm, Some(v), None, 0),
                None => Value::Undefined,
            });
        };
        let flags = p.flags;
        Ok(match vm.own_accessor(o, key) {
            Some(pair) => descriptor(vm, None, Some(pair), flags),
            None => {
                let v = p.value.clone();
                descriptor(vm, Some(v), None, flags)
            }
        })
    });
    hidden(vm, object, "create", 2, |vm, c| {
        let proto = match c.arg(0) {
            Value::Object(p) => Some(p),
            Value::Null => None,
            _ => return vm.throw(ErrorKind::Type, "Object.create needs an object or null"),
        };
        let o = vm
            .heap
            .alloc(Object::new(proto, Class::Object, Kind::Ordinary));
        if let Value::Object(props) = c.arg(1) {
            for k in vm.enumerable_own_keys(props) {
                let key = vm.to_key(&k)?;
                let d = vm.get(props, key)?;
                define_property(vm, o, key, &d)?;
            }
        }
        Ok(Value::Object(o))
    });
    hidden(vm, object, "freeze", 1, |vm, c| {
        if let Value::Object(o) = c.arg(0) {
            let keys: Vec<Key> = vm.heap.get(o).props.iter().map(|(k, _)| k).collect();
            for k in keys {
                vm.heap
                    .get_mut(o)
                    .props
                    .add_flags(k, READ_ONLY | DONT_DELETE);
            }
        }
        Ok(c.arg(0))
    });
    hidden(vm, object, "assign", 2, |vm, c| {
        let Value::Object(target) = c.arg(0) else {
            return vm.throw(ErrorKind::Type, "assign needs an object");
        };
        for source in c.args.iter().skip(1) {
            if let Value::Object(s) = source {
                for k in vm.enumerable_own_keys(*s) {
                    let key = vm.to_key(&k)?;
                    let v = vm.get(*s, key)?;
                    vm.put(target, key, v)?;
                }
            }
        }
        Ok(c.arg(0))
    });
    hidden(vm, object, "setPrototypeOf", 2, |vm, c| {
        if let Value::Object(o) = c.arg(0) {
            let proto = Key::Atom(vm.names.proto);
            vm.put(o, proto, c.arg(1))?;
        }
        Ok(c.arg(0))
    });
    hidden(vm, object, "getPrototypeOf", 1, |vm, c| {
        let o = vm.to_object(&c.arg(0))?;
        Ok(vm.heap.get(o).proto.map_or(Value::Null, Value::Object))
    });
    hidden(vm, object, "keys", 1, |vm, c| {
        let o = vm.to_object(&c.arg(0))?;
        let keys = vm.enumerable_own_keys(o);
        Ok(Value::Object(vm.new_array(keys)))
    });

    let array = global_object(vm, "Array");
    hidden(vm, array, "isArray", 1, |vm, c| {
        Ok(Value::Bool(
            matches!(c.arg(0), Value::Object(o) if matches!(vm.heap.get(o).kind, Kind::Array { .. })),
        ))
    });
    hidden(vm, array, "from", 2, |vm, c| {
        let items = array_like(vm, &c.arg(0))?;
        let f = c.arg(1);
        let items = if vm.is_callable(&f) {
            let mut out = Vec::with_capacity(items.len());
            for (i, v) in items.into_iter().enumerate() {
                out.push(vm.call(&f, Value::Undefined, vec![v, Value::Number(i as f64)])?);
            }
            out
        } else {
            items
        };
        Ok(Value::Object(vm.new_array(items)))
    });
    let number = global_object(vm, "Number");
    hidden(vm, number, "isInteger", 1, |_, c| {
        Ok(Value::Bool(
            matches!(c.arg(0), Value::Number(n) if n.is_finite() && n.trunc() == n),
        ))
    });
    hidden(vm, number, "isFinite", 1, |_, c| {
        Ok(Value::Bool(
            matches!(c.arg(0), Value::Number(n) if n.is_finite()),
        ))
    });

    let ap = vm.realm.array_proto;
    hidden(vm, ap, "map", 1, |vm, c| {
        let (items, f) = (this_items(vm, &c.this)?, c.arg(0));
        let mut out = Vec::with_capacity(items.len());
        for (i, v) in items.into_iter().enumerate() {
            out.push(vm.call(
                &f,
                c.arg(1),
                vec![v, Value::Number(i as f64), c.this.clone()],
            )?);
        }
        Ok(Value::Object(vm.new_array(out)))
    });
    hidden(vm, ap, "forEach", 1, |vm, c| {
        let (items, f) = (this_items(vm, &c.this)?, c.arg(0));
        for (i, v) in items.into_iter().enumerate() {
            vm.call(
                &f,
                c.arg(1),
                vec![v, Value::Number(i as f64), c.this.clone()],
            )?;
        }
        Ok(Value::Undefined)
    });
    hidden(vm, ap, "filter", 1, |vm, c| {
        let (items, f) = (this_items(vm, &c.this)?, c.arg(0));
        let mut out = Vec::new();
        for (i, v) in items.into_iter().enumerate() {
            let keep = vm.call(
                &f,
                c.arg(1),
                vec![v.clone(), Value::Number(i as f64), c.this.clone()],
            )?;
            if vm.to_boolean(&keep) {
                out.push(v);
            }
        }
        Ok(Value::Object(vm.new_array(out)))
    });
    hidden(vm, ap, "find", 1, |vm, c| {
        let (items, f) = (this_items(vm, &c.this)?, c.arg(0));
        for (i, v) in items.into_iter().enumerate() {
            let hit = vm.call(
                &f,
                c.arg(1),
                vec![v.clone(), Value::Number(i as f64), c.this.clone()],
            )?;
            if vm.to_boolean(&hit) {
                return Ok(v);
            }
        }
        Ok(Value::Undefined)
    });
    hidden(vm, ap, "some", 1, |vm, c| {
        let (items, f) = (this_items(vm, &c.this)?, c.arg(0));
        for (i, v) in items.into_iter().enumerate() {
            let hit = vm.call(
                &f,
                c.arg(1),
                vec![v, Value::Number(i as f64), c.this.clone()],
            )?;
            if vm.to_boolean(&hit) {
                return Ok(Value::Bool(true));
            }
        }
        Ok(Value::Bool(false))
    });
    hidden(vm, ap, "indexOf", 1, |vm, c| {
        let items = this_items(vm, &c.this)?;
        let wanted = c.arg(0);
        Ok(Value::Number(
            items
                .iter()
                .position(|v| vm.strict_equals(v, &wanted))
                .map_or(-1.0, |i| i as f64),
        ))
    });
    hidden(vm, ap, "fill", 1, |vm, c| {
        let Value::Object(o) = c.this else {
            return Ok(c.this.clone());
        };
        let length = Key::Atom(vm.names.length);
        let n = vm.get(o, length)?;
        for i in 0..vm.to_uint32(&n)? {
            vm.put(o, Key::Index(i), c.arg(0))?;
        }
        Ok(c.this.clone())
    });
    let sp = vm.realm.string_proto;
    hidden(vm, sp, "padStart", 2, |vm, c| {
        let s = vm.to_str(&c.this)?;
        let target = vm.to_number(&c.arg(0))?.max(0.0) as usize;
        let fill = match c.arg(1) {
            Value::Undefined => vec![u16::from(b' ')],
            v => vm.to_str(&v)?.units.to_vec(),
        };
        if s.units.len() >= target || fill.is_empty() {
            return Ok(Value::String(s));
        }
        let mut out: Vec<u16> = fill
            .iter()
            .copied()
            .cycle()
            .take(target - s.units.len())
            .collect();
        out.extend_from_slice(&s.units);
        Ok(Value::String(JsString::new(out)))
    });
}

fn global_object(vm: &mut Vm, name: &str) -> Obj {
    let g = vm.realm.global;
    let key = Key::Atom(vm.atoms.intern_str(name));
    match vm.get_own(g, key) {
        Some(Value::Object(o)) => o,
        _ => unreachable!("{name} is installed first"),
    }
}

fn this_items(vm: &mut Vm, this: &Value) -> Result<Vec<Value>, Value> {
    array_like(vm, this)
}

fn array_like(vm: &mut Vm, v: &Value) -> Result<Vec<Value>, Value> {
    match v {
        Value::Object(o) => match &vm.heap.get(*o).kind {
            Kind::Map(m) => Ok(m.entries.iter().flatten().map(|(k, _)| k.clone()).collect()),
            _ => list(vm, *o),
        },
        Value::String(s) => Ok(s
            .units
            .iter()
            .map(|u| Value::String(JsString::new(vec![*u])))
            .collect()),
        _ => Ok(Vec::new()),
    }
}

/// `{value, writable, enumerable, configurable}` or `{get, set, …}`.
fn define_property(vm: &mut Vm, o: Obj, key: Key, d: &Value) -> Result<(), Value> {
    let Value::Object(d) = *d else {
        return vm.throw(ErrorKind::Type, "a property descriptor must be an object");
    };
    let flag = |vm: &mut Vm, name: &str| -> Result<bool, Value> {
        let k = Key::Atom(vm.atoms.intern_str(name));
        let v = vm.get(d, k)?;
        Ok(vm.to_boolean(&v))
    };
    let mut flags = 0;
    if !flag(vm, "enumerable")? {
        flags |= DONT_ENUM;
    }
    if !flag(vm, "configurable")? {
        flags |= DONT_DELETE;
    }
    let field = |vm: &mut Vm, name: &str| -> Result<Option<Value>, Value> {
        let k = Key::Atom(vm.atoms.intern_str(name));
        vm.has_property(d, k).then(|| vm.get(d, k)).transpose()
    };
    let (get, set) = (field(vm, "get")?, field(vm, "set")?);
    if get.is_some() || set.is_some() {
        vm.define_accessor(o, key, get, set, flags);
        return Ok(());
    }
    if !flag(vm, "writable")? {
        flags |= READ_ONLY;
    }
    let value = field(vm, "value")?.unwrap_or(Value::Undefined);
    let object = vm.heap.get_mut(o);
    object.props.remove(key);
    object.props.set(key, value, flags);
    Ok(())
}

fn descriptor(vm: &mut Vm, value: Option<Value>, pair: Option<(Value, Value)>, flags: u8) -> Value {
    let d = vm.new_object();
    match (value, pair) {
        (_, Some((get, set))) => {
            vm.define(d, "get", get, 0);
            vm.define(d, "set", set, 0);
        }
        (Some(v), None) => {
            vm.define(d, "value", v, 0);
            vm.define(d, "writable", Value::Bool(flags & READ_ONLY == 0), 0);
        }
        (None, None) => {}
    }
    vm.define(d, "enumerable", Value::Bool(flags & DONT_ENUM == 0), 0);
    vm.define(d, "configurable", Value::Bool(flags & DONT_DELETE == 0), 0);
    Value::Object(d)
}

// ---------------------------------------------------------------- Map, Set

/// Map and Set entries in insertion order (removed ones are `None`).
#[derive(Default)]
pub struct MapData {
    pub entries: Vec<Option<(Value, Value)>>,
    pub index: FxMap<MapKey, usize>,
}

impl MapData {
    fn insert(&mut self, k: Value, v: Value) {
        match self.index.get(&map_key(&k)) {
            Some(&i) => self.entries[i] = Some((k, v)),
            None => {
                self.index.insert(map_key(&k), self.entries.len());
                self.entries.push(Some((k, v)));
            }
        }
    }
}

/// SameValueZero keys.
#[derive(Hash, PartialEq, Eq)]
pub enum MapKey {
    Undefined,
    Null,
    Bool(bool),
    Number(u64),
    String(KeyStr),
    Object(Obj),
}

/// A string key: the string itself, compared and hashed by its characters.
pub struct KeyStr(Str);

impl PartialEq for KeyStr {
    fn eq(&self, other: &Self) -> bool {
        self.0.units == other.0.units
    }
}

impl Eq for KeyStr {}

impl std::hash::Hash for KeyStr {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.0.units.hash(h);
    }
}

fn map_key(v: &Value) -> MapKey {
    match v {
        Value::Undefined | Value::Hole => MapKey::Undefined,
        Value::Null => MapKey::Null,
        Value::Bool(b) => MapKey::Bool(*b),
        // -0 and 0 are one key; every NaN is one key.
        Value::Number(n) if *n == 0.0 => MapKey::Number(0),
        Value::Number(n) if n.is_nan() => MapKey::Number(f64::NAN.to_bits()),
        Value::Number(n) => MapKey::Number(n.to_bits()),
        Value::String(s) => MapKey::String(KeyStr(s.clone())),
        Value::Object(o) => MapKey::Object(*o),
    }
}

fn this_map<'a>(vm: &'a mut Vm, this: &Value) -> Result<&'a mut MapData, Value> {
    if let Value::Object(o) = this
        && matches!(vm.heap.get(*o).kind, Kind::Map(_))
    {
        let Kind::Map(m) = &mut vm.heap.get_mut(*o).kind else {
            unreachable!()
        };
        return Ok(m);
    }
    vm.throw(ErrorKind::Type, "not a Map or Set")
}

fn new_map(vm: &mut Vm, c: &NativeCall) -> Result<Obj, Value> {
    let key = Key::Atom(vm.names.prototype);
    let proto = vm.get(c.callee, key)?.as_object();
    Ok(vm
        .heap
        .alloc(Object::new(proto, Class::Object, Kind::Map(Box::default()))))
}

fn map_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    if !c.construct {
        return vm.throw(ErrorKind::Type, "Map needs new");
    }
    Ok(Value::Object(new_map(vm, c)?))
}

fn set_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    if !c.construct {
        return vm.throw(ErrorKind::Type, "Set needs new");
    }
    let s = new_map(vm, c)?;
    let items = array_like(vm, &c.arg(0))?;
    let Kind::Map(m) = &mut vm.heap.get_mut(s).kind else {
        unreachable!()
    };
    for v in items {
        m.insert(v.clone(), v);
    }
    Ok(Value::Object(s))
}

// ---------------------------------------------------------------- JSON

fn json_parse(vm: &mut Vm, c: &NativeCall) -> R {
    let text = vm.to_str(&c.arg(0))?.to_rust();
    let mut p = JsonParser {
        s: text.as_bytes(),
        i: 0,
    };
    let v = p.value(vm);
    p.ws();
    match v {
        Some(v) if p.i == p.s.len() => Ok(v),
        _ => vm.throw(ErrorKind::Syntax, "JSON.parse: bad JSON"),
    }
}

struct JsonParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl JsonParser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, b: u8) -> bool {
        self.ws();
        let hit = self.s.get(self.i) == Some(&b);
        if hit {
            self.i += 1;
        }
        hit
    }

    fn value(&mut self, vm: &mut Vm) -> Option<Value> {
        self.ws();
        match *self.s.get(self.i)? {
            b'{' => {
                self.i += 1;
                let o = vm.new_object();
                if self.eat(b'}') {
                    return Some(Value::Object(o));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    if !self.eat(b':') {
                        return None;
                    }
                    let v = self.value(vm)?;
                    let key = key_of(&mut vm.atoms, &k);
                    vm.heap.get_mut(o).props.set(key, v, 0);
                    if self.eat(b'}') {
                        return Some(Value::Object(o));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                if self.eat(b']') {
                    return Some(Value::Object(vm.new_array(items)));
                }
                loop {
                    items.push(self.value(vm)?);
                    if self.eat(b']') {
                        return Some(Value::Object(vm.new_array(items)));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'"' => Some(Value::String(JsString::new(self.string()?))),
            b't' => self.word(b"true", Value::Bool(true)),
            b'f' => self.word(b"false", Value::Bool(false)),
            b'n' => self.word(b"null", Value::Null),
            _ => {
                let start = self.i;
                while self.i < self.s.len()
                    && matches!(
                        self.s[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[start..self.i])
                    .ok()?
                    .parse()
                    .ok()
                    .map(Value::Number)
            }
        }
    }

    fn word(&mut self, w: &[u8], v: Value) -> Option<Value> {
        self.s[self.i..].starts_with(w).then(|| {
            self.i += w.len();
            v
        })
    }

    fn string(&mut self) -> Option<Vec<u16>> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let start = self.i;
            while self.i < self.s.len() && !matches!(self.s[self.i], b'"' | b'\\') {
                self.i += 1;
            }
            out.extend(
                std::str::from_utf8(&self.s[start..self.i])
                    .ok()?
                    .encode_utf16(),
            );
            match *self.s.get(self.i)? {
                b'"' => {
                    self.i += 1;
                    return Some(out);
                }
                _ => {
                    let e = *self.s.get(self.i + 1)?;
                    self.i += 2;
                    out.push(match e {
                        b'"' => 0x22,
                        b'\\' => 0x5C,
                        b'/' => 0x2F,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => 10,
                        b'r' => 13,
                        b't' => 9,
                        b'u' => {
                            let hex = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
                            self.i += 4;
                            u16::from_str_radix(hex, 16).ok()?
                        }
                        _ => return None,
                    });
                }
            }
        }
    }
}

/// `v` as JSON text; none for undefined and functions.
pub fn json_text(vm: &mut Vm, v: &Value) -> Result<Option<String>, Value> {
    let mut out = Vec::new();
    Ok(stringify(vm, v, &mut out, &mut Vec::new())?.then(|| String::from_utf16_lossy(&out)))
}

fn json_stringify(vm: &mut Vm, c: &NativeCall) -> R {
    let mut out = Vec::new();
    Ok(if stringify(vm, &c.arg(0), &mut out, &mut Vec::new())? {
        Value::String(JsString::new(out))
    } else {
        Value::Undefined
    })
}

fn quote(units: &[u16], out: &mut Vec<u16>) {
    out.push(u16::from(b'"'));
    for &u in units {
        match u {
            0x22 => out.extend("\\\"".encode_utf16()),
            0x5C => out.extend("\\\\".encode_utf16()),
            0x0A => out.extend("\\n".encode_utf16()),
            0x0D => out.extend("\\r".encode_utf16()),
            0x09 => out.extend("\\t".encode_utf16()),
            0x08 => out.extend("\\b".encode_utf16()),
            0x0C => out.extend("\\f".encode_utf16()),
            0..=0x1F => out.extend(format!("\\u{u:04x}").encode_utf16()),
            _ => out.push(u),
        }
    }
    out.push(u16::from(b'"'));
}

/// Writes `v` as JSON, through its `toJSON` method when it has one;
/// `false` when it has no JSON form (undefined, functions).
fn stringify(
    vm: &mut Vm,
    v: &Value,
    out: &mut Vec<u16>,
    seen: &mut Vec<Obj>,
) -> Result<bool, Value> {
    vm.goes_on()?;
    vm.room(size_of_val(&out[..]))?;
    match vm.to_json_value(v)? {
        Some(v) => write_json(vm, &v, out, seen),
        None => write_json(vm, v, out, seen),
    }
}

fn write_json(
    vm: &mut Vm,
    v: &Value,
    out: &mut Vec<u16>,
    seen: &mut Vec<Obj>,
) -> Result<bool, Value> {
    match v {
        Value::Undefined | Value::Hole => return Ok(false),
        Value::Null => out.extend("null".encode_utf16()),
        Value::Bool(b) => out.extend(if *b { "true" } else { "false" }.encode_utf16()),
        Value::Number(n) if n.is_finite() => out.extend(json_number(*n).encode_utf16()),
        Value::Number(_) => out.extend("null".encode_utf16()),
        Value::String(s) => quote(&s.units, out),
        Value::Object(o) => {
            let o = *o;
            if vm.is_callable(v) {
                return Ok(false);
            }
            if seen.contains(&o) {
                return vm.throw(ErrorKind::Type, "JSON.stringify: cyclic object");
            }
            match &vm.heap.get(o).kind {
                Kind::Number(n) => {
                    let n = *n;
                    return stringify(vm, &Value::Number(n), out, seen);
                }
                Kind::String(s) => {
                    let s = s.clone();
                    return stringify(vm, &Value::String(s), out, seen);
                }
                Kind::Boolean(b) => {
                    let b = *b;
                    return stringify(vm, &Value::Bool(b), out, seen);
                }
                _ => {}
            }
            seen.push(o);
            if matches!(vm.heap.get(o).kind, Kind::Array { .. }) {
                out.push(u16::from(b'['));
                for (i, item) in list(vm, o)?.iter().enumerate() {
                    if i > 0 {
                        out.push(u16::from(b','));
                    }
                    if !stringify(vm, item, out, seen)? {
                        out.extend("null".encode_utf16());
                    }
                }
                out.push(u16::from(b']'));
            } else {
                out.push(u16::from(b'{'));
                let mut first = true;
                for k in vm.enumerable_own_keys(o) {
                    let key = vm.to_key(&k)?;
                    let item = vm.get(o, key)?;
                    let mark = out.len();
                    if !first {
                        out.push(u16::from(b','));
                    }
                    let name = vm.to_str(&k)?;
                    quote(&name.units, out);
                    out.push(u16::from(b':'));
                    if stringify(vm, &item, out, seen)? {
                        first = false;
                    } else {
                        out.truncate(mark);
                    }
                }
                out.push(u16::from(b'}'));
            }
            seen.pop();
        }
    }
    Ok(true)
}

/// JSON numbers keep every digit (AE's text form rounds to 15, which
/// would change what the host gets).
fn json_number(n: f64) -> String {
    shortest_to_string(n)
}

//! ExtendScript's reflection (`obj.reflect`: its name, properties and
//! methods as ReflectionInfo objects) and `watch`/`unwatch`.

use super::{R, method};
use crate::heap::*;
use crate::vm::{ErrorKind, Vm, str_value};

pub fn install(vm: &mut Vm) {
    let proto = vm.realm.object_proto;
    method(vm, proto, "watch", 2, |vm, c| {
        let Value::Object(o) = c.this else {
            return Ok(Value::Undefined);
        };
        let key = vm.to_key(&c.arg(0))?;
        let handler = c.arg(1);
        if !vm.is_callable(&handler) {
            return vm.throw(ErrorKind::Type, "watch needs a function");
        }
        let watchers = vm
            .heap
            .get_mut(o)
            .watchers
            .get_or_insert_with(Default::default);
        watchers.retain(|(k, _)| *k != key);
        watchers.push((key, handler));
        Ok(Value::Undefined)
    });
    method(vm, proto, "unwatch", 1, |vm, c| {
        let Value::Object(o) = c.this else {
            return Ok(Value::Undefined);
        };
        let key = vm.to_key(&c.arg(0))?;
        let object = vm.heap.get_mut(o);
        if let Some(w) = &mut object.watchers {
            w.retain(|(k, _)| *k != key);
            if w.is_empty() {
                object.watchers = None;
            }
        }
        Ok(Value::Undefined)
    });
}

fn set(vm: &mut Vm, o: Obj, name: &str, v: Value) {
    vm.define(o, name, v, 0);
}

/// `o.reflect`: name, description, help, properties, methods and
/// `find(name)`; members come from `o` and its prototypes up to (not
/// including) `Object.prototype`.
pub fn reflection(vm: &mut Vm, o: Obj) -> R {
    let mut members: Vec<(Key, Value, u8)> = Vec::new();
    let mut cur = Some(o);
    while let Some(c) = cur
        && c != vm.realm.object_proto
    {
        let object = vm.heap.get(c);
        for (k, p) in object.props.iter() {
            if !members.iter().any(|(m, _, _)| *m == k) {
                members.push((k, p.value.clone(), p.flags));
            }
        }
        cur = object.proto;
    }
    let mut properties = Vec::new();
    let mut methods = Vec::new();
    for (k, v, flags) in members {
        let info = vm.new_object();
        let name = vm.key_value(k);
        set(vm, info, "name", name);
        set(vm, info, "description", str_value(""));
        set(vm, info, "help", str_value(""));
        if vm.is_callable(&v) {
            set(vm, info, "type", str_value("method"));
            set(vm, info, "dataType", str_value(""));
            let args = Value::Object(vm.new_array(Vec::new()));
            set(vm, info, "arguments", args);
            methods.push(Value::Object(info));
        } else {
            let access = if flags & READ_ONLY != 0 {
                "readonly"
            } else {
                "readwrite"
            };
            set(vm, info, "type", str_value(access));
            set(vm, info, "dataType", str_value(vm.type_of(&v)));
            set(vm, info, "isCollection", Value::Bool(false));
            properties.push(Value::Object(info));
        }
    }
    let r = vm.new_object();
    let name = match vm.heap.get(o).kind {
        Kind::Closure { .. } | Kind::Native { .. } => {
            let n = Key::Atom(vm.names.name);
            vm.get(o, n)?
        }
        _ => str_value(vm.heap.get(o).class.name()),
    };
    set(vm, r, "name", name);
    set(vm, r, "description", str_value(""));
    set(vm, r, "help", str_value(""));
    let properties = Value::Object(vm.new_array(properties));
    let methods = Value::Object(vm.new_array(methods));
    set(vm, r, "properties", properties);
    set(vm, r, "methods", methods);
    method(vm, r, "find", 1, |vm, c| {
        let Value::Object(r) = c.this else {
            return Ok(Value::Null);
        };
        let wanted = vm.to_str(&c.arg(0))?;
        for list in ["properties", "methods"] {
            let a = vm.atoms.intern_str(list);
            let Value::Object(items) = vm.get(r, Key::Atom(a))? else {
                continue;
            };
            let length = Key::Atom(vm.names.length);
            let n = vm.get(items, length)?;
            for i in 0..vm.to_uint32(&n)? {
                let item = vm.get(items, Key::Index(i))?;
                let Value::Object(info) = item else { continue };
                let name = Key::Atom(vm.names.name);
                let name = vm.get(info, name)?;
                if vm.to_str(&name)?.units == wanted.units {
                    return Ok(item);
                }
            }
        }
        Ok(Value::Null)
    });
    Ok(Value::Object(r))
}

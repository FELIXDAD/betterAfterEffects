//! `UnitValue`: a number with a unit (in, cm, pt, px …), its conversions
//! and its arithmetic, which goes through operator methods (`"+"` …) as
//! in ExtendScript.

use super::{R, constructor, method};
use crate::heap::*;
use crate::number::number_to_string;
use crate::vm::{ErrorKind, NativeCall, Vm, str_value};

/// Units: the name a UnitValue reports, its size in points (px and %
/// are relative to the base unit) and the names it is written as.
const UNITS: [(&str, f64, &[&str]); 15] = [
    ("in", 72.0, &["in", "inch", "inches"]),
    ("ft", 864.0, &["ft", "foot", "feet"]),
    ("yd", 2592.0, &["yd", "yard", "yards"]),
    ("mi", 4_561_920.0, &["mi", "mile", "miles"]),
    (
        "mm",
        72.0 / 25.4,
        &[
            "mm",
            "millimeter",
            "millimeters",
            "millimetre",
            "millimetres",
        ],
    ),
    (
        "cm",
        72.0 / 2.54,
        &[
            "cm",
            "centimeter",
            "centimeters",
            "centimetre",
            "centimetres",
        ],
    ),
    (
        "m",
        7200.0 / 2.54,
        &["m", "meter", "meters", "metre", "metres"],
    ),
    (
        "km",
        7_200_000.0 / 2.54,
        &["km", "kilometer", "kilometers", "kilometre", "kilometres"],
    ),
    ("pt", 1.0, &["pt", "point", "points"]),
    ("pc", 12.0, &["pc", "pica", "picas"]),
    (
        "tpt",
        72.0 / 72.27,
        &["tpt", "traditional point", "traditional points"],
    ),
    (
        "tpc",
        12.0 * 72.0 / 72.27,
        &["tpc", "traditional pica", "traditional picas"],
    ),
    (
        "ci",
        12.0 * 0.376_065 * 72.0 / 25.4,
        &["ci", "cicero", "ciceros"],
    ),
    ("px", f64::NAN, &["px", "pixel", "pixels"]),
    ("%", f64::NAN, &["%", "percent"]),
];

/// The unit called `name`: its reported name and size in points (`?` and
/// NaN for an unknown unit).
fn unit(vm: &mut Vm, name: &str) -> Result<(&'static str, f64), Value> {
    let name = name.trim().to_ascii_lowercase();
    let Some(&(short, size, _)) = UNITS
        .iter()
        .find(|(_, _, names)| names.contains(&name.as_str()))
    else {
        return Ok(("?", f64::NAN));
    };
    Ok(match short {
        "px" => (short, base_points(vm)?),
        "%" => (short, base_points(vm)? / 100.0),
        _ => (short, size),
    })
}

/// `UnitValue.baseUnit` in points: one pixel, and 100%.
fn base_points(vm: &mut Vm) -> Result<f64, Value> {
    let ctor = vm.realm.unit_value_ctor;
    let base = key(vm, "baseUnit");
    match vm.get(ctor, base)? {
        Value::Object(b) => {
            let (v, t) = fields(vm, b)?;
            if t == "px" || t == "%" {
                return Ok(v);
            }
            let (_, size) = unit(vm, &t)?;
            Ok(v * size)
        }
        _ => Ok(1.0),
    }
}

fn key(vm: &mut Vm, name: &str) -> Key {
    Key::Atom(vm.atoms.intern_str(name))
}

fn fields(vm: &mut Vm, o: Obj) -> Result<(f64, String), Value> {
    let (vk, tk) = (key(vm, "value"), key(vm, "type"));
    let v = vm.get(o, vk)?;
    let v = vm.to_number(&v)?;
    let t = vm.get(o, tk)?;
    Ok((v, vm.to_str(&t)?.to_rust()))
}

fn new_unit_value(vm: &mut Vm, value: f64, type_: &str) -> Result<Value, Value> {
    let proto = vm.realm.unit_value_proto;
    Ok(new_unit_value_with(vm, proto, value, type_))
}

/// `"2.5 cm"` → (2.5, "cm").
fn parse(text: &str) -> (f64, String) {
    let text = text.trim();
    let split = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (i == 0 && (c == '-' || c == '+'))))
        .map_or(text.len(), |(i, _)| i);
    let number = text[..split].parse::<f64>().unwrap_or(f64::NAN);
    (number, text[split..].trim().to_owned())
}

fn ctor(vm: &mut Vm, c: &NativeCall) -> R {
    let (value, name) = match (c.arg(0), c.arg(1)) {
        (Value::Undefined | Value::Hole, _) => (0.0, String::new()),
        (v, Value::Undefined | Value::Hole) => {
            let s = vm.to_str(&v)?.to_rust();
            parse(&s)
        }
        (v, t) => (vm.to_number(&v)?, vm.to_str(&t)?.to_rust()),
    };
    let (short, _) = unit(vm, &name)?;
    new_unit_value(vm, value, short)
}

fn this_unit(vm: &mut Vm, this: &Value) -> Result<(Obj, f64, String), Value> {
    let Value::Object(o) = this else {
        return vm.throw(ErrorKind::Type, "not a UnitValue");
    };
    let (v, t) = fields(vm, *o)?;
    Ok((*o, v, t))
}

/// `other` in `unit` (a number counts as already in it).
fn operand_in(vm: &mut Vm, other: &Value, unit_name: &str) -> Result<f64, Value> {
    match other {
        Value::Object(o) => {
            let (v, t) = fields(vm, *o)?;
            let (_, from) = unit(vm, &t)?;
            let (_, to) = unit(vm, unit_name)?;
            Ok(if t == unit_name { v } else { v * from / to })
        }
        v => vm.to_number(v),
    }
}

pub fn install(vm: &mut Vm) {
    let proto = vm.new_object();
    let c = constructor(vm, "UnitValue", 2, ctor, proto);
    vm.realm.unit_value_ctor = c;
    vm.realm.unit_value_proto = proto;
    let base = new_unit_value_with(vm, proto, 1.0, "pt");
    vm.define(c, "baseUnit", base, DONT_ENUM);
    method(vm, proto, "as", 1, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        let target = vm.to_str(&c.arg(0))?.to_rust();
        let (_, from) = unit(vm, &t)?;
        let (_, to) = unit(vm, &target)?;
        Ok(Value::Number(v * from / to))
    });
    method(vm, proto, "convert", 1, |vm, c| {
        let (o, v, t) = this_unit(vm, &c.this)?;
        let target = vm.to_str(&c.arg(0))?.to_rust();
        let (short, to) = unit(vm, &target)?;
        let (_, from) = unit(vm, &t)?;
        let converted = v * from / to;
        if converted.is_nan() {
            return Ok(Value::Bool(false));
        }
        let (vk, tk) = (key(vm, "value"), key(vm, "type"));
        vm.put(o, vk, Value::Number(converted))?;
        vm.put(o, tk, str_value(short))?;
        Ok(Value::Bool(true))
    });
    method(vm, proto, "toString", 0, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        Ok(str_value(&format!("{} {t}", number_to_string(v))))
    });
    method(vm, proto, "valueOf", 0, |vm, c| {
        let (_, v, _) = this_unit(vm, &c.this)?;
        Ok(Value::Number(v))
    });
    method(vm, proto, "toSource", 0, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        Ok(str_value(&format!(
            "(new UnitValue({}, \"{t}\"))",
            number_to_string(v)
        )))
    });
    // Arithmetic: the result is in this value's unit; `reversed` when the
    // UnitValue was the right operand.
    method(vm, proto, "+", 2, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        let o = operand_in(vm, &c.arg(0), &t)?;
        new_unit_value(vm, v + o, &t)
    });
    method(vm, proto, "-", 2, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        if c.args.is_empty() {
            return new_unit_value(vm, -v, &t);
        }
        let o = operand_in(vm, &c.arg(0), &t)?;
        let reversed = vm.to_boolean(&c.arg(1));
        new_unit_value(vm, if reversed { o - v } else { v - o }, &t)
    });
    method(vm, proto, "*", 2, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        if let Value::Object(_) = c.arg(0) {
            return vm.throw(ErrorKind::Type, "Cannot multiply two UnitValues");
        }
        let n = vm.to_number(&c.arg(0))?;
        new_unit_value(vm, v * n, &t)
    });
    method(vm, proto, "/", 2, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        let reversed = vm.to_boolean(&c.arg(1));
        match c.arg(0) {
            // UnitValue / UnitValue is a plain ratio.
            Value::Object(_) => {
                let o = operand_in(vm, &c.arg(0), &t)?;
                Ok(Value::Number(if reversed { o / v } else { v / o }))
            }
            n => {
                let n = vm.to_number(&n)?;
                if reversed {
                    return vm.throw(ErrorKind::Type, "Cannot divide by a UnitValue");
                }
                new_unit_value(vm, v / n, &t)
            }
        }
    });
    method(vm, proto, "==", 2, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        let o = operand_in(vm, &c.arg(0), &t)?;
        Ok(Value::Bool(v == o))
    });
    method(vm, proto, "<", 2, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        let o = operand_in(vm, &c.arg(0), &t)?;
        let reversed = vm.to_boolean(&c.arg(1));
        Ok(Value::Bool(if reversed { o < v } else { v < o }))
    });
    method(vm, proto, "<=", 2, |vm, c| {
        let (_, v, t) = this_unit(vm, &c.this)?;
        let o = operand_in(vm, &c.arg(0), &t)?;
        let reversed = vm.to_boolean(&c.arg(1));
        Ok(Value::Bool(if reversed { o <= v } else { v <= o }))
    });
}

fn new_unit_value_with(vm: &mut Vm, proto: Obj, value: f64, type_: &str) -> Value {
    let o = vm
        .heap
        .alloc(Object::new(Some(proto), Class::Object, Kind::Ordinary));
    vm.define(o, "value", Value::Number(value), 0);
    vm.define(o, "type", str_value(type_), 0);
    Value::Object(o)
}

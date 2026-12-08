//! Date (ES3 15.9) with the Mozilla extras AE has (`getYear`, `setYear`,
//! `toGMTString`) and AE's text forms (measured in AE 26.2).

use super::{R, constructor, method};
use crate::date::*;
use crate::heap::*;
use crate::vm::{ErrorKind, NativeCall, Vm, str_value};

fn now() -> f64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    since.as_millis() as f64
}

fn this_time(vm: &mut Vm, this: &Value, name: &str) -> Result<(Obj, f64), Value> {
    if let Value::Object(o) = this
        && let Kind::Date(t) = vm.heap.get(*o).kind
    {
        return Ok((*o, t));
    }
    vm.throw_numbered(
        ErrorKind::Error,
        26,
        &format!("Function Date.{name}() cannot work with this class"),
    )
}

fn set_time(vm: &mut Vm, o: Obj, t: f64) -> R {
    let t = time_clip(t);
    vm.heap.get_mut(o).kind = Kind::Date(t);
    Ok(Value::Number(t))
}

/// Years 0 to 99 mean 1900 to 1999.
fn full_year(y: f64) -> f64 {
    let i = y.trunc();
    if !y.is_nan() && (0.0..=99.0).contains(&i) {
        1900.0 + i
    } else {
        y
    }
}

/// The time of `(year, month[, date, hours, minutes, seconds, ms])`.
fn from_parts(vm: &mut Vm, args: &[Value]) -> Result<f64, Value> {
    let mut n = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (i, a) in args.iter().take(7).enumerate() {
        n[i] = vm.to_number(a)?;
    }
    let day = make_day(full_year(n[0]), n[1], n[2]);
    Ok(make_date(day, make_time(n[3], n[4], n[5], n[6])))
}

fn date_ctor(vm: &mut Vm, c: &NativeCall) -> R {
    if !c.construct {
        return Ok(str_value(&to_string(now())));
    }
    let t = match c.args.len() {
        0 => now(),
        1 => match vm.to_primitive(&c.args[0], false)? {
            Value::String(s) => parse(&s.to_rust()),
            v => time_clip(vm.to_number(&v)?),
        },
        _ => time_clip(utc_from_local(from_parts(vm, &c.args)?)),
    };
    let proto = vm.realm.date_proto;
    Ok(Value::Object(vm.heap.alloc(Object::new(
        Some(proto),
        Class::Date,
        Kind::Date(t),
    ))))
}

/// A date field read in local time or UTC.
macro_rules! getter {
    ($vm:expr, $proto:expr, $name:literal, $local:expr, $f:expr) => {
        method($vm, $proto, $name, 0, |vm, c| {
            let (_, t) = this_time(vm, &c.this, $name)?;
            if t.is_nan() {
                return Ok(Value::Number(f64::NAN));
            }
            let t = if $local { local_from_utc(t) } else { t };
            Ok(Value::Number($f(t)))
        });
    };
}

/// Fields from `first` on (year, month, date, hours, minutes, seconds,
/// ms) set from the arguments, at most `count`, in local time or UTC.
macro_rules! setter {
    ($vm:expr, $proto:expr, $name:literal, $local:expr, $first:expr, $count:expr) => {
        method($vm, $proto, $name, $count, |vm, c| {
            let (o, t) = this_time(vm, &c.this, $name)?;
            // setFullYear starts from +0 when the date is invalid.
            let t = if t.is_nan() && $first == 0 { 0.0 } else { t };
            let t = if $local { local_from_utc(t) } else { t };
            let mut f = [
                year_from_time(t),
                month_from_time(t),
                date_from_time(t),
                hour_from_time(t),
                min_from_time(t),
                sec_from_time(t),
                ms_from_time(t),
            ];
            let given = c.args.len().clamp(1, $count);
            for i in 0..given {
                f[$first + i] = vm.to_number(&c.arg(i))?;
            }
            let t = make_date(
                make_day(f[0], f[1], f[2]),
                make_time(f[3], f[4], f[5], f[6]),
            );
            set_time(vm, o, if $local { utc_from_local(t) } else { t })
        });
    };
}

pub fn install(vm: &mut Vm) {
    let proto = vm.realm.date_proto;
    let ctor = constructor(vm, "Date", 7, date_ctor, proto);
    method(vm, ctor, "parse", 1, |vm, c| {
        let s = vm.to_str(&c.arg(0))?;
        Ok(Value::Number(parse(&s.to_rust())))
    });
    method(vm, ctor, "UTC", 7, |vm, c| {
        Ok(Value::Number(time_clip(from_parts(vm, &c.args)?)))
    });
    method(vm, ctor, "now", 0, |_, _| Ok(Value::Number(now())));

    getter!(vm, proto, "valueOf", false, |t| t);
    getter!(vm, proto, "getTime", false, |t| t);
    getter!(vm, proto, "getFullYear", true, year_from_time);
    getter!(vm, proto, "getUTCFullYear", false, year_from_time);
    getter!(vm, proto, "getYear", true, |t| year_from_time(t) - 1900.0);
    getter!(vm, proto, "getMonth", true, month_from_time);
    getter!(vm, proto, "getUTCMonth", false, month_from_time);
    getter!(vm, proto, "getDate", true, date_from_time);
    getter!(vm, proto, "getUTCDate", false, date_from_time);
    getter!(vm, proto, "getDay", true, week_day);
    getter!(vm, proto, "getUTCDay", false, week_day);
    getter!(vm, proto, "getHours", true, hour_from_time);
    getter!(vm, proto, "getUTCHours", false, hour_from_time);
    getter!(vm, proto, "getMinutes", true, min_from_time);
    getter!(vm, proto, "getUTCMinutes", false, min_from_time);
    getter!(vm, proto, "getSeconds", true, sec_from_time);
    getter!(vm, proto, "getUTCSeconds", false, sec_from_time);
    getter!(vm, proto, "getMilliseconds", true, ms_from_time);
    getter!(vm, proto, "getUTCMilliseconds", false, ms_from_time);
    getter!(vm, proto, "getTimezoneOffset", false, |t| (t
        - local_from_utc(t))
        / 60_000.0);

    setter!(vm, proto, "setMilliseconds", true, 6, 1);
    setter!(vm, proto, "setUTCMilliseconds", false, 6, 1);
    setter!(vm, proto, "setSeconds", true, 5, 2);
    setter!(vm, proto, "setUTCSeconds", false, 5, 2);
    setter!(vm, proto, "setMinutes", true, 4, 3);
    setter!(vm, proto, "setUTCMinutes", false, 4, 3);
    setter!(vm, proto, "setHours", true, 3, 4);
    setter!(vm, proto, "setUTCHours", false, 3, 4);
    setter!(vm, proto, "setDate", true, 2, 1);
    setter!(vm, proto, "setUTCDate", false, 2, 1);
    setter!(vm, proto, "setMonth", true, 1, 2);
    setter!(vm, proto, "setUTCMonth", false, 1, 2);
    setter!(vm, proto, "setFullYear", true, 0, 3);
    setter!(vm, proto, "setUTCFullYear", false, 0, 3);
    method(vm, proto, "setTime", 1, |vm, c| {
        let (o, _) = this_time(vm, &c.this, "setTime")?;
        let t = vm.to_number(&c.arg(0))?;
        set_time(vm, o, t)
    });
    method(vm, proto, "setYear", 1, |vm, c| {
        let (o, t) = this_time(vm, &c.this, "setYear")?;
        let y = vm.to_number(&c.arg(0))?;
        if y.is_nan() {
            return set_time(vm, o, f64::NAN);
        }
        let t = if t.is_nan() { 0.0 } else { local_from_utc(t) };
        let day = make_day(full_year(y), month_from_time(t), date_from_time(t));
        set_time(vm, o, utc_from_local(make_date(day, time_within_day(t))))
    });

    macro_rules! text {
        ($name:literal, $f:expr) => {
            method(vm, proto, $name, 0, |vm, c| {
                let (_, t) = this_time(vm, &c.this, $name)?;
                Ok(str_value(&$f(t)))
            });
        };
    }
    text!("toString", to_string);
    text!("toDateString", to_date_string);
    text!("toTimeString", to_time_string);
    text!("toLocaleString", to_locale_string);
    text!("toLocaleDateString", to_locale_date_string);
    text!("toLocaleTimeString", to_locale_time_string);
    text!("toUTCString", to_utc_string);
    text!("toGMTString", to_utc_string);
}

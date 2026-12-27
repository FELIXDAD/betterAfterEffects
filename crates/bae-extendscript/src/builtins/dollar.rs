//! `$`: ExtendScript's engine object (version, file and line, timers,
//! environment, output, `evalFile`), as AE 26.2 has it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{R, method};
use crate::heap::*;
use crate::vm::{ErrorKind, NativeCall, Vm, str_value};

fn write(vm: &mut Vm, c: &NativeCall) -> R {
    for a in &c.args {
        let s = vm.to_str(a)?.to_rust();
        // (A loop without end may write.)
        if vm.output.len() < vm.output_most {
            vm.output.push_str(&s);
        }
    }
    Ok(Value::Undefined)
}

pub fn install(vm: &mut Vm) {
    let d = vm.new_object();
    vm.realm.dollar = d;
    let g = vm.realm.global;
    vm.define(g, "$", Value::Object(d), DONT_ENUM | DONT_DELETE);
    let fixed = READ_ONLY | DONT_DELETE;
    vm.define(d, "version", str_value("4.5.6"), fixed);
    vm.define(d, "build", str_value("80.1060872"), fixed);
    let built = crate::date::utc_from_local(crate::date::make_date(
        crate::date::make_day(2016.0, 0.0, 26.0),
        0.0,
    ));
    let proto = vm.realm.date_proto;
    let built = vm
        .heap
        .alloc(Object::new(Some(proto), Class::Date, Kind::Date(built)));
    vm.define(d, "buildDate", Value::Object(built), fixed);
    vm.define(d, "decimalPoint", str_value("."), fixed);
    vm.define(d, "global", Value::Object(g), fixed);
    vm.define(d, "level", Value::Number(0.0), DONT_DELETE);
    vm.define(d, "flags", Value::Number(0.0), DONT_DELETE);
    vm.define(d, "strict", Value::Bool(false), DONT_DELETE);
    method(vm, d, "write", 1, write);
    method(vm, d, "writeln", 1, |vm, c| {
        write(vm, c)?;
        if vm.output.len() < vm.output_most || !vm.output.ends_with('\n') {
            vm.output.push('\n');
        }
        Ok(Value::Undefined)
    });
    method(vm, d, "sleep", 1, |vm, c| {
        // (A year is as good as for ever.)
        let ms = vm.to_number(&c.arg(0))?.clamp(0.0, 3e10);
        let until = Instant::now() + Duration::from_secs_f64(ms.max(0.0) / 1000.0);
        // In short naps, so stopping the script ends the sleep.
        while Instant::now() < until {
            if vm.stops() {
                return vm.halt();
            }
            std::thread::sleep((until - Instant::now()).min(Duration::from_millis(20)));
        }
        Ok(Value::Undefined)
    });
    method(vm, d, "getenv", 1, |vm, c| {
        let name = vm.to_str(&c.arg(0))?.to_rust();
        let value = match vm.env.get(&name) {
            Some(v) => Some(v.clone()),
            None => std::env::var(&name).ok(),
        };
        Ok(value.map_or(Value::Null, |v| str_value(&v)))
    });
    method(vm, d, "setenv", 2, |vm, c| {
        let name = vm.to_str(&c.arg(0))?.to_rust();
        let value = vm.to_str(&c.arg(1))?.to_rust();
        vm.env.insert(name, value);
        Ok(Value::Undefined)
    });
    method(vm, d, "gc", 0, |vm, _| {
        // At the next safe point: natives up the call may hold values.
        vm.heap.requested = true;
        Ok(Value::Undefined)
    });
    method(vm, d, "bp", 0, |_, _| Ok(Value::Undefined));
    method(vm, d, "evalFile", 1, |vm, c| {
        let path = vm.to_str(&c.arg(0))?.to_rust();
        let Some(path) = find_file(vm, Path::new(&path)) else {
            return vm.throw(
                ErrorKind::Io,
                &format!("File or folder does not exist: {path}"),
            );
        };
        run_file(vm, &path)
    });
}

/// `$.fileName`, `$.line`, `$.hiresTimer` (µs since it was last read),
/// `$.stack`, `$.engineName`, `$.os`, `$.locale`, `$.includePath`.
pub fn dollar_property(vm: &mut Vm, name: Atom) -> Option<Value> {
    let name = vm.atoms.name(name).to_rust();
    Some(match name.as_str() {
        "fileName" => str_value(vm.current_file()),
        "line" => Value::Number(f64::from(vm.current_line())),
        "hiresTimer" => {
            let now = Instant::now();
            let us = now.duration_since(vm.timer).as_micros() as f64;
            vm.timer = now;
            Value::Number(us)
        }
        "stack" => str_value(&vm.stack_text()),
        "engineName" => str_value(&vm.engine_name),
        "os" => str_value(&vm.os),
        "locale" => str_value(&vm.locale),
        "includePath" => {
            let paths: Vec<String> = vm
                .include_path
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            str_value(&paths.join(";"))
        }
        _ => return None,
    })
}

/// `path` as given, else next to the running script, else in each
/// `$.includePath` folder.
pub fn find_file(vm: &Vm, path: &Path) -> Option<PathBuf> {
    if path.is_absolute() {
        return path.is_file().then(|| path.to_owned());
    }
    let here = Path::new(&*vm.file).parent().map(Path::to_owned);
    here.into_iter()
        .chain(vm.include_path.iter().cloned())
        .map(|dir| dir.join(path))
        .chain(std::iter::once(path.to_owned()))
        .find(|p| p.is_file())
}

/// Runs a script file (`.jsx` or JSXBIN) at global scope: its result.
pub fn run_file(vm: &mut Vm, path: &Path) -> R {
    let text = match std::fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{FEFF}')
            .to_owned(),
        Err(e) => {
            return vm.throw(ErrorKind::Io, &format!("{}: {e}", path.display()));
        }
    };
    let script = if crate::jsxbin::is_jsxbin(&text) {
        crate::jsxbin::read(&text).map_err(|m| m.to_string())
    } else {
        crate::parser::parse(&text).map_err(|e| e.message)
    };
    let mut script = match script {
        Ok(s) => s,
        Err(message) => return vm.throw(ErrorKind::Syntax, &message),
    };
    script.file = Some(path.to_string_lossy().into());
    let file = std::mem::replace(&mut vm.file, path.to_string_lossy().into());
    let r = vm.run_global(&script);
    vm.file = file;
    r
}

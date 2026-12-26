//! The native ExtendScript path (the default; `BAE_SCRIPT_ENGINE=quickjs`
//! goes back to QuickJS, spec section 11): the same host code
//! (`prelude.js` …) and host methods as the QuickJS path, run by
//! bae-extendscript. JSXBIN runs from its syntax tree and never becomes
//! text.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bae_extendscript::heap::{JsString, Key, Kind};
use bae_extendscript::{Engine, ErrorKind, NativeCall, ScriptError, Value, Vm};
use serde_json::Value as Json;

use crate::engine::{Current, host_js, with_state};
use crate::host::{self, RunState, Versions};
use crate::interactive::{Endpoint, Event, Request, STOPPED};
use crate::panel_program::InteractiveSource;

/// Whether scripts run on the native engine.
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("BAE_SCRIPT_ENGINE").is_ok_and(|v| v == "quickjs"))
}

/// How host calls get to the host.
enum Bridge {
    /// The run on this thread ([`crate::engine::execute`]'s state);
    /// `runs` counts them (the host code's caches start over with each).
    Direct { runs: u64 },
    /// The thread serving the run's command, over a channel.
    Channel {
        requests: SyncSender<Request>,
        /// Runs and UI events: the host code's caches start over with each.
        runs: u64,
        /// The host's, as of its last answer.
        versions: Versions,
        /// ScriptUI events (interactive runs only).
        events: Option<Receiver<Event>>,
        /// How long this run, or this event of it, may take.
        limit: Option<Duration>,
        /// Somebody sees its windows ([`Endpoint::attended`]).
        attended: bool,
    },
}

fn bridge(vm: &mut Vm) -> &mut Bridge {
    vm.host
        .as_mut()
        .and_then(|h| h.downcast_mut())
        .expect("the engine carries its bridge")
}

fn text(s: &str) -> Value {
    Value::String(JsString::of(s))
}

/// A host method, after the output `$.write` left (so the log keeps the
/// order things happened in).
fn call_host(vm: &mut Vm, method: &str, args: Json) -> Result<Json, String> {
    flush_output(vm)?;
    send(vm, method, args)
}

fn send(vm: &mut Vm, method: &str, args: Json) -> Result<Json, String> {
    match bridge(vm) {
        Bridge::Direct { .. } => with_state(|s| host::call(s, method, &args))
            .unwrap_or_else(|| Err("no script is running".into())),
        Bridge::Channel {
            requests, versions, ..
        } => {
            let (reply, receive) = sync_channel(0);
            let request = Request::Host(method.to_owned(), args, reply);
            let answer = requests.send(request).ok().and(receive.recv().ok());
            let Some((result, n)) = answer else {
                // Nobody will answer it any more: the script ends.
                vm.interrupt.store(true, Ordering::Relaxed);
                return Err("script closed".into());
            };
            *versions = n;
            result
        }
    }
}

/// `result` of a host call for the script.
fn answer(vm: &mut Vm, result: Result<Value, String>) -> Result<Value, Value> {
    match result {
        Ok(value) => Ok(value),
        Err(_) if vm.interrupt.load(Ordering::Relaxed) => vm.halt(),
        Err(e) => vm.throw(ErrorKind::Error, &e),
    }
}

/// `$.write` / `$.writeln` text into the run's log, a line at a time.
fn flush_output(vm: &mut Vm) -> Result<(), String> {
    let Some(end) = vm.output.rfind('\n') else {
        return Ok(());
    };
    let lines: String = vm.output.drain(..=end).collect();
    for line in lines.lines() {
        send(vm, "log", serde_json::json!({ "text": line }))?;
    }
    Ok(())
}

/// `__hostValue(method, args)`: QuickJS's `__host` with values, no JSON text.
fn host_value_function(vm: &mut Vm, c: &NativeCall) -> Result<Value, Value> {
    if vm.stops() {
        return vm.halt();
    }
    let method = vm.to_str(&c.arg(0))?.to_rust();
    // The host's copy counts until the host is done with it.
    let lent = vm.set_lent(0);
    let args = to_json(vm, &c.arg(1), 0);
    let out = args.map(|args| call_host(vm, &method, args));
    vm.set_lent(lent);
    let out = out?.map(|out| from_json(vm, &out));
    answer(vm, out)
}

/// How many lists and objects deep in each other the host takes (as much as
/// `serde_json` reads). One that is in itself is deeper than that.
const MAX_NESTED: usize = 128;

/// A value as JSON (as `JSON.stringify` would write it), `depth` lists and
/// objects deep.
fn to_json(vm: &mut Vm, v: &Value, depth: usize) -> Result<Json, Value> {
    // The host has a copy, of a list that is in there many times as many: it
    // has to fit in the memory a script is given.
    vm.lend(size_of::<Json>())?;
    match vm.to_json_value(v)? {
        Some(v) => json_of(vm, &v, depth),
        None => json_of(vm, v, depth),
    }
}

fn json_text(vm: &mut Vm, s: &JsString) -> Result<Json, Value> {
    vm.lend(s.units.len())?;
    Ok(Json::String(s.to_rust()))
}

fn json_of(vm: &mut Vm, v: &Value, depth: usize) -> Result<Json, Value> {
    Ok(match v {
        Value::Undefined | Value::Hole | Value::Null => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Number(n) => number(*n),
        Value::String(s) => json_text(vm, s)?,
        Value::Object(o) => {
            let o = *o;
            if vm.is_callable(v) {
                return Ok(Json::Null);
            }
            if depth == MAX_NESTED {
                let why = "a list or an object goes too deep to be passed on, or is in itself";
                return vm.throw(ErrorKind::Type, why);
            }
            match &vm.heap.get(o).kind {
                Kind::Array { .. } => {
                    let length = Key::Atom(vm.names.length);
                    let n = vm.get(o, length)?;
                    let n = vm.to_uint32(&n)?;
                    let mut items = Vec::new();
                    for i in 0..n {
                        let item = vm.get(o, Key::Index(i))?;
                        items.push(to_json(vm, &item, depth + 1)?);
                    }
                    Json::Array(items)
                }
                Kind::Number(n) => number(*n),
                Kind::String(s) => {
                    let s = s.clone();
                    json_text(vm, &s)?
                }
                Kind::Boolean(b) => Json::Bool(*b),
                _ => {
                    let mut map = serde_json::Map::new();
                    for k in vm.enumerable_own_keys(o) {
                        let key = vm.to_key(&k)?;
                        let item = vm.get(o, key)?;
                        if matches!(item, Value::Undefined) || vm.is_callable(&item) {
                            continue;
                        }
                        let name = vm.to_str(&k)?.to_rust();
                        vm.lend(2 * size_of::<String>() + name.len())?;
                        map.insert(name, to_json(vm, &item, depth + 1)?);
                    }
                    Json::Object(map)
                }
            }
        }
    })
}

/// A number as JSON text would carry it: whole numbers as integers (the
/// host reads indices with `as_u64`), NaN and infinities as null.
fn number(n: f64) -> Json {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Json::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number)
    }
}

fn from_json(vm: &mut Vm, j: &Json) -> Value {
    match j {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => Value::Number(n.as_f64().unwrap_or(f64::NAN)),
        Json::String(s) => text(s),
        Json::Array(items) => {
            let values = items.iter().map(|i| from_json(vm, i)).collect();
            Value::Object(vm.new_array(values))
        }
        Json::Object(map) => {
            let o = vm.new_object();
            for (k, v) in map {
                let v = from_json(vm, v);
                vm.define(o, k, v, 0);
            }
            Value::Object(o)
        }
    }
}

/// `__generation()`: another number once the project or the selection is
/// another.
fn generation(vm: &mut Vm, _: &NativeCall) -> Result<Value, Value> {
    Ok(version(vm, |versions| versions.project))
}

/// `__lists()`: another number once a list the script counts in is another.
fn lists(vm: &mut Vm, _: &NativeCall) -> Result<Value, Value> {
    Ok(version(vm, |versions| versions.lists))
}

/// Low half: the version of what the host has; high half: runs and UI events.
fn version(vm: &mut Vm, of: impl Fn(Versions) -> u32) -> Value {
    let (runs, versions) = match bridge(vm) {
        Bridge::Direct { runs } => (*runs, with_state(|s| s.versions()).unwrap_or_default()),
        Bridge::Channel { runs, versions, .. } => (*runs, *versions),
    };
    Value::Number(((runs << 32) | u64::from(of(versions))) as f64)
}

/// Shows a ScriptUI tree and waits for its next event (interactive runs).
fn ui_wait(vm: &mut Vm, c: &NativeCall) -> Result<Value, Value> {
    let tree = vm.to_str(&c.arg(0))?.to_rust();
    let mut tree: Json = match serde_json::from_str(&tree) {
        Ok(t) => t,
        Err(e) => return vm.throw(ErrorKind::Error, &e.to_string()),
    };
    if let Err(e) = flush_output(vm) {
        return vm.throw(ErrorKind::Error, &e);
    }
    // The user stopped the script: before it asks for something more, or in
    // what it did for a window, which stays open.
    let stopped = vm.interrupt.load(Ordering::Relaxed);
    if stopped && tree["type"] == "application" {
        return vm.halt();
    }
    vm.interrupt.store(false, Ordering::Relaxed);
    if stopped && let Some(tree) = tree.as_object_mut() {
        tree.remove("error");
    }
    let Bridge::Channel {
        requests,
        runs,
        events,
        limit,
        attended,
        ..
    } = bridge(vm)
    else {
        return vm.throw(
            ErrorKind::Error,
            "ScriptUI needs an interactive script host",
        );
    };
    // A session (a CEP page's `evalScript`) has no ScriptUI windows, but the
    // system's file and folder dialogs open, as in AE: the thread waiting
    // for the session shows them (`desktopDialog`).
    let Some(events) = events else {
        if tree["type"] != "application" {
            return vm.throw(
                ErrorKind::Error,
                "ScriptUI windows are not available in this script session",
            );
        }
        let args = serde_json::json!({ "op": tree["op"], "args": tree["args"] });
        let answer = match call_host(vm, "desktopDialog", args) {
            Ok(value) => serde_json::json!({ "value": value }),
            Err(error) => serde_json::json!({ "error": error }),
        };
        return Ok(text(&answer.to_string()));
    };
    if !*attended && tree["type"] != "application" {
        return vm.throw(
            ErrorKind::Error,
            "ScriptUI needs an interactive script host",
        );
    }
    let event = if requests.send(Request::Display(tree)).is_ok() {
        events.recv().ok()
    } else {
        None
    };
    *runs += 1;
    let Some(event) = event else {
        vm.interrupt.store(true, Ordering::Relaxed);
        return vm.halt();
    };
    // The time limit counts from each event.
    *limit = event.limit;
    vm.begin(event.limit.map(|limit| Instant::now() + limit));
    // (Stopped while it waited.)
    if vm.stops() {
        return vm.halt();
    }
    if let Err(error) = refresh_locale(vm) {
        return vm.throw(ErrorKind::Error, &error);
    }
    Ok(text(&event.value.to_string()))
}

// Native $.locale and localize() read the VM directly. A persistent
// engine can outlive a switch of the UI language.
fn refresh_locale(vm: &mut Vm) -> Result<(), String> {
    let Json::String(locale) = send(vm, "locale", Json::Null)? else {
        return Err("expected a locale string from the script host".into());
    };
    vm.locale = locale;
    Ok(())
}

/// An engine with the host code loaded.
/// Tests: engines made from now on collect objects wherever they may, not
/// only when there are many.
#[doc(hidden)]
pub static COLLECT_ALWAYS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn new_engine(bridge: Bridge, interrupt: Arc<AtomicBool>) -> Result<Engine, String> {
    let interactive = matches!(
        &bridge,
        Bridge::Channel {
            events: Some(_),
            attended: true,
            ..
        }
    );
    let channel = matches!(&bridge, Bridge::Channel { .. });
    let mut e = Engine::new();
    e.vm.interrupt = interrupt;
    // (More than the report of a run takes.)
    e.vm.output_most = 1 << 20;
    e.vm.heap.always = COLLECT_ALWAYS.load(std::sync::atomic::Ordering::Relaxed);
    e.vm.host = Some(Box::new(bridge));
    e.define_function("__hostValue", 2, host_value_function);
    e.define_function("__generation", 0, generation);
    e.define_function("__lists", 0, lists);
    if channel {
        e.define_function("__uiWait", 1, ui_wait);
    }
    e.run_host(host_js(), "bae-host.js")
        .map_err(|err| format!("script prelude: {}", describe(&err, None)))?;
    if interactive {
        e.run_host(
            "globalThis.__interactive = true;
             globalThis.confirm = function (m, d, t) { return __scriptQuestion('confirm', m, d, t); };
             globalThis.prompt = function (m, d, t) { return __scriptQuestion('prompt', m, d, t); };",
            "bae-host.js",
        )
        .map_err(|err| describe(&err, None))?;
    }
    Ok(e)
}

/// An error as the QuickJS path words it: `TypeError at line 3: …`.
fn describe(err: &ScriptError, stopped_after: Option<Duration>) -> String {
    if let Some(limit) = stopped_after {
        return format!(
            "the script was stopped after {:.1} seconds",
            limit.as_secs_f64()
        );
    }
    let (name, message) = err
        .message
        .split_once(": ")
        .unwrap_or(("Error", &err.message));
    if err.line > 0 {
        format!("{name} at line {}: {message}", err.line)
    } else {
        format!("{name}: {message}")
    }
}

/// The run's end: its result as JSON (objects give null, as the QuickJS
/// path's interactive runs), the error worded as there.
fn finish(
    e: &mut Engine,
    r: Result<Value, ScriptError>,
    limit: Option<Duration>,
    objects: bool,
) -> Result<Json, String> {
    flush_output(&mut e.vm)?;
    let v = match r {
        Ok(v) => v,
        Err(_) if e.vm.is_halted() && e.vm.interrupt.load(Ordering::Relaxed) => {
            return Err(STOPPED.into());
        }
        Err(err) => {
            let stopped = limit.filter(|_| e.vm.is_halted());
            return Err(describe(&err, stopped));
        }
    };
    if !objects && matches!(v, Value::Object(_)) {
        return Ok(Json::Null);
    }
    let result = e.with(|vm| {
        vm.set_lent(0);
        let result = to_json(vm, &v, 0);
        vm.set_lent(0);
        result
    });
    result.map_err(|err| describe(&err, None))
}

thread_local! {
    /// The engine file scripts run in on this thread: like AE's "main"
    /// engine it stays, so its globals carry from one script to the next
    /// and the host code loads once.
    static MAIN: std::cell::RefCell<Option<Engine>> = const { std::cell::RefCell::new(None) };
}

/// A file script inside the caller's transaction.
pub(crate) fn execute(state: &mut RunState<'_, '_, '_>, source: &str) -> Result<Json, String> {
    let limit = state.env.time_limit.unwrap_or(crate::TIME_LIMIT);
    let file = state.file.clone().unwrap_or_else(|| "script".into());
    let _current = Current::set(state);
    let mut e = match MAIN.with(|m| m.borrow_mut().take()) {
        Some(e) => e,
        None => new_engine(Bridge::Direct { runs: 0 }, Arc::default())?,
    };
    if let Bridge::Direct { runs } = bridge(&mut e.vm) {
        *runs += 1;
    }
    e.vm.begin(Some(Instant::now() + limit));
    refresh_locale(&mut e.vm)?;
    let r = e.run(source, &file);
    let result = finish(&mut e, r, Some(limit), true);
    // What filled the memory may be in a global variable: that goes.
    if !matches!(&result, Err(error) if error.contains("Out of memory")) {
        MAIN.with(|m| *m.borrow_mut() = Some(e));
    }
    result
}

/// A script with ScriptUI windows, on its own thread.
pub(crate) fn interactive(
    source: InteractiveSource,
    endpoint: Endpoint,
    limit: Option<Duration>,
) -> Result<Json, String> {
    let Endpoint {
        requests,
        events,
        stop,
        attended,
    } = endpoint;
    let bridge = Bridge::Channel {
        requests,
        runs: 0,
        versions: Versions::default(),
        events: Some(events),
        limit,
        attended,
    };
    let mut e = new_engine(bridge, stop)?;
    if !attended {
        e.run_host("globalThis.__unattended = true;", "bae-host.js")
            .map_err(|err| describe(&err, None))?;
    }
    e.vm.begin(limit.map(|limit| Instant::now() + limit));
    refresh_locale(&mut e.vm)?;
    let (r, dock) = match source {
        InteractiveSource::Panel(program) => {
            let (path, source) = program.source()?;
            let dock = e
                .run_host("var __dock = new Panel(); __dock", "bae-host.js")
                .map_err(|err| describe(&err, None))?;
            (e.run_with_this(&source, &path, dock), true)
        }
        InteractiveSource::Text(source, file) => {
            (e.run(&source, file.as_deref().unwrap_or("script")), false)
        }
    };
    let dock = if dock { "__dock" } else { "null" };
    let r = match r {
        r if !attended => r,
        Ok(v) => e
            .run_host(&format!("__finishUI({dock}, null)"), "bae-host.js")
            .map(|_| v),
        // Stopped, or out of memory: the engine ends.
        Err(err) if e.vm.is_halted() || err.message.contains("Out of memory") => Err(err),
        // As in AE: an error ends the script, but its windows and tasks stay.
        Err(err) => {
            let told = Json::from(describe(&err, None));
            match e.run_host(&format!("__finishUI({dock}, {told})"), "bae-host.js") {
                Ok(Value::Bool(false)) => Err(err),
                went_on => went_on,
            }
        }
    };
    // That of the event it ended with.
    let limit = match self::bridge(&mut e.vm) {
        Bridge::Channel { limit, .. } => *limit,
        Bridge::Direct { .. } => limit,
    };
    finish(&mut e, r, limit, !attended)
}

/// A persistent session ([`crate::ScriptSessions`]): each source runs in
/// the same engine, one after another; each ends with
/// [`Request::Done`].
pub(crate) fn session(code: Receiver<String>, requests: SyncSender<Request>, limit: Duration) {
    let bridge = Bridge::Channel {
        requests: requests.clone(),
        runs: 0,
        versions: Versions::default(),
        events: None,
        limit: Some(limit),
        attended: false,
    };
    let mut e = match new_engine(bridge, Arc::default()) {
        Ok(e) => e,
        Err(err) => {
            let _ = requests.send(Request::Done(Err(err)));
            return;
        }
    };
    for source in code {
        e.vm.begin(Some(Instant::now() + limit));
        // A new run: the host code's caches start over.
        if let Bridge::Channel { runs, .. } = self::bridge(&mut e.vm) {
            *runs += 1;
        }
        let result = refresh_locale(&mut e.vm).and_then(|()| {
            let r = e.run(&source, "script");
            finish(&mut e, r, Some(limit), false)
        });
        if requests.send(Request::Done(result)).is_err() {
            return;
        }
    }
}

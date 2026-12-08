//! The native ExtendScript path (`BAE_SCRIPT_ENGINE=extendscript`, spec
//! section 11): the same host code (`prelude.js` …) and host methods as
//! the QuickJS path, run by bae-extendscript. JSXBIN runs from its syntax
//! tree and never becomes text.

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use bae_extendscript::heap::JsString;
use bae_extendscript::{Engine, ErrorKind, NativeCall, ScriptError, Value, Vm};
use serde_json::Value as Json;

use crate::engine::{Current, HOST_JS, with_state};
use crate::host::{self, RunState};
use crate::interactive::{Endpoint, Request};
use crate::panel_program::InteractiveSource;

/// Whether scripts run on the native engine.
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("BAE_SCRIPT_ENGINE").is_ok_and(|v| v == "extendscript"))
}

/// How host calls get to the host.
enum Bridge {
    /// The run on this thread ([`crate::engine::execute`]'s state).
    Direct,
    /// The thread serving the run's command, over a channel.
    Channel {
        requests: SyncSender<Request>,
        /// Low half: the host's project version; high half: runs and UI
        /// events (the host code's caches start over when it changes).
        generation: u64,
        /// ScriptUI events (interactive runs only).
        events: Option<Receiver<Json>>,
        limit: Duration,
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
        Bridge::Direct => with_state(|s| host::call(s, method, &args))
            .unwrap_or_else(|| Err("no script is running".into())),
        Bridge::Channel {
            requests,
            generation,
            ..
        } => {
            let (reply, receive) = sync_channel(0);
            if requests
                .send(Request::Host(method.to_owned(), args, reply))
                .is_err()
            {
                return Err("script closed".into());
            }
            let (result, n) = receive.recv().map_err(|_| "script closed".to_owned())?;
            *generation = (*generation & !0xffff_ffff) | u64::from(n);
            result
        }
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

fn host_function(vm: &mut Vm, c: &NativeCall) -> Result<Value, Value> {
    let method = vm.to_str(&c.arg(0))?.to_rust();
    let args = vm.to_str(&c.arg(1))?.to_rust();
    let args = serde_json::from_str(&args).unwrap_or(Json::Null);
    match call_host(vm, &method, args) {
        Ok(out) => Ok(text(&out.to_string())),
        Err(e) => vm.throw(ErrorKind::Error, &e),
    }
}

fn generation(vm: &mut Vm, _: &NativeCall) -> Result<Value, Value> {
    let g = match bridge(vm) {
        Bridge::Direct => u64::from(with_state(|s| s.generation).unwrap_or_default()),
        Bridge::Channel { generation, .. } => *generation,
    };
    Ok(Value::Number(g as f64))
}

/// Shows a ScriptUI tree and waits for its next event (interactive runs).
fn ui_wait(vm: &mut Vm, c: &NativeCall) -> Result<Value, Value> {
    let tree = vm.to_str(&c.arg(0))?.to_rust();
    let tree: Json = match serde_json::from_str(&tree) {
        Ok(t) => t,
        Err(e) => return vm.throw(ErrorKind::Error, &e.to_string()),
    };
    if let Err(e) = flush_output(vm) {
        return vm.throw(ErrorKind::Error, &e);
    }
    let Bridge::Channel {
        requests,
        generation,
        events: Some(events),
        limit,
    } = bridge(vm)
    else {
        return vm.throw(
            ErrorKind::Error,
            "ScriptUI needs an interactive script host",
        );
    };
    let event = if requests.send(Request::Display(tree)).is_ok() {
        events.recv().ok()
    } else {
        None
    };
    *generation = (*generation & !0xffff_ffff) + (1 << 32);
    let limit = *limit;
    let Some(event) = event else {
        return vm.throw(ErrorKind::Error, "script closed");
    };
    // The time limit counts from each event.
    vm.deadline = Some(Instant::now() + limit);
    Ok(text(&event.to_string()))
}

/// An engine with the host code loaded.
fn new_engine(bridge: Bridge) -> Result<Engine, String> {
    let interactive = matches!(
        &bridge,
        Bridge::Channel {
            events: Some(_),
            ..
        }
    );
    let mut e = Engine::new();
    e.vm.host = Some(Box::new(bridge));
    e.define_function("__host", 2, host_function);
    e.define_function("__generation", 0, generation);
    if interactive {
        e.define_function("__uiWait", 1, ui_wait);
    }
    e.run_host(HOST_JS, "bae-host.js")
        .map_err(|err| format!("script prelude: {}", describe(&err, None)))?;
    if interactive {
        e.run_host(
            "globalThis.confirm = function (m, d, t) { return __scriptQuestion('confirm', m, d, t); };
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
    limit: Duration,
    objects: bool,
) -> Result<Json, String> {
    flush_output(&mut e.vm)?;
    let v = match r {
        Ok(v) => v,
        Err(err) => {
            let stopped = e.vm.deadline.is_some_and(|d| Instant::now() >= d)
                && err.message.contains("Execution halted");
            return Err(describe(&err, stopped.then_some(limit)));
        }
    };
    if !objects && matches!(v, Value::Object(_)) {
        return Ok(Json::Null);
    }
    let text = e.json(&v).map_err(|err| describe(&err, None))?;
    Ok(text
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Json::Null))
}

/// A file script inside the caller's transaction.
pub(crate) fn execute(state: &mut RunState<'_, '_, '_>, source: &str) -> Result<Json, String> {
    let limit = state.env.time_limit.unwrap_or(crate::TIME_LIMIT);
    let file = state.file.clone().unwrap_or_else(|| "script".into());
    let _current = Current::set(state);
    let mut e = new_engine(Bridge::Direct)?;
    e.vm.deadline = Some(Instant::now() + limit);
    let r = e.run(source, &file);
    finish(&mut e, r, limit, true)
}

/// A script with ScriptUI windows, on its own thread.
pub(crate) fn interactive(
    source: InteractiveSource,
    endpoint: Endpoint,
    limit: Duration,
) -> Result<Json, String> {
    let Endpoint { requests, events } = endpoint;
    let mut e = new_engine(Bridge::Channel {
        requests,
        generation: 0,
        events: Some(events),
        limit,
    })?;
    e.vm.deadline = Some(Instant::now() + limit);
    let (r, dock) = match source {
        InteractiveSource::Panel(program) => {
            let (path, source) = program.source()?;
            let dock = e
                .run_host("var __dock = new Panel(); __dock", "bae-host.js")
                .map_err(|err| describe(&err, None))?;
            (e.run_with_this(&source, &path, dock), true)
        }
        InteractiveSource::Text(source) => (e.run(&source, "script"), false),
    };
    let r = r.and_then(|v| {
        let finish_ui = if dock {
            "__finishUI(__dock)"
        } else {
            "__finishUI(null)"
        };
        e.run_host(finish_ui, "bae-host.js").map(|_| v)
    });
    finish(&mut e, r, limit, false)
}

/// A persistent session ([`crate::ScriptSessions`]): each source runs in
/// the same engine, one after another; each ends with
/// [`Request::Done`].
pub(crate) fn session(code: Receiver<String>, requests: SyncSender<Request>, limit: Duration) {
    let mut e = match new_engine(Bridge::Channel {
        requests: requests.clone(),
        generation: 0,
        events: None,
        limit,
    }) {
        Ok(e) => e,
        Err(err) => {
            let _ = requests.send(Request::Done(Err(err)));
            return;
        }
    };
    for source in code {
        e.vm.deadline = Some(Instant::now() + limit);
        // A new run: the host code's caches start over.
        if let Bridge::Channel { generation, .. } = bridge(&mut e.vm) {
            *generation = (*generation & !0xffff_ffff) + (1 << 32);
        }
        let r = e.run(&source, "script");
        let result = finish(&mut e, r, limit, false);
        if requests.send(Request::Done(result)).is_err() {
            return;
        }
    }
}

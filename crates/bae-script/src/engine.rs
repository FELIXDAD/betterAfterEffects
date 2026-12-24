//! The QuickJS side: one runtime per run (memory and time limits), the AE
//! object model (`prelude.js`) and the single host function `__host`.

use std::cell::Cell;
use std::fmt::Write;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rquickjs::context::EvalOptions;
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Function, Module, Runtime};
use serde_json::Value as Json;

use crate::host::{self, RunState, Versions};

/// The AE object model (host code, shared with the native engine):
/// prelude.js, scriptui.js and project_services.js, kept deflated in the
/// executable (`build.rs`) and inflated the first time a script runs.
pub(crate) fn host_js() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| inflate(include_bytes!(concat!(env!("OUT_DIR"), "/host.js.deflate"))))
}

/// A script `build.rs` deflated into `$OUT_DIR`, inflated (once per caller's
/// `OnceLock`).
fn inflate(deflated: &[u8]) -> String {
    use std::io::Read as _;
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(deflated)
        .read_to_string(&mut text)
        .expect("build.rs deflates UTF-8 scripts");
    text
}

/// Before [`host_js`] in the host module: `__lib.indexed` (the native
/// engine's 1-based collections) as a Proxy.
const PRELUDE_HEAD: &str = concat!(
    "var __lib = { indexed: function (base, at) { return new Proxy(base, { get: function (t, k) {",
    " return typeof k === 'string' && /^[0-9]+$/.test(k) ? at(Number(k)) : t[k]; } }); } };\n",
);

/// After [`host_js`] in the host module: the exports plugins import from "bae".
const PRELUDE_EXPORTS: &str = concat!(
    "\nexport const {\n",
    "  app, bae, Application, Project, Item, FolderItem, AVItem, FootageItem, CompItem, Layer, AVLayer,\n",
    "  TextLayer, ShapeLayer, CameraLayer, LightLayer, Property, PropertyGroup, MaskPropertyGroup,\n",
    "  TextDocument, Shape, MarkerValue, KeyframeEase, KeyframeInterpolationType, PropertyType, BlendingMode,\n",
    "} = globalThis;\n"
);

/// The host code as a QuickJS module, put together when it is compiled
/// (once per process) so the executable holds [`host_js`] only once.
fn prelude() -> String {
    [PRELUDE_HEAD, host_js(), PRELUDE_EXPORTS].concat()
}

/// File name of the user's script in QuickJS stack traces (to find the line).
const SCRIPT_FILE: &str = "script";

/// QuickJS heap per run.
pub(crate) const MEMORY_LIMIT: usize = 128 << 20;
/// Native stack QuickJS may use: deep recursion is a RangeError, never a crash,
/// also on the 1 MiB main thread of Windows.
pub(crate) const JS_STACK: usize = 384 << 10;

thread_local! {
    /// The run in progress on this thread (type-erased `*mut RunState`).
    static CURRENT: Cell<*mut ()> = const { Cell::new(std::ptr::null_mut()) };
}

/// Clears [`CURRENT`] when the run ends, also on panic.
pub(crate) struct Current;

impl Current {
    pub(crate) fn set(state: &mut RunState<'_, '_, '_>) -> Current {
        CURRENT.with(|c| c.set(std::ptr::from_mut(state).cast()));
        Current
    }
}

impl Drop for Current {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(std::ptr::null_mut()));
    }
}

pub(crate) fn with_state<T>(f: impl FnOnce(&mut RunState<'_, '_, '_>) -> T) -> Option<T> {
    let ptr = CURRENT.with(Cell::get);
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `ptr` was set by `Current::set` from a `&mut RunState` that outlives
    // the evaluation (the guard is dropped before the state), on this thread.
    // Host calls are not re-entrant (commands never call back into JavaScript),
    // so this is the only live reference while `f` runs; the erased lifetimes
    // are only used inside `f`.
    let state = unsafe { &mut *ptr.cast::<RunState<'_, '_, '_>>() };
    Some(f(state))
}

fn throw<T>(ctx: &Ctx<'_>, msg: &str) -> rquickjs::Result<T> {
    Err(rquickjs::Exception::throw_message(ctx, msg))
}

fn install_host(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let f = Function::new(ctx.clone(), |ctx: Ctx<'_>, method: String, args: String| {
        let args: Json = serde_json::from_str(&args).unwrap_or(Json::Null);
        match with_state(|s| host::call(s, &method, &args)) {
            Some(Ok(out)) => Ok(out.to_string()),
            Some(Err(e)) => throw(&ctx, &e),
            None => throw(&ctx, "no script is running"),
        }
    })?;
    ctx.globals().set("__host", f)?;
    ctx.globals().set(
        "__generation",
        Function::new(ctx.clone(), || {
            with_state(|s| s.versions().project).unwrap_or_default()
        })?,
    )?;
    ctx.globals().set(
        "__lists",
        Function::new(ctx.clone(), || {
            with_state(|s| s.versions().lists).unwrap_or_default()
        })?,
    )?;
    ctx.globals().set(
        "__gone",
        Function::new(ctx.clone(), || {
            with_state(|s| s.versions().gone).unwrap_or_default()
        })?,
    )
}

/// ExtendScript preprocessor lines (`#target aftereffects`, `#include`,
/// `#targetengine`, `#strict`) are blanked, keeping line numbers.
/// `#include "file"` (and `//@include`) runs that file there, through
/// `$._include`, on the same line.
fn strip_directives(source: &str) -> String {
    source
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|l| {
            let t = l.trim_start();
            let include = t
                .strip_prefix("#include")
                .or_else(|| t.strip_prefix("//@include"))
                .map(str::trim)
                .and_then(|rest| {
                    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
                    let rest = &rest[1..];
                    Some(&rest[..rest.find(quote)?])
                });
            match include {
                Some(path) => format!("$._include({});", serde_json::Value::from(path)),
                None if t.starts_with('#') => String::new(),
                None => l.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn describe(e: CaughtError<'_>, timed_out: Option<Duration>) -> String {
    if let Some(limit) = timed_out {
        return format!(
            "the script was stopped after {:.1} seconds",
            limit.as_secs_f64()
        );
    }
    match e {
        CaughtError::Exception(ex) => {
            let msg = ex.message().unwrap_or_default();
            let name = ex
                .get::<_, String>("name")
                .unwrap_or_else(|_| "Error".to_owned());
            let line = ex.stack().and_then(|s| {
                let i = s.find(&format!("{SCRIPT_FILE}:"))?;
                let digits: String = s[i + SCRIPT_FILE.len() + 1..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse::<usize>().ok()
            });
            match line {
                Some(l) => format!("{name} at line {l}: {msg}"),
                None => format!("{name}: {msg}"),
            }
        }
        CaughtError::Value(v) => format!(
            "Error: {}",
            v.as_string()
                .and_then(|s| s.to_string().ok())
                .unwrap_or_else(|| format!("{v:?}"))
        ),
        CaughtError::Error(e) => e.to_string(),
    }
}

pub(crate) enum Program<'a> {
    File(&'a str),
    Module(crate::ModuleEntry<'a>),
}

/// Bytecode generated by this process with its own QuickJS build.
#[derive(Debug)]
pub struct CompiledModule(Vec<u8>);

impl CompiledModule {
    fn from_module(module: &Module<'_>) -> rquickjs::Result<Self> {
        module.write(Default::default()).map(Self)
    }

    fn load<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Module<'js>> {
        // SAFETY: only from_module constructs these bytes. They are immutable and
        // the installed package (or static host module) outlives the JS runtime.
        unsafe { Module::load(ctx.clone(), &self.0) }
    }
}

struct HostCode {
    api: CompiledModule,
    caller: CompiledModule,
}

fn host_code() -> Result<&'static HostCode, String> {
    static HOST: OnceLock<Result<HostCode, String>> = OnceLock::new();
    HOST.get_or_init(|| {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(MEMORY_LIMIT);
        rt.set_max_stack_size(JS_STACK);
        Context::full(&rt).map_err(|e| e.to_string())?.with(|ctx| {
            let compile = || -> rquickjs::Result<HostCode> {
                let api = Module::declare(ctx.clone(), "bae", prelude())?;
                // The caller imports the actual plugin in each invocation's runtime.
                // Wrapping its namespace also keeps an export named "then" callable.
                Module::declare(ctx.clone(), SCRIPT_FILE, "")?;
                let caller = Module::declare(
                    ctx.clone(),
                    "bae-call",
                    "export * as entries from 'script';",
                )?;
                Ok(HostCode {
                    api: CompiledModule::from_module(&api)?,
                    caller: CompiledModule::from_module(&caller)?,
                })
            };
            compile().catch(&ctx).map_err(|e| describe(e, None))
        })
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Prepares the shared AE scripting prelude for file scripts and installed plugins.
pub fn prewarm() -> Result<(), String> {
    host_code().map(|_| ())
}

/// Compiles the module and links all declared entries before the package is published.
pub fn prepare_module<'a>(
    source: &str,
    heap_bytes: usize,
    exports: impl Iterator<Item = &'a str>,
) -> Result<CompiledModule, String> {
    let host = host_code()?;
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(heap_bytes);
    rt.set_max_stack_size(JS_STACK);
    let context = Context::full(&rt).map_err(|e| e.to_string())?;
    context.with(|ctx| {
        // ES modules link all imports first, then evaluate dependencies in source order.
        // The first dependency stops evaluation before the plugin can run.
        let mut probe = String::from("import 'check-stop';\nimport {");
        for (i, name) in exports.enumerate() {
            write!(probe, "{} as entry{i},", Json::from(name)).unwrap();
        }
        write!(probe, "}} from '{SCRIPT_FILE}';").unwrap();
        host.api
            .load(&ctx)
            .catch(&ctx)
            .map_err(|e| describe(e, None))?;
        let compiled = Module::declare(ctx.clone(), SCRIPT_FILE, source)
            .and_then(|m| CompiledModule::from_module(&m))
            .catch(&ctx)
            .map_err(|e| describe(e, None))?;
        let check = || -> rquickjs::Result<()> {
            Module::declare(ctx.clone(), "check-stop", "throw null;")?;
            Module::evaluate(ctx.clone(), "check-exports", probe)?.finish()
        };
        match check().catch(&ctx) {
            Err(CaughtError::Value(v)) if v.is_null() => Ok(compiled),
            Err(e) => Err(describe(e, None)),
            Ok(()) => Err("module validation did not stop before evaluation".into()),
        }
    })
}

impl Program<'_> {
    fn eval<'js>(&self, ctx: &Ctx<'js>, host: &HostCode) -> rquickjs::Result<rquickjs::Value<'js>> {
        match self {
            Self::File(source) => {
                let mut opts = EvalOptions::default();
                opts.global = true;
                opts.strict = false;
                opts.filename = Some(SCRIPT_FILE.into());
                let text = script_text(source).or_else(|e| throw(ctx, &e))?;
                ctx.eval_with_options(text, opts)
            }
            Self::Module(entry) => {
                entry.module.load(ctx)?;
                host.caller.load(ctx)?;
                let caller: rquickjs::Object<'_> = Module::import(ctx, "bae-call")?.finish()?;
                let entries: rquickjs::Object<'_> = caller.get("entries")?;
                let function: Function<'_> = entries.get(entry.export)?;
                let result = function.call((ctx.json_parse(entry.args.to_string())?,))?;
                rquickjs::promise::MaybePromise::from_value(result).finish()
            }
        }
    }
}

pub(crate) fn panel_source(source: &str) -> Result<String, String> {
    Ok(format!(
        "var __dock = new Panel(); (function(){{{}\n}}).call(__dock);",
        script_text(source)?
    ))
}

/// What runs for a script file: JSXBIN decoded (in memory only), the
/// `eval("@JSXBIN@…")` calls of a `.jsx` expanded, preprocessor lines blanked.
pub(crate) fn script_text(source: &str) -> Result<String, String> {
    if crate::jsxbin::is_jsxbin(source) {
        // Compiled panels can themselves evaluate a JSXBIN literal.
        let js = crate::jsxbin::decode(source)?;
        return Ok(crate::jsxbin::expand_embedded(&js).unwrap_or(js));
    }
    let expanded = crate::jsxbin::expand_embedded(source);
    Ok(strip_directives(expanded.as_deref().unwrap_or(source)))
}

pub(crate) fn interactive_file(
    source: crate::panel_program::InteractiveSource,
    endpoint: crate::interactive::Endpoint,
    limit: Option<Duration>,
) -> Result<Json, String> {
    use crate::interactive::Request;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};
    if crate::native::enabled() {
        return crate::native::interactive(source, endpoint, limit);
    }
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(MEMORY_LIMIT);
    rt.set_max_stack_size(JS_STACK);
    let until = |limit: Option<Duration>| limit.map(|limit| Instant::now() + limit);
    let deadline = Arc::new(Mutex::new(until(limit)));
    let (timer, stop) = (deadline.clone(), endpoint.stop.clone());
    rt.set_interrupt_handler(Some(Box::new(move || {
        stop.load(Ordering::Relaxed) || timer.lock().unwrap().is_some_and(|d| Instant::now() >= d)
    })));
    let stop = endpoint.stop.clone();
    let context = Context::full(&rt).map_err(|e| e.to_string())?;
    context.with(|ctx| {
        let version = std::rc::Rc::new(Version::default());
        let run = || -> rquickjs::Result<Json> {
            host_bridge(&ctx, endpoint.requests.clone(), version.clone())?;
            ctx.globals().set("__uiWait", Function::new(ctx.clone(), move |ctx: Ctx<'_>, tree: String| {
                let tree = serde_json::from_str(&tree).map_err(|e| rquickjs::Exception::throw_message(&ctx, &format!("{e}")))?;
                endpoint.stop.store(false, Ordering::Relaxed);
                if endpoint.requests.send(Request::Display(tree)).is_err() {return throw(&ctx, "script closed");}
                let event = endpoint.events.recv().map_err(|_| rquickjs::Exception::throw_message(&ctx, "script closed"))?;
                *deadline.lock().unwrap() = until(event.limit);
                version.next_run();
                Ok(event.value.to_string())
            })?)?;
            let host = host_code().map_err(|e| rquickjs::Exception::throw_message(&ctx, &e))?;
            host.api.load(&ctx)?.eval()?.1.finish::<()>()?;
            // `alert` keeps the prelude's report entry: it returns nothing, so it never suspends
            // the run and splits its undo step.
            ctx.eval::<(), _>("globalThis.__interactive = true; globalThis.confirm = (m,d,t) => __scriptQuestion('confirm',m,d,t); globalThis.prompt = (m,d,t) => __scriptQuestion('prompt',m,d,t);")?;
            let dock = matches!(&source, crate::panel_program::InteractiveSource::Panel(_));
            let result = match source {
                crate::panel_program::InteractiveSource::Panel(program) => program.eval(&ctx)?,
                crate::panel_program::InteractiveSource::Text(source, _) => {
                    Program::File(&source).eval(&ctx, host)?
                }
            };
            ctx.eval::<(), _>(if dock { "__finishUI(__dock, null)" } else { "__finishUI(null, null)" })?;
            if result.is_object() { return Ok(Json::Null); }
            let text = ctx.json_stringify(result)?.map(|s| s.to_string()).transpose()?;
            Ok(serde_json::from_str(text.as_deref().unwrap_or("null")).unwrap_or(Json::Null))
        };
        run().catch(&ctx).map_err(|e| match stop.load(Ordering::Relaxed) {
            true => crate::interactive::STOPPED.into(),
            false => describe(e, None),
        })
    })
}

/// Runs and UI events, and the host's versions as of its last answer.
#[derive(Default)]
struct Version(Cell<u64>, Cell<Versions>);

impl Version {
    /// The prelude's caches start over, and the host counts anew.
    fn next_run(&self) {
        self.0.set(self.0.get() + 1);
        self.1.set(Versions::default());
    }

    fn of(&self, version: impl Fn(Versions) -> u32) -> u64 {
        (self.0.get() << 32) | u64::from(version(self.1.get()))
    }
}

/// `__generation`, `__lists`, `__gone` and `__host` of a script running on its own
/// thread: host calls go to the thread serving its command
/// ([`crate::interactive::Request`]).
fn host_bridge<'js>(
    ctx: &Ctx<'js>,
    requests: std::sync::mpsc::SyncSender<crate::interactive::Request>,
    version: std::rc::Rc<Version>,
) -> rquickjs::Result<()> {
    use crate::interactive::Request;
    use std::sync::mpsc;
    let project = version.clone();
    ctx.globals().set(
        "__generation",
        Function::new(ctx.clone(), move || project.of(|v| v.project))?,
    )?;
    let lists = version.clone();
    ctx.globals().set(
        "__lists",
        Function::new(ctx.clone(), move || lists.of(|v| v.lists))?,
    )?;
    let gone = version.clone();
    ctx.globals().set(
        "__gone",
        Function::new(ctx.clone(), move || gone.of(|v| v.gone))?,
    )?;
    ctx.globals().set(
        "__host",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'_>, method: String, args: String| {
                let (reply, receive) = mpsc::sync_channel(0);
                let args = serde_json::from_str(&args)
                    .map_err(|e| rquickjs::Exception::throw_message(&ctx, &format!("{e}")))?;
                if requests.send(Request::Host(method, args, reply)).is_err() {
                    return throw(&ctx, "script closed");
                }
                match receive.recv() {
                    Ok((result, n)) => {
                        version.1.set(n);
                        result
                            .map(|v| v.to_string())
                            .map_err(|e| rquickjs::Exception::throw_message(&ctx, &e))
                    }
                    Err(_) => throw(&ctx, "script closed"),
                }
            },
        )?,
    )
}

/// A persistent session ([`crate::ScriptSessions`]): each source received
/// runs in the same context, one after another; each ends with
/// [`crate::interactive::Request::Done`].
pub(crate) fn session(
    code: std::sync::mpsc::Receiver<String>,
    requests: std::sync::mpsc::SyncSender<crate::interactive::Request>,
    limit: Duration,
) {
    use crate::interactive::Request;
    use std::sync::{Arc, Mutex};
    if crate::native::enabled() {
        return crate::native::session(code, requests, limit);
    }
    let fail = |e: String| {
        let _ = requests.send(Request::Done(Err(e)));
    };
    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => return fail(e.to_string()),
    };
    rt.set_memory_limit(MEMORY_LIMIT);
    rt.set_max_stack_size(JS_STACK);
    let deadline = Arc::new(Mutex::new(Instant::now() + limit));
    let timer = deadline.clone();
    rt.set_interrupt_handler(Some(Box::new(move || {
        Instant::now() >= *timer.lock().unwrap()
    })));
    let context = match Context::full(&rt) {
        Ok(context) => context,
        Err(e) => return fail(e.to_string()),
    };
    context.with(|ctx| {
        let version = std::rc::Rc::new(Version::default());
        let setup = || -> rquickjs::Result<&'static HostCode> {
            host_bridge(&ctx, requests.clone(), version.clone())?;
            // A session (a CEP page's `evalScript`) has no ScriptUI windows,
            // but the system's file and folder dialogs open, as in AE: the
            // thread waiting for the session shows them (`desktopDialog`).
            let dialogs = requests.clone();
            ctx.globals().set(
                "__uiWait",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'_>, tree: String| -> rquickjs::Result<String> {
                        let tree: Json = serde_json::from_str(&tree).map_err(|e| {
                            rquickjs::Exception::throw_message(&ctx, &e.to_string())
                        })?;
                        if tree["type"] != "application" {
                            return throw(
                                &ctx,
                                "ScriptUI windows are not available in this script session",
                            );
                        }
                        let (reply, receive) = std::sync::mpsc::sync_channel(0);
                        let args = serde_json::json!({ "op": tree["op"], "args": tree["args"] });
                        if dialogs
                            .send(crate::interactive::Request::Host(
                                "desktopDialog".into(),
                                args,
                                reply,
                            ))
                            .is_err()
                        {
                            return throw(&ctx, "script closed");
                        }
                        let answer = match receive.recv() {
                            Ok((Ok(value), _)) => serde_json::json!({ "value": value }),
                            Ok((Err(error), _)) => serde_json::json!({ "error": error }),
                            Err(_) => return throw(&ctx, "script closed"),
                        };
                        Ok(answer.to_string())
                    },
                )?,
            )?;
            let host = host_code().map_err(|e| rquickjs::Exception::throw_message(&ctx, &e))?;
            host.api.load(&ctx)?.eval()?.1.finish::<()>()?;
            Ok(host)
        };
        let host = match setup().catch(&ctx) {
            Ok(host) => host,
            Err(e) => return fail(describe(e, None)),
        };
        for source in code {
            *deadline.lock().unwrap() = Instant::now() + limit;
            // A new run: the prelude's caches start over.
            version.next_run();
            let run = || -> rquickjs::Result<Json> {
                let result = Program::File(&source).eval(&ctx, host)?;
                if result.is_object() {
                    return Ok(Json::Null);
                }
                let text = ctx
                    .json_stringify(result)?
                    .map(|s| s.to_string())
                    .transpose()?;
                Ok(serde_json::from_str(text.as_deref().unwrap_or("null")).unwrap_or(Json::Null))
            };
            let result = run().catch(&ctx).map_err(|e| describe(e, None));
            if requests.send(Request::Done(result)).is_err() {
                return;
            }
        }
    });
}

pub(crate) fn execute(
    state: &mut RunState<'_, '_, '_>,
    program: Program<'_>,
) -> Result<Json, String> {
    if !CURRENT.with(Cell::get).is_null() {
        return Err("a script cannot run another script".into());
    }
    if let Program::File(source) = program
        && crate::native::enabled()
    {
        return crate::native::execute(state, source);
    }
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(match &program {
        Program::File(_) => MEMORY_LIMIT,
        Program::Module(entry) => entry.heap_bytes,
    });
    rt.set_max_stack_size(JS_STACK);
    let limit = state.env.time_limit.unwrap_or(crate::TIME_LIMIT);
    let deadline = Instant::now() + limit;
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    let _current = Current::set(state);
    ctx.with(|ctx| {
        install_host(&ctx).map_err(|e| e.to_string())?;
        let host = host_code()?;
        host.api
            .load(&ctx)
            .and_then(|m| m.eval()?.1.finish::<()>())
            .catch(&ctx)
            .map_err(|e| format!("script prelude: {}", describe(e, None)))?;
        let text = program
            .eval(&ctx, host)
            .and_then(|value| {
                ctx.json_stringify(value)?
                    .map(|s| s.to_string())
                    .transpose()
            })
            .catch(&ctx)
            .map_err(|e| describe(e, (Instant::now() >= deadline).then_some(limit)))?;
        serde_json::from_str(text.as_deref().unwrap_or("null")).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod directive_tests {
    #[test]
    fn include_lines_run_the_file_and_other_directives_are_blank() {
        assert_eq!(
            super::strip_directives(
                "\u{feff}#target aftereffects\n  #include \"lib/a b.jsx\"\n//@include 'c.jsx'\nx();"
            ),
            "\n$._include(\"lib/a b.jsx\");\n$._include(\"c.jsx\");\nx();"
        );
    }
}

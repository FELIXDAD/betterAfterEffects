//! AE expressions on QuickJS (rquickjs).
//!
//! - One QuickJS runtime per thread, created on first use; the AE library
//!   (`prelude.js`) is loaded once. Compiled expressions are cached by source text.
//! - Sources are rewritten first ([`rewrite`]): vector operators, completion value,
//!   AE names (`value`, `position`, `wiggle`, …) as function-local variables.
//! - An evaluation [`Scope`] (thread-local, one per top-level `evaluate_comp`) holds
//!   the compiled comps expressions can reach, the per-call memo (property × time),
//!   the stack used to break cycles, collected errors and cross-layer dependencies.
//!   Host functions called from JavaScript read it; they never hold a borrow while
//!   calling back into JavaScript.

mod depth;
pub(crate) mod fast;
mod limit;
pub(crate) mod noise;
mod path;
pub(crate) mod rewrite;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, PoisonError};

use bae_model::{PrimPath, Time, Value};
use rquickjs::context::EvalOptions;
use rquickjs::function::Args;
use rquickjs::{
    Array, CatchResultExt, CaughtError, Context, Ctx, Function, IntoJs, Object, Runtime,
};

use crate::curve::Curve;
use crate::eval::{CompiledComp, Cx, ExprProp, Prop, num};
use crate::evaluated::AttrError;
use crate::reads::{ExprRead, ReadKind};
use crate::schema::transform as tr;

/// The expression prelude (prelude.js), kept deflated in the executable
/// (`build.rs`) and inflated when the first expression engine starts.
fn prelude() -> &'static str {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        use std::io::Read as _;
        let mut text = String::new();
        flate2::read::DeflateDecoder::new(
            &include_bytes!(concat!(env!("OUT_DIR"), "/prelude.js.deflate"))[..],
        )
        .read_to_string(&mut text)
        .expect("build.rs deflates the UTF-8 prelude");
        text
    })
}

/// Script name used in QuickJS stack traces (to find the failing line).
const EXPR_FILE: &str = "expression";

/// An expression's `__fns` index and whether it reads `value`, or the compile
/// error.
type Compiled = Result<(u32, bool), String>;

struct Engine {
    _rt: Runtime,
    ctx: Context,
    /// Source → index into the JS array `__fns`, or the compile error.
    compiled: HashMap<Arc<str>, Compiled>,
    /// The same by the source's address (compiled comps keep their sources
    /// across frames), holding the source so the address stays its own.
    by_ptr: rustc_hash::FxHashMap<usize, (Arc<str>, Compiled)>,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    static SCOPE: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

impl Engine {
    fn new() -> Engine {
        let rt = Runtime::new().expect("QuickJS runtime");
        // Expressions are small; a runaway loop should not take the app down.
        rt.set_memory_limit(256 << 20);
        rt.set_interrupt_handler(Some(Box::new(|| limit::spend(JS_TURNS))));
        // Native stack QuickJS may use from the entry point ([`with_js`] resets it),
        // shared by the nested expression evaluations (at most MAX_DEPTH) and user
        // recursion. Small enough to leave room on 1 MiB thread stacks (Windows main
        // thread), so deep recursion is a RangeError, never a crash.
        rt.set_max_stack_size(JS_STACK);
        let ctx = Context::full(&rt).expect("QuickJS context");
        ctx.with(|ctx| {
            install_host(&ctx).expect("host functions");
            ctx.eval::<(), _>(prelude())
                .catch(&ctx)
                .unwrap_or_else(|e| panic!("expression prelude: {e}"));
            ctx.globals()
                .set("__fns", Array::new(ctx.clone()).expect("array"))
                .expect("__fns");
        });
        Engine {
            _rt: rt,
            ctx,
            compiled: HashMap::new(),
            by_ptr: rustc_hash::FxHashMap::default(),
        }
    }
}

/// Engines made ahead of use by [`prewarm`] (creating one takes a few ms: the
/// runtime, the context and the prelude).
static PREWARMED: std::sync::Mutex<Vec<Engine>> = std::sync::Mutex::new(Vec::new());

/// Make an expression engine now, on this (background) thread, for the first
/// thread that evaluates expressions to take over instead of creating one
/// while the user waits (the app's warm-up runs this at startup).
pub fn prewarm() {
    let engine = Engine::new();
    PREWARMED.lock().unwrap().push(engine);
}

fn take_or_new() -> Engine {
    let ready = PREWARMED.lock().unwrap().pop();
    ready.unwrap_or_else(Engine::new)
}

/// Turns and calls between two questions of QuickJS whether to go on
/// (`JS_INTERRUPT_COUNTER_INIT`).
const JS_TURNS: u64 = 10_000;

/// QuickJS stack budget, see [`Engine::new`].
const JS_STACK: usize = 384 << 10;

/// Run `f` inside this thread's JavaScript context. Only called from Rust (never from
/// a host function), so it is the outermost entry into JavaScript.
pub(crate) fn with_js<R>(f: impl FnOnce(&Ctx<'_>) -> R) -> R {
    let ctx = ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        e.get_or_insert_with(take_or_new).ctx.clone()
    });
    ctx.with(|ctx| {
        // QuickJS measures its stack limit from the stack top recorded when the
        // runtime was created; measure it from here instead, so the budget does not
        // depend on where the runtime happened to be created.
        // SAFETY: `ctx` is a live context of this thread's runtime, so the runtime
        // pointer is valid; JS_UpdateStackTop only reads the current stack pointer.
        unsafe {
            rquickjs::qjs::JS_UpdateStackTop(rquickjs::qjs::JS_GetRuntime(ctx.as_raw().as_ptr()));
        }
        f(&ctx)
    })
}

// ---------------------------------------------------------------------------
// Scope
// ---------------------------------------------------------------------------

/// An evaluation on the stack: comp id, layer, property, comp time.
type Key = (usize, usize, PrimPath, Arc<str>, i64);

/// Memo key: comp id, layer, the compiled property (its address: the scope's
/// comps outlive the scope) and comp time. Integers only, so a lookup costs a
/// few multiplies instead of hashing paths (1000-layer comps look up every
/// property twice per frame). The stack still compares paths, so a second
/// compiled copy of a property only costs a second memo entry.
type MemoKey = (usize, usize, usize, i64);

fn memo_key(cx: &Cx<'_, '_>, e: &ExprProp) -> MemoKey {
    (cx.comp, cx.layer, std::ptr::from_ref(e) as usize, cx.ct.0)
}

type Memo = rustc_hash::FxHashMap<MemoKey, Value>;

thread_local! {
    /// The last scope's memo, emptied: the next frame reuses its table.
    static MEMO_POOL: RefCell<Memo> = RefCell::new(Memo::default());
}

/// Project settings and footage items for expressions (`colorDepth`,
/// `thisProject`, `footage(name)`, a footage layer's `source`).
#[derive(Debug, Default)]
pub(crate) struct ProjectInfo {
    /// The `Project` prim, when there is one.
    pub(crate) path: Option<PrimPath>,
    pub(crate) bit_depth: u32,
    pub(crate) linear_blending: bool,
    pub(crate) display_frames: bool,
    /// The project's expressions run on AE's legacy ExtendScript engine (ES3:
    /// later syntax is a syntax error there).
    pub(crate) extendscript: bool,
    /// Display name, path, facts.
    pub(crate) assets: Vec<(String, PrimPath, crate::AssetInfo)>,
}

/// State of one top-level evaluation.
pub(crate) struct Scope {
    comps: Vec<Arc<CompiledComp>>,
    project: Arc<ProjectInfo>,
    /// Layer pixels for `sampleImage` (none: transparent black).
    samples: Option<Arc<crate::ImageSamples>>,
    by_path: HashMap<PrimPath, usize>,
    by_name: HashMap<String, usize>,
    memo: Memo,
    stack: Vec<Key>,
    /// Errors by comp id, deduplicated by (prim, attr).
    errors: Vec<(usize, AttrError)>,
    /// (comp id, layer) → layers it read through expressions.
    deps: BTreeSet<((usize, usize), (usize, usize))>,
    /// Every read, when tracing ([`crate::Evaluator::evaluate_attribute_traced`]).
    reads: Option<Vec<ExprRead>>,
    // Top-level settled expressions often all read the same slider.
    // Merge identical slices before copying the individual reads.
    replayed: BTreeSet<Arc<[ExprRead]>>,
    untracked: bool,
    /// Set when an evaluation hit [`MAX_DEPTH`]: everything above it on the stack is
    /// incomplete (not memoised, errors not recorded) and is retried by the caller's
    /// warm-up passes ([`warm_up`]).
    deferred: bool,
    /// Tells the JavaScript side a new scope began: its comp and layer facts
    /// (by comp id, which is per scope) are fetched again.
    generation: u32,
}

thread_local! {
    static GENERATION: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The generation the JavaScript side has.
    static SENT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Nested expression evaluations allowed on the native stack. Deeper dependency
/// chains are resolved by repeated passes that memoise them from the far end, so the
/// stack use is bounded whatever the chain length.
const MAX_DEPTH: usize = 4;

impl Scope {
    pub(crate) fn new(comps: Vec<Arc<CompiledComp>>) -> Scope {
        let by_path = comps
            .iter()
            .enumerate()
            .map(|(i, c)| (c.path.clone(), i))
            .collect();
        let mut by_name = HashMap::new();
        for (i, c) in comps.iter().enumerate() {
            by_name.entry(c.name.clone()).or_insert(i);
        }
        Scope {
            comps,
            project: Arc::default(),
            samples: None,
            by_path,
            by_name,
            memo: MEMO_POOL.with(|p| std::mem::take(&mut *p.borrow_mut())),
            stack: Vec::new(),
            errors: Vec::new(),
            deps: BTreeSet::new(),
            reads: None,
            replayed: BTreeSet::new(),
            untracked: false,
            deferred: false,
            generation: GENERATION.with(|g| {
                g.set(g.get().wrapping_add(1));
                g.get()
            }),
        }
    }

    /// Records every read for [`ScopeResult::reads`].
    pub(crate) fn traced(mut self) -> Scope {
        self.reads = Some(Vec::new());
        self
    }

    pub(crate) fn with_project(mut self, project: Arc<ProjectInfo>) -> Scope {
        self.project = project;
        self
    }

    pub(crate) fn with_samples(mut self, samples: Option<Arc<crate::ImageSamples>>) -> Scope {
        self.samples = samples;
        self
    }

    pub(crate) fn comp_id(&self, path: &PrimPath) -> Option<usize> {
        self.by_path.get(path).copied()
    }
}

/// What a finished scope reports back.
pub(crate) struct ScopeResult {
    pub errors: Vec<(usize, AttrError)>,
    pub deps: BTreeSet<((usize, usize), (usize, usize))>,
    pub comps: Vec<Arc<CompiledComp>>,
    /// Sorted reads of a traced scope.
    pub reads: Vec<ExprRead>,
    pub untracked: bool,
}

/// Install `scope` for the duration of `f` (no-op nesting: an active scope is reused).
pub(crate) fn with_scope<R>(scope: Scope, f: impl FnOnce() -> R) -> (R, Option<ScopeResult>) {
    let installed = SCOPE.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_some() {
            false
        } else {
            *s = Some(scope);
            true
        }
    });
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            if self.0 {
                SCOPE.with(|s| s.borrow_mut().take());
            }
        }
    }
    let reset = Reset(installed);
    let r = f();
    let result = installed
        .then(|| SCOPE.with(|s| s.borrow_mut().take()))
        .flatten()
        .map(|mut s| {
            let mut memo = std::mem::take(&mut s.memo);
            memo.clear();
            MEMO_POOL.with(|p| *p.borrow_mut() = memo);
            ScopeResult {
                errors: s.errors,
                deps: s.deps,
                comps: s.comps,
                reads: s
                    .reads
                    .map(|mut reads| {
                        for replay in s.replayed {
                            reads.extend_from_slice(&replay);
                        }
                        reads.sort_unstable();
                        reads.dedup();
                        reads
                    })
                    .unwrap_or_default(),
                untracked: s.untracked,
            }
        });
    drop(reset);
    (r, result)
}

/// Comp id of `path` in the active scope.
pub(crate) fn scope_comp_id(path: &PrimPath) -> Option<usize> {
    SCOPE.with(|s| s.borrow().as_ref().and_then(|s| s.comp_id(path)))
}

fn scope_samples() -> Option<Arc<crate::ImageSamples>> {
    SCOPE.with(|s| s.borrow().as_ref().and_then(|s| s.samples.clone()))
}

fn scope_project() -> Arc<ProjectInfo> {
    SCOPE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| s.project.clone())
            .unwrap_or_default()
    })
}

/// A footage item as expressions see it.
fn footage_to_js<'js>(
    ctx: &Ctx<'js>,
    name: &str,
    a: &crate::AssetInfo,
) -> rquickjs::Result<Object<'js>> {
    let o = Object::new(ctx.clone())?;
    o.set("name", name)?;
    o.set("width", a.width)?;
    o.set("height", a.height)?;
    o.set("pixelAspect", a.pixel_aspect)?;
    o.set("duration", a.duration.map_or(0.0, |d| d.as_seconds()))?;
    o.set(
        "frameDuration",
        a.frame_rate
            .map_or(0.0, |r| r.frame_duration().as_seconds()),
    )?;
    o.set("ntscDropFrame", false)?;
    if let Some(d) = &a.data {
        o.set("dataFormat", d.source.format.token())?;
        // Identity of the parsed data: `sourceData` is parsed again only when it changes.
        o.set("dataId", std::sync::Arc::as_ptr(&d.source) as usize as f64)?;
    }
    Ok(o)
}

/// The data of the footage item called `name` (data footage only).
fn scope_data(name: &str) -> Option<crate::evaluated::DataRef> {
    note_untracked();
    let p = scope_project();
    let (_, path, a) = p.assets.iter().find(|(n, ..)| n == name)?;
    note_read(|| ExprRead::prim(path.clone(), ReadKind::Prim, None));
    a.data.clone()
}

fn data_to_js<'js>(
    ctx: &Ctx<'js>,
    v: &bae_model::data::DataValue,
) -> rquickjs::Result<rquickjs::Value<'js>> {
    use bae_model::data::DataValue;
    match v {
        DataValue::Number(n) => n.into_js(ctx),
        DataValue::String(s) => s.as_str().into_js(ctx),
        DataValue::Array(a) => a.clone().into_js(ctx),
    }
}

fn scope_comp(c: usize) -> Option<Arc<CompiledComp>> {
    SCOPE.with(|s| s.borrow().as_ref().and_then(|s| s.comps.get(c).cloned()))
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

/// Evaluate the expression of `e` at `cx`. Errors are recorded in the scope and the
/// pre-expression value is returned, as AE does.
pub(crate) fn evaluate(ctx: &Ctx<'_>, cx: &Cx<'_, '_>, e: &ExprProp) -> Value {
    let key = memo_key(cx, e);
    let state = SCOPE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref()?;
        if let Some(v) = s.memo.get(&key) {
            return Some(Some(v.clone()));
        }
        // On the stack at any time: the property reading itself (`value`,
        // `valueAtTime`, `velocity`) or a cycle → pre-expression value, as in AE.
        s.stack
            .iter()
            .any(|k| k.0 == cx.comp && k.1 == cx.layer && k.2 == e.prim && *k.3 == *e.attr)
            .then_some(None)
    });
    match state {
        Some(Some(v)) => {
            // A steady caller can itself be cached. Its trace must include
            // a callee evaluated earlier in this scope, even on a memo hit.
            SCOPE.with(|s| {
                if let Some(s) = s.borrow_mut().as_mut()
                    && !s.stack.is_empty()
                    && let Some(reads) = &mut s.reads
                {
                    e.settled.get(s.comps[cx.comp].epoch, |cached| {
                        if let Some(cached) = cached {
                            reads.extend_from_slice(cached);
                        }
                        false
                    });
                }
            });
            return v;
        }
        Some(None) => return e.base.sample(cx),
        None if SCOPE.with(|s| s.borrow().is_none()) => return e.base.sample(cx),
        None => {}
    }
    if is_given_up(cx, e) {
        return e.base.sample(cx);
    }
    let running = limit::Running::start(&e.source);
    // AE's ExtendScript engine knows ES3 only: later syntax is its syntax error.
    if SCOPE.with(|s| s.borrow().as_ref().is_some_and(|s| s.project.extendscript))
        && let Some((line, message)) = es3_error(&e.source)
    {
        record_error(cx, e, format!(" at line {line}: {message}"));
        return e.base.sample(cx);
    }
    // Compiled expressions run in Rust. Those reading only their own property
    // need no stack entry or dependency; the others are on the stack like JS
    // (cycles, the depth limit). Anything unusual falls back to JS.
    let fast = e.fast.as_ref().filter(|_| fast_enabled());
    let comp = fast.and_then(|_| scope_comp(cx.comp));
    if let Some(v) = comp.as_deref().and_then(|c| {
        e.settled.get(c.epoch, |cached| {
            SCOPE.with(|s| {
                let mut s = s.borrow_mut();
                let Some(s) = s.as_mut() else { return true };
                let Some(reads) = &mut s.reads else {
                    return true;
                };
                let Some(cached) = cached else { return false };
                if s.stack.is_empty() {
                    s.replayed.insert(cached.clone());
                } else {
                    // Include transitive reads in an enclosing steady call.
                    reads.extend_from_slice(cached);
                }
                true
            })
        })
    }) {
        count(&e.source, Run::Compiled);
        SCOPE.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.memo.insert(key, v.clone());
            }
        });
        return v;
    }
    let pre = e.base.sample(cx);
    if let Some(f) = fast {
        let stacked = f.reads_others();
        if stacked && !push(cx, e) {
            return pre;
        }
        let mark = SCOPE.with(|s| {
            s.borrow()
                .as_ref()
                .and_then(|s| s.reads.as_ref().map(Vec::len))
        });
        let value = eval_fast(f, cx, e, &pre);
        if stacked {
            pop();
            if is_deferred() {
                return pre;
            }
        }
        if let Some((value, steady)) = value {
            count(&e.source, Run::Compiled);
            #[cfg(test)]
            FAST_HITS.with(|h| h.set(h.get() + 1));
            if steady && let Some(c) = &comp {
                let reads = mark.and_then(|i| {
                    SCOPE.with(|s| {
                        let s = s.borrow();
                        let reads = s.as_ref()?.reads.as_ref()?;
                        Some(Arc::from(&reads[i..]))
                    })
                });
                e.settled.set(c.epoch, value.clone(), reads);
            }
            SCOPE.with(|s| {
                if let Some(s) = s.borrow_mut().as_mut() {
                    s.memo.insert(key, value.clone());
                }
            });
            return value;
        }
    }
    if !push(cx, e) {
        return pre;
    }
    count(&e.source, Run::JavaScript);
    let (func, reads_value) = match compile(ctx, &e.source) {
        Ok(f) => f,
        Err(msg) => {
            count(&e.source, Run::Error);
            pop();
            record_error(cx, e, msg);
            return pre;
        }
    };
    let result = call(ctx, &func, cx, e, e.seed, reads_value);
    pop();
    if is_deferred() {
        // A dependency was too deep to finish here; a later warm-up pass retries.
        return pre;
    }
    let value = match result.and_then(|js| to_value(js, &pre, e.range, third(&e.attr))) {
        Ok(v) => v,
        Err(msg) => {
            count(&e.source, Run::Error);
            record_error(cx, e, over_or(&running, msg));
            pre
        }
    };
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.memo.insert(key, value.clone());
        }
    });
    value
}

/// `e` was stopped in this scope already, at another time or for another unit
/// of a text: it is not tried again.
fn is_given_up(cx: &Cx<'_, '_>, e: &ExprProp) -> bool {
    SCOPE.with(|s| {
        s.borrow().as_ref().is_some_and(|s| {
            s.errors.iter().any(|(c, err)| {
                *c == cx.comp
                    && err.message == limit::ENDLESS
                    && err.prim == e.prim
                    && *err.attr == *e.attr
            })
        })
    })
}

/// The error of an expression that failed with `message`.
fn over_or(running: &limit::Running<'_>, message: String) -> String {
    if running.is_over() {
        limit::ENDLESS.to_owned()
    } else {
        message
    }
}

/// Puts the evaluation of `e` on the stack; `false` (deferred) past the
/// depth limit.
fn push(cx: &Cx<'_, '_>, e: &ExprProp) -> bool {
    SCOPE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().expect("scope");
        if s.stack.len() >= MAX_DEPTH {
            s.deferred = true;
            return false;
        }
        s.stack
            .push((cx.comp, cx.layer, e.prim.clone(), e.attr.clone(), cx.ct.0));
        true
    })
}

fn pop() {
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.stack.pop();
        }
    });
}

/// One text unit's value of an Expression Selector's Amount (AE-TXT-076): the
/// expression run with `textIndex` (1-based), `textTotal` and `selectorValue`
/// (0–100 per component), and `random()` seeded per unit. A number applies
/// to every component. `None` (the error noted on the property) when it fails.
pub(crate) fn evaluate_selector(
    ctx: &Ctx<'_>,
    cx: &Cx<'_, '_>,
    e: &ExprProp,
    index: usize,
    total: usize,
    selector_value: [f64; 3],
) -> Option<[f64; 3]> {
    if SCOPE.with(|s| s.borrow().is_none()) || is_given_up(cx, e) {
        return None;
    }
    let running = limit::Running::start(&e.source);
    if let Some(f) = e.fast.as_ref().filter(|_| fast_enabled())
        && let Some(v) = eval_fast_selector(f, cx, e, index, total, selector_value)
    {
        return Some(v);
    }
    let (func, reads_value) = match compile(ctx, &e.source) {
        Ok(f) => f,
        Err(msg) => {
            record_error(cx, e, msg);
            return None;
        }
    };
    let globals = ctx.globals();
    let names = ["textIndex", "textTotal", "selectorValue"];
    let set = || -> rquickjs::Result<()> {
        globals.set(names[0], (index + 1) as f64)?;
        globals.set(names[1], total as f64)?;
        globals.set(names[2], selector_value.to_vec())
    };
    if let Err(err) = set() {
        record_error(cx, e, err.to_string());
        return None;
    }
    let result = call(
        ctx,
        &func,
        cx,
        e,
        fast::hash(e.seed, index as u32),
        reads_value,
    );
    // The names exist only inside Expression Selectors (AE).
    for name in names {
        let _ = globals.remove(name);
    }
    match result.and_then(|js| to_value(js, &Value::FloatList(Vec::new()), None, 0.0)) {
        Ok(Value::FloatList(c)) if !c.is_empty() => {
            let at = |i: usize| c.get(i).copied().unwrap_or(c[c.len() - 1]);
            Some([at(0), at(1), at(2)])
        }
        Ok(_) => None,
        Err(msg) => {
            record_error(cx, e, over_or(&running, msg));
            None
        }
    }
}

/// [`evaluate_selector`] through the fast path: no stack entry, as the JS
/// path; `random` seeded per text unit.
fn eval_fast_selector(
    f: &fast::Fast,
    cx: &Cx<'_, '_>,
    e: &ExprProp,
    index: usize,
    total: usize,
    selector_value: [f64; 3],
) -> Option<[f64; 3]> {
    let comp = scope_comp(cx.comp)?;
    let layer = comp.layers.get(cx.layer)?;
    let env = FastEnv {
        cx,
        e,
        layer,
        tick: comp.frame_rate.frame_duration().as_seconds() / 1024.0,
        flat: false,
        seed: e.seed,
        selector: Some(((index + 1) as f64, total as f64, selector_value)),
        rng: fast::hash(e.seed, index as u32),
    };
    let c = match f.eval(&env)?.0 {
        fast::Out::Nums(c) => c,
        fast::Out::Bool(b) => smallvec::smallvec![f64::from(u8::from(b))],
        fast::Out::Str(_) => return None,
    };
    if c.is_empty() || c.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let at = |i: usize| c.get(i).copied().unwrap_or(c[c.len() - 1]);
    Some([at(0), at(1), at(2)])
}

/// Where a point's third number goes that an expression leaves out: 0, but
/// a Scale's is 100, whatever the property has (AE 26.2.1).
fn third(attr: &str) -> f64 {
    let scale = attr.rsplit(':').next() == Some("scale");
    if scale { 100.0 } else { 0.0 }
}

/// Whether an expression may give the property `count` numbers (AE 26.2.1):
/// one where there is one, two or three for a point, four for a color. Of
/// others After Effects turns the expression off.
fn fits(template: &Value, count: usize) -> Result<(), String> {
    let (least, dimension) = match template {
        Value::Float(_) | Value::Int(_) | Value::Bool(_) | Value::Time(_) => (1, 1),
        Value::Vec2(_) => (2, 2),
        Value::Vec3(_) => (2, 3),
        Value::Color(_) => (4, 4),
        _ => return Ok(()),
    };
    // (A point in the plane takes a third number and has no use for it.)
    let most = if dimension == 2 { 3 } else { dimension };
    match count {
        0 => Err(UNDEFINED.into()),
        n if (least..=most).contains(&n) => Ok(()),
        n => Err(format!(
            "expression result must be of dimension {dimension}, not {n}"
        )),
    }
}

const UNDEFINED: &str =
    "Undefined value used in expression (could be an out of range array subscript?)";

/// The value of a property (`template`: the one before the expression) for the
/// numbers its expression gives ([`fits`]), each brought into its `range`.
/// `None`: the property has no numbers.
fn typed(
    template: &Value,
    numbers: &[f64],
    range: Option<(f64, f64)>,
    third: f64,
) -> Option<Value> {
    let pick = |i: usize, fallback: f64| match (numbers.get(i), range) {
        (Some(v), Some((lo, hi))) => v.clamp(lo, hi),
        (Some(v), None) => *v,
        (None, _) => fallback,
    };
    Some(match template {
        Value::Float(_) => Value::Float(pick(0, 0.0)),
        Value::Int(_) => Value::Int(pick(0, 0.0).round() as i64),
        // AE 26.2.1: a checkbox is on from a half on.
        Value::Bool(_) => Value::Bool(pick(0, 0.0) >= 0.5),
        Value::Time(_) => Value::Time(Time::from_seconds(pick(0, 0.0))),
        Value::Vec2(t) => Value::Vec2([pick(0, t[0]), pick(1, t[1])]),
        Value::Vec3(t) => Value::Vec3([pick(0, t[0]), pick(1, t[1]), pick(2, third)]),
        Value::Color(t) => {
            let alpha = pick(3, t[3]).clamp(0.0, 1.0);
            Value::Color([pick(0, t[0]), pick(1, t[1]), pick(2, t[2]), alpha])
        }
        Value::FloatList(_) => Value::FloatList(numbers.to_vec()),
        _ => return None,
    })
}

thread_local! {
    /// Off: every expression runs in JavaScript ([`set_compiled_expressions`]).
    static COMPILED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(test)]
thread_local! {
    /// Evaluations the fast path finished.
    pub(crate) static FAST_HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Runs the expressions this thread evaluates compiled (the default) or all
/// in JavaScript, which tests compare the compiled path with.
#[doc(hidden)]
pub fn set_compiled_expressions(on: bool) {
    COMPILED.with(|c| c.set(on));
}

/// Counting evaluations by expression (tools measuring how much runs
/// compiled): source → runs compiled, runs in JavaScript, of those the ones
/// ending in an error.
static COUNTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static COUNTS: std::sync::Mutex<Option<Counts>> = std::sync::Mutex::new(None);

type Counts = HashMap<Arc<str>, (u32, u32, u32)>;

/// Starts counting evaluations by expression (from zero), or stops.
#[doc(hidden)]
pub fn count_expressions(on: bool) {
    *COUNTS.lock().unwrap() = on.then(HashMap::new);
    COUNTING.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The counts so far: each expression's source, its runs compiled, its
/// runs in JavaScript and how many of those ended in an error.
#[doc(hidden)]
pub fn expression_counts() -> Vec<(Arc<str>, u32, u32, u32)> {
    COUNTS
        .lock()
        .unwrap()
        .iter()
        .flatten()
        .map(|(s, (c, j, e))| (s.clone(), *c, *j, *e))
        .collect()
}

#[derive(Clone, Copy)]
enum Run {
    Compiled,
    JavaScript,
    Error,
}

fn count(source: &Arc<str>, run: Run) {
    if !COUNTING.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Some(counts) = COUNTS.lock().unwrap().as_mut() {
        let c = counts.entry(source.clone()).or_default();
        match run {
            Run::Compiled => c.0 += 1,
            Run::JavaScript => c.1 += 1,
            Run::Error => c.2 += 1,
        }
    }
}

/// Whether `source` compiles to the Rust path.
#[doc(hidden)]
pub fn expression_compiles(source: &str) -> bool {
    fast::Fast::compile(source).is_some()
}

/// Why `source` does not compile (`None` when it does): the compiler's
/// first refusal, by stage and token kind, with none of the source's text.
pub fn expression_refusal(source: &str) -> Option<String> {
    fast::Fast::build(source).err()
}

fn fast_enabled() -> bool {
    COMPILED.with(std::cell::Cell::get)
}

/// What the fast path reads: the property's own pre-expression value, keys
/// and seed, exactly as the JS host functions give them to `value`,
/// `valueAtTime`, `velocityAtTime` and the keyframe list.
struct FastEnv<'a, 'b, 'js> {
    cx: &'a Cx<'b, 'js>,
    e: &'a ExprProp,
    layer: &'a crate::eval::CompiledLayer,
    /// AE's 1/1024-frame time grid.
    tick: f64,
    /// A 2D layer's Position, Anchor Point or Scale: two components in JS.
    flat: bool,
    seed: u32,
    /// In an Expression Selector: `textIndex`, `textTotal`, `selectorValue`.
    selector: Option<(f64, f64, [f64; 3])>,
    /// What `random` is seeded from.
    rng: u32,
}

impl FastEnv<'_, '_, '_> {
    fn sample(&self, ct: Time) -> fast::Nums {
        self.note(Some(ct));
        let cx = Cx {
            ct,
            lt: self.layer.timing.layer_time(ct),
            ..*self.cx
        };
        let mut out = nums(&self.e.base.sample(&cx));
        if self.flat {
            out.truncate(2);
        }
        out
    }

    fn grid(&self, t: f64) -> f64 {
        (t / self.tick).round() * self.tick
    }

    fn keys(&self) -> Option<CompKeys<'_>> {
        let curve = self.e.base.curve()?;
        let timing = &self.layer.timing;
        Some(CompKeys { curve, timing })
    }

    /// The property read its own value (at `ct`) or keyframes (`None`).
    fn note(&self, ct: Option<Time>) {
        note_read(|| ExprRead::attr(self.e.prim.clone(), &self.e.attr, ct));
    }
}

/// The keyframes of a layer's property as an expression counts them: in the order
/// they come in the comp, which a negative stretch turns around. One is found without
/// the others: sound turned into keyframes has one for every frame.
struct CompKeys<'a> {
    curve: &'a Curve,
    timing: &'a crate::LayerTiming,
}

impl<'a> CompKeys<'a> {
    fn get(&self, index: usize) -> Option<(Time, &'a Value)> {
        let index = match self.timing.stretch < 0.0 {
            true => self.curve.len().checked_sub(index + 1)?,
            false => index,
        };
        let (t, v) = self.curve.key(index)?;
        Some((self.timing.comp_time(t), v))
    }

    /// The first of those nearest to `t` seconds; `None` for a time that is none.
    fn nearest(&self, t: f64) -> Option<usize> {
        if !t.is_finite() {
            return None;
        }
        let at = |i: usize| self.get(i).map_or(f64::INFINITY, |(t, _)| t.as_seconds());
        let (mut from, mut to) = (0, self.curve.len());
        while from < to {
            let middle = from + (to - from) / 2;
            if at(middle) < t {
                from = middle + 1;
            } else {
                to = middle;
            }
        }
        // `from` is the first that is not before `t`.
        match from.checked_sub(1) {
            Some(before) if t - at(before) <= at(from) - t => Some(before),
            _ => Some(from),
        }
    }
}

impl fast::Env for FastEnv<'_, '_, '_> {
    fn now(&self) -> f64 {
        self.cx.ct.as_seconds()
    }

    fn pre(&self, t: f64) -> fast::Nums {
        self.sample(Time::from_seconds(self.grid(t)))
    }

    fn bounds(&self) -> (f64, f64) {
        note_read(|| ExprRead::prim(self.layer.path.clone(), ReadKind::Prim, None));
        let a = self.layer.timing.in_point.as_seconds();
        let b = self.layer.timing.out_point.as_seconds();
        (a.min(b), a.max(b))
    }

    fn key_count(&self) -> usize {
        self.note(None);
        self.keys().map_or(0, |keys| keys.curve.len())
    }

    fn key(&self, index: usize) -> Option<(f64, fast::Nums)> {
        self.note(None);
        let (t, v) = self.keys()?.get(index)?;
        let mut v = nums(v);
        if self.flat {
            v.truncate(2);
        }
        Some((t.as_seconds(), v))
    }

    fn nearest_key(&self, t: f64) -> Option<usize> {
        self.note(None);
        self.keys()?.nearest(t)
    }

    fn pre_velocity(&self, t: f64) -> fast::Nums {
        let q = self.grid(t);
        let (t0, t1) = (Time::from_seconds(q), Time::from_seconds(q + self.tick));
        let (a, b) = (self.sample(t0), self.sample(t1));
        let dt = (t1 - t0).as_seconds();
        a.iter().zip(&b).map(|(a, b)| (b - a) / dt).collect()
    }

    fn seed(&self) -> u32 {
        self.seed
    }

    fn here(&self) -> (usize, usize) {
        (self.cx.comp, self.cx.layer)
    }

    fn layer_index(&self, comp: usize, which: fast::Which<'_>) -> Option<usize> {
        let comp = scope_comp(comp)?;
        match which {
            fast::Which::Index(i) => (i <= comp.layers.len()).then(|| i - 1),
            fast::Which::Name(name) => comp.layer_named(name),
        }
    }

    fn layer_name(&self, comp: usize, layer: usize) -> Option<Arc<str>> {
        let comp = scope_comp(comp)?;
        let layer = comp.layers.get(layer)?;
        note_read(|| ExprRead::prim(layer.path.clone(), ReadKind::Prim, None));
        if let crate::eval::CompiledSource::Asset(p, _)
        | crate::eval::CompiledSource::Comp { path: p, .. } = &layer.source
        {
            note_read(|| ExprRead::prim(p.clone(), ReadKind::Prim, None));
        }
        Some(layer.name.clone())
    }

    fn layer_facts(&self, c: usize, layer: usize) -> Option<fast::LayerFacts> {
        // The same reads as its name (`layerInfo`).
        self.layer_name(c, layer)?;
        let comp = scope_comp(c)?;
        let l = comp.layers.get(layer)?;
        let size = match l.kind {
            bae_model::LayerKind::Camera | bae_model::LayerKind::Light => None,
            // A null is a 100 × 100 solid in AE.
            bae_model::LayerKind::Null => Some([100.0, 100.0]),
            _ => {
                let (w, h) = l.source_size(&comp);
                Some([f64::from(w), f64::from(h)])
            }
        };
        Some(fast::LayerFacts {
            in_point: l.timing.in_point.as_seconds(),
            out_point: l.timing.out_point.as_seconds(),
            start_time: l.timing.start_time.as_seconds(),
            size,
            kind: l.kind,
        })
    }

    fn comp_facts(&self, comp: usize) -> Option<fast::CompFacts> {
        let comp = scope_comp(comp)?;
        note_read(|| ExprRead::prim(comp.path.clone(), ReadKind::Prim, None));
        Some(fast::CompFacts {
            display_start: comp.display_start.as_seconds(),
            width: f64::from(comp.width),
            height: f64::from(comp.height),
            duration: comp.duration.as_seconds(),
            frame_duration: comp.frame_rate.frame_duration().as_seconds(),
            num_layers: comp.layers.len(),
            pixel_aspect: comp.pixel_aspect,
        })
    }

    fn effect(
        &self,
        comp: usize,
        layer: usize,
        which: fast::Which<'_>,
    ) -> Option<(PrimPath, bool)> {
        let comp = scope_comp(comp)?;
        let e = find_effect(&comp.layers.get(layer)?.effects, which)?;
        note_read(|| ExprRead::attr(e.path.clone(), "enabled", None));
        Some((e.path.clone(), e.match_name == "ADBE Layer Control"))
    }

    fn param(
        &self,
        comp: usize,
        layer: usize,
        effect: &PrimPath,
        which: fast::Which<'_>,
    ) -> Option<fast::Attr> {
        let comp = scope_comp(comp)?;
        let e = comp
            .layers
            .get(layer)?
            .effects
            .iter()
            .find(|e| e.path == *effect)?;
        e.names.attr(which, || param_attr(e, which))
    }

    fn seed_of(&self, p: &fast::PropRef) -> u32 {
        scope_comp(p.comp)
            .and_then(|comp| {
                let layer = comp.layers.get(p.layer)?;
                Some(seed_prefix(own(p.prim_str(), layer), p.attr.as_str()))
            })
            .unwrap_or_default()
    }

    fn content(
        &self,
        comp: usize,
        layer: usize,
        parent: Option<&PrimPath>,
        which: fast::Which<'_>,
    ) -> Option<fast::ShapeItem> {
        let comp = scope_comp(comp)?;
        let parent = parent.map_or("", PrimPath::as_str);
        let (item, _) = find_content(comp.layers.get(layer)?, parent, which)?;
        Some(fast::ShapeItem {
            path: item.path.clone(),
            kind: item
                .prim_type
                .as_ref()
                .map_or("", |t| t.as_str())
                .to_owned(),
            operator: item.static_str("operator").unwrap_or("").to_owned(),
            name: Arc::from(content_name(item)),
        })
    }

    fn xform(&self, c: usize, layer: usize, t: f64, kind: u8, p: &[f64]) -> Option<fast::Nums> {
        let comp = scope_comp(c)?;
        if layer >= comp.layers.len() {
            return None;
        }
        layer_xform(self.cx.js, &comp, c, layer, t, i32::from(kind), p).map(fast::Nums::from_vec)
    }

    fn source_rect(&self, c: usize, layer: usize, t: f64, extents: bool) -> Option<[f64; 4]> {
        let comp = scope_comp(c)?;
        (layer < comp.layers.len()).then(|| source_rect(self.cx.js, &comp, c, layer, t, extents))
    }

    fn markers(&self, c: usize, layer: Option<usize>) -> Option<fast::Markers> {
        let comp = scope_comp(c)?;
        let layer = match layer {
            Some(li) => Some(comp.layers.get(li)?),
            None => None,
        };
        let owner = layer.map_or(&comp.path, |l| &l.path);
        if let Ok(folder) = owner.child("markers") {
            note_read(|| ExprRead::prim(folder, ReadKind::Subtree, None));
        }
        Some(fast::Markers {
            list: layer.map_or(&comp.markers, |l| &l.markers).clone(),
            timing: layer.map(|l| l.timing),
        })
    }

    fn own_animated(&self) -> bool {
        self.e.base.curve().is_some()
    }

    fn pre_text(&self, t: f64) -> Option<String> {
        let ct = Time::from_seconds(self.grid(t));
        self.note(Some(ct));
        let cx = Cx {
            ct,
            lt: self.layer.timing.layer_time(ct),
            ..*self.cx
        };
        match self.e.base.sample(&cx) {
            Value::TextDocument(doc) => Some(doc.text),
            _ => None,
        }
    }

    fn text(&self, p: &fast::PropRef, t: f64) -> Option<(String, bool)> {
        let comp = scope_comp(p.comp)?;
        comp.layers.get(p.layer)?;
        let (prim, attr) = (p.prim_str(), p.attr.as_str());
        match read_prop_settled(self.cx.js, &comp, p.comp, p.layer, prim, attr, t, false)? {
            (Value::TextDocument(doc), settled) => Some((doc.text, settled)),
            _ => None,
        }
    }

    fn selector(&self) -> Option<(f64, f64, [f64; 3])> {
        self.selector
    }

    fn animator(
        &self,
        comp: usize,
        layer: usize,
        which: fast::Which<'_>,
    ) -> Option<fast::TextItem> {
        let comp = scope_comp(comp)?;
        let (a, index) = find_animator(comp.layers.get(layer)?, which)?;
        note_read(|| ExprRead::prim(a.path.clone(), ReadKind::Prim, None));
        Some(fast::TextItem {
            path: a.path.clone(),
            name: Arc::from(content_name(a)),
            index,
            attrs: a.attrs.iter().map(|(n, _)| n.to_string()).collect(),
            kind: String::new(),
        })
    }

    fn selector_of(
        &self,
        comp: usize,
        layer: usize,
        animator: &PrimPath,
        which: fast::Which<'_>,
    ) -> Option<fast::TextItem> {
        let comp = scope_comp(comp)?;
        let a = comp
            .layers
            .get(layer)?
            .text_animators
            .iter()
            .find(|a| a.path == *animator)?;
        let (sel, index) = find_named(&a.children, which)?;
        note_read(|| ExprRead::prim(sel.path.clone(), ReadKind::Prim, None));
        Some(fast::TextItem {
            path: sel.path.clone(),
            name: Arc::from(content_name(sel)),
            index,
            attrs: Vec::new(),
            kind: sel
                .static_str("selector_type")
                .unwrap_or("range")
                .to_owned(),
        })
    }

    fn rng_seed(&self) -> u32 {
        self.rng
    }

    fn prop(&self, p: &fast::PropRef, t: f64) -> Option<(fast::Nums, bool)> {
        let comp = scope_comp(p.comp)?;
        let layer = comp.layers.get(p.layer)?;
        let (prim, attr) = (p.prim_str(), p.attr.as_str());
        let (v, settled) =
            read_prop_settled(self.cx.js, &comp, p.comp, p.layer, prim, attr, t, false)?;
        match v {
            Value::Bezier(_) | Value::TextDocument(_) | Value::String(_) => None,
            v => {
                let mut out = nums(&v);
                if flat(layer, own(prim, layer), attr) {
                    out.truncate(2);
                }
                Some((out, settled))
            }
        }
    }
}

/// `e` through the fast path, or `None` when JS has to evaluate it.
fn eval_fast(f: &fast::Fast, cx: &Cx<'_, '_>, e: &ExprProp, pre: &Value) -> Option<(Value, bool)> {
    let comp = scope_comp(cx.comp)?;
    let layer = comp.layers.get(cx.layer)?;
    let env = FastEnv {
        cx,
        e,
        layer,
        tick: comp.frame_rate.frame_duration().as_seconds() / 1024.0,
        flat: !layer.switches.three_d
            && e.prim == layer.path
            && matches!(&*e.attr, tr::POSITION | tr::ANCHOR_POINT | tr::SCALE),
        seed: e.seed,
        selector: None,
        rng: e.seed,
    };
    let (out, steady) = f.eval(&env)?;
    // A result on text, a string elsewhere: as `to_value` takes them.
    let comps = match (out, pre) {
        (fast::Out::Str(s), Value::TextDocument(doc)) => {
            let mut doc = doc.clone();
            doc.set_text(&s);
            return Some((Value::TextDocument(doc), steady));
        }
        (fast::Out::Str(s), Value::String(_)) => {
            return Some((Value::String(s.to_string()), steady));
        }
        (fast::Out::Str(s), Value::Float(_)) => {
            smallvec::smallvec![s.trim().parse::<f64>().ok()?]
        }
        (fast::Out::Str(_), _) => return None,
        (out, Value::TextDocument(doc)) => {
            let text = match out {
                fast::Out::Bool(b) => b.to_string(),
                fast::Out::Nums(n) => n
                    .iter()
                    .map(|x| fast::number_to_string(*x))
                    .collect::<Vec<_>>()
                    .join(","),
                fast::Out::Str(s) => s.to_string(),
            };
            let mut doc = doc.clone();
            doc.set_text(&text);
            return Some((Value::TextDocument(doc), steady));
        }
        (fast::Out::Bool(b), _) => smallvec::smallvec![f64::from(u8::from(b))],
        (fast::Out::Nums(n), _) => n,
    };
    // Errors (non-finite results) are reported by the JS path.
    if comps.iter().any(|v| !v.is_finite()) {
        return None;
    }
    fits(pre, comps.len()).ok()?;
    Some((typed(pre, &comps, e.range, third(&e.attr))?, steady))
}

fn is_deferred() -> bool {
    SCOPE.with(|s| s.borrow().as_ref().is_some_and(|s| s.deferred))
}

/// Memoise every expression of a comp before the real pass, so long dependency
/// chains never recurse deeper than [`MAX_DEPTH`]: each pass completes the
/// evaluations whose remaining chain fits, and the next pass builds on them.
/// `eval_one(i)` evaluates property `i`; when a pass makes no progress (a cycle longer
/// than the depth limit), `cut(i)` memoises property `i`'s pre-expression value,
/// which is how cycles are cut anyway.
pub(crate) fn warm_up(count: usize, mut eval_one: impl FnMut(usize), mut cut: impl FnMut(usize)) {
    let mut pending: Vec<usize> = (0..count).collect();
    for pass in 0..(4 * count + 8) {
        let mut still = Vec::new();
        // Alternate directions: a chain running either way through the layer order
        // completes within two passes.
        let order: Vec<usize> = if pass % 2 == 0 {
            pending.clone()
        } else {
            pending.iter().rev().copied().collect()
        };
        for &i in &order {
            set_deferred(false);
            eval_one(i);
            if is_deferred() {
                still.push(i);
            }
        }
        if still.is_empty() {
            break;
        }
        if still.len() == pending.len() && pass % 2 == 1 {
            cut(still.remove(0));
        }
        still.sort_unstable();
        pending = still;
    }
    set_deferred(false);
}

fn set_deferred(v: bool) {
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.deferred = v;
        }
    });
}

/// Memoise `e`'s pre-expression value at `cx` (cuts a dependency cycle there).
pub(crate) fn memoize_pre(cx: &Cx<'_, '_>, e: &ExprProp) {
    let key = memo_key(cx, e);
    let pre = e.base.sample(cx);
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.memo.insert(key, pre);
        }
    });
}

/// AE ExtendScript's syntax error for a source: line, message.
type Es3Error = Option<(usize, String)>;

thread_local! {
    /// ExtendScript's syntax error for an expression source, by its address
    /// (compiled comps keep their sources), holding the source.
    static ES3: RefCell<rustc_hash::FxHashMap<usize, (Arc<str>, Es3Error)>> = RefCell::default();
}

/// The error AE's ExtendScript engine gives `source` for syntax after ES3.
fn es3_error(source: &Arc<str>) -> Es3Error {
    let ptr = Arc::as_ptr(source).cast::<u8>() as usize;
    ES3.with(|c| {
        c.borrow_mut()
            .entry(ptr)
            .or_insert_with(|| {
                let found = rewrite::rewrite(source).ok().and_then(|r| r.es3_error);
                (source.clone(), found)
            })
            .1
            .clone()
    })
}

fn record_error(cx: &Cx<'_, '_>, e: &ExprProp, message: String) {
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            let exists = s
                .errors
                .iter()
                .any(|(c, err)| *c == cx.comp && err.prim == e.prim && *err.attr == *e.attr);
            if !exists {
                let (message, line) = split_line(message);
                s.errors.push((
                    cx.comp,
                    AttrError {
                        prim: e.prim.clone(),
                        attr: e.attr.to_string(),
                        message,
                        line,
                    },
                ));
            }
        }
    });
}

/// Compiled wrapper function for `source` (cached per thread).
/// The expression's function and whether it reads `value`.
fn compile<'js>(ctx: &Ctx<'js>, source: &Arc<str>) -> Result<(Function<'js>, bool), String> {
    let ptr = Arc::as_ptr(source).cast::<u8>() as usize;
    let cached = ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        let e = e.as_mut()?;
        if let Some((_, r)) = e.by_ptr.get(&ptr) {
            return Some(r.clone());
        }
        let r = e.compiled.get(source).cloned()?;
        e.by_ptr.insert(ptr, (source.clone(), r.clone()));
        Some(r)
    });
    let fns: Array<'js> = ctx.globals().get("__fns").map_err(|e| e.to_string())?;
    let (id, reads_value) = match cached {
        Some(r) => r?,
        None => {
            let r = compile_new(ctx, source).and_then(|(f, reads_value)| {
                let id = fns.len() as u32;
                fns.set(id as usize, f).map_err(|e| e.to_string())?;
                Ok((id, reads_value))
            });
            ENGINE.with(|e| {
                if let Some(e) = e.borrow_mut().as_mut() {
                    e.compiled.insert(source.clone(), r.clone());
                }
            });
            r?
        }
    };
    Ok((
        fns.get(id as usize).map_err(|e| e.to_string())?,
        reads_value,
    ))
}

/// Whether `name` is one of AE's names an expression reads ([`LOCALS`]).
pub(crate) fn is_ae_name(name: &str) -> bool {
    LOCALS.iter().any(|(n, _)| *n == name)
}

/// AE names that become function-local variables when an expression uses them.
const LOCALS: &[(&str, &str)] = &[
    // Passed in by Rust (`__v`), which has it already.
    ("value", "__unwrap(__v)"),
    ("index", "thisLayer.index"),
    ("name", "thisLayer.name"),
    ("inPoint", "thisLayer.inPoint"),
    ("outPoint", "thisLayer.outPoint"),
    ("startTime", "thisLayer.startTime"),
    ("hasParent", "thisLayer.hasParent"),
    // AE reads `parent` only when the expression gets to it
    // (`hasParent ? parent.fromWorld(p) : p` works without one).
    ("parent", "thisLayer.hasParent ? thisLayer.parent : null"),
    ("enabled", "thisLayer.enabled"),
    ("active", "thisLayer.active"),
    ("hasVideo", "thisLayer.hasVideo"),
    ("hasAudio", "thisLayer.hasAudio"),
    ("width", "thisLayer.width"),
    ("height", "thisLayer.height"),
    ("source", "thisLayer.source"),
    ("transform", "thisLayer.transform"),
    ("marker", "thisLayer.marker"),
    ("text", "thisLayer.text"),
    ("style", "thisProperty.style"),
    ("getStyleAt", "thisProperty.getStyleAt.bind(thisProperty)"),
    ("createStyle", "thisProperty.createStyle.bind(thisProperty)"),
    (
        "sourceRectAtTime",
        "thisLayer.sourceRectAtTime.bind(thisLayer)",
    ),
    (
        "content",
        "thisLayer.content && thisLayer.content.bind(thisLayer)",
    ),
    ("points", "thisProperty.points.bind(thisProperty)"),
    ("inTangents", "thisProperty.inTangents.bind(thisProperty)"),
    ("outTangents", "thisProperty.outTangents.bind(thisProperty)"),
    ("isClosed", "thisProperty.isClosed.bind(thisProperty)"),
    ("pointOnPath", "thisProperty.pointOnPath.bind(thisProperty)"),
    (
        "tangentOnPath",
        "thisProperty.tangentOnPath.bind(thisProperty)",
    ),
    (
        "normalOnPath",
        "thisProperty.normalOnPath.bind(thisProperty)",
    ),
    ("createPath", "thisProperty.createPath.bind(thisProperty)"),
    ("rotationX", "thisLayer.rotationX"),
    ("rotationY", "thisLayer.rotationY"),
    ("rotationZ", "thisLayer.rotationZ"),
    ("lightTransmission", "thisLayer.lightTransmission"),
    ("castsShadows", "thisLayer.castsShadows"),
    ("acceptsShadows", "thisLayer.acceptsShadows"),
    ("acceptsLights", "thisLayer.acceptsLights"),
    ("ambient", "thisLayer.ambient"),
    ("diffuse", "thisLayer.diffuse"),
    ("specular", "thisLayer.specular"),
    ("specularIntensity", "thisLayer.specularIntensity"),
    ("shininess", "thisLayer.shininess"),
    ("specularShininess", "thisLayer.specularShininess"),
    ("metal", "thisLayer.metal"),
    ("cameraOption", "thisLayer.cameraOption"),
    ("lightOption", "thisLayer.lightOption"),
    ("materialOption", "thisLayer.materialOption"),
    ("zoom", "thisLayer.zoom"),
    ("depthOfField", "thisLayer.depthOfField"),
    ("focusDistance", "thisLayer.focusDistance"),
    ("aperture", "thisLayer.aperture"),
    ("blurLevel", "thisLayer.blurLevel"),
    ("intensity", "thisLayer.intensity"),
    ("coneAngle", "thisLayer.coneAngle"),
    ("coneFeather", "thisLayer.coneFeather"),
    ("shadowDarkness", "thisLayer.shadowDarkness"),
    ("shadowDiffusion", "thisLayer.shadowDiffusion"),
    ("colorDepth", "__h.projectInfo().bitsPerChannel"),
    ("thisProject", "__project()"),
    ("audioActive", "thisLayer.audioActive"),
    (
        "fromCompToSurface",
        "thisLayer.fromCompToSurface.bind(thisLayer)",
    ),
    ("anchorPoint", "thisLayer.anchorPoint"),
    ("position", "thisLayer.position"),
    ("scale", "thisLayer.scale"),
    ("rotation", "thisLayer.rotation"),
    ("xRotation", "thisLayer.xRotation"),
    ("yRotation", "thisLayer.yRotation"),
    ("zRotation", "thisLayer.zRotation"),
    ("orientation", "thisLayer.orientation"),
    ("opacity", "thisLayer.opacity"),
    ("pointOfInterest", "thisLayer.pointOfInterest"),
    ("timeRemap", "thisLayer.timeRemap"),
    ("audioLevels", "thisLayer.audioLevels"),
    ("sampleImage", "thisLayer.sampleImage.bind(thisLayer)"),
    ("effect", "thisLayer.effect.bind(thisLayer)"),
    ("mask", "thisLayer.mask.bind(thisLayer)"),
    ("motionTracker", "thisLayer.motionTracker.bind(thisLayer)"),
    ("toComp", "thisLayer.toComp.bind(thisLayer)"),
    ("fromComp", "thisLayer.fromComp.bind(thisLayer)"),
    ("toWorld", "thisLayer.toWorld.bind(thisLayer)"),
    ("fromWorld", "thisLayer.fromWorld.bind(thisLayer)"),
    ("toCompVec", "thisLayer.toCompVec.bind(thisLayer)"),
    ("fromCompVec", "thisLayer.fromCompVec.bind(thisLayer)"),
    ("toWorldVec", "thisLayer.toWorldVec.bind(thisLayer)"),
    ("fromWorldVec", "thisLayer.fromWorldVec.bind(thisLayer)"),
    ("sourceTime", "thisLayer.sourceTime.bind(thisLayer)"),
    ("velocity", "thisProperty.velocity"),
    ("speed", "thisProperty.speed"),
    ("numKeys", "thisProperty.numKeys"),
    ("propertyIndex", "thisProperty.propertyIndex"),
    (
        "propertyGroup",
        "thisProperty.propertyGroup.bind(thisProperty)",
    ),
    ("valueAtTime", "thisProperty.valueAtTime.bind(thisProperty)"),
    (
        "velocityAtTime",
        "thisProperty.velocityAtTime.bind(thisProperty)",
    ),
    ("speedAtTime", "thisProperty.speedAtTime.bind(thisProperty)"),
    ("key", "thisProperty.key.bind(thisProperty)"),
    ("nearestKey", "thisProperty.nearestKey.bind(thisProperty)"),
    ("wiggle", "thisProperty.wiggle.bind(thisProperty)"),
    (
        "temporalWiggle",
        "thisProperty.temporalWiggle.bind(thisProperty)",
    ),
    ("smooth", "thisProperty.smooth.bind(thisProperty)"),
    ("loopIn", "thisProperty.loopIn.bind(thisProperty)"),
    ("loopOut", "thisProperty.loopOut.bind(thisProperty)"),
    (
        "loopInDuration",
        "thisProperty.loopInDuration.bind(thisProperty)",
    ),
    (
        "loopOutDuration",
        "thisProperty.loopOutDuration.bind(thisProperty)",
    ),
];

/// The JavaScript source of the wrapper function for an expression.
/// The expression as a function of `(__c, __l, __p, __a, time, __v)`, and
/// whether it reads `value` (`__v`: the pre-expression value).
pub(crate) fn wrapper_source(source: &str) -> Result<(String, bool), String> {
    let r = rewrite::rewrite(source).map_err(|e| e.to_string())?;
    let mut prologue = String::new();
    for (name, init) in LOCALS {
        if r.idents.contains(*name) && !r.declared.contains(*name) {
            prologue.push_str(&format!("var {name}={init};"));
        }
    }
    if r.idents.contains("posterizeTime") && !r.declared.contains("posterizeTime") {
        prologue.push_str(
            "function posterizeTime(f){if(f>=0){time=f===0?0:Math.floor(time*f+1e-9)/f;__now=time;__reseed();",
        );
        if r.idents.contains("value") && !r.declared.contains("value") {
            prologue.push_str("value=thisProperty.__pre(time);");
        }
        prologue.push_str("}return time;}");
    }
    for name in &r.undeclared_assignments {
        prologue.push_str(&format!("var {name};"));
    }
    // The AE objects are made only when the expression (or an AE name above)
    // uses them: most evaluations need one or none.
    let dynamic = ["eval", "Function", "arguments"]
        .iter()
        .any(|n| r.idents.contains(*n));
    let needs = |n: &str| dynamic || r.idents.contains(n) || prologue.contains(n);
    let mut head = String::from("(function(__c,__l,__p,__a,time,__v){");
    if needs("thisComp") {
        head.push_str("var thisComp=new Comp(__c);");
    }
    if needs("thisLayer") {
        head.push_str("var thisLayer=Layer(__c,__l);");
    }
    if needs("thisProperty") {
        head.push_str("var thisProperty=__prop(__c,__l,__p,__a);");
    }
    let reads_value = r.idents.contains("value") && !r.declared.contains("value");
    Ok((format!("{head}{prologue}{}}})", r.body), reads_value))
}

fn compile_new<'js>(ctx: &Ctx<'js>, source: &str) -> Result<(Function<'js>, bool), String> {
    let (wrapped, reads_value) = wrapper_source(source)?;
    let mut opts = EvalOptions::default();
    opts.global = true;
    opts.strict = false;
    opts.filename = Some(EXPR_FILE.into());
    ctx.eval_with_options::<Function<'js>, _>(wrapped, opts)
        .catch(ctx)
        .map(|f| (f, reads_value))
        .map_err(|e| describe(e))
}

/// Runs the expression's function, giving it `value` (the pre-expression
/// value, as `thisProperty.__pre(time)` reads it) when it reads it.
fn call<'js>(
    ctx: &Ctx<'js>,
    func: &Function<'js>,
    cx: &Cx<'_, '_>,
    e: &ExprProp,
    seed: u32,
    reads_value: bool,
) -> Result<rquickjs::Value<'js>, String> {
    let call: Function<'js> = ctx.globals().get("__call").map_err(|e| e.to_string())?;
    let generation = SCOPE.with(|s| s.borrow().as_ref().map_or(0, |s| s.generation));
    if SENT.with(|g| g.replace(generation)) != generation {
        let scope: Function<'js> = ctx.globals().get("__newScope").map_err(|e| e.to_string())?;
        scope.call::<_, ()>(()).map_err(|e| e.to_string())?;
    }
    let comp = scope_comp(cx.comp).filter(|_| reads_value);
    let value = comp.as_ref().and_then(|comp| {
        let t = cx.ct.as_seconds();
        let v = read_prop(
            Some(ctx),
            comp,
            cx.comp,
            cx.layer,
            e.prim.as_str(),
            &e.attr,
            t,
            true,
        )?;
        Some(property_value(
            ctx,
            &comp.layers[cx.layer],
            e.prim.as_str(),
            &e.attr,
            &v,
        ))
    });
    let value = match value {
        Some(v) => v.map_err(|e| e.to_string())?,
        None => rquickjs::Value::new_undefined(ctx.clone()),
    };
    let mut args = Args::new(ctx.clone(), 8);
    let pushed = (|| {
        args.push_arg(func.clone())?;
        args.push_arg(cx.comp as i32)?;
        args.push_arg(cx.layer as i32)?;
        args.push_arg(e.prim.as_str())?;
        args.push_arg(&*e.attr)?;
        args.push_arg(cx.ct.as_seconds())?;
        args.push_arg(seed)?;
        args.push_arg(value)
    })();
    pushed.map_err(|e| e.to_string())?;
    call.call_arg(args).catch(ctx).map_err(|e| describe(e))
}

/// "ReferenceError at line 2: x is not defined" → ("ReferenceError: x is not
/// defined", Some(2)): AE puts the line in the banner's first sentence.
fn split_line(message: String) -> (String, Option<u32>) {
    let Some((name, rest)) = message.split_once(" at line ") else {
        return (message, None);
    };
    let Some((line, text)) = rest.split_once(": ") else {
        return (message, None);
    };
    match line.parse() {
        Ok(n) if name.is_empty() => (text.to_owned(), Some(n)),
        Ok(n) if !name.contains(' ') => (format!("{name}: {text}"), Some(n)),
        _ => (message, None),
    }
}

fn describe(e: CaughtError<'_>) -> String {
    match e {
        CaughtError::Exception(ex) => {
            let msg = ex.message().unwrap_or_default();
            let line = ex.stack().and_then(|s| {
                let i = s.find(&format!("{EXPR_FILE}:"))?;
                let digits: String = s[i + EXPR_FILE.len() + 1..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse::<usize>().ok()
            });
            // An error of AE's array operators shows without its name.
            let name = if ex.get::<_, bool>("__bare").unwrap_or(false) {
                String::new()
            } else {
                ex.get::<_, String>("name")
                    .unwrap_or_else(|_| "Error".to_owned())
            };
            match line {
                Some(l) => format!("{name} at line {l}: {msg}"),
                None if name.is_empty() => msg,
                None => format!("{name}: {msg}"),
            }
        }
        // AE 26 shows `throw "plain"` as "plain".
        CaughtError::Value(v) => v
            .as_string()
            .and_then(|s| s.to_string().ok())
            .unwrap_or_else(|| format!("{v:?}")),
        CaughtError::Error(e) => e.to_string(),
    }
}

/// Convert a JavaScript result to the property's value type (`template` is the
/// pre-expression value) within its `range`; `third` as [`third`] says.
fn to_value(
    js: rquickjs::Value<'_>,
    template: &Value,
    range: Option<(f64, f64)>,
    third: f64,
) -> Result<Value, String> {
    if let Some(s) = js.as_string() {
        let s = s.to_string().map_err(|e| e.to_string())?;
        return match template {
            Value::TextDocument(doc) => {
                let mut doc = doc.clone();
                doc.set_text(&s);
                Ok(Value::TextDocument(doc))
            }
            Value::String(_) => Ok(Value::String(s)),
            // A number written as text ("10.00", what toFixed gives) on a
            // one-dimensional property, as AE reads it.
            Value::Float(_) | Value::Int(_) | Value::Bool(_) | Value::Time(_)
                if let Some(v) = number(&s) =>
            {
                Ok(typed(template, &[v], range, third).unwrap_or_else(|| template.clone()))
            }
            _ => Err(format!(
                "Expression result must be a number, not the string {s:?}"
            )),
        };
    }
    if let Value::Bezier(old) = template
        && let Some(o) = js.as_object()
    {
        return path_from_js(o, old).map(|p| Value::Bezier(p.into()));
    }
    if let Value::TextDocument(doc) = template {
        let mut doc = doc.clone();
        // A text style (`text.sourceText.style.setFontSize(60)` …, AE 17.0+).
        if let Some(o) = js.as_object()
            && o.get::<_, bool>("__style").unwrap_or(false)
        {
            let changes: Array<'_> = o.get("changes").map_err(|e| e.to_string())?;
            for change in changes.iter::<Object<'_>>() {
                let change = change.map_err(|e| e.to_string())?;
                if let Ok(Some(text)) = change.get::<_, Option<String>>("text") {
                    doc.set_text(&text);
                    continue;
                }
                // Paragraph alignment (setJustification, another layer's style).
                if let Ok(value) = change.get::<_, String>("justification") {
                    let j = match value.as_str() {
                        "alignLeft" => "left",
                        "alignCenter" => "center",
                        "alignRight" => "right",
                        "justifyLastLeft" => "justify_last_left",
                        "justifyLastCenter" => "justify_last_center",
                        "justifyLastRight" => "justify_last_right",
                        "justifyFull" => "justify_all",
                        _ => return Err(format!("unknown justification: {value}")),
                    };
                    doc.edit_paragraphs(0..usize::MAX, |p| p.justification = j.to_owned());
                    continue;
                }
                if let Ok(value) = change.get::<_, String>("lineOrientation") {
                    doc.line_orientation = match value.as_str() {
                        "vertical" => bae_model::LineOrientation::Vertical,
                        "horizontal" => bae_model::LineOrientation::Horizontal,
                        _ => return Err(format!("unknown lineOrientation: {value}")),
                    };
                    continue;
                }
                let start = change.get::<_, f64>("start").unwrap_or(0.) as usize;
                let count = change.get::<_, Option<f64>>("count").ok().flatten();
                let from = char_index(&doc.text, start);
                let to = count.map_or(usize::MAX, |n| {
                    char_index(&doc.text, start.saturating_add(n as usize))
                });
                if count != Some(0.) {
                    doc.edit_styles(from..to, |style| apply_style(style, &change));
                }
            }
            return Ok(Value::TextDocument(doc));
        }
        // Numbers on Source Text show as text, as in AE.
        doc.set_text(&js_display(&js));
        return Ok(Value::TextDocument(doc));
    }
    let comps: Vec<f64> = if let Some(n) = js.as_number() {
        vec![n]
    } else if let Some(b) = js.as_bool() {
        vec![f64::from(u8::from(b))]
    } else if let Some(arr) = js.as_array() {
        let mut out = Vec::with_capacity(arr.len());
        for i in 0..arr.len() {
            let v: rquickjs::Value<'_> = arr.get(i).map_err(|e| e.to_string())?;
            let written = || number(&v.as_string()?.to_string().ok()?);
            match v
                .as_number()
                .or_else(|| v.as_bool().map(|b| f64::from(u8::from(b))))
                .or_else(written)
            {
                Some(n) => out.push(n),
                None => return Err(UNDEFINED.into()),
            }
        }
        out
    } else if js.is_undefined() {
        return Err("Expression result is undefined".into());
    } else {
        return Err("Expression result must be a number or an array".into());
    };
    if comps.iter().any(|v| !v.is_finite()) {
        return Err("Expression result is not a finite number".into());
    }
    fits(template, comps.len())?;
    Ok(typed(template, &comps, range, third).unwrap_or_else(|| template.clone()))
}

/// The number `text` is.
fn number(text: &str) -> Option<f64> {
    text.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

/// One property group above a property (AE's `propertyGroup(n)`).
struct Group {
    index: usize,
    name: String,
    kind: &'static str,
    path: String,
    prim_type: String,
    op: String,
}

impl Group {
    fn named(name: &str, kind: &'static str) -> Group {
        Group {
            index: 0,
            name: name.to_owned(),
            kind,
            path: String::new(),
            prim_type: String::new(),
            op: String::new(),
        }
    }
}

/// A property's AE name and its groups up to the layer (`propertyGroup(1)` first).
fn property_chain(
    layer: &crate::eval::CompiledLayer,
    prim: &str,
    attr: &str,
) -> (String, Vec<Group>) {
    let three_d = layer.switches.three_d;
    let mut groups = Vec::new();
    let name = if prim == layer.path.as_str() {
        let group = match attr.split_once(':').map_or("", |(g, _)| g) {
            "transform" => Some(("Transform", "transform")),
            "camera" => Some(("Camera Options", "cameraOption")),
            "light" => Some(("Light Options", "lightOption")),
            "material" => Some(("Material Options", "materialOption")),
            "text" => Some(("Text", "text")),
            _ => None,
        };
        if let Some((n, k)) = group {
            groups.push(Group::named(n, k));
        }
        ae_attr_name(attr, three_d)
    } else if let Some(m) = layer.masks.iter().find(|m| m.path.as_str() == prim) {
        let mut g = Group::named(&m.name, "mask");
        g.index = layer
            .masks
            .iter()
            .position(|item| item.path == m.path)
            .unwrap()
            + 1;
        g.path = prim.to_owned();
        groups.push(g);
        groups.push(Group::named("Masks", "masks"));
        match attr {
            "path" => "Mask Path".to_owned(),
            "feather" => "Mask Feather".to_owned(),
            "opacity" => "Mask Opacity".to_owned(),
            "expansion" => "Mask Expansion".to_owned(),
            other => ae_attr_name(other, three_d),
        }
    } else if let Some(e) = layer.effects.iter().find(|e| e.path.as_str() == prim) {
        let mut g = Group::named(&e.name, "effect");
        g.index = layer
            .effects
            .iter()
            .position(|item| item.path == e.path)
            .unwrap()
            + 1;
        g.path = prim.to_owned();
        groups.push(g);
        groups.push(Group::named("Effects", "effects"));
        let id = attr.strip_prefix("param:").and_then(|i| i.parse().ok());
        match control_param_names(&e.match_name) {
            Some([name, _]) if attr == "param:0001" => name.to_owned(),
            _ => id
                .and_then(|id| crate::effect_params::effect_params()?.name(&e.match_name, id))
                .unwrap_or_else(|| attr.to_owned()),
        }
    } else if let Some((e, pin)) = layer.effects.iter().find_map(|e| {
        let pin = e.children.iter().find(|p| p.path.as_str() == prim)?;
        (e.match_name == PUPPET).then_some((e, pin))
    }) {
        // A puppet pin: Deform ▸ Mesh 1 ▸ Mesh ▸ arap ▸ the effect.
        let kind = match pin.static_str("pin_type") {
            Some("overlap") => "Overlap",
            Some("starch") if legacy_puppet(e) => "Starch",
            _ => "Deform",
        };
        let mesh = pin.static_str("mesh").filter(|m| !m.is_empty());
        for name in [
            &content_name(pin),
            kind,
            mesh.unwrap_or("Mesh 1"),
            "Mesh",
            "arap",
        ] {
            groups.push(Group::named(name, ""));
        }
        let mut g = Group::named(&e.name, "effect");
        let at = layer.effects.iter().position(|item| item.path == e.path);
        g.index = at.map_or(0, |i| i + 1);
        g.path = e.path.to_string();
        groups.push(g);
        groups.push(Group::named("Effects", "effects"));
        match attr {
            "pin_type" => "Pin Type".to_owned(),
            "in_front" => "In Front".to_owned(),
            other => ae_attr_name(other, three_d),
        }
    } else {
        // Shape contents and text animators: every prim up to the layer; a
        // group's own transform sits in its "Transform: <group>" group.
        let all = layer.contents.iter().chain(&layer.text_animators);
        let find = |p: &str| all.clone().find_map(|c| c.find_prim(p));
        let mut path = PrimPath::new(prim).ok();
        if attr.starts_with("transform:") {
            let gname = find(prim)
                .map(|g| g.static_str("name").unwrap_or(g.path.name()).to_owned())
                .unwrap_or_default();
            groups.push(Group::named(
                &format!("Transform: {gname}"),
                "shapeTransform",
            ));
        }
        // AE: Text ▸ Animators ▸ <animator> ▸ Properties / Selectors ▸ <selector>.
        if attr.starts_with("animator:") {
            groups.push(Group::named("Properties", "animatorProperties"));
        }
        while let Some(p) = path.filter(|p| p != &layer.path) {
            if p.name() == "contents" {
                let mut g = Group::named("Contents", "contents");
                g.path = p.to_string();
                groups.push(g);
            } else if p.name() == "animators" {
                groups.push(Group::named("Animators", "animators"));
                groups.push(Group::named("Text", "text"));
            } else if let Some(item) = find(p.as_str()) {
                let parent = p.parent().and_then(|path| find(path.as_str()));
                let ty = item.prim_type.as_ref().map_or("", |t| t.as_str());
                let siblings = match parent {
                    Some(group) => group.children.as_slice(),
                    None if ty == "TextAnimator" => layer.text_animators.as_slice(),
                    None => layer.contents.as_slice(),
                };
                let index = siblings
                    .iter()
                    .position(|child| child.path == p)
                    .map_or(0, |i| i + 1);
                groups.push(Group {
                    index,
                    name: item
                        .static_str("name")
                        .unwrap_or(item.path.name())
                        .to_owned(),
                    kind: match ty {
                        "TextAnimator" => "textAnimator",
                        "TextSelector" => "textSelector",
                        _ => "shape",
                    },
                    path: p.to_string(),
                    prim_type: ty.to_owned(),
                    op: item.static_str("operator").unwrap_or("").to_owned(),
                });
                if ty == "TextSelector" {
                    groups.push(Group::named("Selectors", "selectors"));
                }
            }
            path = p.parent();
        }
        ae_attr_name(attr, three_d)
    };
    groups.push(Group::named(&layer.name, "layer"));
    (name, groups)
}

/// Named layer groups include AE's hidden transform followers in their numbering.
fn property_index(layer: &crate::eval::CompiledLayer, prim: &str, attr: &str) -> Option<usize> {
    if let Some(param) = attr.strip_prefix("param:") {
        // An effect parameter's position as AE numbers it (`effect(…)(n)`
        // reads it back); its id for an effect the app does not know.
        let id: u32 = param.parse().ok()?;
        let Some((p, effect)) = crate::effect_params::effect_params()
            .zip(layer.effects.iter().find(|e| e.path.as_str() == prim))
        else {
            return Some(id as usize);
        };
        return match p.position(&effect.match_name, id) {
            Some(index) => Some(index),
            None if p.count(&effect.match_name).is_some() => None,
            None => Some(id as usize),
        };
    }
    let (group, field) = attr.split_once(':').unwrap_or(("", attr));
    let fields: &[&str] = match (prim == layer.path.as_str(), group) {
        (true, "transform") => &[
            "anchor_point",
            "position",
            "position_x",
            "position_y",
            "position_z",
            "scale",
            "orientation",
            "rotation_x",
            "rotation_y",
            "rotation",
            "opacity",
        ],
        (true, "camera") => &[
            "zoom",
            "depth_of_field",
            "focus_distance",
            "aperture",
            "blur_level",
        ],
        (true, "light") => &[
            "",
            "",
            "",
            "",
            "intensity",
            "color",
            "cone_angle",
            "cone_feather",
            "",
            "radius",
            "falloff_distance",
            "casts_shadows",
            "shadow_darkness",
            "shadow_diffusion",
        ],
        (true, "material") => &[
            "casts_shadows",
            "light_transmission",
            "accepts_shadows",
            "accepts_lights",
            "",
            "",
            "ambient",
            "diffuse",
            "specular_intensity",
            "specular_shininess",
            "metal",
        ],
        (true, "text") => &["source"],
        (false, "transform") => &[
            "anchor_point",
            "position",
            "scale",
            "skew",
            "skew_axis",
            "rotation",
            "opacity",
        ],
        _ if layer.masks.iter().any(|m| m.path.as_str() == prim) => {
            &["path", "feather", "opacity", "expansion"]
        }
        _ => {
            let item = layer
                .contents
                .iter()
                .chain(&layer.text_animators)
                .find_map(|c| c.find_prim(prim))?;
            return item
                .attrs
                .iter()
                .filter(|(name, _)| **name != *"name")
                .position(|(name, _)| **name == *attr)
                .map(|i| i + 1);
        }
    };
    if field == "point_of_interest" {
        return Some(1);
    }
    fields.iter().position(|&name| name == field).map(|i| i + 1)
}

/// AE's English name of a property (`thisProperty.name`).
fn ae_attr_name(attr: &str, three_d: bool) -> String {
    let known = match attr {
        "transform:anchor_point" => "Anchor Point",
        "transform:position" => "Position",
        "transform:position_x" => "X Position",
        "transform:position_y" => "Y Position",
        "transform:position_z" => "Z Position",
        "transform:scale" => "Scale",
        "transform:rotation" if three_d => "Z Rotation",
        "transform:rotation" => "Rotation",
        "transform:rotation_x" => "X Rotation",
        "transform:rotation_y" => "Y Rotation",
        "transform:orientation" => "Orientation",
        "transform:opacity" => "Opacity",
        "transform:point_of_interest" => "Point of Interest",
        "transform:skew" => "Skew",
        "transform:skew_axis" => "Skew Axis",
        "time_remap" => "Time Remap",
        "text:source" => "Source Text",
        "width" => "Stroke Width",
        "material:specular_intensity" => "Specular Intensity",
        "material:specular_shininess" => "Specular Shininess",
        "material:light_transmission" => "Light Transmission",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    // `camera:focus_distance` → "Focus Distance", `trim:start` → "Start".
    let last = attr.rsplit(':').next().unwrap_or(attr);
    last.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A path as expressions see it (`points()`, `value` of a path property):
/// points and tangents rounded to four decimals, as AE returns them.
fn path_to_js<'js>(ctx: &Ctx<'js>, p: &bae_model::BezierPath) -> rquickjs::Result<Object<'js>> {
    let round = |v: &[[f64; 2]]| -> Vec<Vec<f64>> {
        v.iter()
            .map(|p| p.iter().map(|x| (x * 1e4).round() / 1e4).collect())
            .collect()
    };
    let o = Object::new(ctx.clone())?;
    o.set("__path", true)?;
    o.set("points", round(&p.vertices))?;
    o.set("inTangents", round(&p.in_tangents))?;
    o.set("outTangents", round(&p.out_tangents))?;
    o.set("closed", p.closed)?;
    Ok(o)
}

/// What `what` makes of the keyframes of a property (comp, layer, prim, attribute)
/// that an expression reads; `None`: it has none.
fn with_keys<'js, T>(
    ctx: &Ctx<'js>,
    (c, l, prim, attr): (i32, i32, &str, &str),
    what: impl FnOnce(&crate::eval::CompiledLayer, CompKeys<'_>) -> Result<T, rquickjs::Error>,
) -> Result<Option<T>, rquickjs::Error> {
    let comp = comp_or_throw(ctx, c)?;
    let layer = &comp.layers[layer_or_throw(ctx, &comp, l)?];
    note_read(|| ExprRead::attr(prim_path(prim, layer), attr, None));
    let prop = layer.find_prop(own(prim, layer), attr);
    let Some(curve) = prop.and_then(|p| p.curve()) else {
        return Ok(None);
    };
    let timing = &layer.timing;
    what(layer, CompKeys { curve, timing }).map(Some)
}

/// A keyframe (AE's Key) at comp time `t`.
fn key_object<'js>(
    ctx: &Ctx<'js>,
    layer: &crate::eval::CompiledLayer,
    (path, attr): (&str, &str),
    t: Time,
    v: &Value,
) -> Result<Object<'js>, rquickjs::Error> {
    let key = Object::new(ctx.clone())?;
    key.set("time", t.as_seconds())?;
    let value = property_value(ctx, layer, path, attr, v)?;
    match value.as_array().filter(|a| a.len() == 1) {
        Some(a) => key.set("value", a.get::<rquickjs::Value<'_>>(0)?)?,
        None => key.set("value", value)?,
    }
    Ok(key)
}

/// Whether `prop` holds a path.
fn holds_path(prop: &Prop) -> bool {
    match prop {
        Prop::Static(v) => matches!(v, Value::Bezier(_)),
        Prop::Curve(c) => c
            .keys()
            .next()
            .is_some_and(|(_, v)| matches!(v, Value::Bezier(_))),
        Prop::Expr(e) => holds_path(&e.base),
    }
}

/// A path returned by a path expression (`createPath(…)`, another path's
/// value); `old` keeps its mask feather points.
fn path_from_js(
    o: &Object<'_>,
    old: &bae_model::BezierPath,
) -> Result<bae_model::BezierPath, String> {
    let pairs = |k: &str| -> Result<Vec<[f64; 2]>, String> {
        let v: Option<Vec<Vec<f64>>> = o.get(k).map_err(|e| e.to_string())?;
        Ok(v.unwrap_or_default()
            .into_iter()
            .map(|p| {
                [
                    p.first().copied().unwrap_or(0.0),
                    p.get(1).copied().unwrap_or(0.0),
                ]
            })
            .collect())
    };
    let vertices = pairs("points")?;
    if vertices.is_empty() {
        return Err("Path must have at least one point".into());
    }
    let fill = |mut v: Vec<[f64; 2]>| {
        v.resize(vertices.len(), [0.0; 2]);
        v
    };
    Ok(bae_model::BezierPath {
        in_tangents: fill(pairs("inTangents")?),
        out_tangents: fill(pairs("outTangents")?),
        closed: o
            .get::<_, Option<bool>>("closed")
            .ok()
            .flatten()
            .unwrap_or(true),
        feather: old.feather.clone(),
        vertices,
    })
}

/// The changes a text style carries (its `set…` calls) applied to `doc`.
fn apply_style(doc: &mut bae_model::TextStyle, c: &Object<'_>) {
    let num = |k: &str| c.get::<_, Option<f64>>(k).ok().flatten();
    let flag = |k: &str| c.get::<_, Option<bool>>(k).ok().flatten();
    let rgb = |k: &str| {
        c.get::<_, Option<Vec<f64>>>(k)
            .ok()
            .flatten()
            .filter(|v| v.len() >= 3)
    };
    if let Ok(mode) = c.get::<_, String>("baselineDirection") {
        doc.baseline_direction = match mode.as_str() {
            // "default" is upright; what Reset Character sets is "rotated" (AE).
            "default" => bae_model::BaselineDirection::UprightRoman,
            "tate-chuu-yoko" => bae_model::BaselineDirection::TateChuYoko,
            _ => bae_model::BaselineDirection::Default,
        };
    }
    if let Ok(mode) = c.get::<_, String>("baselineOption") {
        doc.baseline_option = match mode.as_str() {
            "superscript" => bae_model::BaselineOption::Superscript,
            "subscript" => bae_model::BaselineOption::Subscript,
            _ => bae_model::BaselineOption::Normal,
        };
    }
    if let Ok(Some(font)) = c.get::<_, Option<String>>("font") {
        doc.font = font;
    }
    if let Some(v) = num("fontSize") {
        doc.font_size = v;
    }
    if let Some(v) = rgb("fillColor") {
        let alpha = num("fillAlpha").unwrap_or(doc.fill_color[3]);
        doc.fill_color = [
            v[0],
            v[1],
            v[2],
            if alpha == 0.0 && flag("applyFill") == Some(true) {
                1.0
            } else {
                alpha
            },
        ];
    }
    if let Some(v) = rgb("strokeColor") {
        let a = num("strokeAlpha").unwrap_or(1.0);
        doc.stroke_color = Some([v[0], v[1], v[2], a]);
    }
    if let Some(v) = num("strokeWidth") {
        doc.stroke_width = v;
    }
    if let Some(v) = num("tracking") {
        doc.tracking = v;
    }
    if let Some(v) = num("leading") {
        doc.leading = Some(v);
    }
    if flag("autoLeading") == Some(true) {
        doc.leading = None;
    }
    if let Some(v) = num("baselineShift") {
        doc.baseline_shift = v;
    }
    for (k, field) in [
        ("fauxBold", &mut doc.faux_bold),
        ("fauxItalic", &mut doc.faux_italic),
        ("allCaps", &mut doc.all_caps),
        ("smallCaps", &mut doc.small_caps),
    ] {
        if let Some(v) = flag(k) {
            *field = v;
        }
    }
    if flag("applyStroke") == Some(false) {
        doc.stroke_color = None;
    }
    if flag("applyFill") == Some(false) {
        doc.fill_color[3] = 0.0;
    }
}

/// JavaScript string offsets count UTF-16 code units.
fn char_index(text: &str, utf16: usize) -> usize {
    let mut offset = 0;
    text.chars()
        .take_while(|c| {
            offset += c.len_utf16();
            offset <= utf16
        })
        .count()
}

/// A text document's style as the expression `TextStyle` reads it.
fn text_style<'js>(
    ctx: &Ctx<'js>,
    doc: &bae_model::TextStyle,
    orientation: bae_model::LineOrientation,
    justification: &str,
) -> rquickjs::Result<Object<'js>> {
    let o = Object::new(ctx.clone())?;
    o.set(
        "justification",
        match justification {
            "left" => "alignLeft",
            "center" => "alignCenter",
            "right" => "alignRight",
            "justify_last_left" => "justifyLastLeft",
            "justify_last_center" => "justifyLastCenter",
            "justify_last_right" => "justifyLastRight",
            _ => "justifyFull",
        },
    )?;
    o.set("fillAlpha", doc.fill_color[3])?;
    o.set("strokeAlpha", doc.stroke_color.map_or(1.0, |c| c[3]))?;
    o.set(
        "lineOrientation",
        match orientation {
            bae_model::LineOrientation::Horizontal => "horizontal",
            bae_model::LineOrientation::Vertical => "vertical",
        },
    )?;
    o.set(
        "baselineDirection",
        match doc.baseline_direction {
            bae_model::BaselineDirection::UprightRoman => "default",
            bae_model::BaselineDirection::Default => "rotated",
            bae_model::BaselineDirection::TateChuYoko => "tate-chuu-yoko",
        },
    )?;
    o.set(
        "baselineOption",
        match doc.baseline_option {
            bae_model::BaselineOption::Normal => "default",
            bae_model::BaselineOption::Superscript => "superscript",
            bae_model::BaselineOption::Subscript => "subscript",
        },
    )?;
    o.set("font", doc.font.as_str())?;
    o.set("fontSize", doc.font_size)?;
    o.set("fillColor", doc.fill_color[..3].to_vec())?;
    o.set(
        "strokeColor",
        doc.stroke_color
            .map_or_else(|| vec![0.0; 3], |c| c[..3].to_vec()),
    )?;
    o.set("strokeWidth", doc.stroke_width)?;
    o.set("tracking", doc.tracking)?;
    o.set("autoLeading", doc.leading.is_none())?;
    // AE's auto leading: 120% of the font size.
    o.set("leading", doc.leading.unwrap_or(doc.font_size * 1.2))?;
    o.set("baselineShift", doc.baseline_shift)?;
    o.set("fauxBold", doc.faux_bold)?;
    o.set("fauxItalic", doc.faux_italic)?;
    o.set("allCaps", doc.all_caps)?;
    o.set("smallCaps", doc.small_caps)?;
    o.set("applyFill", doc.fill_color[3] > 0.0)?;
    o.set("applyStroke", doc.stroke_color.is_some())?;
    Ok(o)
}

fn js_display(v: &rquickjs::Value<'_>) -> String {
    if let Some(n) = v.as_number() {
        return fast::number_to_string(n);
    }
    if let Some(b) = v.as_bool() {
        return b.to_string();
    }
    if let Some(arr) = v.as_array() {
        return (0..arr.len())
            .filter_map(|i| arr.get::<rquickjs::Value<'_>>(i).ok())
            .map(|x| js_display(&x))
            .collect::<Vec<_>>()
            .join(",");
    }
    String::new()
}

/// [`components`] inline.
fn nums(v: &Value) -> fast::Nums {
    match v {
        Value::Float(x) => smallvec::smallvec![*x],
        Value::Int(x) => smallvec::smallvec![*x as f64],
        Value::Bool(b) => smallvec::smallvec![f64::from(u8::from(*b))],
        Value::Time(t) => smallvec::smallvec![t.as_seconds()],
        Value::Vec2(x) => fast::Nums::from_slice(x),
        Value::Vec3(x) => fast::Nums::from_slice(x),
        Value::Color(x) => fast::Nums::from_slice(x),
        Value::FloatList(x) => fast::Nums::from_slice(x),
        _ => smallvec::smallvec![num(v)],
    }
}

fn components(v: &Value) -> Vec<f64> {
    match v {
        Value::Float(x) => vec![*x],
        Value::Int(x) => vec![*x as f64],
        Value::Bool(b) => vec![f64::from(u8::from(*b))],
        Value::Time(t) => vec![t.as_seconds()],
        Value::Vec2(x) => x.to_vec(),
        Value::Vec3(x) => x.to_vec(),
        Value::Color(x) => x.to_vec(),
        Value::FloatList(x) => x.clone(),
        _ => vec![num(v)],
    }
}

// A property's absolute prim path and attribute identify it independently of layer order.

fn fnv(mut h: u32, bytes: impl IntoIterator<Item = u8>) -> u32 {
    for b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Seed shared by the compiled expression and reads of the same property.
pub(crate) fn seed_prefix(prim: &str, attr: &str) -> u32 {
    fnv(0x811c_9dc5, prim.bytes().chain([0]).chain(attr.bytes()))
}

// ---------------------------------------------------------------------------
// Host functions
// ---------------------------------------------------------------------------

fn throw<T>(ctx: &Ctx<'_>, msg: &str) -> rquickjs::Result<T> {
    Err(rquickjs::Exception::throw_message(ctx, msg))
}

fn comp_or_throw(ctx: &Ctx<'_>, c: i32) -> rquickjs::Result<Arc<CompiledComp>> {
    match usize::try_from(c).ok().and_then(scope_comp) {
        Some(comp) => Ok(comp),
        None => throw(ctx, "composition is not available"),
    }
}

fn layer_or_throw(ctx: &Ctx<'_>, comp: &CompiledComp, l: i32) -> rquickjs::Result<usize> {
    match usize::try_from(l).ok().filter(|&l| l < comp.layers.len()) {
        Some(l) => Ok(l),
        None => throw(ctx, "layer index out of range"),
    }
}

/// Record that the expression on top of the stack read layer `(c, l)`.
fn note_dependency(c: usize, l: usize) {
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut()
            && let Some(top) = s.stack.last()
        {
            let from = (top.0, top.1);
            if from != (c, l) {
                s.deps.insert((from, (c, l)));
            }
        }
    });
}

/// A host input whose value cannot be reconstructed from project changes.
fn note_untracked() {
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.untracked = true;
        }
    });
}

/// Record a read of a traced scope (no-op otherwise).
pub(crate) fn note_read(read: impl FnOnce() -> ExprRead) {
    SCOPE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut()
            && let Some(reads) = &mut s.reads
        {
            reads.push(read());
        }
    });
}

/// The prim of a property reference (empty: the layer itself).
fn prim_path(prim: &str, layer: &crate::eval::CompiledLayer) -> PrimPath {
    if prim.is_empty() {
        return layer.path.clone();
    }
    PrimPath::new(prim).unwrap_or_else(|_| layer.path.clone())
}

/// Prim path of a property reference: empty means the layer itself.
fn own<'a>(prim: &'a str, layer: &'a crate::eval::CompiledLayer) -> &'a str {
    if prim.is_empty() {
        layer.path.as_str()
    } else {
        prim
    }
}

/// `sourceRectAtTime`: a layer's content bounds at comp time `t` (left, top,
/// width, height).
pub(crate) fn source_rect(
    js: Option<&Ctx<'_>>,
    comp: &CompiledComp,
    c: usize,
    li: usize,
    t: f64,
    extents: bool,
) -> [f64; 4] {
    let layer = &comp.layers[li];
    note_dependency(c, li);
    let ct = Time::from_seconds(t);
    note_read(|| ExprRead::prim(layer.path.clone(), ReadKind::Subtree, Some(ct)));
    // A sourced layer is as large as its source.
    if let crate::eval::CompiledSource::Asset(p, _)
    | crate::eval::CompiledSource::Comp { path: p, .. } = &layer.source
    {
        note_read(|| ExprRead::prim(p.clone(), ReadKind::Prim, None));
    }
    let cx = Cx {
        comp: c,
        layer: li,
        ct,
        lt: layer.timing.layer_time(ct),
        js,
    };
    use bae_model::LayerKind as K;
    let measured = match layer.kind {
        K::Text => layer.text.as_ref().and_then(|p| match p.sample(&cx) {
            Value::TextDocument(doc) => {
                let bounds = crate::bounds::source_bounds()?;
                let animators = layer.evaluated_animators(&cx, &doc.text);
                let options = layer.text_path_at(&cx);
                let mask = options
                    .as_ref()
                    .and_then(|o| layer.mask_shape(&o.mask, &cx));
                bounds.text(&crate::SourceText {
                    doc: &doc,
                    animators: &animators,
                    anchor: layer.text_anchor_at(&cx),
                    path: mask.as_ref().zip(options.as_ref()),
                })
            }
            _ => None,
        }),
        K::Shape => {
            let contents =
                crate::eval::sample_prims(&layer.contents, layer.fixed_contents.as_ref(), &cx);
            crate::bounds::source_bounds().and_then(|b| b.shapes(&contents, extents))
        }
        _ => None,
    };
    // Without content (or a measurer): AE's empty rect; a null is
    // 100 × 100; footage, solids and comps their source size.
    measured.unwrap_or_else(|| match layer.kind {
        K::Text | K::Shape | K::Camera | K::Light => [0.0; 4],
        K::Null => [0.0, 0.0, 100.0, 100.0],
        _ => {
            let (w, h) = layer.source_size(comp);
            [0.0, 0.0, f64::from(w), f64::from(h)]
        }
    })
}

/// A vector through `m` as a surface normal: `m⁻ᵀ·v` (`forward`) or `mᵀ·v`.
fn normal_xform(m: glam::DMat4, forward: bool, v: glam::DVec3) -> glam::DVec3 {
    let linear = glam::DMat3::from_mat4(m);
    if forward {
        linear.inverse().transpose() * v
    } else {
        linear.transpose() * v
    }
}

fn control_param_name(match_name: &str, name: &str) -> bool {
    control_param_names(match_name).is_some_and(|aliases| aliases.contains(&name))
}

/// An expression control's one parameter: its AE name in English and Chinese.
fn control_param_names(match_name: &str) -> Option<[&'static str; 2]> {
    Some(match match_name {
        "ADBE Slider Control" => ["Slider", "滑块"],
        "ADBE Point Control" => ["Point", "点"],
        "ADBE Point3D Control" => ["3D Point", "3D 点"],
        "ADBE Angle Control" => ["Angle", "角度"],
        "ADBE Checkbox Control" => ["Checkbox", "复选框"],
        "ADBE Color Control" => ["Color", "颜色"],
        "ADBE Layer Control" => ["Layer", "图层"],
        "ADBE Dropdown Control" => ["Menu", "菜单"],
        _ => return None,
    })
}

fn property_value<'js>(
    ctx: &Ctx<'js>,
    layer: &crate::eval::CompiledLayer,
    prim: &str,
    attr: &str,
    value: &Value,
) -> rquickjs::Result<rquickjs::Value<'js>> {
    match value {
        Value::Bezier(p) => path_to_js(ctx, p)?.into_js(ctx),
        Value::TextDocument(doc) => doc.text.as_str().into_js(ctx),
        _ => js_components(layer, prim, attr, value).into_js(ctx),
    }
}

/// A number or vector property as JS sees it: a 2D layer's Position,
/// Anchor Point and Scale have two components.
fn js_components(
    layer: &crate::eval::CompiledLayer,
    prim: &str,
    attr: &str,
    value: &Value,
) -> Vec<f64> {
    let mut out = components(value);
    if flat(layer, prim, attr) {
        out.truncate(2);
    }
    out
}

/// A 2D layer's Position, Anchor Point and Scale (its own and its text
/// animators') have two components in JS.
fn flat(layer: &crate::eval::CompiledLayer, prim: &str, attr: &str) -> bool {
    !layer.switches.three_d
        && if prim == layer.path.as_str() {
            matches!(attr, tr::POSITION | tr::ANCHOR_POINT | tr::SCALE)
        } else {
            matches!(
                attr,
                "animator:position" | "animator:anchor_point" | "animator:scale"
            )
        }
}

/// Property `attr` of `prim` (empty: the layer) of layer `li` at comp time
/// `t`, on AE's valueAtTime grid of 1/1024 frame; `pre`: before its
/// expression. Notes the read and the dependency; `None` when the property
/// does not exist.
#[allow(clippy::too_many_arguments)]
fn read_prop(
    js: Option<&Ctx<'_>>,
    comp: &CompiledComp,
    c: usize,
    li: usize,
    prim: &str,
    attr: &str,
    t: f64,
    pre: bool,
) -> Option<Value> {
    read_prop_settled(js, comp, c, li, prim, attr, t, pre).map(|(v, _)| v)
}

/// [`read_prop`], and whether the value is the same at every time (static,
/// or an expression found settled).
#[allow(clippy::too_many_arguments)]
fn read_prop_settled(
    js: Option<&Ctx<'_>>,
    comp: &CompiledComp,
    c: usize,
    li: usize,
    prim: &str,
    attr: &str,
    t: f64,
    pre: bool,
) -> Option<(Value, bool)> {
    let layer = &comp.layers[li];
    let prop = layer.find_prop(own(prim, layer), attr)?;
    note_dependency(c, li);
    let tick = comp.frame_rate.frame_duration().as_seconds() / 1024.0;
    let ct = Time::from_seconds((t / tick).round() * tick);
    note_read(|| ExprRead::attr(prim_path(prim, layer), attr, Some(ct)));
    let cx = Cx {
        comp: c,
        layer: li,
        ct,
        lt: layer.timing.layer_time(ct),
        js,
    };
    let v = match if pre {
        prop.sample_pre(&cx)
    } else {
        prop.sample(&cx)
    } {
        Value::Enum(s) => menu_number(layer, prim, attr, &s).map_or(Value::Enum(s), Value::Float),
        v => match layer.share(own(prim, layer), attr) {
            Some(share) => share.shown(v),
            None => v,
        },
    };
    let settled = match prop {
        crate::eval::Prop::Static(_) => true,
        crate::eval::Prop::Curve(_) => false,
        crate::eval::Prop::Expr(e) if pre => e.base.curve().is_none(),
        crate::eval::Prop::Expr(e) => e.settled.get(comp.epoch, |_| true).is_some(),
    };
    Some((v, settled))
}

/// A text selector's menu (Units, Based On, Mode, Shape) as AE numbers it:
/// 1-based, in the order of the schema's choices.
fn menu_number(
    layer: &crate::eval::CompiledLayer,
    prim: &str,
    attr: &str,
    token: &str,
) -> Option<f64> {
    let selector = layer
        .text_animators
        .iter()
        .find_map(|a| a.find_prim(prim))?;
    if selector.prim_type.as_ref() != Some(&bae_model::PrimType::TEXT_SELECTOR) {
        return None;
    }
    let def = bae_model::schema::attr_def(&bae_model::PrimType::TEXT_SELECTOR, attr)?;
    Some((def.options.iter().position(|o| *o == token)? + 1) as f64)
}

/// A text layer's animator by name or 1-based index, and its index.
fn find_animator<'a>(
    layer: &'a crate::eval::CompiledLayer,
    which: fast::Which<'_>,
) -> Option<(&'a crate::eval::CompiledPrim, usize)> {
    find_named(&layer.text_animators, which)
}

/// An item of `items` by its name or 1-based index, and its index.
fn find_named<'a>(
    items: &'a [Arc<crate::eval::CompiledPrim>],
    which: fast::Which<'_>,
) -> Option<(&'a crate::eval::CompiledPrim, usize)> {
    let index = match which {
        fast::Which::Index(i) => i.wrapping_sub(1),
        fast::Which::Name(name) => items.iter().position(|p| content_name(p) == name)?,
    };
    Some((items.get(index)?, index + 1))
}

/// The Puppet effect's match name.
const PUPPET: &str = "ADBE FreePin3";

/// Whether a Puppet effect's Puppet Engine is Legacy.
fn legacy_puppet(e: &crate::eval::CompiledEffect) -> bool {
    e.params.iter().find(|(id, _)| id == "0001").is_some_and(
        |(_, engine)| matches!(engine, crate::eval::Prop::Static(v) if v.as_f64() == Some(1.0)),
    )
}

/// An effect by its name (else its match name) or 1-based index (AE).
fn find_effect<'a>(
    effects: &'a [crate::eval::CompiledEffect],
    which: fast::Which<'_>,
) -> Option<&'a crate::eval::CompiledEffect> {
    match which {
        fast::Which::Index(i) => effects.get(i.wrapping_sub(1)),
        fast::Which::Name(name) => effects
            .iter()
            .find(|e| e.name == name)
            .or_else(|| effects.iter().find(|e| e.match_name == name)),
    }
}

/// How the expressions of a comp call an effect's parameters
/// (`effect("Speed")("Slider")`, `effect(1)(3)`), and the attribute each is.
/// Looked up once: the names are in the app's effect definitions, and an
/// expression control is read by hundreds of expressions every frame.
/// (A copy looks them up itself.)
#[derive(Debug, Default)]
pub(crate) struct ParamNames(std::sync::RwLock<Vec<(ParamName, fast::Attr)>>);

impl Clone for ParamNames {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Debug)]
enum ParamName {
    Name(Box<str>),
    Index(usize),
}

impl ParamName {
    fn is(&self, which: fast::Which<'_>) -> bool {
        match (self, which) {
            (ParamName::Name(a), fast::Which::Name(b)) => **a == *b,
            (ParamName::Index(a), fast::Which::Index(b)) => *a == b,
            _ => false,
        }
    }
}

impl ParamNames {
    fn attr(
        &self,
        which: fast::Which<'_>,
        find: impl FnOnce() -> Option<(String, bool)>,
    ) -> Option<fast::Attr> {
        let known = self.0.read().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, attr)) = known.iter().find(|(name, _)| name.is(which)) {
            return Some(attr.clone());
        }
        drop(known);
        let (attr, sure) = find()?;
        let attr = fast::Attr::Shared(Arc::from(attr));
        if sure {
            let name = match which {
                fast::Which::Name(name) => ParamName::Name(name.into()),
                fast::Which::Index(i) => ParamName::Index(i),
            };
            let mut known = self.0.write().unwrap_or_else(PoisonError::into_inner);
            known.push((name, attr.clone()));
        }
        Some(attr)
    }
}

#[cfg(test)]
mod param_name_tests {
    use super::*;

    /// A name is looked up once, but one of an effect the app does not know is
    /// asked for again: its plug-in may have loaded since.
    #[test]
    fn names_are_kept_once_they_are_sure() {
        let names = ParamNames::default();
        let asked = std::cell::Cell::new(0);
        let get = |which, found: Option<(&str, bool)>| {
            let attr = names.attr(which, || {
                asked.set(asked.get() + 1);
                found.map(|(attr, sure)| (attr.to_owned(), sure))
            });
            attr.map(|a| a.as_str().to_owned())
        };
        let (name, index) = (fast::Which::Name("Speed"), fast::Which::Index(1));
        assert_eq!(get(name, None), None);
        assert_eq!(
            get(name, Some(("param:0001", false))).as_deref(),
            Some("param:0001")
        );
        assert_eq!(
            get(name, Some(("param:0002", true))).as_deref(),
            Some("param:0002")
        );
        assert_eq!(get(name, None).as_deref(), Some("param:0002"));
        assert_eq!(asked.get(), 3);
        // By number it is another question.
        assert_eq!(
            get(index, Some(("param:0003", true))).as_deref(),
            Some("param:0003")
        );
        assert_eq!(get(index, None).as_deref(), Some("param:0003"));
        assert_eq!(get(fast::Which::Index(2), None), None);
        assert_eq!(asked.get(), 5);
    }
}

/// The attribute of an effect's parameter by name, match name or index, and
/// whether that stays so: not for an effect the app has no definition of (its
/// plug-in may still be loading).
fn param_attr(e: &crate::eval::CompiledEffect, which: fast::Which<'_>) -> Option<(String, bool)> {
    // The Puppet effect's fourth is its group (`arap`), not a parameter.
    if e.match_name == PUPPET && matches!(which, fast::Which::Index(4..)) {
        return None;
    }
    let defined = crate::effect_params::effect_params();
    let (id, sure) = match which {
        // AE's n-th parameter (Effect Controls order, group ends counted);
        // an effect the app has no definition of reads parameter id n.
        fast::Which::Index(i) => match defined {
            Some(p) => match p.id_at(&e.match_name, i) {
                Some(id) => (format!("{id:04}"), true),
                None if p.count(&e.match_name).is_some() => return None,
                None => (format!("{i:04}"), false),
            },
            None => (format!("{i:04}"), false),
        },
        // The model stores parameter IDs only: names come from the
        // expression controls and the effect definitions; matchName
        // ("ADBE Gaussian Blur 2-0001") and ID lookups keep working.
        fast::Which::Name(s) => {
            if control_param_name(&e.match_name, s) {
                ("0001".into(), true)
            } else if let Some(id) = defined.and_then(|p| p.id(&e.match_name, s)) {
                (format!("{id:04}"), true)
            } else {
                (s.rsplit('-').next().unwrap_or(s).to_owned(), false)
            }
        }
    };
    if e.match_name == "ADBE Layer Control" && id == "0001" {
        return Some(("param:0001".to_owned(), sure));
    }
    e.params
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(i, _)| (format!("param:{i}"), sure))
}

/// An item of the layer's Contents (`parent` empty) or of a group's
/// Contents, by name or 1-based index, and its index.
fn find_content<'a>(
    layer: &'a crate::eval::CompiledLayer,
    parent: &str,
    which: fast::Which<'_>,
) -> Option<(&'a crate::eval::CompiledPrim, usize)> {
    let items: &[Arc<crate::eval::CompiledPrim>] = if parent.is_empty() {
        &layer.contents
    } else {
        layer
            .contents
            .iter()
            .find_map(|p| p.find_prim(parent))
            .and_then(|g| g.children.iter().find(|c| c.path.name() == "contents"))
            .map_or(&[], |f| f.children.as_slice())
    };
    let index = match which {
        fast::Which::Index(i) => i.wrapping_sub(1),
        // AE: by name, else the first of that match name (what its pick
        // whip writes: `("ADBE Vector Group")`).
        fast::Which::Name(name) => items
            .iter()
            .position(|p| content_name(p) == name)
            .or_else(|| items.iter().position(|p| shape_match_name(p) == Some(name)))?,
    };
    Some((items.get(index)?, index + 1))
}

/// A tracker's points: the ones its type tracks (the others are kept for when
/// the type changes back), then the user's own.
fn track_points(t: &crate::eval::CompiledPrim) -> Vec<&crate::eval::CompiledPrim> {
    use crate::eval::Prop;
    let on = |k: &str| {
        let is = |p: &Prop| matches!(p, Prop::Static(Value::Bool(true)));
        t.attrs.iter().any(|(n, p)| **n == *k && is(p))
    };
    let own = match t.static_str("track_type") {
        Some("parallel" | "perspective") => 4,
        Some("raw") => 1,
        _ if on("rotation") || on("scale") => 2,
        _ => 1,
    };
    let mut points: Vec<_> = t
        .children
        .iter()
        .filter_map(|p| {
            let name = p.path.name();
            let (kind, n) = match name.strip_prefix("custom_point_") {
                Some(n) => (1, n.parse::<u32>().ok()?),
                None => (0, name.strip_prefix("point_")?.parse().ok()?),
            };
            (kind == 1 || n <= own).then_some(((kind, n), p))
        })
        .collect();
    points.sort_by_key(|(at, _)| *at);
    points.into_iter().map(|(_, p)| &**p).collect()
}

fn content_name(p: &crate::eval::CompiledPrim) -> String {
    p.static_str("name").unwrap_or(p.path.name()).to_owned()
}

/// AE's match name of a shape item (its kind; an operator's by operator).
fn shape_match_name(p: &crate::eval::CompiledPrim) -> Option<&'static str> {
    Some(match p.prim_type.as_ref()?.as_str() {
        "ShapeGroup" => "ADBE Vector Group",
        "Path" => "ADBE Vector Shape - Group",
        "Rect" => "ADBE Vector Shape - Rect",
        "Ellipse" => "ADBE Vector Shape - Ellipse",
        "Star" => "ADBE Vector Shape - Star",
        "Fill" => "ADBE Vector Graphic - Fill",
        "Stroke" => "ADBE Vector Graphic - Stroke",
        "GradientFill" => "ADBE Vector Graphic - G-Fill",
        "GradientStroke" => "ADBE Vector Graphic - G-Stroke",
        "ShapeOperator" => match p.static_str("operator")? {
            "merge" => "ADBE Vector Filter - Merge",
            "offset" => "ADBE Vector Filter - Offset",
            "pucker_bloat" => "ADBE Vector Filter - PB",
            "repeater" => "ADBE Vector Filter - Repeater",
            "round_corners" => "ADBE Vector Filter - RC",
            "trim" => "ADBE Vector Filter - Trim",
            "twist" => "ADBE Vector Filter - Twist",
            "wiggle_paths" | "roughen" => "ADBE Vector Filter - Roughen",
            "wiggle_transform" => "ADBE Vector Filter - Wiggler",
            "zig_zag" => "ADBE Vector Filter - Zigzag",
            _ => return None,
        },
        _ => return None,
    })
}

/// A layer, effect or parameter named or numbered in a JS call.
fn which_of(v: &rquickjs::Value<'_>, name: &mut String) -> Option<usize> {
    if let Some(n) = v.as_number() {
        return Some(n as usize);
    }
    *name = v
        .as_string()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_default();
    None
}

/// `__h.xform`: point or vector `p` of layer `li` through conversion `kind`
/// (0 toComp, 1 fromComp, 2 toCompVec, 3 fromCompVec, 4–7 the world ones,
/// 8 fromCompToSurface) at comp time `t`; `None` unless `p` is 2D or 3D.
#[allow(clippy::too_many_arguments)]
fn layer_xform(
    js: Option<&Ctx<'_>>,
    comp: &CompiledComp,
    c: usize,
    li: usize,
    t: f64,
    kind: i32,
    p: &[f64],
) -> Option<Vec<f64>> {
    note_dependency(c, li);
    let ct = Time::from_seconds(t);
    if !(2..=3).contains(&p.len()) {
        return None;
    }
    let three_d = comp.layers[li].switches.three_d;
    let m = comp.world_at(li, ct, c, js);
    let v = glam::DVec3::new(
        p.first().copied().unwrap_or(0.0),
        p.get(1).copied().unwrap_or(0.0),
        p.get(2).copied().unwrap_or(0.0),
    );
    let r = match kind {
        // fromCompToSurface: the comp point seen through the active
        // camera, where its ray meets the layer's plane (2D layers:
        // fromComp).
        8 if three_d => {
            let (view, zoom) = comp.camera_at(ct, c, js);
            let (cx, cy) = (comp.width as f64 / 2.0, comp.height as f64 / 2.0);
            let to_world = view.inverse();
            let origin = to_world.transform_point3(glam::DVec3::ZERO);
            let dir = to_world.transform_vector3(glam::DVec3::new(v.x - cx, v.y - cy, zoom));
            let inv = m.inverse();
            let (o, d) = (inv.transform_point3(origin), inv.transform_vector3(dir));
            if d.z.abs() < 1e-12 {
                glam::DVec3::new(o.x, o.y, 0.0)
            } else {
                let s = -o.z / d.z;
                glam::DVec3::new(o.x + s * d.x, o.y + s * d.y, 0.0)
            }
        }
        8 => m.inverse().transform_point3(v),
        // toComp of a 3D layer is in the comp's view: through the active
        // camera (AE 26: matches the default camera's projection exactly).
        0 if three_d => {
            let w = m.transform_point3(v);
            let (view, zoom) = comp.camera_at(ct, c, js);
            let pc = view.transform_point3(w);
            let (cx, cy) = (comp.width as f64 / 2.0, comp.height as f64 / 2.0);
            // AE's third component is zoom · (1 − 1 / depth); a point
            // in the camera's plane is [0, 0, −1] (AE 26).
            if pc.z.abs() < 1e-12 {
                glam::DVec3::new(0.0, 0.0, -1.0)
            } else {
                glam::DVec3::new(
                    cx + pc.x * zoom / pc.z,
                    cy + pc.y * zoom / pc.z,
                    zoom - zoom / pc.z,
                )
            }
        }
        1 if three_d => {
            let (view, zoom) = comp.camera_at(ct, c, js);
            // The inverse of toComp's third component,
            // zoom · (1 − 1 / depth); a 2D point is at z 0, one
            // pixel in front of the camera (AE 26).
            let depth = zoom / (zoom - p.get(2).copied().unwrap_or(0.0));
            let camera_point = glam::DVec3::new(
                (v.x - f64::from(comp.width) / 2.0) * depth / zoom,
                (v.y - f64::from(comp.height) / 2.0) * depth / zoom,
                depth,
            );
            (view * m).inverse().transform_point3(camera_point)
        }
        // Vectors transform as normals do (AE 26: toCompVec of a
        // layer scaled 50% doubles the vector), into the camera's space.
        // AE's third component is the dot product with the layer's
        // origin seen from the camera; fromCompVec goes back through the
        // transpose after shifting z by (cx · x + cy · y) / zoom (both
        // fitted to AE 26 on 34 camera and layer setups, 3e-7).
        2 if three_d => {
            let (view, _) = comp.camera_at(ct, c, js);
            let to_camera = view * m;
            let n = normal_xform(to_camera, true, v);
            let origin = to_camera.transform_point3(glam::DVec3::ZERO);
            glam::DVec3::new(n.x, n.y, origin.dot(n))
        }
        3 if three_d => {
            let (view, zoom) = comp.camera_at(ct, c, js);
            let (cx, cy) = (f64::from(comp.width) / 2.0, f64::from(comp.height) / 2.0);
            let u = glam::DVec3::new(v.x, v.y, v.z + (cx * v.x + cy * v.y) / zoom);
            normal_xform(view * m, false, u)
        }
        0 | 4 => m.transform_point3(v),
        1 | 5 => m.inverse().transform_point3(v),
        _ => normal_xform(m, matches!(kind, 2 | 6), v),
    };
    // A 2D layer answers in 2D whatever it was given (AE 26).
    let dimensions = if three_d && kind != 8 { 3 } else { 2 };
    Some(r.to_array()[..dimensions].to_vec())
}

fn install_host<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<()> {
    let h = Object::new(ctx.clone())?;
    h.set("untracked", Function::new(ctx.clone(), note_untracked)?)?;

    h.set(
        "prop",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String, t: f64, pre: bool| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let Some(v) = read_prop(Some(&ctx), &comp, c as usize, li, &prim, &attr, t, pre)
                else {
                    return throw(&ctx, &format!("property {attr} does not exist"));
                };
                let layer = &comp.layers[li];
                property_value(&ctx, layer, own(&prim, layer), &attr, &v)
            },
        )?,
    )?;

    h.set(
        "propertyChain",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                let (name, groups) = property_chain(layer, own(&prim, layer), &attr);
                let o = Object::new(ctx.clone())?;
                o.set("name", name)?;
                o.set("index", property_index(layer, own(&prim, layer), &attr))?;
                let list = Array::new(ctx.clone())?;
                for (i, g) in groups.into_iter().enumerate() {
                    let e = Object::new(ctx.clone())?;
                    e.set("index", g.index)?;
                    e.set("name", g.name)?;
                    e.set("kind", g.kind)?;
                    e.set("path", g.path)?;
                    e.set("type", g.prim_type)?;
                    e.set("op", g.op)?;
                    list.set(i, e)?;
                }
                o.set("groups", list)?;
                Ok::<_, rquickjs::Error>(o)
            },
        )?,
    )?;

    // The Puppet effect's pins: `effect(…).arap.mesh(…).deform(…)`.
    h.set(
        "puppet",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, effect: String| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let effects = &comp.layers[li].effects;
                let Some(e) = effects.iter().find(|e| e.path.as_str() == effect) else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                note_read(|| ExprRead::prim(e.path.clone(), ReadKind::Subtree, None));
                let o = Object::new(ctx.clone())?;
                o.set("legacy", legacy_puppet(e))?;
                let pins = Array::new(ctx.clone())?;
                let of_type = |p: &&Arc<crate::eval::CompiledPrim>| {
                    p.prim_type.as_ref() == Some(&bae_model::PrimType::PUPPET_PIN)
                };
                for (i, p) in e.children.iter().filter(of_type).enumerate() {
                    let pin = Object::new(ctx.clone())?;
                    pin.set("path", p.path.as_str())?;
                    pin.set("name", content_name(p))?;
                    pin.set("kind", p.static_str("pin_type").unwrap_or("position"))?;
                    pin.set(
                        "mesh",
                        p.static_str("mesh")
                            .filter(|m| !m.is_empty())
                            .unwrap_or("Mesh 1"),
                    )?;
                    pins.set(i, pin)?;
                }
                o.set("pins", pins)?;
                Ok(Some(o))
            },
        )?,
    )?;

    // Motion trackers and their points: `motionTracker(…)(…)`.
    h.set(
        "tracker",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let mut name = String::new();
                let which = match which_of(&which, &mut name) {
                    Some(i) => fast::Which::Index(i),
                    None => fast::Which::Name(&name),
                };
                let Some((t, index)) = find_named(&comp.layers[li].trackers, which) else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                note_read(|| ExprRead::prim(t.path.clone(), ReadKind::Prim, None));
                let o = Object::new(ctx.clone())?;
                o.set("name", content_name(t))?;
                o.set("index", index)?;
                let points = Array::new(ctx.clone())?;
                for (i, p) in track_points(t).into_iter().enumerate() {
                    let e = Object::new(ctx.clone())?;
                    e.set("path", p.path.as_str())?;
                    e.set("name", content_name(p))?;
                    points.set(i, e)?;
                }
                o.set("points", points)?;
                Ok(Some(o))
            },
        )?,
    )?;

    // Text animators and selectors: `text.animator(…)`, `.selector(…)`.
    h.set(
        "textAnimator",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let mut name = String::new();
                let which = match which_of(&which, &mut name) {
                    Some(i) => fast::Which::Index(i),
                    None => fast::Which::Name(&name),
                };
                let Some((a, index)) = find_animator(&comp.layers[li], which) else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                note_read(|| ExprRead::prim(a.path.clone(), ReadKind::Prim, None));
                let o = Object::new(ctx.clone())?;
                o.set("path", a.path.as_str())?;
                o.set("name", content_name(a))?;
                o.set("index", index)?;
                // The properties added to it (AE: no others).
                let attrs: Vec<&str> = a.attrs.iter().map(|(n, _)| &**n).collect();
                o.set("attrs", attrs)?;
                Ok(Some(o))
            },
        )?,
    )?;

    h.set(
        "textSelector",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, animator: String, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let Some(a) = comp.layers[li]
                    .text_animators
                    .iter()
                    .find(|a| a.path.as_str() == animator)
                else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                let mut name = String::new();
                let which = match which_of(&which, &mut name) {
                    Some(i) => fast::Which::Index(i),
                    None => fast::Which::Name(&name),
                };
                let Some((sel, index)) = find_named(&a.children, which) else {
                    return Ok(None);
                };
                note_read(|| ExprRead::prim(sel.path.clone(), ReadKind::Prim, None));
                let o = Object::new(ctx.clone())?;
                o.set("path", sel.path.as_str())?;
                o.set("name", content_name(sel))?;
                o.set("index", index)?;
                o.set("type", sel.static_str("selector_type").unwrap_or("range"))?;
                Ok(Some(o))
            },
        )?,
    )?;

    h.set(
        "content",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, parent: String, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let mut name = String::new();
                let which = match which_of(&which, &mut name) {
                    Some(i) => fast::Which::Index(i),
                    None => fast::Which::Name(&name),
                };
                let Some((item, index)) = find_content(&comp.layers[li], &parent, which) else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                let o = Object::new(ctx.clone())?;
                o.set("index", index)?;
                o.set("path", item.path.as_str())?;
                o.set("type", item.prim_type.as_ref().map_or("", |t| t.as_str()))?;
                o.set("op", item.static_str("operator").unwrap_or(""))?;
                o.set("name", content_name(item))?;
                Ok(Some(o))
            },
        )?,
    )?;

    h.set(
        "noise",
        Function::new(ctx.clone(), |v: Vec<f64>| noise::noise(&v))?,
    )?;

    h.set(
        "isPath",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                Ok::<_, rquickjs::Error>(
                    layer
                        .find_prop(own(&prim, layer), &attr)
                        .is_some_and(holds_path),
                )
            },
        )?,
    )?;

    h.set(
        "pathAt",
        Function::new(
            ctx.clone(),
            // `args`: percentage, time, kind (0 point, 1 tangent, 2 normal).
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String, args: Vec<f64>| {
                let (pct, t, kind) = (args[0], args[1], args[2] as i32);
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                let Some(prop) = layer.find_prop(own(&prim, layer), &attr) else {
                    return throw(&ctx, &format!("property {attr} does not exist"));
                };
                note_dependency(c as usize, li);
                let ct = Time::from_seconds(t);
                note_read(|| ExprRead::attr(prim_path(&prim, layer), &attr, Some(ct)));
                let cx = Cx {
                    comp: c as usize,
                    layer: li,
                    ct,
                    lt: layer.timing.layer_time(ct),
                    js: Some(&ctx),
                };
                let Value::Bezier(p) = prop.sample(&cx) else {
                    return throw(&ctx, "not a path property");
                };
                let Some((point, tangent)) = path::at(&p, pct) else {
                    return throw(&ctx, "the path has no points");
                };
                Ok::<_, rquickjs::Error>(match kind {
                    0 => point.to_vec(),
                    1 => tangent.to_vec(),
                    _ => path::normal(tangent).to_vec(),
                })
            },
        )?,
    )?;

    h.set(
        "textStyle",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String, t: f64, index: f64| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                let Some(prop) = layer.find_prop(own(&prim, layer), &attr) else {
                    return throw(&ctx, &format!("property {attr} does not exist"));
                };
                note_dependency(c as usize, li);
                let ct = Time::from_seconds(t);
                note_read(|| ExprRead::attr(prim_path(&prim, layer), &attr, Some(ct)));
                let cx = Cx {
                    comp: c as usize,
                    layer: li,
                    ct,
                    lt: layer.timing.layer_time(ct),
                    js: Some(&ctx),
                };
                match prop.sample(&cx) {
                    Value::TextDocument(doc) => {
                        let at = char_index(&doc.text, index as usize);
                        text_style(
                            &ctx,
                            doc.style_at(at),
                            doc.line_orientation,
                            &doc.paragraph_at(at).justification,
                        )
                    }
                    _ => throw(&ctx, "style is only available on Source Text"),
                }
            },
        )?,
    )?;

    h.set(
        "sourceRect",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, t: f64, extents: bool| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let r = source_rect(Some(&ctx), &comp, c as usize, li, t, extents);
                Ok::<_, rquickjs::Error>(r.to_vec())
            },
        )?,
    )?;

    h.set(
        "markers",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, c: i32, l: i32| {
            let comp = comp_or_throw(&ctx, c)?;
            // `l < 0`: the comp's markers; a layer's are in its time base.
            let (marks, layer) = if l < 0 {
                (&comp.markers, None)
            } else {
                let li = layer_or_throw(&ctx, &comp, l)?;
                (&comp.layers[li].markers, Some(&comp.layers[li]))
            };
            let owner = layer.map_or(&comp.path, |l| &l.path);
            if let Ok(folder) = owner.child("markers") {
                note_read(|| ExprRead::prim(folder, ReadKind::Subtree, None));
            }
            let out = Array::new(ctx.clone())?;
            for (i, m) in marks.iter().enumerate() {
                let comp_time = |t: Time| layer.map_or(t, |l| l.timing.comp_time(t));
                let o = Object::new(ctx.clone())?;
                o.set("time", comp_time(m.time).as_seconds())?;
                o.set("duration", m.duration.as_seconds())?;
                o.set("comment", &*m.comment)?;
                o.set("chapter", &*m.chapter)?;
                o.set("url", &*m.url)?;
                o.set("frameTarget", &*m.frame_target)?;
                o.set("cuePointName", &*m.cue_point_name)?;
                o.set("protectedRegion", m.protected_region)?;
                out.set(i, o)?;
            }
            Ok::<_, rquickjs::Error>(out)
        })?,
    )?;

    h.set(
        "vel",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String, t: f64, pre: bool| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                let Some(prop) = layer.find_prop(own(&prim, layer), &attr) else {
                    return throw(&ctx, &format!("property {attr} does not exist"));
                };
                note_dependency(c as usize, li);
                // AE: forward difference over one step of its 1/1024-frame time grid,
                // from the quantized time. Flicks cannot hold that grid exactly, so the
                // quotient uses the rounded times actually sampled.
                let tick = comp.frame_rate.frame_duration().as_seconds() / 1024.0;
                let q = (t / tick).round() * tick;
                let (t0, t1) = (Time::from_seconds(q), Time::from_seconds(q + tick));
                for t in [t0, t1] {
                    note_read(|| ExprRead::attr(prim_path(&prim, layer), &attr, Some(t)));
                }
                let at = |ct: Time| {
                    let cx = Cx {
                        comp: c as usize,
                        layer: li,
                        ct,
                        lt: layer.timing.layer_time(ct),
                        js: Some(&ctx),
                    };
                    let v = if pre {
                        prop.sample_pre(&cx)
                    } else {
                        prop.sample(&cx)
                    };
                    components(&match layer.share(own(&prim, layer), &attr) {
                        Some(share) => share.shown(v),
                        None => v,
                    })
                };
                let (a, b) = (at(t0), at(t1));
                let dt = (t1 - t0).as_seconds();
                let mut out: Vec<f64> = a.iter().zip(&b).map(|(a, b)| (b - a) / dt).collect();
                if !layer.switches.three_d
                    && own(&prim, layer) == layer.path.as_str()
                    && matches!(attr.as_str(), tr::POSITION | tr::ANCHOR_POINT | tr::SCALE)
                {
                    out.truncate(2);
                }
                Ok::<_, rquickjs::Error>(out)
            },
        )?,
    )?;

    h.set(
        "keys",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                note_read(|| ExprRead::attr(prim_path(&prim, layer), &attr, None));
                let keys = Array::new(ctx.clone())?;
                let path = own(&prim, layer);
                let prop = layer.find_prop(path, &attr);
                // With an expression the keys are what it sees already.
                let share = prop
                    .filter(|p| !matches!(p, crate::eval::Prop::Expr(_)))
                    .and_then(|_| layer.share(path, &attr));
                if let Some(curve) = prop.and_then(|p| p.curve()) {
                    let mut samples: Vec<_> = curve
                        .keys()
                        .map(|(t, v)| {
                            let v = share.map_or_else(|| v.clone(), |s| s.shown(v.clone()));
                            (layer.timing.comp_time(t), v)
                        })
                        .collect();
                    samples.sort_by_key(|(t, _)| *t);
                    for (i, (t, v)) in samples.into_iter().enumerate() {
                        keys.set(i, key_object(&ctx, layer, (path, &attr), t, &v)?)?;
                    }
                }
                Ok::<_, rquickjs::Error>(keys)
            },
        )?,
    )?;

    // One of them: how many there are, the nearest to a time, and one by its place.
    h.set(
        "keyCount",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String| {
                with_keys(&ctx, (c, l, &prim, &attr), |_, keys| Ok(keys.curve.len()))
                    .map(|n| n.unwrap_or(0) as u32)
            },
        )?,
    )?;
    h.set(
        "nearestKey",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String, t: f64| {
                with_keys(&ctx, (c, l, &prim, &attr), |_, keys| Ok(keys.nearest(t)))
                    .map(|i| i.flatten().map_or(-1, |i| i as i32))
            },
        )?,
    )?;
    h.set(
        "oneKey",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String, i: u32| {
                with_keys(&ctx, (c, l, &prim, &attr), |layer, keys| {
                    let Some((t, v)) = keys.get(i as usize) else {
                        return Ok(None);
                    };
                    let path = own(&prim, layer);
                    let expression = layer
                        .find_prop(path, &attr)
                        .is_some_and(|p| matches!(p, crate::eval::Prop::Expr(_)));
                    let share = (!expression).then(|| layer.share(path, &attr)).flatten();
                    let v = share.map_or_else(|| v.clone(), |s| s.shown(v.clone()));
                    key_object(&ctx, layer, (path, &attr), t, &v).map(Some)
                })
                .map(Option::flatten)
            },
        )?,
    )?;

    h.set(
        "layerIndex",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                if let Some(n) = which.as_number() {
                    let i = n as i64 - 1;
                    return Ok::<_, rquickjs::Error>(
                        if i >= 0 && (i as usize) < comp.layers.len() {
                            i as i32
                        } else {
                            -1
                        },
                    );
                }
                let name = which
                    .as_string()
                    .and_then(|s| s.to_string().ok())
                    .unwrap_or_default();
                Ok::<_, rquickjs::Error>(comp.layer_named(&name).map_or(-1, |i| i as i32))
            },
        )?,
    )?;

    h.set(
        "layerInfo",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, c: i32, l: i32| {
            let comp = comp_or_throw(&ctx, c)?;
            let li = layer_or_throw(&ctx, &comp, l)?;
            let layer = &comp.layers[li];
            note_read(|| ExprRead::prim(layer.path.clone(), ReadKind::Prim, None));
            match &layer.source {
                crate::eval::CompiledSource::Asset(p, _)
                | crate::eval::CompiledSource::Comp { path: p, .. } => {
                    note_read(|| ExprRead::prim(p.clone(), ReadKind::Prim, None));
                }
                crate::eval::CompiledSource::None => {}
            }
            let (w, h) = layer.source_size(&comp);
            let source = layer
                .source_comp()
                .and_then(scope_comp_id)
                .map_or(-1, |i| i as i32);
            let comp_of = |p: &PrimPath| scope_comp_id(p).and_then(scope_comp);
            let (video, audio) = layer.has_video_audio(&comp_of, 0);
            let o = Object::new(ctx.clone())?;
            o.set("path", layer.path.as_str())?;
            o.set("name", &*layer.name)?;
            o.set("inPoint", layer.timing.in_point.as_seconds())?;
            o.set("outPoint", layer.timing.out_point.as_seconds())?;
            o.set("startTime", layer.timing.start_time.as_seconds())?;
            o.set("stretch", layer.timing.stretch)?;
            o.set("parent", layer.parent.map_or(-1, |p| p as i32))?;
            o.set("enabled", layer.switches.enabled)?;
            o.set("kind", layer.kind.as_str())?;
            o.set("threeD", layer.switches.three_d)?;
            o.set("timeRemap", layer.time_remap.is_some())?;
            o.set("width", w)?;
            o.set("height", h)?;
            o.set("sourceComp", source)?;
            o.set("hasVideo", video)?;
            o.set("hasAudio", audio)?;
            Ok::<_, rquickjs::Error>(o)
        })?,
    )?;

    h.set(
        "compInfo",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, c: i32| {
            let comp = comp_or_throw(&ctx, c)?;
            note_read(|| ExprRead::prim(comp.path.clone(), ReadKind::Prim, None));
            let cam = comp
                .layers
                .iter()
                .position(|l| l.kind == bae_model::LayerKind::Camera && l.switches.enabled)
                .map_or(-1, |i| i as i32);
            let o = Object::new(ctx.clone())?;
            o.set("name", comp.name.as_str())?;
            o.set("width", comp.width)?;
            o.set("height", comp.height)?;
            o.set("duration", comp.duration.as_seconds())?;
            o.set(
                "frameDuration",
                comp.frame_rate.frame_duration().as_seconds(),
            )?;
            o.set("pixelAspect", comp.pixel_aspect)?;
            o.set("numLayers", comp.layers.len() as i32)?;
            o.set("ntscDropFrame", comp.drop_frame)?;
            o.set("displayStartTime", comp.display_start.as_seconds())?;
            o.set("bgColor", comp.bg_color.to_vec())?;
            o.set("shutterAngle", comp.motion_blur.shutter_angle)?;
            o.set("shutterPhase", comp.motion_blur.shutter_phase)?;
            o.set("activeCamera", cam)?;
            Ok::<_, rquickjs::Error>(o)
        })?,
    )?;

    h.set(
        "compByName",
        Function::new(ctx.clone(), |name: String| {
            SCOPE.with(|s| {
                s.borrow()
                    .as_ref()
                    .and_then(|s| s.by_name.get(&name).copied())
                    .map_or(-1, |i| i as i32)
            })
        })?,
    )?;

    h.set(
        "effect",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let effects = &comp.layers[li].effects;
                let mut name = String::new();
                let found = match which_of(&which, &mut name) {
                    Some(i) => find_effect(effects, fast::Which::Index(i)),
                    None => find_effect(effects, fast::Which::Name(&name)),
                };
                let Some(e) = found else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                note_read(|| ExprRead::attr(e.path.clone(), "enabled", None));
                let info = Object::new(ctx.clone())?;
                info.set("path", e.path.as_str())?;
                info.set(
                    "index",
                    effects.iter().position(|item| item.path == e.path).unwrap() + 1,
                )?;
                info.set("name", e.name.as_str())?;
                info.set("active", e.enabled)?;
                info.set("layerControl", e.match_name == "ADBE Layer Control")?;
                info.set("puppet", e.match_name == PUPPET)?;
                // Its parameters plus Compositing Options and Masks (AE).
                let params = if control_param_names(&e.match_name).is_some() {
                    1
                } else {
                    crate::effect_params::effect_params()
                        .and_then(|p| p.count(&e.match_name))
                        .unwrap_or(e.params.len())
                };
                info.set("numProperties", params + 2)?;
                Ok(Some(info))
            },
        )?,
    )?;

    h.set(
        "master",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                let mut name = String::new();
                let found = match which_of(&which, &mut name) {
                    Some(i) => i.checked_sub(1).and_then(|i| layer.published.get(i)),
                    None => layer.published.iter().find(|p| p.name == name),
                };
                let Some(p) = found else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                let info = Object::new(ctx.clone())?;
                info.set("name", p.name.as_str())?;
                // The layer's own value, else the comp's property.
                if layer.essential.iter().any(|(a, _)| *a == p.attr) {
                    info.set("own", true)?;
                    info.set("attr", p.attr.as_str())?;
                    return Ok(Some(info));
                }
                let crate::eval::CompiledSource::Comp { path, .. } = &layer.source else {
                    return Ok(None);
                };
                let found = SCOPE.with(|s| {
                    let s = s.borrow();
                    let s = s.as_ref()?;
                    let sc = *s.by_path.get(path)?;
                    let tl = s.comps[sc]
                        .layers
                        .iter()
                        .position(|l| l.path.is_prefix_of(&p.target))?;
                    Some((sc, tl))
                });
                let Some((sc, tl)) = found else {
                    return Ok(None);
                };
                info.set("own", false)?;
                info.set("c", sc as i32)?;
                info.set("l", tl as i32)?;
                info.set("prim", p.target.as_str())?;
                info.set("attr", p.target_attr.as_str())?;
                Ok(Some(info))
            },
        )?,
    )?;

    h.set(
        "param",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, effect: String, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let Some(e) = comp.layers[li]
                    .effects
                    .iter()
                    .find(|e| e.path.as_str() == effect)
                else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                let mut name = String::new();
                Ok::<_, rquickjs::Error>(match which_of(&which, &mut name) {
                    Some(i) => param_attr(e, fast::Which::Index(i)).map(|(a, _)| a),
                    None => param_attr(e, fast::Which::Name(&name)).map(|(a, _)| a),
                })
            },
        )?,
    )?;

    h.set(
        "effectLayer",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String, t: f64| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let layer = &comp.layers[li];
                note_dependency(c as usize, li);
                let Some(prop) = layer.find_prop(&prim, &attr) else {
                    return Ok::<_, rquickjs::Error>(li as i32);
                };
                let ct = Time::from_seconds(t);
                note_read(|| ExprRead::attr(prim_path(&prim, layer), &attr, Some(ct)));
                let cx = Cx {
                    comp: c as usize,
                    layer: li,
                    ct,
                    lt: layer.timing.layer_time(ct),
                    js: Some(&ctx),
                };
                let value = prop.sample(&cx);
                let index = match &value {
                    Value::PrimRef(path) => {
                        comp.layers.iter().position(|layer| layer.path == *path)
                    }
                    // Older imports may store the original AE layer index.
                    Value::Int(index) => usize::try_from(index.saturating_sub(1))
                        .ok()
                        .filter(|i| *i < comp.layers.len()),
                    _ => None,
                };
                Ok(index.map_or(-1, |i| i as i32))
            },
        )?,
    )?;

    h.set(
        "mask",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, which: rquickjs::Value<'js>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                let masks = &comp.layers[li].masks;
                let found = if let Some(n) = which.as_number() {
                    masks.get((n as usize).wrapping_sub(1))
                } else {
                    let name = which
                        .as_string()
                        .and_then(|s| s.to_string().ok())
                        .unwrap_or_default();
                    masks.iter().find(|m| m.name == name)
                };
                let Some(m) = found else {
                    return Ok::<_, rquickjs::Error>(None);
                };
                let info = Object::new(ctx.clone())?;
                info.set("path", m.path.as_str())?;
                info.set("name", m.name.as_str())?;
                info.set(
                    "index",
                    masks.iter().position(|item| item.path == m.path).unwrap() + 1,
                )?;
                info.set("inverted", m.inverted)?;
                Ok(Some(info))
            },
        )?,
    )?;

    // sampleImage: args are [x, y, radius x, radius y, post effect (0/1), t]. A
    // sample that is not read back yet is transparent black (see `samples`).
    h.set(
        "sampleImage",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, c: i32, l: i32, a: Vec<f64>| {
            let comp = comp_or_throw(&ctx, c)?;
            let li = layer_or_throw(&ctx, &comp, l)?;
            note_dependency(c as usize, li);
            let arg = |i: usize, d: f64| a.get(i).copied().filter(|v| v.is_finite()).unwrap_or(d);
            let tick = comp.frame_rate.frame_duration().as_seconds() / 1024.0;
            let t = Time::from_seconds((arg(5, 0.0) / tick).round() * tick);
            // AE's coordinates have pixel centres at whole numbers: [0, 0] is
            // the middle of the first pixel.
            let key = crate::SampleKey::new(
                comp.path.clone(),
                comp.layers[li].path.clone(),
                t,
                [arg(0, 0.0) + 0.5, arg(1, 0.0) + 0.5],
                [arg(2, 0.5), arg(3, 0.5)],
                arg(4, 1.0) != 0.0,
            );
            note_untracked();
            note_read(|| ExprRead::prim(key.layer.clone(), ReadKind::Subtree, Some(key.time)));
            let rgba = scope_samples()
                .and_then(|s| s.get(&key))
                .unwrap_or_default();
            Ok::<_, rquickjs::Error>(rgba.map(f64::from).to_vec())
        })?,
    )?;

    h.set(
        "xform",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, t: f64, kind: i32, p: Vec<f64>| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                match layer_xform(Some(&ctx), &comp, c as usize, li, t, kind, &p) {
                    Some(r) => Ok::<_, rquickjs::Error>(r),
                    None => throw(
                        &ctx,
                        "Layer-space transforms require a 2D or 3D point or vector",
                    ),
                }
            },
        )?,
    )?;

    h.set(
        "projectInfo",
        Function::new(ctx.clone(), |ctx: Ctx<'js>| {
            let p = scope_project();
            if let Some(path) = &p.path {
                note_read(|| ExprRead::prim(path.clone(), ReadKind::Prim, None));
            }
            let o = Object::new(ctx.clone())?;
            o.set(
                "bitsPerChannel",
                if p.bit_depth == 0 { 8 } else { p.bit_depth },
            )?;
            o.set("linearBlending", p.linear_blending)?;
            o.set("displayFrames", p.display_frames)?;
            // The project file is not part of the document (AE: "" until saved).
            o.set("fullPath", "")?;
            Ok::<_, rquickjs::Error>(o)
        })?,
    )?;

    h.set(
        "footage",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, name: String| {
            let p = scope_project();
            match p.assets.iter().find(|(n, ..)| *n == name) {
                Some((n, path, a)) => {
                    note_read(|| ExprRead::prim(path.clone(), ReadKind::Prim, None));
                    Ok::<_, rquickjs::Error>(Some(footage_to_js(&ctx, n, a)?))
                }
                None => Ok(None),
            }
        })?,
    )?;

    // Data footage (AE's data-driven animation): sourceText, dataValue, dataKey*.
    h.set(
        "dataText",
        Function::new(ctx.clone(), |name: String| {
            scope_data(&name).map(|d| d.text.to_string())
        })?,
    )?;
    h.set(
        "dataValue",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, name: String, path: Vec<f64>, t: f64| {
                let path: Vec<usize> = path.iter().map(|i| i.max(0.0) as usize).collect();
                match scope_data(&name).and_then(|d| d.source.value(&path, t)) {
                    Some(v) => data_to_js(&ctx, &v),
                    None => Err(rquickjs::Exception::throw_range(
                        &ctx,
                        "dataValue: no data at this path",
                    )),
                }
            },
        )?,
    )?;
    h.set(
        "dataKeys",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>,
             name: String,
             path: Vec<f64>,
             t0: Option<f64>,
             t1: Option<f64>,
             what: String| {
                let path: Vec<usize> = path.iter().map(|i| i.max(0.0) as usize).collect();
                let Some(d) = scope_data(&name) else {
                    return Err(rquickjs::Exception::throw_type(
                        &ctx,
                        "Footage is not a data file",
                    ));
                };
                match what.as_str() {
                    "count" => (d.source.key_count(&path).unwrap_or(0) as f64).into_js(&ctx),
                    "times" => d.source.key_times(&path, t0, t1).into_js(&ctx),
                    _ => {
                        let arr = Array::new(ctx.clone())?;
                        for (i, v) in d.source.key_values(&path, t0, t1).iter().enumerate() {
                            arr.set(i, data_to_js(&ctx, v)?)?;
                        }
                        Ok(arr.into_value())
                    }
                }
            },
        )?,
    )?;

    h.set(
        "layerFootage",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, c: i32, l: i32| {
            let comp = comp_or_throw(&ctx, c)?;
            let li = layer_or_throw(&ctx, &comp, l)?;
            let p = scope_project();
            let found = match &comp.layers[li].source {
                crate::eval::CompiledSource::Asset(path, info) => {
                    note_read(|| ExprRead::prim(path.clone(), ReadKind::Prim, None));
                    Some(p.assets.iter().find(|(_, ap, _)| ap == path).map_or_else(
                        || (path.name().to_owned(), info.clone()),
                        |(n, _, a)| (n.clone(), a.clone()),
                    ))
                }
                _ => None,
            };
            match found {
                Some((n, a)) => Ok::<_, rquickjs::Error>(Some(footage_to_js(&ctx, &n, &a)?)),
                None => Ok(None),
            }
        })?,
    )?;

    h.set(
        "seed",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, c: i32, l: i32, prim: String, attr: String| {
                let comp = comp_or_throw(&ctx, c)?;
                let li = layer_or_throw(&ctx, &comp, l)?;
                Ok::<_, rquickjs::Error>(seed_prefix(own(&prim, &comp.layers[li]), &attr))
            },
        )?,
    )?;

    h.set(
        "wiggleNoise",
        Function::new(ctx.clone(), fast::wiggle_noise)?,
    )?;
    ctx.globals().set("__h", h)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_declares_used_names_only() {
        let (w, reads_value) = wrapper_source("value + wiggle(2, 10)").unwrap();
        assert!(w.contains("var value=__unwrap(__v);") && reads_value, "{w}");
        assert!(w.contains("var wiggle="), "{w}");
        assert!(!w.contains("var position="), "{w}");
        // User declarations shadow AE names.
        let (w, _) = wrapper_source("var scale = 2; value * scale").unwrap();
        assert!(!w.contains("var scale=thisLayer"), "{w}");
        // Undeclared assignments become locals (no leaking globals).
        let (w, reads_value) = wrapper_source("freq = 2; freq").unwrap();
        assert!(!reads_value);
        assert!(w.contains("var freq;"), "{w}");
        // Only the AE objects it uses.
        let (w, _) = wrapper_source("thisComp.layer(index - 1).rotation + 1").unwrap();
        assert!(
            w.contains("var thisComp=") && w.contains("var thisLayer="),
            "{w}"
        );
        assert!(!w.contains("var thisProperty="), "{w}");
        let (w, _) = wrapper_source("time * 10").unwrap();
        assert!(!w.contains("var this"), "{w}");
    }

    #[test]
    fn syntax_errors_are_reported() {
        let e = wrapper_source("1 +").unwrap_err();
        assert!(e.contains("SyntaxError"), "{e}");
    }
}

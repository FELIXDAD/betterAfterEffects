//! The interpreter: register frames on one value stack (script calls do not
//! use the Rust stack), exceptions through the handler tables, ES3
//! conversions and operators, property access along prototype chains.
//!
//! Collection runs at safe points of the loop (calls and backward jumps)
//! when no native function is waiting on a reentrant call, so values a
//! native holds in Rust variables stay alive.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::ast::{BinaryOp, UnaryOp};
use crate::compile::PropCache;
use crate::compile::{Code, Op, Reg, Slot};
use crate::heap::*;
use crate::number::{number_to_string, string_to_number};
use crate::regexp::{Captures, Failed, Flags, Regex, Regexps};

/// A native function: `this`, the arguments, whether called with `new`.
pub type NativeFn = fn(&mut Vm, &NativeCall) -> Result<Value, Value>;

pub struct NativeCall {
    pub this: Value,
    pub args: Vec<Value>,
    pub construct: bool,
    pub callee: Obj,
}

impl NativeCall {
    pub fn arg(&self, i: usize) -> Value {
        self.args.get(i).cloned().unwrap_or(Value::Undefined)
    }
}

/// The error constructors (`TypeError` …).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Error,
    Eval,
    Range,
    Reference,
    Syntax,
    Type,
    Uri,
    Io,
    Internal,
}

impl ErrorKind {
    pub const ALL: [ErrorKind; 9] = [
        ErrorKind::Error,
        ErrorKind::Eval,
        ErrorKind::Range,
        ErrorKind::Reference,
        ErrorKind::Syntax,
        ErrorKind::Type,
        ErrorKind::Uri,
        ErrorKind::Io,
        ErrorKind::Internal,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ErrorKind::Error => "Error",
            ErrorKind::Eval => "EvalError",
            ErrorKind::Range => "RangeError",
            ErrorKind::Reference => "ReferenceError",
            ErrorKind::Syntax => "SyntaxError",
            ErrorKind::Type => "TypeError",
            ErrorKind::Uri => "URIError",
            ErrorKind::Io => "IOError",
            ErrorKind::Internal => "InternalError",
        }
    }
}

/// Built-in objects every realm has.
pub struct Realm {
    pub global: Obj,
    pub object_proto: Obj,
    pub function_proto: Obj,
    pub array_proto: Obj,
    pub string_proto: Obj,
    pub number_proto: Obj,
    pub boolean_proto: Obj,
    pub error_protos: [Obj; 9],
    pub eval: Obj,
    pub regexp_proto: Obj,
    pub regexp_ctor: Obj,
    pub date_proto: Obj,
    /// `Object.prototype.toSource` (classes with their own write
    /// themselves in `uneval`).
    pub object_to_source: Obj,
    /// `$`, whose `fileName`, `line`, `stack` … are read as they are now.
    pub dollar: Obj,
    pub unit_value_ctor: Obj,
    pub unit_value_proto: Obj,
    /// `Function.prototype.call`: a call through it to a script function
    /// runs that function directly.
    pub function_call: Obj,
}

/// Atoms the VM uses itself.
pub struct Names {
    pub length: Atom,
    pub prototype: Atom,
    pub constructor: Atom,
    pub message: Atom,
    pub name: Atom,
    pub callee: Atom,
    pub line: Atom,
    pub file_name: Atom,
    pub to_string: Atom,
    pub value_of: Atom,
    pub to_json: Atom,
    pub arguments: Atom,
    pub number: Atom,
    pub last_index: Atom,
    pub proto: Atom,
    pub count: Atom,
    pub class: Atom,
    pub arity: Atom,
    pub reflect: Atom,
    /// What an object of the embedder's does when it is called like a function.
    pub called: Atom,
    /// The operator method names, as [`OPERATORS`].
    pub operators: [Atom; OPERATORS.len()],
}

/// Operators a class can define as methods (`V.prototype["+"]`).
pub const OPERATORS: [&str; 16] = [
    "+", "-", "*", "/", "%", "^", "<<", ">>", ">>>", "&", "|", "==", "===", "<", "<=", "~",
];

/// A call's arguments: values, or registers of the caller.
#[derive(Clone, Copy)]
enum Args<'a> {
    Values(&'a [Value]),
    Stack { start: usize, len: usize },
}

impl Args<'_> {
    fn len(self) -> usize {
        match self {
            Args::Values(v) => v.len(),
            Args::Stack { len, .. } => len,
        }
    }

    /// Argument `i` (undefined past the end).
    fn get(self, stack: &[Value], i: usize) -> Value {
        match self {
            Args::Values(v) => v.get(i).cloned().unwrap_or(Value::Undefined),
            Args::Stack { start, len } if i < len => stack[start + i].clone(),
            Args::Stack { .. } => Value::Undefined,
        }
    }
}

struct Frame {
    code: Rc<Code>,
    pc: u32,
    base: u32,
    this: Value,
    scope: Option<Obj>,
    callee: Option<Obj>,
    /// The variable object `var` and eval declarations go to (an
    /// activation, or the global object).
    variables: Obj,
    construct: bool,
    /// Where the caller wants the result (absolute register).
    dst: Option<u32>,
    /// Returning from this frame returns to Rust.
    entry: bool,
}

/// A property read in the interpreter loop.
enum Read {
    Value(Value),
    /// A script getter, called in the loop.
    Call(Obj),
}

/// What a property lookup found.
enum Lookup {
    Value(Value),
    /// An accessor: its getter (undefined when it has none).
    Getter(Value),
    Missing,
}

/// How deep native functions may call back into scripts.
const MAX_REENTRY: u32 = 200;
/// How many lists and objects deep in each other native functions go.
pub(crate) const MAX_NESTED: usize = 200;
/// Frames on the value stack before "stack overrun" (AE's message).
const MAX_FRAMES: usize = 10_000;

pub struct Vm {
    pub heap: Heap,
    pub atoms: Atoms,
    pub realm: Realm,
    pub names: Names,
    /// Registers of the frames, up to `top`. Slots above it are dead (never
    /// read before a frame writes them); they keep their length so calls do
    /// not resize the vector.
    stack: Vec<Value>,
    top: usize,
    /// Argument vectors of finished native calls, reused.
    arg_pool: Vec<Vec<Value>>,
    frames: Vec<Frame>,
    /// The top frame's program counter (`Frame::pc` holds it for the
    /// frames below).
    pc: usize,
    /// libregexp's runtime, made at the first regular expression.
    regexps: Option<Regexps>,
    /// The last successful match (`RegExp.$1`, `RegExp.lastMatch` …).
    pub last_match: Option<(Str, Captures)>,
    /// `$.locale` (`localize` picks texts by it).
    pub locale: String,
    /// Watched properties whose handler is running.
    watching: Vec<(Obj, Key)>,
    /// Some object has an accessor property (host code made one): writes
    /// look for setters.
    accessors: bool,
    /// What only host code sees ([`crate::builtins::HostLib`]).
    pub host_lib: crate::builtins::HostLib,
    /// The embedder's state, for its host functions.
    pub host: Option<Box<dyn std::any::Any>>,
    /// What `$.write` and `$.writeln` wrote (the host shows and empties
    /// it).
    pub output: String,
    /// Bytes of it nobody would read: what is written then is not kept.
    pub output_most: usize,
    /// Lists being made text, outermost first.
    pub(crate) joining: Vec<Obj>,
    /// `$.engineName` (`#targetengine`).
    pub engine_name: String,
    /// `$.os`.
    pub os: String,
    /// `$.setenv` values (this engine's; the process environment is
    /// never changed).
    pub env: std::collections::HashMap<String, String>,
    /// When `$.hiresTimer` was last read.
    pub timer: Instant,
    /// `$.includePath` directories (`#includepath`).
    pub include_path: Vec<std::path::PathBuf>,
    reentry: u32,
    /// Set from another thread to stop the running script.
    pub interrupt: Arc<AtomicBool>,
    pub deadline: Option<Instant>,
    /// Being stopped ([`Vm::halt`]): the script's own handlers do not get to
    /// catch that.
    halted: bool,
    ticks: u32,
    /// The file errors name.
    pub file: Rc<str>,
    /// The line of the last throw (for values that are not errors).
    pub throw_line: u32,
}

/// Source text or JSXBIN (`eval("@JSXBIN@…")` runs it, as in AE) as a
/// syntax tree.
fn read_source(text: &str) -> Result<crate::ast::Script, String> {
    if crate::jsxbin::is_jsxbin(text) {
        crate::jsxbin::read(text)
    } else {
        crate::parser::parse(text).map_err(|e| e.message)
    }
}

pub(crate) fn str_value(s: &str) -> Value {
    Value::String(JsString::of(s))
}

impl Vm {
    pub fn new() -> Self {
        let mut atoms = Atoms::default();
        let names = Names {
            length: atoms.intern_str("length"),
            prototype: atoms.intern_str("prototype"),
            constructor: atoms.intern_str("constructor"),
            message: atoms.intern_str("message"),
            name: atoms.intern_str("name"),
            callee: atoms.intern_str("callee"),
            line: atoms.intern_str("line"),
            file_name: atoms.intern_str("fileName"),
            to_string: atoms.intern_str("toString"),
            value_of: atoms.intern_str("valueOf"),
            to_json: atoms.intern_str("toJSON"),
            arguments: atoms.intern_str("arguments"),
            number: atoms.intern_str("number"),
            last_index: atoms.intern_str("lastIndex"),
            proto: atoms.intern_str("__proto__"),
            count: atoms.intern_str("__count__"),
            class: atoms.intern_str("__class__"),
            arity: atoms.intern_str("arity"),
            reflect: atoms.intern_str("reflect"),
            called: atoms.intern_str("_called"),
            operators: OPERATORS.map(|o| atoms.intern_str(o)),
        };
        let mut heap = Heap::default();
        let object_proto = heap.alloc(Object::new(None, Class::Object, Kind::Ordinary));
        let mut proto = |class, kind| heap.alloc(Object::new(Some(object_proto), class, kind));
        let function_proto = proto(Class::Function, Kind::Ordinary);
        let array_proto = proto(
            Class::Array,
            Kind::Array {
                elems: Vec::new(),
                length: 0,
                sparse: false,
            },
        );
        let string_proto = proto(Class::String, Kind::String(JsString::new(Vec::new())));
        let number_proto = proto(Class::Number, Kind::Number(0.0));
        let boolean_proto = proto(Class::Boolean, Kind::Boolean(false));
        let global = proto(Class::Global, Kind::Ordinary);
        let regexp_proto = proto(Class::Object, Kind::Ordinary);
        let date_proto = proto(Class::Date, Kind::Date(f64::NAN));
        let base_error = proto(Class::Error, Kind::Ordinary);
        let mut error_protos = [base_error; 9];
        for p in error_protos.iter_mut().skip(1) {
            *p = heap.alloc(Object::new(Some(base_error), Class::Error, Kind::Ordinary));
        }
        let realm = Realm {
            global,
            object_proto,
            function_proto,
            array_proto,
            string_proto,
            number_proto,
            boolean_proto,
            error_protos,
            eval: global,
            regexp_proto,
            regexp_ctor: global,
            date_proto,
            object_to_source: global,
            function_call: global,
            dollar: global,
            unit_value_ctor: global,
            unit_value_proto: global,
        };
        let mut vm = Vm {
            heap,
            atoms,
            realm,
            names,
            stack: Vec::new(),
            top: 0,
            arg_pool: Vec::new(),
            frames: Vec::new(),
            reentry: 0,
            interrupt: Arc::new(AtomicBool::new(false)),
            deadline: None,
            halted: false,
            ticks: 0,
            pc: 0,
            regexps: None,
            last_match: None,
            locale: "en_US".into(),
            watching: Vec::new(),
            accessors: false,
            host_lib: Default::default(),
            host: None,
            output: String::new(),
            output_most: usize::MAX,
            joining: Vec::new(),
            engine_name: "main".into(),
            os: if cfg!(windows) {
                "Windows/64".into()
            } else {
                "Macintosh OS/64".into()
            },
            env: std::collections::HashMap::new(),
            timer: Instant::now(),
            include_path: Vec::new(),
            file: Rc::from(""),
            throw_line: 0,
        };
        crate::builtins::install(&mut vm);
        vm
    }

    // ------------------------------------------------------------ objects

    pub fn new_object(&mut self) -> Obj {
        let proto = self.realm.object_proto;
        self.heap
            .alloc(Object::new(Some(proto), Class::Object, Kind::Ordinary))
    }

    pub fn new_array(&mut self, elems: Vec<Value>) -> Obj {
        let proto = self.realm.array_proto;
        let length = elems.len() as u32;
        self.heap.alloc(Object::new(
            Some(proto),
            Class::Array,
            Kind::Array {
                elems,
                length,
                sparse: false,
            },
        ))
    }

    /// A native function object named `name` with `length` parameters.
    pub fn new_native(&mut self, name: &str, length: u32, f: NativeFn, constructor: bool) -> Obj {
        let proto = self.realm.function_proto;
        let o = self.heap.alloc(Object::new(
            Some(proto),
            Class::Function,
            Kind::Native { f, constructor },
        ));
        let (l, n) = (self.names.length, self.names.name);
        let object = self.heap.get_mut(o);
        object.props.set(
            Key::Atom(l),
            Value::Number(f64::from(length)),
            READ_ONLY | DONT_ENUM | DONT_DELETE,
        );
        object.props.set(
            Key::Atom(n),
            str_value(name),
            READ_ONLY | DONT_ENUM | DONT_DELETE,
        );
        o
    }

    /// Defines a property directly (no setters, no read-only checks).
    pub fn define(&mut self, o: Obj, name: &str, value: Value, flags: u8) {
        let key = key_of(&mut self.atoms, &name.encode_utf16().collect::<Vec<_>>());
        self.heap.get_mut(o).props.set(key, value, flags);
    }

    /// A new error of `kind` with `message`, its line the current one.
    pub fn new_error(&mut self, kind: ErrorKind, message: &str) -> Value {
        let proto = self.realm.error_protos[kind as usize];
        let o = self
            .heap
            .alloc(Object::new(Some(proto), Class::Error, Kind::Ordinary));
        let m = self.names.message;
        self.heap
            .get_mut(o)
            .props
            .set(Key::Atom(m), str_value(message), DONT_ENUM);
        self.stamp_error(o);
        Value::Object(o)
    }

    /// Gives an error object the current line and file (`e.line`).
    pub fn stamp_error(&mut self, o: Obj) {
        let line = self.current_line();
        let (l, f) = (self.names.line, self.names.file_name);
        let file = str_value(self.current_file());
        let object = self.heap.get_mut(o);
        object
            .props
            .set(Key::Atom(l), Value::Number(f64::from(line)), DONT_ENUM);
        object.props.set(Key::Atom(f), file, DONT_ENUM);
    }

    pub fn throw<T>(&mut self, kind: ErrorKind, message: &str) -> Result<T, Value> {
        Err(self.new_error(kind, message))
    }

    /// Throws an error with its ExtendScript error number (`e.number`).
    pub fn throw_numbered<T>(
        &mut self,
        kind: ErrorKind,
        number: u32,
        message: &str,
    ) -> Result<T, Value> {
        let e = self.new_error(kind, message);
        if let Value::Object(o) = e {
            let key = Key::Atom(self.names.number);
            self.heap
                .get_mut(o)
                .props
                .set(key, Value::Number(f64::from(number)), DONT_ENUM);
        }
        Err(e)
    }

    /// AE's error for calling what is not a function: `Function o.f is
    /// undefined` (an object shows its class).
    fn not_callable<T>(&mut self, f: &Value, callee: Option<String>) -> Result<T, Value> {
        let text = self.callee_text(f, callee);
        self.throw_numbered(
            ErrorKind::Reference,
            24,
            &format!("Function {text} is undefined"),
        )
    }

    fn not_constructor<T>(&mut self, f: &Value, callee: Option<String>) -> Result<T, Value> {
        let text = self.callee_text(f, callee);
        self.throw_numbered(
            ErrorKind::Reference,
            22,
            &format!("{text} does not have a constructor"),
        )
    }

    fn callee_text(&self, f: &Value, callee: Option<String>) -> String {
        match (f, callee) {
            (Value::Object(o), _) => self.heap.get(*o).class.name().to_owned(),
            (_, Some(text)) => text,
            (v, None) => self.primitive_text(v),
        }
    }

    /// `$.stack`: the calls from the script down, one per line: the script
    /// as `[file]`, functions as `name()`.
    pub fn stack_text(&self) -> String {
        let mut out = String::new();
        for f in &self.frames {
            if f.code.is_script {
                let file = f.code.file.as_deref().unwrap_or(&self.file);
                out.push_str(&format!("[{file}]\n"));
            } else {
                let name = f
                    .code
                    .name
                    .map_or_else(|| "anonymous".into(), |a| self.atoms.name(a).to_rust());
                out.push_str(&format!("{name}()\n"));
            }
        }
        out
    }

    /// The file of the code that runs. A function is in the file it was read from, whoever calls
    /// it; eval code has none and is in its caller's (AE 26.2.1).
    pub fn current_file(&self) -> &str {
        let own = self.frames.iter().rev().filter(|f| !f.code.host);
        own.filter_map(|f| f.code.file.as_deref())
            .next()
            .unwrap_or(&self.file)
    }

    /// The line the innermost script frame is at. Frames of BAE's host
    /// code are passed over: an error it throws is at the script's line, as
    /// in AE.
    pub fn current_line(&self) -> u32 {
        let top = self.frames.len().saturating_sub(1);
        self.frames
            .iter()
            .enumerate()
            .rev()
            .find(|(_, f)| !f.code.host)
            .map_or(0, |(i, f)| {
                let pc = if i == top { self.pc } else { f.pc as usize };
                f.code.line_at(pc.saturating_sub(1))
            })
    }

    // ------------------------------------------------------------ conversions

    pub fn type_of(&self, v: &Value) -> &'static str {
        match v {
            Value::Undefined | Value::Hole => "undefined",
            Value::Null => "object",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Object(o) => match self.heap.get(*o).kind {
                Kind::Closure { .. } | Kind::Native { .. } | Kind::RegExp(_) => "function",
                _ => "object",
            },
        }
    }

    pub fn is_callable(&self, v: &Value) -> bool {
        matches!(v, Value::Object(o) if matches!(self.heap.get(*o).kind, Kind::Closure { .. } | Kind::Native { .. } | Kind::RegExp(_)))
    }

    /// What `JSON.stringify` writes in place of the object `v`: the result
    /// of its `toJSON` method; `None` when it has none.
    pub fn to_json_value(&mut self, v: &Value) -> Result<Option<Value>, Value> {
        let Value::Object(o) = v else {
            return Ok(None);
        };
        if self.is_callable(v) {
            return Ok(None);
        }
        let f = self.get(*o, Key::Atom(self.names.to_json))?;
        if !self.is_callable(&f) {
            return Ok(None);
        }
        self.call(&f, v.clone(), Vec::new()).map(Some)
    }

    pub fn to_boolean(&self, v: &Value) -> bool {
        match v {
            Value::Undefined | Value::Null | Value::Hole => false,
            Value::Bool(b) => *b,
            Value::Number(n) => !(*n == 0.0 || n.is_nan()),
            Value::String(s) => !s.units.is_empty(),
            Value::Object(_) => true,
        }
    }

    /// Dates convert with the string hint where no hint is given (`+`, `==`).
    fn is_date(&self, v: &Value) -> bool {
        matches!(v, Value::Object(o) if matches!(self.heap.get(*o).kind, Kind::Date(_)))
    }

    /// ToPrimitive; `string_hint` prefers toString (else valueOf first).
    pub fn to_primitive(&mut self, v: &Value, string_hint: bool) -> Result<Value, Value> {
        let Value::Object(o) = v else {
            return Ok(v.clone());
        };
        let o = *o;
        let order = if string_hint {
            [self.names.to_string, self.names.value_of]
        } else {
            [self.names.value_of, self.names.to_string]
        };
        for name in order {
            let f = self.get(o, Key::Atom(name))?;
            if self.is_callable(&f) {
                let r = self.call(&f, Value::Object(o), Vec::new())?;
                if !matches!(r, Value::Object(_)) {
                    return Ok(r);
                }
            }
        }
        self.throw(
            ErrorKind::Type,
            "Cannot convert an object to a primitive value",
        )
    }

    pub fn to_number(&mut self, v: &Value) -> Result<f64, Value> {
        Ok(match v {
            Value::Undefined | Value::Hole => f64::NAN,
            Value::Null => 0.0,
            Value::Bool(b) => f64::from(u8::from(*b)),
            Value::Number(n) => *n,
            Value::String(s) => string_to_number(&s.units),
            Value::Object(_) => {
                let p = self.to_primitive(v, false)?;
                self.to_number(&p)?
            }
        })
    }

    pub fn to_str(&mut self, v: &Value) -> Result<Str, Value> {
        Ok(match v {
            Value::String(s) => s.clone(),
            Value::Object(_) => {
                let p = self.to_primitive(v, true)?;
                self.to_str(&p)?
            }
            other => JsString::of(&self.primitive_text(other)),
        })
    }

    /// The text of a primitive.
    pub fn primitive_text(&self, v: &Value) -> String {
        match v {
            Value::Undefined | Value::Hole => "undefined".into(),
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => number_to_string(*n),
            Value::String(s) => s.to_rust(),
            Value::Object(_) => "[object]".into(),
        }
    }

    pub fn to_object(&mut self, v: &Value) -> Result<Obj, Value> {
        let (proto, class, kind) = match v {
            Value::Object(o) => return Ok(*o),
            Value::Undefined | Value::Hole | Value::Null => {
                let text = self.primitive_text(v);
                return self.throw_numbered(
                    ErrorKind::Type,
                    21,
                    &format!("{text} is not an object"),
                );
            }
            Value::Bool(b) => (self.realm.boolean_proto, Class::Boolean, Kind::Boolean(*b)),
            Value::Number(n) => (self.realm.number_proto, Class::Number, Kind::Number(*n)),
            Value::String(s) => (
                self.realm.string_proto,
                Class::String,
                Kind::String(s.clone()),
            ),
        };
        Ok(self.heap.alloc(Object::new(Some(proto), class, kind)))
    }

    pub fn to_int32(&mut self, v: &Value) -> Result<i32, Value> {
        Ok(to_uint32(self.to_number(v)?) as i32)
    }

    pub fn to_uint32(&mut self, v: &Value) -> Result<u32, Value> {
        Ok(to_uint32(self.to_number(v)?))
    }

    /// The property key of a value (`o[v]`).
    pub fn to_key(&mut self, v: &Value) -> Result<Key, Value> {
        if let Value::Number(n) = v
            && *n >= 0.0
            && *n < 4_294_967_295.0
            && n.fract() == 0.0
        {
            return Ok(Key::Index(*n as u32));
        }
        let s = self.to_str(v)?;
        Ok(key_of(&mut self.atoms, &s.units))
    }

    pub fn key_value(&self, key: Key) -> Value {
        match key {
            Key::Atom(a) => Value::String(self.atoms.name(a).clone()),
            Key::Index(i) => Value::String(JsString::of(&i.to_string())),
        }
    }

    // ------------------------------------------------------------ properties

    /// `o[key]`, along the prototype chain.
    pub fn get(&mut self, o: Obj, key: Key) -> Result<Value, Value> {
        if let Key::Index(i) = key
            && let Kind::Indexed(at) = &self.heap.get(o).kind
        {
            let at = at.clone();
            return self.call(&at, Value::Undefined, vec![Value::Number(f64::from(i))]);
        }
        if let Key::Atom(a) = key {
            if o == self.realm.regexp_ctor
                && let Some(v) = crate::builtins::regexp_static(self, a)
            {
                return Ok(v);
            }
            if o == self.realm.dollar
                && let Some(v) = crate::builtins::dollar_property(self, a)
            {
                return Ok(v);
            }
        }
        match self.lookup(o, key) {
            Lookup::Value(v) => Ok(v),
            Lookup::Getter(Value::Undefined) => Ok(Value::Undefined),
            Lookup::Getter(f) => self.call(&f, Value::Object(o), Vec::new()),
            Lookup::Missing => self.extra_property(o, key),
        }
    }

    /// `v.key` for the interpreter loop, through its inline cache: the
    /// value, or a script getter to call in the loop.
    fn read_prop(
        &mut self,
        cache: &std::cell::Cell<crate::compile::PropCache>,
        v: &Value,
        key: Key,
    ) -> Result<Read, Value> {
        let Value::Object(obj) = *v else {
            return self.get_value(v, key).map(Read::Value);
        };
        if obj == self.realm.regexp_ctor || obj == self.realm.dollar {
            return self.get(obj, key).map(Read::Value);
        }
        Ok(match self.lookup_cached(cache, obj, key) {
            Lookup::Getter(Value::Object(f))
                if matches!(self.heap.get(f).kind, Kind::Closure { .. }) =>
            {
                Read::Call(f)
            }
            Lookup::Getter(Value::Undefined) => Read::Value(Value::Undefined),
            Lookup::Getter(f) => Read::Value(self.call(&f, v.clone(), Vec::new())?),
            Lookup::Value(r) => Read::Value(r),
            Lookup::Missing => Read::Value(self.extra_property(obj, key)?),
        })
    }

    /// [`Vm::lookup`] of an inherited property found where the cache says,
    /// while no prototype changed shape and the object has no own one.
    fn lookup_cached(
        &self,
        cache: &std::cell::Cell<crate::compile::PropCache>,
        obj: Obj,
        key: Key,
    ) -> Lookup {
        let c = cache.get();
        let object = self.heap.get(obj);
        let ordinary = !matches!(
            object.kind,
            Kind::Array { .. } | Kind::String(_) | Kind::Arguments { .. }
        );
        if ordinary {
            if c.proto == PropCache::OWN {
                if let Some(p) = object.props.at_ref(c.slot as usize, key) {
                    return self.found(p);
                }
            } else if object.proto.map(|p| p.0) == Some(c.proto)
                && c.epoch == crate::heap::shape_epoch()
                && object.props.get(key).is_none()
                && let Some(p) = self
                    .heap
                    .get(Obj(c.holder))
                    .props
                    .at_ref(c.slot as usize, key)
            {
                return self.found(p);
            }
        }
        let (found, holder) = self.lookup_at(obj, key);
        if ordinary && let Some((h, slot)) = holder {
            cache.set(match object.proto {
                _ if h == obj => PropCache {
                    epoch: 0,
                    proto: PropCache::OWN,
                    holder: 0,
                    slot: slot as u32,
                },
                Some(proto) => PropCache {
                    epoch: crate::heap::shape_epoch(),
                    proto: proto.0,
                    holder: h.0,
                    slot: slot as u32,
                },
                None => unreachable!("an inherited property has a prototype"),
            });
        }
        found
    }

    /// What a property found holds.
    fn found(&self, p: &Prop) -> Lookup {
        if p.flags & ACCESSOR == 0 {
            return Lookup::Value(p.value.clone());
        }
        let Value::Object(pair) = &p.value else {
            unreachable!()
        };
        let Kind::Accessor { get, .. } = &self.heap.get(*pair).kind else {
            unreachable!()
        };
        Lookup::Getter(get.clone())
    }

    /// What `o[key]` names along the prototype chain, looked up once per
    /// object.
    fn lookup(&self, o: Obj, key: Key) -> Lookup {
        self.lookup_at(o, key).0
    }

    /// [`Vm::lookup`], with the ordinary object and slot that hold it.
    fn lookup_at(&self, o: Obj, key: Key) -> (Lookup, Option<(Obj, usize)>) {
        let mut cur = Some(o);
        while let Some(c) = cur {
            let object = self.heap.get(c);
            let exotic = matches!(
                object.kind,
                Kind::Array { .. } | Kind::String(_) | Kind::Arguments { .. }
            );
            if exotic {
                if let Some(v) = self.get_own(c, key) {
                    if object.has_accessors
                        && let Some((getter, _)) = self.accessor(c, key)
                    {
                        return (Lookup::Getter(getter), None);
                    }
                    return (Lookup::Value(v), None);
                }
            } else if let Some(i) = object.props.find(key) {
                let p = object.props.at_ref(i, key).expect("found");
                return (self.found(p), Some((c, i)));
            }
            cur = object.proto;
        }
        (Lookup::Missing, None)
    }

    /// The getter and setter of an [`ACCESSOR`] property of `o`.
    pub fn own_accessor(&self, o: Obj, key: Key) -> Option<(Value, Value)> {
        self.accessor(o, key)
    }

    fn accessor(&self, o: Obj, key: Key) -> Option<(Value, Value)> {
        let p = self.heap.get(o).props.get(key)?;
        if p.flags & ACCESSOR == 0 {
            return None;
        }
        let Value::Object(pair) = &p.value else {
            unreachable!()
        };
        let Kind::Accessor { get, set } = &self.heap.get(*pair).kind else {
            unreachable!()
        };
        Some((get.clone(), set.clone()))
    }

    /// Makes `o[key]` an accessor (keeping the other half when it already
    /// is one and that half is not given).
    pub fn define_accessor(
        &mut self,
        o: Obj,
        key: Key,
        get: Option<Value>,
        set: Option<Value>,
        flags: u8,
    ) {
        let (old_get, old_set) = self
            .accessor(o, key)
            .unwrap_or((Value::Undefined, Value::Undefined));
        let pair = self.heap.alloc(Object::new(
            None,
            Class::Object,
            Kind::Accessor {
                get: get.unwrap_or(old_get),
                set: set.unwrap_or(old_set),
            },
        ));
        let object = self.heap.get_mut(o);
        object.has_accessors = true;
        object.props.remove(key);
        object.props.set(key, Value::Object(pair), flags | ACCESSOR);
        self.accessors = true;
    }

    /// The setter of an accessor `key` on `o` or its prototypes.
    fn setter(&self, o: Obj, key: Key) -> Option<Value> {
        let mut cur = Some(o);
        while let Some(c) = cur {
            let object = self.heap.get(c);
            if object.has_accessors
                && let Some((_, set)) = self.accessor(c, key)
            {
                return Some(set);
            }
            if object.props.get(key).is_some() {
                return None;
            }
            cur = object.proto;
        }
        None
    }

    /// The host library's member `name` of `v` or its prototypes.
    fn hidden_member(&self, v: &Value, name: Atom) -> Value {
        let mut cur = match v {
            Value::Object(o) => Some(*o),
            Value::String(_) => Some(self.realm.string_proto),
            Value::Number(_) => Some(self.realm.number_proto),
            Value::Bool(_) => Some(self.realm.boolean_proto),
            _ => None,
        };
        while let Some(c) = cur {
            if let Some(m) = self.host_lib.members.get(&(c, name)) {
                return m.clone();
            }
            cur = self.heap.get(c).proto;
        }
        Value::Undefined
    }

    /// The Mozilla properties every object has (`__proto__`, `__count__`,
    /// `__class__`, `reflect`, a function's `arity`), read when nothing
    /// along the prototype chain has the name.
    fn extra_property(&mut self, o: Obj, key: Key) -> Result<Value, Value> {
        let Key::Atom(a) = key else {
            return Ok(Value::Undefined);
        };
        let names = &self.names;
        Ok(if a == names.proto {
            match self.heap.get(o).proto {
                Some(p) => Value::Object(p),
                None => Value::Null,
            }
        } else if a == names.count {
            let own = self.enumerable_own_keys(o).len();
            Value::Number(own as f64)
        } else if a == names.class {
            str_value(self.heap.get(o).class.name())
        } else if a == names.arity && self.is_callable(&Value::Object(o)) {
            let length = Key::Atom(self.names.length);
            return self.get(o, length);
        } else if a == names.reflect {
            return crate::builtins::reflection(self, o);
        } else {
            Value::Undefined
        })
    }

    /// The enumerable own keys of `o`.
    pub fn enumerable_own_keys(&self, o: Obj) -> Vec<Value> {
        let object = self.heap.get(o);
        let mut out = Vec::new();
        match &object.kind {
            Kind::Array { elems, .. } => {
                for (i, e) in elems.iter().enumerate() {
                    if !matches!(e, Value::Hole) {
                        out.push(self.key_value(Key::Index(i as u32)));
                    }
                }
            }
            Kind::String(s) => {
                out.extend((0..s.units.len()).map(|i| self.key_value(Key::Index(i as u32))));
            }
            _ => {}
        }
        for (k, p) in object.props.iter() {
            if p.flags & DONT_ENUM == 0 {
                out.push(self.key_value(k));
            }
        }
        out
    }

    /// An own property (array elements, string characters and `length`
    /// included).
    pub fn get_own(&self, o: Obj, key: Key) -> Option<Value> {
        let object = self.heap.get(o);
        match (&object.kind, key) {
            (Kind::Array { elems, length, .. }, k) => match k {
                Key::Index(i) if (i as usize) < elems.len() => {
                    return match &elems[i as usize] {
                        Value::Hole => None,
                        v => Some(v.clone()),
                    };
                }
                Key::Atom(a) if a == self.names.length => {
                    return Some(Value::Number(f64::from(*length)));
                }
                _ => {}
            },
            (Kind::String(s), Key::Index(i)) if (i as usize) < s.units.len() => {
                return Some(Value::String(JsString::new(vec![s.units[i as usize]])));
            }
            (Kind::String(s), Key::Atom(a)) if a == self.names.length => {
                return Some(Value::Number(s.units.len() as f64));
            }
            (
                Kind::Arguments {
                    env: Some(env),
                    mapped,
                },
                Key::Index(i),
            ) if mapped.get(i as usize).copied().flatten().is_some()
                && object.props.get(key).is_some() =>
            {
                let slot = mapped[i as usize].unwrap();
                if let Kind::Env { slots, .. } = &self.heap.get(*env).kind {
                    return Some(slots[slot as usize].clone());
                }
            }
            _ => {}
        }
        object.props.get(key).map(|p| p.value.clone())
    }

    pub fn has_property(&self, o: Obj, key: Key) -> bool {
        let mut cur = Some(o);
        while let Some(c) = cur {
            if self.get_own(c, key).is_some() {
                return true;
            }
            cur = self.heap.get(c).proto;
        }
        false
    }

    /// `v[key]` for any value (primitives through their prototypes).
    pub fn get_value(&mut self, v: &Value, key: Key) -> Result<Value, Value> {
        let o = match v {
            Value::Object(o) => *o,
            Value::String(s) => {
                match key {
                    Key::Index(i) if (i as usize) < s.units.len() => {
                        return Ok(Value::String(JsString::new(vec![s.units[i as usize]])));
                    }
                    Key::Atom(a) if a == self.names.length => {
                        return Ok(Value::Number(s.units.len() as f64));
                    }
                    _ => {}
                }
                self.realm.string_proto
            }
            Value::Number(_) => self.realm.number_proto,
            Value::Bool(_) => self.realm.boolean_proto,
            Value::Undefined | Value::Hole | Value::Null => {
                let base = self.primitive_text(v);
                return self.throw_numbered(
                    ErrorKind::Type,
                    21,
                    &format!("{base} is not an object"),
                );
            }
        };
        self.get(o, key)
    }

    /// `o[key] = v`.
    pub fn put(&mut self, o: Obj, key: Key, v: Value) -> Result<(), Value> {
        if key == Key::Atom(self.names.proto) {
            return self.set_proto(o, v);
        }
        if self.accessors
            && let Some(set) = self.setter(o, key)
        {
            if !matches!(set, Value::Undefined) {
                self.call(&set, Value::Object(o), vec![v])?;
            }
            return Ok(());
        }
        if let Some(watchers) = &self.heap.get(o).watchers
            && let Some((_, handler)) = watchers.iter().find(|(k, _)| *k == key)
            && !self.watching.contains(&(o, key))
        {
            // The handler's result is what gets stored; assignments it
            // makes to the same property are not watched again.
            let handler = handler.clone();
            let old = self.get(o, key)?;
            let id = self.key_value(key);
            self.watching.push((o, key));
            let r = self.call(&handler, Value::Object(o), vec![id, old, v]);
            self.watching.pop();
            return self.put_plain(o, key, r?);
        }
        self.put_plain(o, key, v)
    }

    /// `o.__proto__ = v` (an object or null; never a cycle).
    fn set_proto(&mut self, o: Obj, v: Value) -> Result<(), Value> {
        let proto = match v {
            Value::Object(p) => Some(p),
            Value::Null => None,
            _ => return Ok(()),
        };
        let mut cur = proto;
        while let Some(c) = cur {
            if c == o {
                return self.throw(ErrorKind::Type, "cyclic __proto__ value");
            }
            cur = self.heap.get(c).proto;
        }
        if let Some(p) = proto {
            self.heap.get_mut(p).props.watched = true;
        }
        crate::heap::new_shape_epoch();
        self.heap.get_mut(o).proto = proto;
        Ok(())
    }

    fn put_plain(&mut self, o: Obj, key: Key, v: Value) -> Result<(), Value> {
        let length = self.names.length;
        let mut grew = 0;
        let object = self.heap.get_mut(o);
        match (&mut object.kind, key) {
            (
                Kind::Array {
                    elems,
                    length: len,
                    sparse,
                },
                k,
            ) => match k {
                Key::Index(i) => {
                    if !*sparse {
                        let i = i as usize;
                        if i < elems.len() {
                            elems[i] = v;
                        } else if i <= elems.len() + 1024 || i <= elems.len() * 2 {
                            grew = i + 1 - elems.len();
                            elems.resize(i, Value::Hole);
                            elems.push(v);
                        } else {
                            // Far beyond the end: the elements move to the
                            // properties.
                            let moved: Vec<Value> = std::mem::take(elems);
                            *sparse = true;
                            for (j, e) in moved.into_iter().enumerate() {
                                if !matches!(e, Value::Hole) {
                                    object.props.set(Key::Index(j as u32), e, 0);
                                }
                            }
                            object.props.set(Key::Index(i as u32), v, 0);
                        }
                    } else {
                        object.props.set(Key::Index(i), v, 0);
                    }
                    let Kind::Array { length: len, .. } = &mut object.kind else {
                        unreachable!()
                    };
                    if i >= *len {
                        *len = i + 1;
                    }
                    self.heap.grew(grew);
                    return Ok(());
                }
                Key::Atom(a) if a == length => {
                    let n = match &v {
                        Value::Number(n) => *n,
                        _ => f64::NAN,
                    };
                    let n = if n.is_nan() { self.to_number(&v)? } else { n };
                    let new = to_uint32(n);
                    if f64::from(new) != n {
                        return self.throw(ErrorKind::Range, "Bad argument length");
                    }
                    self.set_array_length(o, new);
                    return Ok(());
                }
                _ => {
                    let _ = len;
                }
            },
            (
                Kind::Arguments {
                    env: Some(env),
                    mapped,
                },
                Key::Index(i),
            ) if mapped.get(i as usize).copied().flatten().is_some() => {
                let slot = mapped[i as usize].unwrap();
                let env = *env;
                object.props.set(key, v.clone(), 0);
                if let Kind::Env { slots, .. } = &mut self.heap.get_mut(env).kind {
                    slots[slot as usize] = v;
                }
                return Ok(());
            }
            (Kind::String(s), Key::Atom(a)) if a == length => {
                let _ = s;
                return Ok(());
            }
            _ => {}
        }
        // Read-only own or inherited properties are not written (ES3).
        if let Some(p) = self.heap.get_mut(o).props.get_mut(key) {
            if p.flags & READ_ONLY == 0 {
                p.value = v;
            }
            return Ok(());
        }
        let mut proto = self.heap.get(o).proto;
        while let Some(p) = proto {
            if let Some(prop) = self.heap.get(p).props.get(key)
                && prop.flags & READ_ONLY != 0
            {
                return Ok(());
            }
            proto = self.heap.get(p).proto;
        }
        self.heap.get_mut(o).props.set(key, v, 0);
        Ok(())
    }

    pub fn set_array_length(&mut self, o: Obj, new: u32) {
        let Kind::Array {
            elems,
            length,
            sparse,
        } = &mut self.heap.get_mut(o).kind
        else {
            return;
        };
        if (new as usize) < elems.len() {
            elems.truncate(new as usize);
        }
        let shrink = new < *length && *sparse;
        *length = new;
        if shrink {
            let object = self.heap.get_mut(o);
            let gone: Vec<Key> = object
                .props
                .iter()
                .filter_map(|(k, _)| matches!(k, Key::Index(i) if i >= new).then_some(k))
                .collect();
            for k in gone {
                object.props.remove(k);
            }
        }
    }

    /// `v[key] = value` for any value (writes to primitives are dropped).
    pub fn put_value(&mut self, v: &Value, key: Key, value: Value) -> Result<(), Value> {
        match v {
            Value::Object(o) => self.put(*o, key, value),
            Value::Undefined | Value::Hole | Value::Null => {
                let base = self.primitive_text(v);
                self.throw_numbered(ErrorKind::Type, 21, &format!("{base} is not an object"))
            }
            _ => Ok(()),
        }
    }

    pub fn delete(&mut self, o: Obj, key: Key) -> bool {
        let object = self.heap.get_mut(o);
        if let (Kind::Array { elems, .. }, Key::Index(i)) = (&mut object.kind, key)
            && (i as usize) < elems.len()
        {
            elems[i as usize] = Value::Hole;
            return true;
        }
        match object.props.get(key) {
            Some(p) if p.flags & DONT_DELETE != 0 => false,
            Some(_) => {
                object.props.remove(key);
                true
            }
            None => true,
        }
    }

    /// The enumerable keys of `o` and its prototypes, own first, once each.
    pub fn enumerable_keys(&self, o: Obj) -> Vec<Value> {
        let mut seen: Vec<Key> = Vec::new();
        let mut out = Vec::new();
        let mut cur = Some(o);
        while let Some(c) = cur {
            let object = self.heap.get(c);
            let mut own: Vec<(Key, bool)> = Vec::new();
            match &object.kind {
                Kind::Array { elems, .. } => {
                    for (i, e) in elems.iter().enumerate() {
                        if !matches!(e, Value::Hole) {
                            own.push((Key::Index(i as u32), true));
                        }
                    }
                }
                Kind::String(s) => {
                    for i in 0..s.units.len() {
                        own.push((Key::Index(i as u32), true));
                    }
                }
                _ => {}
            }
            for (k, p) in object.props.iter() {
                own.push((k, p.flags & DONT_ENUM == 0));
            }
            for (k, enumerable) in own {
                if !seen.contains(&k) {
                    seen.push(k);
                    if enumerable {
                        out.push(self.key_value(k));
                    }
                }
            }
            cur = object.proto;
        }
        out
    }

    // ------------------------------------------------------------ operators

    pub fn add(&mut self, a: &Value, b: &Value) -> Result<Value, Value> {
        if let (Value::Number(x), Value::Number(y)) = (a, b) {
            return Ok(Value::Number(x + y));
        }
        let pa = self.to_primitive(a, self.is_date(a))?;
        let pb = self.to_primitive(b, self.is_date(b))?;
        if matches!(pa, Value::String(_)) || matches!(pb, Value::String(_)) {
            let sa = self.to_str(&pa)?;
            let sb = self.to_str(&pb)?;
            self.room(2 * (sa.units.len() + sb.units.len()))?;
            let mut units = Vec::with_capacity(sa.units.len() + sb.units.len());
            units.extend_from_slice(&sa.units);
            units.extend_from_slice(&sb.units);
            return Ok(Value::String(JsString::new(units)));
        }
        Ok(Value::Number(self.to_number(&pa)? + self.to_number(&pb)?))
    }

    pub fn strict_equals(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Undefined | Value::Hole, Value::Undefined | Value::Hole) => true,
            (Value::Null, Value::Null) => true,
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Number(x), Value::Number(y)) => x == y,
            (Value::String(x), Value::String(y)) => x.units == y.units,
            (Value::Object(x), Value::Object(y)) => x == y,
            _ => false,
        }
    }

    pub fn loose_equals(&mut self, a: &Value, b: &Value) -> Result<bool, Value> {
        use Value::*;
        Ok(match (a, b) {
            (Undefined | Hole | Null, Undefined | Hole | Null) => true,
            (Undefined | Hole | Null, _) | (_, Undefined | Hole | Null) => false,
            (Number(x), String(_)) => *x == self.to_number(b)?,
            (String(_), Number(y)) => self.to_number(a)? == *y,
            (Bool(_), _) => {
                let n = Number(self.to_number(a)?);
                self.loose_equals(&n, b)?
            }
            (_, Bool(_)) => {
                let n = Number(self.to_number(b)?);
                self.loose_equals(a, &n)?
            }
            (Object(_), Number(_) | String(_)) => {
                let p = self.to_primitive(a, self.is_date(a))?;
                self.loose_equals(&p, b)?
            }
            (Number(_) | String(_), Object(_)) => {
                let p = self.to_primitive(b, self.is_date(b))?;
                self.loose_equals(a, &p)?
            }
            _ => self.strict_equals(a, b),
        })
    }

    /// `a < b` (None when either is NaN).
    fn less(&mut self, a: &Value, b: &Value) -> Result<Option<bool>, Value> {
        let pa = self.to_primitive(a, false)?;
        let pb = self.to_primitive(b, false)?;
        if let (Value::String(x), Value::String(y)) = (&pa, &pb) {
            return Ok(Some(x.units < y.units));
        }
        let (x, y) = (self.to_number(&pa)?, self.to_number(&pb)?);
        Ok(if x.is_nan() || y.is_nan() {
            None
        } else {
            Some(x < y)
        })
    }

    pub fn instance_of(&mut self, v: &Value, f: &Value) -> Result<bool, Value> {
        if !self.is_callable(f) {
            return self.throw(ErrorKind::Type, "instanceof needs a function");
        }
        let Value::Object(mut o) = v.clone() else {
            return Ok(false);
        };
        let proto = self.get_value(f, Key::Atom(self.names.prototype))?;
        let Value::Object(proto) = proto else {
            return self.throw(ErrorKind::Type, "the function has no prototype object");
        };
        while let Some(p) = self.heap.get(o).proto {
            if p == proto {
                return Ok(true);
            }
            o = p;
        }
        Ok(false)
    }

    /// An operator method of either operand (ExtendScript's operator
    /// overloading): the left one's with `(right, false)`, else the right
    /// one's with `(left, true)`; `>` and `>=` swap into `<` and `<=`, `!=`
    /// and `!==` negate `==` and `===`.
    fn overloaded(&mut self, op: BinaryOp, a: &Value, b: &Value) -> Result<Option<Value>, Value> {
        use BinaryOp::*;
        let (i, a, b, negate) = match op {
            Add => (0, a, b, false),
            Sub => (1, a, b, false),
            Mul => (2, a, b, false),
            Div => (3, a, b, false),
            Mod => (4, a, b, false),
            BitXor => (5, a, b, false),
            Shl => (6, a, b, false),
            Shr => (7, a, b, false),
            UShr => (8, a, b, false),
            BitAnd => (9, a, b, false),
            BitOr => (10, a, b, false),
            Eq => (11, a, b, false),
            Ne => (11, a, b, true),
            StrictEq => (12, a, b, false),
            StrictNe => (12, a, b, true),
            Lt => (13, a, b, false),
            Gt => (13, b, a, false),
            Le => (14, a, b, false),
            Ge => (14, b, a, false),
            _ => return Ok(None),
        };
        let name = Key::Atom(self.names.operators[i]);
        for (object, other, reversed) in [(a, b, false), (b, a, true)] {
            if let Value::Object(o) = object {
                let f = self.get(*o, name)?;
                if self.is_callable(&f) {
                    let args = vec![other.clone(), Value::Bool(reversed)];
                    let r = self.call(&f, object.clone(), args)?;
                    return Ok(Some(if negate {
                        Value::Bool(!self.to_boolean(&r))
                    } else {
                        r
                    }));
                }
            }
        }
        Ok(None)
    }

    fn binary(&mut self, op: BinaryOp, a: &Value, b: &Value) -> Result<Value, Value> {
        use BinaryOp::*;
        if (matches!(a, Value::Object(_)) || matches!(b, Value::Object(_)))
            && let Some(r) = self.overloaded(op, a, b)?
        {
            return Ok(r);
        }
        if let (Value::Number(x), Value::Number(y)) = (a, b) {
            let (x, y) = (*x, *y);
            let n = match op {
                Add => x + y,
                Sub => x - y,
                Mul => x * y,
                Div => x / y,
                Mod => x % y,
                Lt => return Ok(Value::Bool(x < y)),
                Le => return Ok(Value::Bool(x <= y)),
                Gt => return Ok(Value::Bool(x > y)),
                Ge => return Ok(Value::Bool(x >= y)),
                Eq | StrictEq => return Ok(Value::Bool(x == y)),
                Ne | StrictNe => return Ok(Value::Bool(x != y)),
                _ => f64::NAN,
            };
            if !n.is_nan() || matches!(op, Add | Sub | Mul | Div | Mod) {
                return Ok(Value::Number(n));
            }
        }
        Ok(match op {
            Add => self.add(a, b)?,
            Sub | Mul | Div | Mod => {
                let (x, y) = (self.to_number(a)?, self.to_number(b)?);
                Value::Number(match op {
                    Sub => x - y,
                    Mul => x * y,
                    Div => x / y,
                    _ => x % y,
                })
            }
            Shl => {
                let (x, y) = (self.to_int32(a)?, self.to_uint32(b)?);
                Value::Number(f64::from(x.wrapping_shl(y & 31)))
            }
            Shr => {
                let (x, y) = (self.to_int32(a)?, self.to_uint32(b)?);
                Value::Number(f64::from(x >> (y & 31)))
            }
            UShr => {
                let (x, y) = (self.to_uint32(a)?, self.to_uint32(b)?);
                Value::Number(f64::from(x >> (y & 31)))
            }
            BitAnd | BitOr | BitXor => {
                let (x, y) = (self.to_int32(a)?, self.to_int32(b)?);
                Value::Number(f64::from(match op {
                    BitAnd => x & y,
                    BitOr => x | y,
                    _ => x ^ y,
                }))
            }
            Eq => Value::Bool(self.loose_equals(a, b)?),
            Ne => Value::Bool(!self.loose_equals(a, b)?),
            StrictEq => Value::Bool(self.strict_equals(a, b)),
            StrictNe => Value::Bool(!self.strict_equals(a, b)),
            Lt => Value::Bool(self.less(a, b)? == Some(true)),
            Gt => Value::Bool(self.less(b, a)? == Some(true)),
            Le => Value::Bool(self.less(b, a)? == Some(false)),
            Ge => Value::Bool(self.less(a, b)? == Some(false)),
            In => {
                let Value::Object(o) = b else {
                    return self.throw(ErrorKind::Type, "in needs an object");
                };
                let key = self.to_key(a)?;
                Value::Bool(self.has_property(*o, key))
            }
            Instanceof => Value::Bool(self.instance_of(a, b)?),
        })
    }

    fn unary(&mut self, op: UnaryOp, v: &Value) -> Result<Value, Value> {
        // Operator methods: unary `-` and `~` are called without arguments.
        if let (Value::Object(o), UnaryOp::Neg | UnaryOp::BitNot) = (v, op) {
            let i = if op == UnaryOp::Neg { 1 } else { 15 };
            let f = self.get(*o, Key::Atom(self.names.operators[i]))?;
            if self.is_callable(&f) {
                return self.call(&f, v.clone(), Vec::new());
            }
        }
        Ok(match op {
            UnaryOp::Neg => Value::Number(-self.to_number(v)?),
            UnaryOp::Plus => Value::Number(self.to_number(v)?),
            UnaryOp::Not => Value::Bool(!self.to_boolean(v)),
            UnaryOp::BitNot => Value::Number(f64::from(!self.to_int32(v)?)),
            UnaryOp::Typeof => str_value(self.type_of(v)),
            UnaryOp::Void => Value::Undefined,
            UnaryOp::Delete => Value::Bool(true),
        })
    }

    // ------------------------------------------------------------ scopes

    /// The scope chain node holding `name`, or `None` for the global object.
    fn find_name(&self, mut scope: Option<Obj>, name: Atom) -> Option<NameRef> {
        while let Some(s) = scope {
            match &self.heap.get(s).kind {
                Kind::Env { names, parent, .. } => {
                    if let Some(i) = names.iter().position(|n| *n == name) {
                        return Some(NameRef::Env(s, i));
                    }
                    scope = *parent;
                }
                Kind::Scope { object, parent } => {
                    if self.has_property(*object, Key::Atom(name)) {
                        return Some(NameRef::Object(*object));
                    }
                    scope = *parent;
                }
                _ => return None,
            }
        }
        None
    }

    fn get_name(&mut self, scope: Option<Obj>, name: Atom, typeof_: bool) -> Result<Value, Value> {
        match self.find_name(scope, name) {
            Some(NameRef::Object(o)) => self.get(o, Key::Atom(name)),
            Some(NameRef::Env(e, i)) => {
                let Kind::Env { slots, .. } = &self.heap.get(e).kind else {
                    unreachable!()
                };
                Ok(slots[i].clone())
            }
            None => {
                let g = self.realm.global;
                if self.has_property(g, Key::Atom(name)) {
                    self.get(g, Key::Atom(name))
                } else if typeof_ {
                    Ok(Value::Undefined)
                } else {
                    let n = self.atoms.name(name).to_rust();
                    self.throw_numbered(ErrorKind::Reference, 2, &format!("{n} is undefined"))
                }
            }
        }
    }

    fn set_name(&mut self, scope: Option<Obj>, name: Atom, v: Value) -> Result<(), Value> {
        match self.find_name(scope, name) {
            Some(NameRef::Object(o)) => self.put(o, Key::Atom(name), v),
            Some(NameRef::Env(e, i)) => {
                let Kind::Env { slots, .. } = &mut self.heap.get_mut(e).kind else {
                    unreachable!()
                };
                slots[i] = v;
                Ok(())
            }
            None => {
                let g = self.realm.global;
                self.put(g, Key::Atom(name), v)
            }
        }
    }

    fn env_at(&self, scope: Option<Obj>, depth: u16) -> Obj {
        let mut s = scope.expect("environment");
        let mut d = depth;
        loop {
            match &self.heap.get(s).kind {
                Kind::Env { parent, .. } => {
                    if d == 0 {
                        return s;
                    }
                    d -= 1;
                    s = parent.expect("environment");
                }
                Kind::Scope { parent, .. } => s = parent.expect("environment"),
                _ => unreachable!("scope chain"),
            }
        }
    }

    // ------------------------------------------------------------ running

    /// Runs compiled script code with the global object as `this`.
    pub fn run_script(&mut self, code: Rc<Code>) -> Result<Value, Value> {
        let global = self.realm.global;
        self.enter(
            code,
            None,
            Value::Object(global),
            Args::Values(&[]),
            None,
            global,
            false,
            None,
            true,
        )?;
        self.run()
    }

    /// Calls `f` from Rust (or a native function).
    pub fn call(&mut self, f: &Value, this: Value, args: Vec<Value>) -> Result<Value, Value> {
        let Value::Object(o) = f else {
            return self.not_callable(f, None);
        };
        let o = *o;
        match &self.heap.get(o).kind {
            Kind::Native { f, .. } => {
                let f = *f;
                f(
                    self,
                    &NativeCall {
                        this,
                        args,
                        construct: false,
                        callee: o,
                    },
                )
            }
            Kind::RegExp(_) => crate::builtins::regexp_exec(
                self,
                &NativeCall {
                    this: Value::Object(o),
                    args,
                    construct: false,
                    callee: o,
                },
            ),
            Kind::Closure { .. } => {
                if self.reentry >= MAX_REENTRY {
                    return self.throw(ErrorKind::Internal, "Stack overrun");
                }
                self.reentry += 1;
                let r = self
                    .enter_closure(o, this, Args::Values(&args), false, None, true)
                    .and_then(|()| self.run());
                self.reentry -= 1;
                r
            }
            _ => self.not_callable(f, None),
        }
    }

    /// `new f(args)` from Rust.
    pub fn construct(&mut self, f: &Value, args: Vec<Value>) -> Result<Value, Value> {
        let Value::Object(o) = f else {
            return self.not_constructor(f, None);
        };
        let o = *o;
        match &self.heap.get(o).kind {
            Kind::Native {
                f: native,
                constructor,
            } => {
                if !constructor {
                    return self.not_constructor(f, None);
                }
                let f = *native;
                f(
                    self,
                    &NativeCall {
                        this: Value::Undefined,
                        args,
                        construct: true,
                        callee: o,
                    },
                )
            }
            Kind::Closure { .. } => {
                let this = self.new_instance(o)?;
                self.reentry += 1;
                let r = self
                    .enter_closure(
                        o,
                        Value::Object(this),
                        Args::Values(&args),
                        true,
                        None,
                        true,
                    )
                    .and_then(|()| self.run());
                self.reentry -= 1;
                r
            }
            _ => self.not_constructor(f, None),
        }
    }

    /// The object `new f` starts with (its prototype `f.prototype`).
    fn new_instance(&mut self, f: Obj) -> Result<Obj, Value> {
        let p = self.get(f, Key::Atom(self.names.prototype))?;
        let proto = match p {
            Value::Object(p) => p,
            _ => self.realm.object_proto,
        };
        Ok(self
            .heap
            .alloc(Object::new(Some(proto), Class::Object, Kind::Ordinary)))
    }

    fn enter_closure(
        &mut self,
        f: Obj,
        this: Value,
        args: Args<'_>,
        construct: bool,
        dst: Option<usize>,
        entry: bool,
    ) -> Result<(), Value> {
        let Kind::Closure { code, env } = &self.heap.get(f).kind else {
            unreachable!("a closure");
        };
        let (code, env) = (code.clone(), *env);
        // `this` of a plain call is the global object; primitives box.
        let this = match this {
            Value::Undefined | Value::Null | Value::Hole => Value::Object(self.realm.global),
            Value::Object(_) => this,
            other => Value::Object(self.to_object(&other)?),
        };
        if code.plain && !entry {
            return self.enter_plain(code, env, f, this, args, construct, dst);
        }
        let global = self.realm.global;
        self.enter(
            code,
            env,
            this,
            args,
            Some(f),
            global,
            construct,
            dst,
            entry,
        )
    }

    /// [`Vm::enter`] for [`Code::plain`] code: its registers filled, nothing
    /// else to make.
    #[allow(clippy::too_many_arguments)]
    fn enter_plain(
        &mut self,
        code: Rc<Code>,
        env: Option<Obj>,
        callee: Obj,
        this: Value,
        args: Args<'_>,
        construct: bool,
        dst: Option<usize>,
    ) -> Result<(), Value> {
        if self.frames.len() >= MAX_FRAMES {
            return self.throw(ErrorKind::Internal, "Stack overrun");
        }
        let at = self.top;
        self.frame_registers(&code);
        for &(r, n) in &code.consts {
            self.stack[at + r as usize] = Value::Number(n);
        }
        for (i, slot) in code.params.iter().take(args.len()).enumerate() {
            if let Slot::Reg(r) = *slot
                && r != u16::MAX
            {
                let v = args.get(&self.stack, i);
                self.stack[at + r as usize] = v;
            }
        }
        if let Some(Slot::Reg(r)) = code.callee {
            self.stack[at + r as usize] = Value::Object(callee);
        }
        if let Some(top) = self.frames.last_mut() {
            top.pc = self.pc as u32;
        }
        self.pc = 0;
        let variables = self.realm.global;
        self.frames.push(Frame {
            code,
            pc: 0,
            base: at as u32,
            this,
            scope: env,
            callee: Some(callee),
            variables,
            construct,
            dst: dst.map(|d| d as u32),
            entry: false,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn enter(
        &mut self,
        code: Rc<Code>,
        env: Option<Obj>,
        this: Value,
        args: Args<'_>,
        callee: Option<Obj>,
        variables: Obj,
        construct: bool,
        dst: Option<usize>,
        entry: bool,
    ) -> Result<(), Value> {
        if self.frames.len() >= MAX_FRAMES {
            return self.throw(ErrorKind::Internal, "Stack overrun");
        }
        let base = self.top;
        self.push_registers(code.registers as usize);
        for &(r, n) in &code.consts {
            self.stack[base + r as usize] = Value::Number(n);
        }
        let mut scope = env;
        let mut variables = variables;
        let mut own_env = None;
        if code.dynamic {
            let activation = self
                .heap
                .alloc(Object::new(None, Class::Object, Kind::Ordinary));
            for a in &code.vars {
                self.heap.get_mut(activation).props.set(
                    Key::Atom(*a),
                    Value::Undefined,
                    DONT_DELETE,
                );
            }
            scope = Some(self.heap.alloc(Object::new(
                None,
                Class::Object,
                Kind::Scope {
                    object: activation,
                    parent: env,
                },
            )));
            variables = activation;
        } else if !code.env_names.is_empty() {
            let e = self.heap.alloc(Object::new(
                None,
                Class::Object,
                Kind::Env {
                    slots: vec![Value::Undefined; code.env_names.len()],
                    names: code.env_names.clone(),
                    parent: env,
                },
            ));
            own_env = Some(e);
            scope = Some(e);
        }
        if code.is_script {
            for a in &code.vars {
                if self.get_own(variables, Key::Atom(*a)).is_none() {
                    self.heap.get_mut(variables).props.set(
                        Key::Atom(*a),
                        Value::Undefined,
                        DONT_DELETE,
                    );
                }
            }
        }
        let frame = Frame {
            code: code.clone(),
            pc: 0,
            base: base as u32,
            this,
            scope,
            callee,
            variables,
            construct,
            dst: dst.map(|d| d as u32),
            entry,
        };
        if let Some(top) = self.frames.last_mut() {
            top.pc = self.pc as u32;
        }
        self.pc = 0;
        self.frames.push(frame);
        for (i, slot) in code.params.iter().enumerate() {
            let v = args.get(&self.stack, i);
            match *slot {
                Slot::Reg(u16::MAX) => {}
                Slot::Reg(r) => self.stack[base + r as usize] = v,
                slot => self.store(slot, v)?,
            }
        }
        if let (Some(slot), Some(callee)) = (code.callee, callee) {
            self.store(slot, Value::Object(callee))?;
        }
        if let Some(slot) = code.arguments {
            let mapped = code
                .params
                .iter()
                .take(args.len())
                .map(|s| match s {
                    Slot::Env { index, .. } => Some(u32::from(*index)),
                    _ => None,
                })
                .collect();
            let proto = self.realm.object_proto;
            let a = self.heap.alloc(Object::new(
                Some(proto),
                Class::Arguments,
                Kind::Arguments {
                    env: own_env,
                    mapped,
                },
            ));
            let (l, c) = (self.names.length, self.names.callee);
            let values: Vec<Value> = (0..args.len()).map(|i| args.get(&self.stack, i)).collect();
            let object = self.heap.get_mut(a);
            for (i, v) in values.into_iter().enumerate() {
                object.props.set(Key::Index(i as u32), v, DONT_ENUM);
            }
            object
                .props
                .set(Key::Atom(l), Value::Number(args.len() as f64), DONT_ENUM);
            if let Some(f) = callee {
                object.props.set(Key::Atom(c), Value::Object(f), DONT_ENUM);
            }
            self.store(slot, Value::Object(a))?;
        }
        for (index, slot) in code.declared.clone() {
            let f = self.closure(&code, index, scope);
            self.store(slot, Value::Object(f))?;
        }
        Ok(())
    }

    /// Function `index` of `code`, closing over `scope`.
    fn closure(&mut self, code: &Code, index: u32, scope: Option<Obj>) -> Obj {
        self.function_object(code.functions[index as usize].clone(), scope)
    }

    /// A function object running `fcode` in `scope`.
    pub fn function_object(&mut self, fcode: Rc<Code>, scope: Option<Obj>) -> Obj {
        let host = fcode.host;
        let params = fcode.param_count;
        let name = fcode
            .name
            .map(|a| Value::String(self.atoms.name(a).clone()));
        let fproto = self.realm.function_proto;
        let f = self.heap.alloc(Object::new(
            Some(fproto),
            Class::Function,
            Kind::Closure {
                code: fcode,
                env: scope,
            },
        ));
        let prototype = self.new_object();
        let (ctor, proto, len, n) = (
            self.names.constructor,
            self.names.prototype,
            self.names.length,
            self.names.name,
        );
        self.heap
            .get_mut(prototype)
            .props
            .set(Key::Atom(ctor), Value::Object(f), DONT_ENUM);
        // ES3 functions keep their name and length; host code (written
        // for ES2015, as QuickJS runs it) may delete them.
        let fixed = if host {
            READ_ONLY | DONT_ENUM
        } else {
            READ_ONLY | DONT_ENUM | DONT_DELETE
        };
        let object = self.heap.get_mut(f);
        object
            .props
            .set(Key::Atom(proto), Value::Object(prototype), DONT_DELETE);
        object
            .props
            .set(Key::Atom(len), Value::Number(f64::from(params)), fixed);
        object
            .props
            .set(Key::Atom(n), name.unwrap_or_else(|| str_value("")), fixed);
        f
    }

    /// Writes a variable of the current frame.
    fn store(&mut self, slot: Slot, v: Value) -> Result<(), Value> {
        let frame = self.frames.last().expect("frame");
        match slot {
            Slot::Reg(r) => {
                let i = frame.base as usize + r as usize;
                self.stack[i] = v;
            }
            Slot::Env { depth, index } => {
                let e = self.env_at(frame.scope, depth);
                if let Kind::Env { slots, .. } = &mut self.heap.get_mut(e).kind {
                    slots[index as usize] = v;
                }
            }
            Slot::Global(a) => {
                let g = self.realm.global;
                self.put(g, Key::Atom(a), v)?;
            }
            Slot::Dynamic(a) => {
                let variables = frame.variables;
                self.heap
                    .get_mut(variables)
                    .props
                    .set(Key::Atom(a), v, DONT_DELETE);
            }
        }
        Ok(())
    }

    /// Whether to stop: interrupted from outside, or past the deadline.
    fn interrupted(&mut self) -> bool {
        self.ticks = self.ticks.wrapping_add(1);
        if !self.ticks.is_multiple_of(1024) {
            return false;
        }
        // (Strings go when nobody has them any more; objects have some, too.)
        self.heap.names = self.atoms.bytes();
        self.heap.requested |= self.heap.may_be_full();
        let stops = self.stops();
        if stops {
            // Until it has stopped: host code may catch the error on its way.
            self.ticks = self.ticks.wrapping_sub(1);
        }
        stops
    }

    /// Whether the script is to stop here: the host asked it to
    /// ([`Vm::interrupt`]), or its time is up. The host's own code, once it
    /// caught that ([`Vm::halt`]), goes on.
    pub fn stops(&self) -> bool {
        let asked = self.interrupt.load(Ordering::Relaxed)
            || self.deadline.is_some_and(|d| Instant::now() >= d);
        asked && !(self.halted && self.frames.last().is_some_and(|f| f.code.host))
    }

    /// Stops the script: unlike what it throws itself, no `catch` or `finally`
    /// of its own takes this (`while (true) try { … } catch (e) {}` ends).
    /// The host's code may, to go on with the script's window.
    pub fn halt<T>(&mut self) -> Result<T, Value> {
        self.halted = true;
        self.throw(ErrorKind::Internal, "Execution halted")
    }

    /// Whether the script was stopped ([`Vm::halt`]) since it began.
    pub fn is_halted(&self) -> bool {
        self.halted
    }

    /// A new run, or a new event of a running script: it may take until
    /// `deadline`.
    pub fn begin(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
        self.halted = false;
    }

    /// Where objects may be collected: nothing but the script's own
    /// registers holds one.
    #[inline(always)]
    fn safe_point(&mut self) -> Result<(), Value> {
        if self.heap.wants_gc() {
            return self.tidy();
        }
        Ok(())
    }

    #[cold]
    fn tidy(&mut self) -> Result<(), Value> {
        // (In a function that native code called: it may hold others.)
        if self.reentry == 0 {
            self.collect();
            if self.heap.is_full() {
                return self.out_of_memory();
            }
        } else if self.heap.may_be_full() {
            return self.out_of_memory();
        }
        Ok(())
    }

    fn out_of_memory<T>(&mut self) -> Result<T, Value> {
        self.throw(ErrorKind::Internal, "Out of memory")
    }

    /// Before a string or list of `bytes` is made at once.
    pub(crate) fn room(&mut self, bytes: usize) -> Result<(), Value> {
        if bytes > self.heap.most / 4 {
            return self.out_of_memory();
        }
        Ok(())
    }

    /// `bytes` more of what the host is given of the script's: a copy, counted
    /// like what the script has itself. (The host's own code sets it back.)
    pub fn lend(&mut self, bytes: usize) -> Result<(), Value> {
        self.goes_on()?;
        self.heap.lent = self.heap.lent.saturating_add(bytes);
        self.room(self.heap.lent)?;
        if self.heap.is_full() {
            return self.out_of_memory();
        }
        Ok(())
    }

    /// Bytes lent, set to `bytes` ([`Vm::lend`]).
    pub fn set_lent(&mut self, bytes: usize) -> usize {
        std::mem::replace(&mut self.heap.lent, bytes)
    }

    /// In a long run of native code: whether to go on.
    pub(crate) fn goes_on(&mut self) -> Result<(), Value> {
        if self.interrupted() {
            return self.halt();
        }
        Ok(())
    }

    /// Collects unreachable objects now.
    pub fn collect(&mut self) {
        let mut roots: Vec<Obj> = vec![
            self.realm.global,
            self.realm.object_proto,
            self.realm.function_proto,
            self.realm.array_proto,
            self.realm.string_proto,
            self.realm.number_proto,
            self.realm.boolean_proto,
            self.realm.eval,
            self.realm.regexp_proto,
            self.realm.regexp_ctor,
            self.realm.date_proto,
            self.realm.object_to_source,
            self.realm.dollar,
            self.realm.function_call,
            self.realm.unit_value_ctor,
            self.realm.unit_value_proto,
        ];
        roots.extend(self.host_lib.values().filter_map(Value::as_object));
        roots.extend(self.realm.error_protos);
        for v in &self.stack[..self.top] {
            if let Value::Object(o) = v {
                roots.push(*o);
            }
        }
        for f in &self.frames {
            if let Value::Object(o) = &f.this {
                roots.push(*o);
            }
            roots.extend(f.scope.iter().chain(&f.callee).copied());
            roots.push(f.variables);
        }
        self.heap.collect(roots.into_iter());
    }

    /// The interpreter loop: runs until the entry frame returns.
    fn run(&mut self) -> Result<Value, Value> {
        loop {
            match self.step() {
                Ok(Some(v)) => return Ok(v),
                Ok(None) => {}
                Err(exception) => {
                    self.throw_line = self.current_line();
                    if let Some(v) = self.unwind(exception)? {
                        return Ok(v);
                    }
                }
            }
        }
    }

    /// Finds a handler for `exception` from the innermost frame out to the
    /// entry frame; `Err` when none takes it. A script that is stopped has
    /// none ([`Vm::halt`]).
    fn unwind(&mut self, exception: Value) -> Result<Option<Value>, Value> {
        loop {
            let frame = self.frames.last_mut().expect("frame");
            let pc = self.pc.saturating_sub(1) as u32;
            let handler = frame
                .code
                .handlers
                .iter()
                // Inner handlers come after the ones around them.
                .rev()
                .find(|h| h.ranges.iter().any(|(s, e)| *s <= pc && pc < *e))
                .filter(|_| !self.halted || frame.code.host)
                .cloned();
            if let Some(h) = handler {
                let base = frame.base as usize;
                self.pc = h.target as usize;
                let scope = self.stack[base + h.scope as usize].as_object();
                self.frames.last_mut().unwrap().scope = scope;
                self.stack[base + h.reg as usize] = exception;
                return Ok(None);
            }
            let frame = self.frames.pop().expect("frame");
            self.top = frame.base as usize;
            self.resume_caller();
            if frame.entry {
                return Err(exception);
            }
        }
    }

    /// A global variable, found through an instruction's inline `cache`;
    /// undefined when missing if `missing_ok`.
    fn get_global(&mut self, cache: &Cell<u32>, a: Atom, missing_ok: bool) -> Result<Value, Value> {
        let key = Key::Atom(a);
        let props = &mut self.heap.get_mut(self.realm.global).props;
        if let Some(p) = props.at(cache.get() as usize, key) {
            return Ok(p.value.clone());
        }
        if let Some(i) = props.find(key) {
            cache.set(i as u32);
            return Ok(props.at(i, key).unwrap().value.clone());
        }
        self.get_name(None, a, missing_ok)
    }

    /// The global `a`'s string to change in place: when it is a writable
    /// string property nothing else holds.
    fn global_string_mut(&mut self, cache: &Cell<u32>, a: Atom) -> Option<&mut JsString> {
        let key = Key::Atom(a);
        let props = &mut self.heap.get_mut(self.realm.global).props;
        let i = match props.at(cache.get() as usize, key) {
            Some(_) => cache.get() as usize,
            None => props.find(key)?,
        };
        let p = props.at(i, key)?;
        if p.flags & (READ_ONLY | ACCESSOR) != 0 {
            return None;
        }
        match &mut p.value {
            Value::String(s) => Rc::get_mut(s),
            _ => None,
        }
    }

    fn set_global(&mut self, cache: &Cell<u32>, a: Atom, v: Value) -> Result<(), Value> {
        let g = self.realm.global;
        let key = Key::Atom(a);
        let props = &mut self.heap.get_mut(g).props;
        let i = match props.at(cache.get() as usize, key) {
            Some(_) => cache.get() as usize,
            None => match props.find(key) {
                Some(i) => {
                    cache.set(i as u32);
                    i
                }
                None => return self.put(g, key, v),
            },
        };
        let p = props.at(i, key).unwrap();
        if p.flags & READ_ONLY == 0 {
            p.value = v;
        }
        Ok(())
    }

    /// Runs one instruction; `Some` when the entry frame returned.
    fn step(&mut self) -> Result<Option<Value>, Value> {
        // The top frame's code, borrowed from the frame: the frame keeps its
        // `Rc` while its ops run, and a return switches to the caller's code
        // before this one is used again.
        let current = |vm: &Self| {
            let frame = vm.frames.last().expect("frame");
            // SAFETY: see above.
            (unsafe { &*Rc::as_ptr(&frame.code) }, frame.base as usize)
        };
        let (mut code, mut base): (&Code, usize) = current(self);
        let mut pc = self.pc;
        // Calls and returns between script functions switch frames here,
        // without leaving the loop.
        macro_rules! switch_frame {
            () => {{
                (code, base) = current(self);
                pc = self.pc;
            }};
        }
        macro_rules! reg {
            ($r:expr) => {
                self.stack[base + $r as usize]
            };
        }
        // Backward jumps are where loops can be interrupted and collect.
        macro_rules! jump {
            ($t:expr) => {{
                let t = $t as usize;
                if t < pc {
                    if self.interrupted() {
                        return self.halt();
                    }
                    if self.heap.wants_gc() {
                        if self.reentry == 0 {
                            self.pc = t;
                        }
                        self.tidy()?;
                        if self.reentry == 0 {
                            return Ok(None);
                        }
                    }
                }
                pc = t;
            }};
        }
        // A batch of instructions without leaving this function.
        loop {
            let op = code.ops[pc];
            pc += 1;
            self.pc = pc;
            match op {
                Op::Undefined(r) => reg!(r) = Value::Undefined,
                Op::Null(r) => reg!(r) = Value::Null,
                Op::Bool(r, b) => reg!(r) = Value::Bool(b),
                Op::Number(r, n) => reg!(r) = Value::Number(n),
                Op::String(r, i) => reg!(r) = Value::String(code.strings[i as usize].clone()),
                Op::This(r) => reg!(r) = self.frames.last().unwrap().this.clone(),
                Op::Move(d, s) => reg!(d) = reg!(s).clone(),
                Op::GetEnv(r, depth, index) => {
                    let e = self.env_at(self.frames.last().unwrap().scope, depth);
                    let Kind::Env { slots, .. } = &self.heap.get(e).kind else {
                        unreachable!()
                    };
                    reg!(r) = slots[index as usize].clone();
                }
                Op::SetEnv(depth, index, r) => {
                    let v = reg!(r).clone();
                    self.store(Slot::Env { depth, index }, v)?;
                }
                Op::GetGlobal(r, a) => reg!(r) = self.get_global(&code.cache[pc - 1], a, false)?,
                Op::GetGlobalHost(r, a) => {
                    reg!(r) = match self.get_global(&code.cache[pc - 1], a, true)? {
                        Value::Undefined => match self.host_lib.globals.get(&a) {
                            Some(v) => v.clone(),
                            None => self.get_global(&code.cache[pc - 1], a, false)?,
                        },
                        v => v,
                    };
                }
                Op::GetPropHost(d, o, a) => {
                    let v = reg!(o).clone();
                    match self.read_prop(&code.props[pc - 1], &v, Key::Atom(a))? {
                        Read::Call(f) => {
                            self.enter_closure(
                                f,
                                v,
                                Args::Values(&[]),
                                false,
                                Some(base + d as usize),
                                false,
                            )?;
                            switch_frame!();
                            continue;
                        }
                        Read::Value(Value::Undefined) => reg!(d) = self.hidden_member(&v, a),
                        Read::Value(r) => reg!(d) = r,
                    }
                }
                Op::GetGlobalCallee(r, a) => {
                    reg!(r) = self.get_global(&code.cache[pc - 1], a, true)?;
                }
                Op::GetNameCallee(r, a) => {
                    let scope = self.frames.last().unwrap().scope;
                    reg!(r) = self.get_name(scope, a, true)?;
                }
                Op::SetGlobal(a, r) => {
                    let v = reg!(r).clone();
                    self.set_global(&code.cache[pc - 1], a, v)?;
                }
                Op::IncGlobal(a, r) | Op::DecGlobal(a, r) => {
                    let delta = if matches!(op, Op::IncGlobal(..)) {
                        1.0
                    } else {
                        -1.0
                    };
                    let cache = &code.cache[pc - 1];
                    let n = match self.get_global(cache, a, false)? {
                        Value::Number(n) => n,
                        other => self.to_number(&other)?,
                    };
                    reg!(r) = Value::Number(n);
                    self.set_global(cache, a, Value::Number(n + delta))?;
                }
                Op::SetGlobalBinary(op, a, x, y) => {
                    // `s += t` on a global string: let go of the register's
                    // copy, then append to the global's in place.
                    if op == BinaryOp::Add
                        && let (Value::String(_), Value::String(t)) = (&reg!(x), &reg!(y))
                    {
                        let t = t.clone();
                        let most = self.heap.most / 8;
                        reg!(x) = Value::Undefined;
                        if let Some(s) = self.global_string_mut(&code.cache[pc - 1], a) {
                            let length = s.units.len() + t.units.len();
                            if length <= most {
                                s.append(&t.units);
                            } else {
                                return self.out_of_memory();
                            }
                            let v = self.get_global(&code.cache[pc - 1], a, false)?;
                            reg!(x) = v;
                            continue;
                        }
                        reg!(x) = self.get_global(&code.cache[pc - 1], a, false)?;
                    }
                    let v = match (&reg!(x), &reg!(y)) {
                        (Value::Number(x), Value::Number(y)) if op == BinaryOp::Add => {
                            Value::Number(x + y)
                        }
                        _ => {
                            let (x, y) = (reg!(x).clone(), reg!(y).clone());
                            self.binary(op, &x, &y)?
                        }
                    };
                    reg!(x) = v.clone();
                    self.set_global(&code.cache[pc - 1], a, v)?;
                }
                Op::GetName(r, a) => {
                    let scope = self.frames.last().unwrap().scope;
                    reg!(r) = self.get_name(scope, a, false)?;
                }
                Op::SetName(a, r) => {
                    let v = reg!(r).clone();
                    let scope = self.frames.last().unwrap().scope;
                    self.set_name(scope, a, v)?;
                }
                Op::TypeofName(r, a) => {
                    let scope = self.frames.last().unwrap().scope;
                    let v = self.get_name(scope, a, true)?;
                    reg!(r) = str_value(self.type_of(&v));
                }
                Op::TypeofHost(r, a) => {
                    let scope = self.frames.last().unwrap().scope;
                    let v = match self.get_name(scope, a, true)? {
                        Value::Undefined => self
                            .host_lib
                            .globals
                            .get(&a)
                            .cloned()
                            .unwrap_or(Value::Undefined),
                        v => v,
                    };
                    reg!(r) = str_value(self.type_of(&v));
                }
                Op::DeleteName(r, a) => {
                    let scope = self.frames.last().unwrap().scope;
                    let deleted = match self.find_name(scope, a) {
                        Some(NameRef::Object(o)) => self.delete(o, Key::Atom(a)),
                        // Variables cannot be deleted.
                        Some(NameRef::Env(..)) => false,
                        None => {
                            let g = self.realm.global;
                            self.delete(g, Key::Atom(a))
                        }
                    };
                    reg!(r) = Value::Bool(deleted);
                }
                Op::GetProp(d, o, a) => {
                    let v = reg!(o).clone();
                    match self.read_prop(&code.props[pc - 1], &v, Key::Atom(a))? {
                        Read::Call(f) => {
                            self.enter_closure(
                                f,
                                v,
                                Args::Values(&[]),
                                false,
                                Some(base + d as usize),
                                false,
                            )?;
                            switch_frame!();
                            continue;
                        }
                        Read::Value(r) => reg!(d) = r,
                    }
                }
                Op::SetProp(o, a, s) => {
                    let (base_v, v) = (reg!(o).clone(), reg!(s).clone());
                    self.put_value(&base_v, Key::Atom(a), v)?;
                }
                Op::GetIndex(d, o, k) => {
                    let (base_v, kv) = (reg!(o).clone(), reg!(k).clone());
                    let key = self.to_key(&kv)?;
                    reg!(d) = self.get_value(&base_v, key)?;
                }
                Op::SetIndex(o, k, s) => {
                    let (base_v, kv, v) = (reg!(o).clone(), reg!(k).clone(), reg!(s).clone());
                    let key = self.to_key(&kv)?;
                    self.put_value(&base_v, key, v)?;
                }
                Op::DeleteProp(d, o, a) => {
                    let base_v = reg!(o).clone();
                    let obj = self.to_object(&base_v)?;
                    reg!(d) = Value::Bool(self.delete(obj, Key::Atom(a)));
                }
                Op::DeleteIndex(d, o, k) => {
                    let (base_v, kv) = (reg!(o).clone(), reg!(k).clone());
                    let obj = self.to_object(&base_v)?;
                    let key = self.to_key(&kv)?;
                    reg!(d) = Value::Bool(self.delete(obj, key));
                }
                Op::NewObject(r) => reg!(r) = Value::Object(self.new_object()),
                Op::InitAccessor(o, a, f, setter) => {
                    let f = reg!(f).clone();
                    let Value::Object(obj) = reg!(o) else {
                        unreachable!()
                    };
                    let (get, set) = if setter {
                        (None, Some(f))
                    } else {
                        (Some(f), None)
                    };
                    self.define_accessor(obj, Key::Atom(a), get, set, 0);
                }
                Op::InitProp(o, a, s) => {
                    let v = reg!(s).clone();
                    let Value::Object(obj) = reg!(o) else {
                        unreachable!()
                    };
                    self.heap.get_mut(obj).props.set(Key::Atom(a), v, 0);
                }
                Op::InitIndex(o, i, s) => {
                    let v = reg!(s).clone();
                    let Value::Object(obj) = reg!(o) else {
                        unreachable!()
                    };
                    self.heap.get_mut(obj).props.set(Key::Index(i), v, 0);
                }
                Op::NewArray(d, start, count) => {
                    let elems: Vec<Value> = (0..count).map(|i| reg!(start + i).clone()).collect();
                    reg!(d) = Value::Object(self.new_array(elems));
                }
                Op::Hole(r) => reg!(r) = Value::Hole,
                Op::RegExp(d, i) => {
                    let literal = &code.regexps[i as usize];
                    let re = match literal.compiled.get() {
                        Some(re) => re.clone(),
                        None => {
                            let (pattern, flags) = (literal.pattern.clone(), literal.flags.clone());
                            let re = self.compile_regexp(pattern, &flags.units)?;
                            literal.compiled.get_or_init(|| re).clone()
                        }
                    };
                    reg!(d) = Value::Object(self.regexp_object(re));
                }
                Op::Closure(d, i) => {
                    let scope = self.frames.last().unwrap().scope;
                    reg!(d) = Value::Object(self.closure(code, i, scope));
                }
                Op::Unary(op, d, s) => {
                    let v = reg!(s).clone();
                    reg!(d) = self.unary(op, &v)?;
                }
                Op::ToNumber(d, s) => {
                    let v = reg!(s).clone();
                    reg!(d) = Value::Number(self.to_number(&v)?);
                }
                Op::Inc(r) | Op::Dec(r) => {
                    let delta = if matches!(op, Op::Inc(_)) { 1.0 } else { -1.0 };
                    let n = match &reg!(r) {
                        Value::Number(n) => *n,
                        other => {
                            let v = other.clone();
                            self.to_number(&v)?
                        }
                    };
                    reg!(r) = Value::Number(n + delta);
                }
                Op::Binary(op, d, a, b) => {
                    if op == BinaryOp::Add
                        && d == a
                        && let Value::String(t) = &reg!(b)
                    {
                        let t = t.clone();
                        let most = self.heap.most / 8;
                        if let Value::String(s) = &mut reg!(a)
                            && let Some(s) = Rc::get_mut(s)
                            && s.units.len() + t.units.len() <= most
                        {
                            s.append(&t.units);
                            continue;
                        }
                    }
                    let r = match (&reg!(a), &reg!(b)) {
                        (&Value::Number(x), &Value::Number(y)) => match op {
                            BinaryOp::Add => Value::Number(x + y),
                            BinaryOp::Sub => Value::Number(x - y),
                            BinaryOp::Mul => Value::Number(x * y),
                            BinaryOp::Div => Value::Number(x / y),
                            // Rust's float remainder is ECMAScript's %.
                            BinaryOp::Mod => Value::Number(x % y),
                            BinaryOp::Lt => Value::Bool(x < y),
                            BinaryOp::Le => Value::Bool(x <= y),
                            BinaryOp::Gt => Value::Bool(x > y),
                            BinaryOp::Ge => Value::Bool(x >= y),
                            BinaryOp::Eq | BinaryOp::StrictEq => Value::Bool(x == y),
                            BinaryOp::Ne | BinaryOp::StrictNe => Value::Bool(x != y),
                            _ => self.binary(op, &Value::Number(x), &Value::Number(y))?,
                        },
                        _ => {
                            let (x, y) = (reg!(a).clone(), reg!(b).clone());
                            self.binary(op, &x, &y)?
                        }
                    };
                    reg!(d) = r;
                }
                Op::Jump(t) => jump!(t),
                Op::JumpIfTrue(r, t) => {
                    if self.to_boolean(&reg!(r)) {
                        jump!(t);
                    }
                }
                Op::JumpIfFalse(r, t) => {
                    if !self.to_boolean(&reg!(r)) {
                        jump!(t);
                    }
                }
                Op::BinaryImm(op, d, a, n) => {
                    let y = f64::from(n);
                    let r = match reg!(a) {
                        Value::Number(x) => match op {
                            BinaryOp::Add => Value::Number(x + y),
                            BinaryOp::Sub => Value::Number(x - y),
                            BinaryOp::Mul => Value::Number(x * y),
                            BinaryOp::Div => Value::Number(x / y),
                            BinaryOp::Mod => Value::Number(x % y),
                            BinaryOp::Lt => Value::Bool(x < y),
                            BinaryOp::Le => Value::Bool(x <= y),
                            BinaryOp::Gt => Value::Bool(x > y),
                            BinaryOp::Ge => Value::Bool(x >= y),
                            BinaryOp::Eq | BinaryOp::StrictEq => Value::Bool(x == y),
                            _ => Value::Bool(x != y),
                        },
                        _ => {
                            let x = reg!(a).clone();
                            self.binary(op, &x, &Value::Number(y))?
                        }
                    };
                    reg!(d) = r;
                }
                Op::BranchImm {
                    op,
                    a,
                    n,
                    when,
                    target,
                } => {
                    let y = f64::from(n);
                    let holds = match reg!(a) {
                        Value::Number(x) => match op {
                            BinaryOp::Lt => x < y,
                            BinaryOp::Le => x <= y,
                            BinaryOp::Gt => x > y,
                            BinaryOp::Ge => x >= y,
                            BinaryOp::Eq | BinaryOp::StrictEq => x == y,
                            _ => x != y,
                        },
                        _ => {
                            let x = reg!(a).clone();
                            matches!(self.binary(op, &x, &Value::Number(y))?, Value::Bool(true))
                        }
                    };
                    if holds == when {
                        jump!(target);
                    }
                }
                Op::Branch {
                    op,
                    a,
                    b,
                    when,
                    target,
                } => {
                    let holds = match (&reg!(a), &reg!(b)) {
                        (Value::Number(x), Value::Number(y)) => match op {
                            BinaryOp::Lt => x < y,
                            BinaryOp::Le => x <= y,
                            BinaryOp::Gt => x > y,
                            BinaryOp::Ge => x >= y,
                            BinaryOp::Eq | BinaryOp::StrictEq => x == y,
                            _ => x != y,
                        },
                        _ => {
                            let (x, y) = (reg!(a).clone(), reg!(b).clone());
                            matches!(self.binary(op, &x, &y)?, Value::Bool(true))
                        }
                    };
                    if holds == when {
                        jump!(target);
                    }
                }
                Op::Call {
                    dst,
                    func,
                    this,
                    args,
                    argc,
                } => {
                    if self.interrupted() {
                        return self.halt();
                    }
                    self.safe_point()?;
                    let mut f = reg!(func).clone();
                    let mut this_v = if this == crate::compile::NO_THIS {
                        Value::Undefined
                    } else {
                        reg!(this).clone()
                    };
                    let (mut args, mut argc) = (args, argc);
                    // `g.call(t, a…)` on a script function `g`: `g(a…)` with
                    // `this` = t, without a nested run.
                    if let Value::Object(o) = f
                        && o == self.realm.function_call
                        && let Value::Object(target) = this_v
                        && let Kind::Closure { .. } = self.heap.get(target).kind
                    {
                        f = Value::Object(target);
                        this_v = if argc > 0 {
                            reg!(args).clone()
                        } else {
                            Value::Undefined
                        };
                        (args, argc) = (args + 1, argc.saturating_sub(1));
                    }
                    // A script function takes its arguments straight from
                    // these registers.
                    if let Value::Object(o) = f
                        && let Kind::Closure { code: callee, env } = &self.heap.get(o).kind
                        && callee.plain
                    {
                        // A plain function only needs its registers filled
                        // (here, without [`Vm::enter_plain`]'s argument
                        // indirection: the common call).
                        let (callee, env) = (callee.clone(), *env);
                        if self.frames.len() >= MAX_FRAMES {
                            return self.throw(ErrorKind::Internal, "Stack overrun");
                        }
                        let this = match this_v {
                            Value::Undefined | Value::Null | Value::Hole => {
                                Value::Object(self.realm.global)
                            }
                            Value::Object(_) => this_v,
                            other => Value::Object(self.to_object(&other)?),
                        };
                        let at = self.top;
                        self.frame_registers(&callee);
                        for &(r, n) in &callee.consts {
                            self.stack[at + r as usize] = Value::Number(n);
                        }
                        for (i, slot) in callee.params.iter().take(argc as usize).enumerate() {
                            if let Slot::Reg(r) = *slot
                                && r != u16::MAX
                            {
                                let v = reg!(args as usize + i).clone();
                                self.stack[at + r as usize] = v;
                            }
                        }
                        if let Some(Slot::Reg(r)) = callee.callee {
                            self.stack[at + r as usize] = Value::Object(o);
                        }
                        let global = self.realm.global;
                        self.frames.last_mut().unwrap().pc = pc as u32;
                        self.frames.push(Frame {
                            code: callee,
                            pc: 0,
                            base: at as u32,
                            this,
                            scope: env,
                            callee: Some(o),
                            variables: global,
                            construct: false,
                            dst: Some((base + dst as usize) as u32),
                            entry: false,
                        });
                        self.pc = 0;
                        switch_frame!();
                        continue;
                    }
                    if let Value::Object(o) = f
                        && let Kind::Closure { .. } = self.heap.get(o).kind
                    {
                        let args = Args::Stack {
                            start: base + args as usize,
                            len: argc as usize,
                        };
                        self.enter_closure(
                            o,
                            this_v,
                            args,
                            false,
                            Some(base + dst as usize),
                            false,
                        )?;
                        switch_frame!();
                        continue;
                    }
                    let mut argv = self.arg_pool.pop().unwrap_or_default();
                    argv.extend((0..argc).map(|i| reg!(args + i).clone()));
                    return self.invoke(&f, this_v, argv, false, base + dst as usize, code, func);
                }
                Op::New {
                    dst,
                    func,
                    args,
                    argc,
                } => {
                    self.safe_point()?;
                    let f = reg!(func).clone();
                    let mut argv = self.arg_pool.pop().unwrap_or_default();
                    argv.extend((0..argc).map(|i| reg!(args + i).clone()));
                    return self.invoke(
                        &f,
                        Value::Undefined,
                        argv,
                        true,
                        base + dst as usize,
                        code,
                        func,
                    );
                }
                Op::Eval { dst, args, argc } => {
                    let mut argv = self.arg_pool.pop().unwrap_or_default();
                    argv.extend((0..argc).map(|i| reg!(args + i).clone()));
                    let r = self.direct_eval(argv)?;
                    reg!(dst) = r;
                }
                Op::Return(r) => {
                    let v = reg!(r).clone();
                    let frame = self.frames.last().unwrap();
                    if frame.entry {
                        return Ok(self.return_from_frame(v));
                    }
                    if frame.construct {
                        self.return_from_frame(v);
                    } else {
                        // A call's result goes to the caller's register.
                        let (top, dst) = (frame.base as usize, frame.dst);
                        self.frames.pop();
                        self.top = top;
                        self.resume_caller();
                        if let Some(dst) = dst {
                            self.stack[dst as usize] = v;
                        }
                    }
                    switch_frame!();
                }
                Op::Throw(r) => {
                    let v = reg!(r).clone();
                    return Err(v);
                }
                Op::Keys(d, o) => {
                    let v = reg!(o).clone();
                    let target = v.as_object();
                    let keys = match &v {
                        Value::Undefined | Value::Null | Value::Hole => Vec::new(),
                        other => {
                            let obj = self.to_object(other)?;
                            self.enumerable_keys(obj)
                        }
                    };
                    let it = self
                        .heap
                        .alloc(Object::new(None, Class::Object, Kind::Keys(keys, 0)));
                    if let Some(t) = target {
                        // The walk keeps its object alive and checks keys
                        // still exist.
                        self.heap.get_mut(it).proto = Some(t);
                    }
                    reg!(d) = Value::Object(it);
                }
                Op::NextKey(d, it, t) => {
                    let Value::Object(it) = reg!(it) else {
                        unreachable!()
                    };
                    let target = self.heap.get(it).proto;
                    let next = loop {
                        let Kind::Keys(keys, i) = &mut self.heap.get_mut(it).kind else {
                            unreachable!()
                        };
                        if *i >= keys.len() {
                            break None;
                        }
                        let k = keys[*i].clone();
                        *i += 1;
                        // Keys deleted during the walk are not visited.
                        let still = match target {
                            Some(t) => {
                                let key = self.to_key(&k)?;
                                self.has_property(t, key)
                            }
                            None => true,
                        };
                        if still {
                            break Some(k);
                        }
                    };
                    match next {
                        Some(k) => reg!(d) = k,
                        None => pc = t as usize,
                    }
                }
                Op::SaveScope(r) => {
                    reg!(r) = match self.frames.last().unwrap().scope {
                        Some(s) => Value::Object(s),
                        None => Value::Null,
                    };
                }
                Op::RestoreScope(r) => {
                    self.frames.last_mut().unwrap().scope = reg!(r).as_object();
                }
                Op::PushWith(r) => {
                    let v = reg!(r).clone();
                    let object = self.to_object(&v)?;
                    let parent = self.frames.last().unwrap().scope;
                    let s = self.heap.alloc(Object::new(
                        None,
                        Class::Object,
                        Kind::Scope { object, parent },
                    ));
                    self.frames.last_mut().unwrap().scope = Some(s);
                }
                Op::PushVar(a, r) => {
                    let v = reg!(r).clone();
                    let object = self
                        .heap
                        .alloc(Object::new(None, Class::Object, Kind::Ordinary));
                    self.heap
                        .get_mut(object)
                        .props
                        .set(Key::Atom(a), v, DONT_DELETE);
                    let parent = self.frames.last().unwrap().scope;
                    let s = self.heap.alloc(Object::new(
                        None,
                        Class::Object,
                        Kind::Scope { object, parent },
                    ));
                    self.frames.last_mut().unwrap().scope = Some(s);
                }
                Op::PushEnv(a, r) => {
                    let parent = self.frames.last().unwrap().scope;
                    let e = self.heap.alloc(Object::new(
                        None,
                        Class::Object,
                        Kind::Env {
                            slots: vec![reg!(r).clone()],
                            names: Rc::from([a]),
                            parent,
                        },
                    ));
                    self.frames.last_mut().unwrap().scope = Some(e);
                }
                Op::Unsupported(i) => {
                    let what = code.unsupported[i as usize];
                    return self.throw(ErrorKind::Syntax, &format!("{what} is not supported yet"));
                }
            }
        }
    }

    /// Calls `f` for the running frame: a script function gets a frame of
    /// its own; a native one runs now and its result goes to `dst`.
    #[allow(clippy::too_many_arguments)]
    fn invoke(
        &mut self,
        f: &Value,
        this: Value,
        args: Vec<Value>,
        construct: bool,
        dst: usize,
        code: &Code,
        func_reg: Reg,
    ) -> Result<Option<Value>, Value> {
        let fail = |vm: &mut Self, f: &Value| {
            let callee = vm.describe(code, vm.pc - 1, func_reg);
            if construct {
                vm.not_constructor(f, callee)
            } else {
                vm.not_callable(f, callee)
            }
        };
        let Value::Object(o) = f else {
            return fail(self, f);
        };
        let o = *o;
        match &self.heap.get(o).kind {
            Kind::Native {
                f: native,
                constructor,
            } => {
                if construct && !constructor {
                    return fail(self, f);
                }
                let f = *native;
                self.reentry += 1;
                let call = NativeCall {
                    this,
                    args,
                    construct,
                    callee: o,
                };
                let r = f(self, &call);
                self.reentry -= 1;
                self.recycle(call.args);
                self.stack[dst] = r?;
                Ok(None)
            }
            Kind::Closure { .. } => {
                let this = if construct {
                    Value::Object(self.new_instance(o)?)
                } else {
                    this
                };
                self.enter_closure(o, this, Args::Values(&args), construct, Some(dst), false)?;
                self.recycle(args);
                Ok(None)
            }
            Kind::RegExp(_) if !construct => {
                let call = NativeCall {
                    this: Value::Object(o),
                    args,
                    construct,
                    callee: o,
                };
                self.reentry += 1;
                let r = crate::builtins::regexp_exec(self, &call);
                self.reentry -= 1;
                self.stack[dst] = r?;
                Ok(None)
            }
            _ if !construct => {
                let called = Key::Atom(self.names.called);
                let called = self.get(o, called)?;
                match called {
                    Value::Object(_) => {
                        let this = Value::Object(o);
                        self.invoke(&called, this, args, false, dst, code, func_reg)
                    }
                    _ => fail(self, f),
                }
            }
            _ => fail(self, f),
        }
    }

    /// A `.jsx` function's text (none for natives and JSXBIN code).
    pub fn function_source(&self, f: Obj) -> Option<&str> {
        match &self.heap.get(f).kind {
            Kind::Closure { code, .. } => {
                let (source, range) = code.text.as_ref()?;
                Some(&source[range.clone()])
            }
            _ => None,
        }
    }

    /// Compiles a regular expression (`flags` from "gim").
    pub fn compile_regexp(&mut self, source: Str, flags: &[u16]) -> Result<Rc<Regex>, Value> {
        let Some(flags) = Flags::parse(flags) else {
            let text = String::from_utf16_lossy(flags);
            return self.throw(
                ErrorKind::Syntax,
                &format!("Invalid regular expression flags {text}"),
            );
        };
        let interrupt = self.interrupt.clone();
        let regexps = self.regexps.get_or_insert_with(|| Regexps::new(interrupt));
        match regexps.compile(source, flags) {
            Ok(re) => Ok(Rc::new(re)),
            Err(message) => self.throw(ErrorKind::Syntax, &message),
        }
    }

    /// A new RegExp object for `re` (`lastIndex` 0).
    pub fn regexp_object(&mut self, re: Rc<Regex>) -> Obj {
        let proto = self.realm.regexp_proto;
        let fixed = READ_ONLY | DONT_ENUM | DONT_DELETE;
        let source = Value::String(re.source.clone());
        let flags = re.flags;
        let o = self
            .heap
            .alloc(Object::new(Some(proto), Class::RegExp, Kind::RegExp(re)));
        self.define(o, "source", source, fixed);
        self.define(o, "global", Value::Bool(flags.global), fixed);
        self.define(o, "ignoreCase", Value::Bool(flags.ignore_case), fixed);
        self.define(o, "multiline", Value::Bool(flags.multiline), fixed);
        self.define(o, "lastIndex", Value::Number(0.0), DONT_ENUM | DONT_DELETE);
        o
    }

    /// The first match of `re` in `text` at or after `start`; a match
    /// becomes `RegExp.lastMatch` and the rest.
    pub fn regexp_match(
        &mut self,
        re: &Regex,
        text: &Str,
        start: usize,
    ) -> Result<Option<Captures>, Value> {
        let interrupt = self.interrupt.clone();
        let regexps = self.regexps.get_or_insert_with(|| Regexps::new(interrupt));
        match regexps.exec(re, &text.units, start, self.deadline) {
            Ok(Some(m)) => {
                self.last_match = Some((text.clone(), m.clone()));
                Ok(Some(m))
            }
            Ok(None) => Ok(None),
            Err(Failed::Stopped) => self.halt(),
            Err(Failed::OutOfMemory) => self.throw(ErrorKind::Internal, "Out of memory"),
        }
    }

    /// Source-like text for the value op `at` reads from `reg`
    /// (`app.project.item()`), rebuilt from the instructions that loaded
    /// it, as AE writes it in error messages (for JSXBIN code too); `None`
    /// for a value that is not a name, property or call chain.
    fn describe(&self, code: &Code, at: usize, reg: Reg) -> Option<String> {
        let name = |a: Atom| self.atoms.name(a).to_rust();
        // A variable kept in a register (a callee called from there).
        if let Some((_, a)) = code.locals.iter().find(|(r, _)| *r == reg) {
            return Some(name(*a));
        }
        let writer = writer_of(code, at, reg)?;
        Some(match code.ops[writer] {
            Op::GetGlobal(_, a)
            | Op::GetName(_, a)
            | Op::GetGlobalCallee(_, a)
            | Op::GetNameCallee(_, a) => name(a),
            Op::This(_) => "this".into(),
            Op::Move(_, s) => match code.locals.iter().find(|(r, _)| *r == s) {
                Some((_, a)) => name(*a),
                None => self.describe(code, writer, s)?,
            },
            Op::GetEnv(_, depth, index) => {
                let e = self.env_at(self.frames.last()?.scope, depth);
                let Kind::Env { names, .. } = &self.heap.get(e).kind else {
                    unreachable!()
                };
                name(names[index as usize])
            }
            Op::GetProp(_, o, a) => format!("{}.{}", self.describe(code, writer, o)?, name(a)),
            // AE writes a string key as a property: `o["k"]` is `o.k`.
            Op::GetIndex(_, o, k) => {
                let object = self.describe(code, writer, o)?;
                match code.ops[writer_of(code, writer, k)?] {
                    Op::String(_, i) => format!("{object}.{}", code.strings[i as usize].to_rust()),
                    Op::Number(_, n) => format!("{object}[{}]", number_to_string(n)),
                    _ => format!("{object}[{}]", self.describe(code, writer, k)?),
                }
            }
            Op::Call { func, .. } => format!("{}()", self.describe(code, writer, func)?),
            _ => return None,
        })
    }

    /// A plain function's registers above `top`: its variables undefined,
    /// the rest as dead frames left them (they are written before they are
    /// read, and the collector skips freed objects a stale one names).
    fn frame_registers(&mut self, code: &Code) {
        let at = self.top;
        let end = at + code.registers as usize;
        if end > self.stack.len() {
            self.stack.resize_with(end, || Value::Undefined);
        }
        self.stack[at..at + code.local_regs as usize].fill(Value::Undefined);
        self.top = end;
    }

    /// `n` registers above `top`, undefined: dead slots are overwritten, the
    /// vector grows only past its longest use.
    fn push_registers(&mut self, n: usize) {
        let (at, end) = (self.top, self.top + n);
        let reuse = end.min(self.stack.len());
        if at < reuse {
            self.stack[at..reuse].fill(Value::Undefined);
        }
        if end > self.stack.len() {
            self.stack.resize_with(end, || Value::Undefined);
        }
        self.top = end;
    }

    /// An argument vector back for the next native call.
    fn recycle(&mut self, mut args: Vec<Value>) {
        args.clear();
        self.arg_pool.push(args);
    }

    fn resume_caller(&mut self) {
        if let Some(top) = self.frames.last() {
            self.pc = top.pc as usize;
        }
    }

    /// Pops the current frame with result `v`; `Some` when it was the
    /// entry frame.
    fn return_from_frame(&mut self, v: Value) -> Option<Value> {
        let frame = self.frames.pop().expect("frame");
        self.top = frame.base as usize;
        self.resume_caller();
        let v = if frame.construct && !matches!(v, Value::Object(_)) {
            frame.this
        } else {
            v
        };
        if frame.entry {
            return Some(v);
        }
        if let Some(dst) = frame.dst.map(|d| d as usize) {
            self.stack[dst] = v;
        }
        None
    }

    /// `eval(source)` in the calling frame's scope.
    fn direct_eval(&mut self, args: Vec<Value>) -> Result<Value, Value> {
        let global_eval = Value::Object(self.realm.eval);
        let scope = self.frames.last().unwrap().scope;
        let eval = self.atoms.intern_str("eval");
        let f = self.get_name(scope, eval, true)?;
        if !self.strict_equals(&f, &global_eval) {
            let this = Value::Undefined;
            return self.call(&f, this, args);
        }
        let Some(Value::String(source)) = args.first() else {
            return Ok(args.into_iter().next().unwrap_or(Value::Undefined));
        };
        let text = source.to_rust();
        let script = match read_source(&text) {
            Ok(s) => s,
            Err(message) => return self.throw(ErrorKind::Syntax, &message),
        };
        let code = match crate::compile::compile_eval(&script, &mut self.atoms) {
            Ok(c) => c,
            Err(e) => return self.throw(ErrorKind::Syntax, &e.message),
        };
        let caller = self.frames.last().unwrap();
        let (this, variables) = (caller.this.clone(), caller.variables);
        // Declarations go to the caller's variable object.
        for a in &code.vars {
            if self.get_own(variables, Key::Atom(*a)).is_none() {
                self.heap
                    .get_mut(variables)
                    .props
                    .set(Key::Atom(*a), Value::Undefined, 0);
            }
        }
        self.reentry += 1;
        let r = self
            .enter(
                code,
                scope,
                this,
                Args::Values(&[]),
                None,
                variables,
                false,
                None,
                true,
            )
            .and_then(|()| self.run());
        self.reentry -= 1;
        r
    }

    /// Runs eval code at global scope (indirect `eval`, `new Function`).
    pub fn global_eval(&mut self, text: &str) -> Result<Value, Value> {
        let script = match read_source(text) {
            Ok(s) => s,
            Err(message) => return self.throw(ErrorKind::Syntax, &message),
        };
        self.run_global(&script)
    }

    /// Runs a script at global scope from inside another (`$.evalFile`,
    /// `#include`): its result.
    pub fn run_global(&mut self, script: &crate::ast::Script) -> Result<Value, Value> {
        let code = match crate::compile::compile_script(script, &mut self.atoms) {
            Ok(c) => c,
            Err(e) => return self.throw(ErrorKind::Syntax, &e.message),
        };
        let global = self.realm.global;
        self.reentry += 1;
        let r = self
            .enter(
                code,
                None,
                Value::Object(global),
                Args::Values(&[]),
                None,
                global,
                false,
                None,
                true,
            )
            .and_then(|()| self.run());
        self.reentry -= 1;
        r
    }
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

enum NameRef {
    Object(Obj),
    /// A variable in an environment: its slot.
    Env(Obj, usize),
}

/// The op that last wrote `reg` before op `at`, when no jump can skip it.
fn writer_of(code: &Code, at: usize, reg: Reg) -> Option<usize> {
    let writer = (0..at).rev().find(|&pc| code.ops[pc].dst() == Some(reg))?;
    let skipped = code.ops.iter().enumerate().any(|(pc, op)| {
        (pc < writer || pc >= at)
            && op
                .target()
                .is_some_and(|t| writer < t as usize && t as usize <= at)
    });
    (!skipped).then_some(writer)
}

pub fn to_uint32(n: f64) -> u32 {
    if !n.is_finite() {
        return 0;
    }
    let m = n.trunc().rem_euclid(4_294_967_296.0);
    m as u32
}

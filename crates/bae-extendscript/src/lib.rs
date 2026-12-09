//! # bae-extendscript — After Effects' script language
//!
//! ExtendScript as AE 26.2 runs it: ECMAScript 3 with Adobe's additions
//! (design: `docs/spec/extendscript-engine.md`). Both forms of a script read
//! into one syntax tree ([`ast`]): `.jsx` source through [`parse`], JSXBIN
//! through [`jsxbin::read`], which never produces source text.
//!
//! Nothing here touches the GPU, windows or platform UI: scripts also run
//! headless and in tests.

pub mod ast;
mod builtins;
mod compile;
mod date;
pub mod heap;
pub mod jsxbin;
mod lexer;
mod number;
mod parser;
mod regexp;
pub mod vm;

use std::path::Path;

pub use heap::{Obj, Value};
pub use parser::{SyntaxError, parse, parse_host};
pub use vm::{ErrorKind, NativeCall, NativeFn, Vm};

/// An error a script ended with.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    /// As AE shows it (`ReferenceError: Function o.f is undefined`), for
    /// the error dialog.
    pub message: String,
    pub line: u32,
    pub file: String,
    /// ExtendScript's error number (`e.number`), when the error has one.
    pub number: Option<u32>,
    /// The script was read from JSXBIN.
    pub jsxbin: bool,
}

impl ScriptError {
    /// For logs, crash reports and MCP: a JSXBIN script's error carries
    /// only its file, line and error number (the message can quote code).
    pub fn log_text(&self) -> String {
        match (self.jsxbin, self.number) {
            (false, _) => format!("{}: {self}", self.file),
            (true, Some(n)) => format!("{}: error {n} (line {})", self.file, self.line),
            (true, None) => format!("{}: error (line {})", self.file, self.line),
        }
    }
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (line {})", self.message, self.line)
    }
}

/// An ExtendScript engine: one global scope that the scripts it runs share
/// (as AE's "main" engine).
pub struct Engine {
    pub vm: Vm,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self { vm: Vm::new() }
    }

    /// Runs a script (`.jsx` source or JSXBIN); its completion is the value
    /// of its last `return` (or undefined).
    pub fn run(&mut self, source: &str, file: &str) -> Result<Value, ScriptError> {
        let jsxbin = jsxbin::is_jsxbin(source);
        let error = |message: String, line: u32| ScriptError {
            message,
            line,
            file: file.to_owned(),
            number: None,
            jsxbin,
        };
        let script = if jsxbin {
            jsxbin::read(source).map_err(|message| error(message, 0))?
        } else {
            parse(source).map_err(|e| error(format!("SyntaxError: {}", e.message), e.line))?
        };
        let code = compile::compile_script(&script, &mut self.vm.atoms)
            .map_err(|e| error(format!("SyntaxError: {}", e.message), e.line))?;
        self.vm.file = file.into();
        self.directives(&script.directives)
            .and_then(|()| self.vm.run_script(code))
            .map_err(|thrown| self.script_error(&thrown, file, jsxbin))
    }

    /// The preprocessor directives: `#include` files run first, in order,
    /// at global scope; `#includepath`, `#targetengine` and `#strict` set
    /// `$`; `#target`, `#script` and `#engine` change nothing here.
    fn directives(&mut self, directives: &[ast::Directive]) -> Result<(), Value> {
        for d in directives {
            match d.name.as_str() {
                "include" => {
                    let Some(path) = builtins::find_file(&self.vm, Path::new(&d.argument)) else {
                        return self.vm.throw(
                            vm::ErrorKind::Io,
                            &format!("File or folder does not exist: {}", d.argument),
                        );
                    };
                    builtins::run_file(&mut self.vm, &path)?;
                }
                "includepath" => {
                    let here = Path::new(&*self.vm.file).parent().map(Path::to_owned);
                    self.vm.include_path = d
                        .argument
                        .split(';')
                        .filter(|p| !p.is_empty())
                        .map(|p| match &here {
                            Some(h) => h.join(p),
                            None => p.into(),
                        })
                        .collect();
                }
                "targetengine" => self.vm.engine_name = d.argument.clone(),
                "strict" => {
                    let on = Value::Bool(d.argument.eq_ignore_ascii_case("on"));
                    let d = self.vm.realm.dollar;
                    let key = heap::Key::Atom(self.vm.atoms.intern_str("strict"));
                    self.vm.put(d, key, on)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Runs BAE's own host code (the AE object model in JavaScript): it may
    /// use getters and setters in object literals, and its lookups also
    /// reach the host library (Map, JSON, `[].map` … hidden from scripts).
    pub fn run_host(&mut self, source: &str, file: &str) -> Result<Value, ScriptError> {
        let error = |message: String, line: u32| ScriptError {
            message,
            line,
            file: file.to_owned(),
            number: None,
            jsxbin: false,
        };
        let script =
            parse_host(source).map_err(|e| error(format!("SyntaxError: {}", e.message), e.line))?;
        let code = compile::compile_script(&script, &mut self.vm.atoms)
            .map_err(|e| error(format!("SyntaxError: {}", e.message), e.line))?;
        let previous = std::mem::replace(&mut self.vm.file, file.into());
        let r = self
            .vm
            .run_script(code)
            .map_err(|thrown| self.script_error(&thrown, file, false));
        self.vm.file = previous;
        r
    }

    /// Runs a script (`.jsx` or JSXBIN) as the body of a function called
    /// with `this` (a ScriptUI panel's script runs with the panel as
    /// `this`); its variables are the function's.
    pub fn run_with_this(
        &mut self,
        source: &str,
        file: &str,
        this: Value,
    ) -> Result<Value, ScriptError> {
        let jsxbin = jsxbin::is_jsxbin(source);
        let error = |message: String, line: u32| ScriptError {
            message,
            line,
            file: file.to_owned(),
            number: None,
            jsxbin,
        };
        let script = if jsxbin {
            jsxbin::read(source).map_err(|message| error(message, 0))?
        } else {
            parse(source).map_err(|e| error(format!("SyntaxError: {}", e.message), e.line))?
        };
        let code = compile::compile_body(&script, &mut self.vm.atoms)
            .map_err(|e| error(format!("SyntaxError: {}", e.message), e.line))?;
        self.vm.file = file.into();
        let f = Value::Object(self.vm.function_object(code, None));
        self.vm
            .call(&f, this, Vec::new())
            .map_err(|thrown| self.script_error(&thrown, file, jsxbin))
    }

    /// A value as JSON text (none for undefined and functions), as the
    /// host code's `JSON.stringify` writes it.
    pub fn json(&mut self, v: &Value) -> Result<Option<String>, ScriptError> {
        builtins::json_text(&mut self.vm, v).map_err(|thrown| self.script_error(&thrown, "", false))
    }

    /// A global function of the embedder's (`__host` …), not enumerable.
    pub fn define_function(&mut self, name: &str, length: u32, f: NativeFn) {
        let fo = self.vm.new_native(name, length, f, false);
        let g = self.vm.realm.global;
        self.vm.define(g, name, Value::Object(fo), heap::DONT_ENUM);
    }

    /// A thrown value as an error: an Error's name, message, line and
    /// number.
    fn script_error(&mut self, thrown: &Value, file: &str, jsxbin: bool) -> ScriptError {
        let line = self.vm.throw_line;
        let (message, line, number) = match thrown {
            Value::Object(o) if self.vm.heap.get(*o).class == heap::Class::Error => {
                let text = self.display(thrown);
                let own_number = |key| match self.vm.get_own(*o, heap::Key::Atom(key)) {
                    Some(Value::Number(n)) => Some(n as u32),
                    _ => None,
                };
                let l = own_number(self.vm.names.line);
                let number = own_number(self.vm.names.number);
                (text, l.unwrap_or(line), number)
            }
            other => (
                format!("Uncaught exception {}", self.display(other)),
                line,
                None,
            ),
        };
        ScriptError {
            message,
            line,
            file: file.to_owned(),
            number,
            jsxbin,
        }
    }

    /// A value as text (its `toString`, or a placeholder when that throws).
    pub fn display(&mut self, v: &Value) -> String {
        match self.vm.to_str(v) {
            Ok(s) => s.to_rust(),
            Err(_) => "[object]".into(),
        }
    }
}

/// Reserved (not committed) stack of the thread a script is read on: the
/// readers recurse once per nesting level.
const READ_STACK: usize = 256 << 20;

/// Runs `f` on a thread with [`READ_STACK`], whichever thread asks.
fn with_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("bae-extendscript-read".into())
            .stack_size(READ_STACK)
            .spawn_scoped(scope, f)
            .expect("spawn the script reader")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// Local only (temporary): the ops of `source` and its functions.
pub fn zz_disassemble(source: &str) -> String {
    let script = parser::parse(source).unwrap();
    let mut atoms = heap::Atoms::default();
    let code = compile::compile_script(&script, &mut atoms).unwrap();
    fn dump(c: &compile::Code, out: &mut String, depth: usize) {
        out.push_str(&format!("{}-- code regs {} consts {:?}\n", "  ".repeat(depth), c.registers, c.consts));
        for (i, op) in c.ops.iter().enumerate() { out.push_str(&format!("{}{i:3} {op:?}\n", "  ".repeat(depth))); }
        for f in &c.functions { dump(f, out, depth + 1); }
    }
    let mut out = format!("size Op {} Value {}\n", std::mem::size_of::<compile::Op>(), std::mem::size_of::<heap::Value>());
    dump(&code, &mut out, 0);
    out
}

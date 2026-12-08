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
pub mod heap;
pub mod jsxbin;
mod lexer;
mod number;
mod parser;
pub mod vm;

pub use heap::{Obj, Value};
pub use parser::{SyntaxError, parse};
pub use vm::{ErrorKind, NativeCall, NativeFn, Vm};

/// An error a script ended with.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    /// As AE shows it (`ReferenceError: x is undefined`).
    pub message: String,
    pub line: u32,
    pub file: String,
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
        let hidden = jsxbin::is_jsxbin(source);
        let script = if hidden {
            jsxbin::read(source).map_err(|message| ScriptError {
                message,
                line: 0,
                file: file.to_owned(),
            })?
        } else {
            parse(source).map_err(|e| ScriptError {
                message: format!("SyntaxError: {}", e.message),
                line: e.line,
                file: file.to_owned(),
            })?
        };
        let code = compile::compile_script(&script, &mut self.vm.atoms, hidden).map_err(|e| {
            ScriptError {
                message: format!("SyntaxError: {}", e.message),
                line: e.line,
                file: file.to_owned(),
            }
        })?;
        self.vm.file = file.into();
        self.vm
            .run_script(code)
            .map_err(|thrown| self.script_error(&thrown, file))
    }

    /// A thrown value as an error: an Error's name, message and line.
    fn script_error(&mut self, thrown: &Value, file: &str) -> ScriptError {
        let line = self.vm.throw_line;
        let (message, line) = match thrown {
            Value::Object(o) if self.vm.heap.get(*o).class == heap::Class::Error => {
                let text = self.display(thrown);
                let l = self
                    .vm
                    .get_own(*o, heap::Key::Atom(self.vm.names.line))
                    .and_then(|v| match v {
                        Value::Number(n) => Some(n as u32),
                        _ => None,
                    });
                (text, l.unwrap_or(line))
            }
            other => (format!("Uncaught exception {}", self.display(other)), line),
        };
        ScriptError {
            message,
            line,
            file: file.to_owned(),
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

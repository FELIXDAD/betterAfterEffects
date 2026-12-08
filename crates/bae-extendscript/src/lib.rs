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
pub mod jsxbin;
mod lexer;
mod parser;

pub use parser::{SyntaxError, parse};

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

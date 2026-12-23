//! What the runner tells BAE's log about what it could not give the
//! plug-in: a suite (name and version) it does not have, a callback it has
//! no function for, a call one of its functions refused. Each is said once
//! per process, with what the plug-in was doing then, so a plug-in that
//! gives up (`SMART_RENDER failed (515)`) can be read against the lines
//! before.

use std::collections::HashSet;
use std::sync::Mutex;

/// Writes `line` (and what the plug-in is doing) to the error output the
/// first time `key` comes.
pub(crate) fn once(key: Key, line: impl FnOnce() -> String) {
    static SAID: Mutex<Option<HashSet<Key>>> = Mutex::new(None);
    let first = SAID
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(key);
    if first {
        eprintln!("bae-aex-runner: {}{}", line(), during());
    }
}

/// The suites the plug-in asked for and did not get, since the last
/// [`take_missed`].
static MISSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The plug-in asked for `suite` (`PF Foo Suite v2`), which there is not.
pub(crate) fn missed(suite: &str) {
    let mut missed = MISSED.lock().unwrap_or_else(|e| e.into_inner());
    if !missed.iter().any(|m| m == suite) {
        missed.push(suite.to_owned());
    }
}

/// The suites [`missed`] since the last call, each once.
pub(crate) fn take_missed() -> Vec<String> {
    std::mem::take(&mut MISSED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// For tests: the suites that are missed are one list for all, so one at a time
/// asks for some there are not.
#[cfg(test)]
pub(crate) fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The plug-in asked for `what` at another time than the frame's, where it may be
/// something else (it is animated): BAE has only the frame's and gives that. A
/// frame of a plug-in that is refused it would show without the effect.
pub(crate) fn as_now(what: &str) {
    once(Key::Text(format!("as now: {what}")), || {
        format!("{what} at another time: it got the one of the frame")
    });
}

/// What a line is said once for.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    /// A text: a suite and version, a callback.
    Text(String),
    /// A place in the runner's code (file, line, column).
    Place(&'static str, u32, u32),
}

/// ` during SMART_RENDER`: what the plug-in is doing, or nothing.
fn during() -> String {
    crate::crash::now()
        .map(|what| format!(" during {what}"))
        .unwrap_or_default()
}

/// Returns `code` for a call the runner refuses, and says so once for
/// each place in the runner that refuses (`host.rs:1227`).
#[track_caller]
pub(crate) fn refused(code: i32) -> i32 {
    let at = std::panic::Location::caller();
    once(Key::Place(at.file(), at.line(), at.column()), || {
        format!(
            "refused a call from the plug-in ({}:{}, error {code})",
            short_path(at.file()),
            at.line()
        )
    });
    code
}

/// A source path from the crate's `src` on (`aegp/items.rs`).
fn short_path(file: &str) -> String {
    let file = file.replace('\\', "/");
    match file.rsplit_once("src/") {
        Some((_, rest)) => rest.to_owned(),
        None => file,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_said_where_it_happened() {
        assert_eq!(
            short_path("crates/bae-aex-runner/src/aegp/items.rs"),
            "aegp/items.rs"
        );
        assert_eq!(short_path(r"crates\bae-aex-runner\src\host.rs"), "host.rs");
        // The code is handed back, whatever was said.
        assert_eq!(refused(516), 516);
        assert_eq!(refused(516), 516);
    }
}

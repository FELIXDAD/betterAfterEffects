//! Stress tests: what evaluators that follow the edits give, against new ones
//! that evaluate everything from the project as it is.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Every how many evaluations one is checked; 0: none.
pub static EVERY: AtomicU64 = AtomicU64::new(0);
/// Evaluations so far, and those checked.
static COUNT: AtomicU64 = AtomicU64::new(0);
pub static CHECKED: AtomicU64 = AtomicU64::new(0);
static WRONG: Mutex<Vec<String>> = Mutex::new(Vec::new());

thread_local! {
    static CHECKING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn due() -> bool {
    let every = EVERY.load(Ordering::Relaxed);
    every != 0
        && !CHECKING.get()
        && COUNT.fetch_add(1, Ordering::Relaxed).is_multiple_of(every)
        && CHECKED.fetch_add(1, Ordering::Relaxed) < u64::MAX
}

pub(crate) fn unchecked<R>(f: impl FnOnce() -> R) -> R {
    CHECKING.set(true);
    let out = f();
    CHECKING.set(false);
    out
}

/// Whether `a` and `b` say the same, without either written out: a comp of
/// hundreds of layers is many megabytes of text.
pub(crate) fn same(a: &dyn std::fmt::Debug, b: &dyn std::fmt::Debug) -> bool {
    use std::fmt::Write;
    use std::hash::Hasher;
    struct Digest(std::collections::hash_map::DefaultHasher);
    impl Write for Digest {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let digest = |v: &dyn std::fmt::Debug| {
        let mut digest = Digest(Default::default());
        write!(digest, "{v:?}").expect("a hasher takes everything");
        digest.0.finish()
    };
    digest(a) == digest(b)
}

/// What was wrong since the last call.
pub fn take() -> Vec<String> {
    std::mem::take(&mut WRONG.lock().unwrap())
}

pub(crate) fn wrong(what: &str, kept: &str, anew: &str) {
    let (a, b): (Vec<_>, Vec<_>) = (kept.lines().collect(), anew.lines().collect());
    let at = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let part = |l: &[&str]| {
        let from = at.saturating_sub(4).min(l.len());
        let lines = &l[from..(at + 3).min(l.len())];
        lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ")
    };
    let thread = std::thread::current().name().unwrap_or("").to_owned();
    let mut all = WRONG.lock().unwrap();
    if all.len() < 40 {
        all.push(format!(
            "{what} [{thread}]: kept `{}`, anew `{}` ({} and {} lines)",
            part(&a),
            part(&b),
            a.len(),
            b.len()
        ));
    }
}

//! ExtendScript a plug-in runs while a person uses it (AEGP_ExecuteScript in a click on
//! its own control, for a changed parameter, in its dialog): the thread that waits for
//! the plug-in hands it to the one the project is on, as AE runs them on its main thread.

use std::sync::OnceLock;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use bae_aex_host::ipc::ScriptOutcome;
use parking_lot::Mutex;

/// A script that waits to be run.
struct Asked {
    number: u64,
    plugin: String,
    source: String,
    answer: Sender<ScriptOutcome>,
}

static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());

/// The thread that runs them ([`serve`]), and how it is woken.
static RUNS: OnceLock<(ThreadId, Box<dyn Fn() + Send + Sync>)> = OnceLock::new();

/// How long a script waits for that thread to come by: it may wait for something itself.
const TAKEN_WITHIN: Duration = Duration::from_secs(10);

/// This thread gives plug-ins idle time ([`super::idle`]), where their scripts run;
/// `wake` has it do so soon.
pub fn run_here(wake: impl Fn() + Send + Sync + 'static) {
    let _ = RUNS.set((std::thread::current().id(), Box::new(wake)));
}

/// Has that thread come by.
pub(super) fn wake() {
    if let Some((_, wake)) = RUNS.get() {
        wake();
    }
}

/// Runs `source` for `plugin` and waits for what it gives.
pub(super) fn run(plugin: &str, source: &str) -> ScriptOutcome {
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let refused = |why: &str| (Err(why.to_owned()), 0);
    let Some((thread, wake)) = RUNS.get() else {
        return refused("BAE runs no scripts here");
    };
    if *thread == std::thread::current().id() {
        return refused("BAE waits for the plug-in and cannot run a script now");
    }
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (answer, answered) = channel();
    ASKED.lock().push(Asked {
        number,
        plugin: plugin.to_owned(),
        source: source.to_owned(),
        answer,
    });
    wake();
    let since = Instant::now();
    loop {
        match answered.recv_timeout(Duration::from_millis(200)) {
            Ok(outcome) => return outcome,
            Err(RecvTimeoutError::Disconnected) => return refused("the script was not finished"),
            Err(RecvTimeoutError::Timeout) if since.elapsed() > TAKEN_WITHIN => {
                // (One that runs may take its time.)
                let mut asked = ASKED.lock();
                if let Some(at) = asked.iter().position(|a| a.number == number) {
                    asked.remove(at);
                    return refused("BAE did not come to run the script");
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Runs the scripts that wait: `script` gets the plug-in's name and the source.
pub(super) fn serve(script: &mut dyn FnMut(&str, &str) -> ScriptOutcome) {
    loop {
        // (Without the lock while one runs.)
        let Some(asked) = ({
            let mut all = ASKED.lock();
            (!all.is_empty()).then(|| all.remove(0))
        }) else {
            return;
        };
        let _ = asked.answer.send(script(&asked.plugin, &asked.source));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_runs_on_the_thread_that_serves() {
        let (woken, wakes) = channel();
        let woken = Mutex::new(woken);
        run_here(move || woken.lock().send(()).unwrap());
        // The one that runs them cannot wait for one.
        assert!(run("Here", "1").0.is_err());

        let clicked = std::thread::spawn(|| run("Effect", "app.version"));
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        serve(&mut |plugin, source| (Ok(format!("{plugin} ran {source}")), 7));
        let outcome = clicked.join().unwrap();
        assert_eq!(outcome, (Ok("Effect ran app.version".into()), 7));
        serve(&mut |_, _| unreachable!("it ran once"));
    }
}

//! Idle time for the registered plug-ins (AEGP idle hooks). AE runs the hooks on its main
//! thread and stands still for as long as they take. BAE does not: a plug-in has its idle
//! time on a thread of its own, only the scripts it runs then go to the thread the project
//! is on ([`scripts`]). That one never waits for a plug-in which may wait for it: a frame
//! it wants of one that has its idle time is drawn afterwards, or on another thread.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::{Relaxed, SeqCst};

use bae_aex_host::ipc::ScriptOutcome;
use parking_lot::MutexGuard;

use super::*;

/// The active comp and the project's stamp.
pub(super) type Seen = (Option<u32>, u64);

/// Why the user interface's thread does not get what it asks a plug-in for.
pub(super) const BUSY: &str = "the plug-in has its idle time";

/// How long that thread waits first: most hooks are done sooner.
const BRIEF: Duration = Duration::from_millis(8);

/// Hooks that take so long are in the log: at once when one takes twice as long as said
/// before, else after a minute.
const SLOW: Duration = Duration::from_millis(250);
const SAID_FOR: Duration = Duration::from_secs(60);

/// How long a plug-in that asks for its next idle time at once waits for it: AE's come some
/// thirty times a second.
const AGAIN: Duration = Duration::from_millis(33);

/// Hooks that did not come to an end so many times in a row are not run again.
const FAILURES: u8 = 3;

#[derive(Default)]
pub(super) struct Idles {
    /// It has its idle time now, or is about to.
    now: AtomicBool,
    /// The user interface's thread was turned away meanwhile: it draws again afterwards.
    awaited: AtomicBool,
    /// So was what plans a frame, which is not to be drawn as it is planned then.
    unplanned: AtomicBool,
    /// When it asked for more idle time, if it did the last time.
    again: Mutex<Option<Instant>>,
    /// How long the log said last that the hooks took, and when.
    said: Mutex<Option<(Duration, Instant)>>,
}

/// Runs the scripts of plug-ins that wait for it (`script` gets the plug-in's name and the
/// source, and gives the result as text or the error, and the project's stamp after it), and
/// gives those that asked for idle time some when the active comp or the project changed
/// since they last had it. Waits for none of them.
pub fn idle(
    active_comp: Option<&bae_render::effect::CompFacts>,
    stamp: u64,
    script: &mut dyn FnMut(&str, &str) -> ScriptOutcome,
) {
    scripts::serve(script);
    let comp = active_comp.map(|c| comp_info(c, 1.0));
    let effects = PLUGINS.lock();
    let effects: Vec<_> = effects
        .iter()
        .filter_map(std::sync::Weak::upgrade)
        .collect();
    for effect in effects {
        effect.plugin.give_idle_time(comp.as_ref(), stamp);
    }
}

impl Plugin {
    fn give_idle_time(self: &Arc<Self>, comp: Option<&CompInfo>, stamp: u64) {
        let seen = (comp.map(|c| c.id), stamp);
        // (One that renders is asked again the next time.)
        let wants = self.state.try_lock().is_some_and(|state| {
            state.idle
                && state.idled != Some(seen)
                && state.idle_failures < FAILURES
                && state.runner.as_ref().is_some_and(|r| r.alive())
        });
        let soon = self
            .idles
            .again
            .lock()
            .is_some_and(|at| at.elapsed() < AGAIN);
        if !wants || soon || self.idles.now.swap(true, SeqCst) {
            return;
        }
        let (plugin, comp) = (self.clone(), comp.cloned());
        let spawned = std::thread::Builder::new()
            .name("bae-aex-idle".into())
            .spawn(move || {
                plugin.have_idle_time(comp.as_ref(), stamp);
                plugin.idles.now.store(false, SeqCst);
                if plugin.idles.again.lock().is_some() {
                    std::thread::sleep(AGAIN);
                }
                if plugin.idles.awaited.swap(false, SeqCst) {
                    bae_gpu::warm_up::request_redraw();
                }
                // (What changed meanwhile it has not seen.)
                scripts::wake();
            });
        if let Err(e) = spawned {
            tracing::debug!("{}: no idle time: {e}", self.name);
            self.idles.now.store(false, SeqCst);
        }
    }

    fn have_idle_time(&self, comp: Option<&CompInfo>, stamp: u64) {
        let mut state = self.state.lock();
        let Some(runner) = state.runner.as_mut().filter(|r| r.alive()) else {
            return;
        };
        let (began, mut stamp_now) = (Instant::now(), stamp);
        let mut in_scripts = Duration::ZERO;
        let done = runner.idle(comp, stamp, &mut |source| {
            let asked = Instant::now();
            let (result, after) = scripts::run(&self.name, source);
            in_scripts += asked.elapsed();
            // (None if it was not run.)
            if after != 0 {
                stamp_now = after;
            }
            (result, stamp_now)
        });
        let took = began.elapsed();
        self.say_if_slow(took, in_scripts);
        let again = runner.wants_idle_again();
        let comp = comp.map(|c| c.id);
        match done {
            Ok(after) => {
                *self.idles.again.lock() = again.then(Instant::now);
                let had = (!again).then_some((comp, after));
                (state.idled, state.idle_failures) = (had, 0);
            }
            // The user wants to see what it asks: it starts again where they are, and asks in its
            // next idle time. (Nobody else gets hold of it before.)
            Err(RunnerError::Unseen) => {
                (state.runner, state.memory) = (None, None);
                if let Err(e) = self.start_own(&mut state) {
                    tracing::warn!("{}: it did not start again: {e}", self.name);
                }
                state.note_use(Instant::now());
                start_reclaimer();
            }
            Err(e) => {
                state.idled = Some((comp, stamp));
                state.idle_failures += 1;
                let last = match state.idle_failures {
                    FAILURES => ", and it gets no more",
                    _ => "",
                };
                tracing::warn!(
                    "{}: idle time: {e} (after {} ms){last}",
                    self.name,
                    took.as_millis()
                );
            }
        }
    }

    fn say_if_slow(&self, took: Duration, in_scripts: Duration) {
        let mut said = self.idles.said.lock();
        let known =
            |(before, at): (Duration, Instant)| took < 2 * before && at.elapsed() < SAID_FOR;
        if took < SLOW || said.is_some_and(known) {
            return;
        }
        *said = Some((took, Instant::now()));
        tracing::warn!(
            "{}: its idle hooks took {} ms, {} of them for its scripts; BAE went on meanwhile",
            self.name,
            took.as_millis(),
            in_scripts.as_millis()
        );
    }

    /// The state, to ask the plug-in for something about a frame: soon, or not at all
    /// ([`BUSY`]), on the user interface's thread while the plug-in has its idle time.
    pub(super) fn state_for_a_frame(&self) -> Result<MutexGuard<'_, State>, String> {
        let idles = &self.idles;
        if !bae_render::is_interactive_thread() || !idles.now.load(SeqCst) {
            return Ok(self.state.lock());
        }
        // (It has waited for this frame.)
        let wait = match idles.unplanned.load(Relaxed) {
            true => Duration::ZERO,
            false => BRIEF,
        };
        if let Some(state) = self.state.try_lock_for(wait) {
            return Ok(state);
        }
        idles.unplanned.store(true, Relaxed);
        idles.awaited.store(true, SeqCst);
        if !idles.now.load(SeqCst) {
            bae_gpu::warm_up::request_redraw();
        }
        Err(BUSY.into())
    }

    /// Not where the plug-in was turned away from when the frame was planned: it is planned
    /// again.
    pub(super) fn planned_with_it(&self) -> Result<(), RenderError> {
        if !bae_render::is_interactive_thread() || !self.idles.unplanned.swap(false, Relaxed) {
            return Ok(());
        }
        bae_gpu::warm_up::request_redraw();
        Err(RenderError::Unfinished(BUSY.into()))
    }
}

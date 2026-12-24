//! What Illustrator copied, fetched before anybody pastes it. Illustrator makes its data only when a
//! program asks for them, which takes a second for a large drawing; in front of BAE's window that
//! time passes before the user presses the keys.

use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use super::Source;

/// The window is in front this long before anything is fetched: it may only be passed on the way to
/// another one (Alt+Tab).
const SETTLED: Duration = Duration::from_millis(150);

/// The copy that is fetched, or was, and which copy is the last one.
#[derive(Default)]
pub(super) struct Ahead {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// The system clipboard's number at the last Copy in BAE.
    own: Option<u64>,
    /// Something was copied in BAE while Illustrator's data were fetched. That may still raise the
    /// clipboard's number, so `own` is what it is when it is done.
    copied_here: bool,
    fetching: bool,
    /// The number of the copy that was fetched last, or found to be nothing to fetch.
    looked: Option<u64>,
    fetched: Option<(u64, Vec<u8>)>,
    /// Since when a window of BAE is in front.
    front: Option<Instant>,
    /// Rises whenever one comes to the front or leaves it, and with each paste: who waited to
    /// fetch something does not do it then.
    turn: u64,
}

impl Ahead {
    pub fn own(&self) -> Option<u64> {
        self.state.lock().own
    }

    /// What was copied in BAE is not there any more.
    pub fn forget_own(&self) {
        let mut state = self.state.lock();
        (state.own, state.copied_here) = (None, false);
    }

    /// Something was copied in BAE. Does not wait for what is being fetched.
    pub fn copied_here(&self, source: &dyn Source) {
        let mut state = self.state.lock();
        if state.fetching {
            state.copied_here = true;
        } else {
            state.own = source.sequence();
        }
    }

    /// Whether another program's artwork is what was copied last.
    pub fn is_last(&self, source: &dyn Source) -> bool {
        let state = self.state.lock();
        let (now, artwork) = source.glance();
        artwork && now.is_some() && now != state.own && !(state.fetching && state.copied_here)
    }

    /// A window of BAE came to the front, or left it.
    pub fn window(self: &Arc<Self>, front: bool, source: &Arc<dyn Source>) {
        let turn = {
            let mut state = self.state.lock();
            state.front = front.then(Instant::now);
            state.turn += 1;
            state.turn
        };
        if !front || !source.makes_what_is_asked_for() {
            return;
        }
        let (ahead, source) = (self.clone(), source.clone());
        let fetch = move || {
            std::thread::sleep(SETTLED);
            ahead.fetch(turn, &*source);
        };
        // (Without the thread it is fetched when it is pasted.)
        let _ = std::thread::Builder::new()
            .name("fetch artwork".into())
            .spawn(fetch);
    }

    fn fetch(&self, turn: u64, source: &dyn Source) {
        // (While a slow frame is drawn, BAE does not know yet that it left the front.)
        if !source.is_in_front() {
            return;
        }
        {
            let mut state = self.state.lock();
            if state.turn != turn || state.fetching {
                return;
            }
            state.fetching = true;
        }
        let (now, artwork) = source.glance();
        let new = {
            let mut state = self.state.lock();
            // Another copy is there: this one is of no use to anybody.
            state.fetched.take_if(|(of, _)| Some(*of) != now);
            artwork && now.is_some() && now != state.looked && now != state.own
        };
        let asked = Instant::now();
        let fetched = (new && source.makes_what_is_asked_for())
            .then(|| source.native_ahead())
            .flatten();
        if let Some((_, data)) = &fetched {
            let (ms, bytes) = (asked.elapsed().as_millis(), data.len());
            tracing::info!(
                "fetched what Illustrator copied before it is pasted: {ms} ms, {bytes} bytes"
            );
        }
        let number = source.sequence();
        let mut state = self.state.lock();
        if new {
            state.looked = fetched.as_ref().map(|(of, _)| *of).or(now);
            state.fetched = fetched;
        }
        if std::mem::take(&mut state.copied_here) {
            state.own = number;
        }
        state.fetching = false;
        self.changed.notify_all();
    }

    /// Illustrator's data for a paste, if they were fetched already or are being fetched: then it
    /// waits for them. They are not kept after it, Windows has them now.
    pub fn take(&self, source: &dyn Source) -> Option<Vec<u8>> {
        let mut state = self.state.lock();
        // (Whoever still waits to fetch them comes too late.)
        state.turn += 1;
        let front = state.front.map(|since| since.elapsed().as_millis());
        let (under_way, asked) = (state.fetching, Instant::now());
        while state.fetching {
            self.changed.wait(&mut state);
        }
        let fetched = state.fetched.take();
        drop(state);
        let data = fetched.filter(|(of, _)| source.sequence() == Some(*of));
        let how = match (&data, under_way) {
            (None, _) => "no".to_owned(),
            (Some(_), false) => "yes".to_owned(),
            (Some(_), true) => format!("under way, {} ms more", asked.elapsed().as_millis()),
        };
        let front = front.map_or("?".to_owned(), |ms| ms.to_string());
        tracing::info!(
            "Paste: {front} ms after the window came to the front, fetched before: {how}"
        );
        data.map(|(_, data)| data)
    }

    /// The copy `of` was read for a paste: it is not fetched again.
    pub fn was_read(&self, of: Option<u64>) {
        self.state.lock().looked = of;
    }
}

//! What Illustrator copied, fetched and read before anybody pastes it. Illustrator makes its data only
//! when a program asks for them, which takes a second for a large drawing, and reading images takes
//! a tenth of one; in front of BAE's window that time passes before the user presses the keys.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_interop_ai::{Copied, read_native};
use parking_lot::{Condvar, Mutex};

use super::Source;
use super::pictures::Packed;

/// The window is in front this long before anything is fetched: it may only be passed on the way to
/// another one (Alt+Tab).
const SETTLED: Duration = Duration::from_millis(150);

/// The copy that is fetched, or was, and which copy is the last one.
#[derive(Default)]
pub(crate) struct Ahead {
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
    /// How often something was copied in BAE: only the last copy goes to other programs.
    copies: u64,
    /// It is being put on the system clipboard, whose number rises then.
    offering: bool,
    /// The number of the copy that was fetched last, or found to be nothing to fetch.
    looked: Option<u64>,
    fetched: Option<Fetched>,
    reading: bool,
    /// Since when a window of BAE is in front.
    front: Option<Instant>,
    /// Rises whenever one comes to the front or leaves it, and with each paste: who waited to
    /// fetch something does not do it then.
    turn: u64,
}

/// Illustrator's data of the copy `of`.
struct Fetched {
    of: u64,
    data: Vec<u8>,
    read: Option<Read>,
}

/// What was made of them.
pub(super) struct Read {
    /// By [`read_native`].
    pub copied: Result<Copied, String>,
    pub packed: Packed,
}

/// Gives the memory of images back on a thread of its own: that takes Windows milliseconds.
fn drop_aside<T: Send + 'static>(what: Option<T>) {
    if let Some(what) = what {
        let aside = std::thread::Builder::new().name("forget artwork".into());
        let _ = aside.spawn(move || drop(what));
    }
}

/// Ends the reading also where that panics: a paste waits for it.
struct Reading<'a>(&'a Ahead);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.state.lock().reading = false;
        self.0.changed.notify_all();
    }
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
        state.copies += 1;
        if state.fetching || state.offering {
            state.copied_here = true;
        } else {
            state.own = source.sequence();
        }
    }

    /// Whether another program's artwork is what was copied last.
    pub fn is_last(&self, source: &dyn Source) -> bool {
        let state = self.state.lock();
        let (now, artwork) = source.glance();
        let waits = state.fetching && state.copied_here || state.offering;
        artwork && now.is_some() && now != state.own && !waits
    }

    /// For [`Self::offer`], when something was copied in BAE just now.
    pub fn turn_to_offer(&self) -> u64 {
        self.state.lock().copies
    }

    /// Puts `data`, made of what was copied at `turn`, on the system clipboard. Not if something
    /// else was copied since, here or elsewhere. Whether they are there.
    pub fn offer(&self, turn: u64, source: &dyn Source, data: [Vec<u8>; 2]) -> bool {
        let at = {
            let mut state = self.state.lock();
            while state.fetching {
                self.changed.wait(&mut state);
            }
            if state.copies != turn || state.offering {
                return false;
            }
            state.offering = true;
            state.own
        };
        let put = source.offer(data, at);
        // (Asked without the lock: another thread may have the clipboard.)
        let now = put.or_else(|| source.sequence());
        let mut state = self.state.lock();
        state.offering = false;
        if put.is_some() || std::mem::take(&mut state.copied_here) {
            state.own = now;
            state.copied_here = false;
        }
        self.changed.notify_all();
        put.is_some()
    }

    /// A window of BAE came to the front, or left it.
    pub fn window(self: &Arc<Self>, front: bool, source: &Arc<dyn Source>) {
        let turn = {
            let mut state = self.state.lock();
            state.front = front.then(Instant::now);
            state.turn += 1;
            // (The images in it take memory. They are read again when the window is back.)
            let read = state.fetched.as_mut().filter(|_| !front);
            let read = read.and_then(|f| f.read.take());
            drop_aside(read);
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
            while state.reading {
                self.changed.wait(&mut state);
            }
            if state.turn != turn || state.fetching {
                return;
            }
            state.fetching = true;
        }
        let (now, artwork) = source.glance();
        let new = {
            let mut state = self.state.lock();
            // Another copy is there: this one is of no use to anybody.
            drop_aside(state.fetched.take_if(|f| Some(f.of) != now));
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
            state.fetched = fetched.map(|(of, data)| Fetched {
                of,
                data,
                read: None,
            });
        }
        if std::mem::take(&mut state.copied_here) {
            state.own = number;
        }
        state.fetching = false;
        let front = state.front.is_some();
        let unread = state.fetched.take_if(|f| front && f.read.is_none());
        state.reading = unread.is_some();
        self.changed.notify_all();
        drop(state);
        if let Some(unread) = unread {
            self.read(unread);
        }
    }

    /// Reads `fetched`, and gives it back; `state.reading` is on until then.
    fn read(&self, mut fetched: Fetched) {
        let reading = Reading(self);
        let began = Instant::now();
        let copied = read_native(&fetched.data);
        let packed = copied.as_ref().map(Packed::of).unwrap_or_default();
        let ms = began.elapsed().as_millis();
        tracing::info!("read what Illustrator copied before it is pasted: {ms} ms");
        {
            let mut state = self.state.lock();
            // (Where the window left the front meanwhile, nobody keeps it.)
            fetched.read = (state.front.is_some()).then_some(Read { copied, packed });
            state.fetched = Some(fetched);
        }
        drop(reading);
    }

    /// Illustrator's data for a paste, and what was read of them, if they were fetched already or
    /// are being fetched: then it waits for them. They are not kept after it, Windows has them now.
    pub fn take(&self, source: &dyn Source) -> Option<(Vec<u8>, Option<Read>)> {
        let mut state = self.state.lock();
        // (Whoever still waits to fetch them comes too late.)
        state.turn += 1;
        let front = state.front.map(|since| since.elapsed().as_millis());
        let (fetching, asked) = (state.fetching, Instant::now());
        while state.fetching {
            self.changed.wait(&mut state);
        }
        let reading = state.reading;
        while state.reading {
            self.changed.wait(&mut state);
        }
        let fetched = state.fetched.take();
        drop(state);
        let fetched = fetched.filter(|f| source.sequence() == Some(f.of));
        let ms = asked.elapsed().as_millis();
        let how = match &fetched {
            None => "no".to_owned(),
            Some(_) if fetching => format!("under way, {ms} ms more"),
            Some(_) if reading => format!("yes, read {ms} ms later"),
            Some(f) if f.read.is_some() => "yes, and read".to_owned(),
            Some(_) => "yes".to_owned(),
        };
        let front = front.map_or("?".to_owned(), |ms| ms.to_string());
        tracing::info!(
            "Paste: {front} ms after the window came to the front, fetched before: {how}"
        );
        fetched.map(|f| (f.data, f.read))
    }

    #[cfg(test)]
    pub fn is_read(&self) -> bool {
        let state = self.state.lock();
        state.fetched.as_ref().is_some_and(|f| f.read.is_some())
    }

    /// The copy `of` was read for a paste: it is not fetched again.
    pub fn was_read(&self, of: Option<u64>) {
        self.state.lock().looked = of;
    }
}

//! Windows that plug-ins open though the user did not click on anything of theirs: a picture
//! while they load, a question, an error. On Windows the processes that read plug-ins and
//! draw with them run where nobody sees their windows ([`bae_platform::unseen`]), so none
//! comes over BAE's or takes the keyboard. One that stays open waits for the user, though:
//! BAE says so ([`waiting`]), and once they want to see it ([`show`]) the plug-in starts
//! again where they do.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
#[cfg(windows)]
use std::time::{Duration, Instant};

/// A plug-in that has a window open and does not go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    /// Its file.
    pub plugin: PathBuf,
    /// What is written in the window.
    pub says: String,
    /// It is a message box: it goes once it is answered. Another window that is open for long
    /// probably waits, too.
    pub asks: bool,
}

static WAITING: Mutex<Vec<(u64, Waiting)>> = Mutex::new(Vec::new());
/// The plug-ins whose next process is to be where the user is.
static SHOWN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CHANGED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn lock<T>(what: &'static Mutex<T>) -> MutexGuard<'static, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Somebody sits at the screen: plug-ins that wait for them are waited for, and `changed` is
/// called when [`waiting`] is another list. Without this they are stopped as those that are
/// stuck.
pub fn watch(changed: impl Fn() + Send + Sync + 'static) {
    let _ = CHANGED.set(Box::new(changed));
}

/// The plug-ins that wait for the user, the first one first.
pub fn waiting() -> Vec<Waiting> {
    lock(&WAITING).iter().map(|(_, w)| w.clone()).collect()
}

/// The user wants to see the window of `plugin`, which waits for them.
pub fn show(plugin: &Path) {
    let mut shown = lock(&SHOWN);
    if !shown.iter().any(|p| p == plugin) {
        shown.push(plugin.to_owned());
    }
}

/// The HWND of what stands in for BAE's main window where nobody sees what a plug-in opens.
pub fn unseen_owner() -> usize {
    #[cfg(windows)]
    return bae_platform::unseen::owner();
    #[cfg(not(windows))]
    0
}

/// Whether the user is to see the windows of the process that starts for `plugin` now.
pub(crate) fn take_shown(plugin: &Path) -> bool {
    let mut shown = lock(&SHOWN);
    let before = shown.len();
    shown.retain(|p| p != plugin);
    shown.len() < before
}

/// When the user is to see a window that a plug-in opens where they do not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shows {
    /// Once they say so: they are told of one that waits for them.
    #[default]
    Asked,
    /// At once: they clicked on what opened it.
    AtOnce,
}

/// What a runner has open while BAE waits for its answer.
#[derive(Default)]
pub(crate) struct Open {
    #[cfg(windows)]
    looked: Option<Instant>,
    /// Since when it has which window open.
    #[cfg(windows)]
    since: Option<(Instant, usize)>,
    /// The windows it had open when it answered before: it does not wait in those.
    #[cfg(windows)]
    known: Vec<usize>,
    #[cfg(windows)]
    waits: Option<Waits>,
}

impl Open {
    /// Its plug-in waits for the user, as far as is known.
    pub(crate) fn any(&self) -> bool {
        #[cfg(windows)]
        return self.since.is_some();
        #[cfg(not(windows))]
        false
    }
}

#[cfg(windows)]
impl Open {
    /// How often it is looked for windows.
    const EVERY: Duration = Duration::from_millis(500);
    /// A message box waits for the user; another window that is open for longer than this
    /// probably does. (Plug-ins show their picture for a second or two.)
    const BOX: Duration = Duration::from_millis(500);
    const PICTURE: Duration = Duration::from_secs(5);

    /// The plug-in answered.
    pub(crate) fn answered(&mut self) {
        self.known
            .extend(self.since.take().map(|(_, window)| window));
        (self.looked, self.waits) = (None, None);
    }

    /// Looks at what the process `pid` of `plugin` has open. Whether the user is to see it
    /// and does not: they said so, or as `shows` has it.
    pub(crate) fn look(&mut self, pid: u32, plugin: &Path, unseen: bool, shows: Shows) -> bool {
        use bae_platform::unseen::{bring_forward, window_of};
        let now = Instant::now();
        let lately = |t: Instant| now.duration_since(t) < Self::EVERY;
        if CHANGED.get().is_none() || self.looked.is_some_and(lately) {
            return false;
        }
        self.looked = Some(now);
        let Some(window) = window_of(pid, unseen, &self.known) else {
            (self.since, self.waits) = (None, None);
            return false;
        };
        let new = self.since.is_none();
        let since = self.since.map_or(now, |(since, _)| since);
        self.since = Some((since, window.id));
        if !unseen {
            if new {
                bring_forward(pid, window.id);
            }
            return false;
        }
        if shows == Shows::AtOnce || lock(&SHOWN).iter().any(|p| p == plugin) {
            return true;
        }
        let picture = !window.asks && now.duration_since(since) < Self::PICTURE;
        let waits = !picture && now.duration_since(since) >= Self::BOX;
        if waits && self.waits.is_none() {
            tracing::info!("{} waits for the user: {}", plugin.display(), window.says);
            self.waits = Some(Waits::begin(plugin, window.says, window.asks));
        }
        false
    }
}

/// An entry of [`WAITING`], as long as this is there.
#[cfg(windows)]
struct Waits(u64);

#[cfg(windows)]
impl Waits {
    fn begin(plugin: &Path, says: String, asks: bool) -> Self {
        static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let waiting = Waiting {
            plugin: plugin.to_owned(),
            says,
            asks,
        };
        lock(&WAITING).push((number, waiting));
        changed();
        Waits(number)
    }
}

#[cfg(windows)]
impl Drop for Waits {
    fn drop(&mut self) {
        lock(&WAITING).retain(|(number, _)| *number != self.0);
        changed();
    }
}

#[cfg(windows)]
fn changed() {
    if let Some(changed) = CHANGED.get() {
        changed();
    }
}

//! Links to a shared folder or hub that are closing in the background.
//!
//! [`bae_sync::Connection::close`] returns at once; the link's own thread
//! then writes or sends what it still has, and only its result tells
//! whether that arrived (spec 7.7). Every link the document closes (Stop
//! Sharing, Work Offline, another project, sharing again, a save that left
//! the shared folder, the check before the project goes away) is kept here
//! until it is done: a failure is told, and quitting waits for the links
//! (one deadline for all of them) instead of dropping them.
//!
//! Then the project is put away: whoever closes a project that is one file
//! last puts everyone's edits into it and removes its team folder
//! ([`bae_sync::fold_with`]), or gives up its own ([`bae_sync::discard`]), on
//! a thread of its own. What did not work out is told, and tried again by
//! the next launch ([`super::put_away`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bae_model::WriteJob;
use bae_sync::{ClientId, Closing, Folded, Kept};

use super::put_away::{Pending, ToDo};
use super::saving::Progress;

/// One link closing in the background.
struct Link {
    closing: Closing,
    /// The shared place's name, for what is told about it.
    place: String,
    /// It is the open project's link and the project was not saved since:
    /// what it did not deliver is only in the open project.
    own: bool,
    /// It has nothing of ours to deliver (every edit of ours had reached
    /// the folder or hub): it is waited for like the others, so it lets go
    /// of the folder, but nobody is asked or told about it.
    idle: bool,
    /// Waited for once already (by the questions before quitting or
    /// closing the project): not waited for again.
    waited: bool,
}

/// The links still closing ([`super::Document`] keeps them).
#[derive(Default)]
pub(super) struct ClosingLinks {
    links: Vec<Link>,
    /// Projects closed, to be put away once the links are done.
    leaving: Vec<(PathBuf, HowToLeave, Option<super::blocks::Leaving>)>,
    /// Being put away; the sender goes when done.
    away: Vec<Away>,
    /// Where projects still to be put away are noted, for the next launch.
    pub pending: Pending,
    /// Called on a thread that put a project away.
    pub wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// What becomes of the edits since a closed project's last save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum HowToLeave {
    /// They go into its file.
    Keep,
    /// The user gave them up: this client's go, unless somebody else has the
    /// project open or edited it too.
    GiveUp(ClientId),
}

/// A project being put away.
struct Away {
    place: PathBuf,
    rx: mpsc::Receiver<PutAway>,
    progress: Arc<Progress>,
    /// Somebody else seemed to have it open, or it could not be written; tried
    /// again in a while.
    waiting: bool,
}

/// How putting a project away went.
#[derive(Clone, Debug)]
pub struct PutAway {
    pub place: PathBuf,
    /// `None`: its edits are not in its file, for this reason.
    pub failed: Option<NotPutAway>,
    /// It is tried again in a while.
    waiting: bool,
}

/// Why the last edits of a closed project are not in its file: they are in
/// the hidden folder next to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotPutAway {
    /// The file or its folder could not be written, or not in time.
    Failed,
    /// The file is not there any more.
    NoFile,
    /// Some of it cannot be read by this version of BAE.
    Unreadable,
}

/// Links that finished badly ([`ClosingLinks::poll`]).
#[derive(Default)]
pub(super) struct Failed {
    /// Their places' names.
    pub places: Vec<String>,
    /// One of them was the open project's own link.
    pub own: bool,
}

impl ClosingLinks {
    pub fn add(&mut self, closing: Closing, place: String, own: bool) {
        self.links.push(Link {
            closing,
            place,
            own,
            idle: false,
            waited: false,
        });
    }

    /// A link with nothing of ours to deliver (#737 review I).
    pub fn add_idle(&mut self, closing: Closing, place: String) {
        self.links.push(Link {
            closing,
            place,
            own: false,
            idle: true,
            waited: false,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// Projects closed are still being put away.
    pub fn putting_away(&self) -> bool {
        !self.leaving.is_empty() || self.away.iter().any(|a| !a.waiting)
    }

    /// The project at `place` is still being put away: opening it again waits.
    pub fn is_leaving(&self, place: &Path) -> bool {
        self.leaving.iter().any(|(p, ..)| p == place)
            || self.away.iter().any(|a| !a.waiting && a.place == place)
    }

    /// The project at `place` was closed. `blocks`: the pixels its edits need.
    pub fn put_away(
        &mut self,
        place: PathBuf,
        how: HowToLeave,
        blocks: Option<super::blocks::Leaving>,
    ) {
        self.pending.note(&place, &how);
        self.leaving.push((place, how, blocks));
        self.start_putting_away();
    }

    /// Projects an earlier run did not put away.
    pub fn put_away_pending(&mut self) {
        for ToDo { place, how } in self.pending.read() {
            self.leaving.push((place, how, None));
        }
        self.start_putting_away();
    }

    /// Once every link let go (one of them may be to the same project).
    fn start_putting_away(&mut self) {
        if !self.links.is_empty() {
            return;
        }
        for (place, how, blocks) in std::mem::take(&mut self.leaving) {
            let (done, rx) = mpsc::channel();
            let progress = Arc::<Progress>::default();
            let wake = self.wake.clone();
            let (to, job, pending) = (place.clone(), progress.clone(), self.pending.clone());
            let spawned = std::thread::Builder::new()
                .name("bae-put-away".into())
                .spawn(move || {
                    let tell = |result| {
                        let open = done.send(result).is_ok();
                        if let Some(wake) = &wake {
                            wake();
                        }
                        open
                    };
                    if let Some(blocks) = blocks {
                        blocks.write();
                    }
                    run(&to, &how, &job, &pending, tell);
                });
            match spawned {
                Ok(_) => self.away.push(Away {
                    place,
                    rx,
                    progress,
                    waiting: false,
                }),
                Err(error) => tracing::warn!("putting the project away: {error}"),
            }
        }
    }

    /// Projects put away since the last call, and those that could not be.
    pub fn take_put_away_results(&mut self) -> Vec<PutAway> {
        let mut results = Vec::new();
        self.away.retain_mut(|away| {
            loop {
                match away.rx.try_recv() {
                    Ok(result) => {
                        away.waiting = result.waiting;
                        results.push(result);
                    }
                    Err(mpsc::TryRecvError::Empty) => return true,
                    Err(mpsc::TryRecvError::Disconnected) => return false,
                }
            }
        });
        results
    }

    /// The projects being put away, to wait for; also those whose link did
    /// not finish closing. `blocks`: the open project's, closed after them.
    pub fn take_put_away(&mut self, blocks: super::blocks::Closing) -> PuttingAway {
        self.links.clear();
        self.start_putting_away();
        PuttingAway(std::mem::take(&mut self.away), blocks)
    }

    /// The open project was saved or replaced: no closing link decides any
    /// more whether it has unsaved changes.
    pub fn disown(&mut self) {
        for link in &mut self.links {
            link.own = false;
        }
    }

    /// The open project's own link is still closing.
    pub fn own_writing(&self) -> bool {
        self.links.iter().any(|l| l.own)
    }

    /// The places of the links still closing that are not the open
    /// project's own, and have something of ours to deliver.
    pub fn others_writing(&self) -> Vec<String> {
        self.links
            .iter()
            .filter(|l| !l.own && !l.idle)
            .map(|l| l.place.clone())
            .collect()
    }

    /// Wait until `deadline` for each link that was not waited for before
    /// and whose `own` mark `which` accepts (all of them together, not one
    /// deadline each).
    pub fn wait(&mut self, deadline: Instant, which: impl Fn(bool) -> bool) {
        for link in self.links.iter_mut().filter(|l| !l.waited && which(l.own)) {
            link.closing
                .wait(deadline.saturating_duration_since(Instant::now()));
            link.waited = true;
        }
    }

    /// Drop the links that are done (does not block); the ones that failed.
    pub fn poll(&mut self) -> Failed {
        let mut failed = Failed::default();
        self.links
            .retain_mut(|link| match link.closing.try_result() {
                None => true,
                Some(Ok(())) => false,
                Some(Err(error)) => {
                    tracing::warn!("closing the link to {}: {error}", link.place);
                    if !link.idle {
                        failed.own |= link.own;
                        failed.places.push(link.place.clone());
                    }
                    false
                }
            });
        self.start_putting_away();
        failed
    }
}

/// Projects being put away ([`super::Document::take_put_away`]).
#[must_use]
pub struct PuttingAway(Vec<Away>, super::blocks::Closing);

/// A process whose windows are gone stays for at least this long to put its
/// projects away.
const STAY: Duration = Duration::from_secs(60);
/// And for as long as copying the project's file takes at this speed (bytes a
/// second), slower than any network it is on: ended half way it would leave
/// gigabytes of half a file.
const SLOWEST: u64 = 4 << 20;
/// What a write that is stopped needs to clean up.
const STOPPED: Duration = Duration::from_secs(10);

impl PuttingAway {
    /// Wait for all of them, each for as long as its file may take. What is
    /// not done by then is stopped, without leaving anything half written:
    /// the edits stay in the hidden folder, and the next launch puts them into
    /// the file ([`super::put_away`]).
    pub fn wait(self) {
        let started = Instant::now();
        for away in self.0.iter().filter(|a| !a.waiting) {
            let size = std::fs::metadata(&away.place).map_or(0, |m| m.len());
            let deadline = started + STAY.max(Duration::from_secs(size / SLOWEST));
            if away.is_done_by(deadline) {
                continue;
            }
            tracing::warn!("{}: not put away in time", away.place.display());
            away.progress.cancel.store(true, Ordering::Release);
            away.is_done_by(Instant::now() + STOPPED);
        }
        self.1.close();
    }
}

impl Away {
    fn is_done_by(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        !matches!(
            self.rx.recv_timeout(left),
            Err(mpsc::RecvTimeoutError::Timeout)
        )
    }
}

/// A computer that crashed with the project open counts as having it open for
/// up to 40 seconds; then this one is the last. Until then a share may be back,
/// too, or whoever read footage in the file is done.
const LOOK_AGAIN: Duration = Duration::from_secs(45);
const LOOKS: u32 = 3;

/// Puts the project at `place` away. `tell` hears how it went, more than once
/// if somebody else has the project open; it says whether anybody listens.
fn run(
    place: &Path,
    how: &HowToLeave,
    progress: &Progress,
    pending: &Pending,
    tell: impl Fn(PutAway) -> bool,
) {
    let copied = |copied: u64, total: u64, _: &str| progress.report(copied, total);
    let job = WriteJob {
        progress: Some(&copied),
        cancel: Some(&progress.cancel),
    };
    for look in 1.. {
        let result = match how {
            HowToLeave::Keep => bae_sync::fold_with(place, job),
            HowToLeave::GiveUp(client) => bae_sync::discard(place, client, job),
        };
        let open = matches!(result, Ok(Folded::Open));
        let failed = match result {
            Ok(Folded::Nothing | Folded::Done { .. } | Folded::Open) => None,
            Ok(Folded::Kept(Kept::NoFile)) => Some(NotPutAway::NoFile),
            Ok(Folded::Kept(Kept::Unreadable | Kept::Footage)) => Some(NotPutAway::Unreadable),
            Err(_) => Some(NotPutAway::Failed),
        };
        match &result {
            Ok(folded) => tracing::debug!("{}: {folded:?}", place.display()),
            Err(error) => tracing::warn!(
                "{}: the edits stay in the folder next to it: {error}",
                place.display()
            ),
        }
        // What may pass is tried again: in a while, and by the next launch.
        // Another try at the rest would find the same.
        let again = open || failed == Some(NotPutAway::Failed);
        if !again || (open && look >= LOOKS) {
            pending.forget(place);
        }
        let listening = tell(PutAway {
            place: place.to_owned(),
            // Told once.
            failed: failed.filter(|_| look == 1 || !again),
            waiting: again && look < LOOKS,
        });
        if !again || look >= LOOKS || !listening {
            return;
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

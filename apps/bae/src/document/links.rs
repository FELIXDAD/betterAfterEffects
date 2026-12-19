//! Links to a shared folder or hub that are closing in the background.
//!
//! [`bae_sync::Connection::close`] returns at once; the link's own thread
//! then writes or sends what it still has, and only its result tells
//! whether that arrived (spec 7.7). Every link the document closes (Stop
//! Sharing, Work Offline, another project, sharing again, a save that left
//! the shared folder, the check before the project goes away) is kept here
//! until it is done: a failure is told, and quitting waits for the links
//! (one deadline for all of them) instead of dropping them.

use std::time::Instant;

use bae_sync::Closing;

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
pub(super) struct ClosingLinks(Vec<Link>);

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
        self.0.push(Link {
            closing,
            place,
            own,
            idle: false,
            waited: false,
        });
    }

    /// A link with nothing of ours to deliver (#737 review I).
    pub fn add_idle(&mut self, closing: Closing, place: String) {
        self.0.push(Link {
            closing,
            place,
            own: false,
            idle: true,
            waited: false,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The open project was saved or replaced: no closing link decides any
    /// more whether it has unsaved changes.
    pub fn disown(&mut self) {
        for link in &mut self.0 {
            link.own = false;
        }
    }

    /// The open project's own link is still closing.
    pub fn own_writing(&self) -> bool {
        self.0.iter().any(|l| l.own)
    }

    /// The places of the links still closing that are not the open
    /// project's own, and have something of ours to deliver.
    pub fn others_writing(&self) -> Vec<String> {
        self.0
            .iter()
            .filter(|l| !l.own && !l.idle)
            .map(|l| l.place.clone())
            .collect()
    }

    /// Wait until `deadline` for each link that was not waited for before
    /// and whose `own` mark `which` accepts (all of them together, not one
    /// deadline each).
    pub fn wait(&mut self, deadline: Instant, which: impl Fn(bool) -> bool) {
        for link in self.0.iter_mut().filter(|l| !l.waited && which(l.own)) {
            link.closing
                .wait(deadline.saturating_duration_since(Instant::now()));
            link.waited = true;
        }
    }

    /// Drop the links that are done (does not block); the ones that failed.
    pub fn poll(&mut self) -> Failed {
        let mut failed = Failed::default();
        self.0.retain_mut(|link| match link.closing.try_result() {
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
        failed
    }
}

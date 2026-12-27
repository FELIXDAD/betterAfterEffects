//! Work beside the interface that would be lost if BAE ended now: tracking, solving a
//! camera, carrying on a matte, freezing, filling, tracing, finding scene changes.

use std::sync::atomic::{AtomicUsize, Ordering};

static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Kept by such a thread as long as it works.
#[must_use = "it counts as long as it is kept"]
pub struct Working(());

impl Working {
    pub fn begin() -> Self {
        RUNNING.fetch_add(1, Ordering::Relaxed);
        Working(())
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether anything of it goes on.
pub fn working() -> bool {
    RUNNING.load(Ordering::Relaxed) > 0
}

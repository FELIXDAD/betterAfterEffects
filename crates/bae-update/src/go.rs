//! A download and what follows can be stopped, and held while BAE has something to do that it
//! would slow down: they are nothing anybody waits for.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

#[derive(Debug, Default)]
pub struct Go {
    stop: AtomicBool,
    hold: AtomicBool,
}

impl Go {
    pub fn stop(&self, stop: bool) {
        self.stop.store(stop, Relaxed);
    }

    pub fn hold(&self, hold: bool) {
        self.hold.store(hold, Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    pub(crate) fn paused(&self) -> bool {
        self.stopped() || self.hold.load(Relaxed)
    }

    /// Comes back when it may go on; an error when it is not to.
    pub fn wait(&self) -> io::Result<()> {
        while self.paused() {
            if self.stopped() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
}

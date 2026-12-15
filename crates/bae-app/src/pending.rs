//! Registrations still running in the background (a resource): code that
//! looks entries up by name, such as reading an AE project, waits for them,
//! so an entry on its way is not taken as missing.

use parking_lot::{Condvar, Mutex};
use std::sync::Arc;

/// How many background registrations are still running.
#[derive(Clone, Debug, Default)]
pub struct PendingRegistrations(Arc<(Mutex<usize>, Condvar)>);

/// One background registration; finished when dropped.
#[derive(Debug)]
pub struct Registering(PendingRegistrations);

impl PendingRegistrations {
    /// A registration starts.
    pub fn begin(&self) -> Registering {
        *self.0.0.lock() += 1;
        Registering(self.clone())
    }

    /// Blocks until no registration is running. Not on the UI thread.
    pub fn wait(&self) {
        let (count, done) = &*self.0;
        let mut n = count.lock();
        while *n > 0 {
            done.wait(&mut n);
        }
    }
}

impl Drop for Registering {
    fn drop(&mut self) {
        let (count, done) = &*self.0.0;
        *count.lock() -= 1;
        done.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn waiting_ends_when_the_last_registration_does() {
        let pending = PendingRegistrations::default();
        pending.wait();
        let (a, b) = (pending.begin(), pending.begin());
        let start = Instant::now();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            drop(a);
            std::thread::sleep(Duration::from_millis(30));
            drop(b);
        });
        pending.wait();
        assert!(start.elapsed() >= Duration::from_millis(60));
        t.join().unwrap();
    }
}

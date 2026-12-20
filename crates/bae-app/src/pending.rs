//! Background registrations needed while reading a project. The reader can
//! run a particular registration itself as soon as its names are known.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock, Weak};

type Job = Arc<LazyLock<(), Box<dyn FnOnce() + Send>>>;
type Index = HashMap<String, Job>;

/// Shared by project readers. Only the scanner keeps the index alive.
#[derive(Clone)]
pub struct PendingRegistrations(Arc<OnceLock<Weak<Index>>>);

/// The scanner publishes the names once, then runs the jobs in discovery order.
pub struct Registering {
    pending: PendingRegistrations,
}

impl PendingRegistrations {
    /// Create the reader and scanner before spawning the worker.
    pub fn start() -> (Self, Registering) {
        let pending = Self(Arc::default());
        (pending.clone(), Registering { pending })
    }

    /// Off the UI thread. Wait for discovery, then run or join only this job.
    pub fn resolve(&self, name: &str) {
        if let Some(index) = self.0.wait().upgrade()
            && let Some(job) = index.get(name)
        {
            LazyLock::force(job);
        }
    }
}

impl Registering {
    /// Names from the same source share one job, even when requested concurrently.
    pub fn run<F>(self, entries: impl IntoIterator<Item = (Vec<String>, F)>)
    where
        F: FnOnce() + Send + 'static,
    {
        let mut index = Index::new();
        let mut jobs = Vec::new();
        for (names, load) in entries {
            let job: Job = Arc::new(LazyLock::new(Box::new(load)));
            for name in names {
                index.insert(name, job.clone());
            }
            jobs.push(job);
        }
        let index = Arc::new(index);
        let _ = self.pending.0.set(Arc::downgrade(&index));
        for job in jobs {
            LazyLock::force(&job);
        }
    }
}

impl Drop for Registering {
    fn drop(&mut self) {
        // A failed spawn or discovery must also release readers.
        let _ = self.pending.0.set(Weak::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use std::time::Duration;

    #[test]
    fn requested_names_share_one_job_and_skip_unrelated_work() {
        let (pending, scanner) = PendingRegistrations::start();
        let (started, blocked) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let worker = std::thread::spawn(move || {
            let slow: Box<dyn FnOnce() + Send> = Box::new(move || {
                started.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
            });
            scanner.run([
                (vec!["unrelated".into()], slow),
                (
                    vec!["first".into(), "second".into()],
                    Box::new(move || {
                        count.fetch_add(1, Ordering::Relaxed);
                    }),
                ),
            ]);
        });
        blocked.recv().unwrap();
        pending.resolve("missing");
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        pending.resolve("second");
        pending.resolve("first");
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        resume.send(()).unwrap();
        worker.join().unwrap();
        pending.resolve("second");
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn failed_discovery_releases_readers() {
        let (pending, scanner) = PendingRegistrations::start();
        drop(scanner);
        pending.resolve("missing");
    }
}

//! Waiting for a system encoder that may never answer. How long it takes says
//! nothing: closing a movie of hours on a slow share, or on a computer that
//! is busy, takes minutes. What it writes does.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// An encoder that has written nothing for this long does not answer any more.
pub(crate) const UNANSWERED: Duration = Duration::from_secs(600);

/// Between two looks at the file.
const LOOK: Duration = Duration::from_millis(250);
/// The most one look counts: longer, the computer slept.
const AWAKE: Duration = Duration::from_secs(2);

/// Watches the file an encoder writes.
#[derive(Debug)]
pub(crate) struct Progress {
    path: PathBuf,
    /// Its size and time of change.
    seen: Option<(u64, Option<SystemTime>)>,
    looked: Instant,
    quiet: Duration,
}

impl Progress {
    pub fn of(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            seen: None,
            looked: Instant::now(),
            quiet: Duration::ZERO,
        }
    }

    /// How long nothing was written, the computer's sleep not counted.
    pub fn quiet(&mut self) -> Duration {
        if self.looked.elapsed() >= LOOK {
            self.look(self.looked.elapsed());
        }
        self.quiet
    }

    fn look(&mut self, since: Duration) {
        self.looked = Instant::now();
        let now = std::fs::metadata(&self.path)
            .ok()
            .map(|m| (m.len(), m.modified().ok()));
        if now == self.seen {
            self.quiet += since.min(AWAKE);
        } else {
            self.seen = now;
            self.quiet = Duration::ZERO;
        }
    }
}

/// Runs `work`, which writes `path`, on a thread of its own. `None` when it
/// has written nothing for `limit`: the thread stays behind then.
pub(crate) fn run<T: Send + 'static>(
    path: &Path,
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<Option<T>> {
    let (done, waiting) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("bae-media.finish".into())
        .spawn(move || {
            let _ = done.send(work());
        })?;
    let mut progress = Progress::of(path);
    loop {
        match waiting.recv_timeout(LOOK) {
            Ok(result) => return Ok(Some(result)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if progress.quiet() < limit => {}
            Err(_) => return Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Closing a movie takes long, but the file goes on growing.
    #[test]
    fn slow_work_that_writes_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.mov");
        let file = path.clone();
        let limit = Duration::from_millis(900);
        let started = Instant::now();
        let result = run(&path, limit, move || {
            for n in 1..=15 {
                std::thread::sleep(Duration::from_millis(200));
                std::fs::write(&file, vec![0; n * 1000]).unwrap();
            }
            "closed"
        });
        assert_eq!(result.unwrap(), Some("closed"));
        assert!(
            started.elapsed() > limit * 3,
            "it took longer than the limit"
        );
    }

    /// Rewritten in place: the size stays, the time of change does not.
    #[test]
    fn a_file_rewritten_in_place_counts_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mov");
        std::fs::write(&path, b"1234").unwrap();
        let mut progress = Progress::of(&path);
        progress.look(LOOK);
        progress.look(LOOK);
        assert_eq!(progress.quiet, LOOK);
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        progress.look(LOOK);
        assert_eq!(progress.quiet, Duration::ZERO);
    }

    #[test]
    fn work_that_writes_nothing_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mov");
        std::fs::write(&path, b"what there is").unwrap();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let result = run(&path, Duration::from_millis(600), move || {
            let _ = stopped.recv();
        });
        assert_eq!(result.unwrap(), None);
        assert!(path.is_file(), "left where it is");
        drop(stop);
    }

    #[test]
    fn a_sleeping_computer_is_not_an_encoder_without_an_answer() {
        let dir = tempfile::tempdir().unwrap();
        let mut progress = Progress::of(&dir.path().join("a.mov"));
        progress.look(LOOK);
        // Eight hours between two looks.
        progress.look(Duration::from_secs(8 * 3600));
        assert!(progress.quiet <= AWAKE + LOOK);
    }
}

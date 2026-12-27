//! On Windows a file that is new or was just closed belongs to others for a moment (a virus
//! scanner, the search index), and cannot be replaced or removed until then.

use std::io;
use std::time::{Duration, Instant};

const FREE_WITHIN: Duration = Duration::from_secs(20);

/// Does `what`, and again as long as somebody else has the file.
pub fn patiently<T>(mut what: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let until = Instant::now() + FREE_WITHIN;
    loop {
        match what() {
            Err(error) if in_use(&error) && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

fn in_use(error: &io::Error) -> bool {
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION: Rust has no kind for them. (A program that
    // still runs, or a file that is being removed, is access denied.)
    cfg!(windows)
        && (matches!(error.raw_os_error(), Some(32 | 33))
            || matches!(
                error.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy
            ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_use_is_waited_for() {
        let mut times = 0;
        let done = patiently(|| {
            times += 1;
            match times {
                1 => Err(io::Error::from_raw_os_error(32)),
                _ => Ok(()),
            }
        });
        assert_eq!(
            (done.is_ok(), times),
            if cfg!(windows) { (true, 2) } else { (false, 1) }
        );
    }

    /// As a virus scanner has it: open, and nobody else may write or remove it.
    #[cfg(windows)]
    #[test]
    fn a_file_somebody_reads_is_replaced_once_it_is_free() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let folder = tempfile::tempdir().unwrap();
        let (new, old) = (folder.path().join("new"), folder.path().join("old"));
        std::fs::write(&new, "new").unwrap();
        std::fs::write(&old, "old").unwrap();
        let read = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&old)
            .unwrap();
        assert!(in_use(&std::fs::rename(&new, &old).unwrap_err()));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(500));
                drop(read);
            });
            patiently(|| std::fs::rename(&new, &old)).unwrap();
        });
        assert_eq!(std::fs::read(&old).unwrap(), b"new");
    }
}

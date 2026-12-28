//! Files that are read once for all that show them, also while another program is writing them.
//!
//! A file that Illustrator is still saving, or that is still being copied, can be read half
//! way. Its size and time may not change any more after that, so what was read, or that it
//! could not be, counts for nothing then: it is read again a little later. Until then it is as
//! it was before.

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use parking_lot::Mutex;

/// A file changed as long ago as this may still be written.
const FRESH: Duration = Duration::from_secs(120);
/// How long it is read again and again. (An export waits a minute for a frame.)
const PATIENCE: Duration = Duration::from_secs(30);
/// Between two tries, at first and later.
const PAUSES: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(2)];

/// A file's size and modification time in milliseconds.
type Stamp = Option<(u64, Option<u64>)>;

fn stamp(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    let modified = meta.modified().ok();
    let modified = modified.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
    Some((meta.len(), modified.map(|d| d.as_millis() as u64)))
}

/// Whether a file of this `stamp` may still be written: one that is gone may be replaced.
fn fresh(stamp: Stamp) -> bool {
    let Some((_, Some(modified))) = stamp else {
        return true;
    };
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.is_ok_and(|now| now < Duration::from_millis(modified) + FRESH)
}

/// Whether the last of a PDF is there: it ends with a mark.
fn ends(file: &Path) -> bool {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(file)?;
        let long = file.metadata()?.len();
        file.seek(SeekFrom::Start(long.saturating_sub(2048)))?;
        let mut last = Vec::new();
        file.read_to_end(&mut last)?;
        Ok(last)
    };
    read().is_ok_and(|last| last.windows(5).any(|w| w == b"%%EOF"))
}

/// What is known of one file. Who asks while it is read waits.
pub(crate) struct Reading<T>(Mutex<Known<T>>);

struct Known<T> {
    good: Option<(Stamp, Arc<T>)>,
    bad: Option<Bad>,
}

struct Bad {
    stamp: Stamp,
    since: Instant,
    last: Instant,
    why: String,
}

/// A file as it is, or as it can be had.
pub(crate) struct Found<T> {
    /// `None`: it could never be read.
    pub content: Option<Arc<T>>,
    /// It is to be asked for again: perhaps it is still being written.
    pub unfinished: bool,
    /// Why it is not as it is now.
    pub why: Option<String>,
}

impl<T> Default for Reading<T> {
    fn default() -> Self {
        Self(Mutex::new(Known {
            good: None,
            bad: None,
        }))
    }
}

impl<T> Reading<T> {
    /// `file` with `read`, or as it was read before if it is still the same.
    pub fn get<E: std::fmt::Display>(
        &self,
        file: &Path,
        read: impl FnOnce() -> Result<Arc<T>, E>,
    ) -> Found<T> {
        let mut known = self.0.lock();
        let now = stamp(file);
        if let Some((of, content)) = &known.good
            && *of == now
        {
            return Found {
                content: Some(content.clone()),
                unfinished: false,
                why: None,
            };
        }
        let fresh = fresh(now);
        let begun = Instant::now();
        let before = known.bad.take().filter(|bad| bad.stamp == now);
        let since = before.as_ref().map_or(begun, |bad| bad.since);
        let pause = PAUSES[usize::from(since.elapsed() > 4 * PAUSES[0])];
        let bad = match before {
            Some(bad) if bad.last.elapsed() < pause => bad,
            _ => {
                let why = match read() {
                    // (A file that has been like this for long is no better later.)
                    Ok(content) if !fresh || since.elapsed() > PATIENCE || ends(file) => {
                        known.good = Some((now, content.clone()));
                        return Found {
                            content: Some(content),
                            unfinished: false,
                            why: None,
                        };
                    }
                    Ok(_) => "its end is missing".to_owned(),
                    Err(error) => error.to_string(),
                };
                Bad {
                    stamp: now,
                    since,
                    last: Instant::now(),
                    why,
                }
            }
        };
        let unfinished = fresh && since.elapsed() <= PATIENCE;
        let why = Some(bad.why.clone());
        known.bad = Some(bad);
        Found {
            content: known.good.as_ref().map(|(_, content)| content.clone()),
            unfinished,
            why,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten bytes and a mark, or as many empty ones, saved at `time`.
    fn write(file: &Path, whole: bool, time: SystemTime) {
        let text: &[u8] = if whole { b"0123456789%%EOF" } else { &[0; 15] };
        std::fs::write(file, text).unwrap();
        let open = std::fs::File::options().write(true).open(file).unwrap();
        open.set_modified(time).unwrap();
    }

    /// The first byte, if it is a digit's.
    fn read(file: &Path) -> Result<Arc<u8>, String> {
        let text = std::fs::read(file).map_err(|e| e.to_string())?;
        match text.first() {
            Some(b'0') => Ok(Arc::new(b'0')),
            _ => Err("half".into()),
        }
    }

    #[test]
    fn a_file_that_was_half_written_is_read_again() {
        let dir = std::env::temp_dir().join(format!("bae-reading-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, time) = (dir.join("art.ai"), SystemTime::now());
        write(&file, false, time);
        let known = Reading::default();
        let first = known.get(&file, || read(&file));
        assert!(first.content.is_none() && first.unfinished);
        assert_eq!(first.why.as_deref(), Some("half"));
        // Not at once.
        write(&file, true, time);
        let now = known.get(&file, || -> Result<_, String> {
            panic!("read again at once")
        });
        assert!(now.content.is_none() && now.unfinished);
        std::thread::sleep(PAUSES[0] + Duration::from_millis(50));
        let whole = known.get(&file, || read(&file));
        assert!(whole.content.is_some() && !whole.unfinished && whole.why.is_none());

        // Half again: it stays as it was.
        std::fs::write(&file, [0; 20]).unwrap();
        let half = known.get(&file, || read(&file));
        assert_eq!(half.content.as_deref(), Some(&b'0'));
        assert!(half.unfinished);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What could be read, but has no end yet, does not count either.
    #[test]
    fn a_file_without_its_end_is_read_again() {
        let file = std::env::temp_dir().join(format!("bae-no-end-{}.ai", std::process::id()));
        std::fs::write(&file, b"0123").unwrap();
        let known = Reading::default();
        let half = known.get(&file, || read(&file));
        assert!(half.content.is_none() && half.unfinished);
        // One that has been so for long is what it is.
        let open = std::fs::File::options().write(true).open(&file).unwrap();
        open.set_modified(SystemTime::now() - 2 * FRESH).unwrap();
        let old = known.get(&file, || read(&file));
        assert!(old.content.is_some() && !old.unfinished);
        // And one that cannot be read and is old is not waited for.
        open.set_len(0).unwrap();
        open.set_modified(SystemTime::now() - 3 * FRESH).unwrap();
        let broken = known.get(&file, || read(&file));
        assert!(!broken.unfinished && broken.why.is_some());
        std::fs::remove_file(&file).unwrap();
    }
}

//! Which copies BAE may remove or write again (`<state>/own-copies.json`): those it wrote and
//! nobody wrote to since. Their names do not tell: until 0.2.6 a copy was opened in its place,
//! and Save wrote the user's work into it. So each copy's length and end are noted when it is
//! made (the end of the file lists the checksums of all that is in it), and compared before it
//! goes. A copy that is not noted, of an earlier version or of another computer, stays.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The file's name in the state folder.
pub const FILE_NAME: &str = "own-copies.json";

/// How much of a file's end is compared.
const END: u64 = 64 * 1024;
/// How many are noted; the ones beyond stay where they are.
const NOTED: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Copy {
    path: PathBuf,
    len: u64,
    end: u64,
}

impl Copy {
    fn of(path: &Path) -> std::io::Result<Self> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(END)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        // FNV-1a.
        let end = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Ok(Copy {
            path: path.to_owned(),
            len,
            end,
        })
    }
}

#[derive(Default)]
struct Own {
    file: Option<PathBuf>,
    copies: Vec<Copy>,
}

/// One per process, like auto-save and the crash's copy.
static OWN: Mutex<Own> = Mutex::new(Own {
    file: None,
    copies: Vec::new(),
});

fn own() -> MutexGuard<'static, Own> {
    OWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Note them in `file` from now on, and take in what is noted there.
pub fn noted_in(file: PathBuf) {
    let noted: Vec<Copy> = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut own = own();
    own.file = Some(file);
    own.copies.splice(0..0, noted);
}

/// BAE has just written the copy at `path`.
pub fn wrote(path: &Path) {
    note(own(), path);
}

/// [`wrote`] in a panic hook: the thread that crashed may be in here.
pub fn wrote_while_crashing(path: &Path) {
    match OWN.try_lock() {
        Ok(own) => note(own, path),
        Err(TryLockError::Poisoned(own)) => note(own.into_inner(), path),
        Err(TryLockError::WouldBlock) => {}
    }
}

fn note(mut own: MutexGuard<'_, Own>, path: &Path) {
    match Copy::of(path) {
        Ok(copy) => {
            own.copies.retain(|c| c.path != path);
            own.copies.push(copy);
            let over = own.copies.len().saturating_sub(NOTED);
            own.copies.drain(..over);
            own.write();
        }
        Err(error) => tracing::warn!("{} is not noted: {error}", path.display()),
    }
}

/// Whether BAE wrote the copy at `path` and it is as BAE left it.
pub fn is(path: &Path) -> bool {
    let noted = own().copies.iter().find(|c| c.path == path).cloned();
    noted.is_some_and(|copy| Copy::of(path).is_ok_and(|now| now == copy))
}

/// Whether BAE wrote the copy at `path`, whatever became of it.
pub fn wrote_once(path: &Path) -> bool {
    own().copies.iter().any(|c| c.path == path)
}

/// Removes the copy at `path` if it [`is`] BAE's own.
pub fn remove(path: &Path) {
    if !is(path) {
        return;
    }
    if let Err(error) = std::fs::remove_file(path) {
        tracing::warn!("could not remove {}: {error}", path.display());
        return;
    }
    let mut own = own();
    own.copies.retain(|c| c.path != path);
    own.write();
}

/// The noted ones in the folder `dir` that were made more than `age` ago.
pub fn older_than(dir: &Path, age: Duration) -> Vec<PathBuf> {
    let copies = own().copies.clone();
    let old = |path: &Path| super::left::made(path)?.elapsed().ok();
    copies
        .into_iter()
        .map(|c| c.path)
        .filter(|p| p.parent() == Some(dir) && old(p).is_some_and(|made| made > age))
        .collect()
}

impl Own {
    fn write(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let json = serde_json::to_vec(&self.copies).expect("serializes");
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, json));
        if let Err(error) = written {
            tracing::warn!("{}: {error}", file.display());
        }
    }
}
